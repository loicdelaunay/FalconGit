//! Built-in merge conflict editor.
//!
//! The two sides (current branch and incoming branch) are shown side by side, aligned,
//! with a checkbox per conflict and per line to build the result; the result itself is
//! shown below and stays editable.

use super::widgets::icon;
use super::Ctx;
use crate::app::FalconApp;
use crate::git::conflict::{self, Choice, Segment};
use crate::git::ops::MergeSide;
use crate::tab::{CenterView, Done, MergeToolState, RepoTab, Selection};
use crate::theme::Palette;
use egui::text::LayoutJob;
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};

const LINE_H: f32 = 18.0;
/// x of the text inside a side pane (checkbox + line number before it)
const TEXT_X: f32 = 62.0;

pub fn open(tab: &mut RepoTab, cx: &mut Ctx, path: String) {
    tab.view = CenterView::Merge(Box::new(MergeToolState {
        path: path.clone(),
        segments: vec![],
        choices: vec![],
        output: String::new(),
        output_edited: false,
        origins: vec![],
        origins_key: 0,
        notice: None,
        ours: MergeSide { name: tab.head_branch().unwrap_or("HEAD").to_string(), role: "current branch".into(), commit: None, is_branch: tab.head_branch().is_some() },
        theirs: MergeSide { name: "incoming".into(), role: "incoming".into(), commit: None, is_branch: false },
        binary: false,
        loaded: false,
        error: None,
        current: 0,
        scroll_to: None,
        pane_x: 0.0,
    }));
    let repo_path = tab.path.clone();
    let tab_id = tab.id;
    cx.jobs.spawn(tab_id, move |_| {
        let res = (|| -> anyhow::Result<(Vec<Segment>, bool, (MergeSide, MergeSide))> {
            let repo = git2::Repository::open(&repo_path)?;
            let wd = repo.workdir().ok_or_else(|| anyhow::anyhow!("bare repository"))?;
            let names = crate::git::ops::merge_sides(&repo);
            let sides = crate::git::ops::conflict_sides(&repo, &path)?;
            if sides.binary {
                return Ok((vec![], true, names));
            }
            let text = std::fs::read_to_string(wd.join(&path)).unwrap_or_default();
            let segs = if conflict::has_markers(&text) {
                conflict::parse(&text)
            } else {
                conflict::from_sides(sides.base.as_deref().unwrap_or(""), sides.ours.as_deref().unwrap_or(""), sides.theirs.as_deref().unwrap_or(""))
            };
            Ok((segs, false, names))
        })();
        Box::new(move |app: &mut FalconApp| {
            if let Some(t) = app.tab_mut(tab_id) {
                if let CenterView::Merge(m) = &mut t.view {
                    m.loaded = true;
                    match res {
                        Ok((segs, binary, (ours, theirs))) => {
                            let n = segs.iter().filter(|s| matches!(s, Segment::Conflict { .. })).count();
                            let markers = segs.iter().find_map(|s| match s {
                                Segment::Conflict { ours_label, theirs_label, .. } => Some((ours_label.clone(), theirs_label.clone())),
                                _ => None,
                            });
                            m.ours = side_or_marker(ours, markers.as_ref().map(|x| x.0.as_str()), &m.ours);
                            m.theirs = side_or_marker(theirs, markers.as_ref().map(|x| x.1.as_str()), &m.theirs);
                            m.choices = vec![Choice::Unresolved; n];
                            m.output = conflict::render(&segs, &m.choices);
                            m.segments = segs;
                            m.binary = binary;
                            m.current = 0;
                            m.scroll_to = (n > 0).then_some(0);
                        }
                        Err(e) => m.error = Some(e.to_string()),
                    }
                }
            }
        })
    });
}

/// The name found from the repository state, else the conflict marker label, else `fallback`.
fn side_or_marker(found: MergeSide, marker: Option<&str>, fallback: &MergeSide) -> MergeSide {
    if !found.name.is_empty() {
        return found;
    }
    match marker.map(str::trim).filter(|l| !l.is_empty() && *l != "HEAD") {
        Some(label) => MergeSide { name: label.to_string(), ..found },
        None => MergeSide { name: fallback.name.clone(), is_branch: fallback.is_branch, ..found },
    }
}

/// Colour of the current branch side (ours) and of the incoming side (theirs).
fn side_color(ours: bool, pal: &Palette) -> Color32 {
    match (ours, pal.dark) {
        (true, true) => Color32::from_rgb(0x4c, 0x9a, 0xff),
        (false, true) => Color32::from_rgb(0xb8, 0x80, 0xff),
        (true, false) => Color32::from_rgb(0x1f, 0x6f, 0xe0),
        (false, false) => Color32::from_rgb(0x86, 0x4c, 0xe0),
    }
}

fn tint(c: Color32, alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (alpha * 255.0) as u8)
}

#[derive(Clone, Copy, PartialEq)]
enum Check {
    Off,
    Partial,
    On,
}

/// A small checkbox painted in `color`.
fn paint_check(p: &egui::Painter, center: Pos2, state: Check, color: Color32, pal: &Palette, hovered: bool) {
    let r = Rect::from_center_size(center, Vec2::splat(13.0));
    match state {
        Check::Off => {
            p.rect_filled(r, CornerRadius::same(3), if hovered { tint(color, 0.25) } else { pal.bg });
            p.rect_stroke(r, CornerRadius::same(3), Stroke::new(1.2, if hovered { color } else { pal.text_weak }), egui::StrokeKind::Inside);
        }
        Check::Partial => {
            p.rect_filled(r, CornerRadius::same(3), color);
            p.line_segment([r.left_center() + Vec2::new(3.0, 0.0), r.right_center() - Vec2::new(3.0, 0.0)], Stroke::new(1.8, Color32::WHITE));
        }
        Check::On => {
            p.rect_filled(r, CornerRadius::same(3), color);
            let a = r.left_center() + Vec2::new(3.0, 0.0);
            let b = r.center_bottom() + Vec2::new(-1.0, -3.5);
            let c = r.right_top() + Vec2::new(-3.0, 3.5);
            p.line_segment([a, b], Stroke::new(1.8, Color32::WHITE));
            p.line_segment([b, c], Stroke::new(1.8, Color32::WHITE));
        }
    }
}

fn code_job(text: &str, lang: crate::syntax::Lang, dark: bool, fallback: Color32) -> LayoutJob {
    let font = FontId::monospace(12.5);
    let mut job = LayoutJob::default();
    let body = text.trim_end_matches(['\n', '\r']).replace('\t', "    ");
    if body.is_empty() {
        job.append(" ", 0.0, egui::TextFormat::simple(font, fallback));
        return job;
    }
    for (a, b, c) in crate::syntax::highlight(&body, lang, dark) {
        job.append(&body[a..b], 0.0, egui::TextFormat::simple(font.clone(), c));
    }
    job
}

/// One aligned row of the two side panes.
#[derive(Clone, Copy)]
enum Row {
    /// a line both sides have: (segment, line) and the line numbers of each side
    Common { seg: usize, line: usize, no: (usize, usize) },
    /// title bar of conflict `c`
    Header { c: usize },
    /// a line of conflict `c` on each side: (line index in the side, line number), None = filler
    Pair { seg: usize, c: usize, ours: Option<(usize, usize)>, theirs: Option<(usize, usize)> },
}

fn build_rows(segments: &[Segment]) -> (Vec<Row>, Vec<usize>) {
    let mut rows = Vec::new();
    let mut headers = Vec::new();
    let (mut no_o, mut no_t) = (1usize, 1usize);
    let mut c = 0;
    for (si, s) in segments.iter().enumerate() {
        match s {
            Segment::Common(lines) => {
                for li in 0..lines.len() {
                    rows.push(Row::Common { seg: si, line: li, no: (no_o, no_t) });
                    no_o += 1;
                    no_t += 1;
                }
            }
            Segment::Conflict { ours, theirs, .. } => {
                headers.push(rows.len());
                rows.push(Row::Header { c });
                for k in 0..ours.len().max(theirs.len()).max(1) {
                    let o = (k < ours.len()).then(|| (k, no_o + k));
                    let t = (k < theirs.len()).then(|| (k, no_t + k));
                    rows.push(Row::Pair { seg: si, c, ours: o, theirs: t });
                }
                no_o += ours.len();
                no_t += theirs.len();
                c += 1;
            }
        }
    }
    (rows, headers)
}

fn conflict_sizes(segments: &[Segment]) -> Vec<(usize, usize)> {
    segments
        .iter()
        .filter_map(|s| match s {
            Segment::Conflict { ours, theirs, .. } => Some((ours.len(), theirs.len())),
            _ => None,
        })
        .collect()
}

pub fn show(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx) {
    let pal = cx.pal;
    let mut close = false;
    let mut save: Option<Option<String>> = None;
    let mut take_side: Option<bool> = None;
    // choice changes requested this frame: (conflict index, new choice)
    let mut changes: Vec<(usize, Choice)> = Vec::new();
    let CenterView::Merge(m) = &mut tab.view else { return };
    let n_conflicts = m.choices.len();
    let sizes = conflict_sizes(&m.segments);
    let resolved = m.choices.iter().filter(|c| **c != Choice::Unresolved).count();
    let (oc, tc) = (side_color(true, &pal), side_color(false, &pal));
    let short = |s: &MergeSide| {
        let n: String = s.name.chars().take(28).collect();
        if n.len() < s.name.len() {
            format!("{n}…")
        } else {
            n
        }
    };

    // keyboard: Alt+↓ / Alt+↑ go to the next / previous conflict
    if n_conflicts > 0 {
        let (next, prev) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown), i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowUp)));
        if next || prev {
            m.current = if next { (m.current + 1) % n_conflicts } else { (m.current + n_conflicts - 1) % n_conflicts };
            m.scroll_to = Some(m.current);
        }
    }

    // ------------------------------------------------------------ top bar
    egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
        egui::Sides::new().shrink_left().truncate().show(
            ui,
            |ui| {
                ui.label(RichText::new(icon::WARN).color(pal.warn));
                ui.add(egui::Label::new(RichText::new(&m.path).strong()).truncate()).on_hover_text(&m.path);
                if m.loaded && !m.binary && n_conflicts > 0 {
                    let (txt, col) = if resolved == n_conflicts {
                        (format!("{} all {n_conflicts} conflict(s) resolved", icon::CHECK), pal.success)
                    } else {
                        (format!("{resolved} of {n_conflicts} conflict(s) resolved"), pal.warn)
                    };
                    ui.label(RichText::new(txt).color(col).size(11.5));
                }
            },
            |ui| {
                if ui.button(icon::CROSS).on_hover_text("Close the merge tool").clicked() {
                    close = true;
                }
                let markers = conflict::has_markers(&m.output);
                let ok = m.loaded && !markers && !m.binary;
                if ui
                    .add_enabled(ok, egui::Button::new(RichText::new(format!("{} Save & mark resolved", icon::CHECK)).strong().color(Color32::WHITE)).fill(pal.accent))
                    .on_disabled_hover_text("Conflict markers remain in the output: pick lines for every conflict or edit the output")
                    .clicked()
                {
                    save = Some(Some(m.output.clone()));
                }
                ui.menu_button(icon::MORE, |ui| {
                    for (ours_side, side, color) in [(true, &m.ours, oc), (false, &m.theirs, tc)] {
                        let label = RichText::new(format!("Take everything from {}", short(side))).color(color);
                        if ui.button(label).on_hover_text(format!("Use the {} version of every conflict ({})", side.name, side.role)).clicked() {
                            if m.binary {
                                take_side = Some(ours_side);
                            } else {
                                changes.extend((0..n_conflicts).map(|i| (i, if ours_side { Choice::Ours } else { Choice::Theirs })));
                            }
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui.button("Resolve as deleted").on_hover_text("Delete the file and mark it resolved").clicked() {
                        save = Some(None);
                        ui.close();
                    }
                    if ui.add_enabled(!m.binary, egui::Button::new("Reset all choices")).clicked() {
                        changes.extend((0..n_conflicts).map(|i| (i, Choice::Unresolved)));
                        ui.close();
                    }
                })
                .response
                .on_hover_text("More actions");
                if m.loaded && !m.binary && n_conflicts > 0 {
                    ui.separator();
                    if ui.button(icon::DOWN).on_hover_text("Next conflict (Alt+↓)").clicked() {
                        m.current = (m.current + 1) % n_conflicts;
                        m.scroll_to = Some(m.current);
                    }
                    ui.label(RichText::new(format!("Conflict {} / {n_conflicts}", m.current.min(n_conflicts - 1) + 1)).strong());
                    if ui.button(icon::UP).on_hover_text("Previous conflict (Alt+↑)").clicked() {
                        m.current = (m.current + n_conflicts - 1) % n_conflicts;
                        m.scroll_to = Some(m.current);
                    }
                }
            },
        );
    });

    let scroll_to = m.scroll_to.take();
    if let Some(e) = &m.error {
        ui.label(RichText::new(e).color(pal.error));
    } else if !m.loaded {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| ui.spinner());
    } else if m.binary {
        binary_choice(ui, m, &pal, &mut take_side);
    } else {
        let lang = crate::syntax::lang_for(&m.path);
        egui::Panel::bottom(egui::Id::unique(("merge_out", tab.id)))
            .resizable(true)
            .default_size(ui.available_height() * 0.42)
            .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::same(6)))
            .show(ui, |ui| output_panel(m, ui, &pal, lang, scroll_to));
        side_panes(m, ui, &pal, lang, &sizes, scroll_to, &mut changes);
    }

    // apply the choices to the output, keeping manual edits outside the changed conflicts
    if !changes.is_empty() {
        for (idx, new) in changes {
            if idx >= m.choices.len() || m.choices[idx] == new {
                continue;
            }
            if m.output_edited {
                match conflict::apply_choice(&m.output, &m.segments, &m.choices, idx, new.clone()) {
                    Some(o) => m.output = o,
                    None => {
                        m.choices[idx] = new;
                        m.output = conflict::render(&m.segments, &m.choices);
                        m.output_edited = false;
                        m.notice = Some(format!("Conflict {} was edited by hand and could not be located: the output was rebuilt from the choices.", idx + 1));
                        continue;
                    }
                }
                m.choices[idx] = new;
            } else {
                m.choices[idx] = new;
                m.output = conflict::render(&m.segments, &m.choices);
            }
        }
        ui.ctx().request_repaint();
    }

    let path = m.path.clone();
    if close {
        tab.view = CenterView::Graph;
        tab.selection = Selection::Wip;
    }
    let path_for_next = path.clone();
    if let Some(content) = save {
        tab.op(cx.jobs, "Resolve conflict", move |r, _| {
            crate::git::ops::resolve_conflict(r, &path, content.as_deref())?;
            Ok(Done { message: Some(format!("Resolved {path}")), select_wip: true, ..Default::default() })
        });
        tab.view = CenterView::Graph;
        // continue with the next conflicted file, if any
        tab.pending_merge_tool = Some((std::time::Instant::now(), Some(path_for_next.clone())));
    } else if let Some(ours) = take_side {
        tab.op(cx.jobs, "Resolve conflict", move |r, _| {
            crate::git::ops::resolve_take_side(r, &path, ours)?;
            Ok(Done { message: Some(format!("Resolved {path}")), select_wip: true, ..Default::default() })
        });
        tab.view = CenterView::Graph;
        // continue with the next conflicted file, if any
        tab.pending_merge_tool = Some((std::time::Instant::now(), Some(path_for_next.clone())));
    }
}

/// Binary files: pick one side as a whole.
fn binary_choice(ui: &mut Ui, m: &MergeToolState, pal: &Palette, take_side: &mut Option<bool>) {
    ui.add_space(30.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new("Binary file: keep one of the two versions").strong());
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let w = 260.0;
            ui.add_space((ui.available_width() - 2.0 * w - 16.0).max(0.0) / 2.0);
            for (ours_side, side) in [(true, &m.ours), (false, &m.theirs)] {
                let c = side_color(ours_side, pal);
                egui::Frame::new().fill(tint(c, 0.10)).stroke(Stroke::new(1.0, c)).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
                    ui.set_width(w - 24.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(format!("{} {}", if side.is_branch { icon::BRANCH } else { icon::COMMIT }, side.name)).strong().color(c));
                        ui.label(RichText::new(&side.role).size(11.0).color(pal.text_weak));
                        if let Some(cm) = &side.commit {
                            ui.add(egui::Label::new(RichText::new(cm).size(11.0).color(pal.text_weak)).truncate());
                        }
                        ui.add_space(6.0);
                        if ui.button("Use this version").clicked() {
                            *take_side = Some(ours_side);
                        }
                    });
                });
                ui.add_space(16.0);
            }
        });
    });
}

/// The two sides, aligned, with a checkbox per conflict and per line.
fn side_panes(m: &mut MergeToolState, ui: &mut Ui, pal: &Palette, lang: crate::syntax::Lang, sizes: &[(usize, usize)], scroll_to: Option<usize>, changes: &mut Vec<(usize, Choice)>) {
    let (rows, headers) = build_rows(&m.segments);
    // rows are exactly LINE_H apart (show_rows reads the spacing before laying them out)
    ui.spacing_mut().item_spacing.y = 0.0;
    let full = ui.available_rect_before_wrap();
    let half = (full.width() / 2.0).floor();

    // ---- pane headers: side name, role, commit; checkbox = this side in every conflict
    let (hdr, _) = ui.allocate_exact_size(Vec2::new(full.width(), 34.0), Sense::hover());
    for ours_side in [true, false] {
        let side = if ours_side { &m.ours } else { &m.theirs };
        let color = side_color(ours_side, pal);
        let r = Rect::from_min_size(Pos2::new(hdr.left() + if ours_side { 0.0 } else { half }, hdr.top()), Vec2::new(half - 1.0, hdr.height()));
        let p = ui.painter().with_clip_rect(r);
        p.rect_filled(r, CornerRadius::ZERO, tint(color, 0.14));
        p.rect_filled(Rect::from_min_size(r.left_bottom() - Vec2::new(0.0, 2.0), Vec2::new(r.width(), 2.0)), CornerRadius::ZERO, color);
        let all = m.choices.iter().all(|c| c.has_whole_side(ours_side));
        let any = m.choices.iter().any(|c| c.has_side(ours_side));
        let state = if all && !m.choices.is_empty() { Check::On } else if any { Check::Partial } else { Check::Off };
        let cb = Rect::from_center_size(Pos2::new(r.left() + 16.0, r.center().y), Vec2::splat(22.0));
        let resp = ui.interact(cb, ui.scope_id().with(("merge_side_all", ours_side)), Sense::click()).on_hover_text(if state == Check::On {
            format!("Remove the {} lines from every conflict", side.name)
        } else {
            format!("Add all the {} lines to every conflict", side.name)
        });
        paint_check(&p, cb.center(), state, color, pal, resp.hovered());
        if resp.clicked() {
            for (i, c) in m.choices.iter().enumerate() {
                let (no, nt) = sizes.get(i).copied().unwrap_or_default();
                if (state == Check::On) == c.has_whole_side(ours_side) {
                    changes.push((i, c.toggle_side(ours_side, no, nt)));
                }
            }
        }
        let ic = if side.is_branch { icon::BRANCH } else { icon::COMMIT };
        let x = r.left() + 32.0;
        let name = p.text(Pos2::new(x, r.top() + 10.0), Align2::LEFT_CENTER, format!("{ic} {}", side.name), crate::theme::medium(13.5), color);
        p.text(Pos2::new(name.right() + 8.0, r.top() + 10.0), Align2::LEFT_CENTER, side.role.clone(), FontId::proportional(11.0), pal.text_weak);
        if let Some(c) = &side.commit {
            p.text(Pos2::new(x, r.top() + 25.0), Align2::LEFT_CENTER, c, FontId::proportional(11.0), pal.text_weak);
        }
    }

    // ---- shared horizontal scroll (shift + wheel / trackpad)
    let cw = ui.fonts_mut(|f| f.glyph_width(&FontId::monospace(12.5), 'M'));
    let max_cols = m
        .segments
        .iter()
        .flat_map(|s| match s {
            Segment::Common(l) => l.iter().collect::<Vec<_>>(),
            Segment::Conflict { ours, theirs, .. } => ours.iter().chain(theirs.iter()).collect(),
        })
        .map(|l| l.trim_end().chars().count() + l.matches('\t').count() * 3)
        .max()
        .unwrap_or(0);
    let max_x = (max_cols as f32 * cw + 24.0 - (half - TEXT_X)).max(0.0);
    let body = Rect::from_min_max(Pos2::new(full.left(), hdr.bottom()), full.max);
    let dx = ui.input(|i| i.smooth_scroll_delta().x);
    if dx != 0.0 && ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| body.contains(p)) {
        m.pane_x = (m.pane_x - dx).clamp(0.0, max_x);
        ui.input_mut(|i| i.smooth_scroll_delta.x = 0.0);
    }
    m.pane_x = m.pane_x.clamp(0.0, max_x);
    let bar_h = if max_x > 0.0 { 10.0 } else { 0.0 };

    let shift = m.pane_x;
    let mut scroll = egui::ScrollArea::vertical().id_salt("merge_sides").auto_shrink([false, false]).max_height((body.height() - bar_h).max(LINE_H));
    if let Some(c) = scroll_to.and_then(|c| headers.get(c)) {
        scroll = scroll.vertical_scroll_offset((*c as f32 * LINE_H - 3.0 * LINE_H).max(0.0));
    }
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let mut new_current = None;
    let out = scroll.show_rows(ui, LINE_H, rows.len(), |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let w = ui.available_width();
        let half = (w / 2.0).floor();
        for i in range {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(half * 2.0, LINE_H), Sense::click());
            let clip = ui.clip_rect();
            for ours_side in [true, false] {
                let color = side_color(ours_side, pal);
                let r = Rect::from_min_size(Pos2::new(rect.left() + if ours_side { 0.0 } else { half }, rect.top()), Vec2::new(half - 1.0, LINE_H));
                let p = ui.painter().with_clip_rect(r.intersect(clip));
                let text_clip = Rect::from_min_max(Pos2::new(r.left() + TEXT_X - 4.0, r.top()), r.max).intersect(clip);
                let tp = ui.painter().with_clip_rect(text_clip);
                let hovered = resp.hovered() && pointer.is_some_and(|pp| r.contains(pp));
                match rows[i] {
                    Row::Common { seg, line, no } => {
                        let Segment::Common(lines) = &m.segments[seg] else { continue };
                        let n = if ours_side { no.0 } else { no.1 };
                        p.text(Pos2::new(r.left() + TEXT_X - 10.0, r.center().y), Align2::RIGHT_CENTER, n.to_string(), FontId::monospace(11.0), pal.text_weak.gamma_multiply(0.7));
                        let g = ui.fonts_mut(|f| f.layout_job(code_job(&lines[line], lang, pal.dark, pal.text)));
                        tp.galley_with_override_text_color(Pos2::new(r.left() + TEXT_X - shift, r.center().y - g.size().y / 2.0), g, pal.text_weak);
                    }
                    Row::Header { c } => {
                        let cur = &m.choices[c];
                        let (no, nt) = sizes[c];
                        let state = if cur.has_whole_side(ours_side) { Check::On } else if cur.has_side(ours_side) { Check::Partial } else { Check::Off };
                        p.rect_filled(r, CornerRadius::ZERO, tint(color, if hovered { 0.30 } else { 0.20 }));
                        if c == m.current {
                            p.rect_filled(Rect::from_min_size(r.min, Vec2::new(3.0, LINE_H)), CornerRadius::ZERO, pal.accent);
                        }
                        paint_check(&p, Pos2::new(r.left() + 16.0, r.center().y), state, color, pal, hovered);
                        let n = if ours_side { no } else { nt };
                        let status = if *cur == Choice::Unresolved { ("unresolved", pal.warn) } else { ("resolved", pal.success) };
                        let t = p.text(Pos2::new(r.left() + 30.0, r.center().y), Align2::LEFT_CENTER, format!("Conflict {}", c + 1), crate::theme::medium(12.0), pal.text);
                        let t2 = p.text(Pos2::new(t.right() + 8.0, r.center().y), Align2::LEFT_CENTER, format!("{n} line(s)"), FontId::proportional(11.0), pal.text_weak);
                        if ours_side {
                            p.text(Pos2::new(t2.right() + 8.0, r.center().y), Align2::LEFT_CENTER, status.0, FontId::proportional(11.0), status.1);
                        }
                        if hovered && resp.clicked() {
                            changes.push((c, cur.toggle_side(ours_side, no, nt)));
                            new_current = Some(c);
                        }
                    }
                    Row::Pair { seg, c, ours, theirs } => {
                        let Segment::Conflict { ours: ol, theirs: tl, .. } = &m.segments[seg] else { continue };
                        let item = if ours_side { ours } else { theirs };
                        let Some((li, no)) = item else {
                            // filler: this side has fewer lines
                            p.rect_filled(r, CornerRadius::ZERO, pal.panel_alt.gamma_multiply(0.45));
                            continue;
                        };
                        let cur = &m.choices[c];
                        let (n_o, n_t) = sizes[c];
                        let (mo, mt, _) = cur.masks(n_o, n_t);
                        let selected = if ours_side { mo[li] } else { mt[li] };
                        p.rect_filled(r, CornerRadius::ZERO, tint(color, if selected { 0.26 } else if hovered { 0.14 } else { 0.07 }));
                        if c == m.current {
                            p.rect_filled(Rect::from_min_size(r.min, Vec2::new(3.0, LINE_H)), CornerRadius::ZERO, pal.accent.gamma_multiply(0.6));
                        }
                        paint_check(&p, Pos2::new(r.left() + 16.0, r.center().y), if selected { Check::On } else { Check::Off }, color, pal, hovered);
                        p.text(Pos2::new(r.left() + TEXT_X - 10.0, r.center().y), Align2::RIGHT_CENTER, no.to_string(), FontId::monospace(11.0), if selected { color } else { pal.text_weak });
                        let line = if ours_side { &ol[li] } else { &tl[li] };
                        let g = ui.fonts_mut(|f| f.layout_job(code_job(line, lang, pal.dark, pal.text)));
                        let pos = Pos2::new(r.left() + TEXT_X - shift, r.center().y - g.size().y / 2.0);
                        if selected {
                            tp.galley(pos, g, pal.text);
                        } else {
                            tp.galley_with_override_text_color(pos, g, pal.text_weak);
                        }
                        if hovered && resp.clicked() {
                            changes.push((c, cur.toggle_line(ours_side, li, n_o, n_t)));
                            new_current = Some(c);
                        }
                    }
                }
            }
            if !matches!(rows[i], Row::Common { .. }) && resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            ui.painter().line_segment([Pos2::new(rect.left() + half - 1.0, rect.top()), Pos2::new(rect.left() + half - 1.0, rect.bottom())], Stroke::new(1.0, pal.border));
        }
    });
    if let Some(c) = new_current {
        m.current = c;
    }

    // ---- horizontal scrollbar (both panes move together)
    if bar_h > 0.0 {
        let (strip, _) = ui.allocate_exact_size(Vec2::new(full.width(), bar_h), Sense::hover());
        let track = Rect::from_min_max(Pos2::new(out.inner_rect.left() + TEXT_X, strip.top() + 2.0), Pos2::new(out.inner_rect.right() - 6.0, strip.bottom() - 2.0));
        let view = half - TEXT_X;
        let thumb_w = (track.width() * view / (view + max_x)).clamp(24.0_f32.min(track.width()), track.width());
        let room = (track.width() - thumb_w).max(1.0);
        let thumb = Rect::from_min_size(Pos2::new(track.left() + room * m.pane_x / max_x, track.top()), Vec2::new(thumb_w, track.height()));
        let resp = ui.interact(track.expand2(Vec2::new(0.0, 2.0)), ui.scope_id().with("merge_hbar"), Sense::click_and_drag());
        if let Some(pp) = resp.interact_pointer_pos().filter(|_| resp.dragged() || resp.clicked()) {
            let grab_id = ui.scope_id().with("merge_hbar_grab");
            let grab = ui.ctx().memory_mut(|mem| {
                if resp.drag_started() {
                    let g = if thumb.x_range().contains(pp.x) { pp.x - thumb.left() } else { thumb_w / 2.0 };
                    mem.data.insert_temp(grab_id, g);
                }
                if resp.dragged() {
                    mem.data.get_temp::<f32>(grab_id).unwrap_or(thumb_w / 2.0)
                } else {
                    thumb_w / 2.0
                }
            });
            m.pane_x = ((pp.x - grab - track.left()) / room).clamp(0.0, 1.0) * max_x;
        }
        let p = ui.painter();
        p.rect_filled(track, CornerRadius::same(4), pal.panel_alt.gamma_multiply(0.6));
        p.rect_filled(thumb, CornerRadius::same(4), if resp.hovered() || resp.dragged() { pal.text_weak } else { pal.text_weak.gamma_multiply(0.55) });
    }
}

/// Editable result of the merge: every line is tinted with its origin (current branch,
/// incoming branch, conflict markers, typed by hand) and syntax-highlighted.
fn output_panel(m: &mut MergeToolState, ui: &mut Ui, pal: &Palette, lang: crate::syntax::Lang, scroll_to: Option<usize>) {
    use crate::git::conflict::Origin;
    let unresolved = m.choices.iter().filter(|c| **c == Choice::Unresolved).count();
    let (oc, tc) = (side_color(true, pal), side_color(false, pal));
    ui.horizontal(|ui| {
        ui.label(RichText::new("Output").strong());
        if unresolved > 0 {
            ui.label(RichText::new(format!("{unresolved} conflict(s) left")).color(pal.warn).size(11.5));
        } else {
            ui.label(RichText::new(format!("{} all conflicts resolved", icon::CHECK)).color(pal.success).size(11.5));
        }
        ui.add_space(8.0);
        legend(ui, tint(oc, 0.30), oc, &m.ours.name);
        legend(ui, tint(tc, 0.30), tc, &m.theirs.name);
        legend(ui, pal.accent.gamma_multiply(0.30), pal.accent, "edited");
        if m.output_edited {
            ui.label(RichText::new("· edited by hand — your edits are kept when you change a choice").color(pal.text_weak).size(11.0));
            if ui.small_button("Reset to choices").on_hover_text("Discard manual edits and rebuild the output from the choices").clicked() {
                m.output_edited = false;
                m.output = conflict::render(&m.segments, &m.choices);
                m.notice = None;
            }
        } else {
            ui.label(RichText::new(format!("{} click to edit", icon::PENCIL)).color(pal.text_weak).size(11.0));
        }
    });
    if let Some(n) = &m.notice {
        ui.label(RichText::new(n).color(pal.warn).size(11.0));
    }
    // origins of the current text (cached)
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        m.output.hash(&mut h);
        format!("{:?}", m.choices).hash(&mut h);
        h.finish()
    };
    if key != m.origins_key {
        m.origins = if m.output_edited { conflict::origins_of(&m.output, &m.segments, &m.choices) } else { conflict::render_with_origins(&m.segments, &m.choices).1 };
        m.origins_key = key;
    }
    // where each conflict is in the output (exact unless edited by hand)
    let spans = conflict::conflict_lines(&m.segments, &m.choices);
    let bg_of = |o: Option<&Origin>| match o {
        Some(Origin::Ours) => tint(oc, 0.20),
        Some(Origin::Theirs) => tint(tc, 0.20),
        Some(Origin::Marker) => pal.warn.gamma_multiply(0.28),
        Some(Origin::Edited) => pal.accent.gamma_multiply(0.22),
        Some(Origin::Base) => pal.hunk_bg,
        _ => Color32::TRANSPARENT,
    };
    let (dark, text_color, warn) = (pal.dark, pal.text, pal.warn);
    let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
        let font = FontId::monospace(12.5);
        let mut job = LayoutJob::default();
        job.wrap.max_width = f32::INFINITY;
        for line in buf.as_str().split_inclusive('\n') {
            let body = line.trim_end_matches(['\n', '\r']);
            let is_marker = body.starts_with("<<<<<<<") || body.starts_with("=======") || body.starts_with(">>>>>>>");
            if is_marker {
                job.append(body, 0.0, egui::TextFormat::simple(font.clone(), warn));
            } else {
                for (a, b, c) in crate::syntax::highlight(body, lang, dark) {
                    job.append(&body[a..b], 0.0, egui::TextFormat::simple(font.clone(), c));
                }
            }
            job.append(&line[body.len()..], 0.0, egui::TextFormat::simple(font.clone(), text_color));
        }
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let row_h = ui.fonts_mut(|f| f.row_height(&FontId::monospace(12.5)));
    egui::Frame::new().fill(pal.bg).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(4)).show(ui, |ui| {
        let mut sa = egui::ScrollArea::both().id_salt("merge_output").auto_shrink([false, false]);
        if let Some((line, _)) = scroll_to.and_then(|c| spans.get(c)) {
            sa = sa.vertical_scroll_offset((*line as f32 * row_h - 2.0 * row_h).max(0.0));
        }
        sa.show(ui, |ui| {
            // full-width line backgrounds and the line-number gutter go below the text
            let bg_slot = ui.painter().add(egui::Shape::Noop);
            let out = egui::TextEdit::multiline(&mut m.output)
                .code_editor()
                .frame(egui::Frame::new().inner_margin(egui::Margin { left: 52, right: 8, top: 6, bottom: 6 }))
                .desired_width(f32::INFINITY)
                .desired_rows(20)
                .lock_focus(true)
                .layouter(&mut layouter)
                .show(ui);
            if out.response.changed() {
                m.output_edited = true;
                m.notice = None;
            }
            let left = ui.max_rect().left();
            let right = ui.clip_rect().right().max(ui.max_rect().right()).max(out.galley_pos.x + out.galley.size().x + 8.0);
            let cur_span = (!m.output_edited).then(|| spans.get(m.current).copied()).flatten();
            let mut shapes = Vec::new();
            let mut line = 0usize;
            let mut new_line = true;
            for row in &out.galley.rows {
                let r = row.rect().translate(out.galley_pos.to_vec2());
                let c = bg_of(m.origins.get(line));
                if c != Color32::TRANSPARENT {
                    shapes.push(egui::Shape::rect_filled(Rect::from_min_max(Pos2::new(left + 46.0, r.top()), Pos2::new(right, r.bottom())), CornerRadius::ZERO, c));
                }
                if new_line {
                    let in_cur = cur_span.is_some_and(|(s, n)| line >= s && line < s + n.max(1));
                    if in_cur {
                        shapes.push(egui::Shape::rect_filled(Rect::from_min_max(Pos2::new(left + 42.0, r.top()), Pos2::new(left + 45.0, r.bottom())), CornerRadius::ZERO, pal.accent));
                    }
                    let g = ui.fonts_mut(|f| f.layout_no_wrap((line + 1).to_string(), FontId::monospace(11.0), if in_cur { pal.text } else { pal.text_weak.gamma_multiply(0.8) }));
                    shapes.push(egui::Shape::galley(Pos2::new(left + 38.0 - g.size().x, r.center().y - g.size().y / 2.0), g, pal.text_weak));
                }
                new_line = row.ends_with_newline;
                if row.ends_with_newline {
                    line += 1;
                }
            }
            ui.painter().set(bg_slot, egui::Shape::Vec(shapes));
        });
    });
}

fn legend(ui: &mut Ui, fill: Color32, stroke: Color32, label: &str) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(10.0, 10.0), Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::same(2), fill);
    ui.painter().rect_stroke(r, CornerRadius::same(2), Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
    ui.label(RichText::new(label).size(11.0));
}
