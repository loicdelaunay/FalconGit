//! Top level application: tabs, global dialogs, background message pump.

use crate::git;
use crate::git::remote::AuthRequest;
use crate::jobs::{Jobs, Msg};
use crate::settings::{SavedCredential, Settings, ThemeChoice};
use crate::tab::{Busy, Done, FollowUp, RepoTab, Selection};
use crate::theme::{self, Palette};
use crate::ui;
use crossbeam_channel::Receiver;
use egui::{Key, KeyboardShortcut, Modifiers};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub enum Tab {
    Welcome(Box<ui::welcome::WelcomeState>),
    Repo(Box<RepoTab>),
}

impl Tab {
    pub fn title(&self) -> String {
        match self {
            Tab::Welcome(_) => "New Tab".into(),
            Tab::Repo(r) => r.name.clone(),
        }
    }

    /// Identity of the tab that survives reordering (used for ids and animations of the tab strip).
    pub fn key(&self) -> u64 {
        match self {
            Tab::Repo(r) => r.id,
            // welcome pages have no id: their heap address is stable while they live
            Tab::Welcome(w) => (&**w as *const ui::welcome::WelcomeState as usize as u64) | (1 << 63),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    pub created: Instant,
}

#[derive(Default)]
pub struct Toasts {
    pub items: Vec<Toast>,
}

impl Toasts {
    pub fn push(&mut self, kind: ToastKind, text: impl Into<String>) {
        let text = text.into();
        self.items.retain(|t| t.text != text);
        self.items.push(Toast { text, kind, created: Instant::now() });
        if self.items.len() > 6 {
            self.items.remove(0);
        }
    }
    pub fn info(&mut self, t: impl Into<String>) {
        self.push(ToastKind::Info, t)
    }
    pub fn success(&mut self, t: impl Into<String>) {
        self.push(ToastKind::Success, t)
    }
    pub fn error(&mut self, t: impl Into<String>) {
        self.push(ToastKind::Error, t)
    }
}

/// Deferred actions requested by the UI and executed after the frame.
pub enum Action {
    OpenRepo(String),
    NewTab,
    CloseTab(usize),
    ShowPrefs,
    ShowPalette,
    ShowWelcome(ui::welcome::WelcomePage),
    InitRepo { path: String, branch: String, gitignore: String, license: String, readme: bool },
    Clone { url: String, path: String, recurse: bool },
    OpenTerminal(String),
    OpenInExplorer(String),
    OpenUrl(String),
}

pub struct AuthPrompt {
    pub req: AuthRequest,
    pub user: String,
    pub pass: String,
    pub remember: bool,
}

pub struct FalconApp {
    pub settings: Settings,
    pub saved_settings: Settings,
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub jobs: Jobs,
    rx: Receiver<Msg>,
    pub toasts: Toasts,
    pub actions: Vec<Action>,
    pub auth: VecDeque<AuthPrompt>,
    pub palette: Option<ui::palette::PaletteState>,
    pub prefs: Option<ui::prefs::PrefsState>,
    pub global_busy: Vec<Busy>,
    pub applied_theme: Option<(ThemeChoice, f32)>,
    /// render options currently applied to the context
    pub applied_render: Option<crate::settings::RenderSettings>,
    /// GPU options the window was created with (changes need a restart)
    pub started_render: crate::settings::RenderSettings,
    first_frame_done: bool,
    /// window title last sent to the system
    window_title_sent: String,
    pub last_save_check: Instant,
    pub git_cli: bool,
    pub integ_cache: ui::integrations_ui::GlobalIntegrations,
    pub updater: ui::update_ui::Updater,
    /// GPU the window renders with (OpenGL renderer string)
    pub gpu_in_use: Option<String>,
}

impl FalconApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let settings = Settings::load();
        let ctx = cc.egui_ctx.clone();
        let (jobs, rx) = Jobs::new(ctx.clone());
        {
            let ctx = ctx.clone();
            git::remote::set_repaint_hook(move || ctx.request_repaint());
        }
        let font_warnings = theme::install_fonts(&ctx, &settings.render);
        ctx.set_visuals_of(egui::Theme::Dark, theme::visuals(&theme::palette(true)));
        ctx.set_visuals_of(egui::Theme::Light, theme::visuals(&theme::palette(false)));
        ctx.all_styles_mut(|s| {
            s.spacing.item_spacing = egui::vec2(6.0, 4.0);
            s.spacing.button_padding = egui::vec2(10.0, 4.0);
            s.spacing.interact_size.y = 24.0;
            s.interaction.selectable_labels = false;
        });
        theme::apply_render(&ctx, &settings.render);
        let applied_render = Some(settings.render.clone());

        let mut app = Self {
            saved_settings: settings.clone(),
            settings,
            tabs: Vec::new(),
            active: 0,
            jobs,
            rx,
            toasts: Toasts::default(),
            actions: Vec::new(),
            auth: VecDeque::new(),
            palette: None,
            prefs: None,
            global_busy: Vec::new(),
            applied_theme: None,
            started_render: applied_render.clone().unwrap_or_default(),
            gpu_in_use: cc.gl.as_deref().map(crate::gpu::current),
            applied_render,
            first_frame_done: false,
            window_title_sent: String::new(),
            last_save_check: Instant::now(),
            git_cli: git::cli::git_available(),
            integ_cache: Default::default(),
            updater: Default::default(),
        };
        // restore tabs; a path given on the command line opens too
        for w in font_warnings {
            app.toasts.error(w);
        }
        if let Some(w) = crate::settings::LOAD_WARNING.lock().take() {
            app.toasts.error(w);
        }
        if let Some(c) = crate::crash::take_pending() {
            app.toasts.error(format!("FalconGit closed unexpectedly last time: {c}. Details in {}", crate::crash::log_path().display()));
        }
        if crate::RENDER_RESET.load(std::sync::atomic::Ordering::Relaxed) {
            app.toasts.error("The last start failed with the chosen GPU options (graphics card / multisampling / hardware acceleration): they were reset to their defaults.");
        }
        let mut to_open: Vec<String> = app.settings.open_tabs.clone();
        if let Some(arg) = std::env::args().nth(1) {
            if let Ok(p) = git::repo::discover(&arg) {
                to_open.retain(|x| x != &p);
                to_open.push(p);
            }
        }
        let active = app.settings.active_tab;
        for p in to_open {
            if std::path::Path::new(&p).exists() {
                app.open_repo(&p, false);
            }
        }
        if app.tabs.is_empty() {
            app.tabs.push(Tab::Welcome(Box::default()));
        }
        app.active = active.min(app.tabs.len() - 1);
        if std::env::args().nth(1).is_some() {
            app.active = app.tabs.len() - 1;
        }
        app
    }

    pub fn palette(&self, ctx: &egui::Context) -> Palette {
        theme::palette(ctx.theme() == egui::Theme::Dark)
    }

    pub fn tab_mut(&mut self, id: u64) -> Option<&mut RepoTab> {
        self.tabs.iter_mut().find_map(|t| match t {
            Tab::Repo(r) if r.id == id => Some(r.as_mut()),
            _ => None,
        })
    }

    pub fn active_repo(&mut self) -> Option<&mut RepoTab> {
        match self.tabs.get_mut(self.active) {
            Some(Tab::Repo(r)) => Some(r.as_mut()),
            _ => None,
        }
    }

    pub fn open_repo(&mut self, path: &str, focus: bool) {
        let path = match git::repo::discover(path) {
            Ok(p) => p,
            Err(e) => {
                self.toasts.error(format!("Not a git repository: {path}\n{e}"));
                return;
            }
        };
        if let Some(i) = self.tabs.iter().position(|t| matches!(t, Tab::Repo(r) if r.path == path)) {
            if focus {
                self.active = i;
            }
            return;
        }
        let mut tab = RepoTab::new(&path);
        tab.refresh(&self.jobs, &self.settings, true);
        if self.settings.watch_filesystem {
            tab.watcher = make_watcher(&self.jobs, tab.id, &path);
        }
        self.settings.add_recent(&path);
        // replace the current welcome tab if any
        if focus {
            if let Some(Tab::Welcome(_)) = self.tabs.get(self.active) {
                self.tabs[self.active] = Tab::Repo(Box::new(tab));
                return;
            }
        }
        self.tabs.push(Tab::Repo(Box::new(tab)));
        if focus {
            self.active = self.tabs.len() - 1;
        }
    }

    pub fn finish_job(&mut self, tab: u64, job: u64) {
        self.global_busy.retain(|b| b.job != job);
        if let Some(t) = self.tab_mut(tab) {
            t.busy.retain(|b| b.job != job);
        }
    }

    pub fn handle_done(&mut self, tab_id: u64, label: &str, res: anyhow::Result<Done>) {
        let jobs = self.jobs.clone();
        let mut toast: Option<(crate::app::ToastKind, String)> = None;
        let settings = self.settings.clone();
        let Some(tab) = self.tab_mut(tab_id) else { return };
        match res {
            Ok(done) => {
                if label.starts_with("Fetch") || label == "Pull" {
                    tab.autofetch_failed = false;
                }
                if let Some(m) = &done.message {
                    tab.log(m.clone(), true);
                    toast = Some((if done.conflicts { ToastKind::Warning } else { ToastKind::Success }, m.clone()));
                }
                if let Some(u) = done.undo {
                    tab.undo.push(u);
                    tab.redo.clear();
                    if tab.undo.len() > 100 {
                        tab.undo.remove(0);
                    }
                }
                if done.select_wip || done.conflicts {
                    tab.selection = Selection::Wip;
                }
                if done.conflicts {
                    // GitKraken-like: jump straight into the conflict editor
                    tab.pending_merge_tool = Some((std::time::Instant::now(), None));
                }
                if let Some(oid) = done.select {
                    tab.selection = Selection::Commit(oid);
                    tab.graph_ui.scroll_to_row = Some(0);
                }
                match done.follow_up {
                    Some(FollowUp::OfferForcePush { remote, local, remote_branch }) => {
                        tab.dialog = Some(ui::dialogs::TabDialog::ForcePush { remote, local, remote_branch });
                    }
                    Some(FollowUp::PushAfterCommit { branch, upstream }) => match (branch, upstream) {
                        (Some(b), Some((remote, rb))) => tab.push_to(&jobs, &settings, remote, b, rb, false, false),
                        (Some(b), None) => match &tab.info {
                            // no upstream yet: same dialog as the Push button
                            Some(info) => tab.dialog = Some(ui::dialogs::TabDialog::push_upstream(&b, info)),
                            None => tab.log(format!("Not pushed: {b} has no upstream"), false),
                        },
                        (None, _) => {
                            let m = "Committed, but not pushed: no branch is checked out (detached HEAD)".to_string();
                            tab.log(m.clone(), false);
                            toast = Some((ToastKind::Warning, m));
                        }
                    },
                    None => {}
                }
            }
            Err(e) => {
                let msg = format!("{label} failed: {e:#}");
                tab.log(msg.clone(), false);
                if label == "Auto-fetch" {
                    // stay quiet; stop auto-fetching this repo until a manual fetch succeeds
                    tab.autofetch_failed = true;
                } else {
                    toast = Some((ToastKind::Error, msg));
                }
            }
        }
        tab.refresh(&jobs, &settings, false);
        if let Some((k, m)) = toast {
            self.toasts.push(k, m);
        }
    }

    fn pump_messages(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Apply(f) => f(self),
                Msg::Progress { tab, job, text } => {
                    if let Some(b) = self.global_busy.iter_mut().find(|b| b.job == job) {
                        b.progress = text.clone();
                    }
                    if let Some(t) = self.tab_mut(tab) {
                        if let Some(b) = t.busy.iter_mut().find(|b| b.job == job) {
                            b.progress = text;
                        }
                    }
                }
                Msg::FsEvent { tab, git_dir } => {
                    if let Some(t) = self.tab_mut(tab) {
                        let now = Instant::now();
                        if git_dir {
                            t.pending_full_refresh = Some(now + Duration::from_millis(250));
                        } else {
                            t.pending_status_refresh = Some(now + Duration::from_millis(400));
                        }
                    }
                }
            }
        }
        while let Ok(req) = git::remote::auth_requests().try_recv() {
            let user = match &req {
                AuthRequest::UserPass { username, .. } => username.clone().unwrap_or_default(),
                _ => String::new(),
            };
            self.auth.push_back(AuthPrompt { req, user, pass: String::new(), remember: true });
        }
    }

    fn timers(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let jobs = self.jobs.clone();
        let settings = self.settings.clone();
        let auto = settings.auto_fetch_minutes;
        let mut next_wake: Option<Duration> = None;
        for t in self.tabs.iter_mut() {
            let Tab::Repo(t) = t else { continue };
            if let Some(d) = t.pending_full_refresh {
                if now >= d {
                    t.pending_full_refresh = None;
                    t.pending_status_refresh = None;
                    t.refresh(&jobs, &settings, false);
                } else {
                    next_wake = Some(next_wake.map_or(d - now, |w| w.min(d - now)));
                }
            }
            if let Some(d) = t.pending_status_refresh {
                if now >= d {
                    t.pending_status_refresh = None;
                    t.refresh_status(&jobs);
                } else {
                    next_wake = Some(next_wake.map_or(d - now, |w| w.min(d - now)));
                }
            }
            if t.needs_diff_reload {
                t.load_diff(&settings, &jobs);
            }
            if auto > 0 && !t.is_busy() && !t.autofetch_failed && t.last_fetch.elapsed() >= Duration::from_secs(auto as u64 * 60) {
                t.fetch_all(&jobs, &settings, true);
            }
        }
        if let Some(w) = next_wake {
            ctx.request_repaint_after(w);
        }
        if auto > 0 {
            ctx.request_repaint_after(Duration::from_secs(30));
        }
        // toast expiry
        let had = self.toasts.items.len();
        self.toasts.items.retain(|t| {
            let ttl = if t.kind == ToastKind::Error { 12 } else { 5 };
            t.created.elapsed() < Duration::from_secs(ttl)
        });
        if !self.toasts.items.is_empty() || had != self.toasts.items.len() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        // persist settings when changed
        if self.last_save_check.elapsed() > Duration::from_secs(2) {
            self.last_save_check = Instant::now();
            self.sync_open_tabs();
            if self.settings != self.saved_settings {
                self.settings.save();
                self.saved_settings = self.settings.clone();
            }
        }
    }

    fn sync_open_tabs(&mut self) {
        let tabs: Vec<String> = self
            .tabs
            .iter()
            .filter_map(|t| match t {
                Tab::Repo(r) => Some(r.path.clone()),
                _ => None,
            })
            .collect();
        self.settings.open_tabs = tabs;
        // index among the saved (repository) tabs, which are the only ones restored
        let before = self.active.min(self.tabs.len());
        self.settings.active_tab = self.tabs[..before].iter().filter(|t| matches!(t, Tab::Repo(_))).count();
    }

    /// Moves the tab at `from` to position `to`, keeping the same tab active.
    pub fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to {
            return;
        }
        let t = self.tabs.remove(from);
        self.tabs.insert(to, t);
        self.active = if self.active == from {
            to
        } else if from < self.active && self.active <= to {
            self.active - 1
        } else if to <= self.active && self.active < from {
            self.active + 1
        } else {
            self.active
        };
    }

    /// Re-applies fonts / text / anti-aliasing options after they changed in the preferences.
    fn apply_render_settings(&mut self, ctx: &egui::Context) {
        if self.applied_render.as_ref() == Some(&self.settings.render) {
            return;
        }
        let r = self.settings.render.clone();
        let fonts_changed = self.applied_render.as_ref().is_none_or(|a| a.fonts_key() != r.fonts_key());
        if fonts_changed {
            for w in theme::install_fonts(ctx, &r) {
                self.toasts.error(w);
            }
        }
        theme::apply_render(ctx, &r);
        self.applied_render = Some(r);
        ctx.request_repaint();
    }

    fn apply_theme(&mut self, ctx: &egui::Context) {
        let want = (self.settings.theme, self.settings.zoom);
        if self.applied_theme != Some(want) {
            ctx.set_theme(match self.settings.theme {
                ThemeChoice::Dark => egui::ThemePreference::Dark,
                ThemeChoice::Light => egui::ThemePreference::Light,
                ThemeChoice::System => egui::ThemePreference::System,
            });
            ctx.set_zoom_factor(self.settings.zoom);
            self.applied_theme = Some(want);
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let cmd = Modifiers::COMMAND;
        let cs = Modifiers::COMMAND | Modifiers::SHIFT;
        let sc = |m: Modifiers, k: Key| KeyboardShortcut::new(m, k);
        let pressed = |s: KeyboardShortcut| ctx.input_mut(|i| i.consume_shortcut(&s));
        if pressed(sc(cmd, Key::P)) || pressed(sc(cs, Key::P)) {
            self.actions.push(Action::ShowPalette);
        }
        if pressed(sc(cmd, Key::T)) {
            self.actions.push(Action::NewTab);
        }
        if pressed(sc(cmd, Key::W)) {
            self.actions.push(Action::CloseTab(self.active));
        }
        if pressed(sc(Modifiers::CTRL, Key::Tab)) && !self.tabs.is_empty() {
            self.active = (self.active + 1) % self.tabs.len();
        }
        if pressed(sc(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab)) && !self.tabs.is_empty() {
            self.active = (self.active + self.tabs.len() - 1) % self.tabs.len();
        }
        // move the current tab left / right
        if pressed(sc(cmd | Modifiers::SHIFT, Key::PageUp)) && self.active > 0 {
            self.move_tab(self.active, self.active - 1);
        }
        if pressed(sc(cmd | Modifiers::SHIFT, Key::PageDown)) && self.active + 1 < self.tabs.len() {
            self.move_tab(self.active, self.active + 1);
        }
        if pressed(sc(cmd, Key::Comma)) {
            self.actions.push(Action::ShowPrefs);
        }
        if pressed(sc(cmd, Key::O)) {
            if let Some(p) = rfd::FileDialog::new().set_title("Open repository").pick_folder() {
                self.actions.push(Action::OpenRepo(p.to_string_lossy().to_string()));
            }
        }
        if pressed(sc(cmd, Key::Plus)) || pressed(sc(cmd, Key::Equals)) {
            self.settings.zoom = (self.settings.zoom + 0.1).min(3.0);
        }
        if pressed(sc(cmd, Key::Minus)) {
            self.settings.zoom = (self.settings.zoom - 0.1).max(0.5);
        }
        if pressed(sc(cmd, Key::Num0)) {
            self.settings.zoom = 1.0;
        }
        if pressed(sc(cmd, Key::J)) {
            self.settings.sidebar_open = !self.settings.sidebar_open;
        }
        if pressed(sc(cmd, Key::K)) {
            self.settings.detail_open = !self.settings.detail_open;
        }
        let typing = ctx.egui_wants_keyboard_input() || self.palette.is_some() || self.prefs.is_some() || !self.auth.is_empty();
        let jobs = self.jobs.clone();
        let settings = self.settings.clone();
        let Some(tab) = self.active_repo() else { return };
        if pressed(sc(Modifiers::NONE, Key::F5)) {
            tab.refresh(&jobs, &settings, true);
        }
        if pressed(sc(cmd, Key::F)) {
            tab.graph_ui.search_open = true;
            tab.graph_ui.search_focus = true;
            tab.view = crate::tab::CenterView::Graph;
        }
        if pressed(sc(cs, Key::F)) {
            tab.fetch_all(&jobs, &settings, false);
        }
        if pressed(sc(cs, Key::L)) {
            let m = tab.pull_mode;
            tab.pull(&jobs, &settings, m);
        }
        if pressed(sc(cs, Key::K)) {
            tab.push(&jobs, &settings, false);
        }
        if pressed(sc(cmd, Key::B)) {
            if let Some(oid) = tab.head_oid() {
                tab.dialog = Some(ui::dialogs::TabDialog::CreateBranch { at: oid, name: String::new(), checkout: true });
            }
        }
        if pressed(sc(cs, Key::S)) {
            tab.stage_all(&jobs);
        }
        if pressed(sc(cs, Key::U)) {
            tab.unstage_all(&jobs);
        }
        if pressed(sc(cmd, Key::Backtick)) {
            tab.show_terminal = !tab.show_terminal;
        }
        if pressed(sc(cs, Key::M)) {
            tab.selection = Selection::Wip;
            ctx.memory_mut(|m| m.request_focus(egui::Id::unique("commit_summary")));
        }
        if !typing {
            if pressed(sc(cmd, Key::Z)) {
                tab.undo(&jobs);
            }
            if pressed(sc(cmd, Key::Y)) || pressed(sc(cs, Key::Z)) {
                tab.redo(&jobs);
            }
            if !tab.view.is_graph() && tab.dialog.is_none() && pressed(sc(Modifiers::NONE, Key::Escape)) {
                match &mut tab.view {
                    // first Esc clears the selected lines of a diff, the next one closes it
                    crate::tab::CenterView::Diff(d) if !d.selected.is_empty() => d.selected.clear(),
                    crate::tab::CenterView::Diff(_) => tab.close_diff(),
                    _ => tab.view = crate::tab::CenterView::Graph,
                }
            }
        }
    }

    fn run_actions(&mut self, ctx: &egui::Context) {
        let actions = std::mem::take(&mut self.actions);
        for a in actions {
            match a {
                Action::OpenRepo(p) => self.open_repo(&p, true),
                Action::NewTab => {
                    self.tabs.push(Tab::Welcome(Box::default()));
                    self.active = self.tabs.len() - 1;
                }
                Action::CloseTab(i) => {
                    if i < self.tabs.len() {
                        self.tabs.remove(i);
                        if self.tabs.is_empty() {
                            self.tabs.push(Tab::Welcome(Box::default()));
                        }
                        if self.active >= self.tabs.len() || self.active > i {
                            self.active = self.active.saturating_sub(1).min(self.tabs.len() - 1);
                        }
                    }
                }
                Action::ShowPrefs => self.prefs = Some(ui::prefs::PrefsState::default()),
                Action::ShowPalette => self.palette = Some(ui::palette::PaletteState::new()),
                Action::ShowWelcome(page) => {
                    let mut w = ui::welcome::WelcomeState::default();
                    w.page = page;
                    self.tabs.push(Tab::Welcome(Box::new(w)));
                    self.active = self.tabs.len() - 1;
                }
                Action::InitRepo { path, branch, gitignore, license, readme } => {
                    let job = self.jobs.spawn(0, move |jc| {
                        let res = git::ops::init_repo(&path, &branch, Some(&gitignore), Some(&license), readme);
                        let job = jc.job;
                        Box::new(move |app: &mut FalconApp| {
                            app.finish_job(0, job);
                            match res {
                                Ok(()) => {
                                    app.toasts.success(format!("Initialized repository in {path}"));
                                    app.open_repo(&path, true);
                                }
                                Err(e) => app.toasts.error(format!("Init failed: {e:#}")),
                            }
                        })
                    });
                    self.global_busy.push(Busy { job, label: "Initializing repository".into(), progress: String::new(), started: Instant::now() });
                }
                Action::Clone { url, path, recurse } => {
                    let net = self.settings.net_config();
                    let job = self.jobs.spawn(0, move |jc| {
                        let p = |s: String| jc.progress(s);
                        let res = git::remote::clone(&url, &path, &net, recurse, &p);
                        let job = jc.job;
                        Box::new(move |app: &mut FalconApp| {
                            app.finish_job(0, job);
                            match res {
                                Ok(()) => {
                                    app.toasts.success(format!("Cloned into {path}"));
                                    app.open_repo(&path, true);
                                }
                                Err(e) => app.toasts.error(format!("Clone failed: {e:#}")),
                            }
                        })
                    });
                    self.global_busy.push(Busy { job, label: "Cloning".into(), progress: String::new(), started: Instant::now() });
                }
                Action::OpenTerminal(dir) => {
                    if let Err(e) = git::cli::open_terminal(&dir, &self.settings.terminal_command) {
                        self.toasts.error(format!("Cannot open terminal: {e}"));
                    }
                }
                Action::OpenInExplorer(path) => {
                    if let Err(e) = open::that_detached(&path) {
                        self.toasts.error(format!("Cannot open {path}: {e}"));
                    }
                }
                Action::OpenUrl(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
            }
        }
    }

    fn window_title(&self) -> String {
        match self.tabs.get(self.active) {
            Some(Tab::Repo(r)) => {
                let b = r.head_branch().unwrap_or("detached");
                format!("{} — {} — FalconGit", r.name, b)
            }
            _ => "FalconGit".into(),
        }
    }

    fn auth_dialog(&mut self, ctx: &egui::Context) {
        let Some(p) = self.auth.front_mut() else { return };
        let mut close: Option<bool> = None; // Some(true) = submit
        let title = match &p.req {
            AuthRequest::UserPass { .. } => "Authentication required",
            AuthRequest::Passphrase { .. } => "SSH key passphrase",
            AuthRequest::HostKey { .. } => "Unknown SSH host",
        };
        egui::Modal::new(egui::Id::unique("auth_modal")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.heading(title);
            ui.add_space(6.0);
            match &p.req {
                AuthRequest::UserPass { url, .. } => {
                    ui.label(format!("Credentials for {url}"));
                    ui.add_space(4.0);
                    egui::Grid::new("auth_grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                        ui.label("Username");
                        ui.add(egui::TextEdit::singleline(&mut p.user).desired_width(260.0));
                        ui.end_row();
                        ui.label("Password / token");
                        let r = ui.add(egui::TextEdit::singleline(&mut p.pass).password(true).desired_width(260.0));
                        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            close = Some(true);
                        }
                        ui.end_row();
                    });
                    ui.checkbox(&mut p.remember, "Remember these credentials");
                }
                AuthRequest::Passphrase { key_path, .. } => {
                    ui.label(format!("Enter the passphrase for {key_path}"));
                    let r = ui.add(egui::TextEdit::singleline(&mut p.pass).password(true).desired_width(380.0));
                    r.request_focus();
                    if ui.input(|i| i.key_pressed(Key::Enter)) {
                        close = Some(true);
                    }
                }
                AuthRequest::HostKey { host, fingerprint, .. } => {
                    ui.label(format!("The authenticity of host '{host}' can't be established."));
                    ui.monospace(fingerprint);
                    ui.label("Do you want to trust this host and add it to ~/.ssh/known_hosts?");
                }
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let ok_label = if matches!(p.req, AuthRequest::HostKey { .. }) { "Trust host" } else { "OK" };
                if ui.button(ok_label).clicked() {
                    close = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    close = Some(false);
                }
            });
        });
        if let Some(ok) = close {
            let p = self.auth.pop_front().unwrap();
            match p.req {
                AuthRequest::UserPass { url, reply, .. } => {
                    if ok {
                        if p.remember {
                            let host = git::remote::url_host(&url);
                            self.settings.saved_credentials.retain(|c| c.host != host);
                            self.settings.saved_credentials.push(SavedCredential { host, username: p.user.clone(), password: p.pass.clone() });
                        }
                        let _ = reply.send(Some((p.user, p.pass, p.remember)));
                    } else {
                        let _ = reply.send(None);
                    }
                }
                AuthRequest::Passphrase { reply, .. } => {
                    let _ = reply.send(if ok { Some(p.pass) } else { None });
                }
                AuthRequest::HostKey { reply, .. } => {
                    let _ = reply.send(ok);
                }
            }
        }
    }
}

fn make_watcher(jobs: &Jobs, tab: u64, path: &str) -> Option<notify::RecommendedWatcher> {
    use notify::{RecursiveMode, Watcher};
    let tx = jobs.sender();
    let ctx = jobs.ctx().clone();
    // files ignored by git (build output, dependencies...) never matter: a build writing
    // thousands of them must not refresh the status nor redraw the window
    let repo = parking_lot::Mutex::new(git::repo::open(path).ok());
    let root = std::path::PathBuf::from(path);
    // a request covers the events that follow it closely: the refresh it schedules (400 ms
    // later for files, 250 ms for the .git folder) reads the repository after them
    const BURST: [Duration; 2] = [Duration::from_millis(250), Duration::from_millis(120)];
    let last_sent: parking_lot::Mutex<[Option<Instant>; 2]> = parking_lot::Mutex::new([None; 2]);
    let mut w = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        let Ok(ev) = res else { return };
        if matches!(ev.kind, notify::EventKind::Access(_)) {
            return;
        }
        let mut git_dir = false;
        let mut relevant = false;
        for p in &ev.paths {
            let s = p.to_string_lossy().replace('\\', "/");
            if let Some(idx) = s.find("/.git/") {
                let rest = &s[idx + 6..];
                if rest.starts_with("objects") || rest.starts_with("logs") || rest.ends_with(".lock") || rest.starts_with("lfs") {
                    continue;
                }
                if rest == "index" {
                    relevant = true;
                } else {
                    git_dir = true;
                    relevant = true;
                }
            } else if s.ends_with("/.git") || repo.lock().as_ref().is_some_and(|r| git::status::is_untracked_ignored(r, &root, p)) {
                continue;
            } else {
                relevant = true;
            }
        }
        if relevant {
            let now = Instant::now();
            let mut last = last_sent.lock();
            let slot = &mut last[git_dir as usize];
            if slot.is_some_and(|t| now.duration_since(t) < BURST[git_dir as usize]) {
                return;
            }
            *slot = Some(now);
            drop(last);
            let _ = tx.send(Msg::FsEvent { tab, git_dir });
            ctx.request_repaint();
        }
    })
    .ok()?;
    w.watch(std::path::Path::new(path), RecursiveMode::Recursive).ok()?;
    Some(w)
}

impl eframe::App for FalconApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // FALCONGIT_DEBUG_REPAINT=1: prints why each frame was drawn (idle CPU diagnosis)
        if std::env::var_os("FALCONGIT_DEBUG_REPAINT").is_some() {
            eprintln!("frame {}: {:?}", ctx.cumulative_frame_nr(), ctx.repaint_causes());
        }
        self.pump_messages();
        self.apply_theme(ctx);
        self.apply_render_settings(ctx);
        crate::native_text::sync_theme(ctx);
        self.timers(ctx);
        ui::update_ui::tick(self, ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.first_frame_done {
            // the GPU options worked: forget the start-up probe
            self.first_frame_done = true;
            let _ = std::fs::remove_file(crate::render_probe_path());
        }
        ui::shell::edge_resize(&ctx);
        crate::avatars::set_enabled(self.settings.gravatar);
        self.shortcuts(&ctx);
        // only when it changes: every viewport command asks for another frame
        let title = self.window_title();
        if self.window_title_sent != title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title_sent = title;
        }
        let pal = self.palette(&ctx);
        ui::shell::show(self, ui, &pal);
        self.auth_dialog(&ctx);
        ui::palette::show(self, &ctx, &pal);
        ui::prefs::show(self, &ctx, &pal);
        ui::update_ui::dialog(self, &ctx, &pal);
        ui::update_ui::card(self, &ctx, &pal);
        ui::widgets::show_toasts(&mut self.toasts, &ctx, &pal, self.updater.card_h);
        self.run_actions(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // temporary copies of compared videos
        crate::media::clean_temp();
        self.sync_open_tabs();
        self.settings.save();
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }
}
