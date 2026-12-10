//! UI for hosting / issue tracker integrations: pull requests, issues, repository browser, accounts.

use super::dialogs::TabDialog;
use super::widgets::{icon, section_header};
use super::Ctx;
use crate::app::{Action, FalconApp};
use crate::integrations::{self, Comment, Issue, MergeMethod, PrDetails, PullRequest, RemoteRepo, RepoRef};
use crate::settings::{Account, Provider, Settings};
use crate::git::diff::{BranchChanges, DiffSource};
use crate::jobs::Jobs;
use crate::tab::{CenterView, Done, RepoTab};
use crate::theme::Palette;
use egui::{Color32, CornerRadius, RichText, Sense, Ui, Vec2};
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct RepoListState {
    pub loading: bool,
    pub repos: Vec<RemoteRepo>,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct GlobalIntegrations {
    pub repos: HashMap<usize, RepoListState>,
}

#[derive(Default)]
pub struct TabIntegrations {
    pub resolved_for: Option<u64>,
    pub accounts_sig: Option<u64>,
    pub account: Option<usize>,
    pub repo: Option<RepoRef>,
    pub remote: String,
    pub prs: Option<Vec<PullRequest>>,
    pub prs_loading: bool,
    pub prs_error: Option<String>,
    pub issues: Option<Vec<Issue>>,
    pub issues_loading: bool,
    pub issues_error: Option<String>,
    pub tracker: Option<usize>,
    pub tracker_issues: Option<Vec<Issue>>,
    pub tracker_loading: bool,
    pub tracker_error: Option<String>,
    pub tracker_projects: Option<Vec<(String, String)>>,
    pub last_refresh: Option<Instant>,
    pub forks: Option<Vec<RemoteRepo>>,
    pub forks_loading: bool,
}

pub struct PrView {
    pub number: u64,
    pub details: Option<PrDetails>,
    pub error: Option<String>,
    pub comment: String,
    pub method: MergeMethod,
    /// commits and files of the pull request, computed from the local branches
    pub changes: Option<BranchChanges>,
    pub changes_error: Option<String>,
    pub changes_loading: bool,
    /// refs signature the changes were computed for (recomputed after a fetch)
    pub changes_sig: Option<u64>,
}

pub struct IssueView {
    pub issue: Issue,
    pub comments: Option<Vec<Comment>>,
    pub comment: String,
    pub tracker: bool,
    pub error: Option<String>,
}

pub enum IntegDialog {
    CreatePr { account: usize, repo: RepoRef, source: String, target: String, title: String, body: String, draft: bool, targets: Vec<String> },
    CreateIssue { title: String, body: String, tracker: bool },
}

#[derive(Default)]
pub struct RepoBrowser {
    pub account: usize,
    pub filter: String,
}

#[derive(Default)]
pub struct PrefsInteg {
    /// account being connected, or the edited copy of `editing`
    pub new: Option<Account>,
    /// index of the account being edited
    pub editing: Option<usize>,
}

// ------------------------------------------------------------------ helpers

fn ensure_resolved(tab: &mut RepoTab, settings: &Settings) {
    // accounts changed (added, removed, edited) or remotes changed: match again
    let accounts_sig = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for a in &settings.accounts {
            (a.provider as u8, &a.host, &a.username, &a.token, a.insecure_tls).hash(&mut h);
        }
        h.finish()
    };
    let sig = tab.refs_signature ^ accounts_sig.rotate_left(17);
    if tab.integ.resolved_for == Some(sig) {
        return;
    }
    if tab.integ.accounts_sig != Some(accounts_sig) {
        // an account was added, removed or edited: reload the lists from the new settings
        tab.integ.accounts_sig = Some(accounts_sig);
        tab.integ.last_refresh = None;
        tab.integ.prs = None;
        tab.integ.prs_error = None;
        tab.integ.issues = None;
        tab.integ.issues_error = None;
    }
    tab.integ.resolved_for = Some(sig);
    tab.integ.account = None;
    tab.integ.repo = None;
    if let Some(info) = &tab.info {
        let mut remotes: Vec<_> = info.remotes.iter().collect();
        remotes.sort_by_key(|r| if r.name == "origin" { 0 } else if r.name == "upstream" { 1 } else { 2 });
        for r in remotes {
            if let Some((i, rr)) = integrations::match_remote(&settings.accounts, &r.url) {
                tab.integ.account = Some(i);
                tab.integ.repo = Some(rr);
                tab.integ.remote = r.name.clone();
                break;
            }
        }
    }
    let repo_tracker = settings.per_repo.get(&tab.path).and_then(|r| r.issue_account);
    tab.integ.tracker = repo_tracker.filter(|i| settings.accounts.get(*i).map(|a| a.provider.is_issue_tracker_only()).unwrap_or(false)).or_else(|| {
        settings.accounts.iter().position(|a| a.provider.is_issue_tracker_only())
    });
}

fn refresh_lists(tab: &mut RepoTab, cx: &mut Ctx) {
    tab.integ.last_refresh = Some(Instant::now());
    if let (Some(ai), Some(rr)) = (tab.integ.account, tab.integ.repo.clone()) {
        let acc = cx.settings.accounts[ai].clone();
        let id = tab.id;
        tab.integ.prs_loading = true;
        tab.integ.issues_loading = true;
        let rr2 = rr.clone();
        let acc2 = acc.clone();
        cx.jobs.spawn(id, move |_| {
            let res = integrations::hosting(&acc).ok_or_else(|| anyhow::anyhow!("unsupported")).and_then(|h| h.list_prs(&rr));
            Box::new(move |app: &mut FalconApp| {
                if let Some(t) = app.tab_mut(id) {
                    t.integ.prs_loading = false;
                    match res {
                        Ok(v) => {
                            t.integ.prs = Some(v);
                            t.integ.prs_error = None;
                        }
                        Err(e) => t.integ.prs_error = Some(e.to_string()),
                    }
                }
            })
        });
        cx.jobs.spawn(id, move |_| {
            let res = integrations::hosting(&acc2).ok_or_else(|| anyhow::anyhow!("unsupported")).and_then(|h| h.list_issues(&rr2));
            Box::new(move |app: &mut FalconApp| {
                if let Some(t) = app.tab_mut(id) {
                    t.integ.issues_loading = false;
                    match res {
                        Ok(v) => {
                            t.integ.issues = Some(v);
                            t.integ.issues_error = None;
                        }
                        Err(e) => t.integ.issues_error = Some(e.to_string()),
                    }
                }
            })
        });
    }
    if let Some(ti) = tab.integ.tracker {
        let acc = cx.settings.accounts[ti].clone();
        let rs = cx.settings.per_repo.get(&tab.path).cloned().unwrap_or_default();
        let project = if acc.provider == Provider::Trello { rs.trello_board } else { rs.jira_project };
        let id = tab.id;
        tab.integ.tracker_loading = true;
        cx.jobs.spawn(id, move |_| {
            let res = integrations::tracker(&acc).ok_or_else(|| anyhow::anyhow!("unsupported")).and_then(|t| {
                let projects = t.list_projects().unwrap_or_default();
                let issues = if acc.provider == Provider::Trello && project.is_empty() { Vec::new() } else { t.list_issues(&project)? };
                Ok((projects, issues))
            });
            Box::new(move |app: &mut FalconApp| {
                if let Some(t) = app.tab_mut(id) {
                    t.integ.tracker_loading = false;
                    match res {
                        Ok((p, i)) => {
                            t.integ.tracker_projects = Some(p);
                            t.integ.tracker_issues = Some(i);
                            t.integ.tracker_error = None;
                        }
                        Err(e) => t.integ.tracker_error = Some(e.to_string()),
                    }
                }
            })
        });
    }
}

fn provider_label(cx: &Ctx, tab: &RepoTab) -> String {
    tab.integ.account.and_then(|i| cx.settings.accounts.get(i)).map(|a| a.provider.label().to_string()).unwrap_or_default()
}

// ------------------------------------------------------------------ sidebar

pub fn sidebar_sections(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx) {
    ensure_resolved(tab, cx.settings);
    let pal = cx.pal;
    let stale = tab.integ.last_refresh.map(|t| t.elapsed() > Duration::from_secs(300)).unwrap_or(true);
    if (tab.integ.account.is_some() || tab.integ.tracker.is_some()) && stale && tab.info.is_some() {
        refresh_lists(tab, cx);
    }
    if tab.integ.account.is_some() {
        let prov = provider_label(cx, tab);
        // ----------------------------------------------------- PRs
        let n = tab.integ.prs.as_ref().map(|v| v.len()).unwrap_or(0);
        let collapsed = tab.sidebar.collapsed.contains("prs");
        let r = section_header(ui, &format!("{}  PULL REQUESTS", icon::PR), n, collapsed, &pal).on_hover_text(format!("{prov} — {}", tab.integ.repo.as_ref().map(|r| r.path()).unwrap_or_default()));
        if r.clicked() {
            toggle(tab, "prs");
        }
        r.context_menu(|ui| {
            if ui.button("Refresh").clicked() {
                refresh_lists(tab, cx);
                ui.close();
            }
            if ui.button("Create pull request…").clicked() {
                if let Some(b) = tab.head_branch().map(|s| s.to_string()) {
                    tab.dialog = create_pr_dialog(tab, cx.settings, &b, None);
                }
                ui.close();
            }
        });
        if !collapsed {
            if tab.integ.prs_loading && tab.integ.prs.is_none() {
                ui.horizontal(|ui| {
                    ui.add_space(20.0);
                    ui.spinner();
                });
            }
            if let Some(e) = &tab.integ.prs_error {
                ui.label(RichText::new(format!("   {e}")).color(pal.error).size(11.0));
            }
            let prs = tab.integ.prs.clone().unwrap_or_default();
            for pr in prs.iter().take(200) {
                let sel = matches!(&tab.view, CenterView::Pr(v) if v.number == pr.number);
                let resp = item_row(ui, &format!("#{} {}", pr.number, pr.title), &pr.author, sel, if pr.draft { pal.text_weak } else { pal.text }, &pal);
                if resp.clicked() {
                    open_pr(tab, cx, pr.number);
                }
                let pr2 = pr.clone();
                resp.on_hover_text(format!("{} → {}\n{}", pr.source_branch, pr.target_branch, pr.title)).context_menu(|ui| {
                    if ui.button("Open").clicked() {
                        open_pr(tab, cx, pr2.number);
                        ui.close();
                    }
                    if ui.button(format!("Checkout {}", pr2.source_branch)).clicked() {
                        checkout_pr(tab, cx, &pr2);
                        ui.close();
                    }
                    if ui.button(format!("{} Open in browser", icon::LINK)).clicked() {
                        cx.actions.push(Action::OpenUrl(pr2.web_url.clone()));
                        ui.close();
                    }
                    if ui.button(format!("{} Copy link", icon::COPY)).clicked() {
                        ui.ctx().copy_text(pr2.web_url.clone());
                        ui.close();
                    }
                });
            }
            if prs.is_empty() && !tab.integ.prs_loading && tab.integ.prs_error.is_none() {
                ui.label(RichText::new("      No open pull requests").color(pal.text_weak).size(11.5));
            }
        }
        // ----------------------------------------------------- issues
        issues_section(tab, ui, cx, false);
    }
    if tab.integ.tracker.is_some() {
        issues_section(tab, ui, cx, true);
    }
}

fn toggle(tab: &mut RepoTab, key: &str) {
    if !tab.sidebar.collapsed.remove(key) {
        tab.sidebar.collapsed.insert(key.to_string());
    }
}

fn issues_section(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, tracker: bool) {
    let pal = cx.pal;
    let key = if tracker { "tissues" } else { "issues" };
    let (list, loading, error) = if tracker {
        (tab.integ.tracker_issues.clone(), tab.integ.tracker_loading, tab.integ.tracker_error.clone())
    } else {
        (tab.integ.issues.clone(), tab.integ.issues_loading, tab.integ.issues_error.clone())
    };
    let title = if tracker {
        let p = tab.integ.tracker.and_then(|i| cx.settings.accounts.get(i)).map(|a| a.provider.label().to_uppercase()).unwrap_or_default();
        format!("{}  {p} ISSUES", icon::ISSUE)
    } else {
        format!("{}  ISSUES", icon::ISSUE)
    };
    let collapsed = tab.sidebar.collapsed.contains(key);
    let r = section_header(ui, &title, list.as_ref().map(|v| v.len()).unwrap_or(0), collapsed, &pal);
    if r.clicked() {
        toggle(tab, key);
    }
    r.context_menu(|ui| {
        if ui.button("Refresh").clicked() {
            refresh_lists(tab, cx);
            ui.close();
        }
        if ui.button("Create issue…").clicked() {
            tab.dialog = Some(TabDialog::Integration(Box::new(IntegDialog::CreateIssue { title: String::new(), body: String::new(), tracker })));
            ui.close();
        }
    });
    if collapsed {
        return;
    }
    if tracker {
        // project / board picker
        let projects = tab.integ.tracker_projects.clone().unwrap_or_default();
        let ti = tab.integ.tracker.unwrap_or(0);
        let is_trello = cx.settings.accounts.get(ti).map(|a| a.provider == Provider::Trello).unwrap_or(false);
        let path = tab.path.clone();
        let rs = cx.settings.repo(&path);
        let cur = if is_trello { rs.trello_board.clone() } else { rs.jira_project.clone() };
        let cur_name = projects.iter().find(|p| p.0 == cur).map(|p| p.1.clone()).unwrap_or_else(|| if cur.is_empty() { if is_trello { "Select board".into() } else { "Assigned to me".into() } } else { cur.clone() });
        let mut changed = None;
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            egui::ComboBox::from_id_salt(("proj", tab.id)).selected_text(cur_name).width(ui.available_width() - 10.0).show_ui(ui, |ui| {
                if !is_trello && ui.selectable_label(cur.is_empty(), "Assigned to me").clicked() {
                    changed = Some(String::new());
                }
                for (id, name) in &projects {
                    if ui.selectable_label(&cur == id, name).clicked() {
                        changed = Some(id.clone());
                    }
                }
            });
        });
        if let Some(c) = changed {
            let rs = cx.settings.repo(&path);
            if is_trello {
                rs.trello_board = c;
            } else {
                rs.jira_project = c;
            }
            refresh_lists(tab, cx);
        }
    }
    if loading && list.is_none() {
        ui.horizontal(|ui| {
            ui.add_space(20.0);
            ui.spinner();
        });
    }
    if let Some(e) = error {
        ui.label(RichText::new(format!("   {e}")).color(pal.error).size(11.0));
    }
    for is in list.unwrap_or_default().iter().take(300) {
        let sel = matches!(&tab.view, CenterView::Issue(v) if v.issue.id == is.id);
        let resp = item_row(ui, &format!("{} {}", is.key, is.title), &is.state, sel, pal.text, &pal);
        if resp.clicked() {
            open_issue(tab, cx, is.clone(), tracker);
        }
        let is2 = is.clone();
        resp.context_menu(|ui| {
            if ui.button("Create branch from issue").clicked() {
                let name = branch_name_for_issue(&is2);
                if let Some(o) = tab.head_oid() {
                    tab.dialog = Some(TabDialog::CreateBranch { at: o, name, checkout: true });
                }
                ui.close();
            }
            if ui.button(format!("{} Open in browser", icon::LINK)).clicked() {
                cx.actions.push(Action::OpenUrl(is2.web_url.clone()));
                ui.close();
            }
            if ui.button(format!("{} Copy key", icon::COPY)).clicked() {
                ui.ctx().copy_text(is2.key.clone());
                ui.close();
            }
        });
    }
}

pub fn branch_name_for_issue(is: &Issue) -> String {
    let slug: String = is
        .title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .take(6)
        .collect::<Vec<_>>()
        .join("-");
    let key = is.key.trim_start_matches('#').to_string();
    format!("feature/{key}-{slug}")
}

fn item_row(ui: &mut Ui, text: &str, right: &str, selected: bool, color: Color32, pal: &Palette) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 22.0), Sense::click());
    if selected {
        ui.painter().rect_filled(rect, CornerRadius::ZERO, pal.selection);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::ZERO, pal.hover);
    }
    let rw = (right.len() as f32 * 6.5).min(90.0);
    let tr = egui::Rect::from_min_max(rect.left_top() + Vec2::new(22.0, 0.0), rect.right_bottom() - Vec2::new(rw + 10.0, 0.0));
    ui.painter().with_clip_rect(tr).text(tr.left_center(), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(12.5), color);
    let rr = egui::Rect::from_min_max(rect.right_top() - Vec2::new(rw + 6.0, 0.0), rect.right_bottom());
    ui.painter().with_clip_rect(rr).text(rect.right_center() - Vec2::new(6.0, 0.0), egui::Align2::RIGHT_CENTER, right, egui::FontId::proportional(10.5), pal.text_weak);
    resp
}

// ------------------------------------------------------------------ center views

fn open_pr(tab: &mut RepoTab, cx: &mut Ctx, number: u64) {
    tab.view = CenterView::Pr(Box::new(PrView {
        number,
        details: None,
        error: None,
        comment: String::new(),
        method: MergeMethod::Merge,
        changes: None,
        changes_error: None,
        changes_loading: false,
        changes_sig: None,
    }));
    tab.return_view = None;
    load_pr(tab, cx, number);
}

fn load_pr(tab: &mut RepoTab, cx: &mut Ctx, number: u64) {
    let (Some(ai), Some(rr)) = (tab.integ.account, tab.integ.repo.clone()) else { return };
    let acc = cx.settings.accounts[ai].clone();
    let id = tab.id;
    cx.jobs.spawn(id, move |_| {
        let res = integrations::hosting(&acc).ok_or_else(|| anyhow::anyhow!("unsupported")).and_then(|h| h.pr_details(&rr, number));
        Box::new(move |app: &mut FalconApp| {
            if let Some(v) = app.tab_mut(id).and_then(|t| pr_view_mut(t, number)) {
                match res {
                    Ok(d) => v.details = Some(d),
                    Err(e) => v.error = Some(e.to_string()),
                }
            }
        })
    });
}

fn open_issue(tab: &mut RepoTab, cx: &mut Ctx, issue: Issue, tracker: bool) {
    let iid = issue.id.clone();
    tab.view = CenterView::Issue(Box::new(IssueView { issue, comments: None, comment: String::new(), tracker, error: None }));
    let id = tab.id;
    if tracker {
        let Some(ti) = tab.integ.tracker else { return };
        let acc = cx.settings.accounts[ti].clone();
        cx.jobs.spawn(id, move |_| {
            let res = integrations::tracker(&acc).ok_or_else(|| anyhow::anyhow!("unsupported")).and_then(|t| t.issue_comments(&iid));
            Box::new(move |app: &mut FalconApp| apply_issue_comments(app, id, res))
        });
    } else {
        let (Some(ai), Some(rr)) = (tab.integ.account, tab.integ.repo.clone()) else { return };
        let acc = cx.settings.accounts[ai].clone();
        cx.jobs.spawn(id, move |_| {
            let res = integrations::hosting(&acc).ok_or_else(|| anyhow::anyhow!("unsupported")).and_then(|h| h.issue_comments(&rr, &iid));
            Box::new(move |app: &mut FalconApp| apply_issue_comments(app, id, res))
        });
    }
}

fn apply_issue_comments(app: &mut FalconApp, id: u64, res: anyhow::Result<Vec<Comment>>) {
    if let Some(t) = app.tab_mut(id) {
        if let CenterView::Issue(v) = &mut t.view {
            match res {
                Ok(c) => v.comments = Some(c),
                Err(e) => v.error = Some(e.to_string()),
            }
        }
    }
}

/// Local refs holding the source and the target branch of a pull request, best first.
fn pr_refs(remote: &str, pr: &PullRequest) -> (Vec<String>, Vec<String>) {
    let (s, t, n) = (&pr.source_branch, &pr.target_branch, pr.number);
    let source = if pr.source_clone_url.is_some() {
        // fork: remote "pr-N" added by Fetch / Checkout
        vec![format!("refs/remotes/pr-{n}/{s}"), format!("refs/heads/pr-{n}-{s}")]
    } else {
        vec![format!("refs/remotes/{remote}/{s}"), format!("refs/heads/{s}")]
    };
    (source, vec![format!("refs/remotes/{remote}/{t}"), format!("refs/heads/{t}")])
}

/// The pull request view, whether shown or waiting behind a diff opened from it.
fn pr_view_mut(t: &mut RepoTab, number: u64) -> Option<&mut PrView> {
    if let CenterView::Pr(v) = &mut t.view {
        if v.number == number {
            return Some(v);
        }
    }
    match &mut t.return_view {
        Some(CenterView::Pr(v)) if v.number == number => Some(v),
        _ => None,
    }
}

/// Computes (again, after a fetch) the commits and files the pull request brings.
fn ensure_pr_changes(tab: &mut RepoTab, jobs: &Jobs) {
    let sig = tab.refs_signature;
    let (path, remote, id) = (tab.path.clone(), tab.integ.remote.clone(), tab.id);
    let CenterView::Pr(v) = &mut tab.view else { return };
    let Some(d) = &v.details else { return };
    if v.changes_sig == Some(sig) || v.changes_loading {
        return;
    }
    v.changes_sig = Some(sig);
    v.changes_loading = true;
    let number = v.number;
    let (src, tgt) = pr_refs(&remote, &d.pr);
    jobs.spawn(id, move |_| {
        let res = crate::git::repo::open(&path).and_then(|r| crate::git::diff::branch_changes(&r, &src, &tgt));
        Box::new(move |app: &mut FalconApp| {
            if let Some(v) = app.tab_mut(id).and_then(|t| pr_view_mut(t, number)) {
                v.changes_loading = false;
                match res {
                    Ok(c) => {
                        v.changes = Some(c);
                        v.changes_error = None;
                    }
                    Err(e) => {
                        v.changes = None;
                        v.changes_error = Some(e.to_string());
                    }
                }
            }
        })
    });
}

/// Fetches the source branch of a pull request (adding a "pr-N" remote for a fork);
/// returns the remote it is in.
fn fetch_pr_source(r: &git2::Repository, remote: &str, pr_url: Option<&str>, number: u64, net: &crate::git::remote::NetConfig, p: &(dyn Fn(String) + Sync)) -> anyhow::Result<String> {
    let remote_name = match pr_url {
        Some(u) => {
            let name = format!("pr-{number}");
            if r.find_remote(&name).is_err() {
                r.remote(&name, u)?;
            }
            name
        }
        None => remote.to_string(),
    };
    crate::git::remote::fetch_remote(r, &remote_name, net, false, p)?;
    Ok(remote_name)
}

fn fetch_pr(tab: &mut RepoTab, cx: &mut Ctx, pr: &PullRequest) {
    let net = cx.settings.net_config();
    let remote = tab.integ.remote.clone();
    let url = pr.source_clone_url.clone();
    let number = pr.number;
    let branch = pr.source_branch.clone();
    tab.op(cx.jobs, format!("Fetch PR #{number}"), move |r, jc| {
        let p = |s: String| jc.progress(s);
        let from = fetch_pr_source(r, &remote, url.as_deref(), number, &net, &p)?;
        Ok(Done::msg(format!("Fetched {from}/{branch}")))
    });
}

fn checkout_pr(tab: &mut RepoTab, cx: &mut Ctx, pr: &PullRequest) {
    let local_exists = tab.info.as_ref().map(|i| i.local.iter().any(|b| b.name == pr.source_branch)).unwrap_or(false);
    if local_exists {
        tab.checkout_branch(cx.jobs, pr.source_branch.clone(), cx.settings.auto_stash_on_checkout);
        return;
    }
    let remote = tab.integ.remote.clone();
    let remote_branch = format!("{remote}/{}", pr.source_branch);
    let has_remote_branch = tab.info.as_ref().map(|i| i.remote_branches.iter().any(|b| b.name == remote_branch)).unwrap_or(false);
    if has_remote_branch && pr.source_clone_url.is_none() {
        tab.checkout_remote(cx.jobs, remote_branch, None);
        return;
    }
    // fetch the branch (from fork if needed) then checkout
    let net = cx.settings.net_config();
    let url = pr.source_clone_url.clone();
    let branch = pr.source_branch.clone();
    let number = pr.number;
    tab.op(cx.jobs, format!("Checkout PR #{number}"), move |r, jc| {
        let p = |s: String| jc.progress(s);
        let remote_name = fetch_pr_source(r, &remote, url.as_deref(), number, &net, &p)?;
        let rb = format!("{remote_name}/{branch}");
        let local = if url.is_some() { format!("pr-{number}-{branch}") } else { branch.clone() };
        crate::git::ops::checkout_remote_branch(r, &rb, Some(&local))?;
        Ok(Done::msg(format!("Checked out PR #{number} as {local}")))
    });
}

pub fn show_center(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx) {
    let pal = cx.pal;
    let mut close = false;
    let mut reload_pr: Option<u64> = None;
    ensure_pr_changes(tab, cx.jobs);
    enum A {
        Comment(String),
        Merge(MergeMethod),
        Approve,
        ClosePr,
        Checkout(PullRequest),
        IssueComment(String, String, bool),
        Branch(Issue),
        FetchPr(PullRequest),
        /// every change of the pull request (merge base -> tip) in the right panel
        ShowRange(git2::Oid, git2::Oid),
        SelectCommit(git2::Oid),
        ShowInGraph(git2::Oid),
        OpenFile(git2::Oid, git2::Oid, crate::git::FileChange),
    }
    let mut act: Option<A> = None;
    let selected_commit = match tab.selection {
        crate::tab::Selection::Commit(o) => Some(o),
        _ => None,
    };
    match &mut tab.view {
        CenterView::Pr(v) => {
            egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Pull request #{}", v.number)).strong().size(14.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("\u{f05cd}").clicked() {
                            close = true;
                        }
                        if ui.button("\u{f05d5}").on_hover_text("Reload").clicked() {
                            reload_pr = Some(v.number);
                        }
                        if let Some(d) = &v.details {
                            if ui.button(format!("{} Open in browser", icon::LINK)).clicked() {
                                cx.actions.push(Action::OpenUrl(d.pr.web_url.clone()));
                            }
                        }
                    });
                });
            });
            if let Some(e) = &v.error {
                ui.label(RichText::new(e).color(pal.error));
            }
            let Some(d) = v.details.clone() else {
                if v.error.is_none() {
                    ui.vertical_centered(|ui| ui.spinner());
                }
                return finish(tab, cx, close, reload_pr, None::<()>);
            };
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                egui::Frame::new().inner_margin(egui::Margin::same(14)).show(ui, |ui| {
                    ui.label(RichText::new(&d.pr.title).size(18.0).strong());
                    ui.horizontal_wrapped(|ui| {
                        let (c, s) = match d.pr.state.as_str() {
                            "merged" => (Color32::from_rgb(0x8e, 0x5c, 0xe0), "Merged"),
                            "closed" => (pal.error, "Closed"),
                            "draft" => (pal.text_weak, "Draft"),
                            _ => (pal.success, "Open"),
                        };
                        egui::Frame::new().fill(c).corner_radius(CornerRadius::same(10)).inner_margin(egui::Margin::symmetric(8, 2)).show(ui, |ui| {
                            ui.label(RichText::new(s).color(Color32::WHITE).size(11.5));
                        });
                        // branch names: click the source to see every change of the pull request
                        let ch = v.changes.as_ref();
                        ui.label(RichText::new(format!("{} wants to merge", d.pr.author)).color(pal.text_weak));
                        let src_tip = if let Some(c) = ch { format!("{} · {}\nClick to see the changes it brings", c.source_ref, &c.tip.to_string()[..8]) } else { "Fetch the branch to see its changes".into() };
                        if branch_chip(ui, &d.pr.source_branch, pal.accent).on_hover_text(src_tip).clicked() {
                            if let Some(c) = ch {
                                act = Some(A::ShowRange(c.base, c.tip));
                            }
                        }
                        ui.label(RichText::new("into").color(pal.text_weak));
                        let tgt_tip = if let Some(c) = ch { format!("{} · {}\nClick to see its latest commit", c.target_ref, &c.target_tip.to_string()[..8]) } else { String::new() };
                        if branch_chip(ui, &d.pr.target_branch, pal.text_weak).on_hover_text(tgt_tip).clicked() {
                            if let Some(c) = ch {
                                act = Some(A::SelectCommit(c.target_tip));
                            }
                        }
                    });
                    ui.label(RichText::new(format!("+{} -{} in {} file(s) · created {} · updated {}", d.additions, d.deletions, d.changed_files, d.pr.created, d.pr.updated)).size(11.0).color(pal.text_weak));
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(format!("Checkout {}", d.pr.source_branch)).clicked() {
                            act = Some(A::Checkout(d.pr.clone()));
                        }
                        if d.pr.state == "open" || d.pr.state == "draft" {
                            if ui.button(format!("{} Approve", icon::CHECK)).clicked() {
                                act = Some(A::Approve);
                            }
                            egui::ComboBox::from_id_salt("merge_method")
                                .selected_text(match v.method {
                                    MergeMethod::Merge => "Merge commit",
                                    MergeMethod::Squash => "Squash and merge",
                                    MergeMethod::Rebase => "Rebase and merge",
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut v.method, MergeMethod::Merge, "Merge commit");
                                    ui.selectable_value(&mut v.method, MergeMethod::Squash, "Squash and merge");
                                    ui.selectable_value(&mut v.method, MergeMethod::Rebase, "Rebase and merge");
                                });
                            let mergeable = d.mergeable.unwrap_or(true);
                            if ui
                                .add_enabled(mergeable, egui::Button::new(RichText::new("Merge pull request").color(Color32::WHITE)).fill(pal.success))
                                .on_disabled_hover_text("Not mergeable (conflicts or checks)")
                                .clicked()
                            {
                                act = Some(A::Merge(v.method));
                            }
                            if ui.button(RichText::new("Close").color(pal.error)).clicked() {
                                act = Some(A::ClosePr);
                            }
                        }
                    });
                    ui.add_space(8.0);
                    if !d.checks.is_empty() {
                        ui.label(RichText::new("Checks").strong());
                        for c in &d.checks {
                            let (ic, col) = match c.status.as_str() {
                                "success" => (icon::CHECK, pal.success),
                                "failure" => (icon::CROSS, pal.error),
                                "pending" => ("\u{f0fd6}", pal.warn),
                                _ => ("•", pal.text_weak),
                            };
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(ic).color(col));
                                if c.url.is_empty() {
                                    ui.label(&c.name);
                                } else if ui.link(&c.name).clicked() {
                                    cx.actions.push(Action::OpenUrl(c.url.clone()));
                                }
                            });
                        }
                        ui.add_space(6.0);
                    }
                    if !d.reviews.is_empty() {
                        ui.label(RichText::new("Reviews").strong());
                        for (who, state) in &d.reviews {
                            ui.label(format!("{who}: {state}"));
                        }
                        ui.add_space(6.0);
                    }
                    // ------------------------------------------------ changes
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Changes").strong());
                        if let Some(c) = &v.changes {
                            ui.label(RichText::new(format!("{} → {}", c.source_ref, c.target_ref)).size(11.0).color(pal.text_weak))
                                .on_hover_text("Computed from the branches of this repository: fetch to get the latest commits of the pull request");
                        }
                        if v.changes_loading {
                            ui.spinner();
                        }
                        let tip = if d.pr.source_clone_url.is_some() { "Fetch the branch from the fork (adds a remote pr-N)" } else { "Fetch the branch from the remote" };
                        if ui.small_button(format!("{} Fetch {}", icon::FETCH, d.pr.source_branch)).on_hover_text(tip).clicked() {
                            act = Some(A::FetchPr(d.pr.clone()));
                        }
                    });
                    if let Some(e) = &v.changes_error {
                        ui.label(RichText::new(format!("{e}. Fetch it to see the commits and the code of the pull request.")).color(pal.text_weak));
                    }
                    if let Some(c) = &v.changes {
                        let (base, tip) = (c.base, c.tip);
                        if c.commits.is_empty() {
                            ui.label(RichText::new(format!("{} has no commit that {} does not already have (merged?).", c.source_ref, c.target_ref)).color(pal.text_weak));
                        }
                        let n = if c.truncated { format!("{}+", c.commits.len()) } else { c.commits.len().to_string() };
                        egui::CollapsingHeader::new(RichText::new(format!("Commits ({n})")).strong()).id_salt("pr_commits").default_open(c.commits.len() <= 30).show(ui, |ui| {
                            for cm in &c.commits {
                                let r = commit_row(ui, cm, selected_commit == Some(cm.oid), &pal);
                                let r = r.on_hover_text("Click: show this commit's files in the right panel · Double-click: show it in the graph");
                                if r.double_clicked() {
                                    act = Some(A::ShowInGraph(cm.oid));
                                } else if r.clicked() {
                                    act = Some(A::SelectCommit(cm.oid));
                                }
                                r.context_menu(|ui| {
                                    if ui.button("Show changes").clicked() {
                                        act = Some(A::SelectCommit(cm.oid));
                                        ui.close();
                                    }
                                    if ui.button("Show in graph").clicked() {
                                        act = Some(A::ShowInGraph(cm.oid));
                                        ui.close();
                                    }
                                    if ui.button("Copy SHA").clicked() {
                                        ui.ctx().copy_text(cm.oid.to_string());
                                        ui.close();
                                    }
                                });
                            }
                        });
                        let (adds, dels) = c.files.iter().fold((0, 0), |(a, d), f| (a + f.additions, d + f.deletions));
                        let title = format!("Files changed ({})  +{adds} −{dels}", c.files.len());
                        egui::CollapsingHeader::new(RichText::new(title).strong()).id_salt("pr_files").default_open(true).show(ui, |ui| {
                            if ui.small_button("Show all in the right panel").on_hover_text("Lists every file of the pull request next to the graph").clicked() {
                                act = Some(A::ShowRange(base, tip));
                            }
                            for f in &c.files {
                                let (r, _) = super::detail::file_row(ui, f, false, cx, None, None);
                                if r.on_hover_text(format!("{}\nClick to see the code changed by the pull request", f.path)).clicked() {
                                    act = Some(A::OpenFile(base, tip, f.clone()));
                                }
                            }
                        });
                    }
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add(egui::Label::new(if d.pr.body.trim().is_empty() { RichText::new("No description provided.").italics().color(pal.text_weak) } else { RichText::new(&d.pr.body) }).wrap());
                    ui.add_space(10.0);
                    ui.label(RichText::new(format!("Comments ({})", d.comments.len())).strong());
                    for c in &d.comments {
                        comment_box(ui, c, &pal);
                    }
                    ui.add_space(6.0);
                    ui.add(egui::TextEdit::multiline(&mut v.comment).hint_text("Leave a comment").desired_rows(3).desired_width(f32::INFINITY));
                    if ui.add_enabled(!v.comment.trim().is_empty(), egui::Button::new("Comment")).clicked() {
                        act = Some(A::Comment(std::mem::take(&mut v.comment)));
                    }
                });
            });
        }
        CenterView::Issue(v) => {
            egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Issue {}", v.issue.key)).strong().size(14.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("\u{f05cd}").clicked() {
                            close = true;
                        }
                        if ui.button(format!("{} Open in browser", icon::LINK)).clicked() {
                            cx.actions.push(Action::OpenUrl(v.issue.web_url.clone()));
                        }
                        if ui.button("Create branch").clicked() {
                            act = Some(A::Branch(v.issue.clone()));
                        }
                    });
                });
            });
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                egui::Frame::new().inner_margin(egui::Margin::same(14)).show(ui, |ui| {
                    ui.label(RichText::new(&v.issue.title).size(18.0).strong());
                    ui.label(RichText::new(format!("{} · by {} · assignee: {} · updated {}", v.issue.state, v.issue.author, if v.issue.assignee.is_empty() { "—" } else { &v.issue.assignee }, v.issue.updated)).color(pal.text_weak).size(11.5));
                    if !v.issue.labels.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            for l in &v.issue.labels {
                                egui::Frame::new().fill(pal.panel_alt).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(6, 1)).show(ui, |ui| {
                                    ui.label(RichText::new(l).size(11.0));
                                });
                            }
                        });
                    }
                    ui.separator();
                    ui.add(egui::Label::new(if v.issue.body.trim().is_empty() { RichText::new("No description.").italics().color(pal.text_weak) } else { RichText::new(&v.issue.body) }).wrap());
                    ui.add_space(10.0);
                    if let Some(e) = &v.error {
                        ui.label(RichText::new(e).color(pal.error));
                    }
                    match &v.comments {
                        Some(cs) => {
                            ui.label(RichText::new(format!("Comments ({})", cs.len())).strong());
                            for c in cs {
                                comment_box(ui, c, &pal);
                            }
                        }
                        None if v.error.is_none() => {
                            ui.spinner();
                        }
                        None => {}
                    }
                    ui.add_space(6.0);
                    ui.add(egui::TextEdit::multiline(&mut v.comment).hint_text("Leave a comment").desired_rows(3).desired_width(f32::INFINITY));
                    if ui.add_enabled(!v.comment.trim().is_empty(), egui::Button::new("Comment")).clicked() {
                        act = Some(A::IssueComment(v.issue.id.clone(), std::mem::take(&mut v.comment), v.tracker));
                    }
                });
            });
        }
        _ => {}
    }
    // ------------------------------------------------------------ actions
    if let Some(a) = act {
        match a {
            A::Checkout(pr) => checkout_pr(tab, cx, &pr),
            A::FetchPr(pr) => fetch_pr(tab, cx, &pr),
            A::ShowRange(base, tip) => tab.select_compare(base, tip, cx.jobs),
            A::SelectCommit(oid) => tab.select_commit(oid, cx.jobs),
            A::ShowInGraph(oid) => {
                if let Some(row) = tab.graph.commits.iter().position(|c| c.oid == oid) {
                    tab.graph_ui.scroll_to_row = Some(row);
                }
                tab.return_view = None;
                tab.view = CenterView::Graph;
                tab.select_commit(oid, cx.jobs);
            }
            A::OpenFile(base, tip, f) => {
                tab.select_compare(base, tip, cx.jobs);
                tab.open_diff(DiffSource::Range(base, tip), &f, false, cx.settings, cx.jobs);
            }
            A::Branch(is) => {
                if let Some(o) = tab.head_oid() {
                    tab.dialog = Some(TabDialog::CreateBranch { at: o, name: branch_name_for_issue(&is), checkout: true });
                }
            }
            A::IssueComment(iid, body, tracker) => {
                let tab_id = tab.id;
                if tracker {
                    if let Some(ti) = tab.integ.tracker {
                        let acc = cx.settings.accounts[ti].clone();
                        let iid2 = iid.clone();
                        cx.jobs.spawn(tab_id, move |_| {
                            let res = integrations::tracker(&acc).ok_or_else(|| anyhow::anyhow!("unsupported")).and_then(|t| {
                                t.comment_issue(&iid2, &body)?;
                                t.issue_comments(&iid2)
                            });
                            Box::new(move |app: &mut FalconApp| apply_issue_comments(app, tab_id, res))
                        });
                    }
                } else if let (Some(ai), Some(rr)) = (tab.integ.account, tab.integ.repo.clone()) {
                    let acc = cx.settings.accounts[ai].clone();
                    cx.jobs.spawn(tab_id, move |_| {
                        let res = integrations::hosting(&acc).ok_or_else(|| anyhow::anyhow!("unsupported")).and_then(|h| {
                            h.comment_issue(&rr, &iid, &body)?;
                            h.issue_comments(&rr, &iid)
                        });
                        Box::new(move |app: &mut FalconApp| apply_issue_comments(app, tab_id, res))
                    });
                }
            }
            other => {
                let CenterView::Pr(v) = &tab.view else { return };
                let number = v.number;
                let (Some(ai), Some(rr)) = (tab.integ.account, tab.integ.repo.clone()) else { return };
                let acc = cx.settings.accounts[ai].clone();
                let tab_id = tab.id;
                let label = match &other {
                    A::Comment(_) => "Comment",
                    A::Merge(_) => "Merge pull request",
                    A::Approve => "Approve",
                    _ => "Close pull request",
                };
                cx.toasts.info(format!("{label}…"));
                cx.jobs.spawn(tab_id, move |_| {
                    let res = integrations::hosting(&acc).ok_or_else(|| anyhow::anyhow!("unsupported")).and_then(|h| {
                        match other {
                            A::Comment(b) => h.comment_pr(&rr, number, &b)?,
                            A::Merge(m) => h.merge_pr(&rr, number, m)?,
                            A::Approve => h.approve_pr(&rr, number)?,
                            _ => h.close_pr(&rr, number)?,
                        }
                        h.pr_details(&rr, number)
                    });
                    let label = label.to_string();
                    Box::new(move |app: &mut FalconApp| {
                        match &res {
                            Ok(_) => app.toasts.success(format!("{label}: done")),
                            Err(e) => app.toasts.error(format!("{label} failed: {e}")),
                        }
                        if let Some(t) = app.tab_mut(tab_id) {
                            t.integ.last_refresh = None;
                            if let (CenterView::Pr(v), Ok(d)) = (&mut t.view, res) {
                                v.details = Some(d);
                            }
                        }
                    })
                });
            }
        }
    }
    finish(tab, cx, close, reload_pr, None::<()>);
}

fn finish<T>(tab: &mut RepoTab, cx: &mut Ctx, close: bool, reload: Option<u64>, _x: Option<T>) {
    if close {
        tab.view = CenterView::Graph;
        tab.return_view = None;
    } else if let Some(n) = reload {
        if let CenterView::Pr(v) = &mut tab.view {
            v.details = None;
            v.error = None;
            v.changes_sig = None;
        }
        load_pr(tab, cx, n);
    }
}

/// Clickable branch name of a pull request.
fn branch_chip(ui: &mut Ui, name: &str, color: Color32) -> egui::Response {
    let text = RichText::new(format!("{} {name}", icon::BRANCH)).color(color).size(12.0);
    ui.add(egui::Button::new(text).fill(color.gamma_multiply(0.12)).stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.5))).corner_radius(CornerRadius::same(10)))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// One commit of a pull request: short SHA, summary, author and age.
fn commit_row(ui: &mut Ui, c: &crate::git::diff::RangeCommit, selected: bool, pal: &Palette) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::click());
    if selected {
        ui.painter().rect_filled(rect.shrink2(Vec2::new(2.0, 1.0)), CornerRadius::same(5), pal.selection);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect.shrink2(Vec2::new(2.0, 1.0)), CornerRadius::same(5), pal.hover);
    }
    let y = rect.center().y;
    let p = ui.painter().with_clip_rect(rect);
    p.circle_stroke(egui::pos2(rect.left() + 12.0, y), 4.0, egui::Stroke::new(1.5, pal.accent));
    p.text(egui::pos2(rect.left() + 24.0, y), egui::Align2::LEFT_CENTER, &c.oid.to_string()[..7], egui::FontId::monospace(11.5), pal.text_weak);
    let right = format!("{} · {}", c.author, super::widgets::relative_time(c.time));
    let rg = p.layout_no_wrap(right, egui::FontId::proportional(11.0), pal.text_weak);
    let rw = rg.size().x;
    p.galley(egui::pos2(rect.right() - rw - 8.0, y - rg.size().y / 2.0), rg, pal.text_weak);
    let summary_rect = egui::Rect::from_min_max(egui::pos2(rect.left() + 84.0, rect.top()), egui::pos2(rect.right() - rw - 16.0, rect.bottom()));
    p.with_clip_rect(summary_rect).text(egui::pos2(summary_rect.left(), y), egui::Align2::LEFT_CENTER, &c.summary, egui::FontId::proportional(13.0), pal.text);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn comment_box(ui: &mut Ui, c: &Comment, pal: &Palette) {
    egui::Frame::new().fill(pal.panel_alt).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            super::widgets::avatar(ui, 20.0, &c.author, &c.author);
            ui.label(RichText::new(&c.author).strong());
            ui.label(RichText::new(&c.created).size(11.0).color(pal.text_weak));
        });
        ui.add(egui::Label::new(&c.body).wrap());
    });
    ui.add_space(4.0);
}

// ------------------------------------------------------------------ menu hooks

pub fn create_pr_dialog(tab: &mut RepoTab, settings: &Settings, source: &str, target: Option<&str>) -> Option<TabDialog> {
    ensure_resolved(tab, settings);
    let (Some(ai), Some(rr)) = (tab.integ.account, tab.integ.repo.clone()) else {
        return Some(TabDialog::Confirm {
            title: "No integration".into(),
            text: "Connect a GitHub / GitLab / Bitbucket / Azure DevOps account in Preferences > Integrations to create pull requests.".into(),
            action: super::dialogs::ConfirmAction::Nothing,
        });
    };
    let remote = tab.integ.remote.clone();
    let targets: Vec<String> = tab
        .info
        .as_ref()
        .map(|i| i.remote_branches.iter().filter(|b| b.remote.as_deref() == Some(remote.as_str())).map(|b| b.name.split_once('/').map(|x| x.1.to_string()).unwrap_or_default()).collect())
        .unwrap_or_default();
    let default_target = target
        .map(|s| s.to_string())
        .or_else(|| ["main", "master", "develop"].iter().find(|t| targets.iter().any(|x| x == *t)).map(|s| s.to_string()))
        .or_else(|| targets.first().cloned())
        .unwrap_or_else(|| "main".into());
    let title = tab
        .graph
        .commits
        .iter()
        .find(|c| tab.info.as_ref().and_then(|i| i.local.iter().find(|b| b.name == source)).and_then(|b| b.oid) == Some(c.oid))
        .map(|c| c.summary.clone())
        .unwrap_or_else(|| source.replace(['-', '_', '/'], " "));
    Some(TabDialog::Integration(Box::new(IntegDialog::CreatePr {
        account: ai,
        repo: rr,
        source: source.to_string(),
        target: default_target,
        title,
        body: String::new(),
        draft: false,
        targets,
    })))
}

pub fn branch_menu_items(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, branch: &str) {
    ensure_resolved(tab, cx.settings);
    if tab.integ.account.is_some() {
        let prov = provider_label(cx, tab);
        if ui.button(format!("{} Start a pull request on {prov}", icon::PR)).clicked() {
            tab.dialog = create_pr_dialog(tab, cx.settings, branch, None);
            ui.close();
        }
    }
}

pub fn remote_branch_menu_items(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, full: &str) {
    ensure_resolved(tab, cx.settings);
    if tab.integ.account.is_some() {
        let short = full.split_once('/').map(|x| x.1).unwrap_or(full).to_string();
        if ui.button(format!("{} Start a pull request from {short}", icon::PR)).clicked() {
            tab.dialog = create_pr_dialog(tab, cx.settings, &short, None);
            ui.close();
        }
    }
}

pub fn commit_web_url(tab: &mut RepoTab, cx: &mut Ctx, oid: git2::Oid) -> Option<String> {
    let info = tab.info.as_ref()?;
    let r = info.remotes.iter().find(|r| r.name == "origin").or(info.remotes.first())?;
    let web = super::menus::web_url_of(&r.url)?;
    let _ = cx;
    if web.contains("dev.azure.com") {
        return Some(format!("{web}/commit/{oid}"));
    }
    if web.contains("bitbucket.org") {
        return Some(format!("{web}/commits/{oid}"));
    }
    if web.contains("gitlab") {
        return Some(format!("{web}/-/commit/{oid}"));
    }
    Some(format!("{web}/commit/{oid}"))
}

/// Shows the forks of the current repository inside the "Add remote" dialog.
pub fn fork_picker(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, name: &mut String, url: &mut String) {
    ensure_resolved(tab, cx.settings);
    let (Some(ai), Some(rr)) = (tab.integ.account, tab.integ.repo.clone()) else { return };
    if tab.integ.forks.is_none() && !tab.integ.forks_loading {
        if ui.small_button(format!("Load forks from {}", cx.settings.accounts[ai].provider.label())).clicked() {
            tab.integ.forks_loading = true;
            let acc = cx.settings.accounts[ai].clone();
            let id = tab.id;
            cx.jobs.spawn(id, move |_| {
                let res = integrations::hosting(&acc).ok_or_else(|| anyhow::anyhow!("unsupported")).and_then(|h| h.list_forks(&rr));
                Box::new(move |app: &mut FalconApp| {
                    if let Some(t) = app.tab_mut(id) {
                        t.integ.forks_loading = false;
                        match res {
                            Ok(f) => t.integ.forks = Some(f),
                            Err(e) => {
                                t.integ.forks = Some(vec![]);
                                app.toasts.error(format!("Cannot list forks: {e}"));
                            }
                        }
                    }
                })
            });
        }
    }
    if tab.integ.forks_loading {
        ui.spinner();
    }
    if let Some(forks) = &tab.integ.forks {
        egui::ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
            for f in forks {
                if ui.selectable_label(false, format!("{} ({})", f.full_name, f.owner)).clicked() {
                    *name = f.owner.clone();
                    *url = if f.clone_ssh.is_empty() { f.clone_https.clone() } else { f.clone_https.clone() };
                }
            }
            if forks.is_empty() {
                ui.label("No forks");
            }
        });
        ui.separator();
    }
}

/// Browses repositories of the connected accounts (clone page).
pub fn repo_browser(ui: &mut Ui, cx: &mut Ctx, b: &mut RepoBrowser, url: &mut String, name: &mut String) {
    let pal = cx.pal;
    let hosts: Vec<(usize, String)> = cx
        .settings
        .accounts
        .iter()
        .enumerate()
        .filter(|(_, a)| !a.provider.is_issue_tracker_only())
        .map(|(i, a)| (i, format!("{} ({})", a.provider.label(), if a.display_name.is_empty() { a.effective_host() } else { a.display_name.clone() })))
        .collect();
    ui.heading("Clone from your hosting accounts");
    if hosts.is_empty() {
        ui.label(RichText::new("Connect GitHub, GitLab, Bitbucket or Azure DevOps in Preferences > Integrations to browse your repositories here.").color(pal.text_weak));
        if ui.button("Open Integrations").clicked() {
            cx.actions.push(Action::ShowPrefs);
        }
        return;
    }
    if !hosts.iter().any(|(i, _)| *i == b.account) {
        b.account = hosts[0].0;
    }
    ui.horizontal(|ui| {
        for (i, label) in &hosts {
            if ui.selectable_label(b.account == *i, label).clicked() {
                b.account = *i;
            }
        }
    });
    let ai = b.account;
    let st = cx.integ.repos.entry(ai).or_default();
    if !st.loading && st.repos.is_empty() && st.error.is_none() {
        st.loading = true;
        let acc = cx.settings.accounts[ai].clone();
        cx.jobs.spawn(0, move |_| {
            let res = integrations::hosting(&acc).ok_or_else(|| anyhow::anyhow!("unsupported")).and_then(|h| h.list_repos());
            Box::new(move |app: &mut FalconApp| {
                let st = app.integ_cache.repos.entry(ai).or_default();
                st.loading = false;
                match res {
                    Ok(r) => st.repos = r,
                    Err(e) => st.error = Some(e.to_string()),
                }
            })
        });
    }
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut b.filter).hint_text(format!("{} filter repositories", icon::SEARCH)).desired_width(300.0));
        if ui.button("\u{f05d5}").on_hover_text("Reload").clicked() {
            st.repos.clear();
            st.error = None;
        }
    });
    if st.loading {
        ui.spinner();
    }
    if let Some(e) = &st.error {
        ui.label(RichText::new(e).color(pal.error));
    }
    let f = b.filter.to_lowercase();
    egui::ScrollArea::vertical().id_salt("repo_browser").max_height(300.0).show(ui, |ui| {
        for r in st.repos.iter().filter(|r| f.is_empty() || r.full_name.to_lowercase().contains(&f)).take(500) {
            let resp = ui.add(egui::Button::selectable(url == &r.clone_https || url == &r.clone_ssh, format!("{}{}  {}", if r.private { "\u{f0899} " } else { "" }, r.full_name, r.description)).min_size(Vec2::new(ui.available_width(), 22.0)));
            if resp.clicked() {
                *url = if !r.clone_ssh.is_empty() && !cx.settings.ssh.private_key.is_empty() { r.clone_ssh.clone() } else { r.clone_https.clone() };
                *name = r.full_name.rsplit('/').next().unwrap_or_default().to_string();
            }
        }
    });
}

pub fn show_dialog(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, d: &mut IntegDialog) -> bool {
    let pal = cx.pal;
    let mut close = false;
    match d {
        IntegDialog::CreatePr { account, repo, source, target, title, body, draft, targets } => {
            ui.heading("Create pull request");
            ui.label(RichText::new(format!("{} — {}", cx.settings.accounts.get(*account).map(|a| a.provider.label()).unwrap_or(""), repo.path())).color(pal.text_weak));
            egui::Grid::new("pr").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                ui.label("From");
                ui.label(RichText::new(source.as_str()).strong());
                ui.end_row();
                ui.label("Into");
                egui::ComboBox::from_id_salt("pr_target").selected_text(target.clone()).show_ui(ui, |ui| {
                    for t in targets.iter() {
                        ui.selectable_value(target, t.clone(), t);
                    }
                });
                ui.end_row();
                ui.label("Title");
                ui.add(egui::TextEdit::singleline(title).desired_width(320.0));
                ui.end_row();
            });
            ui.add(egui::TextEdit::multiline(body).hint_text("Description").desired_rows(6).desired_width(420.0));
            ui.checkbox(draft, "Create as draft");
            let pushed = tab
                .info
                .as_ref()
                .map(|i| i.remote_branches.iter().any(|b| b.name == format!("{}/{}", tab.integ.remote, source)))
                .unwrap_or(false);
            if !pushed {
                ui.label(RichText::new(format!("\u{f1083} '{source}' does not exist on {} yet — push it first.", tab.integ.remote)).color(pal.warn));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(!title.trim().is_empty(), egui::Button::new(RichText::new("Create pull request").strong())).clicked() {
                    let acc = cx.settings.accounts[*account].clone();
                    let (rr, s, t, ti, b, dr) = (repo.clone(), source.clone(), target.clone(), title.clone(), body.clone(), *draft);
                    let id = tab.id;
                    cx.jobs.spawn(id, move |_| {
                        let res = integrations::hosting(&acc).ok_or_else(|| anyhow::anyhow!("unsupported")).and_then(|h| h.create_pr(&rr, &ti, &b, &s, &t, dr));
                        Box::new(move |app: &mut FalconApp| match res {
                            Ok(pr) => {
                                app.toasts.success(format!("Created pull request #{}", pr.number));
                                if let Some(t) = app.tab_mut(id) {
                                    t.integ.last_refresh = None;
                                }
                            }
                            Err(e) => app.toasts.error(format!("Create pull request failed: {e}")),
                        })
                    });
                    close = true;
                }
                if ui.button("Open in browser instead").clicked() {
                    if let Some(h) = cx.settings.accounts.get(*account).and_then(integrations::hosting) {
                        cx.actions.push(Action::OpenUrl(h.new_pr_url(repo, source, target)));
                    }
                    close = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
            });
        }
        IntegDialog::CreateIssue { title, body, tracker } => {
            ui.heading("Create issue");
            ui.add(egui::TextEdit::singleline(title).hint_text("Title").desired_width(420.0));
            ui.add(egui::TextEdit::multiline(body).hint_text("Description").desired_rows(6).desired_width(420.0));
            ui.horizontal(|ui| {
                if ui.add_enabled(!title.trim().is_empty(), egui::Button::new("Create")).clicked() {
                    let (ti, b) = (title.clone(), body.clone());
                    let id = tab.id;
                    if *tracker {
                        if let Some(i) = tab.integ.tracker {
                            let acc = cx.settings.accounts[i].clone();
                            let rs = cx.settings.per_repo.get(&tab.path).cloned().unwrap_or_default();
                            let project = if acc.provider == Provider::Trello { rs.trello_board } else { rs.jira_project };
                            cx.jobs.spawn(id, move |_| {
                                let res = integrations::tracker(&acc).ok_or_else(|| anyhow::anyhow!("unsupported")).and_then(|t| t.create_issue(&project, &ti, &b));
                                Box::new(move |app: &mut FalconApp| created_issue(app, id, res))
                            });
                        }
                    } else if let (Some(ai), Some(rr)) = (tab.integ.account, tab.integ.repo.clone()) {
                        let acc = cx.settings.accounts[ai].clone();
                        cx.jobs.spawn(id, move |_| {
                            let res = integrations::hosting(&acc).ok_or_else(|| anyhow::anyhow!("unsupported")).and_then(|h| h.create_issue(&rr, &ti, &b));
                            Box::new(move |app: &mut FalconApp| created_issue(app, id, res))
                        });
                    }
                    close = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
            });
        }
    }
    close
}

fn created_issue(app: &mut FalconApp, id: u64, res: anyhow::Result<Issue>) {
    match res {
        Ok(i) => {
            app.toasts.success(format!("Created issue {}", i.key));
            if let Some(t) = app.tab_mut(id) {
                t.integ.last_refresh = None;
            }
        }
        Err(e) => app.toasts.error(format!("Create issue failed: {e}")),
    }
}

// ------------------------------------------------------------------ preferences

pub fn prefs_page(app: &mut FalconApp, ui: &mut Ui, st: &mut PrefsInteg, pal: &Palette) {
    ui.heading("Integrations");
    ui.label(RichText::new("Connect hosting services and issue trackers with personal access tokens. Tokens are stored locally (encrypted with DPAPI on Windows) and only sent to the provider you configure.").color(pal.text_weak));
    ui.add_space(8.0);
    let mut remove = None;
    let mut test: Option<usize> = None;
    let mut edit = None;
    let mut open_url = None;
    let mut edit_done = None;
    let editing = st.editing;
    for (i, a) in app.settings.accounts.iter_mut().enumerate() {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if editing == Some(i) {
                if let Some(draft) = st.new.as_mut() {
                    let (done, url) = account_form(ui, draft, pal, true);
                    edit_done = done;
                    open_url = open_url.take().or(url);
                }
                return;
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(a.provider.label()).strong());
                ui.label(RichText::new(a.base_url()).color(pal.text_weak));
                if !a.display_name.is_empty() {
                    ui.label(RichText::new(format!("{} connected as {}", icon::CHECK, a.display_name)).color(pal.success));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Disconnect").clicked() {
                        remove = Some(i);
                    }
                    if ui.small_button("Test").clicked() {
                        test = Some(i);
                    }
                    if ui.small_button(format!("{} Edit", icon::PENCIL)).on_hover_text("Change the server address, user, token or certificate option").clicked() {
                        edit = Some(i);
                    }
                });
            });
            if a.provider.needs_host() {
                insecure_tls_checkbox(ui, a, pal);
            }
        });
    }
    if let Some(i) = edit {
        st.new = app.settings.accounts.get(i).cloned();
        st.editing = Some(i);
    }
    match (edit_done, st.editing) {
        (Some(true), Some(i)) => {
            if let (Some(mut acc), true) = (st.new.take(), i < app.settings.accounts.len()) {
                acc.token = acc.token.trim().to_string();
                acc.display_name.clear();
                app.settings.accounts[i] = acc;
                // repositories are matched again against the new address
                app.integ_cache.repos.clear();
                test_account(app, i);
            }
            st.editing = None;
        }
        (Some(false), _) => {
            st.new = None;
            st.editing = None;
        }
        _ => {}
    }
    if let Some(i) = remove {
        app.settings.accounts.remove(i);
        app.integ_cache.repos.clear();
        if st.editing.is_some() {
            st.new = None;
            st.editing = None;
        }
    }
    if let Some(i) = test {
        test_account(app, i);
    }
    ui.add_space(8.0);
    if st.editing.is_none() {
        match &mut st.new {
            None => {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Connect:");
                    for p in Provider::ALL {
                        if ui.button(p.label()).clicked() {
                            st.new = Some(Account { provider: p, ..Default::default() });
                        }
                    }
                });
            }
            Some(a) => {
                let mut done = None;
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    let (d, url) = account_form(ui, a, pal, false);
                    done = d;
                    open_url = open_url.take().or(url);
                });
                match done {
                    Some(true) => {
                        let mut acc = st.new.take().unwrap();
                        acc.token = acc.token.trim().to_string();
                        app.settings.accounts.push(acc);
                        let i = app.settings.accounts.len() - 1;
                        test_account(app, i);
                    }
                    Some(false) => st.new = None,
                    None => {}
                }
            }
        }
    }
    if let Some(url) = open_url {
        app.actions.push(Action::OpenUrl(url));
    }
}

/// Fields of an account being connected or edited. Returns Some(true) on Connect / Save,
/// Some(false) on Cancel, and the token page to open.
fn account_form(ui: &mut Ui, a: &mut Account, pal: &Palette, editing: bool) -> (Option<bool>, Option<String>) {
    let mut done = None;
    let mut url = None;
    let verb = if editing { "Edit" } else { "Connect" };
    ui.label(RichText::new(format!("{verb} {}", a.provider.label())).strong());
    ui.label(RichText::new(a.provider.token_help()).size(11.0).color(pal.text_weak));
    egui::Grid::new(("accform", editing)).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
        if a.provider.needs_host() {
            ui.label(if a.provider == Provider::Jira { "Base URL" } else { "Host" });
            let hint = match a.provider {
                Provider::Jira => "https://yourcompany.atlassian.net",
                Provider::Gitea => "git.mycompany.local:3000",
                _ => "git.mycompany.com",
            };
            ui.add(egui::TextEdit::singleline(&mut a.host).hint_text(hint).desired_width(300.0));
            ui.end_row();
        }
        let user_label = match a.provider {
            Provider::Bitbucket => Some("Username / e-mail"),
            Provider::BitbucketServer => Some("Username"),
            Provider::AzureDevOps => Some("Organization"),
            Provider::Jira => Some("E-mail (Cloud)"),
            Provider::Trello => Some("API key"),
            _ => None,
        };
        if let Some(l) = user_label {
            ui.label(l);
            ui.add(egui::TextEdit::singleline(&mut a.username).desired_width(300.0));
            ui.end_row();
        }
        ui.label("Token");
        ui.add(egui::TextEdit::singleline(&mut a.token).password(true).desired_width(300.0));
        ui.end_row();
    });
    if a.provider.needs_host() {
        insecure_tls_checkbox(ui, a, pal);
    }
    ui.horizontal(|ui| {
        let ok = !a.token.trim().is_empty() && (!a.provider.needs_host() || !a.host.trim().is_empty());
        if ui.add_enabled(ok, egui::Button::new(if editing { "Save" } else { "Connect" })).clicked() {
            done = Some(true);
        }
        if ui.button("Cancel").clicked() {
            done = Some(false);
        }
        if let Some(u) = token_url(a) {
            if ui.link(if editing { "Create a new token…" } else { "Create a token…" }).clicked() {
                url = Some(u);
            }
        }
    });
    (done, url)
}

fn token_url(a: &Account) -> Option<String> {
    Some(match a.provider {
        Provider::GitHub => "https://github.com/settings/tokens/new?scopes=repo,read:org,admin:public_key,workflow&description=FalconGit".into(),
        Provider::GitHubEnterprise if !a.host.is_empty() => format!("https://{}/settings/tokens/new", a.effective_host()),
        Provider::GitLab => "https://gitlab.com/-/user_settings/personal_access_tokens?name=FalconGit&scopes=api,read_user,write_repository".into(),
        Provider::GitLabSelfHosted if !a.host.is_empty() => format!("https://{}/-/user_settings/personal_access_tokens", a.effective_host()),
        Provider::Bitbucket => "https://bitbucket.org/account/settings/app-passwords/".into(),
        Provider::AzureDevOps if !a.username.is_empty() => format!("https://dev.azure.com/{}/_usersSettings/tokens", a.username),
        Provider::Jira => "https://id.atlassian.com/manage-profile/security/api-tokens".into(),
        Provider::Trello => "https://trello.com/power-ups/admin".into(),
        Provider::Gitea if !a.host.trim().is_empty() => format!("{}/user/settings/applications", a.base_url()),
        _ => return None,
    })
}

/// Per-account switch for servers with a self-signed certificate.
fn insecure_tls_checkbox(ui: &mut Ui, a: &mut Account, pal: &Palette) {
    if a.base_url().starts_with("http://") {
        return;
    }
    ui.checkbox(&mut a.insecure_tls, "Accept a self-signed certificate")
        .on_hover_text("For a server whose certificate is not signed by an authority installed on this computer. FalconGit then stops checking this server's certificate (API and clone / fetch / push over HTTPS). Prefer installing your company's root certificate.");
    if a.insecure_tls {
        ui.label(RichText::new(format!("{} The certificate of {} is not checked", icon::WARN, a.host_name())).size(11.0).color(pal.warn));
    }
}

fn test_account(app: &mut FalconApp, i: usize) {
    let acc = app.settings.accounts[i].clone();
    app.toasts.info(format!("Connecting to {}…", acc.provider.label()));
    app.jobs.spawn(0, move |_| {
        let res = if acc.provider.is_issue_tracker_only() {
            integrations::tracker(&acc).ok_or_else(|| anyhow::anyhow!("unsupported")).and_then(|t| t.current_user())
        } else {
            integrations::hosting(&acc).ok_or_else(|| anyhow::anyhow!("unsupported")).and_then(|h| h.current_user())
        };
        Box::new(move |app: &mut FalconApp| match res {
            Ok(name) => {
                if let Some(a) = app.settings.accounts.iter_mut().find(|a| a.provider == acc.provider && a.token == acc.token && a.host == acc.host) {
                    a.display_name = name.clone();
                }
                app.toasts.success(format!("{}: connected as {name}", acc.provider.label()));
            }
            Err(e) => app.toasts.error(format!("{}: {e}", acc.provider.label())),
        })
    });
}

/// "Add to GitHub/GitLab/..." buttons for a public SSH key (Preferences > SSH).
pub fn add_key_buttons(app: &mut FalconApp, ui: &mut Ui, key: &str) {
    let accounts: Vec<(usize, Account)> = app.settings.accounts.iter().cloned().enumerate().filter(|(_, a)| !a.provider.is_issue_tracker_only()).collect();
    for (_, a) in accounts {
        if ui.button(format!("Add to {}", a.provider.label())).clicked() {
            let key = key.trim().to_string();
            let title = format!("FalconGit {}", chrono::Local::now().format("%Y-%m-%d"));
            app.jobs.spawn(0, move |_| {
                let res = integrations::hosting(&a).ok_or_else(|| anyhow::anyhow!("unsupported")).and_then(|h| h.add_ssh_key(&title, &key));
                Box::new(move |app: &mut FalconApp| match res {
                    Ok(()) => app.toasts.success(format!("SSH key added to {}", a.provider.label())),
                    Err(e) => app.toasts.error(format!("Could not add SSH key: {e}")),
                })
            });
        }
    }
}
