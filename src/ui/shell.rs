//! Window layout: tab strip, then either the welcome page or a repository view.

use super::{widgets, Ctx};
use crate::app::{Action, FalconApp, Tab};
use crate::tab::{CenterView, RepoTab};
use crate::theme::Palette;
use egui::{Align2, Color32, CornerRadius, FontId, Frame, Margin, RichText, Sense, Stroke, Ui, Vec2};

pub fn show(app: &mut FalconApp, ui: &mut Ui, pal: &Palette) {
    tab_strip(app, ui, pal);
    let modal_open = app.palette.is_some() || app.prefs.is_some() || !app.auth.is_empty();
    let FalconApp { tabs, settings, jobs, toasts, actions, active, git_cli, integ_cache, global_busy, .. } = app;
    let mut cx = Ctx { settings, jobs, toasts, actions, pal: *pal, git_cli: *git_cli, integ: integ_cache, modal_open };
    let Some(tab) = tabs.get_mut(*active) else { return };
    match tab {
        Tab::Welcome(w) => {
            super::welcome::show(w, ui, &mut cx, global_busy);
        }
        Tab::Repo(r) => repo_view(r, ui, &mut cx, global_busy),
    }
}

fn tab_strip(app: &mut FalconApp, ui: &mut Ui, pal: &Palette) {
    egui::Panel::top("tab_strip")
        .exact_size(32.0)
        .frame(Frame::new().fill(pal.header).inner_margin(Margin { left: 6, right: 6, top: 3, bottom: 0 }))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let mut select = None;
                let mut close = None;
                for (i, t) in app.tabs.iter().enumerate() {
                    let active = i == app.active;
                    let title = t.title();
                    let busy = matches!(t, Tab::Repo(r) if r.is_busy());
                    let w = 170.0;
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 29.0), Sense::click());
                    let fill = if active { pal.panel } else if resp.hovered() { pal.panel_alt.gamma_multiply(0.7) } else { pal.header };
                    ui.painter().rect_filled(rect, CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 }, fill);
                    if active {
                        ui.painter().line_segment([rect.left_top() + Vec2::new(6.0, 0.5), rect.right_top() + Vec2::new(-6.0, 0.5)], Stroke::new(2.0, pal.accent));
                    }
                    let icon = match t {
                        Tab::Welcome(_) => widgets::icon::PLUS,
                        Tab::Repo(_) => widgets::icon::FOLDER,
                    };
                    ui.painter().text(rect.left_center() + Vec2::new(10.0, 0.0), Align2::LEFT_CENTER, icon, FontId::proportional(12.0), pal.text_weak);
                    let text_rect = egui::Rect::from_min_max(rect.left_top() + Vec2::new(26.0, 0.0), rect.right_bottom() - Vec2::new(24.0, 0.0));
                    let galley = ui.fonts_mut(|f| f.layout_no_wrap(title.clone(), FontId::proportional(12.5), if active { pal.text } else { pal.text_weak }));
                    ui.painter().with_clip_rect(text_rect).galley(text_rect.left_center() - Vec2::new(0.0, galley.size().y / 2.0), galley, pal.text);
                    let close_rect = egui::Rect::from_center_size(rect.right_center() - Vec2::new(12.0, 0.0), Vec2::splat(16.0));
                    let close_resp = ui.interact(close_rect, ui.scope_id().with(("tabclose", i)), Sense::click());
                    if busy {
                        egui::Spinner::new().size(11.0).paint_at(ui, close_rect);
                    } else if resp.hovered() || close_resp.hovered() || active {
                        let c = if close_resp.hovered() { pal.error } else { pal.text_weak };
                        ui.painter().text(close_rect.center(), Align2::CENTER_CENTER, "\u{e5cd}", FontId::proportional(10.0), c);
                    }
                    if close_resp.clicked() || resp.middle_clicked() {
                        close = Some(i);
                    } else if resp.clicked() {
                        select = Some(i);
                    }
                    if let Tab::Repo(r) = t {
                        resp.on_hover_text(&r.path);
                    }
                }
                if ui.add(egui::Button::new(RichText::new("\u{e145}").size(13.0)).frame(false).min_size(Vec2::new(28.0, 26.0))).on_hover_text("New tab (Ctrl+T)").clicked() {
                    app.actions.push(Action::NewTab);
                }
                if let Some(i) = select {
                    app.active = i;
                }
                if let Some(i) = close {
                    app.actions.push(Action::CloseTab(i));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::new(RichText::new(widgets::icon::SETTINGS).size(15.0)).frame(false)).on_hover_text("Preferences (Ctrl+,)").clicked() {
                        app.actions.push(Action::ShowPrefs);
                    }
                    if ui.add(egui::Button::new(RichText::new(widgets::icon::COMMAND).size(14.0)).frame(false)).on_hover_text("Command palette (Ctrl+P)").clicked() {
                        app.actions.push(Action::ShowPalette);
                    }
                    super::update_ui::tab_strip_button(app, ui, pal);
                });
            });
        });
}

fn repo_view(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, global_busy: &[crate::tab::Busy]) {
    let pal = cx.pal;
    egui::Panel::top("toolbar")
        .exact_size(56.0)
        .frame(Frame::new().fill(pal.panel).inner_margin(Margin::symmetric(8, 4)).stroke(Stroke::new(1.0, pal.border)))
        .show(ui, |ui| super::toolbar::show(tab, ui, cx));

    status_bar(tab, ui, cx, global_busy);

    if tab.show_terminal || tab.show_log {
        egui::Panel::bottom("bottom_dock")
            .resizable(true)
            .default_size(220.0)
            .size_range(80.0..=800.0)
            .frame(Frame::new().fill(pal.panel).inner_margin(Margin::same(4)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.selectable_label(tab.show_terminal, "Terminal").clicked() {
                        tab.show_terminal = true;
                        tab.show_log = false;
                    }
                    if ui.selectable_label(tab.show_log && !tab.show_terminal, "Activity log").clicked() {
                        tab.show_log = true;
                        tab.show_terminal = false;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::small_icon_button(ui, "\u{e5cd}", "Close").clicked() {
                            tab.show_terminal = false;
                            tab.show_log = false;
                        }
                    });
                });
                ui.separator();
                if tab.show_terminal {
                    super::terminal::show(tab, ui, cx);
                } else {
                    activity_log(tab, ui, &pal);
                }
            });
    }

    if cx.settings.sidebar_open && cx.settings.sidebar_collapsed {
        egui::Panel::left("sidebar_mini")
            .exact_size(48.0)
            .frame(Frame::new().fill(pal.panel).stroke(Stroke::new(1.0, pal.border)))
            .show(ui, |ui| super::sidebar::show_collapsed(tab, ui, cx));
    } else if cx.settings.sidebar_open {
        egui::Panel::left("sidebar")
            .resizable(true)
            .default_size(250.0)
            .size_range(160.0..=500.0)
            .frame(Frame::new().fill(pal.panel).stroke(Stroke::new(1.0, pal.border)))
            .show(ui, |ui| super::sidebar::show(tab, ui, cx));
    }
    if cx.settings.detail_open {
        egui::Panel::right("detail")
            .resizable(true)
            .default_size(380.0)
            .size_range(260.0..=900.0)
            .frame(Frame::new().fill(pal.panel).stroke(Stroke::new(1.0, pal.border)))
            .show(ui, |ui| super::detail::show(tab, ui, cx));
    }

    egui::CentralPanel::default().frame(Frame::new().fill(pal.bg)).show(ui, |ui| {
        if let Some(err) = tab.load_error.clone() {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Could not open repository").size(18.0).color(pal.error));
                ui.label(err);
                if ui.button("Retry").clicked() {
                    tab.refresh(cx.jobs, cx.settings, true);
                }
            });
            return;
        }
        state_banner(tab, ui, cx);
        match &tab.view {
            CenterView::Graph => super::graph_view::show(tab, ui, cx),
            CenterView::Diff(_) => super::diff_view::show(tab, ui, cx),
            CenterView::Blame(_) | CenterView::History(_) => super::blame_view::show(tab, ui, cx),
            CenterView::Merge(_) => super::merge_tool::show(tab, ui, cx),
            CenterView::Rebase(_) => super::rebase_view::show(tab, ui, cx),
            CenterView::Pr(_) | CenterView::Issue(_) => super::integrations_ui::show_center(tab, ui, cx),
            CenterView::Editor(_) => super::editor::show(tab, ui, cx),
        }
    });

    super::dialogs::show(tab, ui.ctx(), cx);
}

fn state_banner(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx) {
    let Some(info) = &tab.info else { return };
    if info.state == crate::git::RepoOpState::Clean {
        return;
    }
    let pal = cx.pal;
    let state = info.state;
    let conflicts = tab.status.conflicted.len();
    Frame::new()
        .fill(pal.warn.gamma_multiply(0.18))
        .stroke(Stroke::new(1.0, pal.warn))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(widgets::icon::WARN).color(pal.warn));
                let mut text = state.label().to_string();
                if conflicts > 0 {
                    text.push_str(&format!(" — {conflicts} conflicted file(s)"));
                }
                ui.label(RichText::new(text).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Abort").clicked() {
                        tab.abort_operation(cx.jobs);
                    }
                    if state == crate::git::RepoOpState::Rebase {
                        if ui.button("Skip").clicked() {
                            tab.skip_rebase(cx.jobs, cx.settings);
                        }
                    }
                    let label = if state == crate::git::RepoOpState::Rebase { "Continue rebase" } else { "Commit / Continue" };
                    if ui.add_enabled(conflicts == 0, egui::Button::new(label)).clicked() {
                        tab.continue_operation(cx.jobs, cx.settings);
                    }
                });
            });
        });
}

fn status_bar(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, global_busy: &[crate::tab::Busy]) {
    let pal = cx.pal;
    egui::Panel::bottom("status_bar")
        .exact_size(24.0)
        .frame(Frame::new().fill(pal.header).inner_margin(Margin::symmetric(8, 2)))
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                if let Some(b) = tab.busy.first().or(global_busy.first()) {
                    ui.add(egui::Spinner::new().size(12.0));
                    let secs = b.started.elapsed().as_secs();
                    let elapsed = if secs >= 3 { format!(" ({secs}s)") } else { String::new() };
                    let text = if b.progress.is_empty() { format!("{}…{elapsed}", b.label) } else { format!("{}: {}{elapsed}", b.label, b.progress) };
                    ui.label(RichText::new(text).size(11.5).color(pal.text_weak));
                    if tab.busy.len() > 1 {
                        ui.label(RichText::new(format!("(+{})", tab.busy.len() - 1)).size(11.0).color(pal.text_weak));
                    }
                } else if let Some(l) = tab.log.last() {
                    let c = if l.ok { pal.text_weak } else { pal.error };
                    ui.label(RichText::new(format!("{}  {}", l.time.format("%H:%M:%S"), l.text)).size(11.5).color(c));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if ui.add(egui::Label::new(RichText::new(format!("{}%", (cx.settings.zoom * 100.0).round())).size(11.0).color(pal.text_weak)).sense(Sense::click()))
                        .on_hover_text("Zoom (Ctrl+= / Ctrl+- / Ctrl+0). Click to reset")
                        .clicked()
                    {
                        cx.settings.zoom = 1.0;
                    }
                    if ui.add(egui::Label::new(RichText::new("Log").size(11.0).color(pal.text_weak)).sense(Sense::click())).clicked() {
                        tab.show_log = !tab.show_log;
                        tab.show_terminal = false;
                    }
                    if ui.add(egui::Label::new(RichText::new(format!("{} Terminal", widgets::icon::TERMINAL)).size(11.0).color(pal.text_weak)).sense(Sense::click())).clicked() {
                        tab.show_terminal = !tab.show_terminal;
                    }
                    let profile = cx.settings.profiles.get(cx.settings.active_profile).map(|p| p.name.clone()).unwrap_or_default();
                    ui.menu_button(RichText::new(format!("\u{f0d3} {profile}")).size(11.0).color(pal.text_weak), |ui| {
                        let n = cx.settings.profiles.len();
                        for i in 0..n {
                            let name = cx.settings.profiles[i].name.clone();
                            if ui.radio(cx.settings.active_profile == i, name).clicked() {
                                cx.settings.active_profile = i;
                                ui.close();
                            }
                        }
                        ui.separator();
                        if ui.button("Manage profiles…").clicked() {
                            cx.actions.push(Action::ShowPrefs);
                            ui.close();
                        }
                    });
                    let g = &tab.graph;
                    ui.label(
                        RichText::new(format!("{} commits{}", g.commits.len(), if g.truncated { "+" } else { "" }))
                            .size(11.0)
                            .color(pal.text_weak),
                    );
                });
            });
        });
}

fn activity_log(tab: &mut RepoTab, ui: &mut Ui, pal: &Palette) {
    egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
        for l in &tab.log {
            let c = if l.ok { pal.text } else { pal.error };
            ui.label(RichText::new(format!("{}  {}", l.time.format("%H:%M:%S"), l.text)).monospace().size(11.5).color(c));
        }
        if tab.log.is_empty() {
            ui.label(RichText::new("No activity yet").color(pal.text_weak));
        }
    });
    let _ = Color32::TRANSPARENT;
}
