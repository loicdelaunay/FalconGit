//! Main toolbar: repository / branch pickers, undo/redo, pull/push, branch, stash, pop, terminal.

use super::dialogs::TabDialog;
use super::widgets::{self, icon, tool_button};
use super::Ctx;
use crate::app::Action;
use crate::git::remote::PullMode;
use crate::tab::RepoTab;
use egui::{RichText, Ui};

pub fn show(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx) {
    let pal = cx.pal;
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        // repository picker
        ui.vertical(|ui| {
            ui.label(RichText::new("repository").size(10.0).color(pal.text_weak));
            ui.menu_button(RichText::new(format!("{} \u{f05cf}", tab.name)).strong().size(13.5), |ui| {
                ui.set_min_width(260.0);
                if ui.button(format!("{} Open repository…", icon::FOLDER)).clicked() {
                    if let Some(p) = rfd::FileDialog::new().pick_folder() {
                        cx.actions.push(Action::OpenRepo(p.to_string_lossy().to_string()));
                    }
                    ui.close();
                }
                if ui.button("\u{f1090} Clone repository…").clicked() {
                    cx.actions.push(Action::ShowWelcome(super::welcome::WelcomePage::Clone));
                    ui.close();
                }
                if ui.button("\u{f02cc} Init repository…").clicked() {
                    cx.actions.push(Action::ShowWelcome(super::welcome::WelcomePage::Init));
                    ui.close();
                }
                ui.separator();
                ui.label(RichText::new("Recent").color(pal.text_weak).size(11.0));
                let recents: Vec<String> = cx.settings.recent_repos.iter().take(15).cloned().collect();
                for r in recents {
                    if ui.button(crate::git::repo::repo_name(&r)).on_hover_text(&r).clicked() {
                        cx.actions.push(Action::OpenRepo(r));
                        ui.close();
                    }
                }
            });
        });
        ui.add_space(4.0);
        ui.separator();
        // branch picker
        ui.vertical(|ui| {
            ui.label(RichText::new("branch").size(10.0).color(pal.text_weak));
            let head = tab.head_branch().map(|s| s.to_string()).unwrap_or_else(|| {
                tab.head_oid().map(|o| format!("detached {}", &o.to_string()[..7])).unwrap_or_else(|| "—".into())
            });
            ui.menu_button(RichText::new(format!("{head} \u{f05cf}")).strong().size(13.5), |ui| {
                ui.set_min_width(260.0);
                let id = ui.scope_id().with("branch_filter");
                let mut filter: String = ui.data_mut(|d| d.get_temp(id).unwrap_or_default());
                ui.add(egui::TextEdit::singleline(&mut filter).hint_text("Filter branches").desired_width(240.0)).request_focus();
                ui.data_mut(|d| d.insert_temp(id, filter.clone()));
                let f = filter.to_lowercase();
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    let branches: Vec<(String, bool)> = tab
                        .info
                        .as_ref()
                        .map(|i| i.local.iter().map(|b| (b.name.clone(), b.is_head)).collect())
                        .unwrap_or_default();
                    for (b, is_head) in branches {
                        if !f.is_empty() && !b.to_lowercase().contains(&f) {
                            continue;
                        }
                        let label = if is_head { format!("\u{f0668} {b}") } else { format!("   {b}") };
                        if ui.button(label).clicked() {
                            if !is_head {
                                let auto = cx.settings.auto_stash_on_checkout;
                                tab.checkout_branch(cx.jobs, b, auto);
                            }
                            ui.close();
                        }
                    }
                });
            });
        });
        ui.add_space(8.0);
        ui.separator();

        let busy = tab.is_busy();
        let has_remote = tab.info.as_ref().map(|i| !i.remotes.is_empty()).unwrap_or(false);
        let undo_label = tab.undo.last().map(|u| format!("Undo {}", u.label())).unwrap_or_else(|| "Nothing to undo".into());
        if tool_button(ui, icon::UNDO, "Undo", !tab.undo.is_empty() && !busy, &pal).on_hover_text(undo_label).clicked() {
            tab.undo(cx.jobs);
        }
        let redo_label = tab.redo.last().map(|u| format!("Redo {}", u.label())).unwrap_or_else(|| "Nothing to redo".into());
        if tool_button(ui, icon::REDO, "Redo", !tab.redo.is_empty() && !busy, &pal).on_hover_text(redo_label).clicked() {
            tab.redo(cx.jobs);
        }
        ui.add_space(6.0);
        let tracking = tab.info.as_ref().and_then(crate::git::remote::branch_tracking);
        let pull_label = match tracking {
            Some((_, b)) if b > 0 => format!("Pull ↓{b}"),
            _ => "Pull".into(),
        };
        // a ring replaces the icon while a pull / fetch (or push) runs
        let running = |pred: &dyn Fn(&str) -> bool| tab.busy.iter().find(|b| pred(&b.label)).map(|b| widgets::progress_fraction(&b.progress));
        let pulling = running(&|l| l == "Pull" || l.starts_with("Fetch") || l == "Auto-fetch");
        let pushing = running(&|l| l == "Push" || l == "Force push" || l.starts_with("Push tag") || l.ends_with("& push"));
        if widgets::tool_button_progress(ui, icon::PULL, &pull_label, has_remote, pulling, &pal)
            .on_hover_text(format!("{} (Ctrl+Shift+L)", pull_mode_label(tab.pull_mode)))
            .clicked()
        {
            let m = tab.pull_mode;
            tab.pull(cx.jobs, cx.settings, m);
        }
        ui.menu_button(RichText::new("\u{f05cf}").size(10.0), |ui| {
            if ui.button(format!("{} Fetch All", icon::FETCH)).clicked() {
                tab.fetch_all(cx.jobs, cx.settings, false);
                ui.close();
            }
            ui.separator();
            for m in [PullMode::Merge, PullMode::FastForwardOnly, PullMode::Rebase] {
                if ui.radio(tab.pull_mode == m, pull_mode_label(m)).clicked() {
                    tab.pull_mode = m;
                    tab.pull(cx.jobs, cx.settings, m);
                    ui.close();
                }
            }
        });
        let push_label = match tracking {
            Some((a, _)) if a > 0 => format!("Push ↑{a}"),
            _ => "Push".into(),
        };
        if widgets::tool_button_progress(ui, icon::PUSH, &push_label, has_remote && tab.head_branch().is_some(), pushing, &pal)
            .on_hover_text("Push the current branch (Ctrl+Shift+K)")
            .clicked()
        {
            tab.push(cx.jobs, cx.settings, false);
        }
        ui.add_space(6.0);
        if tool_button(ui, icon::BRANCH, "Branch", tab.head_oid().is_some(), &pal).on_hover_text("Create a branch at HEAD (Ctrl+B)").clicked() {
            if let Some(oid) = tab.head_oid() {
                tab.dialog = Some(TabDialog::CreateBranch { at: oid, name: String::new(), checkout: true });
            }
        }
        let dirty = !tab.status.is_clean();
        if tool_button(ui, icon::STASH, "Stash", dirty, &pal).on_hover_text("Stash all changes").clicked() {
            tab.dialog = Some(TabDialog::Stash { message: String::new(), keep_index: false, paths: Vec::new() });
        }
        let has_stash = tab.info.as_ref().map(|i| !i.stashes.is_empty()).unwrap_or(false);
        if tool_button(ui, icon::POP, "Pop", has_stash, &pal).on_hover_text("Pop the most recent stash").clicked() {
            tab.stash_apply(cx.jobs, 0, true);
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if tool_button(ui, icon::TERMINAL, "Terminal", true, &pal).on_hover_text("Toggle integrated terminal (Ctrl+`)\nRight-click: open system terminal").clicked() {
                tab.show_terminal = !tab.show_terminal;
            }
            if ui.response().secondary_clicked() {
                cx.actions.push(Action::OpenTerminal(tab.workdir()));
            }
            ui.menu_button(RichText::new("\u{f05d3}").size(18.0), |ui| {
                more_menu(tab, ui, cx);
            });
            if tool_button(ui, icon::SEARCH, "Search", true, &pal).on_hover_text("Search commits (Ctrl+F)").clicked() {
                tab.graph_ui.search_open = !tab.graph_ui.search_open;
                tab.graph_ui.search_focus = tab.graph_ui.search_open;
                tab.view = crate::tab::CenterView::Graph;
            }
        });
    });
}

pub fn pull_mode_label(m: PullMode) -> &'static str {
    match m {
        PullMode::Merge => "Pull (fast-forward if possible)",
        PullMode::FastForwardOnly => "Pull (fast-forward only)",
        PullMode::Rebase => "Pull (rebase)",
    }
}

fn more_menu(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx) {
    ui.set_min_width(240.0);
    if ui.button("\u{f05d5} Refresh (F5)").clicked() {
        tab.refresh(cx.jobs, cx.settings, true);
        ui.close();
    }
    if ui.button(format!("{} Open in file manager", icon::FOLDER)).clicked() {
        cx.actions.push(Action::OpenInExplorer(tab.workdir()));
        ui.close();
    }
    if ui.button(format!("{} Open system terminal", icon::TERMINAL)).clicked() {
        cx.actions.push(Action::OpenTerminal(tab.workdir()));
        ui.close();
    }
    if ui.button("\u{f0f6e} Activity log").clicked() {
        tab.show_log = true;
        tab.show_terminal = false;
        ui.close();
    }
    ui.separator();
    ui.menu_button("Git Flow", |ui| {
        let flow = tab.info.as_ref().and_then(|i| i.gitflow.clone());
        match flow {
            None => {
                if ui.button("Initialize Git Flow…").clicked() {
                    tab.dialog = Some(TabDialog::GitFlowInit(Default::default()));
                    ui.close();
                }
            }
            Some(_) => {
                for k in [crate::git::ops::FlowKind::Feature, crate::git::ops::FlowKind::Release, crate::git::ops::FlowKind::Hotfix] {
                    if ui.button(format!("Start {}…", k.label())).clicked() {
                        tab.dialog = Some(TabDialog::GitFlowStart { kind: k, name: String::new() });
                        ui.close();
                    }
                }
                if let Some(head) = tab.head_branch().map(|s| s.to_string()) {
                    if let Some(kind) = super::sidebar::flow_kind_of(tab, &head) {
                        if ui.button(format!("Finish {head}…")).clicked() {
                            tab.dialog = Some(TabDialog::GitFlowFinish { kind, branch: head, tag_message: String::new(), delete: true });
                            ui.close();
                        }
                    }
                }
            }
        }
    });
    ui.menu_button("Git LFS", |ui| {
        if !cx.git_cli {
            ui.label("Requires git and git-lfs to be installed");
            return;
        }
        let cmds: [(&str, &[&str]); 6] = [
            ("Initialize LFS (git lfs install)", &["lfs", "install"]),
            ("Fetch LFS objects", &["lfs", "fetch"]),
            ("Pull LFS objects", &["lfs", "pull"]),
            ("Push LFS objects", &["lfs", "push", "--all", "origin"]),
            ("Prune LFS objects", &["lfs", "prune"]),
            ("List tracked patterns", &["lfs", "track"]),
        ];
        for (label, args) in cmds {
            if ui.button(label).clicked() {
                let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
                let wd = tab.workdir();
                tab.op(cx.jobs, label.to_string(), move |_, jc| {
                    let a: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
                    let out = crate::git::cli::git_with_progress(&wd, &a, |l| jc.progress(l.to_string()))?;
                    Ok(crate::tab::Done::msg(if out.trim().is_empty() { "Done".to_string() } else { out.trim().to_string() }))
                });
                ui.close();
            }
        }
        if ui.button("Track pattern…").clicked() {
            tab.dialog = Some(TabDialog::LfsTrack { pattern: String::new(), untrack: false });
            ui.close();
        }
        if ui.button("Untrack pattern…").clicked() {
            tab.dialog = Some(TabDialog::LfsTrack { pattern: String::new(), untrack: true });
            ui.close();
        }
    });
    ui.separator();
    if ui.button("\u{f0145} Add remote…").clicked() {
        tab.dialog = Some(TabDialog::AddRemote { name: String::new(), url: String::new(), push_url: String::new() });
        ui.close();
    }
    if ui.button("\u{f01a1} Add submodule…").clicked() {
        tab.dialog = Some(TabDialog::AddSubmodule { url: String::new(), path: String::new() });
        ui.close();
    }
    if ui.button("\u{f097a} Add worktree…").clicked() {
        tab.dialog = Some(TabDialog::AddWorktree { name: String::new(), path: String::new(), branch: String::new() });
        ui.close();
    }
    ui.separator();
    let show_remote = &mut cx.settings.show_remote_branches;
    if ui.checkbox(show_remote, "Show remote branches in graph").changed() {
        tab.refresh(cx.jobs, cx.settings, true);
    }
    if ui.checkbox(&mut cx.settings.show_tags, "Show tags in graph").changed() {
        tab.refresh(cx.jobs, cx.settings, true);
    }
    if ui.checkbox(&mut cx.settings.show_stashes, "Show stashes in graph").changed() {
        tab.refresh(cx.jobs, cx.settings, true);
    }
    let has_hidden = cx.settings.per_repo.get(&tab.path).map(|r| !r.hidden_refs.is_empty() || !r.solo_refs.is_empty()).unwrap_or(false);
    if has_hidden && ui.button(format!("{} Show all branches (clear hide/solo)", icon::EYE)).clicked() {
        let rs = cx.settings.repo(&tab.path);
        rs.hidden_refs.clear();
        rs.solo_refs.clear();
        tab.refresh(cx.jobs, cx.settings, true);
        ui.close();
    }
    let _ = widgets::icon::DOT;
}
