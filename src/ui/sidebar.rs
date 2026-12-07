//! Left panel: local/remote branches, pull requests, issues, tags, stashes, submodules, worktrees.

use super::dialogs::TabDialog;
use super::widgets::{icon, section_header};
use super::Ctx;
use crate::git::ops::FlowKind;
use crate::git::BranchInfo;
use crate::tab::RepoTab;
use crate::theme::Palette;
use egui::{Align2, CornerRadius, FontId, RichText, Sense, Ui, Vec2};

use super::widgets::{SIDEBAR_ROW_H as ROW_H};

pub fn flow_kind_of(tab: &RepoTab, branch: &str) -> Option<FlowKind> {
    let f = tab.info.as_ref()?.gitflow.as_ref()?;
    if branch.starts_with(&f.feature) {
        Some(FlowKind::Feature)
    } else if branch.starts_with(&f.release) {
        Some(FlowKind::Release)
    } else if branch.starts_with(&f.hotfix) {
        Some(FlowKind::Hotfix)
    } else {
        None
    }
}

struct RowOut {
    clicked: bool,
    double: bool,
    resp: egui::Response,
}

/// A left-panel row. Columns are fixed so that every row lines up:
/// [indent][chevron (folders)][icon][text .......... badges]
#[allow(clippy::too_many_arguments)]
fn row_ex(ui: &mut Ui, depth: usize, chevron: Option<bool>, icon_s: &str, icon_color: Option<egui::Color32>, text: &str, badges: &[String], selected: bool, bold: bool, pal: &Palette, weak: bool) -> RowOut {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::click());
    let bg = rect.shrink2(Vec2::new(4.0, 1.0));
    if selected {
        ui.painter().rect_filled(bg, CornerRadius::same(5), pal.selection);
    } else if resp.hovered() {
        ui.painter().rect_filled(bg, CornerRadius::same(5), pal.hover);
    }
    let cy = rect.center().y;
    let x0 = rect.left() + 26.0 + depth as f32 * 16.0;
    if let Some(collapsed) = chevron {
        let c = if collapsed { icon::CHEVRON } else { icon::EXPAND };
        ui.painter().text(egui::pos2(x0, cy), Align2::CENTER_CENTER, c, FontId::proportional(14.0), pal.text_weak);
    }
    let ic_x = x0 + 18.0;
    ui.painter().text(egui::pos2(ic_x, cy), Align2::CENTER_CENTER, icon_s, FontId::proportional(15.0), icon_color.unwrap_or(pal.text_weak));
    // badges on the right
    let mut right = rect.right() - 10.0;
    for b in badges.iter().rev() {
        let g = ui.fonts_mut(|f| f.layout_no_wrap(b.clone(), FontId::proportional(11.0), pal.text));
        let br = egui::Rect::from_min_max(egui::pos2(right - g.size().x - 10.0, cy - 8.0), egui::pos2(right, cy + 8.0));
        ui.painter().rect_filled(br, CornerRadius::same(8), pal.panel_alt);
        ui.painter().galley(egui::pos2(br.left() + 5.0, cy - g.size().y / 2.0), g, pal.text);
        right = br.left() - 4.0;
    }
    let text_rect = egui::Rect::from_min_max(egui::pos2(ic_x + 14.0, rect.top()), egui::pos2(right - 4.0, rect.bottom()));
    let color = if weak { pal.text_weak } else { pal.text };
    let font = if bold { crate::theme::medium(13.5) } else { FontId::proportional(13.5) };
    let galley = ui.fonts_mut(|f| f.layout_no_wrap(text.to_string(), font, color));
    let over = galley.size().x > text_rect.width();
    let gsize = galley.size();
    if over && resp.hovered() {
        // GitKraken-like: the full name expands over the panel edge while hovered
        let lp = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("row_expand")));
        let full = egui::Rect::from_min_max(egui::pos2(bg.left(), bg.top()), egui::pos2(text_rect.left() + gsize.x + 10.0, bg.bottom()));
        lp.rect_filled(full.translate(Vec2::new(0.0, 2.0)).expand(1.0), CornerRadius::same(6), egui::Color32::from_black_alpha(80));
        lp.rect_filled(full, CornerRadius::same(5), pal.panel);
        lp.rect_filled(full, CornerRadius::same(5), if selected { pal.selection } else { pal.hover });
        lp.rect_stroke(full, CornerRadius::same(5), egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
        lp.text(egui::pos2(ic_x, cy), Align2::CENTER_CENTER, icon_s, FontId::proportional(15.0), icon_color.unwrap_or(pal.text_weak));
        lp.galley(egui::pos2(text_rect.left(), cy - gsize.y / 2.0), galley, color);
    } else {
        ui.painter().with_clip_rect(text_rect).galley(egui::pos2(text_rect.left(), cy - gsize.y / 2.0), galley, color);
    }
    RowOut { clicked: resp.clicked(), double: resp.double_clicked(), resp }
}

#[allow(clippy::too_many_arguments)]
fn row(ui: &mut Ui, depth: usize, icon_s: &str, text: &str, right: &str, selected: bool, bold: bool, pal: &Palette, weak: bool) -> RowOut {
    let badges: Vec<String> = if right.is_empty() { vec![] } else { vec![right.to_string()] };
    let color = if bold { Some(pal.accent) } else { None };
    row_ex(ui, depth, None, icon_s, color, text, &badges, selected, bold, pal, weak)
}

fn section(tab: &mut RepoTab, ui: &mut Ui, key: &str, title: &str, count: usize, pal: &Palette, add: Option<&str>) -> (bool, bool) {
    let collapsed = tab.sidebar.collapsed.contains(key);
    let r = section_header(ui, title, count, collapsed, pal);
    let mut add_clicked = false;
    if let Some(tip) = add {
        // shown while the header is hovered, left of the count
        let center = r.rect.right_center() - Vec2::new(46.0, 0.0);
        let near = ui.ctx().pointer_hover_pos().map(|p| r.rect.contains(p)).unwrap_or(false);
        if near {
            add_clicked = super::widgets::hover_icon_button(ui, center, ui.scope_id().with(("sec_add", key)), icon::PLUS, tip, pal).clicked();
        }
    }
    if r.clicked() && !add_clicked {
        if collapsed {
            tab.sidebar.collapsed.remove(key);
        } else {
            tab.sidebar.collapsed.insert(key.to_string());
        }
    }
    ui.add_space(1.0);
    (!collapsed, add_clicked)
}

/// Collapsed left panel: one icon per section with its count (GitKraken style).
pub fn show_collapsed(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx) {
    let pal = cx.pal;
    ui.add_space(6.0);
    ui.vertical_centered(|ui| {
        if ui
            .add(egui::Button::new(RichText::new(icon::MENU_OPEN).size(20.0).color(pal.text_weak)).frame(false))
            .on_hover_text("Expand the left panel")
            .clicked()
        {
            cx.settings.sidebar_collapsed = false;
        }
    });
    ui.add_space(8.0);
    let Some(info) = tab.info.clone() else { return };
    let mut sections: Vec<(&str, &str, &str, usize)> = vec![
        ("local", icon::COMPUTER, "Local branches", info.local.len()),
        ("remote", icon::CLOUD, "Remotes", info.remotes.len()),
    ];
    if tab.integ.account.is_some() {
        sections.push(("prs", icon::PR, "Pull requests", tab.integ.prs.as_ref().map(|v| v.len()).unwrap_or(0)));
        sections.push(("issues", icon::ISSUE, "Issues", tab.integ.issues.as_ref().map(|v| v.len()).unwrap_or(0)));
    }
    sections.push(("tags", icon::TAG, "Tags", info.tags.len()));
    sections.push(("stashes", icon::STASH, "Stashes", info.stashes.len()));
    if !info.submodules.is_empty() {
        sections.push(("submodules", icon::SUBMODULE, "Submodules", info.submodules.len()));
    }
    sections.push(("worktrees", icon::WORKTREE, "Worktrees", info.worktrees.len()));
    for (key, ic, label, count) in sections {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(rect.shrink2(Vec2::new(4.0, 2.0)), CornerRadius::same(8), pal.hover);
        }
        ui.painter().text(rect.center() - Vec2::new(0.0, 6.0), Align2::CENTER_CENTER, ic, FontId::proportional(20.0), pal.text);
        ui.painter().text(rect.center() + Vec2::new(0.0, 12.0), Align2::CENTER_CENTER, count.to_string(), FontId::proportional(10.5), pal.text_weak);
        if resp.on_hover_text(format!("{label} ({count})")).clicked() {
            cx.settings.sidebar_collapsed = false;
            tab.sidebar.collapsed.remove(key);
        }
    }
}

pub fn show(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx) {
    let pal = cx.pal;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.add(
            egui::TextEdit::singleline(&mut tab.sidebar.filter)
                .hint_text(format!("{}  Filter branches, tags, stashes…", icon::SEARCH))
                .margin(egui::Margin::symmetric(8, 5))
                .desired_width(ui.available_width() - 38.0),
        );
        if ui
            .add(egui::Button::new(RichText::new(icon::DOCK_LEFT).size(16.0).color(pal.text_weak)).frame(false))
            .on_hover_text("Collapse the left panel")
            .clicked()
        {
            cx.settings.sidebar_collapsed = true;
        }
    });
    ui.add_space(6.0);
    let Some(info) = tab.info.clone() else {
        ui.add_space(20.0);
        ui.vertical_centered(|ui| ui.spinner());
        return;
    };
    let filter = tab.sidebar.filter.to_lowercase();
    let matches = |s: &str| filter.is_empty() || s.to_lowercase().contains(&filter);
    let selected_oid = match tab.selection {
        crate::tab::Selection::Commit(o) => Some(o),
        _ => None,
    };

    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        // ------------------------------------------------------------- LOCAL
        let locals: Vec<BranchInfo> = info.local.iter().filter(|b| matches(&b.name)).cloned().collect();
        let (open, add) = section(tab, ui, "local", &format!("{}  LOCAL", icon::COMPUTER), info.local.len(), &pal, Some("Create branch"));
        if add {
            if let Some(oid) = info.head_oid {
                tab.dialog = Some(TabDialog::CreateBranch { at: oid, name: String::new(), checkout: true });
            }
        }
        if open {
            branch_tree(tab, ui, cx, &locals, true, selected_oid);
        }
        // ------------------------------------------------------------- REMOTE
        let (open, add) = section(tab, ui, "remote", &format!("{}  REMOTE", icon::CLOUD), info.remotes.len(), &pal, Some("Add remote"));
        if add {
            tab.dialog = Some(TabDialog::AddRemote { name: String::new(), url: String::new(), push_url: String::new() });
        }
        if open {
            for r in &info.remotes {
                let key = format!("remote:{}", r.name);
                let collapsed = tab.sidebar.collapsed.contains(&key);
                let branches: Vec<BranchInfo> = info
                    .remote_branches
                    .iter()
                    .filter(|b| b.remote.as_deref() == Some(r.name.as_str()) && matches(&b.name))
                    .cloned()
                    .collect();
                let out = row_ex(ui, 0, Some(collapsed), icon::CLOUD, None, &r.name, &[branches.len().to_string()], false, false, &pal, false);
                if out.clicked {
                    if collapsed {
                        tab.sidebar.collapsed.remove(&key);
                    } else {
                        tab.sidebar.collapsed.insert(key.clone());
                    }
                }
                let name = r.name.clone();
                out.resp.on_hover_text(&r.url).context_menu(|ui| super::menus::remote_menu(tab, ui, cx, &name));
                if !collapsed {
                    branch_tree(tab, ui, cx, &branches, false, selected_oid);
                }
            }
        }
        // ------------------------------------------------- PRs and issues
        super::integrations_ui::sidebar_sections(tab, ui, cx);
        // ------------------------------------------------------------- TAGS
        let tags: Vec<_> = info.tags.iter().filter(|t| matches(&t.name)).cloned().collect();
        let (open, add) = section(tab, ui, "tags", &format!("{}  TAGS", icon::TAG), info.tags.len(), &pal, Some("Create tag at HEAD"));
        if add {
            if let Some(oid) = info.head_oid {
                tab.dialog = Some(TabDialog::CreateTag { at: oid, name: String::new(), message: String::new(), push: false });
            }
        }
        if open {
            for t in tags.iter().take(500) {
                let sel = selected_oid == Some(t.target);
                let out = row(ui, 0, icon::TAG, &t.name, "", sel, false, &pal, false);
                if out.clicked {
                    tab.select_commit(t.target, cx.jobs);
                    scroll_to(tab, t.target);
                }
                if out.double {
                    tab.checkout_commit(cx.jobs, t.target);
                }
                let name = t.name.clone();
                out.resp.context_menu(|ui| super::menus::tag_menu(tab, ui, cx, &name));
            }
        }
        // ------------------------------------------------------------- STASHES
        if section(tab, ui, "stashes", &format!("{}  STASHES", icon::STASH), info.stashes.len(), &pal, None).0 {
            for s in info.stashes.iter().filter(|s| matches(&s.message)) {
                let sel = selected_oid == Some(s.oid);
                let out = row(ui, 0, icon::STASH, &s.message, "", sel, false, &pal, false);
                if out.clicked {
                    tab.select_commit(s.oid, cx.jobs);
                    scroll_to(tab, s.oid);
                }
                if out.double {
                    tab.stash_apply(cx.jobs, s.index, false);
                }
                let (idx, msg) = (s.index, s.message.clone());
                out.resp.context_menu(|ui| super::menus::stash_menu(tab, ui, cx, idx, &msg));
            }
        }
        // ------------------------------------------------------------- SUBMODULES
        if !info.submodules.is_empty() && section(tab, ui, "submodules", &format!("{}  SUBMODULES", icon::SUBMODULE), info.submodules.len(), &pal, None).0 {
            for s in info.submodules.iter().filter(|s| matches(&s.name)) {
                let right = if !s.initialized { "not init" } else if s.head != s.workdir_head { "modified" } else { "" };
                let out = row(ui, 0, icon::SUBMODULE, &s.path, right, false, false, &pal, !s.initialized);
                if out.double {
                    cx.actions.push(crate::app::Action::OpenRepo(format!("{}/{}", tab.workdir(), s.path)));
                }
                let (n, p) = (s.name.clone(), s.path.clone());
                out.resp.on_hover_text(&s.url).context_menu(|ui| super::menus::submodule_menu(tab, ui, cx, &n, &p));
            }
        }
        // ------------------------------------------------------------- WORKTREES
        if info.worktrees.len() > 1 || !tab.sidebar.collapsed.contains("worktrees-hide") {
            let (open, add) = section(tab, ui, "worktrees", &format!("{}  WORKTREES", icon::WORKTREE), info.worktrees.len(), &pal, Some("Add worktree"));
            if add {
                tab.dialog = Some(TabDialog::AddWorktree { name: String::new(), path: String::new(), branch: String::new() });
            }
            if open {
                for w in &info.worktrees {
                    let current = crate::git::repo::normalize_path(&w.path) == tab.workdir();
                    let right = if w.locked { "locked" } else if !w.valid { "missing" } else { "" };
                    let out = row(ui, 0, icon::WORKTREE, &w.name, right, current, current, &pal, false);
                    if out.double && !current {
                        cx.actions.push(crate::app::Action::OpenRepo(w.path.clone()));
                    }
                    let (n, p, m) = (w.name.clone(), w.path.clone(), w.is_main);
                    out.resp.on_hover_text(&w.path).context_menu(|ui| super::menus::worktree_menu(tab, ui, cx, &n, &p, m));
                }
            }
        }
        // ------------------------------------------------------------- GIT FLOW
        if let Some(flow) = &info.gitflow {
            if section(tab, ui, "gitflow", "\u{f0bac}  GIT FLOW", 0, &pal, None).0 {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(12.0);
                    for k in [FlowKind::Feature, FlowKind::Release, FlowKind::Hotfix] {
                        if ui.small_button(format!("Start {}", k.label())).clicked() {
                            tab.dialog = Some(TabDialog::GitFlowStart { kind: k, name: String::new() });
                        }
                    }
                });
                ui.label(RichText::new(format!("   master: {}   develop: {}", flow.master, flow.develop)).size(11.0).color(pal.text_weak));
                ui.spacing_mut().item_spacing.y = 0.0;
            }
        }
        ui.add_space(20.0);
    });
}

fn scroll_to(tab: &mut RepoTab, oid: git2::Oid) {
    if let Some(&row) = tab.graph.index.get(&oid) {
        tab.graph_ui.scroll_to_row = Some(row);
    }
}

/// Renders branches grouped by their `/`-separated folders.
fn branch_tree(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, branches: &[BranchInfo], local: bool, selected_oid: Option<git2::Oid>) {
    let pal = cx.pal;
    let names: Vec<String> = branches
        .iter()
        .map(|b| if local { b.name.clone() } else { b.name.split_once('/').map(|x| x.1.to_string()).unwrap_or(b.name.clone()) })
        .collect();
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let tree = super::widgets::path_tree(&refs);
    let prefix = if local { "lf:" } else { "rf:" };
    let mut skip_depth: Option<usize> = None;
    let rs = cx.settings.per_repo.get(&tab.path).cloned().unwrap_or_default();
    for (depth, name, full, leaf, idx) in tree {
        if let Some(d) = skip_depth {
            if depth > d {
                continue;
            }
            skip_depth = None;
        }
        let base_depth = if local { 0 } else { 1 };
        if !leaf {
            let key = format!("{prefix}{}{full}", if local { "" } else { branches.first().and_then(|b| b.remote.as_deref()).unwrap_or("") });
            let collapsed = tab.sidebar.collapsed.contains(&key);
            let out = row_ex(ui, depth + base_depth, Some(collapsed), if collapsed { icon::FOLDER } else { icon::FOLDER_OPEN }, None, &name, &[], false, false, &pal, false);
            if out.clicked {
                if collapsed {
                    tab.sidebar.collapsed.remove(&key);
                } else {
                    tab.sidebar.collapsed.insert(key);
                }
            }
            if collapsed {
                skip_depth = Some(depth);
            }
            continue;
        }
        let b = &branches[idx];
        let mut badges = Vec::new();
        if b.ahead > 0 {
            badges.push(format!("↑ {}", b.ahead));
        }
        if b.behind > 0 {
            badges.push(format!("↓ {}", b.behind));
        }
        if b.upstream_gone {
            badges.push("gone".to_string());
        }
        let hidden = rs.hidden_refs.contains(&b.full_name);
        let ic = if b.is_head { icon::CHECK } else if local { icon::BRANCH } else { icon::CLOUD };
        let sel = selected_oid.is_some() && b.oid == selected_oid;
        let ic_color = if b.is_head { Some(pal.accent) } else { None };
        let out = row_ex(ui, depth + base_depth, None, ic, ic_color, &name, &badges, sel, b.is_head, &pal, hidden);
        if out.clicked {
            if let Some(oid) = b.oid {
                tab.select_commit(oid, cx.jobs);
                scroll_to(tab, oid);
            }
        }
        if out.double {
            if local {
                if !b.is_head {
                    tab.checkout_branch(cx.jobs, b.name.clone(), cx.settings.auto_stash_on_checkout);
                }
            } else {
                tab.checkout_remote(cx.jobs, b.name.clone(), None);
            }
        }
        let tip = match (&b.upstream, local) {
            (Some(u), true) => format!("{} → {}{}", b.name, u, if b.upstream_gone { " (gone)" } else { "" }),
            _ => b.name.clone(),
        };
        let bname = b.name.clone();
        out.resp.on_hover_text(tip).context_menu(|ui| {
            if local {
                super::menus::local_branch_menu(tab, ui, cx, &bname)
            } else {
                super::menus::remote_branch_menu(tab, ui, cx, &bname)
            }
        });
    }
}
