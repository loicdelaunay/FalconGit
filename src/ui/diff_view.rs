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
}

pub fn show(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx) {
    let pal = cx.pal;
    let mut act: Option<Act> = None;
    let CenterView::Diff(d) = &mut tab.view else { return };
    let wip = matches!(d.source, DiffSource::Unstaged | DiffSource::Staged);

    // ------------------------------------------------------------ header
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
                let mut mode = d.mode;
                if widgets::segmented(ui, &mut mode, &[(DiffMode::Hunk, icon::LOG, "Hunk"), (DiffMode::Inline, icon::FILE, "Inline"), (DiffMode::Split, icon::TUNE, "Split")], &pal) {
                    act = Some(Act::Mode(mode));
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
            centered(ui, "No changes (whitespace or mode only)", &pal);
        } else {
            if f.lfs_pointer {
                ui.label(RichText::new(format!("{} This file is stored with Git LFS (pointer file shown)", icon::INFO)).color(pal.warn));
            }
            let can_lines = wip && !f.lossy;
            let tab_size = cx.settings.tab_size;
            match d.mode {
                DiffMode::Split => split_view(ui, d, &pal, tab_size, can_lines, &mut act),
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
            let w = 10.0 + label.len() as f32 * 6.8;
            let r = Rect::from_min_max(Pos2::new(x - w, rect.top() + 1.0), Pos2::new(x, rect.bottom() - 1.0));
            x -= w + 6.0;
            if ui.put(r, egui::Button::new(RichText::new(label).size(11.0)).small()).clicked() {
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
                    let text = expand_tabs(&line.content, tab_size);
                    let ranges = match (line.kind, pairs_cache[h][l]) {
                        (LineKind::Del, Some(p)) => word_diff(&text, &expand_tabs(&f.hunks[h].lines[p].content, tab_size)).0,
                        (LineKind::Add, Some(p)) => word_diff(&expand_tabs(&f.hunks[h].lines[p].content, tab_size), &text).1,
                        _ => vec![],
                    };
                    let strong = if line.kind == LineKind::Add { pal.add_strong } else { pal.del_strong };
                    let job = if line.kind == LineKind::NoNewline { line_job(&text, crate::syntax::Lang::Plain, pal.dark, &[], strong) } else { line_job(&text, lang, pal.dark, &ranges, strong) };
                    let galley = ui.fonts_mut(|fo| fo.layout_job(job));
                    ui.painter().galley(Pos2::new(rect.left() + 104.0, rect.center().y - galley.size().y / 2.0), galley, fg);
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

fn split_view(ui: &mut Ui, d: &mut DiffState, pal: &Palette, tab_size: usize, can_lines: bool, act: &mut Option<Act>) {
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
    let side_w = 48.0 + max_columns(f, tab_size) as f32 * cw + 24.0;
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::both().id_salt("diff_split").auto_shrink([false, false]).show_rows(ui, LINE_H, rows.len(), |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let half = (ui.available_width() / 2.0).max(side_w);
        let w = half * 2.0;
        for i in range {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, LINE_H), Sense::click());
            match rows[i] {
                SRow::Header(h) => hunk_header(ui, rect, d, h, pal, false, act),
                SRow::Pair(a, b) => {
                    let ranges = match (a, b) {
                        (Some((h1, l1)), Some((h2, l2))) if f.hunks[h1].lines[l1].kind == LineKind::Del => {
                            word_diff(&expand_tabs(&f.hunks[h1].lines[l1].content, tab_size), &expand_tabs(&f.hunks[h2].lines[l2].content, tab_size))
                        }
                        _ => (vec![], vec![]),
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
                        let rg = if side == 0 { &ranges.0 } else { &ranges.1 };
                        let strong = if side == 0 { pal.del_strong } else { pal.add_strong };
                        let _ = fg;
                        let job = line_job(&expand_tabs(&line.content, tab_size), lang, pal.dark, rg, strong);
                        let galley = ui.fonts_mut(|fo| fo.layout_job(job));
                        p.galley(Pos2::new(r.left() + 48.0, r.center().y - galley.size().y / 2.0), galley, fg);
                        if can_lines && resp.clicked() {
                            if let Some(pp) = resp.interact_pointer_pos() {
                                if r.contains(pp) && pp.x < r.left() + 44.0 && line.kind != LineKind::Context {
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
    if let Some((h, l)) = click {
        gutter_click(d, h, l, shift);
    }
    let _ = widgets::icon::DOT;
}
