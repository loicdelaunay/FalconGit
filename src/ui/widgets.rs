//! Shared widgets and helpers.

use crate::app::{ToastKind, Toasts};
use crate::git::ChangeKind;
use crate::settings::DateStyle;
use crate::theme::{self, Palette};
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

#[allow(dead_code)]
pub mod icon {
    //! Material Symbols Rounded codepoints (font embedded in assets/).
    pub const UNDO: &str = "\u{f0166}";
    pub const REDO: &str = "\u{f015a}";
    pub const PULL: &str = "\u{f1090}";
    pub const PUSH: &str = "\u{f109b}";
    pub const BRANCH: &str = "\u{f0bac}";
    pub const STASH: &str = "\u{f0149}";
    pub const POP: &str = "\u{f0169}";
    pub const TERMINAL: &str = "\u{f0b8e}";
    pub const SEARCH: &str = "\u{f0f7a}";
    pub const SETTINGS: &str = "\u{f08b8}";
    pub const FOLDER: &str = "\u{f02c7}";
    pub const FOLDER_OPEN: &str = "\u{f02c8}";
    pub const COMPUTER: &str = "\u{f031e}";
    pub const CLOUD: &str = "\u{f115c}";
    pub const TAG: &str = "\u{f105b}";
    pub const CHECK: &str = "\u{f0668}";
    pub const CROSS: &str = "\u{f05cd}";
    pub const PLUS: &str = "\u{f0145}";
    pub const MINUS: &str = "\u{f015b}";
    pub const FETCH: &str = "\u{f0627}";
    pub const PR: &str = "\u{f0b98}";
    pub const ISSUE: &str = "\u{f039e}";
    pub const SUBMODULE: &str = "\u{f01a1}";
    pub const WORKTREE: &str = "\u{f097a}";
    pub const WARN: &str = "\u{f1083}";
    pub const INFO: &str = "\u{f088e}";
    pub const COPY: &str = "\u{f014d}";
    pub const FILE: &str = "\u{f0873}";
    pub const HISTORY: &str = "\u{f08b3}";
    pub const BLAME: &str = "\u{f10d3}";
    pub const EYE: &str = "\u{f08f4}";
    pub const EYE_OFF: &str = "\u{f08f5}";
    pub const LOCK: &str = "\u{f0899}";
    pub const PENCIL: &str = "\u{f1097}";
    pub const COMMAND: &str = "\u{f0ae7}";
    pub const LINK: &str = "\u{f0250}";
    pub const TRASH: &str = "\u{f092e}";
    pub const EXPAND: &str = "\u{f05cf}";
    pub const CHEVRON: &str = "\u{f05cc}";
    pub const REFRESH: &str = "\u{f05d5}";
    pub const DRAG: &str = "\u{f0945}";
    pub const UP: &str = "\u{f0316}";
    pub const DOWN: &str = "\u{f0313}";
    pub const MORE: &str = "\u{f05d3}";
    pub const LOG: &str = "\u{f0f6e}";
    pub const SOLO: &str = "\u{f0837}";
    pub const UNSOLO: &str = "\u{f0836}";
    pub const HEAD: &str = "\u{f05c8}";
    pub const TUNE: &str = "\u{f0429}";
    pub const LOAD_MORE: &str = "\u{f0ad0}";
    pub const PENDING: &str = "\u{f0fd6}";
    pub const NEW_REPO: &str = "\u{f02cc}";
    pub const CLONE: &str = "\u{f1090}";
    pub const MERGE: &str = "\u{f00b3}";
    pub const COMMIT: &str = "\u{f0af5}";
    pub const OPEN: &str = "\u{f089e}";
    pub const CHECK_CIRCLE: &str = "\u{f10be}";
    pub const ERROR: &str = "\u{f18b6}";
    pub const DOCK_LEFT: &str = "\u{f17e5}";
    pub const MENU_OPEN: &str = "\u{f09bd}";
    pub const MENU: &str = "\u{f05d2}";
    pub const DOT: &str = "•";
}

pub fn relative_time(ts: i64) -> String {
    let now = chrono::Utc::now().timestamp();
    let d = now - ts;
    if d < 0 {
        return "in the future".into();
    }
    let (n, unit) = if d < 60 {
        return "just now".into();
    } else if d < 3600 {
        (d / 60, "minute")
    } else if d < 86400 {
        (d / 3600, "hour")
    } else if d < 86400 * 30 {
        (d / 86400, "day")
    } else if d < 86400 * 365 {
        (d / (86400 * 30), "month")
    } else {
        (d / (86400 * 365), "year")
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

pub fn absolute_time(ts: i64) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_opt(ts, 0) {
        chrono::LocalResult::Single(t) => t.format("%Y-%m-%d %H:%M").to_string(),
        _ => String::new(),
    }
}

pub fn format_time(ts: i64, style: DateStyle) -> String {
    match style {
        DateStyle::Relative => relative_time(ts),
        DateStyle::Absolute => absolute_time(ts),
        DateStyle::Iso => {
            use chrono::TimeZone;
            match chrono::Local.timestamp_opt(ts, 0) {
                chrono::LocalResult::Single(t) => t.to_rfc3339(),
                _ => String::new(),
            }
        }
    }
}

pub fn full_time(ts: i64, offset_min: i32) -> String {
    use chrono::TimeZone;
    let off = chrono::FixedOffset::east_opt(offset_min * 60).unwrap_or(chrono::FixedOffset::east_opt(0).unwrap());
    match off.timestamp_opt(ts, 0) {
        chrono::LocalResult::Single(t) => t.format("%a %d %b %Y %H:%M:%S %z").to_string(),
        _ => String::new(),
    }
}

pub fn paint_avatar(painter: &egui::Painter, center: Pos2, radius: f32, name: &str, email: &str) {
    if let Some(tex) = crate::avatars::get(painter.ctx(), email) {
        let rect = egui::Rect::from_center_size(center, Vec2::splat(radius * 2.0));
        let r = radius.round().clamp(0.0, 255.0) as u8;
        painter.add(egui::epaint::RectShape::filled(rect, CornerRadius::same(r), Color32::WHITE).with_texture(tex.id(), egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0))));
        return;
    }
    let color = theme::avatar_color(if email.is_empty() { name } else { email });
    painter.circle_filled(center, radius, color);
    let text = theme::initials(name);
    painter.text(center, Align2::CENTER_CENTER, text, crate::theme::medium(radius * 0.8), Color32::WHITE);
}

pub fn avatar(ui: &mut Ui, size: f32, name: &str, email: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_avatar(ui.painter(), rect.center(), size / 2.0, name, email);
    resp.on_hover_text(format!("{name} <{email}>"))
}

pub fn change_color(kind: ChangeKind, pal: &Palette) -> Color32 {
    match kind {
        ChangeKind::Added | ChangeKind::Untracked | ChangeKind::Copied => pal.success,
        ChangeKind::Deleted => pal.error,
        ChangeKind::Conflicted => pal.warn,
        ChangeKind::Renamed | ChangeKind::Typechange => Color32::from_rgb(0x5b, 0x9b, 0xf5),
        ChangeKind::Modified => Color32::from_rgb(0xe0, 0xa4, 0x3c),
        ChangeKind::Unchanged => pal.text_weak,
    }
}

/// Coloured pill "<icon> <text>" painted from `left_center`; returns its rect.
pub fn paint_count_pill(painter: &egui::Painter, left_center: Pos2, ic: &str, text: &str, color: Color32, pal: &Palette) -> Rect {
    let font = FontId::proportional(11.5);
    let g = painter.layout_no_wrap(format!("{ic} {text}"), font, color);
    let size = Vec2::new(g.size().x + 14.0, 18.0);
    let rect = Rect::from_min_size(Pos2::new(left_center.x, left_center.y - size.y / 2.0), size);
    let fill = if pal.dark { color.gamma_multiply(0.20) } else { color.gamma_multiply(0.14) };
    painter.rect_filled(rect, CornerRadius::same(9), fill);
    painter.rect_stroke(rect, CornerRadius::same(9), Stroke::new(1.0, color.gamma_multiply(0.55)), StrokeKind::Inside);
    painter.galley(Pos2::new(rect.left() + 7.0, rect.center().y - g.size().y / 2.0), g, color);
    rect
}

/// Coloured pill laid out as a widget (see [`paint_count_pill`]).
pub fn count_pill(ui: &mut Ui, ic: &str, text: &str, color: Color32, pal: &Palette) -> Response {
    let w = ui.fonts_mut(|f| f.layout_no_wrap(format!("{ic} {text}"), FontId::proportional(11.5), color).size().x) + 14.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 20.0), Sense::hover());
    paint_count_pill(ui.painter(), rect.left_center(), ic, text, color, pal);
    resp
}

/// Number of modified / added / deleted files (each path counted once).
pub fn change_counts<'a>(files: impl Iterator<Item = &'a crate::git::FileChange>) -> (usize, usize, usize) {
    let mut seen = std::collections::HashSet::new();
    let (mut m, mut a, mut d) = (0, 0, 0);
    for f in files {
        if !seen.insert(f.path.as_str()) {
            continue;
        }
        match f.kind {
            ChangeKind::Modified | ChangeKind::Renamed | ChangeKind::Typechange | ChangeKind::Conflicted => m += 1,
            ChangeKind::Added | ChangeKind::Untracked | ChangeKind::Copied => a += 1,
            ChangeKind::Deleted => d += 1,
            ChangeKind::Unchanged => {}
        }
    }
    (m, a, d)
}

/// Small coloured badge with the change letter.
pub fn change_badge(ui: &mut Ui, kind: ChangeKind, pal: &Palette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::hover());
    if kind == ChangeKind::Unchanged {
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon::FILE, FontId::proportional(13.0), pal.text_weak);
        return;
    }
    let c = change_color(kind, pal);
    ui.painter().rect_filled(rect.shrink(1.0), CornerRadius::same(3), c.gamma_multiply(0.25));
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, kind.letter(), FontId::monospace(11.0), c);
}

/// GitKraken-like toolbar button: icon above a small label.
pub fn tool_button(ui: &mut Ui, icon: &str, label: &str, enabled: bool, pal: &Palette) -> Response {
    tool_button_progress(ui, icon, label, enabled, None, pal)
}

/// Fraction (0..1) of a progress text: its last percentage ("Receiving objects:  45% (9/20)"),
/// or else its last "done/total" count ("Pushing: 2/3 objects").
pub fn progress_fraction(text: &str) -> Option<f32> {
    let num_before = |end: usize| -> Option<f32> {
        let start = text[..end].rfind(|c: char| !c.is_ascii_digit()).map_or(0, |i| i + 1);
        text[start..end].parse::<f32>().ok()
    };
    if let Some(i) = text.rfind('%') {
        if let Some(p) = num_before(i) {
            return Some((p / 100.0).clamp(0.0, 1.0));
        }
    }
    let slash = text.rfind('/')?;
    let done = num_before(slash)?;
    let rest = &text[slash + 1..];
    let total: f32 = rest[..rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len())].parse().ok()?;
    (total > 0.0).then(|| (done / total).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    #[test]
    fn progress_fraction() {
        use super::progress_fraction as f;
        assert_eq!(f("Receiving objects:  45% (9/20)"), Some(0.45));
        assert_eq!(f("Pushing: 2/4 objects (0.0 KiB)"), Some(0.5));
        assert_eq!(f("Resolving deltas"), None);
        assert_eq!(f("a/b"), None);
        assert_eq!(f(""), None);
    }
}

/// Circular progress indicator: an arc of `fraction` of the circle, or a spinning arc when the
/// progress is unknown. Keeps the UI repainting while it is shown.
pub fn progress_ring(ui: &Ui, center: Pos2, radius: f32, fraction: Option<f32>, color: Color32, pal: &Palette) {
    let painter = ui.painter();
    let width = (radius * 0.28).clamp(1.5, 3.0);
    painter.circle_stroke(center, radius, Stroke::new(width, pal.text_weak.gamma_multiply(0.25)));
    let t = ui.input(|i| i.time) as f32;
    let (start, sweep) = match fraction {
        Some(f) => (-std::f32::consts::FRAC_PI_2, (f.max(0.02)) * std::f32::consts::TAU),
        None => (t * 5.0, (1.3 + (t * 2.2).sin() * 0.9) * 1.0),
    };
    let n = ((sweep / std::f32::consts::TAU) * 48.0).ceil().max(3.0) as usize;
    let pts: Vec<Pos2> = (0..=n).map(|k| {
        let a = start + sweep * k as f32 / n as f32;
        center + Vec2::new(a.cos(), a.sin()) * radius
    }).collect();
    painter.add(egui::Shape::line(pts, Stroke::new(width, color)));
    ui.ctx().request_repaint();
}

/// Tool bar button; with `progress` (Some(fraction or None)), the icon is replaced by a
/// circular progress indicator while the action runs.
pub fn tool_button_progress(ui: &mut Ui, icon: &str, label: &str, enabled: bool, progress: Option<Option<f32>>, pal: &Palette) -> Response {
    let size = Vec2::new(56.0, 44.0);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let hovered = resp.hovered() && enabled;
    if hovered {
        ui.painter().rect_filled(rect, CornerRadius::same(5), pal.hover.gamma_multiply(2.0));
    }
    let color = if enabled { pal.text } else { pal.text_weak.gamma_multiply(0.6) };
    match progress {
        Some(f) => progress_ring(ui, rect.center_top() + Vec2::new(0.0, 14.0), 7.5, f, pal.accent, pal),
        None => {
            ui.painter().text(rect.center_top() + Vec2::new(0.0, 14.0), Align2::CENTER_CENTER, icon, FontId::proportional(18.0), color);
        }
    }
    ui.painter().text(rect.center_bottom() - Vec2::new(0.0, 9.0), Align2::CENTER_CENTER, label, FontId::proportional(11.0), color);
    if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp }
}

pub fn small_icon_button(ui: &mut Ui, icon: &str, tooltip: &str) -> Response {
    ui.add(egui::Button::new(RichText::new(icon).size(12.0)).small().frame(false)).on_hover_text(tooltip)
}

pub const SIDEBAR_ROW_H: f32 = 26.0;
pub const SECTION_H: f32 = 32.0;

/// Collapsible section header used in the left panel (GitKraken style):
/// chevron, icon, upper-case label and a count aligned on the right.
/// `title` may start with an icon followed by two spaces ("<icon>  LOCAL").
pub fn section_header(ui: &mut Ui, title: &str, count: usize, collapsed: bool, pal: &Palette) -> Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, SECTION_H), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect.shrink2(Vec2::new(4.0, 1.0)), CornerRadius::same(6), pal.hover);
    }
    let (ic, label) = match title.split_once("  ") {
        Some((i, l)) if i.chars().count() == 1 => (i, l),
        _ => ("", title),
    };
    let cy = rect.center().y;
    let chevron = if collapsed { icon::CHEVRON } else { icon::EXPAND };
    ui.painter().text(egui::pos2(rect.left() + 14.0, cy), Align2::CENTER_CENTER, chevron, FontId::proportional(15.0), pal.text_weak);
    if !ic.is_empty() {
        ui.painter().text(egui::pos2(rect.left() + 34.0, cy), Align2::CENTER_CENTER, ic, FontId::proportional(16.0), pal.text);
    }
    let lx = if ic.is_empty() { rect.left() + 26.0 } else { rect.left() + 48.0 };
    ui.painter().text(egui::pos2(lx, cy), Align2::LEFT_CENTER, label.to_uppercase(), crate::theme::medium(12.5), pal.text);
    if count > 0 {
        ui.painter().text(rect.right_center() - Vec2::new(14.0, 0.0), Align2::RIGHT_CENTER, count.to_string(), crate::theme::medium(12.0), pal.accent);
    }
    resp
}

/// Round icon button drawn at `center` (used on hover in headers and rows).
pub fn hover_icon_button(ui: &mut Ui, center: Pos2, id: egui::Id, ic: &str, tip: &str, pal: &Palette) -> Response {
    let r = egui::Rect::from_center_size(center, Vec2::splat(22.0));
    let b = ui.interact(r, id, Sense::click()).on_hover_text(tip);
    if b.hovered() {
        ui.painter().circle_filled(r.center(), 11.0, pal.accent.gamma_multiply(0.25));
    }
    ui.painter().text(r.center(), Align2::CENTER_CENTER, ic, FontId::proportional(16.0), if b.hovered() { pal.accent } else { pal.text });
    b.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// iOS-like switch followed by a label; the whole row is clickable. Returns the response of
/// the row (`changed()` when the value flipped).
pub fn toggle_switch(ui: &mut Ui, on: &mut bool, label: &str, pal: &Palette) -> Response {
    let font = FontId::proportional(13.0);
    let text_w = ui.fonts_mut(|f| f.layout_no_wrap(label.to_string(), font.clone(), pal.text).size().x);
    let (w, h) = (30.0, 16.0);
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(w + 8.0 + text_w, 20.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let track = Rect::from_min_size(Pos2::new(rect.left(), rect.center().y - h / 2.0), Vec2::new(w, h));
    let off_fill = if resp.hovered() { pal.text_weak.gamma_multiply(0.55) } else { pal.text_weak.gamma_multiply(0.4) };
    let fill = off_fill.lerp_to_gamma(pal.accent, t);
    ui.painter().rect_filled(track, CornerRadius::same(8), fill);
    let x = egui::lerp(track.left() + h / 2.0..=track.right() - h / 2.0, t);
    ui.painter().circle_filled(Pos2::new(x, track.center().y), h / 2.0 - 2.0, Color32::WHITE);
    ui.painter().text(Pos2::new(track.right() + 8.0, rect.center().y), Align2::LEFT_CENTER, label, font, pal.text);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Segmented control (e.g. Path | Tree). Returns true when the value changed.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str, &str)], pal: &Palette) -> bool {
    let mut changed = false;
    egui::Frame::new()
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::same(2))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                for (v, ic, label) in options {
                    let sel = *value == *v;
                    let text = RichText::new(format!("{ic}  {label}")).size(12.5).color(if sel { pal.text } else { pal.text_weak });
                    let b = egui::Button::new(text)
                        .fill(if sel { pal.accent.gamma_multiply(0.28) } else { Color32::TRANSPARENT })
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(5))
                        .min_size(Vec2::new(0.0, 22.0));
                    if ui.add(b).clicked() && !sel {
                        *value = *v;
                        changed = true;
                    }
                }
            });
        });
    changed
}

/// Draws a rounded label ("pill") and returns its rect. Text is truncated to `max_w`.
pub fn paint_pill(painter: &egui::Painter, ui: &Ui, left_center: Pos2, text: &str, icon: &str, color: Color32, max_w: f32, bold: bool) -> Rect {
    let font = FontId::proportional(12.0);
    let label = if icon.is_empty() { text.to_string() } else { format!("{icon} {text}") };
    let galley = ui.fonts_mut(|f| f.layout_no_wrap(label.clone(), font.clone(), Color32::WHITE));
    let mut w = galley.size().x + 12.0;
    let truncated = w > max_w;
    if truncated {
        w = max_w.max(30.0);
    }
    let rect = Rect::from_min_size(Pos2::new(left_center.x, left_center.y - 9.0), Vec2::new(w, 18.0));
    painter.rect_filled(rect, CornerRadius::same(4), color.gamma_multiply(if bold { 1.0 } else { 0.85 }));
    if bold {
        painter.rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.5, Color32::WHITE.gamma_multiply(0.8)), StrokeKind::Inside);
    }
    let clip = painter.with_clip_rect(rect.shrink2(Vec2::new(5.0, 0.0)).intersect(painter.clip_rect()));
    clip.galley(Pos2::new(rect.left() + 6.0, rect.center().y - galley.size().y / 2.0), galley, Color32::WHITE);
    if truncated {
        painter.text(rect.right_center() - Vec2::new(4.0, 0.0), Align2::RIGHT_CENTER, "…", font, Color32::WHITE);
    }
    rect
}

/// `bottom`: room kept free below the toasts (update card).
pub fn show_toasts(toasts: &mut Toasts, ctx: &egui::Context, pal: &Palette, bottom: f32) {
    if toasts.items.is_empty() {
        return;
    }
    let mut remove = None;
    egui::Area::new(egui::Id::unique("toasts"))
        .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-16.0, -36.0 - bottom))
        .order(egui::Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            ui.set_max_width(420.0);
            for (i, t) in toasts.items.iter().enumerate() {
                let (accent, ic) = match t.kind {
                    ToastKind::Info => (pal.accent, icon::INFO),
                    ToastKind::Success => (pal.success, icon::CHECK),
                    ToastKind::Warning => (pal.warn, icon::WARN),
                    ToastKind::Error => (pal.error, icon::CROSS),
                };
                let r = egui::Frame::new()
                    .fill(pal.panel_alt)
                    .stroke(Stroke::new(1.0, accent))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .shadow(egui::Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(80) })
                    .show(ui, |ui| {
                        ui.set_width(380.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(ic).color(accent).size(15.0));
                            ui.add(egui::Label::new(RichText::new(&t.text).color(pal.text)).wrap());
                        });
                    });
                if r.response.interact(Sense::click()).clicked() {
                    remove = Some(i);
                }
                ui.add_space(6.0);
            }
        });
    if let Some(i) = remove {
        toasts.items.remove(i);
    }
}

pub fn copy_to_clipboard(ui: &Ui, text: impl Into<String>) {
    ui.ctx().copy_text(text.into());
}

/// Builds a nested tree from slash separated paths: returns (depth, name, full path, is_leaf, index).
pub fn path_tree(paths: &[&str]) -> Vec<(usize, String, String, bool, usize)> {
    let mut idx: Vec<usize> = (0..paths.len()).collect();
    idx.sort_by(|a, b| paths[*a].cmp(paths[*b]));
    let mut out = Vec::new();
    let mut prev: Vec<&str> = Vec::new();
    for i in idx {
        let parts: Vec<&str> = paths[i].split('/').collect();
        let dirs = &parts[..parts.len() - 1];
        let mut common = 0;
        while common < dirs.len() && common < prev.len() && dirs[common] == prev[common] {
            common += 1;
        }
        for (d, name) in dirs.iter().enumerate().skip(common) {
            out.push((d, name.to_string(), dirs[..=d].join("/"), false, usize::MAX));
        }
        out.push((dirs.len(), parts[parts.len() - 1].to_string(), paths[i].to_string(), true, i));
        prev = dirs.to_vec();
    }
    out
}

pub fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub fn parent_dir(path: &str) -> &str {
    match path.rfind('/') {
        Some(i) => &path[..i],
        None => "",
    }
}
