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
    if ui.button(if solo { "\u{e836} Un-solo" } else { "\u{e837} Solo" }).on_hover_text("Show only soloed branches in the graph").clicked() {
        if solo {
            rs.solo_refs.retain(|r| r != full);
        } else {
            rs.solo_refs.push(full.to_string());
        }
        tab.refresh(cx.jobs, cx.settings, true);
        ui.close();
    }
}

pub fn local_branch_menu(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, name: &str) {
    ui.set_min_width(250.0);
    let Some(info) = tab.info.clone() else { return };
    let Some(b) = info.local.iter().find(|b| b.name == name).cloned() else { return };
    let current = info.head_branch.clone().unwrap_or_else(|| "HEAD".into());
    if !b.is_head {
        if ui.button(format!("Checkout {name}")).clicked() {
            tab.checkout_branch(cx.jobs, name.to_string(), cx.settings.auto_stash_on_checkout);
            ui.close();
        }
    }
    if b.is_head {
        if ui.button("Pull (fast-forward if possible)").clicked() {
            tab.pull(cx.jobs, cx.settings, crate::git::remote::PullMode::Merge);
            ui.close();
        }
        if ui.button("Push").clicked() {
            tab.push(cx.jobs, cx.settings, false);
            ui.close();
        }
    } else if let Some(up) = &b.upstream {
        if b.behind > 0 && b.ahead == 0 {
            if let Some(oid) = info.remote_branches.iter().find(|r| &r.name == up).and_then(|r| r.oid) {
                if ui.button(format!("Fast-forward {name} to {up}")).clicked() {
                    tab.fast_forward_branch(cx.jobs, name.to_string(), oid);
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
        if let Some(oid) = b.oid {
            if ui.button(format!("Interactive rebase {current} onto {name}")).clicked() {
                super::rebase_view::start(tab, cx, oid, name.to_string());
                ui.close();
            }
        }
    }
    ui.separator();
    if let Some(oid) = b.oid {
        if ui.button("Create branch here").clicked() {
            tab.dialog = Some(TabDialog::CreateBranch { at: oid, name: String::new(), checkout: true });
            ui.close();
        }
        if ui.button(format!("{} Create tag here", icon::TAG)).clicked() {
            tab.dialog = Some(TabDialog::CreateTag { at: oid, name: String::new(), message: String::new(), push: false });
            ui.close();
        }
    }
    super::integrations_ui::branch_menu_items(tab, ui, cx, name);
    ui.separator();
    ui.menu_button("Set upstream", |ui| {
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
    if ui.button(format!("{} Rename {name}", icon::PENCIL)).clicked() {
        tab.dialog = Some(TabDialog::RenameBranch { old: name.to_string(), new: name.to_string() });
        ui.close();
    }
    if !b.is_head && ui.button(format!("{} Delete {name}", icon::TRASH)).clicked() {
        let remote = b.upstream.as_ref().and_then(|u| u.split_once('/').map(|x| x.0.to_string()));
        tab.dialog = Some(TabDialog::DeleteBranch { name: name.to_string(), remote, delete_remote: false });
        ui.close();
    }
    if ui.button(format!("{} Copy branch name", icon::COPY)).clicked() {
        copy_to_clipboard(ui, name);
        ui.close();
    }
    hide_solo(tab, ui, cx, &b.full_name);
}

pub fn remote_branch_menu(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, full: &str) {
    ui.set_min_width(250.0);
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
    if let Some(oid) = b.oid {
        ui.separator();
        if ui.button("Create branch here").clicked() {
            tab.dialog = Some(TabDialog::CreateBranch { at: oid, name: short.clone(), checkout: true });
            ui.close();
        }
        if ui.button(format!("{} Create tag here", icon::TAG)).clicked() {
            tab.dialog = Some(TabDialog::CreateTag { at: oid, name: String::new(), message: String::new(), push: false });
            ui.close();
        }
    }
    super::integrations_ui::remote_branch_menu_items(tab, ui, cx, full);
    ui.separator();
    if ui.button(format!("{} Delete {full} from remote", icon::TRASH)).clicked() {
        tab.dialog = Some(TabDialog::Confirm {
            title: "Delete remote branch".into(),
            text: format!("Delete branch '{short}' from remote '{}'? This cannot be undone.", b.remote.clone().unwrap_or_default()),
            action: ConfirmAction::DeleteRemoteBranch(full.to_string()),
        });
        ui.close();
    }
    if ui.button(format!("{} Copy branch name", icon::COPY)).clicked() {
        copy_to_clipboard(ui, full);
        ui.close();
    }
    hide_solo(tab, ui, cx, &b.full_name);
}

pub fn commit_menu(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, oid: Oid) {
    ui.set_min_width(260.0);
    let short = oid.to_string()[..7].to_string();
    let current = tab.head_branch().unwrap_or("HEAD").to_string();
    let is_stash = tab.graph.stash_oids.contains(&oid);
    if is_stash {
        if let Some(s) = tab.info.as_ref().and_then(|i| i.stashes.iter().find(|s| s.oid == oid).cloned()) {
            stash_menu(tab, ui, cx, s.index, &s.message);
        }
        return;
    }
    let is_head = tab.head_oid() == Some(oid);
    if ui.button(format!("Checkout commit {short}")).clicked() {
        tab.checkout_commit(cx.jobs, oid);
        ui.close();
    }
    if ui.button("Create branch here").clicked() {
        tab.dialog = Some(TabDialog::CreateBranch { at: oid, name: String::new(), checkout: true });
        ui.close();
    }
    if !is_head {
        if ui.button(format!("Cherry-pick {short}")).clicked() {
            tab.cherry_pick(cx.jobs, cx.settings, oid);
            ui.close();
        }
        if ui.button(format!("Merge {short} into {current}")).clicked() {
            tab.merge(cx.jobs, cx.settings, oid.to_string(), false, false);
            ui.close();
        }
    }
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
    if ui.button(format!("Revert {short}")).clicked() {
        tab.revert(cx.jobs, cx.settings, oid);
        ui.close();
    }
    if is_head && tab.head_branch().is_some() {
        if ui.button(format!("{} Edit commit message", icon::PENCIL)).clicked() {
            let msg = git2::Repository::open(&tab.path).ok().and_then(|r| crate::git::ops::commit_message(&r, oid).ok()).unwrap_or_default();
            tab.dialog = Some(TabDialog::Reword { message: msg });
            ui.close();
        }
    }
    if !is_head && tab.head_branch().is_some() {
        if ui.button(format!("Interactive rebase {current} from here")).on_hover_text("Rewrite the commits after this one").clicked() {
            super::rebase_view::start(tab, cx, oid, short.clone());
            ui.close();
        }
    }
    ui.separator();
    if ui.button(format!("{} Create tag here", icon::TAG)).clicked() {
        tab.dialog = Some(TabDialog::CreateTag { at: oid, name: String::new(), message: String::new(), push: false });
        ui.close();
    }
    if ui.button("Compare with HEAD").clicked() {
        if let Some(h) = tab.head_oid() {
            tab.select_compare(oid, h, cx.jobs);
        }
        ui.close();
    }
    ui.separator();
    if ui.button(format!("{} Copy commit SHA", icon::COPY)).clicked() {
        copy_to_clipboard(ui, oid.to_string());
        ui.close();
    }
    if ui.button(format!("{} Copy commit message", icon::COPY)).clicked() {
        if let Ok(r) = git2::Repository::open(&tab.path) {
            if let Ok(m) = crate::git::ops::commit_message(&r, oid) {
                copy_to_clipboard(ui, m);
            }
        }
        ui.close();
    }
    if let Some(url) = super::integrations_ui::commit_web_url(tab, cx, oid) {
        if ui.button(format!("{} Open commit in browser", icon::LINK)).clicked() {
            cx.actions.push(Action::OpenUrl(url));
            ui.close();
        }
    }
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
