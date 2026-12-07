//! Context menus shared by the left panel and the commit graph.

use super::dialogs::{ConfirmAction, TabDialog};
use super::widgets::{copy_to_clipboard, icon};
use super::Ctx;
use crate::app::Action;
use crate::git::ops::ResetMode;
use crate::tab::RepoTab;
use egui::Ui;
use git2::Oid;

fn hide_solo(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, full: &str) {
    ui.separator();
    let rs = cx.settings.repo(&tab.path);
    let hidden = rs.hidden_refs.iter().any(|r| r == full);
    let solo = rs.solo_refs.iter().any(|r| r == full);
    if ui.button(if hidden { format!("{} Show in graph", icon::EYE) } else { format!("{} Hide from graph", icon::EYE) }).clicked() {
        if hidden {
            rs.hidden_refs.retain(|r| r != full);
        } else {
            rs.hidden_refs.push(full.to_string());
        }
        tab.refresh(cx.jobs, cx.settings, true);
        ui.close();
    }
    let rs = cx.settings.repo(&tab.path);
    if ui.button(if solo { "\u{f0836} Un-solo" } else { "\u{f0837} Solo" }).on_hover_text("Show only soloed branches in the graph").clicked() {
        if solo {
            rs.solo_refs.retain(|r| r != full);
        } else {
            rs.solo_refs.push(full.to_string());
        }
        tab.refresh(cx.jobs, cx.settings, true);
        ui.close();
    }
}

/// Web URL of a branch on its hosting service (best effort).
pub fn branch_web_url(tab: &RepoTab, remote: &str, branch: &str) -> Option<String> {
    let r = tab.info.as_ref()?.remotes.iter().find(|r| r.name == remote)?;
    let web = web_url_of(&r.url)?;
    Some(if web.contains("dev.azure.com") {
        format!("{web}?version=GB{branch}")
    } else if web.contains("bitbucket") {
        format!("{web}/branch/{branch}")
    } else if web.contains("gitlab") {
        format!("{web}/-/tree/{branch}")
    } else {
        format!("{web}/tree/{branch}")
    })
}

/// Commit-level actions shared by every ref menu (GitKraken order).
pub fn commit_actions(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, oid: Oid) {
    let short = oid.to_string()[..7].to_string();
    let current = tab.head_branch().unwrap_or("HEAD").to_string();
    let line = tab.head_line();
    let on_head_line = line.contains(&oid);
    let is_head = tab.head_oid() == Some(oid);
    let has_branch = tab.head_branch().is_some();
    let row = tab.graph.index.get(&oid).copied();
    let is_merge = row.map(|r| tab.graph.commits[r].parents.len() > 1).unwrap_or(false);
    let has_parent = row.map(|r| !tab.graph.commits[r].parents.is_empty()).unwrap_or(false);
    if ui.button("Create branch here").clicked() {
        tab.dialog = Some(TabDialog::CreateBranch { at: oid, name: String::new(), checkout: true });
        ui.close();
    }
    if !is_head {
        ui.menu_button(format!("Reset {current} to this commit"), |ui| {
            for (m, desc) in [
                (ResetMode::Soft, "Soft — keep all changes, staged"),
                (ResetMode::Mixed, "Mixed — keep working copy, reset index"),
                (ResetMode::Hard, "Hard — discard all changes"),
            ] {
                if ui.button(desc).clicked() {
                    if m == ResetMode::Hard && cx.settings.confirm_dangerous {
                        tab.dialog = Some(TabDialog::Confirm {
                            title: "Hard reset".into(),
                            text: format!("Reset {current} to {short} and discard all uncommitted changes?"),
                            action: ConfirmAction::Reset(oid, m),
                        });
                    } else {
                        tab.reset(cx.jobs, oid, m);
                    }
                    ui.close();
                }
            }
        });
    }
    if has_branch && on_head_line && !is_merge && ui.button(format!("{} Edit commit message", icon::PENCIL)).clicked() {
        let msg = git2::Repository::open(&tab.path).ok().and_then(|r| crate::git::ops::commit_message(&r, oid).ok()).unwrap_or_default();
        tab.dialog = Some(TabDialog::Reword { oid: Some(oid), message: msg });
        ui.close();
    }
    if ui.button("Revert commit").clicked() {
        tab.revert(cx.jobs, cx.settings, oid);
        ui.close();
    }
    if !on_head_line && ui.button(format!("Cherry-pick commit into {current}")).clicked() {
        tab.cherry_pick(cx.jobs, cx.settings, oid);
        ui.close();
    }
    if has_branch && on_head_line && !is_merge && has_parent {
        ui.separator();
        if ui.button("Drop commit").on_hover_text("Remove this commit from the branch history").clicked() {
            tab.dialog = Some(TabDialog::Confirm {
                title: "Drop commit".into(),
                text: format!("Remove commit {short} from {current}? (Ctrl+Z to undo)"),
                action: ConfirmAction::DropCommit(oid),
            });
            ui.close();
        }
        let parent_on_line = row.and_then(|r| tab.graph.commits[r].parents.first().copied()).map(|p| line.contains(&p)).unwrap_or(false);
        if parent_on_line && ui.button("Move commit down").clicked() {
            tab.rewrite_commit(cx.jobs, cx.settings, oid, crate::tab::Rewrite::MoveDown);
            ui.close();
        }
        if !is_head && ui.button("Move commit up").clicked() {
            tab.rewrite_commit(cx.jobs, cx.settings, oid, crate::tab::Rewrite::MoveUp);
            ui.close();
        }
        if !is_head && ui.button(format!("Interactive rebase {current} from here")).clicked() {
            super::rebase_view::start(tab, cx, oid, short.clone());
            ui.close();
        }
    }
}

fn patch_items(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, oid: Oid) {
    if ui.button("Apply patch…").clicked() {
        ui.close();
        if let Some(file) = rfd::FileDialog::new().add_filter("Patch", &["patch", "diff"]).pick_file() {
            tab.op(cx.jobs, "Apply patch", move |r, _| {
                let text = std::fs::read_to_string(&file)?;
                let start = text.find("diff --git").unwrap_or(0);
                let diff = git2::Diff::from_buffer(text[start..].as_bytes())?;
                r.apply(&diff, git2::ApplyLocation::WorkDir, None)?;
                Ok(crate::tab::Done { message: Some(format!("Applied {}", file.display())), select_wip: true, ..Default::default() })
            });
        }
    }
    if ui.button("Create patch from commit…").clicked() {
        ui.close();
        let name = format!("{}.patch", &oid.to_string()[..7]);
        if let Some(file) = rfd::FileDialog::new().set_file_name(&name).add_filter("Patch", &["patch"]).save_file() {
            tab.op(cx.jobs, "Create patch", move |r, _| {
                let c = r.find_commit(oid)?;
                let email = git2::Email::from_commit(&c, &mut git2::EmailCreateOptions::new())?;
                std::fs::write(&file, email.as_slice())?;
                Ok(crate::tab::Done::msg(format!("Saved {}", file.display())))
            });
        }
    }
}

fn copy_items(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, branch: Option<(&str, &str)>, oid: Oid) {
    if let Some((label, _)) = branch {
        if ui.button(format!("{} Copy branch name", icon::COPY)).clicked() {
            copy_to_clipboard(ui, label);
            ui.close();
        }
    }
    if ui.button(format!("{} Copy commit sha", icon::COPY)).clicked() {
        copy_to_clipboard(ui, oid.to_string());
        ui.close();
    }
    if let Some((_, remote_branch)) = branch {
        if let Some((remote, b)) = remote_branch.split_once('/') {
            if let Some(url) = branch_web_url(tab, remote, b) {
                if ui.button(format!("{} Copy link to branch: {remote_branch}", icon::LINK)).clicked() {
                    copy_to_clipboard(ui, url);
                    ui.close();
                }
            }
        }
    }
    if let Some(url) = super::integrations_ui::commit_web_url(tab, cx, oid) {
        if ui.button(format!("{} Copy link to this commit on remote", icon::LINK)).clicked() {
            copy_to_clipboard(ui, url.clone());
            ui.close();
        }
        if ui.button(format!("{} Open commit in browser", icon::OPEN)).clicked() {
            cx.actions.push(Action::OpenUrl(url));
            ui.close();
        }
    }
}

fn tag_items(tab: &mut RepoTab, ui: &mut Ui, oid: Oid) {
    if ui.button(format!("{} Create tag here", icon::TAG)).clicked() {
        tab.dialog = Some(TabDialog::CreateTag { at: oid, name: String::new(), message: String::new(), push: false });
        ui.close();
    }
    if ui.button(format!("{} Create annotated tag here", icon::TAG)).clicked() {
        let summary = tab.graph.index.get(&oid).map(|&r| tab.graph.commits[r].summary.clone()).unwrap_or_default();
        tab.dialog = Some(TabDialog::CreateTag { at: oid, name: String::new(), message: summary, push: false });
        ui.close();
    }
}

pub fn local_branch_menu(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, name: &str) {
    ui.set_min_width(280.0);
    let Some(info) = tab.info.clone() else { return };
    let Some(b) = info.local.iter().find(|b| b.name == name).cloned() else { return };
    let current = info.head_branch.clone().unwrap_or_else(|| "HEAD".into());
    let oid = b.oid;
    // ---------------------------------------------------------- sync
    if b.is_head {
        if ui.button("Pull (fast-forward if possible)").clicked() {
            tab.pull(cx.jobs, cx.settings, crate::git::remote::PullMode::Merge);
            ui.close();
        }
        if ui.button("Push").clicked() {
            tab.push(cx.jobs, cx.settings, false);
            ui.close();
        }
    } else {
        if ui.button(format!("Checkout {name}")).clicked() {
            tab.checkout_branch(cx.jobs, name.to_string(), cx.settings.auto_stash_on_checkout);
            ui.close();
        }
        if let Some(up) = &b.upstream {
            if b.behind > 0 && b.ahead == 0 {
                if let Some(t) = info.remote_branches.iter().find(|r| &r.name == up).and_then(|r| r.oid) {
                    if ui.button(format!("Fast-forward {name} to {up}")).clicked() {
                        tab.fast_forward_branch(cx.jobs, name.to_string(), t);
                        ui.close();
                    }
                }
            }
            if ui.button(format!("Push {name}")).clicked() {
                let (remote, rb) = up.split_once('/').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or(("origin".into(), name.to_string()));
                tab.push_to(cx.jobs, cx.settings, remote, name.to_string(), rb, false, false);
                ui.close();
            }
        } else if ui.button(format!("Push {name} and set upstream…")).clicked() {
            tab.dialog = Some(TabDialog::push_upstream(name, &info));
            ui.close();
        }
    }
    ui.menu_button("Set Upstream", |ui| {
        for rb in &info.remote_branches {
            if ui.radio(b.upstream.as_deref() == Some(rb.name.as_str()), &rb.name).clicked() {
                tab.set_upstream(cx.jobs, name.to_string(), Some(rb.name.clone()));
                ui.close();
            }
        }
        if b.upstream.is_some() && ui.button("Unset upstream").clicked() {
            tab.set_upstream(cx.jobs, name.to_string(), None);
            ui.close();
        }
    });
    // ---------------------------------------------------------- integrate
    if !b.is_head {
        ui.separator();
        if ui.button(format!("Merge {name} into {current}")).clicked() {
            tab.merge(cx.jobs, cx.settings, format!("refs/heads/{name}"), false, false);
            ui.close();
        }
        if ui.button(format!("Rebase {current} onto {name}")).clicked() {
            tab.rebase(cx.jobs, cx.settings, name.to_string());
            ui.close();
        }
        if let Some(o) = oid {
            if ui.button(format!("Interactive rebase {current} onto {name}")).clicked() {
                super::rebase_view::start(tab, cx, o, name.to_string());
                ui.close();
            }
        }
    }
    ui.separator();
    if let Some(o) = oid {
        ui.menu_button("Checkout", |ui| {
            if !b.is_head && ui.button(format!("Checkout {name}")).clicked() {
                tab.checkout_branch(cx.jobs, name.to_string(), cx.settings.auto_stash_on_checkout);
                ui.close();
            }
            if ui.button(format!("Checkout commit {} (detached)", &o.to_string()[..7])).clicked() {
                tab.checkout_commit(cx.jobs, o);
                ui.close();
            }
            if let Some(up) = &b.upstream {
                if ui.button(format!("Checkout {up} as a new branch…")).clicked() {
                    if let Some(t) = info.remote_branches.iter().find(|r| &r.name == up).and_then(|r| r.oid) {
                        tab.dialog = Some(TabDialog::CreateBranch { at: t, name: format!("{name}-remote"), checkout: true });
                    }
                    ui.close();
                }
            }
        });
    }
    ui.menu_button("Create worktree from", |ui| {
        if ui.button(format!("{name}…")).clicked() {
            let base = std::path::Path::new(&tab.workdir()).parent().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
            let wt = name.replace('/', "-");
            tab.dialog = Some(TabDialog::AddWorktree { name: wt.clone(), path: format!("{base}/{}-{wt}", tab.name), branch: name.to_string() });
            ui.close();
        }
        if ui.button("New branch from here…").clicked() {
            let base = std::path::Path::new(&tab.workdir()).parent().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
            tab.dialog = Some(TabDialog::AddWorktree { name: String::new(), path: format!("{base}/"), branch: String::new() });
            ui.close();
        }
    });
    // ---------------------------------------------------------- commit
    if let Some(o) = oid {
        ui.separator();
        commit_actions(tab, ui, cx, o);
        ui.separator();
        patch_items(tab, ui, cx, o);
    }
    // ---------------------------------------------------------- manage
    ui.separator();
    if ui.button(format!("{} Rename {name}", icon::PENCIL)).clicked() {
        tab.dialog = Some(TabDialog::RenameBranch { old: name.to_string(), new: name.to_string() });
        ui.close();
    }
    let up = b.upstream.clone().filter(|_| !b.upstream_gone);
    if !b.is_head && ui.button(format!("{} Delete {name}", icon::TRASH)).clicked() {
        tab.dialog = Some(TabDialog::DeleteBranch { name: name.to_string(), remote: None, delete_remote: false });
        ui.close();
    }
    if let Some(up) = &up {
        if ui.button(format!("{} Delete {up}", icon::TRASH)).clicked() {
            tab.dialog = Some(TabDialog::Confirm {
                title: "Delete remote branch".into(),
                text: format!("Delete {up} from the remote? This cannot be undone."),
                action: ConfirmAction::DeleteRemoteBranch(up.clone()),
            });
            ui.close();
        }
        if !b.is_head && ui.button(format!("{} Delete {name} and {up}", icon::TRASH)).clicked() {
            let remote = up.split_once('/').map(|x| x.0.to_string());
            tab.dialog = Some(TabDialog::DeleteBranch { name: name.to_string(), remote, delete_remote: true });
            ui.close();
        }
    }
    // ---------------------------------------------------------- copy / share
    ui.separator();
    if let Some(o) = oid {
        let remote_name = up.clone().unwrap_or_default();
        copy_items(tab, ui, cx, Some((name, remote_name.as_str())), o);
    }
    super::integrations_ui::branch_menu_items(tab, ui, cx, name);
    hide_solo(tab, ui, cx, &b.full_name);
    if let Some(o) = oid {
        ui.separator();
        tag_items(tab, ui, o);
    }
}

pub fn remote_branch_menu(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, full: &str) {
    ui.set_min_width(280.0);
    let Some(info) = tab.info.clone() else { return };
    let Some(b) = info.remote_branches.iter().find(|b| b.name == full).cloned() else { return };
    let current = info.head_branch.clone().unwrap_or_else(|| "HEAD".into());
    let short = full.split_once('/').map(|x| x.1).unwrap_or(full).to_string();
    if ui.button(format!("Checkout {short}")).on_hover_text("Creates a local branch tracking this remote branch").clicked() {
        tab.checkout_remote(cx.jobs, full.to_string(), None);
        ui.close();
    }
    ui.separator();
    if ui.button(format!("Merge {full} into {current}")).clicked() {
        tab.merge(cx.jobs, cx.settings, format!("refs/remotes/{full}"), false, false);
        ui.close();
    }
    if ui.button(format!("Rebase {current} onto {full}")).clicked() {
        tab.rebase(cx.jobs, cx.settings, full.to_string());
        ui.close();
    }
    if let Some(o) = b.oid {
        if ui.button(format!("Interactive rebase {current} onto {full}")).clicked() {
            super::rebase_view::start(tab, cx, o, full.to_string());
            ui.close();
        }
        ui.separator();
        commit_actions(tab, ui, cx, o);
        ui.separator();
        patch_items(tab, ui, cx, o);
    }
    super::integrations_ui::remote_branch_menu_items(tab, ui, cx, full);
    ui.separator();
    if ui.button(format!("{} Delete {full}", icon::TRASH)).clicked() {
        tab.dialog = Some(TabDialog::Confirm {
            title: "Delete remote branch".into(),
            text: format!("Delete branch '{short}' from remote '{}'? This cannot be undone.", b.remote.clone().unwrap_or_default()),
            action: ConfirmAction::DeleteRemoteBranch(full.to_string()),
        });
        ui.close();
    }
    ui.separator();
    if let Some(o) = b.oid {
        copy_items(tab, ui, cx, Some((full, full)), o);
    }
    hide_solo(tab, ui, cx, &b.full_name);
    if let Some(o) = b.oid {
        ui.separator();
        tag_items(tab, ui, o);
    }
}

pub fn commit_menu(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, oid: Oid) {
    ui.set_min_width(280.0);
    let short = oid.to_string()[..7].to_string();
    let current = tab.head_branch().unwrap_or("HEAD").to_string();
    if tab.graph.stash_oids.contains(&oid) {
        if let Some(s) = tab.info.as_ref().and_then(|i| i.stashes.iter().find(|s| s.oid == oid).cloned()) {
            stash_menu(tab, ui, cx, s.index, &s.message);
        }
        return;
    }
    let is_head = tab.head_oid() == Some(oid);
    if !is_head && ui.button(format!("Checkout commit {short}")).clicked() {
        tab.checkout_commit(cx.jobs, oid);
        ui.close();
    }
    if !is_head && ui.button(format!("Merge {short} into {current}")).clicked() {
        tab.merge(cx.jobs, cx.settings, oid.to_string(), false, false);
        ui.close();
    }
    ui.separator();
    commit_actions(tab, ui, cx, oid);
    if ui.button("Compare with HEAD").clicked() {
        if let Some(h) = tab.head_oid() {
            tab.select_compare(oid, h, cx.jobs);
        }
        ui.close();
    }
    ui.separator();
    patch_items(tab, ui, cx, oid);
    ui.separator();
    copy_items(tab, ui, cx, None, oid);
    if ui.button(format!("{} Copy commit message", icon::COPY)).clicked() {
        if let Ok(r) = git2::Repository::open(&tab.path) {
            if let Ok(m) = crate::git::ops::commit_message(&r, oid) {
                copy_to_clipboard(ui, m);
            }
        }
        ui.close();
    }
    ui.separator();
    tag_items(tab, ui, oid);
}

pub fn tag_menu(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, name: &str) {
    ui.set_min_width(230.0);
    let Some(info) = tab.info.clone() else { return };
    let Some(t) = info.tags.iter().find(|t| t.name == name).cloned() else { return };
    let current = info.head_branch.clone().unwrap_or_else(|| "HEAD".into());
    if ui.button(format!("Checkout {name}")).clicked() {
        tab.checkout_commit(cx.jobs, t.target);
        ui.close();
    }
    if ui.button("Create branch here").clicked() {
        tab.dialog = Some(TabDialog::CreateBranch { at: t.target, name: String::new(), checkout: true });
        ui.close();
    }
    if ui.button(format!("Merge {name} into {current}")).clicked() {
        tab.merge(cx.jobs, cx.settings, format!("refs/tags/{name}"), false, false);
        ui.close();
    }
    ui.separator();
    for r in &info.remotes {
        if ui.button(format!("Push {name} to {}", r.name)).clicked() {
            tab.push_tag(cx.jobs, cx.settings, name.to_string(), r.name.clone());
            ui.close();
        }
    }
    ui.separator();
    if ui.button(format!("{} Delete {name} locally", icon::TRASH)).clicked() {
        tab.delete_tag(cx.jobs, cx.settings, name.to_string(), None);
        ui.close();
    }
    for r in &info.remotes {
        if ui.button(format!("{} Delete {name} locally and from {}", icon::TRASH, r.name)).clicked() {
            tab.dialog = Some(TabDialog::Confirm {
                title: "Delete tag".into(),
                text: format!("Delete tag {name} locally and from remote {}?", r.name),
                action: ConfirmAction::DeleteTagRemote(name.to_string(), r.name.clone()),
            });
            ui.close();
        }
    }
    ui.separator();
    if ui.button(format!("{} Copy tag name", icon::COPY)).clicked() {
        copy_to_clipboard(ui, name);
        ui.close();
    }
    if let Some(m) = &t.message {
        ui.separator();
        ui.label(egui::RichText::new(m.trim()).weak());
    }
}

pub fn stash_menu(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, index: usize, message: &str) {
    ui.set_min_width(220.0);
    if ui.button("Apply stash").clicked() {
        tab.stash_apply(cx.jobs, index, false);
        ui.close();
    }
    if ui.button("Pop stash").clicked() {
        tab.stash_apply(cx.jobs, index, true);
        ui.close();
    }
    if ui.button(format!("{} Delete stash", icon::TRASH)).clicked() {
        tab.dialog = Some(TabDialog::Confirm {
            title: "Delete stash".into(),
            text: format!("Delete stash@{{{index}}} \"{message}\"?"),
            action: ConfirmAction::DropStash(index),
        });
        ui.close();
    }
    if ui.button(format!("{} Copy message", icon::COPY)).clicked() {
        copy_to_clipboard(ui, message);
        ui.close();
    }
}

pub fn remote_menu(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, name: &str) {
    ui.set_min_width(220.0);
    let Some(r) = tab.info.as_ref().and_then(|i| i.remotes.iter().find(|r| r.name == name).cloned()) else { return };
    if ui.button(format!("{} Fetch {name}", icon::FETCH)).clicked() {
        tab.fetch_remote(cx.jobs, cx.settings, name.to_string());
        ui.close();
    }
    if ui.button(format!("{} Edit {name}", icon::PENCIL)).clicked() {
        tab.dialog = Some(TabDialog::EditRemote {
            old: name.to_string(),
            name: name.to_string(),
            url: r.url.clone(),
            push_url: r.push_url.clone().unwrap_or_default(),
        });
        ui.close();
    }
    if ui.button(format!("{} Remove {name}", icon::TRASH)).clicked() {
        tab.dialog = Some(TabDialog::Confirm {
            title: "Remove remote".into(),
            text: format!("Remove remote '{name}' ({})?", r.url),
            action: ConfirmAction::RemoveRemote(name.to_string()),
        });
        ui.close();
    }
    if ui.button(format!("{} Copy remote URL", icon::COPY)).clicked() {
        copy_to_clipboard(ui, r.url.clone());
        ui.close();
    }
    if let Some(web) = web_url_of(&r.url) {
        if ui.button(format!("{} Open in browser", icon::LINK)).clicked() {
            cx.actions.push(Action::OpenUrl(web));
            ui.close();
        }
    }
}

pub fn submodule_menu(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, name: &str, path: &str) {
    ui.set_min_width(220.0);
    let full = format!("{}/{}", tab.workdir(), path);
    if ui.button("Open submodule").clicked() {
        cx.actions.push(Action::OpenRepo(full.clone()));
        ui.close();
    }
    if ui.button("Initialize & update").clicked() {
        let net = cx.settings.net_config();
        let n = name.to_string();
        tab.op(cx.jobs, format!("Update submodule {name}"), move |r, jc| {
            let p = |s: String| jc.progress(s);
            crate::git::remote::submodule_update_net(r, &n, &net, &p)?;
            Ok(crate::tab::Done::msg(format!("Updated submodule {n}")))
        });
        ui.close();
    }
    if ui.button("Sync URL").clicked() {
        let n = name.to_string();
        tab.op(cx.jobs, "Sync submodule", move |r, _| {
            crate::git::ops::submodule_sync(r, &n)?;
            Ok(crate::tab::Done::msg(format!("Synchronized {n}")))
        });
        ui.close();
    }
    if ui.button(format!("{} Open in file manager", icon::FOLDER)).clicked() {
        cx.actions.push(Action::OpenInExplorer(full));
        ui.close();
    }
    if ui.button(format!("{} Copy path", icon::COPY)).clicked() {
        copy_to_clipboard(ui, path);
        ui.close();
    }
}

pub fn worktree_menu(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, name: &str, path: &str, is_main: bool) {
    ui.set_min_width(220.0);
    if ui.button("Open worktree").clicked() {
        cx.actions.push(Action::OpenRepo(path.to_string()));
        ui.close();
    }
    if ui.button(format!("{} Open in file manager", icon::FOLDER)).clicked() {
        cx.actions.push(Action::OpenInExplorer(path.to_string()));
        ui.close();
    }
    if !is_main && ui.button(format!("{} Remove worktree", icon::TRASH)).clicked() {
        tab.dialog = Some(TabDialog::Confirm {
            title: "Remove worktree".into(),
            text: format!("Remove worktree '{name}' at {path}? Its working directory will be deleted."),
            action: ConfirmAction::RemoveWorktree(name.to_string()),
        });
        ui.close();
    }
}

/// Converts a remote URL into the web page of the repository (best effort).
pub fn web_url_of(url: &str) -> Option<String> {
    let (host, segs) = crate::integrations::parse_remote_url(url)?;
    if host.contains("dev.azure.com") || host.ends_with("visualstudio.com") {
        let s: Vec<&String> = segs.iter().filter(|s| s.as_str() != "v3" && s.as_str() != "_git").collect();
        if s.len() >= 3 {
            return Some(format!("https://dev.azure.com/{}/{}/_git/{}", s[0], s[1], s[2]));
        }
        return None;
    }
    let host = host.trim_start_matches("ssh.");
    Some(format!("https://{}/{}", host, segs.join("/")))
}
