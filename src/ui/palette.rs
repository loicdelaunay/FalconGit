//! Command palette (Ctrl+P) with fuzzy search over commands, branches, recent repos and files.

use crate::app::{Action, FalconApp, Tab};
use crate::git::remote::PullMode;
use crate::settings::ThemeChoice;
use crate::tab::CenterView;
use crate::theme::Palette;
use fuzzy_matcher::skim::SkimMatcherV2;
use fuzzy_matcher::FuzzyMatcher;

pub struct PaletteState {
    pub query: String,
    pub selected: usize,
    pub focus: bool,
}

impl PaletteState {
    pub fn new() -> Self {
        Self { query: String::new(), selected: 0, focus: true }
    }
}

#[derive(Clone)]
enum Cmd {
    Fetch,
    Pull(PullMode),
    Push,
    ForcePush,
    NewBranch,
    Stash,
    Pop,
    StageAll,
    UnstageAll,
    DiscardAll,
    Undo,
    Redo,
    Refresh,
    OpenRepo,
    Clone,
    Init,
    NewTab,
    CloseTab,
    Prefs,
    Theme(ThemeChoice),
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ToggleSidebar,
    ToggleDetail,
    Terminal,
    SystemTerminal,
    Search,
    ActivityLog,
    Checkout(String),
    CheckoutRemote(String),
    Merge(String),
    Rebase(String),
    OpenRecent(String),
    History(String),
    Blame(String),
    GitFlowInit,
    AddRemote,
    OpenFolder,
    LfsPull,
    CreatePr,
    Wip,
}

fn commands(app: &mut FalconApp) -> Vec<(String, &'static str, Cmd)> {
    let mut v: Vec<(String, &'static str, Cmd)> = vec![
        ("Open repository".into(), "Ctrl+O", Cmd::OpenRepo),
        ("Clone repository".into(), "", Cmd::Clone),
        ("Init repository".into(), "", Cmd::Init),
        ("New tab".into(), "Ctrl+T", Cmd::NewTab),
        ("Close tab".into(), "Ctrl+W", Cmd::CloseTab),
        ("Preferences".into(), "Ctrl+,", Cmd::Prefs),
        ("Theme: Dark".into(), "", Cmd::Theme(ThemeChoice::Dark)),
        ("Theme: Light".into(), "", Cmd::Theme(ThemeChoice::Light)),
        ("Theme: System".into(), "", Cmd::Theme(ThemeChoice::System)),
        ("Zoom in".into(), "Ctrl+=", Cmd::ZoomIn),
        ("Zoom out".into(), "Ctrl+-", Cmd::ZoomOut),
        ("Reset zoom".into(), "Ctrl+0", Cmd::ZoomReset),
        ("Toggle left panel".into(), "Ctrl+J", Cmd::ToggleSidebar),
        ("Toggle commit panel".into(), "Ctrl+K", Cmd::ToggleDetail),
    ];
    for r in app.settings.recent_repos.iter().take(30) {
        v.push((format!("Open recent: {}", crate::git::repo::repo_name(r)), "", Cmd::OpenRecent(r.clone())));
    }
    let Some(Tab::Repo(t)) = app.tabs.get_mut(app.active) else { return v };
    v.extend([
        ("Fetch all".to_string(), "Ctrl+Shift+F", Cmd::Fetch),
        ("Pull (fast-forward if possible)".into(), "Ctrl+Shift+L", Cmd::Pull(PullMode::Merge)),
        ("Pull (fast-forward only)".into(), "", Cmd::Pull(PullMode::FastForwardOnly)),
        ("Pull (rebase)".into(), "", Cmd::Pull(PullMode::Rebase)),
        ("Push".into(), "Ctrl+Shift+K", Cmd::Push),
        ("Force push".into(), "", Cmd::ForcePush),
        ("Create branch".into(), "Ctrl+B", Cmd::NewBranch),
        ("Stash changes".into(), "", Cmd::Stash),
        ("Pop stash".into(), "", Cmd::Pop),
        ("Stage all changes".into(), "Ctrl+Shift+S", Cmd::StageAll),
        ("Unstage all changes".into(), "Ctrl+Shift+U", Cmd::UnstageAll),
        ("Discard all changes".into(), "", Cmd::DiscardAll),
        ("Undo".into(), "Ctrl+Z", Cmd::Undo),
        ("Redo".into(), "Ctrl+Y", Cmd::Redo),
        ("Refresh".into(), "F5", Cmd::Refresh),
        ("Integrated terminal".into(), "Ctrl+`", Cmd::Terminal),
        ("Open system terminal".into(), "", Cmd::SystemTerminal),
        ("Open folder in file manager".into(), "", Cmd::OpenFolder),
        ("Search commits".into(), "Ctrl+F", Cmd::Search),
        ("Activity log".into(), "", Cmd::ActivityLog),
        ("Initialize Git Flow".into(), "", Cmd::GitFlowInit),
        ("Add remote".into(), "", Cmd::AddRemote),
        ("Git LFS: pull".into(), "", Cmd::LfsPull),
        ("Create pull request".into(), "", Cmd::CreatePr),
        ("Go to working changes (WIP)".into(), "Ctrl+Shift+M", Cmd::Wip),
    ]);
    if let Some(info) = &t.info {
        for b in &info.local {
            if !b.is_head {
                v.push((format!("Checkout: {}", b.name), "", Cmd::Checkout(b.name.clone())));
                v.push((format!("Merge into current: {}", b.name), "", Cmd::Merge(format!("refs/heads/{}", b.name))));
                v.push((format!("Rebase current onto: {}", b.name), "", Cmd::Rebase(b.name.clone())));
            }
        }
        for b in &info.remote_branches {
            v.push((format!("Checkout remote: {}", b.name), "", Cmd::CheckoutRemote(b.name.clone())));
        }
    }
    if t.files_cache.is_none() {
        if let Ok(r) = git2::Repository::open(&t.path) {
            t.files_cache = crate::git::history::list_files(&r).ok();
        }
    }
    if let Some(files) = &t.files_cache {
        for f in files.iter().take(20_000) {
            v.push((format!("File history: {f}"), "", Cmd::History(f.clone())));
            v.push((format!("Blame: {f}"), "", Cmd::Blame(f.clone())));
        }
    }
    v
}

fn run(app: &mut FalconApp, cmd: Cmd) {
    match cmd {
        Cmd::OpenRepo => {
            if let Some(p) = rfd::FileDialog::new().pick_folder() {
                app.actions.push(Action::OpenRepo(p.to_string_lossy().to_string()));
            }
        }
        Cmd::Clone => app.actions.push(Action::ShowWelcome(super::welcome::WelcomePage::Clone)),
        Cmd::Init => app.actions.push(Action::ShowWelcome(super::welcome::WelcomePage::Init)),
        Cmd::NewTab => app.actions.push(Action::NewTab),
        Cmd::CloseTab => app.actions.push(Action::CloseTab(app.active)),
        Cmd::Prefs => app.actions.push(Action::ShowPrefs),
        Cmd::Theme(t) => app.settings.theme = t,
        Cmd::ZoomIn => app.settings.zoom = (app.settings.zoom + 0.1).min(3.0),
        Cmd::ZoomOut => app.settings.zoom = (app.settings.zoom - 0.1).max(0.5),
        Cmd::ZoomReset => app.settings.zoom = 1.0,
        Cmd::ToggleSidebar => app.settings.sidebar_open = !app.settings.sidebar_open,
        Cmd::ToggleDetail => app.settings.detail_open = !app.settings.detail_open,
        Cmd::OpenRecent(p) => app.actions.push(Action::OpenRepo(p)),
        other => {
            let jobs = app.jobs.clone();
            let settings = app.settings.clone();
            let mut actions = Vec::new();
            let Some(Tab::Repo(t)) = app.tabs.get_mut(app.active) else { return };
            match other {
                Cmd::Fetch => t.fetch_all(&jobs, &settings, false),
                Cmd::Pull(m) => t.pull(&jobs, &settings, m),
                Cmd::Push => t.push(&jobs, &settings, false),
                Cmd::ForcePush => {
                    if let Some(b) = t.info.as_ref().and_then(|i| i.head_branch_info().cloned()) {
                        if let Some(up) = b.upstream {
                            let (r, rb) = up.split_once('/').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or(("origin".into(), b.name.clone()));
                            t.dialog = Some(super::dialogs::TabDialog::ForcePush { remote: r, local: b.name, remote_branch: rb });
                        } else {
                            t.push(&jobs, &settings, true);
                        }
                    }
                }
                Cmd::NewBranch => {
                    if let Some(o) = t.head_oid() {
                        t.dialog = Some(super::dialogs::TabDialog::CreateBranch { at: o, name: String::new(), checkout: true });
                    }
                }
                Cmd::Stash => t.dialog = Some(super::dialogs::TabDialog::Stash { message: String::new(), keep_index: false, paths: vec![] }),
                Cmd::Pop => t.stash_apply(&jobs, 0, true),
                Cmd::StageAll => t.stage_all(&jobs),
                Cmd::UnstageAll => t.unstage_all(&jobs),
                Cmd::DiscardAll => {
                    t.dialog = Some(super::dialogs::TabDialog::Confirm {
                        title: "Discard all changes".into(),
                        text: "Discard ALL staged and unstaged changes?".into(),
                        action: super::dialogs::ConfirmAction::DiscardAll,
                    })
                }
                Cmd::Undo => t.undo(&jobs),
                Cmd::Redo => t.redo(&jobs),
                Cmd::Refresh => t.refresh(&jobs, &settings, true),
                Cmd::Terminal => t.show_terminal = !t.show_terminal,
                Cmd::SystemTerminal => actions.push(Action::OpenTerminal(t.workdir())),
                Cmd::OpenFolder => actions.push(Action::OpenInExplorer(t.workdir())),
                Cmd::Search => {
                    t.view = CenterView::Graph;
                    t.graph_ui.search_open = true;
                    t.graph_ui.search_focus = true;
                }
                Cmd::ActivityLog => {
                    t.show_log = true;
                    t.show_terminal = false;
                }
                Cmd::Checkout(b) => t.checkout_branch(&jobs, b, settings.auto_stash_on_checkout),
                Cmd::CheckoutRemote(b) => t.checkout_remote(&jobs, b, None),
                Cmd::Merge(b) => t.merge(&jobs, &settings, b, false, false),
                Cmd::Rebase(b) => t.rebase(&jobs, &settings, b),
                Cmd::GitFlowInit => t.dialog = Some(super::dialogs::TabDialog::GitFlowInit(Default::default())),
                Cmd::AddRemote => t.dialog = Some(super::dialogs::TabDialog::AddRemote { name: String::new(), url: String::new(), push_url: String::new() }),
                Cmd::LfsPull => {
                    let wd = t.workdir();
                    t.op(&jobs, "Git LFS pull", move |_, jc| {
                        crate::git::cli::git_with_progress(&wd, &["lfs", "pull"], |l| jc.progress(l.to_string()))?;
                        Ok(crate::tab::Done::msg("LFS objects pulled"))
                    });
                }
                Cmd::CreatePr => {
                    if let Some(b) = t.head_branch().map(|s| s.to_string()) {
                        t.dialog = super::integrations_ui::create_pr_dialog(t, &settings, &b, None);
                    }
                }
                Cmd::Wip => t.selection = crate::tab::Selection::Wip,
                Cmd::History(f) | Cmd::Blame(f) if false => {
                    let _ = f;
                }
                _ => {}
            }
            app.actions.extend(actions);
        }
    }
}

fn run_file(app: &mut FalconApp, cmd: Cmd) {
    let (path, blame) = match cmd {
        Cmd::History(p) => (p, false),
        Cmd::Blame(p) => (p, true),
        other => return run(app, other),
    };
    let FalconApp { tabs, settings, jobs, toasts, actions, active, git_cli, integ_cache, .. } = app;
    let pal = crate::theme::palette(true);
    let mut cx = super::Ctx { settings, jobs, toasts, actions, pal, git_cli: *git_cli, integ: integ_cache };
    if let Some(Tab::Repo(t)) = tabs.get_mut(*active) {
        if blame {
            super::blame_view::open_blame(t, &mut cx, path, None);
        } else {
            super::blame_view::open_history(t, &mut cx, path);
        }
    }
}

pub fn show(app: &mut FalconApp, ctx: &egui::Context, pal: &Palette) {
    let Some(mut st) = app.palette.take() else { return };
    let cmds = commands(app);
    let matcher = SkimMatcherV2::default();
    let q = st.query.trim().to_string();
    let mut scored: Vec<(i64, usize)> = if q.is_empty() {
        cmds.iter().enumerate().filter(|(_, c)| !matches!(c.2, Cmd::History(_) | Cmd::Blame(_))).map(|(i, _)| (0, i)).collect()
    } else {
        cmds.iter().enumerate().filter_map(|(i, c)| matcher.fuzzy_match(&c.0, &q).map(|s| (s, i))).collect()
    };
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.truncate(200);
    let mut chosen: Option<Cmd> = None;
    let mut close = false;
    let n = scored.len();
    let (up, down, enter, esc) = ctx.input(|i| {
        (i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown), i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape))
    });
    if down && n > 0 {
        st.selected = (st.selected + 1).min(n - 1);
    }
    if up {
        st.selected = st.selected.saturating_sub(1);
    }
    if esc {
        close = true;
    }
    let modal = egui::Modal::new(egui::Id::new("palette")).area(egui::Modal::default_area(egui::Id::new("palette_area")).anchor(egui::Align2::CENTER_TOP, [0.0, 60.0])).show(ctx, |ui| {
        ui.set_width(560.0);
        let r = ui.add(egui::TextEdit::singleline(&mut st.query).hint_text("Type a command, branch, or file…").desired_width(540.0).font(egui::TextStyle::Heading));
        if st.focus {
            r.request_focus();
            st.focus = false;
        }
        if r.changed() {
            st.selected = 0;
        }
        ui.add_space(4.0);
        egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
            for (row, (_, i)) in scored.iter().enumerate() {
                let (label, sc, cmd) = &cmds[*i];
                let sel = row == st.selected;
                let resp = ui.add(egui::Button::selectable(sel, egui::RichText::new(label)).min_size(egui::vec2(540.0, 24.0)).right_text(egui::RichText::new(*sc).color(pal.text_weak).size(11.0)));
                if sel && (up || down) {
                    resp.scroll_to_me(None);
                }
                if resp.clicked() || (sel && enter) {
                    chosen = Some(cmd.clone());
                }
            }
            if n == 0 {
                ui.label(egui::RichText::new("No matching command").color(pal.text_weak));
            }
        });
    });
    if modal.should_close() {
        close = true;
    }
    if let Some(c) = chosen {
        run_file(app, c);
        return;
    }
    if !close {
        app.palette = Some(st);
    }
}
