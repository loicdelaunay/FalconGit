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

/// The window has no native title bar (except on macOS): the tab strip acts as one.
pub const CUSTOM_TITLEBAR: bool = cfg!(not(target_os = "macos"));
const STRIP_H: f32 = 36.0;

fn window_button(ui: &mut Ui, kind: u8, pal: &Palette, maximized: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(46.0, STRIP_H), Sense::click());
    let hovered = resp.hovered();
    if hovered {
        let fill = if kind == 2 { Color32::from_rgb(0xc4, 0x2b, 0x1c) } else { pal.hover.gamma_multiply(2.5) };
        ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
    }
    let c = rect.center();
    let col = if hovered && kind == 2 { Color32::WHITE } else { pal.text };
    let st = Stroke::new(1.0, col);
    let p = ui.painter();
    match kind {
        0 => {
            p.line_segment([egui::pos2(c.x - 5.0, c.y), egui::pos2(c.x + 5.0, c.y)], st);
        }
        1 => {
            if maximized {
                p.rect_stroke(egui::Rect::from_center_size(c + Vec2::new(-1.5, 1.5), Vec2::splat(8.0)), CornerRadius::same(1), st, egui::StrokeKind::Middle);
                p.line_segment([egui::pos2(c.x - 3.0, c.y - 5.0), egui::pos2(c.x + 5.0, c.y - 5.0)], st);
                p.line_segment([egui::pos2(c.x + 5.0, c.y - 5.0), egui::pos2(c.x + 5.0, c.y + 3.0)], st);
            } else {
                p.rect_stroke(egui::Rect::from_center_size(c, Vec2::splat(10.0)), CornerRadius::same(1), st, egui::StrokeKind::Middle);
            }
        }
        _ => {
            p.line_segment([c + Vec2::new(-5.0, -5.0), c + Vec2::new(5.0, 5.0)], st);
            p.line_segment([c + Vec2::new(-5.0, 5.0), c + Vec2::new(5.0, -5.0)], st);
        }
    }
    resp
}

/// Lets the user resize the undecorated window from its edges.
pub fn edge_resize(ctx: &egui::Context) {
    if !CUSTOM_TITLEBAR || ctx.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false)) {
        return;
    }
    let Some(p) = ctx.input(|i| i.pointer.latest_pos()) else { return };
    let r = ctx.viewport_rect();
    let m = 5.0;
    let (l, rr, t, b) = (p.x - r.left() < m, r.right() - p.x < m, p.y - r.top() < m, r.bottom() - p.y < m);
    use egui::viewport::ResizeDirection as D;
    let dir = match (l, rr, t, b) {
        (true, _, true, _) => Some(D::NorthWest),
        (_, true, true, _) => Some(D::NorthEast),
        (true, _, _, true) => Some(D::SouthWest),
        (_, true, _, true) => Some(D::SouthEast),
        (true, ..) => Some(D::West),
        (_, true, ..) => Some(D::East),
        (_, _, true, _) => Some(D::North),
        (_, _, _, true) => Some(D::South),
        _ => None,
    };
    if let Some(d) = dir {
        let icon = match d {
            D::North | D::South => egui::CursorIcon::ResizeVertical,
            D::East | D::West => egui::CursorIcon::ResizeHorizontal,
            D::NorthWest | D::SouthEast => egui::CursorIcon::ResizeNwSe,
            _ => egui::CursorIcon::ResizeNeSw,
        };
        ctx.set_cursor_icon(icon);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(d));
        }
    }
}

fn tab_strip(app: &mut FalconApp, ui: &mut Ui, pal: &Palette) {
    egui::Panel::top("tab_strip")
        .exact_size(STRIP_H)
        .frame(Frame::new().fill(pal.header).inner_margin(Margin { left: 8, right: 0, top: 0, bottom: 0 }))
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                // app mark
                ui.label(RichText::new(widgets::icon::BRANCH).size(17.0).color(pal.accent));
                ui.add_space(6.0);
                let mut select = None;
                let mut close = None;
                let mut moved = None;
                let count = app.tabs.len();
                let n = count.max(1) as f32;
                // room for the buttons on the right (and the update button when shown)
                let reserve = 360.0 + super::update_ui::tab_strip_button_width(app);
                // many tabs: they shrink (down to the icon and the close button) rather than overflow
                let w = ((ui.available_width() - reserve) / n).clamp(56.0, 190.0);
                let step = w + ui.spacing().item_spacing.x;
                let ctx = ui.ctx().clone();
                let mut first_left = 0.0;
                let mut draws = Vec::with_capacity(count);
                let mut lifted = None;
                for (i, t) in app.tabs.iter().enumerate() {
                    let id = egui::Id::unique(("tab", t.key()));
                    let (slot, _) = ui.allocate_exact_size(Vec2::new(w, STRIP_H), Sense::hover());
                    if i == 0 {
                        first_left = slot.left();
                    }
                    let resp = ui.interact(slot, id, Sense::click_and_drag());
                    // drag a tab sideways to reorder: it follows the pointer, the others slide aside
                    if resp.drag_started() {
                        let grab = resp.interact_pointer_pos().map_or(w / 2.0, |p| p.x - slot.left());
                        ctx.data_mut(|d| d.insert_temp(id.with("grab"), grab));
                        select = Some(i);
                    }
                    let dragging = resp.dragged();
                    let x = if dragging {
                        let grab = ctx.data(|d| d.get_temp::<f32>(id.with("grab"))).unwrap_or(w / 2.0);
                        let last = first_left + (count - 1) as f32 * step;
                        let x = ctx.pointer_interact_pos().map_or(slot.left(), |p| (p.x - grab).clamp(first_left, last.max(first_left)));
                        let target = (((x - first_left) / step).round().max(0.0) as usize).min(count - 1);
                        if target != i {
                            moved = Some((i, target));
                        }
                        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                        ctx.animate_value_with_time(id.with("x"), x, 0.0)
                    } else {
                        ctx.animate_value_with_time(id.with("x"), slot.left(), 0.14)
                    };
                    let rect = egui::Rect::from_min_max(egui::pos2(x, slot.top() + 5.0), egui::pos2(x + w, slot.bottom()));
                    let close_rect = egui::Rect::from_center_size(rect.right_center() - Vec2::new(14.0, 0.0), Vec2::splat(18.0));
                    let close_resp = ui.interact(close_rect, id.with("close"), Sense::click());
                    if close_resp.clicked() || resp.middle_clicked() {
                        close = Some(i);
                    } else if resp.clicked() {
                        select = Some(i);
                    }
                    let draw = TabDraw {
                        rect,
                        close_rect,
                        title: t.title(),
                        welcome: matches!(t, Tab::Welcome(_)),
                        busy: matches!(t, Tab::Repo(r) if r.is_busy()),
                        active: i == app.active,
                        hovered: resp.hovered() && !dragging,
                        close_hovered: close_resp.hovered(),
                    };
                    if let Tab::Repo(r) = t {
                        if !dragging {
                            resp.on_hover_text(&r.path);
                        }
                    }
                    if dragging {
                        lifted = Some(draw);
                    } else {
                        draws.push(draw);
                    }
                }
                // the dragged tab is painted last, above the others
                for d in &draws {
                    paint_tab(ui, pal, d, false);
                }
                if let Some(d) = &lifted {
                    paint_tab(ui, pal, d, true);
                }
                if ui.add(egui::Button::new(RichText::new(widgets::icon::PLUS).size(16.0)).frame(false).min_size(Vec2::new(30.0, 28.0))).on_hover_text("New tab (Ctrl+T)").clicked() {
                    app.actions.push(Action::NewTab);
                }
                if let Some(i) = select {
                    app.active = i;
                }
                if let Some((from, to)) = moved {
                    app.move_tab(from, to);
                }
                if let Some(i) = close {
                    app.actions.push(Action::CloseTab(i));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
                    if CUSTOM_TITLEBAR {
                        if window_button(ui, 2, pal, maximized).on_hover_text("Close").clicked() {
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if window_button(ui, 1, pal, maximized).on_hover_text(if maximized { "Restore" } else { "Maximize" }).clicked() {
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                        }
                        if window_button(ui, 0, pal, maximized).on_hover_text("Minimize").clicked() {
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                        ui.add_space(8.0);
                    }
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if ui.add(egui::Button::new(RichText::new(widgets::icon::SETTINGS).size(17.0)).frame(false)).on_hover_text("Preferences (Ctrl+,)").clicked() {
                        app.actions.push(Action::ShowPrefs);
                    }
                    if ui.add(egui::Button::new(RichText::new(widgets::icon::COMMAND).size(16.0)).frame(false)).on_hover_text("Command palette (Ctrl+P)").clicked() {
                        app.actions.push(Action::ShowPalette);
                    }
                    super::update_ui::tab_strip_button(app, ui, pal);
                    // the remaining empty space drags the window
                    if CUSTOM_TITLEBAR {
                        let free = ui.available_rect_before_wrap();
                        if free.width() > 4.0 {
                            let drag = ui.interact(free, ui.scope_id().with("titlebar_drag"), Sense::click_and_drag());
                            if drag.double_clicked() {
                                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                            } else if drag.drag_started() {
                                ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                            }
                        }
                    }
                });
            });
        });
}

/// What the tab strip paints for one tab.
struct TabDraw {
    rect: egui::Rect,
    close_rect: egui::Rect,
    title: String,
    welcome: bool,
    busy: bool,
    active: bool,
    hovered: bool,
    close_hovered: bool,
}

fn paint_tab(ui: &Ui, pal: &Palette, d: &TabDraw, lifted: bool) {
    let painter = ui.painter();
    let rect = d.rect;
    let radius = CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 };
    if lifted {
        // soft shadow under the tab being dragged
        painter.rect_filled(rect.translate(Vec2::new(0.0, 2.0)).expand(2.0), CornerRadius { nw: 10, ne: 10, sw: 0, se: 0 }, Color32::from_black_alpha(if pal.dark { 90 } else { 40 }));
    }
    let fill = if d.active || lifted { pal.panel } else if d.hovered { pal.panel_alt.gamma_multiply(0.7) } else { pal.header };
    painter.rect_filled(rect, radius, fill);
    if d.active || lifted {
        painter.line_segment([rect.left_top() + Vec2::new(8.0, 0.5), rect.right_top() + Vec2::new(-8.0, 0.5)], Stroke::new(2.0, pal.accent));
    }
    let strong = d.active || lifted;
    let icon = if d.welcome { widgets::icon::PLUS } else { widgets::icon::FOLDER };
    painter.text(rect.left_center() + Vec2::new(12.0, 0.0), Align2::LEFT_CENTER, icon, FontId::proportional(14.0), if strong { pal.accent } else { pal.text_weak });
    let text_rect = egui::Rect::from_min_max(rect.left_top() + Vec2::new(32.0, 0.0), rect.right_bottom() - Vec2::new(26.0, 0.0));
    let font = if strong { crate::theme::medium(13.0) } else { FontId::proportional(13.0) };
    if text_rect.width() > 6.0 {
        let galley = painter.layout_no_wrap(d.title.clone(), font, if strong { pal.text } else { pal.text_weak });
        painter.with_clip_rect(text_rect).galley(text_rect.left_center() - Vec2::new(0.0, galley.size().y / 2.0), galley, pal.text);
    }
    if d.busy {
        egui::Spinner::new().size(12.0).paint_at(ui, d.close_rect);
    } else if d.hovered || d.close_hovered || strong {
        if d.close_hovered {
            painter.circle_filled(d.close_rect.center(), 9.0, pal.hover.gamma_multiply(3.0));
        }
        let c = if d.close_hovered { pal.text } else { pal.text_weak };
        painter.text(d.close_rect.center(), Align2::CENTER_CENTER, widgets::icon::CROSS, FontId::proportional(13.0), c);
    }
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
                        if widgets::small_icon_button(ui, "\u{f05cd}", "Close").clicked() {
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
        if let Some((since, skip)) = tab.pending_merge_tool.clone() {
            if since.elapsed() > std::time::Duration::from_secs(15) {
                tab.pending_merge_tool = None;
            } else if let Some(f) = tab.status.conflicted.iter().find(|f| Some(&f.path) != skip.as_ref()) {
                let path = f.path.clone();
                tab.pending_merge_tool = None;
                tab.selection = crate::tab::Selection::Wip;
                super::merge_tool::open(tab, cx, path);
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
            }
        }
        let center_rect = ui.max_rect();
        match &tab.view {
            CenterView::Graph => super::graph_view::show(tab, ui, cx),
            CenterView::Diff(_) => super::diff_view::show(tab, ui, cx),
            CenterView::Blame(_) | CenterView::History(_) => super::blame_view::show(tab, ui, cx),
            CenterView::Merge(_) => super::merge_tool::show(tab, ui, cx),
            CenterView::Rebase(_) => super::rebase_view::show(tab, ui, cx),
            CenterView::Pr(_) | CenterView::Issue(_) => super::integrations_ui::show_center(tab, ui, cx),
            CenterView::Editor(_) => super::editor::show(tab, ui, cx),
        }
        activity_pill(tab, ui, center_rect, &cx.pal);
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

/// Floating pill over the central view while an action runs (after a short delay, so that quick
/// actions do not flash): circular progress, what is running and its progress.
fn activity_pill(tab: &RepoTab, ui: &Ui, area: egui::Rect, pal: &Palette) {
    const DELAY: f32 = 0.3;
    let shown: Vec<&crate::tab::Busy> = tab.busy.iter().filter(|b| b.label != "Auto-fetch").collect();
    let Some(b) = shown.iter().find(|b| b.started.elapsed().as_secs_f32() >= DELAY) else {
        if let Some(b) = shown.first() {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f32((DELAY - b.started.elapsed().as_secs_f32()).max(0.01)));
        }
        return;
    };
    // above the bar of the selected lines of a diff
    let lift = if matches!(&tab.view, CenterView::Diff(d) if !d.selected.is_empty()) { 64.0 } else { 18.0 };
    egui::Area::new(egui::Id::unique(("activity_pill", tab.id)))
        .order(egui::Order::Middle)
        .interactable(false)
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(egui::pos2(area.center().x, area.bottom() - lift))
        .show(ui.ctx(), |ui| {
            Frame::new()
                .fill(pal.panel)
                .stroke(Stroke::new(1.0, pal.border))
                .corner_radius(CornerRadius::same(18))
                .shadow(egui::epaint::Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(90) })
                .inner_margin(Margin { left: 10, right: 14, top: 7, bottom: 7 })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                        widgets::progress_ring(ui, r.center(), 8.0, widgets::progress_fraction(&b.progress), pal.accent, pal);
                        ui.label(RichText::new(format!("{}…", b.label)).strong());
                        if !b.progress.is_empty() {
                            let p: String = b.progress.chars().take(60).collect();
                            ui.label(RichText::new(p).color(pal.text_weak).size(12.0));
                        }
                        let secs = b.started.elapsed().as_secs();
                        if secs >= 3 {
                            ui.label(RichText::new(format!("{secs}s")).color(pal.text_weak).size(12.0));
                        }
                        if shown.len() > 1 {
                            ui.label(RichText::new(format!("+{} more", shown.len() - 1)).color(pal.text_weak).size(12.0));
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
                    ui.menu_button(RichText::new(format!("\u{f10d3} {profile}")).size(11.0).color(pal.text_weak), |ui| {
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
