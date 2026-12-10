//! Modal dialogs owned by a repository tab.

use super::Ctx;
use crate::git::ops::{FlowKind, ResetMode};
use crate::git::{FileChange, GitFlowConfig, RepoInfo};
use crate::tab::{Done, RepoTab};
use egui::{Key, RichText};
use git2::Oid;

pub enum ConfirmAction {
    Reset(Oid, ResetMode),
    Discard(Vec<FileChange>),
    DiscardAll,
    /// discard parts of a file (hunks with their selected lines)
    DiscardLines(String, Vec<crate::git::diff::PatchPart>),
    /// information only: OK just closes the dialog
    Nothing,
    DropStash(usize),
    RemoveRemote(String),
    DeleteRemoteBranch(String),
    DeleteTagRemote(String, String),
    RemoveWorktree(String),
    DropCommit(Oid),
}

pub enum TabDialog {
    CreateBranch { at: Oid, name: String, checkout: bool },
    RenameBranch { old: String, new: String },
    DeleteBranch { name: String, remote: Option<String>, delete_remote: bool },
    CreateTag { at: Oid, name: String, message: String, push: bool },
    Stash { message: String, keep_index: bool, paths: Vec<String> },
    PushUpstream { branch: String, remotes: Vec<String>, remote: String, remote_branch: String },
    ForcePush { remote: String, local: String, remote_branch: String },
    AddRemote { name: String, url: String, push_url: String },
    EditRemote { old: String, name: String, url: String, push_url: String },
    AddSubmodule { url: String, path: String },
    AddWorktree { name: String, path: String, branch: String },
    GitFlowInit(GitFlowConfig),
    GitFlowStart { kind: FlowKind, name: String },
    GitFlowFinish { kind: FlowKind, branch: String, tag_message: String, delete: bool },
    LfsTrack { pattern: String, untrack: bool },
    Reword { oid: Option<Oid>, message: String },
    Confirm { title: String, text: String, action: ConfirmAction },
    Integration(Box<super::integrations_ui::IntegDialog>),
}

impl TabDialog {
    pub fn push_upstream(branch: &str, info: &RepoInfo) -> Self {
        let remotes: Vec<String> = info.remotes.iter().map(|r| r.name.clone()).collect();
        let remote = if remotes.iter().any(|r| r == "origin") { "origin".to_string() } else { remotes.first().cloned().unwrap_or_default() };
        TabDialog::PushUpstream { branch: branch.to_string(), remotes, remote, remote_branch: branch.to_string() }
    }
}

fn valid_ref_name(s: &str) -> bool {
    !s.trim().is_empty() && git2::Reference::is_valid_name(&format!("refs/heads/{}", s.trim()))
}

enum Out {
    Keep,
    Close,
}

pub fn show(tab: &mut RepoTab, ctx: &egui::Context, cx: &mut Ctx) {
    let Some(mut dialog) = tab.dialog.take() else { return };
    let mut out = Out::Keep;
    let pal = cx.pal;
    // dialogs with multi-line text fields validate with Ctrl+Enter only
    let multiline = matches!(&dialog, TabDialog::Reword { .. } | TabDialog::CreateTag { .. } | TabDialog::GitFlowFinish { .. } | TabDialog::Integration(_));
    let modal = egui::Modal::new(egui::Id::unique(("tab_dialog", tab.id))).show(ctx, |ui| {
        ui.set_width(440.0);
        let enter = ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift && (!multiline || i.modifiers.command));
        let ok_cancel = |ui: &mut egui::Ui, ok: &str, enabled: bool| -> Option<bool> {
            ui.add_space(10.0);
            let mut r = None;
            ui.horizontal(|ui| {
                if ui.add_enabled(enabled, egui::Button::new(RichText::new(ok).strong())).clicked() || (enter && enabled) {
                    r = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    r = Some(false);
                }
            });
            r
        };
        match &mut dialog {
            TabDialog::CreateBranch { at, name, checkout } => {
                ui.heading("Create branch");
                ui.label(RichText::new(format!("at {}", &at.to_string()[..7])).color(pal.text_weak));
                ui.add(egui::TextEdit::singleline(name).hint_text("branch name").desired_width(400.0)).request_focus();
                ui.checkbox(checkout, "Checkout after create");
                let valid = valid_ref_name(name);
                if !name.is_empty() && !valid {
                    ui.label(RichText::new("Invalid branch name").color(pal.error));
                }
                if let Some(ok) = ok_cancel(ui, "Create branch", valid) {
                    if ok {
                        tab.create_branch(cx.jobs, name.trim().to_string(), *at, *checkout);
                    }
                    out = Out::Close;
                }
            }
            TabDialog::RenameBranch { old, new } => {
                ui.heading(format!("Rename {old}"));
                ui.add(egui::TextEdit::singleline(new).desired_width(400.0)).request_focus();
                let valid = valid_ref_name(new) && new != old;
                if let Some(ok) = ok_cancel(ui, "Rename", valid) {
                    if ok {
                        tab.rename_branch(cx.jobs, old.clone(), new.trim().to_string());
                    }
                    out = Out::Close;
                }
            }
            TabDialog::DeleteBranch { name, remote, delete_remote } => {
                ui.heading("Delete branch");
                ui.label(format!("Delete local branch '{name}'? (Ctrl+Z to undo)"));
                if let Some(r) = remote {
                    ui.checkbox(delete_remote, format!("Also delete '{name}' from remote '{r}'"));
                }
                if let Some(ok) = ok_cancel(ui, "Delete", true) {
                    if ok {
                        let rem = if *delete_remote { remote.clone() } else { None };
                        tab.delete_branch(cx.jobs, name.clone(), rem, cx.settings);
                    }
                    out = Out::Close;
                }
            }
            TabDialog::CreateTag { at, name, message, push } => {
                ui.heading("Create tag");
                ui.label(RichText::new(format!("at {}", &at.to_string()[..7])).color(pal.text_weak));
                ui.add(egui::TextEdit::singleline(name).hint_text("tag name").desired_width(400.0)).request_focus();
                ui.add(egui::TextEdit::multiline(message).hint_text("message (optional — creates an annotated tag)").desired_rows(3).desired_width(400.0));
                let has_remote = tab.info.as_ref().map(|i| !i.remotes.is_empty()).unwrap_or(false);
                if has_remote {
                    ui.checkbox(push, "Push tag to origin");
                }
                let valid = !name.trim().is_empty() && git2::Reference::is_valid_name(&format!("refs/tags/{}", name.trim()));
                if let Some(ok) = ok_cancel(ui, "Create tag", valid) {
                    if ok {
                        let remote = if *push {
                            tab.info.as_ref().and_then(|i| i.remotes.iter().find(|r| r.name == "origin").or(i.remotes.first()).map(|r| r.name.clone()))
                        } else {
                            None
                        };
                        tab.create_tag(cx.jobs, cx.settings, name.trim().to_string(), *at, message.clone(), remote);
                    }
                    out = Out::Close;
                }
            }
            TabDialog::Stash { message, keep_index, paths } => {
                ui.heading(if paths.is_empty() { "Stash changes".to_string() } else { format!("Stash {} file(s)", paths.len()) });
                ui.add(egui::TextEdit::singleline(message).hint_text("stash message (optional)").desired_width(400.0)).request_focus();
                if paths.is_empty() {
                    ui.checkbox(keep_index, "Keep staged changes in the index");
                }
                ui.checkbox(&mut cx.settings.stash_include_untracked, "Include untracked files");
                if let Some(ok) = ok_cancel(ui, "Stash", true) {
                    if ok {
                        tab.stash(cx.jobs, cx.settings, message.clone(), paths.clone(), *keep_index);
                    }
                    out = Out::Close;
                }
            }
            TabDialog::PushUpstream { branch, remotes, remote, remote_branch } => {
                ui.heading("Push and set upstream");
                ui.label(format!("What remote/branch should '{branch}' push to and pull from?"));
                if remotes.is_empty() {
                    ui.label(RichText::new("This repository has no remote. Add one first.").color(pal.warn));
                } else {
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("push_remote").selected_text(remote.clone()).show_ui(ui, |ui| {
                            for r in remotes.iter() {
                                ui.selectable_value(remote, r.clone(), r);
                            }
                        });
                        ui.label("/");
                        ui.add(egui::TextEdit::singleline(remote_branch).desired_width(260.0));
                    });
                }
                if let Some(ok) = ok_cancel(ui, "Push", !remotes.is_empty() && valid_ref_name(remote_branch)) {
                    if ok {
                        tab.push_to(cx.jobs, cx.settings, remote.clone(), branch.clone(), remote_branch.clone(), false, true);
                    }
                    out = Out::Close;
                }
            }
            TabDialog::ForcePush { remote, local, remote_branch } => {
                ui.heading("Push rejected");
                ui.label(format!("The remote branch {remote}/{remote_branch} has commits that are not in '{}'.", crate::tab::short_rev(local)));
                ui.label("You can pull first to integrate them, or force push to overwrite the remote branch.");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Pull").clicked() {
                        let m = tab.pull_mode;
                        tab.pull(cx.jobs, cx.settings, m);
                        out = Out::Close;
                    }
                    if ui.button(RichText::new("Force push").color(pal.error)).clicked() {
                        tab.push_to(cx.jobs, cx.settings, remote.clone(), local.clone(), remote_branch.clone(), true, false);
                        out = Out::Close;
                    }
                    if ui.button("Cancel").clicked() {
                        out = Out::Close;
                    }
                });
            }
            TabDialog::AddRemote { name, url, push_url } => {
                ui.heading("Add remote");
                super::integrations_ui::fork_picker(tab, ui, cx, name, url);
                egui::Grid::new("add_remote").num_columns(2).show(ui, |ui| {
                    ui.label("Name");
                    ui.add(egui::TextEdit::singleline(name).desired_width(320.0));
                    ui.end_row();
                    ui.label("Pull URL");
                    ui.add(egui::TextEdit::singleline(url).desired_width(320.0));
                    ui.end_row();
                    ui.label("Push URL");
                    ui.add(egui::TextEdit::singleline(push_url).hint_text("(optional)").desired_width(320.0));
                    ui.end_row();
                });
                if let Some(ok) = ok_cancel(ui, "Add remote", !name.trim().is_empty() && !url.trim().is_empty()) {
                    if ok {
                        let (n, u, p) = (name.trim().to_string(), url.trim().to_string(), push_url.trim().to_string());
                        let net = cx.settings.net_config();
                        tab.op(cx.jobs, format!("Add remote {n}"), move |r, jc| {
                            crate::git::ops::add_remote(r, &n, &u, Some(&p))?;
                            let pr = |s: String| jc.progress(s);
                            let _ = crate::git::remote::fetch_remote(r, &n, &net, false, &pr);
                            Ok(Done::msg(format!("Added remote {n}")))
                        });
                    }
                    out = Out::Close;
                }
            }
            TabDialog::EditRemote { old, name, url, push_url } => {
                ui.heading(format!("Edit remote {old}"));
                egui::Grid::new("edit_remote").num_columns(2).show(ui, |ui| {
                    ui.label("Name");
                    ui.add(egui::TextEdit::singleline(name).desired_width(320.0));
                    ui.end_row();
                    ui.label("Pull URL");
                    ui.add(egui::TextEdit::singleline(url).desired_width(320.0));
                    ui.end_row();
                    ui.label("Push URL");
                    ui.add(egui::TextEdit::singleline(push_url).desired_width(320.0));
                    ui.end_row();
                });
                if let Some(ok) = ok_cancel(ui, "Save", !name.trim().is_empty() && !url.trim().is_empty()) {
                    if ok {
                        let (o, n, u, p) = (old.clone(), name.trim().to_string(), url.trim().to_string(), push_url.trim().to_string());
                        tab.op(cx.jobs, "Edit remote", move |r, _| {
                            crate::git::ops::edit_remote(r, &o, &n, &u, Some(&p))?;
                            Ok(Done::msg(format!("Updated remote {n}")))
                        });
                    }
                    out = Out::Close;
                }
            }
            TabDialog::AddSubmodule { url, path } => {
                ui.heading("Add submodule");
                egui::Grid::new("add_sub").num_columns(2).show(ui, |ui| {
                    ui.label("URL");
                    ui.add(egui::TextEdit::singleline(url).desired_width(320.0));
                    ui.end_row();
                    ui.label("Path");
                    ui.add(egui::TextEdit::singleline(path).hint_text("relative path in this repository").desired_width(320.0));
                    ui.end_row();
                });
                if let Some(ok) = ok_cancel(ui, "Add submodule", !url.trim().is_empty() && !path.trim().is_empty()) {
                    if ok {
                        let (u, p) = (url.trim().to_string(), path.trim().to_string());
                        tab.op(cx.jobs, "Add submodule", move |r, _| {
                            crate::git::ops::submodule_add(r, &u, &p)?;
                            Ok(Done::msg(format!("Added submodule {p}")))
                        });
                    }
                    out = Out::Close;
                }
            }
            TabDialog::AddWorktree { name, path, branch } => {
                ui.heading("Add worktree");
                egui::Grid::new("add_wt").num_columns(2).show(ui, |ui| {
                    ui.label("Name");
                    ui.add(egui::TextEdit::singleline(name).desired_width(280.0));
                    ui.end_row();
                    ui.label("Folder");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(path).desired_width(240.0));
                        if ui.button("…").clicked() {
                            if let Some(p) = rfd::FileDialog::new().pick_folder() {
                                *path = p.join(if name.is_empty() { "worktree" } else { name.as_str() }).to_string_lossy().to_string();
                            }
                        }
                    });
                    ui.end_row();
                    ui.label("Branch");
                    ui.add(egui::TextEdit::singleline(branch).hint_text("existing or new branch (optional)").desired_width(280.0));
                    ui.end_row();
                });
                if let Some(ok) = ok_cancel(ui, "Create worktree", !name.trim().is_empty() && !path.trim().is_empty()) {
                    if ok {
                        let (n, p, b) = (name.trim().to_string(), path.trim().to_string(), branch.trim().to_string());
                        tab.op(cx.jobs, "Add worktree", move |r, _| {
                            crate::git::ops::worktree_add(r, &n, &p, Some(&b))?;
                            Ok(Done::msg(format!("Created worktree {n}")))
                        });
                    }
                    out = Out::Close;
                }
            }
            TabDialog::GitFlowInit(cfg) => {
                ui.heading("Initialize Git Flow");
                if cfg.master.is_empty() {
                    let has_main = tab.info.as_ref().map(|i| i.local.iter().any(|b| b.name == "main")).unwrap_or(false);
                    *cfg = GitFlowConfig {
                        master: if has_main { "main".into() } else { "master".into() },
                        develop: "develop".into(),
                        feature: "feature/".into(),
                        release: "release/".into(),
                        hotfix: "hotfix/".into(),
                        support: "support/".into(),
                        version_tag: String::new(),
                    };
                }
                egui::Grid::new("gf_init").num_columns(2).show(ui, |ui| {
                    for (label, v) in [
                        ("Production branch", &mut cfg.master),
                        ("Development branch", &mut cfg.develop),
                        ("Feature prefix", &mut cfg.feature),
                        ("Release prefix", &mut cfg.release),
                        ("Hotfix prefix", &mut cfg.hotfix),
                        ("Version tag prefix", &mut cfg.version_tag),
                    ] {
                        ui.label(label);
                        ui.add(egui::TextEdit::singleline(v).desired_width(240.0));
                        ui.end_row();
                    }
                });
                if let Some(ok) = ok_cancel(ui, "Initialize", !cfg.master.is_empty() && !cfg.develop.is_empty()) {
                    if ok {
                        let c = cfg.clone();
                        tab.op(cx.jobs, "Git Flow init", move |r, _| {
                            crate::git::ops::gitflow_init(r, &c)?;
                            Ok(Done::msg("Git Flow initialized"))
                        });
                    }
                    out = Out::Close;
                }
            }
            TabDialog::GitFlowStart { kind, name } => {
                ui.heading(format!("Start {}", kind.label()));
                ui.add(egui::TextEdit::singleline(name).hint_text(if *kind == FlowKind::Feature { "feature name" } else { "version" }).desired_width(400.0)).request_focus();
                if let Some(ok) = ok_cancel(ui, "Start", valid_ref_name(name)) {
                    if ok {
                        if let Some(cfg) = tab.info.as_ref().and_then(|i| i.gitflow.clone()) {
                            let (k, n) = (*kind, name.trim().to_string());
                            tab.op(cx.jobs, format!("Start {}", k.label()), move |r, _| {
                                let b = crate::git::ops::gitflow_start(r, &cfg, k, &n)?;
                                Ok(Done::msg(format!("Started {b}")))
                            });
                        }
                    }
                    out = Out::Close;
                }
            }
            TabDialog::GitFlowFinish { kind, branch, tag_message, delete } => {
                ui.heading(format!("Finish {branch}"));
                if *kind != FlowKind::Feature {
                    ui.add(egui::TextEdit::multiline(tag_message).hint_text("tag message").desired_rows(2).desired_width(400.0));
                }
                ui.checkbox(delete, "Delete branch after finishing");
                if let Some(ok) = ok_cancel(ui, "Finish", true) {
                    if ok {
                        if let Some(cfg) = tab.info.as_ref().and_then(|i| i.gitflow.clone()) {
                            let (k, b, m, del) = (*kind, branch.clone(), tag_message.clone(), *delete);
                            let ident = cx.settings.identity_for(&tab.path);
                            tab.op(cx.jobs, format!("Finish {b}"), move |r, _| {
                                let id = ident.as_ref().map(|(a, b)| (a.as_str(), b.as_str()));
                                crate::git::ops::gitflow_finish(r, &cfg, k, &b, if m.is_empty() { None } else { Some(&m) }, del, id)?;
                                Ok(Done::msg(format!("Finished {b}")))
                            });
                        }
                    }
                    out = Out::Close;
                }
            }
            TabDialog::LfsTrack { pattern, untrack } => {
                ui.heading(if *untrack { "LFS: untrack pattern" } else { "LFS: track pattern" });
                ui.add(egui::TextEdit::singleline(pattern).hint_text("e.g. *.psd").desired_width(400.0)).request_focus();
                if let Some(ok) = ok_cancel(ui, "OK", !pattern.trim().is_empty()) {
                    if ok {
                        let (p, u, wd) = (pattern.trim().to_string(), *untrack, tab.workdir());
                        tab.op(cx.jobs, "Git LFS", move |_, _| {
                            crate::git::cli::git(&wd, &["lfs", if u { "untrack" } else { "track" }, &p])?;
                            Ok(Done::msg(format!("LFS {} {p}", if u { "untracked" } else { "tracking" })))
                        });
                    }
                    out = Out::Close;
                }
            }
            TabDialog::Reword { oid, message } => {
                ui.heading("Edit commit message");
                ui.add(egui::TextEdit::multiline(message).desired_rows(6).desired_width(420.0));
                let head = tab.head_oid();
                if let Some(ok) = ok_cancel(ui, "Save", !message.trim().is_empty()) {
                    if ok && oid.is_some() && *oid != head {
                        tab.rewrite_commit(cx.jobs, cx.settings, oid.unwrap(), crate::tab::Rewrite::Reword(message.clone()));
                    } else if ok {
                        let m = message.clone();
                        tab.op(cx.jobs, "Reword", move |r, _| {
                            let before = r.head()?.target();
                            let oid = crate::git::ops::reword_head(r, &m)?;
                            let mut d = Done::msg("Commit message updated");
                            if let Some(b) = before {
                                d.undo = Some(crate::tab::UndoAction::HeadMove { label: "reword".into(), before: b, after: oid, hard: false });
                            }
                            Ok(d)
                        });
                    }
                    out = Out::Close;
                }
            }
            TabDialog::Confirm { title, text, action } => {
                ui.heading(title.as_str());
                ui.add(egui::Label::new(text.as_str()).wrap());
                if let Some(ok) = ok_cancel(ui, "Confirm", true) {
                    if ok {
                        run_confirm(tab, cx, std::mem::replace(action, ConfirmAction::DiscardAll));
                    }
                    out = Out::Close;
                }
            }
            TabDialog::Integration(d) => {
                if super::integrations_ui::show_dialog(tab, ui, cx, d) {
                    out = Out::Close;
                }
            }
        }
    });
    if modal.should_close() {
        out = Out::Close;
    }
    match out {
        Out::Keep => {
            if tab.dialog.is_none() {
                tab.dialog = Some(dialog);
            }
        }
        Out::Close => {}
    }
}

fn run_confirm(tab: &mut RepoTab, cx: &mut Ctx, action: ConfirmAction) {
    match action {
        ConfirmAction::Reset(oid, mode) => tab.reset(cx.jobs, oid, mode),
        ConfirmAction::Discard(files) => tab.discard_files(cx.jobs, files),
        ConfirmAction::DiscardAll => tab.discard_all(cx.jobs),
        ConfirmAction::DiscardLines(path, parts) => tab.apply_lines(cx.jobs, path, parts, crate::git::diff::PatchMode::Discard),
        ConfirmAction::Nothing => {}
        ConfirmAction::DropStash(i) => tab.stash_drop(cx.jobs, i),
        ConfirmAction::RemoveRemote(n) => tab.op(cx.jobs, "Remove remote", move |r, _| {
            crate::git::ops::remove_remote(r, &n)?;
            Ok(Done::msg(format!("Removed remote {n}")))
        }),
        ConfirmAction::DeleteRemoteBranch(full) => tab.delete_remote_branch(cx.jobs, full, cx.settings),
        ConfirmAction::DeleteTagRemote(name, remote) => tab.delete_tag(cx.jobs, cx.settings, name, Some(remote)),
        ConfirmAction::DropCommit(oid) => tab.rewrite_commit(cx.jobs, cx.settings, oid, crate::tab::Rewrite::Drop),
        ConfirmAction::RemoveWorktree(n) => tab.op(cx.jobs, "Remove worktree", move |r, _| {
            crate::git::ops::worktree_remove(r, &n)?;
            Ok(Done::msg(format!("Removed worktree {n}")))
        }),
    }
}
