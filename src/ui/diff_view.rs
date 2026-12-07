//! Diff viewer with hunk / inline / split modes and line staging.

use super::dialogs::{ConfirmAction, TabDialog};
use super::widgets::{self, icon};
use super::Ctx;
use crate::git::diff::{DiffSource, PatchMode};
use crate::git::{FileDiff, LineKind};
use crate::settings::DiffMode;
use crate::tab::{CenterView, DiffState, RepoTab};
use crate::theme::Palette;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Ui, Vec2};
use std::collections::HashSet;

const LINE_H: f32 = 18.0;

#[derive(Clone, Copy)]
enum URow {
    Header(usize),
    Line(usize, usize),
}

#[derive(Clone, Copy)]
enum SRow {
    Header(usize),
    Pair(Option<(usize, usize)>, Option<(usize, usize)>),
}

enum Act {
    Hunk(usize, PatchMode),
    Lines(PatchMode),
    Mode(DiffMode),
    Close,
    StageFile,
    UnstageFile,
    History,
    Blame,
    Edit,
    ToggleWs,
    ToggleWsOff,
    FileModeOff,
    ToggleSplitLink,
}

pub fn show(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx) {
    let pal = cx.pal;
    let mut act: Option<Act> = None;
    let CenterView::Diff(d) = &mut tab.view else { return };
    let wip = matches!(d.source, DiffSource::Unstaged | DiffSource::Staged);

    // ------------------------------------------------------------ header
    let compact = ui.available_width() < 980.0;
    egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
        egui::Sides::new().shrink_left().truncate().show(
            ui,
            |ui| {
                ui.label(RichText::new(icon::FILE).color(pal.text_weak));
                let mut path = d.path.clone();
                if let Some(o) = &d.old_path {
                    path = format!("{o} → {path}");
                }
                ui.add(egui::Label::new(RichText::new(path).strong()).truncate()).on_hover_text(&d.path);
                if let Some(f) = &d.file {
                    ui.label(RichText::new(format!("+{}", f.additions)).color(pal.success).size(11.5));
                    ui.label(RichText::new(format!("-{}", f.deletions)).color(pal.error).size(11.5));
                }
            },
            |ui| {
                if ui.button(icon::CROSS).on_hover_text("Close (Esc)").clicked() {
                    act = Some(Act::Close);
                }
                if super::detail::ignore_ws_toggle(ui, cx, 0, compact) {
                    act = Some(Act::ToggleWs);
                }
                let mut mode = d.mode;
                if widgets::segmented(ui, &mut mode, &[(DiffMode::Hunk, icon::LOG, "Hunk"), (DiffMode::Inline, icon::FILE, "Inline"), (DiffMode::Split, icon::TUNE, "Split")], &pal) {
                    act = Some(Act::Mode(mode));
                }
                if d.mode == DiffMode::Split {
                    let linked = cx.settings.split_scroll_linked;
                    let tip = if linked {
                        "Horizontal scrolling is linked: both sides scroll together (click to scroll each side on its own)"
                    } else {
                        "Each side scrolls horizontally on its own (click to link both sides)"
                    };
                    let color = if linked { pal.accent } else { pal.text_weak };
                    if ui.add(egui::Button::selectable(linked, RichText::new(icon::LINK).color(color))).on_hover_text(tip).clicked() {
                        act = Some(Act::ToggleSplitLink);
                    }
                }
                if ui.button(format!("{} Blame", icon::BLAME)).clicked() {
                    act = Some(Act::Blame);
                }
                if wip && ui.button(format!("{} Edit", icon::PENCIL)).on_hover_text("Edit this file").clicked() {
                    act = Some(Act::Edit);
                }
                if ui.button(format!("{} History", icon::HISTORY)).clicked() {
                    act = Some(Act::History);
                }
                if wip {
                    if d.staged {
                        if ui.button("Unstage File").clicked() {
                            act = Some(Act::UnstageFile);
                        }
                    } else if ui.add(egui::Button::new(RichText::new("Stage File").color(Color32::WHITE)).fill(pal.accent)).clicked() {
                        act = Some(Act::StageFile);
                    }
                    if !d.selected.is_empty() {
                        let n = d.selected.len();
                        if d.staged {
                            if ui.button(format!("Unstage {n} line(s)")).clicked() {
                                act = Some(Act::Lines(PatchMode::Unstage));
                            }
                        } else {
                            if ui.button(format!("Discard {n} line(s)")).clicked() {
                                act = Some(Act::Lines(PatchMode::Discard));
                            }
                            if ui.button(RichText::new(format!("Stage {n} line(s)")).strong()).clicked() {
                                act = Some(Act::Lines(PatchMode::Stage));
                            }
                        }
                    }
                }
            },
        );
    });
    ui.separator();

    // ------------------------------------------------------------ body
    if let Some(e) = &d.error {
        ui.label(RichText::new(e).color(pal.error));
    } else if let Some(f) = d.file.as_ref() {
        if f.binary {
            centered(ui, "Binary file — no textual diff", &pal);
        } else if f.too_large {
            centered(ui, "File too large to display", &pal);
        } else if f.submodule {
            centered(ui, "Submodule change", &pal);
            for h in &f.hunks {
                for l in &h.lines {
                    ui.monospace(&l.content);
                }
            }
        } else if f.hunks.is_empty() {
            change_banner(ui, f, wip && !d.staged, &pal, &mut act);
            let text = if f.ws_ignored {
                "No changes once whitespace is ignored"
            } else if f.mode_change.is_some() {
                "Only the file mode changed"
            } else {
                "No content change"
            };
            centered(ui, text, &pal);
            if f.ws_ignored {
                ui.vertical_centered(|ui| {
                    if ui.button(format!("{} Show whitespace changes", icon::EYE)).clicked() {
                        act = Some(Act::ToggleWsOff);
                    }
                });
            }
        } else {
            if f.lfs_pointer {
                ui.label(RichText::new(format!("{} This file is stored with Git LFS (pointer file shown)", icon::INFO)).color(pal.warn));
            }
            change_banner(ui, f, wip && !d.staged, &pal, &mut act);
            let can_lines = wip && !f.lossy && !f.ws_ignored;
            let tab_size = cx.settings.tab_size;
            match d.mode {
                DiffMode::Split => split_view(ui, d, &pal, tab_size, can_lines, cx.settings.split_scroll_linked, &mut act),
                _ => unified_view(ui, d, &pal, tab_size, can_lines, &mut act),
            }
        }
    } else {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| ui.spinner());
    }

    // ------------------------------------------------------------ actions
    if let Some(a) = act {
        let CenterView::Diff(d) = &mut tab.view else { return };
        let path = d.path.clone();
        let file = d.file.clone();
        let source = d.source.clone();
        let cur_mode = (d.mode, d.full_file);
        let sel = if matches!(a, Act::Lines(_)) { std::mem::take(&mut d.selected) } else { HashSet::new() };
        match a {
            Act::Close => tab.view = CenterView::Graph,
            Act::Mode(m) => {
                let full = m != DiffMode::Hunk;
                cx.settings.diff_mode = m;
                if let CenterView::Diff(d) = &mut tab.view {
                    d.mode = m;
                    d.full_file = full;
                }
                if cur_mode.1 != full {
                    tab.load_diff(cx.settings, cx.jobs);
                }
            }
            // the setting was already flipped by whoever raised the action
            Act::ToggleWs => tab.load_diff(cx.settings, cx.jobs),
            Act::ToggleSplitLink => {
                cx.settings.split_scroll_linked = !cx.settings.split_scroll_linked;
                if let CenterView::Diff(d) = &mut tab.view {
                    // re-linking: both sides continue from the furthest position
                    let x = d.split_x[0].max(d.split_x[1]);
                    d.split_x = [x; 2];
                }
            }
            Act::ToggleWsOff => {
                cx.settings.ignore_whitespace = false;
                tab.load_diff(cx.settings, cx.jobs);
            }
            Act::FileModeOff => {
                tab.op(cx.jobs, "Ignore file mode", |r, _| {
                    r.config()?.set_bool("core.fileMode", false)?;
                    Ok(crate::tab::Done::msg("core.fileMode = false: executable-bit changes are now ignored in this repository"))
                });
            }
            Act::StageFile => tab.stage_files(cx.jobs, vec![path]),
            Act::UnstageFile => tab.unstage_files(cx.jobs, vec![path]),
            Act::History => super::blame_view::open_history(tab, cx, path),
            Act::Edit => super::editor::open(tab, cx, path),
            Act::Blame => {
                let at = match source {
                    DiffSource::Commit(o) => Some(o),
                    DiffSource::Range(_, b) => Some(b),
                    _ => None,
                };
                super::blame_view::open_blame(tab, cx, path, at)
            }
            Act::Hunk(h, mode) => {
                if let Some(hunk) = file.as_ref().and_then(|f| f.hunks.get(h)).cloned() {
                    if mode == PatchMode::Discard && cx.settings.confirm_dangerous {
                        tab.dialog = Some(TabDialog::Confirm {
                            title: "Discard hunk".into(),
                            text: format!("Discard this hunk from {path}?"),
                            action: ConfirmAction::DiscardHunk(path, hunk, None),
                        });
                    } else {
                        tab.apply_lines(cx.jobs, path, hunk, None, mode);
                    }
                }
            }
            Act::Lines(mode) => {
                // group selected lines per hunk
                let Some(f) = file.as_ref() else { return };
                let mut hunks: Vec<usize> = sel.iter().map(|(h, _)| *h).collect();
                hunks.sort();
                hunks.dedup();
                // apply bottom-up so line numbers of earlier hunks stay valid
                for h in hunks.into_iter().rev() {
                    let lines: HashSet<usize> = sel.iter().filter(|(x, _)| *x == h).map(|(_, l)| *l).collect();
                    if let Some(hunk) = f.hunks.get(h).cloned() {
                        if mode == PatchMode::Discard && cx.settings.confirm_dangerous {
                            tab.dialog = Some(TabDialog::Confirm {
                                title: "Discard lines".into(),
                                text: format!("Discard {} selected line(s)?", lines.len()),
                                action: ConfirmAction::DiscardHunk(path.clone(), hunk, Some(lines)),
                            });
                            break;
                        }
                        tab.apply_lines(cx.jobs, path.clone(), hunk, Some(lines), mode);
                    }
                }
            }
        }
    }
}

/// Explains file mode / line-ending / whitespace changes above the hunks.
fn change_banner(ui: &mut Ui, f: &FileDiff, unstaged: bool, pal: &Palette, act: &mut Option<Act>) {
    let mut lines: Vec<String> = Vec::new();
    if let Some((o, n)) = f.mode_change {
        let what = match (o & 0o111 != 0, n & 0o111 != 0) {
            (false, true) => " — executable bit added",
            (true, false) => " — executable bit removed",
            _ => "",
        };
        lines.push(format!("File mode changed: {o:o} → {n:o}{what}"));
    }
    let (to_lf, to_crlf) = f.eol_changes;
    if to_lf > 0 {
        lines.push(format!("Line endings changed: CRLF → LF on {to_lf} line(s)"));
    }
    if to_crlf > 0 {
        lines.push(format!("Line endings changed: LF → CRLF on {to_crlf} line(s)"));
    }
    if let Some(n) = f.noise {
        if n.eol && to_lf + to_crlf == 0 {
            lines.push("Newline at end of file changed".into());
        }
        if n.whitespace {
            lines.push("Only whitespace changed (indentation, trailing spaces, tabs)".into());
        }
    }
    if f.ws_ignored {
        lines.push("Whitespace is ignored: lines that only differ by whitespace or line endings are hidden (line staging is disabled)".into());
    }
    if lines.is_empty() {
        return;
    }
    let mode_only = f.noise.is_some_and(|n| n.mode && !n.eol && !n.whitespace);
    egui::Frame::new()
        .fill(pal.accent.gamma_multiply(0.10))
        .stroke(egui::Stroke::new(1.0, pal.accent.gamma_multiply(0.45)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .outer_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for l in &lines {
                ui.label(RichText::new(format!("{}  {l}", icon::INFO)).size(12.5));
            }
            if let Some(n) = f.noise {
                let t = if n.eol || n.whitespace { "The content is the same once whitespace is ignored." } else { "The content itself did not change." };
                ui.label(RichText::new(t).size(11.5).color(pal.text_weak));
            }
            if !f.ws_ignored && !(mode_only && unstaged) {
                return;
            }
            ui.horizontal(|ui| {
                if f.ws_ignored && ui.small_button(format!("{} Show whitespace changes", icon::EYE)).clicked() {
                    *act = Some(Act::ToggleWsOff);
                }
                if mode_only && unstaged {
                    if ui
                        .small_button("Ignore file mode changes in this repository")
                        .on_hover_text("Sets core.fileMode = false for this repository: changes of the executable bit (common on Windows, WSL or shared drives) are no longer reported")
                        .clicked()
                    {
                        *act = Some(Act::FileModeOff);
                    }
                }
            });
        });
}

/// Text of a line with whitespace made visible (· for spaces, → for tabs; CR dropped).
fn visible_ws(s: &str, tab: usize) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    let mut col = 0;
    for ch in s.chars() {
        match ch {
            '\t' => {
                let n = tab - (col % tab.max(1));
                out.push('→');
                out.extend(std::iter::repeat_n(' ', n.saturating_sub(1)));
                col += n;
            }
            ' ' => {
                out.push('·');
                col += 1;
            }
            '\r' => {}
            c => {
                out.push(c);
                col += 1;
            }
        }
    }
    out
}

/// Both lines are equal once whitespace (including CR) is ignored, but differ.
fn ws_only_pair(a: &str, b: &str) -> bool {
    a != b && a.chars().filter(|c| !c.is_whitespace()).eq(b.chars().filter(|c| !c.is_whitespace()))
}

/// Display text, word-diff ranges and the line-ending pill of a changed line given its paired line.
fn render_changed(content: &str, other: Option<&str>, is_del: bool, tab: usize) -> (String, Vec<(usize, usize)>, Option<&'static str>) {
    let Some(other) = other else { return (expand_tabs(content, tab), vec![], None) };
    // show spaces / tabs only when they changed (not for a pure CRLF <-> LF change)
    let ws = ws_only_pair(content.trim_end_matches('\r'), other.trim_end_matches('\r'));
    let show = |x: &str| if ws { visible_ws(x, tab) } else { expand_tabs(x, tab) };
    let (a, b) = (show(content), show(other));
    let ranges = if is_del { word_diff(&a, &b).0 } else { word_diff(&b, &a).1 };
    let eol = (content.ends_with('\r') != other.ends_with('\r')).then_some(if content.ends_with('\r') { "CRLF" } else { "LF" });
    (a, ranges, eol)
}

/// Small "CRLF" / "LF" marker drawn after a line.
fn eol_pill(painter: &egui::Painter, at: Pos2, label: &str, color: Color32, pal: &Palette) {
    let font = FontId::proportional(9.5);
    let w = if label.len() > 2 { 30.0 } else { 18.0 };
    let r = Rect::from_min_size(Pos2::new(at.x + 6.0, at.y - 6.5), Vec2::new(w, 13.0));
    painter.rect_filled(r, CornerRadius::same(3), color);
    painter.text(r.center(), egui::Align2::CENTER_CENTER, label, font, pal.text);
}

fn centered(ui: &mut Ui, text: &str, pal: &Palette) {
    ui.add_space(40.0);
    ui.vertical_centered(|ui| ui.label(RichText::new(text).color(pal.text_weak).size(14.0)));
}

fn expand_tabs(s: &str, tab: usize) -> String {
    if !s.contains('\t') && !s.ends_with('\r') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + 8);
    let mut col = 0;
    for ch in s.chars() {
        match ch {
            '\t' => {
                let n = tab - (col % tab.max(1));
                out.extend(std::iter::repeat_n(' ', n));
                col += n;
            }
            '\r' => {}
            c => {
                out.push(c);
                col += 1;
            }
        }
    }
    out
}

/// Character ranges (in `a` and `b`) that differ, for intra-line highlighting.
fn word_diff(a: &str, b: &str) -> (Vec<(usize, usize)>, Vec<(usize, usize)>) {
    use similar::{ChangeTag, TextDiff};
    if a.len() > 2000 || b.len() > 2000 {
        return (vec![], vec![]);
    }
    let diff = TextDiff::configure().algorithm(similar::Algorithm::Myers).diff_words(a, b);
    let (mut ra, mut rb) = (Vec::new(), Vec::new());
    let (mut pa, mut pb) = (0usize, 0usize);
    let mut equal_len = 0usize;
    for ch in diff.iter_all_changes() {
        let v = ch.value();
        match ch.tag() {
            ChangeTag::Equal => {
                pa += v.len();
                pb += v.len();
                equal_len += v.len();
            }
            ChangeTag::Delete => {
                ra.push((pa, pa + v.len()));
                pa += v.len();
            }
            ChangeTag::Insert => {
                rb.push((pb, pb + v.len()));
                pb += v.len();
            }
        }
    }
    // if almost everything changed, highlighting is noise
    if equal_len * 4 < a.len().min(b.len()) {
        return (vec![], vec![]);
    }
    (ra, rb)
}

/// Builds a line with syntax colours and word-diff backgrounds. `text` has tabs expanded.
fn line_job(text: &str, lang: crate::syntax::Lang, dark: bool, ranges: &[(usize, usize)], strong: Color32) -> LayoutJob {
    let font = FontId::monospace(12.5);
    let mut job = LayoutJob::default();
    let spans = crate::syntax::highlight(text, lang, dark);
    // split spans at word-diff range boundaries
    let mut cuts: Vec<usize> = ranges.iter().flat_map(|(a, b)| [*a, *b]).filter(|x| *x <= text.len()).collect();
    for (s, e, _) in &spans {
        cuts.push(*s);
        cuts.push(*e);
    }
    cuts.push(0);
    cuts.push(text.len());
    cuts.sort_unstable();
    cuts.dedup();
    for w in cuts.windows(2) {
        let (s, e) = (w[0], w[1]);
        if s >= e || !text.is_char_boundary(s) || !text.is_char_boundary(e) {
            continue;
        }
        let color = spans.iter().find(|(a, b, _)| *a <= s && e <= *b).map(|x| x.2).unwrap_or(Color32::GRAY);
        let mut f = TextFormat::simple(font.clone(), color);
        if ranges.iter().any(|(a, b)| *a <= s && e <= *b) {
            f.background = strong;
        }
        job.append(&text[s..e], 0.0, f);
    }
    job
}

/// Widest line (in characters, tabs expanded) of a diff.
fn max_columns(f: &FileDiff, tab: usize) -> usize {
    f.hunks
        .iter()
        .flat_map(|h| h.lines.iter())
        .map(|l| l.content.chars().count() + l.content.matches('\t').count() * tab.saturating_sub(1))
        .max()
        .unwrap_or(0)
}

/// Widest line of the old (0: context + deletions) and new (1: context + additions) side.
fn side_columns(f: &FileDiff, tab: usize) -> [usize; 2] {
    let mut out = [0usize; 2];
    for l in f.hunks.iter().flat_map(|h| h.lines.iter()) {
        let n = l.content.chars().count() + l.content.matches('\t').count() * tab.saturating_sub(1);
        match l.kind {
            LineKind::Del => out[0] = out[0].max(n),
            LineKind::Add => out[1] = out[1].max(n),
            LineKind::Context => {
                out[0] = out[0].max(n);
                out[1] = out[1].max(n);
            }
            LineKind::NoNewline => {}
        }
    }
    out
}

/// For each line index of a hunk, the index of its paired line (del <-> add) when runs are adjacent.
fn pairs(h: &crate::git::Hunk) -> Vec<Option<usize>> {
    let mut out = vec![None; h.lines.len()];
    let mut i = 0;
    while i < h.lines.len() {
        if h.lines[i].kind == LineKind::Del {
            let ds = i;
            while i < h.lines.len() && h.lines[i].kind == LineKind::Del {
                i += 1;
            }
            let de = i;
            let as_ = i;
            while i < h.lines.len() && h.lines[i].kind == LineKind::Add {
                i += 1;
            }
            let ae = i;
            for k in 0..(de - ds).min(ae - as_) {
                out[ds + k] = Some(as_ + k);
                out[as_ + k] = Some(ds + k);
            }
        } else {
            i += 1;
        }
    }
    out
}

fn hunk_header(ui: &mut Ui, rect: Rect, d: &DiffState, h: usize, pal: &Palette, can_lines: bool, act: &mut Option<Act>) {
    let f = d.file.as_ref().unwrap();
    let hunk = &f.hunks[h];
    ui.painter().rect_filled(rect, CornerRadius::ZERO, pal.hunk_bg);
    ui.painter().text(rect.left_center() + Vec2::new(8.0, 0.0), egui::Align2::LEFT_CENTER, &hunk.header, FontId::monospace(11.5), pal.text_weak);
    if can_lines && d.mode == DiffMode::Hunk {
        let mut x = rect.right() - 8.0;
        let mut button = |label: &str, a: Act, ui: &mut Ui| {
            let w = 28.0 + ui.fonts_mut(|f| f.layout_no_wrap(label.to_string(), FontId::proportional(11.0), Color32::WHITE).size().x);
            let r = Rect::from_min_max(Pos2::new(x - w, rect.top() + 1.0), Pos2::new(x, rect.bottom() - 1.0));
            x -= w + 6.0;
            if ui.put(r, egui::Button::new(RichText::new(label).size(11.0)).small().wrap_mode(egui::TextWrapMode::Extend)).clicked() {
                *act = Some(a);
            }
        };
        if d.staged {
            button("Unstage Hunk", Act::Hunk(h, PatchMode::Unstage), ui);
        } else {
            button("Stage Hunk", Act::Hunk(h, PatchMode::Stage), ui);
            button("Discard Hunk", Act::Hunk(h, PatchMode::Discard), ui);
        }
    }
}

fn gutter_click(d: &mut DiffState, h: usize, l: usize, shift: bool) {
    let f = d.file.as_ref().unwrap();
    if !matches!(f.hunks[h].lines[l].kind, LineKind::Add | LineKind::Del) {
        return;
    }
    if shift {
        if let Some((ah, al)) = d.anchor {
            if ah == h {
                let (a, b) = if al < l { (al, l) } else { (l, al) };
                for i in a..=b {
                    if matches!(f.hunks[h].lines[i].kind, LineKind::Add | LineKind::Del) {
                        d.selected.insert((h, i));
                    }
                }
                return;
            }
        }
    }
    if !d.selected.remove(&(h, l)) {
        d.selected.insert((h, l));
    }
    d.anchor = Some((h, l));
}

fn unified_view(ui: &mut Ui, d: &mut DiffState, pal: &Palette, tab_size: usize, can_lines: bool, act: &mut Option<Act>) {
    let f: &FileDiff = d.file.as_ref().unwrap();
    let mut rows: Vec<URow> = Vec::with_capacity(f.hunks.iter().map(|h| h.lines.len() + 1).sum());
    for (hi, h) in f.hunks.iter().enumerate() {
        if d.mode == DiffMode::Hunk || f.hunks.len() > 1 {
            rows.push(URow::Header(hi));
        }
        for li in 0..h.lines.len() {
            rows.push(URow::Line(hi, li));
        }
    }
    let shift = ui.input(|i| i.modifiers.shift);
    let mut click: Option<(usize, usize)> = None;
    let pairs_cache: Vec<Vec<Option<usize>>> = f.hunks.iter().map(pairs).collect();
    let lang = crate::syntax::lang_for(&d.path);
    let cw = ui.fonts_mut(|fo| fo.glyph_width(&FontId::monospace(12.5), 'M'));
    let content_w = 104.0 + max_columns(f, tab_size) as f32 * cw + 40.0;
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::both().id_salt("diff_scroll").auto_shrink([false, false]).show_rows(ui, LINE_H, rows.len(), |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for i in range {
            let w = ui.available_width().max(content_w);
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, LINE_H), Sense::click());
            match rows[i] {
                URow::Header(h) => hunk_header(ui, rect, d, h, pal, can_lines, act),
                URow::Line(h, l) => {
                    let line = &f.hunks[h].lines[l];
                    let selected = d.selected.contains(&(h, l));
                    let (bg, fg, sign) = match line.kind {
                        LineKind::Add => (pal.add_bg, pal.add_fg, "+"),
                        LineKind::Del => (pal.del_bg, pal.del_fg, "-"),
                        LineKind::NoNewline => (Color32::TRANSPARENT, pal.text_weak, ""),
                        LineKind::Context => (Color32::TRANSPARENT, pal.text, " "),
                    };
                    if bg != Color32::TRANSPARENT {
                        ui.painter().rect_filled(rect, CornerRadius::ZERO, bg);
                    }
                    if selected {
                        ui.painter().rect_filled(Rect::from_min_size(rect.min, Vec2::new(86.0, LINE_H)), CornerRadius::ZERO, pal.accent.gamma_multiply(0.55));
                    }
                    let num = |n: Option<u32>| n.map(|x| x.to_string()).unwrap_or_default();
                    let gp = ui.painter();
                    gp.text(Pos2::new(rect.left() + 36.0, rect.center().y), egui::Align2::RIGHT_CENTER, num(line.old_no), FontId::monospace(11.0), pal.text_weak);
                    gp.text(Pos2::new(rect.left() + 76.0, rect.center().y), egui::Align2::RIGHT_CENTER, num(line.new_no), FontId::monospace(11.0), pal.text_weak);
                    gp.text(Pos2::new(rect.left() + 90.0, rect.center().y), egui::Align2::LEFT_CENTER, sign, FontId::monospace(12.5), fg);
                    let (text, ranges, eol) = match line.kind {
                        LineKind::Del | LineKind::Add => {
                            let other = pairs_cache[h][l].map(|p| f.hunks[h].lines[p].content.as_str());
                            render_changed(&line.content, other, line.kind == LineKind::Del, tab_size)
                        }
                        _ => (expand_tabs(&line.content, tab_size), vec![], None),
                    };
                    let strong = if line.kind == LineKind::Add { pal.add_strong } else { pal.del_strong };
                    let job = if line.kind == LineKind::NoNewline { line_job(&text, crate::syntax::Lang::Plain, pal.dark, &[], strong) } else { line_job(&text, lang, pal.dark, &ranges, strong) };
                    let galley = ui.fonts_mut(|fo| fo.layout_job(job));
                    let gpos = Pos2::new(rect.left() + 104.0, rect.center().y - galley.size().y / 2.0);
                    let end = Pos2::new(gpos.x + galley.size().x, rect.center().y);
                    ui.painter().galley(gpos, galley, fg);
                    if let Some(e) = eol {
                        eol_pill(ui.painter(), end, e, strong, pal);
                    }
                    if can_lines && resp.clicked() {
                        if let Some(p) = resp.interact_pointer_pos() {
                            if p.x < rect.left() + 100.0 {
                                click = Some((h, l));
                            }
                        }
                    }
                    if can_lines && resp.hovered() && matches!(line.kind, LineKind::Add | LineKind::Del) {
                        if let Some(p) = resp.hover_pos() {
                            if p.x < rect.left() + 100.0 {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                        }
                    }
                }
            }
        }
    });
    if let Some((h, l)) = click {
        gutter_click(d, h, l, shift);
    }
}

fn split_view(ui: &mut Ui, d: &mut DiffState, pal: &Palette, tab_size: usize, can_lines: bool, linked: bool, act: &mut Option<Act>) {
    let f: &FileDiff = d.file.as_ref().unwrap();
    let mut rows: Vec<SRow> = Vec::new();
    for (hi, h) in f.hunks.iter().enumerate() {
        if f.hunks.len() > 1 {
            rows.push(SRow::Header(hi));
        }
        let mut i = 0;
        while i < h.lines.len() {
            match h.lines[i].kind {
                LineKind::Context => {
                    rows.push(SRow::Pair(Some((hi, i)), Some((hi, i))));
                    i += 1;
                }
                LineKind::NoNewline => i += 1,
                LineKind::Del | LineKind::Add => {
                    let mut dels = Vec::new();
                    while i < h.lines.len() && matches!(h.lines[i].kind, LineKind::Del | LineKind::NoNewline) {
                        if h.lines[i].kind == LineKind::Del {
                            dels.push(i);
                        }
                        i += 1;
                    }
                    let mut adds = Vec::new();
                    while i < h.lines.len() && matches!(h.lines[i].kind, LineKind::Add | LineKind::NoNewline) {
                        if h.lines[i].kind == LineKind::Add {
                            adds.push(i);
                        }
                        i += 1;
                    }
                    for k in 0..dels.len().max(adds.len()) {
                        rows.push(SRow::Pair(dels.get(k).map(|x| (hi, *x)), adds.get(k).map(|x| (hi, *x))));
                    }
                }
            }
        }
    }
    let shift = ui.input(|i| i.modifiers.shift);
    let mut click: Option<(usize, usize)> = None;
    let lang = crate::syntax::lang_for(&d.path);
    let cw = ui.fonts_mut(|fo| fo.glyph_width(&FontId::monospace(12.5), 'M'));
    let cols = side_columns(f, tab_size);

    // Both halves always get exactly half of the width; each one scrolls horizontally on its own
    // (the line numbers stay put), optionally linked so that both sides move together.
    const TEXT_X: f32 = 48.0; // text start inside a half
    const NUM_W: f32 = 44.0; // line-number gutter
    const BAR_H: f32 = 12.0;
    let full = ui.available_rect_before_wrap();
    let text_w = |half: f32| (half - 2.0 - TEXT_X).max(10.0);
    // + room for the end-of-line pill
    let max_off = |half: f32| -> [f32; 2] { [0, 1].map(|s| (cols[s] as f32 * cw + 48.0 - text_w(half)).max(0.0)) };
    let est = max_off((full.width() / 2.0).floor());
    let need_bar = est[0] > 0.0 || est[1] > 0.0;

    // horizontal wheel / shift+wheel / trackpad over one side
    let dx = ui.input(|i| i.smooth_scroll_delta().x);
    if dx != 0.0 {
        if let Some(p) = ui.input(|i| i.pointer.hover_pos()).filter(|p| full.contains(*p) && ui.clip_rect().contains(*p)) {
            let side = usize::from(p.x >= full.center().x);
            let cap = if linked { est[0].max(est[1]) } else { est[side] };
            let to = d.split_x[side].min(cap) - dx;
            split_scroll(&mut d.split_x, side, to, est, linked);
            ui.input_mut(|i| i.smooth_scroll_delta.x = 0.0);
        }
    }
    let f: &FileDiff = d.file.as_ref().unwrap();
    let offsets = |half: f32, x: [f32; 2]| {
        let m = max_off(half);
        [x[0].clamp(0.0, m[0]), x[1].clamp(0.0, m[1])]
    };

    ui.spacing_mut().item_spacing.y = 0.0;
    let body_h = if need_bar { (full.height() - BAR_H).max(LINE_H) } else { full.height() };
    let split_x = d.split_x;
    let mut half_used = (full.width() / 2.0).floor();
    let out = egui::ScrollArea::vertical().id_salt("diff_split").auto_shrink([false, false]).max_height(body_h).show_rows(ui, LINE_H, rows.len(), |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let half = (ui.available_width() / 2.0).floor();
        half_used = half;
        let off = offsets(half, split_x);
        let w = half * 2.0;
        for i in range {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, LINE_H), Sense::click());
            match rows[i] {
                SRow::Header(h) => hunk_header(ui, rect, d, h, pal, false, act),
                SRow::Pair(a, b) => {
                    let paired = match (a, b) {
                        (Some((h1, l1)), Some((h2, l2))) if f.hunks[h1].lines[l1].kind == LineKind::Del => Some((f.hunks[h1].lines[l1].content.as_str(), f.hunks[h2].lines[l2].content.as_str())),
                        _ => None,
                    };
                    for (side, item) in [(0, a), (1, b)] {
                        let r = Rect::from_min_size(Pos2::new(rect.left() + side as f32 * half, rect.top()), Vec2::new(half - 2.0, LINE_H));
                        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
                        let Some((h, l)) = item else {
                            p.rect_filled(r, CornerRadius::ZERO, pal.panel_alt.gamma_multiply(0.5));
                            continue;
                        };
                        let line = &f.hunks[h].lines[l];
                        let (bg, fg) = match line.kind {
                            LineKind::Add => (pal.add_bg, pal.add_fg),
                            LineKind::Del => (pal.del_bg, pal.del_fg),
                            _ => (Color32::TRANSPARENT, pal.text),
                        };
                        p.rect_filled(r, CornerRadius::ZERO, bg);
                        if d.selected.contains(&(h, l)) {
                            p.rect_filled(Rect::from_min_size(r.min, Vec2::new(42.0, LINE_H)), CornerRadius::ZERO, pal.accent.gamma_multiply(0.55));
                        }
                        let no = if side == 0 { line.old_no } else { line.new_no };
                        p.text(Pos2::new(r.left() + 38.0, r.center().y), egui::Align2::RIGHT_CENTER, no.map(|x| x.to_string()).unwrap_or_default(), FontId::monospace(11.0), pal.text_weak);
                        let strong = if side == 0 { pal.del_strong } else { pal.add_strong };
                        let (text, rg, eol) = match paired {
                            Some((old, new)) => {
                                if side == 0 {
                                    render_changed(old, Some(new), true, tab_size)
                                } else {
                                    render_changed(new, Some(old), false, tab_size)
                                }
                            }
                            None => (expand_tabs(&line.content, tab_size), vec![], None),
                        };
                        // the text scrolls under a fixed line-number gutter
                        let text_rect = Rect::from_min_max(Pos2::new(r.left() + NUM_W, r.top()), r.max);
                        let tp = ui.painter().with_clip_rect(text_rect.intersect(ui.clip_rect()));
                        let job = line_job(&text, lang, pal.dark, &rg, strong);
                        let galley = ui.fonts_mut(|fo| fo.layout_job(job));
                        let gpos = Pos2::new(r.left() + TEXT_X - off[side], r.center().y - galley.size().y / 2.0);
                        let end = Pos2::new(gpos.x + galley.size().x, r.center().y);
                        tp.galley(gpos, galley, fg);
                        if let Some(e) = eol {
                            eol_pill(&tp, end, e, strong, pal);
                        }
                        if off[side] > 0.0 {
                            p.line_segment([Pos2::new(r.left() + NUM_W, r.top()), Pos2::new(r.left() + NUM_W, r.bottom())], egui::Stroke::new(1.0, pal.border));
                        }
                        if can_lines && resp.clicked() {
                            if let Some(pp) = resp.interact_pointer_pos() {
                                if r.contains(pp) && pp.x < r.left() + NUM_W && line.kind != LineKind::Context {
                                    click = Some((h, l));
                                }
                            }
                        }
                    }
                    ui.painter().line_segment([Pos2::new(rect.left() + half - 1.0, rect.top()), Pos2::new(rect.left() + half - 1.0, rect.bottom())], egui::Stroke::new(1.0, pal.border));
                }
            }
        }
    });

    // ---------------------------------------------------- horizontal scrollbars (one per side)
    if need_bar {
        let half = half_used;
        let m = max_off(half);
        let off = offsets(half, d.split_x);
        let (strip, _) = ui.allocate_exact_size(Vec2::new(full.width(), BAR_H), Sense::hover());
        let left = out.inner_rect.left();
        let painter = ui.painter();
        painter.line_segment([Pos2::new(left + half - 1.0, strip.top()), Pos2::new(left + half - 1.0, strip.bottom())], egui::Stroke::new(1.0, pal.border));
        for side in 0..2 {
            if m[side] <= 0.0 {
                continue;
            }
            let x0 = left + side as f32 * half;
            let track = Rect::from_min_max(Pos2::new(x0 + NUM_W, strip.top() + 3.0), Pos2::new(x0 + half - 6.0, strip.bottom() - 3.0));
            if track.width() < 20.0 {
                continue;
            }
            let view = text_w(half);
            let thumb_w = (track.width() * view / (view + m[side])).clamp(24.0_f32.min(track.width()), track.width());
            let room = (track.width() - thumb_w).max(1.0);
            let thumb = Rect::from_min_size(Pos2::new(track.left() + room * off[side] / m[side], track.top()), Vec2::new(thumb_w, track.height()));
            let resp = ui.interact(track.expand2(Vec2::new(0.0, 3.0)), ui.scope_id().with(("split_hbar", side)), Sense::click_and_drag());
            let mut target = None;
            if resp.dragged() {
                if let Some(p) = resp.interact_pointer_pos() {
                    let grab = ui.ctx().memory_mut(|mem| {
                        let id = ui.scope_id().with(("split_hbar_grab", side));
                        if resp.drag_started() {
                            let g = if thumb.x_range().contains(p.x) { p.x - thumb.left() } else { thumb_w / 2.0 };
                            mem.data.insert_temp(id, g);
                        }
                        mem.data.get_temp::<f32>(id).unwrap_or(thumb_w / 2.0)
                    });
                    target = Some(((p.x - grab - track.left()) / room).clamp(0.0, 1.0) * m[side]);
                }
            } else if resp.clicked() {
                if let Some(p) = resp.interact_pointer_pos() {
                    target = Some(((p.x - thumb_w / 2.0 - track.left()) / room).clamp(0.0, 1.0) * m[side]);
                }
            }
            if let Some(t) = target {
                split_scroll(&mut d.split_x, side, t, m, linked);
            }
            let painter = ui.painter();
            painter.rect_filled(track, CornerRadius::same(4), pal.panel_alt.gamma_multiply(0.6));
            let strong = resp.hovered() || resp.dragged();
            let c = if strong { pal.text_weak } else { pal.text_weak.gamma_multiply(0.55) };
            painter.rect_filled(thumb, CornerRadius::same(4), c);
        }
    }
    if let Some((h, l)) = click {
        gutter_click(d, h, l, shift);
    }
}

/// Scroll one side of the split view to `x`; when linked, the other side follows.
fn split_scroll(x: &mut [f32; 2], side: usize, to: f32, max: [f32; 2], linked: bool) {
    if linked {
        let v = to.clamp(0.0, max[0].max(max[1]));
        *x = [v; 2];
    } else {
        x[side] = to.clamp(0.0, max[side]);
    }
}
