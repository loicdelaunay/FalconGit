//! Visual comparison of images and videos in the diff view: side by side, swipe, onion
//! skin and pixel difference, with zoom and pan, changed areas outlined and the colors of
//! the pixel under the pointer. Videos are compared frame by frame through ffmpeg.

use super::widgets::{self, icon};
use super::Ctx;
use crate::app::FalconApp;
use crate::git::diff::DiffSource;
use crate::git::media::{MediaFile, MediaKind};
use crate::media::{Picture, PixelDiff, VideoInfo};
use crate::settings::{MediaBackdrop, MediaCompare};
use crate::tab::{CenterView, DiffState};
use crate::theme::Palette;
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2};
use std::path::PathBuf;
use std::sync::Arc;

/// Old and new pictures.
type Pics = [Option<Arc<Picture>>; 2];

/// What is known of one side (old / new) of the file.
#[derive(Clone, Default)]
pub struct SideInfo {
    pub exists: bool,
    pub size: u64,
    pub lfs: bool,
    pub lfs_missing: bool,
    pub format: String,
    pub dims: Option<(u32, u32)>,
    pub error: Option<String>,
}

pub struct VideoState {
    pub ffmpeg: Option<PathBuf>,
    pub ffprobe: Option<PathBuf>,
    pub files: [Option<PathBuf>; 2],
    pub info: [Option<VideoInfo>; 2],
    pub probe_error: Option<String>,
    pub duration: f64,
    /// position chosen on the timeline
    pub time: f64,
    /// position of the frames shown (or being read)
    pub frame_time: Option<f64>,
    pub frame_loading: bool,
    pub frame_error: Option<String>,
    pub scan: Option<Vec<f32>>,
    pub scanning: bool,
    pub scan_error: Option<String>,
}

pub struct MediaState {
    pub kind: MediaKind,
    /// diff generation whose content is loaded (or loading)
    pub gen: u64,
    pub loading: bool,
    pub error: Option<String>,
    pub sides: [SideInfo; 2],
    pub pics: Pics,
    pub diff: Option<Arc<PixelDiff>>,
    /// tolerance `diff` was computed with
    pub diff_tolerance: u8,
    pub diff_loading: bool,
    /// bumped when pictures change: textures are made again
    version: u64,
    tex_version: u64,
    tex: [Option<TextureHandle>; 3],
    /// zoom: fit in the view, else `zoom` (screen pixels per image pixel)
    fit: bool,
    zoom: f32,
    pan: Vec2,
    swipe: f32,
    onion: f32,
    dragging_swipe: bool,
    /// image pixel under the pointer
    hover: Option<(u32, u32)>,
    pub video: Option<VideoState>,
}

impl MediaState {
    fn new(kind: MediaKind) -> Self {
        Self {
            kind,
            gen: 0,
            loading: false,
            error: None,
            sides: Default::default(),
            pics: [None, None],
            diff: None,
            diff_tolerance: 0,
            diff_loading: false,
            version: 0,
            tex_version: u64::MAX,
            tex: [None, None, None],
            fit: true,
            zoom: 1.0,
            pan: Vec2::ZERO,
            swipe: 0.5,
            onion: 0.5,
            dragging_swipe: false,
            hover: None,
            video: None,
        }
    }

    fn frame_size(&self) -> Vec2 {
        if let Some(d) = &self.diff {
            return Vec2::new(d.w as f32, d.h as f32);
        }
        let (w, h) = self.pics.iter().flatten().fold((0u32, 0u32), |(w, h), p| (w.max(p.w), h.max(p.h)));
        Vec2::new(w as f32, h as f32)
    }
}

/// Everything a load job sends back.
struct Loaded {
    sides: [SideInfo; 2],
    pics: Pics,
    diff: Option<Arc<PixelDiff>>,
    tolerance: u8,
    video: Option<VideoState>,
}

fn side_info(f: &MediaFile) -> SideInfo {
    SideInfo { exists: f.exists, size: f.size, lfs: f.lfs, lfs_missing: f.lfs_missing, ..Default::default() }
}

fn decode(f: &MediaFile, info: &mut SideInfo) -> Option<Arc<Picture>> {
    let bytes = f.bytes.as_ref()?;
    match crate::media::decode_image(bytes) {
        Ok(p) => {
            info.format = p.format.clone();
            info.dims = Some((p.w, p.h));
            Some(Arc::new(p))
        }
        Err(e) => {
            info.error = Some(e.to_string());
            None
        }
    }
}

fn compare(pics: &Pics, tolerance: u8) -> Option<Arc<PixelDiff>> {
    if pics.iter().all(|p| p.is_none()) {
        return None;
    }
    Some(Arc::new(crate::media::pixel_diff(pics[0].as_deref(), pics[1].as_deref(), tolerance)))
}

/// Video sides on disk (temporary copies of blobs), probed.
fn load_video(old: &MediaFile, new: &MediaFile, ext: &str, ffmpeg_setting: &str, sides: &mut [SideInfo; 2], tolerance: u8) -> (VideoState, Pics, Option<Arc<PixelDiff>>) {
    let ffmpeg = crate::media::find_ffmpeg(ffmpeg_setting);
    let ffprobe = ffmpeg.as_deref().and_then(crate::media::find_ffprobe);
    let mut v = VideoState {
        ffmpeg: ffmpeg.clone(),
        ffprobe: ffprobe.clone(),
        files: [None, None],
        info: [None, None],
        probe_error: None,
        duration: 0.0,
        time: 0.0,
        frame_time: Some(0.0),
        frame_loading: false,
        frame_error: None,
        scan: None,
        scanning: false,
        scan_error: None,
    };
    let mut pics = [None, None];
    let Some(ffmpeg) = ffmpeg else { return (v, pics, None) };
    for (i, f) in [old, new].into_iter().enumerate() {
        if !f.exists || f.lfs_missing {
            continue;
        }
        let path = match (&f.disk_path, &f.bytes) {
            (Some(p), _) => Some(p.clone()),
            (None, Some(b)) => crate::media::temp_file(&f.id, ext, b).map_err(|e| sides[i].error = Some(e.to_string())).ok(),
            _ => None,
        };
        let Some(path) = path else { continue };
        if let Some(probe) = &ffprobe {
            match crate::media::probe(probe, &path) {
                Ok(info) => {
                    sides[i].format = info.codec.to_uppercase();
                    sides[i].dims = Some((info.width, info.height));
                    v.duration = v.duration.max(info.duration);
                    v.info[i] = Some(info);
                }
                Err(e) => v.probe_error = Some(e.to_string()),
            }
        }
        match crate::media::frame_at(&ffmpeg, &path, 0.0) {
            Ok(p) => pics[i] = p.map(Arc::new),
            Err(e) => sides[i].error = Some(e.to_string()),
        }
        v.files[i] = Some(path);
    }
    let diff = compare(&pics, tolerance);
    (v, pics, diff)
}

fn media_mut<'a>(app: &'a mut FalconApp, tab_id: u64, path: &str, gen: u64) -> Option<&'a mut MediaState> {
    let t = app.tab_mut(tab_id)?;
    let CenterView::Diff(d) = &mut t.view else { return None };
    if d.path != path {
        return None;
    }
    d.media.as_deref_mut().filter(|m| m.gen == gen)
}

#[allow(clippy::too_many_arguments)]
fn start_load(st: &mut MediaState, gen: u64, src: DiffSource, path: String, old_path: Option<String>, repo_path: String, tab_id: u64, cx: &mut Ctx) {
    st.gen = gen;
    st.loading = true;
    st.error = None;
    let kind = st.kind;
    let tolerance = cx.settings.media_tolerance;
    let ffmpeg_setting = cx.settings.ffmpeg_path.clone();
    let ext = path.rsplit_once('.').map(|x| x.1.to_ascii_lowercase()).unwrap_or_default();
    let p2 = path.clone();
    cx.jobs.spawn(tab_id, move |_| {
        let res = (|| -> anyhow::Result<Loaded> {
            let repo = crate::git::repo::open(&repo_path)?;
            let (old, new) = crate::git::media::media_sides(&repo, &src, &path, old_path.as_deref(), kind == MediaKind::Image)?;
            let mut sides = [side_info(&old), side_info(&new)];
            if kind == MediaKind::Image {
                let pics = [decode(&old, &mut sides[0]), decode(&new, &mut sides[1])];
                let diff = compare(&pics, tolerance);
                Ok(Loaded { sides, pics, diff, tolerance, video: None })
            } else {
                let (video, pics, diff) = load_video(&old, &new, &ext, &ffmpeg_setting, &mut sides, tolerance);
                Ok(Loaded { sides, pics, diff, tolerance, video: Some(video) })
            }
        })();
        Box::new(move |app: &mut FalconApp| {
            let Some(st) = media_mut(app, tab_id, &p2, gen) else { return };
            st.loading = false;
            match res {
                Ok(l) => {
                    st.sides = l.sides;
                    st.pics = l.pics;
                    st.diff = l.diff;
                    st.diff_tolerance = l.tolerance;
                    // a reloaded video keeps the position of the timeline (its frames are read next)
                    let mut video = l.video;
                    if let (Some(v), Some(old)) = (video.as_mut(), st.video.as_ref()) {
                        v.time = old.time.min(v.duration);
                        v.scan = old.scan.clone();
                    }
                    st.video = video;
                    st.version += 1;
                }
                Err(e) => st.error = Some(e.to_string()),
            }
        })
    });
}

/// Pixel difference again (tolerance changed).
fn start_diff(st: &mut MediaState, path: String, tab_id: u64, tolerance: u8, cx: &mut Ctx) {
    st.diff_loading = true;
    let pics = st.pics.clone();
    let gen = st.gen;
    cx.jobs.spawn(tab_id, move |_| {
        let diff = compare(&pics, tolerance);
        Box::new(move |app: &mut FalconApp| {
            let Some(st) = media_mut(app, tab_id, &path, gen) else { return };
            st.diff_loading = false;
            st.diff = diff;
            st.diff_tolerance = tolerance;
            st.version += 1;
        })
    });
}

/// Frames of both videos at `t`.
fn start_frame(st: &mut MediaState, path: String, tab_id: u64, t: f64, tolerance: u8, cx: &mut Ctx) {
    let Some(v) = st.video.as_mut() else { return };
    let Some(ffmpeg) = v.ffmpeg.clone() else { return };
    v.frame_loading = true;
    v.frame_time = Some(t);
    let files = v.files.clone();
    let gen = st.gen;
    cx.jobs.spawn(tab_id, move |_| {
        let mut err = None;
        let pics: Pics = [0, 1].map(|i| {
            let f = files[i].as_ref()?;
            match crate::media::frame_at(&ffmpeg, f, t) {
                Ok(p) => p.map(Arc::new),
                Err(e) => {
                    err = Some(e.to_string());
                    None
                }
            }
        });
        let diff = compare(&pics, tolerance);
        Box::new(move |app: &mut FalconApp| {
            let Some(st) = media_mut(app, tab_id, &path, gen) else { return };
            if let Some(v) = st.video.as_mut() {
                v.frame_loading = false;
                v.frame_error = err;
            }
            st.pics = pics;
            st.diff = diff;
            st.diff_tolerance = tolerance;
            st.version += 1;
        })
    });
}

fn start_scan(st: &mut MediaState, path: String, tab_id: u64, cx: &mut Ctx) {
    let Some(v) = st.video.as_mut() else { return };
    let Some(ffmpeg) = v.ffmpeg.clone() else { return };
    v.scanning = true;
    v.scan_error = None;
    let files = v.files.clone();
    let duration = v.duration;
    let gen = st.gen;
    cx.jobs.spawn(tab_id, move |_| {
        let res = crate::media::scan_differences(&ffmpeg, files[0].as_deref(), files[1].as_deref(), duration, SCAN_SAMPLES);
        Box::new(move |app: &mut FalconApp| {
            let Some(v) = media_mut(app, tab_id, &path, gen).and_then(|st| st.video.as_mut()) else { return };
            v.scanning = false;
            match res {
                Ok(s) => v.scan = Some(s),
                Err(e) => v.scan_error = Some(e.to_string()),
            }
        })
    });
}

const SCAN_SAMPLES: usize = 120;

/// Shows the comparison when the file of the diff is an image or a video. Returns false
/// for any other file.
pub fn show(d: &mut DiffState, ui: &mut Ui, cx: &mut Ctx, tab_id: u64, repo_path: &str) -> bool {
    let Some(kind) = crate::git::media::media_kind(&d.path) else { return false };
    let pal = cx.pal;
    let st = d.media.get_or_insert_with(|| Box::new(MediaState::new(kind)));
    if st.gen != d.gen && !st.loading {
        start_load(st, d.gen, d.source.clone(), d.path.clone(), d.old_path.clone(), repo_path.to_string(), tab_id, cx);
    }
    if st.pics.iter().all(|p| p.is_none()) && st.loading {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| {
            ui.spinner();
            ui.label(RichText::new(if kind == MediaKind::Video { "Reading the videos…" } else { "Reading the images…" }).color(pal.text_weak));
        });
        return true;
    }
    if let Some(e) = &st.error {
        ui.label(RichText::new(e).color(pal.error));
        return true;
    }
    update_textures(st, ui.ctx());
    egui::Frame::new().inner_margin(egui::Margin { left: 8, right: 8, top: 4, bottom: 0 }).show(ui, |ui| body(st, ui, cx, kind, &d.path, tab_id));
    true
}

fn body(st: &mut MediaState, ui: &mut Ui, cx: &mut Ctx, kind: MediaKind, path: &str, tab_id: u64) {
    let pal = cx.pal;
    toolbar(st, ui, cx, path, tab_id);
    info_bar(st, ui, &pal);
    if kind == MediaKind::Video && !video_panel(st, ui, cx) {
        return;
    }
    let status_h = 26.0;
    let timeline_h = if kind == MediaKind::Video { 64.0 } else { 0.0 };
    let avail = ui.available_rect_before_wrap();
    let canvas = Rect::from_min_max(avail.min + Vec2::new(0.0, 4.0), avail.max - Vec2::new(0.0, status_h + timeline_h));
    if canvas.height() > 40.0 && canvas.width() > 40.0 {
        ui.allocate_rect(canvas, Sense::hover());
        draw(st, ui, canvas, cx);
    }
    if kind == MediaKind::Video {
        timeline(st, ui, cx, path, tab_id);
    }
    status(st, ui, &pal);
}

fn update_textures(st: &mut MediaState, ctx: &egui::Context) {
    if st.tex_version == st.version {
        return;
    }
    st.tex_version = st.version;
    let max = ctx.input(|i| i.max_texture_side).max(1024) as u32;
    let opts = TextureOptions {
        magnification: egui::TextureFilter::Nearest,
        minification: egui::TextureFilter::Linear,
        mipmap_mode: Some(egui::TextureFilter::Linear),
        ..TextureOptions::LINEAR
    };
    let make = |name: &str, w: u32, h: u32, rgba: &[u8]| -> TextureHandle {
        let img = if w > max || h > max {
            // too large for the graphics card: shown smaller (the comparison stays exact)
            let buf = image::RgbaImage::from_raw(w, h, rgba.to_vec()).unwrap_or_default();
            let s = max as f32 / w.max(h) as f32;
            let small = image::imageops::resize(&buf, ((w as f32 * s) as u32).max(1), ((h as f32 * s) as u32).max(1), image::imageops::FilterType::Triangle);
            egui::ColorImage::from_rgba_unmultiplied([small.width() as usize, small.height() as usize], small.as_raw())
        } else {
            egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba)
        };
        ctx.load_texture(name, img, opts)
    };
    st.tex[0] = st.pics[0].as_ref().map(|p| make("media-old", p.w, p.h, &p.rgba));
    st.tex[1] = st.pics[1].as_ref().map(|p| make("media-new", p.w, p.h, &p.rgba));
    st.tex[2] = st.diff.as_ref().filter(|d| d.w > 0 && d.h > 0).map(|d| make("media-diff", d.w, d.h, &d.mask));
}

fn toolbar(st: &mut MediaState, ui: &mut Ui, cx: &mut Ctx, path: &str, tab_id: u64) {
    let pal = cx.pal;
    ui.horizontal_wrapped(|ui| {
        let mut mode = cx.settings.media_compare;
        if widgets::segmented(
            ui,
            &mut mode,
            &[
                (MediaCompare::SideBySide, icon::TUNE, "Side by side"),
                (MediaCompare::Swipe, icon::DRAG, "Swipe"),
                (MediaCompare::Onion, icon::EYE, "Onion skin"),
                (MediaCompare::Difference, icon::SEARCH, "Difference"),
            ],
            &pal,
        ) {
            cx.settings.media_compare = mode;
        }
        ui.separator();
        match cx.settings.media_compare {
            MediaCompare::Swipe => {
                ui.label(RichText::new("Old").color(pal.text_weak));
                ui.add(egui::Slider::new(&mut st.swipe, 0.0..=1.0).show_value(false)).on_hover_text("Or drag the divider on the image");
                ui.label(RichText::new("New").color(pal.text_weak));
            }
            MediaCompare::Onion => {
                ui.label(RichText::new("Old").color(pal.text_weak));
                ui.add(egui::Slider::new(&mut st.onion, 0.0..=1.0).show_value(false)).on_hover_text("Opacity of the new version over the old one");
                ui.label(RichText::new("New").color(pal.text_weak));
            }
            MediaCompare::Difference => {
                let mut tol = cx.settings.media_tolerance;
                let r = ui
                    .add(egui::Slider::new(&mut tol, 0..=128).text("tolerance"))
                    .on_hover_text("A pixel counts as changed when one of its channels differs by more than this (0-255): raise it to ignore compression noise");
                if r.changed() {
                    cx.settings.media_tolerance = tol;
                }
            }
            MediaCompare::SideBySide => {}
        }
        if cx.settings.media_compare != MediaCompare::Difference {
            let mut hl = cx.settings.media_highlight;
            if widgets::toggle_switch(ui, &mut hl, "Outline changes", &pal).on_hover_text("Draw a frame around the areas that changed").changed() {
                cx.settings.media_highlight = hl;
            }
        }
        ui.separator();
        // zoom
        if ui.selectable_label(st.fit, "Fit").on_hover_text("Fit in the view (double-click the image)").clicked() {
            st.fit = true;
            st.pan = Vec2::ZERO;
        }
        if ui.selectable_label(!st.fit && (st.zoom - 1.0).abs() < 1e-3, "1:1").on_hover_text("Actual size").clicked() {
            st.fit = false;
            st.zoom = 1.0;
            st.pan = Vec2::ZERO;
        }
        if ui.small_button("−").on_hover_text("Zoom out (mouse wheel)").clicked() {
            zoom_by(st, 1.0 / 1.25);
        }
        if ui.small_button("+").on_hover_text("Zoom in (mouse wheel)").clicked() {
            zoom_by(st, 1.25);
        }
        ui.separator();
        let mut bg = cx.settings.media_backdrop;
        egui::ComboBox::from_id_salt("media_bg")
            .selected_text(match bg {
                MediaBackdrop::Checker => "Checkerboard",
                MediaBackdrop::Dark => "Dark",
                MediaBackdrop::Light => "Light",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut bg, MediaBackdrop::Checker, "Checkerboard");
                ui.selectable_value(&mut bg, MediaBackdrop::Dark, "Dark");
                ui.selectable_value(&mut bg, MediaBackdrop::Light, "Light");
            })
            .response
            .on_hover_text("Background behind transparent pixels");
        cx.settings.media_backdrop = bg;
    });
    // the tolerance changed: compute the difference again (once the slider is released)
    let tol = cx.settings.media_tolerance;
    if tol != st.diff_tolerance && !st.diff_loading && !st.loading && !ui.input(|i| i.pointer.any_down()) {
        start_diff(st, path.to_string(), tab_id, tol, cx);
    }
}

fn zoom_by(st: &mut MediaState, f: f32) {
    if st.fit {
        // the fit scale is known once drawn: start from it
        st.zoom = st.zoom.max(0.01);
    }
    st.fit = false;
    st.zoom = (st.zoom * f).clamp(0.02, 64.0);
}

fn human(n: u64) -> String {
    let n = n as f64;
    if n >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.2} GB", n / 1024.0 / 1024.0 / 1024.0)
    } else if n >= 1024.0 * 1024.0 {
        format!("{:.1} MB", n / 1024.0 / 1024.0)
    } else if n >= 1024.0 {
        format!("{:.1} KB", n / 1024.0)
    } else {
        format!("{n} B")
    }
}

fn side_text(s: &SideInfo) -> String {
    if !s.exists {
        return "—".into();
    }
    let mut parts = Vec::new();
    if !s.format.is_empty() {
        parts.push(s.format.clone());
    }
    if let Some((w, h)) = s.dims {
        parts.push(format!("{w}×{h}"));
    }
    parts.push(human(s.size));
    if s.lfs {
        parts.push("LFS".into());
    }
    parts.join(" · ")
}

fn info_bar(st: &MediaState, ui: &mut Ui, pal: &Palette) {
    let [o, n] = &st.sides;
    ui.horizontal_wrapped(|ui| {
        let status = match (o.exists, n.exists) {
            (false, true) => Some(("Added", pal.success)),
            (true, false) => Some(("Deleted", pal.error)),
            _ => None,
        };
        if let Some((s, c)) = status {
            ui.label(RichText::new(s).strong().color(c));
        }
        ui.label(RichText::new("Old").color(pal.text_weak));
        ui.label(side_text(o));
        ui.label(RichText::new("→").color(pal.text_weak));
        ui.label(RichText::new("New").color(pal.text_weak));
        let size_changed = o.exists && n.exists && o.dims.is_some() && n.dims.is_some() && o.dims != n.dims;
        ui.label(RichText::new(side_text(n)).color(if size_changed { pal.warn } else { pal.text }));
        if size_changed {
            ui.label(RichText::new(format!("{} size changed (compared from the top-left corner)", icon::WARN)).color(pal.warn).size(11.5));
        }
        if let Some(d) = &st.diff {
            if o.exists && n.exists {
                ui.separator();
                if d.changed == 0 {
                    ui.label(RichText::new(format!("{} identical pixels", icon::CHECK)).color(pal.success));
                } else {
                    let pct = d.ratio() * 100.0;
                    let pct = if pct < 0.01 { "<0.01".to_string() } else { format!("{pct:.2}") };
                    let mut t = format!("{pct} % of pixels changed ({} px)", d.changed);
                    if let Some([x, y, w, h]) = d.bbox {
                        t.push_str(&format!(" · area {w}×{h} at {x},{y}"));
                    }
                    t.push_str(&format!(" · up to {} / 255", d.max_delta));
                    ui.label(RichText::new(t).color(Color32::from_rgb(crate::media::CHANGED[0], crate::media::CHANGED[1], crate::media::CHANGED[2])));
                }
            }
        }
    });
    for (label, s) in [("Old", o), ("New", n)] {
        if s.lfs_missing {
            ui.label(RichText::new(format!("{} {label} version stored with Git LFS and not downloaded here: run git lfs fetch to compare it", icon::WARN)).color(pal.warn));
        } else if let Some(e) = &s.error {
            ui.label(RichText::new(format!("{} {label} version: {e}", icon::WARN)).color(pal.warn));
        }
    }
}

/// Image placement shared by every view: both versions aligned on their top-left corner,
/// the pair centered in the view, then zoomed and moved.
struct Layout {
    origin: Pos2,
    scale: f32,
}

impl Layout {
    fn rect(&self, w: u32, h: u32) -> Rect {
        Rect::from_min_size(self.origin, Vec2::new(w as f32, h as f32) * self.scale)
    }
    fn to_image(&self, p: Pos2) -> (f32, f32) {
        ((p.x - self.origin.x) / self.scale, (p.y - self.origin.y) / self.scale)
    }
}

fn layout(st: &mut MediaState, view: Rect) -> Layout {
    let frame = st.frame_size().max(Vec2::splat(1.0));
    let fit = ((view.width() - 16.0) / frame.x).min((view.height() - 16.0) / frame.y).clamp(0.01, 8.0);
    if st.fit {
        st.zoom = fit;
    }
    let scale = st.zoom;
    Layout { origin: view.center() - frame * scale / 2.0 + st.pan, scale }
}

fn draw(st: &mut MediaState, ui: &mut Ui, canvas: Rect, cx: &mut Ctx) {
    let pal = cx.pal;
    let mode = cx.settings.media_compare;
    ui.painter().rect_filled(canvas, CornerRadius::same(4), if pal.dark { Color32::from_gray(18) } else { Color32::from_gray(236) });
    let views: Vec<(Rect, Option<usize>)> = if mode == MediaCompare::SideBySide {
        let half = (canvas.width() - 6.0) / 2.0;
        vec![
            (Rect::from_min_size(canvas.min, Vec2::new(half, canvas.height())), Some(0)),
            (Rect::from_min_size(canvas.min + Vec2::new(half + 6.0, 0.0), Vec2::new(half, canvas.height())), Some(1)),
        ]
    } else {
        vec![(canvas, None)]
    };
    st.hover = None;
    for (vi, (view, side)) in views.iter().enumerate() {
        let resp = ui.interact(*view, ui.scope_id().with(("media_view", vi)), Sense::click_and_drag());
        let lay = layout(st, *view);
        interact(st, ui, &resp, *view, &lay, mode);
        let lay = layout(st, *view);
        let painter = ui.painter().with_clip_rect(view.shrink(1.0));
        let frame = st.frame_size();
        let frame_rect = lay.rect(frame.x as u32, frame.y as u32);
        backdrop(&painter, frame_rect, cx.settings.media_backdrop, ui.ctx());
        let full = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let pic_rect = |i: usize| st.pics[i].as_ref().map(|p| lay.rect(p.w, p.h));
        let tex = |i: usize| st.tex[i].as_ref().map(|t| t.id());
        match (mode, side) {
            (MediaCompare::SideBySide, Some(i)) => {
                if let (Some(t), Some(r)) = (tex(*i), pic_rect(*i)) {
                    painter.image(t, r, full, Color32::WHITE);
                } else {
                    let what = if *i == 0 { "No old version" } else { "No new version" };
                    painter.text(view.center(), Align2::CENTER_CENTER, what, FontId::proportional(13.0), pal.text_weak);
                }
                label(&painter, *view, if *i == 0 { "Old" } else { "New" }, &pal);
            }
            (MediaCompare::Swipe, _) => {
                if let (Some(t), Some(r)) = (tex(0), pic_rect(0)) {
                    painter.image(t, r, full, Color32::WHITE);
                }
                let x = frame_rect.left() + frame_rect.width() * st.swipe;
                if let (Some(t), Some(r)) = (tex(1), pic_rect(1)) {
                    let clip = Rect::from_min_max(Pos2::new(x.max(view.left()), view.top()), view.max).intersect(view.shrink(1.0));
                    if clip.width() > 0.0 {
                        painter.with_clip_rect(clip).image(t, r, full, Color32::WHITE);
                    }
                }
                let top = frame_rect.top().max(view.top());
                let bottom = frame_rect.bottom().min(view.bottom());
                painter.line_segment([Pos2::new(x, top), Pos2::new(x, bottom)], Stroke::new(2.0, pal.accent));
                let handle = Pos2::new(x, (top + bottom) / 2.0);
                painter.circle_filled(handle, 11.0, pal.accent);
                painter.text(handle, Align2::CENTER_CENTER, "◀▶", FontId::proportional(9.0), Color32::WHITE);
                label(&painter, *view, "Old", &pal);
                let r = painter.layout_no_wrap("New".into(), FontId::proportional(12.0), Color32::WHITE);
                let pos = Pos2::new(view.right() - r.size().x - 18.0, view.top() + 8.0);
                painter.rect_filled(Rect::from_min_size(pos - Vec2::new(6.0, 3.0), r.size() + Vec2::new(12.0, 6.0)), CornerRadius::same(4), Color32::from_black_alpha(160));
                painter.galley(pos, r, Color32::WHITE);
            }
            (MediaCompare::Onion, _) => {
                if let (Some(t), Some(r)) = (tex(0), pic_rect(0)) {
                    painter.image(t, r, full, Color32::WHITE);
                }
                if let (Some(t), Some(r)) = (tex(1), pic_rect(1)) {
                    painter.image(t, r, full, Color32::WHITE.gamma_multiply(st.onion));
                }
                label(&painter, *view, &format!("New at {:.0} %", st.onion * 100.0), &pal);
            }
            (MediaCompare::Difference, _) => {
                if let Some(t) = st.tex[2].as_ref() {
                    painter.image(t.id(), frame_rect, full, Color32::WHITE);
                }
                if let Some(d) = &st.diff {
                    if let Some([x, y, w, h]) = d.bbox {
                        let r = Rect::from_min_size(lay.origin + Vec2::new(x as f32, y as f32) * lay.scale, Vec2::new(w as f32, h as f32) * lay.scale);
                        painter.rect_stroke(r.expand(2.0), CornerRadius::same(2), Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.7)), StrokeKind::Outside);
                    }
                }
                label(&painter, *view, "Changed pixels", &pal);
            }
            _ => {}
        }
        if mode != MediaCompare::Difference && cx.settings.media_highlight {
            outline_changes(st, &painter, &lay);
        }
        if let Some(p) = resp.hover_pos() {
            let (x, y) = lay.to_image(p);
            if x >= 0.0 && y >= 0.0 && x < frame.x && y < frame.y {
                st.hover = Some((x as u32, y as u32));
            }
        }
    }
}

fn label(painter: &egui::Painter, view: Rect, text: &str, _pal: &Palette) {
    let g = painter.layout_no_wrap(text.to_string(), FontId::proportional(12.0), Color32::WHITE);
    let pos = view.left_top() + Vec2::new(14.0, 8.0);
    painter.rect_filled(Rect::from_min_size(pos - Vec2::new(6.0, 3.0), g.size() + Vec2::new(12.0, 6.0)), CornerRadius::same(4), Color32::from_black_alpha(160));
    painter.galley(pos, g, Color32::WHITE);
}

fn outline_changes(st: &MediaState, painter: &egui::Painter, lay: &Layout) {
    let Some(d) = &st.diff else { return };
    if d.changed == 0 || st.pics.iter().any(|p| p.is_none()) {
        return;
    }
    let color = Color32::from_rgb(crate::media::CHANGED[0], crate::media::CHANGED[1], crate::media::CHANGED[2]);
    let to_rect = |[x, y, w, h]: [u32; 4]| Rect::from_min_size(lay.origin + Vec2::new(x as f32, y as f32) * lay.scale, Vec2::new(w as f32, h as f32) * lay.scale);
    if d.regions.len() > 300 {
        // changes everywhere: one frame around all of them
        if let Some(b) = d.bbox {
            painter.rect_stroke(to_rect(b).expand(1.0), CornerRadius::same(2), Stroke::new(1.5, color), StrokeKind::Outside);
        }
        return;
    }
    for r in &d.regions {
        let r = to_rect(*r);
        painter.rect_filled(r, CornerRadius::ZERO, color.gamma_multiply(0.12));
        painter.rect_stroke(r, CornerRadius::ZERO, Stroke::new(1.0, color.gamma_multiply(0.9)), StrokeKind::Outside);
    }
}

fn backdrop(painter: &egui::Painter, r: Rect, kind: MediaBackdrop, ctx: &egui::Context) {
    match kind {
        MediaBackdrop::Dark => {
            painter.rect_filled(r, CornerRadius::ZERO, Color32::from_gray(40));
        }
        MediaBackdrop::Light => {
            painter.rect_filled(r, CornerRadius::ZERO, Color32::from_gray(245));
        }
        MediaBackdrop::Checker => {
            let tex = ctx.memory_mut(|m| m.data.get_temp::<TextureHandle>(egui::Id::unique("media_checker")));
            let tex = tex.unwrap_or_else(|| {
                let (a, b) = (Color32::from_gray(204), Color32::from_gray(160));
                let img = egui::ColorImage::new([2, 2], vec![a, b, b, a]);
                let t = ctx.load_texture("media-checker", img, TextureOptions { wrap_mode: egui::TextureWrapMode::Repeat, ..TextureOptions::NEAREST });
                ctx.memory_mut(|m| m.data.insert_temp(egui::Id::unique("media_checker"), t.clone()));
                t
            });
            // 8 screen pixels per square
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(r.width() / 16.0, r.height() / 16.0));
            painter.image(tex.id(), r, uv, Color32::WHITE);
        }
    }
}

fn interact(st: &mut MediaState, ui: &Ui, resp: &egui::Response, view: Rect, lay: &Layout, mode: MediaCompare) {
    if resp.double_clicked() {
        if st.fit {
            st.fit = false;
            st.zoom = 1.0;
        } else {
            st.fit = true;
        }
        st.pan = Vec2::ZERO;
        return;
    }
    let frame = st.frame_size();
    let frame_rect = lay.rect(frame.x as u32, frame.y as u32);
    if mode == MediaCompare::Swipe {
        let x = frame_rect.left() + frame_rect.width() * st.swipe;
        if resp.drag_started() {
            st.dragging_swipe = resp.interact_pointer_pos().map(|p| (p.x - x).abs() < 14.0).unwrap_or(false);
        }
        if let Some(p) = resp.hover_pos() {
            if (p.x - x).abs() < 14.0 || st.dragging_swipe {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
        }
        if st.dragging_swipe {
            if let Some(p) = resp.interact_pointer_pos() {
                st.swipe = ((p.x - frame_rect.left()) / frame_rect.width().max(1.0)).clamp(0.0, 1.0);
            }
            if resp.drag_stopped() {
                st.dragging_swipe = false;
            }
            return;
        }
    }
    if resp.dragged() {
        if st.fit {
            st.fit = false;
        }
        st.pan += resp.drag_delta();
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    if resp.hovered() {
        let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        let f = if (pinch - 1.0).abs() > 1e-4 { pinch } else { (scroll * 0.0025).exp() };
        if (f - 1.0).abs() > 1e-4 {
            if let Some(p) = resp.hover_pos() {
                let old = lay.scale;
                let new = (old * f).clamp(0.02, 64.0);
                st.fit = false;
                st.zoom = new;
                // keep the image point under the pointer in place
                let origin = p - (p - lay.origin) * (new / old);
                let centered = view.center() - frame * new / 2.0;
                st.pan = origin - centered;
            }
        }
    }
}

fn status(st: &MediaState, ui: &mut Ui, pal: &Palette) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{:.0} %", st.zoom * 100.0)).color(pal.text_weak).size(11.5));
        ui.label(RichText::new("· wheel: zoom · drag: move · double-click: fit / 1:1").color(pal.text_weak).size(11.0));
        let Some((x, y)) = st.hover else { return };
        ui.separator();
        ui.label(RichText::new(format!("x {x}  y {y}")).monospace().size(11.5));
        for (i, name) in [(0usize, "old"), (1, "new")] {
            let px = st.pics[i].as_ref().and_then(|p| p.pixel(x, y));
            ui.label(RichText::new(name).color(pal.text_weak).size(11.5));
            match px {
                Some([r, g, b, a]) => {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                    ui.painter().rect_filled(rect, CornerRadius::same(2), Color32::from_rgba_unmultiplied(r, g, b, a));
                    ui.painter().rect_stroke(rect, CornerRadius::same(2), Stroke::new(1.0, pal.border), StrokeKind::Inside);
                    ui.label(RichText::new(format!("#{r:02X}{g:02X}{b:02X}{a:02X}")).monospace().size(11.5));
                }
                None => {
                    ui.label(RichText::new("—").color(pal.text_weak));
                }
            }
        }
        let same = st.pics[0].as_ref().and_then(|p| p.pixel(x, y)) == st.pics[1].as_ref().and_then(|p| p.pixel(x, y));
        if !same {
            ui.label(RichText::new("changed").color(Color32::from_rgb(crate::media::CHANGED[0], crate::media::CHANGED[1], crate::media::CHANGED[2])).size(11.5));
        }
    });
}

// ------------------------------------------------------------------ video

fn fmt_time(t: f64) -> String {
    let t = t.max(0.0);
    let m = (t / 60.0).floor();
    format!("{:02}:{:06.3}", m as u64, t - m * 60.0)
}

/// Video properties side by side; returns false when frames cannot be compared (no ffmpeg).
fn video_panel(st: &mut MediaState, ui: &mut Ui, cx: &mut Ctx) -> bool {
    let pal = cx.pal;
    let Some(v) = st.video.as_ref() else { return false };
    if v.ffmpeg.is_none() {
        let mut retry = false;
        ui.add_space(12.0);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(RichText::new(format!("{} ffmpeg is needed to compare video frames", icon::INFO)).strong());
            ui.label(RichText::new("FalconGit uses the ffmpeg installed on this computer (it is not bundled). Install it and keep it on the PATH, or give its location here:").color(pal.text_weak));
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut cx.settings.ffmpeg_path).hint_text(if cfg!(windows) { r"C:\ffmpeg\bin\ffmpeg.exe" } else { "/usr/bin/ffmpeg" }).desired_width(320.0));
                if ui.button("Browse…").clicked() {
                    if let Some(p) = rfd::FileDialog::new().set_title("ffmpeg").pick_file() {
                        cx.settings.ffmpeg_path = p.to_string_lossy().to_string();
                    }
                }
                if ui.button("Retry").clicked() {
                    retry = true;
                }
                if ui.link("Download ffmpeg").clicked() {
                    cx.actions.push(crate::app::Action::OpenUrl("https://ffmpeg.org/download.html".into()));
                }
            });
        });
        if retry {
            st.gen = 0;
        }
        return false;
    }
    if let Some(e) = &v.probe_error {
        ui.label(RichText::new(format!("{} {e}", icon::WARN)).color(pal.warn));
    }
    if v.ffprobe.is_none() {
        ui.label(RichText::new(format!("{} ffprobe was not found next to ffmpeg: video properties are not available", icon::WARN)).color(pal.warn));
    }
    egui::CollapsingHeader::new(RichText::new("Video properties").strong()).id_salt("video_props").default_open(true).show(ui, |ui| {
        type Row = (&'static str, fn(&VideoInfo) -> String);
        let rows: [Row; 8] = [
            ("Duration", |i| fmt_time(i.duration)),
            ("Resolution", |i| format!("{}×{}", i.width, i.height)),
            ("Frame rate", |i| format!("{:.3} fps", i.fps)),
            ("Frames", |i| if i.frames > 0 { i.frames.to_string() } else { "—".into() }),
            ("Codec", |i| format!("{} ({})", i.codec, i.pix_fmt)),
            ("Bitrate", |i| if i.bitrate > 0 { format!("{:.0} kb/s", i.bitrate as f64 / 1000.0) } else { "—".into() }),
            ("Audio", |i| if i.audio.is_empty() { "none".into() } else { i.audio.clone() }),
            ("Container", |i| i.container.clone()),
        ];
        egui::Grid::new("video_props_grid").num_columns(3).spacing([18.0, 3.0]).striped(true).show(ui, |ui| {
            ui.label("");
            ui.label(RichText::new("Old").strong());
            ui.label(RichText::new("New").strong());
            ui.end_row();
            for (name, f) in &rows {
                let a = v.info[0].as_ref().map(*f);
                let b = v.info[1].as_ref().map(*f);
                let differs = a.is_some() && b.is_some() && a != b;
                ui.label(RichText::new(*name).color(pal.text_weak));
                ui.label(a.unwrap_or_else(|| "—".into()));
                ui.label(RichText::new(b.unwrap_or_else(|| "—".into())).color(if differs { pal.warn } else { pal.text }));
                ui.end_row();
            }
        });
    });
    true
}

fn timeline(st: &mut MediaState, ui: &mut Ui, cx: &mut Ctx, path: &str, tab_id: u64) {
    let pal = cx.pal;
    let tolerance = cx.settings.media_tolerance;
    let Some(v) = st.video.as_mut() else { return };
    let duration = v.duration.max(0.0);
    let step = v.info.iter().flatten().map(|i| i.fps).find(|f| *f > 0.0).map(|f| 1.0 / f).unwrap_or(1.0 / 30.0);
    let mut seek: Option<f64> = None;
    let mut scan = false;
    ui.horizontal(|ui| {
        if ui.small_button("⏮").on_hover_text("Start").clicked() {
            seek = Some(0.0);
        }
        if ui.small_button("◀").on_hover_text("Previous frame").clicked() {
            seek = Some(v.time - step);
        }
        let w = (ui.available_width() - 260.0).max(120.0);
        ui.spacing_mut().slider_width = w;
        let mut t = v.time;
        let r = ui.add(egui::Slider::new(&mut t, 0.0..=duration.max(0.001)).show_value(false));
        if r.changed() {
            v.time = t;
        }
        if r.drag_stopped() || (r.changed() && !r.dragged()) {
            seek = Some(t);
        }
        if ui.small_button("▶").on_hover_text("Next frame").clicked() {
            seek = Some(v.time + step);
        }
        if ui.small_button("⏭").on_hover_text("End").clicked() {
            seek = Some((duration - step).max(0.0));
        }
        ui.label(RichText::new(format!("{} / {}", fmt_time(v.time), fmt_time(duration))).monospace().size(11.5));
        if v.frame_loading {
            ui.spinner();
        }
    });
    // where the videos differ: one bar per sample, taller and redder where more pixels change
    ui.horizontal(|ui| {
        let bar_w = (ui.available_width() - 190.0).max(120.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(bar_w, 18.0), Sense::click());
        ui.painter().rect_filled(rect, CornerRadius::same(3), pal.panel_alt);
        if let Some(scan) = &v.scan {
            let n = scan.len().max(1) as f32;
            let color = Color32::from_rgb(crate::media::CHANGED[0], crate::media::CHANGED[1], crate::media::CHANGED[2]);
            for (i, &d) in scan.iter().enumerate() {
                if d <= 0.0005 {
                    continue;
                }
                let x0 = rect.left() + rect.width() * i as f32 / n;
                let x1 = rect.left() + rect.width() * (i + 1) as f32 / n;
                let h = rect.height() * (0.25 + 0.75 * d.sqrt().min(1.0));
                let r = Rect::from_min_max(Pos2::new(x0, rect.bottom() - h), Pos2::new(x1.max(x0 + 1.0), rect.bottom()));
                ui.painter().rect_filled(r, CornerRadius::ZERO, color.gamma_multiply(0.35 + 0.65 * d.sqrt().min(1.0)));
            }
            if scan.iter().all(|d| *d <= 0.0005) {
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, "no visible difference found", FontId::proportional(10.5), pal.success);
            }
        } else {
            let t = if v.scanning { "scanning both videos…" } else { "scan to see where the videos differ" };
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, t, FontId::proportional(10.5), pal.text_weak);
        }
        if duration > 0.0 {
            let x = rect.left() + rect.width() * (v.time / duration) as f32;
            ui.painter().line_segment([Pos2::new(x, rect.top() - 2.0), Pos2::new(x, rect.bottom() + 2.0)], Stroke::new(2.0, pal.accent));
        }
        if let Some(p) = resp.interact_pointer_pos() {
            if resp.clicked() && duration > 0.0 {
                seek = Some(((p.x - rect.left()) / rect.width()) as f64 * duration);
            }
        }
        resp.on_hover_text("Click to go to this moment");
        let label = if v.scan.is_some() { "Scan again" } else { "Scan for differences" };
        if ui.add_enabled(!v.scanning, egui::Button::new(label)).on_hover_text("Compares both videos at regular intervals to show where they differ").clicked() {
            scan = true;
        }
        if let Some(e) = v.scan_error.as_ref() {
            ui.label(RichText::new(icon::WARN).color(pal.warn)).on_hover_text(e);
        }
        if let Some(e) = v.frame_error.as_ref() {
            ui.label(RichText::new(icon::WARN).color(pal.warn)).on_hover_text(e);
        }
    });
    if scan {
        start_scan(st, path.to_string(), tab_id, cx);
    }
    if let Some(t) = seek {
        let t = t.clamp(0.0, duration.max(0.0));
        if let Some(v) = st.video.as_mut() {
            v.time = t;
        }
    }
    // read the frames of the chosen moment (one request at a time)
    let want = st.video.as_ref().filter(|v| !v.frame_loading && v.frame_time.map(|f| (f - v.time).abs() > 1e-4).unwrap_or(true) && !ui.input(|i| i.pointer.any_down())).map(|v| v.time);
    if let Some(t) = want {
        start_frame(st, path.to_string(), tab_id, t, tolerance, cx);
    }
}
