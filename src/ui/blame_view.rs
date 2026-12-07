//! Blame and file history views.

use super::widgets;
use super::Ctx;
use crate::app::FalconApp;
use crate::git::diff::DiffSource;
use crate::tab::{BlameState, CenterView, HistoryState, RepoTab};
use egui::{Align2, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Ui, Vec2};
use git2::Oid;

pub fn open_blame(tab: &mut RepoTab, cx: &mut Ctx, path: String, at: Option<Oid>) {
    open_view(tab, cx, path, at, true);
}

/// Shows the content of a file (at a commit, or in the working tree) — blame is one click away.
pub fn open_file(tab: &mut RepoTab, cx: &mut Ctx, path: String, at: Option<Oid>) {
    open_view(tab, cx, path, at, false);
}

fn open_view(tab: &mut RepoTab, cx: &mut Ctx, path: String, at: Option<Oid>, blame: bool) {
    tab.view = CenterView::Blame(Box::new(BlameState { path: path.clone(), at, blame, lines: None, blame_requested: false, text: None, binary: false, error: None }));
    load_text(tab, cx);
    if blame {
        load_blame(tab, cx);
    }
}

fn load_text(tab: &mut RepoTab, cx: &mut Ctx) {
    let CenterView::Blame(b) = &tab.view else { return };
    let (path, at) = (b.path.clone(), b.at);
    let repo = tab.path.clone();
    let id = tab.id;
    cx.jobs.spawn(id, move |_| {
        let res = git2::Repository::open(&repo).map_err(anyhow::Error::from).and_then(|r| crate::git::diff::file_at(&r, at, &path));
        Box::new(move |app: &mut FalconApp| {
            if let Some(t) = app.tab_mut(id) {
                if let CenterView::Blame(b) = &mut t.view {
                    match res {
                        Ok(bytes) if bytes.iter().take(8000).any(|c| *c == 0) => {
                            b.binary = true;
                            b.text = Some(vec![]);
                        }
                        Ok(bytes) => b.text = Some(String::from_utf8_lossy(&bytes).lines().map(|l| l.to_string()).collect()),
                        Err(e) => b.error = Some(e.to_string()),
                    }
                }
            }
        })
    });
}

fn load_blame(tab: &mut RepoTab, cx: &mut Ctx) {
    let CenterView::Blame(b) = &mut tab.view else { return };
    if b.blame_requested {
        return;
    }
    b.blame_requested = true;
    let (path, at) = (b.path.clone(), b.at);
    let repo = tab.path.clone();
    let id = tab.id;
    cx.jobs.spawn(id, move |_| {
        let res = git2::Repository::open(&repo).map_err(anyhow::Error::from).and_then(|r| crate::git::history::blame(&r, &path, at));
        Box::new(move |app: &mut FalconApp| {
            if let Some(t) = app.tab_mut(id) {
                if let CenterView::Blame(b) = &mut t.view {
                    match res {
                        Ok(l) => b.lines = Some(l),
                        Err(e) => b.error = Some(e.to_string()),
                    }
                }
            }
        })
    });
}

pub fn open_history(tab: &mut RepoTab, cx: &mut Ctx, path: String) {
    tab.view = CenterView::History(Box::new(HistoryState { path: path.clone(), entries: None, selected: None, diff: None, error: None }));
    let repo = tab.path.clone();
    let id = tab.id;
    cx.jobs.spawn(id, move |_| {
        let res = git2::Repository::open(&repo).map_err(anyhow::Error::from).and_then(|r| crate::git::history::file_history(&r, &path, 2000));
        Box::new(move |app: &mut FalconApp| {
            if let Some(t) = app.tab_mut(id) {
                if let CenterView::History(h) = &mut t.view {
                    match res {
                        Ok(e) => h.entries = Some(e),
                        Err(e) => h.error = Some(e.to_string()),
                    }
                }
            }
        })
    });
}

fn load_history_diff(tab: &mut RepoTab, cx: &mut Ctx, oid: Oid, path: String) {
    let repo = tab.path.clone();
    let id = tab.id;
    let ctx_lines = cx.settings.diff_context;
    cx.jobs.spawn(id, move |_| {
        let res = git2::Repository::open(&repo)
            .map_err(anyhow::Error::from)
            .and_then(|r| crate::git::diff::file_diff(&r, &DiffSource::Commit(oid), &path, None, ctx_lines, false));
        Box::new(move |app: &mut FalconApp| {
            if let Some(t) = app.tab_mut(id) {
                if let CenterView::History(h) = &mut t.view {
                    if let Ok(d) = res {
                        h.diff = Some(d);
                    }
                }
            }
        })
    });
}

pub fn show(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx) {
    let pal = cx.pal;
    let mut close = false;
    let mut select: Option<Oid> = None;
    let mut load: Option<(Oid, String)> = None;
    let mut want_blame = false;
    let mut history: Option<String> = None;
    match &mut tab.view {
        CenterView::Blame(b) => {
            let sub = b.at.map(|o| o.to_string()[..7].to_string());
            let mut mode = b.blame;
            blame_header(ui, &pal, &b.path, sub, &mut mode, &mut close, &mut history);
            if mode != b.blame {
                b.blame = mode;
                if mode && !b.blame_requested {
                    want_blame = true;
                }
            }
            let lang = crate::syntax::lang_for(&b.path);
            if let Some(e) = &b.error {
                ui.label(RichText::new(e).color(pal.error));
            } else if !b.blame {
                match &b.text {
                    Some(_) if b.binary => {
                        ui.add_space(30.0);
                        ui.vertical_centered(|ui| ui.label(RichText::new("Binary file").color(pal.text_weak)));
                    }
                    Some(text) => {
                        let digits = text.len().max(1).to_string().len() as f32;
                        let gutter = 16.0 + digits * 8.0;
                        let char_w = ui.fonts_mut(|f| f.glyph_width(&FontId::monospace(12.5), 'M'));
                        let max_chars = text.iter().map(|l| l.chars().count() + l.matches('\t').count() * 3).max().unwrap_or(0);
                        let width = (gutter + 16.0 + max_chars as f32 * char_w + 40.0).max(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 0.0;
                        egui::ScrollArea::both().id_salt("file_view").auto_shrink([false, false]).show_rows(ui, 18.0, text.len(), |ui, range| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            for i in range {
                                let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 18.0), Sense::hover());
                                if resp.hovered() {
                                    ui.painter().rect_filled(rect, CornerRadius::ZERO, pal.hover);
                                }
                                ui.painter().text(Pos2::new(rect.left() + gutter, rect.center().y), Align2::RIGHT_CENTER, (i + 1).to_string(), FontId::monospace(11.0), pal.text_weak);
                                let line = text[i].replace('\t', "    ");
                                let mut job = egui::text::LayoutJob::default();
                                for (a, z, c) in crate::syntax::highlight(&line, lang, pal.dark) {
                                    job.append(&line[a..z], 0.0, egui::TextFormat::simple(FontId::monospace(12.5), c));
                                }
                                let g = ui.fonts_mut(|f| f.layout_job(job));
                                ui.painter().galley(Pos2::new(rect.left() + gutter + 16.0, rect.center().y - g.size().y / 2.0), g, pal.text);
                            }
                        });
                    }
                    None => {
                        ui.vertical_centered(|ui| ui.spinner());
                    }
                }
            } else if let Some(lines) = &b.lines {
                let style = cx.settings.date_style;
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::ScrollArea::both().auto_shrink([false, false]).show_rows(ui, 18.0, lines.len(), |ui, range| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for i in range {
                        let l = &lines[i];
                        let w = ui.available_width().max(900.0);
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 18.0), Sense::click());
                        let color = crate::theme::avatar_color(&l.oid.to_string());
                        ui.painter().rect_filled(Rect::from_min_size(rect.min, Vec2::new(3.0, 18.0)), CornerRadius::ZERO, color);
                        if resp.hovered() {
                            ui.painter().rect_filled(rect, CornerRadius::ZERO, pal.hover);
                        }
                        let p = ui.painter();
                        if l.first_in_hunk {
                            p.line_segment([rect.left_top(), rect.right_top()], egui::Stroke::new(1.0, pal.border));
                            let info = format!("{} {}  {}", &l.oid.to_string()[..7], l.author, widgets::format_time(l.time, style));
                            p.with_clip_rect(Rect::from_min_size(rect.min, Vec2::new(300.0, 18.0)))
                                .text(rect.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, info, FontId::proportional(11.5), pal.text_weak);
                        }
                        p.text(Pos2::new(rect.left() + 340.0, rect.center().y), Align2::RIGHT_CENTER, l.line_no.to_string(), FontId::monospace(11.0), pal.text_weak);
                        let text = l.content.replace('\t', "    ");
                        let spans = crate::syntax::highlight(&text, lang, pal.dark);
                        let mut job = egui::text::LayoutJob::default();
                        for (a, b, c) in spans {
                            job.append(&text[a..b], 0.0, egui::TextFormat::simple(FontId::monospace(12.5), c));
                        }
                        let g = ui.fonts_mut(|f| f.layout_job(job));
                        ui.painter().galley(Pos2::new(rect.left() + 350.0, rect.center().y - g.size().y / 2.0), g, pal.text);
                        if resp.clicked() && !l.oid.is_zero() {
                            select = Some(l.oid);
                        }
                        resp.on_hover_text(format!("{}\n{}", l.summary, l.oid));
                    }
                });
            } else {
                ui.vertical_centered(|ui| ui.spinner());
            }
        }
        CenterView::History(h) => {
            header(ui, &pal, &format!("History: {}", h.path), None, &mut close);
            if let Some(e) = &h.error {
                ui.label(RichText::new(e).color(pal.error));
            } else if let Some(entries) = &h.entries {
                let style = cx.settings.date_style;
                egui::Panel::left(egui::Id::unique("history_list"))
                    .resizable(true)
                    .default_size(380.0)
                    .frame(egui::Frame::new().fill(pal.panel))
                    .show(ui, |ui| {
                        ui.label(RichText::new(format!("{} commit(s)", entries.len())).color(pal.text_weak));
                        ui.spacing_mut().item_spacing.y = 0.0;
                        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 40.0, entries.len(), |ui, range| {
                            for i in range {
                                let e = &entries[i];
                                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::click());
                                if h.selected == Some(i) {
                                    ui.painter().rect_filled(rect, CornerRadius::ZERO, pal.selection);
                                } else if resp.hovered() {
                                    ui.painter().rect_filled(rect, CornerRadius::ZERO, pal.hover);
                                }
                                let p = ui.painter().with_clip_rect(rect);
                                p.text(rect.left_top() + Vec2::new(8.0, 4.0), Align2::LEFT_TOP, &e.summary, FontId::proportional(13.0), pal.text);
                                p.text(
                                    rect.left_top() + Vec2::new(8.0, 22.0),
                                    Align2::LEFT_TOP,
                                    format!("{}  {}  {}", &e.oid.to_string()[..7], e.author, widgets::format_time(e.time, style)),
                                    FontId::proportional(11.0),
                                    pal.text_weak,
                                );
                                if resp.clicked() {
                                    h.selected = Some(i);
                                    load = Some((e.oid, e.path.clone()));
                                }
                                if resp.double_clicked() {
                                    select = Some(e.oid);
                                }
                            }
                        });
                    });
                match &h.diff {
                    Some(d) => mini_diff(ui, d, &pal),
                    None => {
                        ui.add_space(30.0);
                        ui.vertical_centered(|ui| ui.label(RichText::new("Select a commit to see the changes to this file").color(pal.text_weak)));
                    }
                }
            } else {
                ui.vertical_centered(|ui| ui.spinner());
            }
        }
        _ => {}
    }
    if let Some((oid, path)) = load {
        load_history_diff(tab, cx, oid, path);
    }
    if want_blame {
        load_blame(tab, cx);
    }
    if let Some(p) = history {
        open_history(tab, cx, p);
        return;
    }
    if close {
        tab.view = CenterView::Graph;
    }
    if let Some(oid) = select {
        tab.select_commit(oid, cx.jobs);
        if let Some(&r) = tab.graph.index.get(&oid) {
            tab.graph_ui.scroll_to_row = Some(r);
        }
    }
}

/// Header of the file / blame view: path, revision, File|Blame toggle, history, close.
fn blame_header(ui: &mut Ui, pal: &crate::theme::Palette, path: &str, sub: Option<String>, blame: &mut bool, close: &mut bool, history: &mut Option<String>) {
    egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(widgets::icon::FILE).color(pal.text_weak));
            ui.label(RichText::new(path).strong());
            if let Some(s) = sub {
                ui.label(RichText::new(format!("at {s}")).color(pal.text_weak));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("\u{f05cd}").on_hover_text("Close (Esc)").clicked() {
                    *close = true;
                }
                widgets::segmented(ui, blame, &[(true, widgets::icon::BLAME, "Blame"), (false, widgets::icon::FILE, "File")], pal);
                if ui.button(format!("{} History", widgets::icon::HISTORY)).on_hover_text("Commits that changed this file").clicked() {
                    *history = Some(path.to_string());
                }
            });
        });
    });
}

fn header(ui: &mut Ui, pal: &crate::theme::Palette, title: &str, sub: Option<String>, close: &mut bool) {
    egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).strong());
            if let Some(s) = sub {
                ui.label(RichText::new(format!("at {s}")).color(pal.text_weak));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("\u{f05cd}").on_hover_text("Close (Esc)").clicked() {
                    *close = true;
                }
            });
        });
    });
}

fn mini_diff(ui: &mut Ui, d: &crate::git::FileDiff, pal: &crate::theme::Palette) {
    use crate::git::LineKind;
    let mut rows: Vec<(Option<usize>, usize, usize)> = Vec::new();
    for (hi, h) in d.hunks.iter().enumerate() {
        rows.push((None, hi, 0));
        for li in 0..h.lines.len() {
            rows.push((Some(li), hi, li));
        }
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::both().id_salt("hist_diff").auto_shrink([false, false]).show_rows(ui, 18.0, rows.len(), |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for i in range {
            let (line, hi, li) = rows[i];
            let w = ui.available_width().max(700.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 18.0), Sense::hover());
            match line {
                None => {
                    ui.painter().rect_filled(rect, CornerRadius::ZERO, pal.hunk_bg);
                    ui.painter().text(rect.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, &d.hunks[hi].header, FontId::monospace(11.5), pal.text_weak);
                }
                Some(_) => {
                    let l = &d.hunks[hi].lines[li];
                    let (bg, fg, s) = match l.kind {
                        LineKind::Add => (pal.add_bg, pal.add_fg, "+"),
                        LineKind::Del => (pal.del_bg, pal.del_fg, "-"),
                        _ => (egui::Color32::TRANSPARENT, pal.text, " "),
                    };
                    ui.painter().rect_filled(rect, CornerRadius::ZERO, bg);
                    ui.painter().text(rect.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, format!("{s} {}", l.content.replace('\t', "    ")), FontId::monospace(12.5), fg);
                }
            }
        }
    });
}
