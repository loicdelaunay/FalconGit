//! Interactive rebase editor.

use super::Ctx;
use crate::app::FalconApp;
use crate::git::history::{RebaseAction, RebaseItem};
use crate::tab::{CenterView, Done, RebaseState, RepoTab};
use egui::{Color32, CornerRadius, RichText, Sense, Ui, Vec2};
use git2::Oid;

pub fn start(tab: &mut RepoTab, cx: &mut Ctx, base: Oid, label: String) {
    tab.view = CenterView::Rebase(Box::new(RebaseState { base, onto_label: label, items: vec![], error: None, loaded: false, editing: None }));
    let path = tab.path.clone();
    let id = tab.id;
    cx.jobs.spawn(id, move |_| {
        let res = git2::Repository::open(&path).map_err(anyhow::Error::from).and_then(|r| crate::git::history::rebase_todo(&r, base));
        Box::new(move |app: &mut FalconApp| {
            if let Some(t) = app.tab_mut(id) {
                if let CenterView::Rebase(s) = &mut t.view {
                    s.loaded = true;
                    match res {
                        Ok(items) if items.is_empty() => s.error = Some("No commits to rebase".into()),
                        Ok(items) => s.items = items,
                        Err(e) => s.error = Some(e.to_string()),
                    }
                }
            }
        })
    });
}

fn action_color(a: RebaseAction, pal: &crate::theme::Palette) -> Color32 {
    match a {
        RebaseAction::Pick => pal.success,
        RebaseAction::Reword => Color32::from_rgb(0x5b, 0x9b, 0xf5),
        RebaseAction::Squash | RebaseAction::Fixup => pal.warn,
        RebaseAction::Drop => pal.error,
    }
}

pub fn show(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx) {
    let pal = cx.pal;
    let mut cancel = false;
    let mut run = false;
    let head = tab.head_branch().unwrap_or("HEAD").to_string();
    let CenterView::Rebase(s) = &mut tab.view else { return };
    egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Interactive rebase: {head} onto {}", s.onto_label)).strong().size(14.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
                let first_ok = s.items.iter().find(|i| i.action != RebaseAction::Drop).map(|i| !matches!(i.action, RebaseAction::Squash | RebaseAction::Fixup)).unwrap_or(true);
                if ui
                    .add_enabled(s.loaded && !s.items.is_empty() && first_ok, egui::Button::new(RichText::new("Start rebase").strong().color(Color32::WHITE)).fill(pal.accent))
                    .on_disabled_hover_text("The oldest kept commit cannot be squashed")
                    .clicked()
                {
                    run = true;
                }
                if ui.button("Reset").clicked() {
                    for it in s.items.iter_mut() {
                        it.action = RebaseAction::Pick;
                    }
                }
            });
        });
        ui.label(
            RichText::new("Newest commit on top. Keys on a hovered row: P pick · R reword · S squash · F fixup · D drop. Drag \u{f0945} or use \u{f0316}\u{f0313} to reorder.")
                .size(11.0)
                .color(pal.text_weak),
        );
    });
    if let Some(e) = &s.error {
        ui.label(RichText::new(e).color(pal.error));
    }
    if !s.loaded {
        ui.vertical_centered(|ui| ui.spinner());
    }
    // newest first in the UI; the items vector is oldest-first
    let n = s.items.len();
    let mut swap: Option<(usize, usize)> = None;
    let drag_id = ui.scope_id().with("rebase_drag");
    let mut drop_target: Option<usize> = None;
    let dragging: Option<usize> = ui.data(|d| d.get_temp(drag_id));
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for vi in 0..n {
            let i = n - 1 - vi;
            let item: &mut RebaseItem = &mut s.items[i];
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), if s.editing == Some(i) { 110.0 } else { 34.0 }), Sense::click_and_drag());
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(8.0, 3.0))).layout(egui::Layout::left_to_right(egui::Align::Min)));
            let bg = if dragging == Some(i) { pal.selection } else if resp.hovered() { pal.hover } else { Color32::TRANSPARENT };
            ui.painter().rect_filled(rect, CornerRadius::same(4), bg);
            ui.painter().rect_filled(egui::Rect::from_min_size(rect.min, Vec2::new(4.0, rect.height())), CornerRadius::ZERO, action_color(item.action, &pal));
            child.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("\u{f0945}").color(pal.text_weak));
                    for a in RebaseAction::ALL {
                        let sel = item.action == a;
                        let txt = RichText::new(&a.label()[..1]).strong().color(if sel { Color32::WHITE } else { pal.text_weak });
                        if ui.add(egui::Button::new(txt).fill(if sel { action_color(a, &pal) } else { pal.panel_alt }).min_size(Vec2::new(22.0, 20.0))).on_hover_text(a.label()).clicked() {
                            item.action = a;
                        }
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new(&item.oid.to_string()[..7]).monospace().color(pal.text_weak));
                    let summary_color = if item.action == RebaseAction::Drop { pal.text_weak } else { pal.text };
                    let mut text = RichText::new(item.message.lines().next().unwrap_or(&item.summary).to_string()).color(summary_color);
                    if item.action == RebaseAction::Drop {
                        text = text.strikethrough();
                    }
                    ui.label(text);
                    ui.label(RichText::new(&item.author).size(11.0).color(pal.text_weak));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if vi + 1 < n && ui.small_button("\u{f0313}").clicked() {
                            swap = Some((i, i - 1));
                        }
                        if vi > 0 && ui.small_button("\u{f0316}").clicked() {
                            swap = Some((i, i + 1));
                        }
                        if item.action == RebaseAction::Reword && s.editing != Some(i) && ui.small_button("\u{f1097} message").clicked() {
                            s.editing = Some(i);
                        }
                    });
                });
                if s.editing == Some(i) {
                    ui.add(egui::TextEdit::multiline(&mut item.message).desired_rows(3).desired_width(f32::INFINITY));
                    if ui.small_button("Done").clicked() {
                        s.editing = None;
                    }
                }
            });
            if resp.hovered() && !ui.ctx().egui_wants_keyboard_input() {
                ui.input(|inp| {
                    for (k, a) in [
                        (egui::Key::P, RebaseAction::Pick),
                        (egui::Key::R, RebaseAction::Reword),
                        (egui::Key::S, RebaseAction::Squash),
                        (egui::Key::F, RebaseAction::Fixup),
                        (egui::Key::D, RebaseAction::Drop),
                    ] {
                        if inp.key_pressed(k) {
                            item.action = a;
                        }
                    }
                });
            }
            if resp.drag_started() {
                ui.data_mut(|d| d.insert_temp(drag_id, i));
            }
            if dragging.is_some() && ui.rect_contains_pointer(rect) {
                drop_target = Some(i);
                ui.painter().line_segment([rect.left_top(), rect.right_top()], egui::Stroke::new(2.0, pal.accent));
            }
        }
    });
    if let Some(from) = dragging {
        if ui.input(|i| i.pointer.any_released()) {
            if let Some(to) = drop_target {
                if to != from {
                    let it = s.items.remove(from);
                    s.items.insert(to, it);
                }
            }
            ui.data_mut(|d| d.remove::<usize>(drag_id));
        }
    }
    if let Some((a, b)) = swap {
        s.items.swap(a, b);
    }
    if cancel {
        tab.view = CenterView::Graph;
        return;
    }
    if run {
        let base = s.base;
        let items = s.items.clone();
        let ident = cx.settings.identity_for(&tab.path);
        tab.op(cx.jobs, "Interactive rebase", move |r, _| {
            let before = r.head()?.target();
            let id = ident.as_ref().map(|(a, b)| (a.as_str(), b.as_str()));
            let new = crate::git::history::run_interactive_rebase(r, base, &items, id)?;
            let mut d = Done::msg(format!("Rebase complete: {} → {}", &before.map(|b| b.to_string()).unwrap_or_default()[..7.min(before.map(|_| 7).unwrap_or(0))], &new.to_string()[..7]));
            if let Some(b) = before {
                d.undo = Some(crate::tab::UndoAction::HeadMove { label: "interactive rebase".into(), before: b, after: new, hard: true });
            }
            d.select = Some(new);
            Ok(d)
        });
        tab.view = CenterView::Graph;
    }
}
