//! Auto-update UI: periodic check, "update available" button, install dialog.

use super::widgets::icon;
use crate::app::{Action, FalconApp};
use crate::theme::Palette;
use crate::updater::{self, Progress, Release};
use egui::{Color32, RichText, Ui};
use std::time::{Duration, Instant};

const CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);
const FIRST_CHECK_AFTER: Duration = Duration::from_secs(4);

#[derive(Default)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Downloading(Release, Progress),
    Error(String),
}

pub struct Updater {
    pub state: UpdateState,
    pub started: Instant,
    pub last_check: Option<Instant>,
    pub dialog_open: bool,
}

impl Default for Updater {
    fn default() -> Self {
        Self { state: UpdateState::Idle, started: Instant::now(), last_check: None, dialog_open: false }
    }
}

/// Called every frame: schedules automatic checks.
pub fn tick(app: &mut FalconApp, ctx: &egui::Context) {
    if !app.settings.check_updates || matches!(app.updater.state, UpdateState::Checking | UpdateState::Downloading(..)) {
        return;
    }
    let due = match app.updater.last_check {
        None => app.updater.started.elapsed() >= FIRST_CHECK_AFTER,
        Some(t) => t.elapsed() >= CHECK_EVERY,
    };
    if due {
        start_check(app, false);
    } else if app.updater.last_check.is_none() {
        ctx.request_repaint_after(FIRST_CHECK_AFTER);
    }
}

pub fn start_check(app: &mut FalconApp, manual: bool) {
    app.updater.last_check = Some(Instant::now());
    app.updater.state = UpdateState::Checking;
    let token = app.settings.update_token();
    app.jobs.spawn(0, move |_| {
        let res = updater::check(token.as_deref());
        Box::new(move |app: &mut FalconApp| {
            app.updater.state = match res {
                Ok(Some(r)) => {
                    let skipped = !manual && app.settings.skipped_version == r.version;
                    if manual {
                        app.updater.dialog_open = true;
                    } else if !skipped {
                        app.toasts.info(format!("FalconGit {} is available", r.version));
                    }
                    if skipped {
                        UpdateState::UpToDate
                    } else {
                        UpdateState::Available(r)
                    }
                }
                Ok(None) => {
                    if manual {
                        app.toasts.success(format!("FalconGit {} is up to date", updater::current_version()));
                    }
                    UpdateState::UpToDate
                }
                Err(e) => {
                    if manual {
                        app.toasts.error(format!("Update check failed: {e}"));
                    }
                    UpdateState::Error(e.to_string())
                }
            };
        })
    });
}

fn start_install(app: &mut FalconApp, release: Release) {
    let progress = Progress::default();
    app.updater.state = UpdateState::Downloading(release.clone(), progress.clone());
    let token = app.settings.update_token();
    app.settings.save();
    let ctx = app.jobs.ctx().clone();
    app.jobs.spawn(0, move |_| {
        // keep the progress bar moving while downloading
        let running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let ticker = {
            let ctx = ctx.clone();
            let running = running.clone();
            std::thread::spawn(move || {
                while running.load(std::sync::atomic::Ordering::Relaxed) {
                    ctx.request_repaint();
                    std::thread::sleep(Duration::from_millis(150));
                }
            })
        };
        let res = updater::install(&release, token.as_deref(), &progress);
        running.store(false, std::sync::atomic::Ordering::Relaxed);
        let _ = ticker.join();
        Box::new(move |app: &mut FalconApp| match res {
            Ok(exe) => match updater::relaunch(&exe) {
                Ok(()) => {
                    app.settings.save();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Err(e) => {
                    app.updater.state = UpdateState::Error(format!("Installed, but could not restart: {e}. Please restart FalconGit."));
                }
            },
            Err(e) => {
                app.toasts.error(format!("Update failed: {e:#}"));
                app.updater.state = UpdateState::Error(format!("{e:#}"));
                app.updater.dialog_open = true;
            }
        })
    });
}

/// Small "Update" button shown in the tab strip when a new version is available.
pub fn tab_strip_button(app: &mut FalconApp, ui: &mut Ui, pal: &Palette) {
    let label = match &app.updater.state {
        UpdateState::Available(r) => format!("{} Update {}", icon::PULL, r.version),
        UpdateState::Downloading(_, p) => format!("{} {:.0}%", icon::PULL, p.fraction() * 100.0),
        _ => return,
    };
    let btn = egui::Button::new(RichText::new(label).size(12.0).color(Color32::WHITE)).fill(pal.accent).corner_radius(10);
    if ui.add(btn).on_hover_text("A new version of FalconGit is available").clicked() {
        app.updater.dialog_open = true;
    }
}

/// Modal with the release notes and the install action.
pub fn dialog(app: &mut FalconApp, ctx: &egui::Context, pal: &Palette) {
    if !app.updater.dialog_open {
        return;
    }
    let mut close = false;
    let mut install: Option<Release> = None;
    let mut skip: Option<String> = None;
    let mut retry = false;
    let modal = egui::Modal::new(egui::Id::unique("update_dialog")).show(ctx, |ui| {
        ui.set_width(520.0);
        match &app.updater.state {
            UpdateState::Available(r) => {
                ui.heading(format!("FalconGit {} is available", r.version));
                ui.label(RichText::new(format!("You are using {} — released {}", updater::current_version(), r.published)).color(pal.text_weak));
                ui.add_space(8.0);
                egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    let notes = if r.notes.trim().is_empty() { "No release notes." } else { r.notes.as_str() };
                    ui.add(egui::Label::new(notes).wrap());
                });
                ui.add_space(10.0);
                if let Some(a) = &r.asset {
                    ui.label(RichText::new(format!("{} — {:.1} MiB{}", a.name, a.size as f64 / 1_048_576.0, if a.sha256.is_some() { ", SHA-256 verified" } else { "" })).color(pal.text_weak).size(11.5));
                } else {
                    ui.label(RichText::new(format!("{} No build for this platform in this release.", icon::WARN)).color(pal.warn));
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(r.asset.is_some(), egui::Button::new(RichText::new("Install and restart").strong().color(Color32::WHITE)).fill(pal.accent))
                        .clicked()
                    {
                        install = Some(r.clone());
                    }
                    if ui.button("Later").clicked() {
                        close = true;
                    }
                    if ui.button("Skip this version").clicked() {
                        skip = Some(r.version.clone());
                    }
                    if !r.page.is_empty() && ui.button(format!("{} Release page", icon::OPEN)).clicked() {
                        app.actions.push(Action::OpenUrl(r.page.clone()));
                    }
                });
            }
            UpdateState::Downloading(r, p) => {
                ui.heading(format!("Installing FalconGit {}", r.version));
                ui.add_space(6.0);
                let done = p.done.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1_048_576.0;
                let total = p.total.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1_048_576.0;
                ui.add(egui::ProgressBar::new(p.fraction()).show_percentage().animate(true));
                ui.label(RichText::new(format!("{done:.1} / {total:.1} MiB — FalconGit restarts automatically when done")).color(pal.text_weak));
            }
            UpdateState::Error(e) => {
                ui.heading("Update");
                ui.add(egui::Label::new(RichText::new(e).color(pal.error)).wrap());
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Retry").clicked() {
                        retry = true;
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            }
            UpdateState::Checking => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Checking for updates…");
                });
            }
            _ => {
                ui.heading("FalconGit is up to date");
                ui.label(format!("Version {}", updater::current_version()));
                if ui.button("Close").clicked() {
                    close = true;
                }
            }
        }
    });
    let downloading = matches!(app.updater.state, UpdateState::Downloading(..));
    if modal.should_close() && !downloading {
        close = true;
    }
    if let Some(r) = install {
        start_install(app, r);
    } else if let Some(v) = skip {
        app.settings.skipped_version = v;
        app.updater.state = UpdateState::UpToDate;
        close = true;
    } else if retry {
        start_check(app, true);
    }
    if close {
        app.updater.dialog_open = false;
    }
}

/// Section of Preferences > About.
pub fn prefs_section(app: &mut FalconApp, ui: &mut Ui, pal: &Palette) {
    ui.add_space(12.0);
    ui.separator();
    ui.label(RichText::new("Updates").strong());
    ui.checkbox(&mut app.settings.check_updates, "Check for updates automatically (at startup and every 6 hours)");
    ui.horizontal(|ui| {
        let checking = matches!(app.updater.state, UpdateState::Checking);
        if ui.add_enabled(!checking && !matches!(app.updater.state, UpdateState::Downloading(..)), egui::Button::new("Check for updates now")).clicked() {
            start_check(app, true);
        }
        match &app.updater.state {
            UpdateState::Checking => {
                ui.spinner();
            }
            UpdateState::UpToDate => {
                ui.label(RichText::new(format!("{} Up to date", icon::CHECK)).color(pal.success));
            }
            UpdateState::Available(r) => {
                let v = r.version.clone();
                if ui.link(format!("Version {v} available — install")).clicked() {
                    app.updater.dialog_open = true;
                }
            }
            UpdateState::Error(e) => {
                ui.label(RichText::new(e).color(pal.error).size(11.5));
            }
            _ => {}
        }
    });
    ui.label(RichText::new(format!("Releases are read from github.com/{}.", updater::repo_slug())).color(pal.text_weak).size(11.5));
    ui.horizontal(|ui| {
        ui.label("GitHub token for updates");
        ui.add(egui::TextEdit::singleline(&mut app.settings.update_token).password(true).hint_text("only for a private repository (repo scope)").desired_width(280.0));
    });
    let source = if !app.settings.update_token.trim().is_empty() {
        "the token above"
    } else if app.settings.update_token().is_some() {
        "your connected GitHub account"
    } else {
        "no token (public repository only)"
    };
    ui.label(RichText::new(format!("Authentication used: {source}")).color(pal.text_weak).size(11.0));
    if !app.settings.skipped_version.is_empty() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Skipped version: {}", app.settings.skipped_version)).color(pal.text_weak).size(11.0));
            if ui.small_button("Reset").clicked() {
                app.settings.skipped_version.clear();
            }
        });
    }
}
