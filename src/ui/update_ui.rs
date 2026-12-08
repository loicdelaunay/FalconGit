//! Auto-update UI: periodic check, "update available" button, install dialog.

use super::widgets::icon;
use crate::app::{Action, FalconApp};
use crate::theme::Palette;
use crate::updater::{self, Fetched, Progress, Release};
use egui::{Align2, Color32, RichText, Ui, Vec2};
use std::time::{Duration, Instant};

/// Interval between automatic checks (requests carry an ETag: an unchanged answer
/// does not count against the GitHub rate limit).
const CHECK_EVERY: Duration = Duration::from_secs(3600);
const FIRST_CHECK_AFTER: Duration = Duration::from_secs(4);
/// Coming back to the window checks again if the last check is at least this old.
const FOCUS_MIN_GAP: Duration = Duration::from_secs(10 * 60);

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
    /// a check is running
    checking: bool,
    /// ETag and release of the last answer, for conditional requests
    etag: Option<String>,
    cached: Option<Release>,
    /// consecutive failed checks: retry sooner, then back off
    failures: u32,
    was_focused: bool,
    /// version whose notification card was closed with "Later" (this session)
    dismissed: Option<String>,
    /// height of the notification card: the toasts are stacked above it
    pub card_h: f32,
}

impl Default for Updater {
    fn default() -> Self {
        Self {
            state: UpdateState::Idle,
            started: Instant::now(),
            last_check: None,
            dialog_open: false,
            checking: false,
            etag: None,
            cached: None,
            failures: 0,
            was_focused: true,
            dismissed: None,
            card_h: 0.0,
        }
    }
}

/// Delay before retrying after `failures` failed checks: 5 min, 10, 20, 40, then hourly.
fn retry_delay(failures: u32) -> Duration {
    Duration::from_secs((300u64 << failures.saturating_sub(1).min(4)).min(3600))
}

/// Called every frame: schedules automatic checks (at start-up, every hour, and when the
/// window gets the focus back) and wakes the app up when the next one is due.
pub fn tick(app: &mut FalconApp, ctx: &egui::Context) {
    let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
    let regained = focused && !app.updater.was_focused;
    app.updater.was_focused = focused;
    if !app.settings.check_updates || app.updater.checking || matches!(app.updater.state, UpdateState::Downloading(..)) {
        return;
    }
    let wait = match app.updater.last_check {
        None => FIRST_CHECK_AFTER.saturating_sub(app.updater.started.elapsed()),
        Some(t) if regained && t.elapsed() >= FOCUS_MIN_GAP => Duration::ZERO,
        Some(t) => {
            let every = if app.updater.failures > 0 { retry_delay(app.updater.failures) } else { CHECK_EVERY };
            every.saturating_sub(t.elapsed())
        }
    };
    if wait.is_zero() {
        start_check(app, false);
    } else {
        ctx.request_repaint_after(wait);
    }
}

pub fn start_check(app: &mut FalconApp, manual: bool) {
    app.updater.last_check = Some(Instant::now());
    app.updater.checking = true;
    if manual || !matches!(app.updater.state, UpdateState::Available(..)) {
        app.updater.state = UpdateState::Checking;
    }
    let token = app.settings.update_token();
    let etag = app.updater.cached.as_ref().and(app.updater.etag.clone());
    app.jobs.spawn(0, move |_| {
        let res = updater::fetch_latest(token.as_deref(), etag.as_deref());
        Box::new(move |app: &mut FalconApp| {
            app.updater.checking = false;
            if matches!(app.updater.state, UpdateState::Downloading(..)) {
                return;
            }
            let latest = match res {
                Ok(Fetched::NotModified) => Ok(app.updater.cached.clone()),
                Ok(Fetched::Release(r, etag)) => {
                    app.updater.etag = etag;
                    app.updater.cached = Some((*r).clone());
                    Ok(Some(*r))
                }
                Err(e) => Err(e),
            };
            match latest {
                Ok(latest) => {
                    app.updater.failures = 0;
                    match latest.filter(|r| updater::is_newer(&r.version, updater::current_version())) {
                        Some(r) => {
                            let skipped = !manual && app.settings.skipped_version == r.version;
                            if manual {
                                app.updater.dialog_open = true;
                            }
                            app.updater.state = if skipped { UpdateState::UpToDate } else { UpdateState::Available(r) };
                        }
                        None => {
                            if manual {
                                app.toasts.success(format!("FalconGit {} is up to date", updater::current_version()));
                            }
                            app.updater.state = UpdateState::UpToDate;
                        }
                    }
                }
                Err(e) => {
                    app.updater.failures += 1;
                    if manual {
                        app.toasts.error(format!("Update check failed: {e}"));
                        app.updater.state = UpdateState::Error(e.to_string());
                    } else if !matches!(app.updater.state, UpdateState::Available(..)) {
                        // keep a version already found; otherwise show the error in Preferences
                        app.updater.state = UpdateState::Error(e.to_string());
                    }
                }
            }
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

/// Width taken by [`tab_strip_button`] (0 when hidden).
pub fn tab_strip_button_width(app: &FalconApp) -> f32 {
    if matches!(app.updater.state, UpdateState::Available(..) | UpdateState::Downloading(..)) {
        120.0
    } else {
        0.0
    }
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

/// Card shown in the bottom-right corner while a new version is available.
pub fn card(app: &mut FalconApp, ctx: &egui::Context, pal: &Palette) {
    app.updater.card_h = 0.0;
    let UpdateState::Available(r) = &app.updater.state else { return };
    if app.updater.dialog_open || app.updater.dismissed.as_deref() == Some(r.version.as_str()) {
        return;
    }
    let r = r.clone();
    let (mut install, mut notes, mut later) = (false, false, false);
    let shown = egui::Area::new(egui::Id::unique("update_card"))
        .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-16.0, -36.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(pal.panel_alt)
                .stroke(egui::Stroke::new(1.0, pal.accent))
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::same(12))
                .shadow(egui::Shadow { offset: [0, 3], blur: 12, spread: 0, color: Color32::from_black_alpha(90) })
                .show(ui, |ui| {
                    ui.set_width(360.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(icon::PULL).color(pal.accent).size(20.0));
                        ui.vertical(|ui| {
                            ui.label(RichText::new(format!("FalconGit {} is available", r.version)).strong().size(14.0));
                            let when = if r.published.is_empty() { String::new() } else { format!(" · released {}", r.published) };
                            ui.label(RichText::new(format!("You are using {}{when}", updater::current_version())).color(pal.text_weak).size(11.5));
                        });
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let btn = egui::Button::new(RichText::new("Install and restart").strong().color(Color32::WHITE)).fill(pal.accent);
                        if ui.add_enabled(r.asset.is_some(), btn).on_disabled_hover_text("No build for this platform in this release").clicked() {
                            install = true;
                        }
                        if ui.button("What's new").clicked() {
                            notes = true;
                        }
                        if ui.button("Later").on_hover_text("Hide until the next start; the Update button stays in the tab bar").clicked() {
                            later = true;
                        }
                    });
                });
        });
    app.updater.card_h = shown.response.rect.height() + 8.0;
    if install {
        start_install(app, r);
        app.updater.dialog_open = true;
    } else if notes {
        app.updater.dialog_open = true;
    } else if later {
        app.updater.dismissed = Some(r.version);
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
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    if r.notes.trim().is_empty() {
                        ui.label(RichText::new("No release notes.").color(pal.text_weak));
                    } else {
                        release_notes(ui, &r.notes, pal);
                    }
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
        if let UpdateState::Available(r) = &app.updater.state {
            app.updater.dismissed = Some(r.version.clone());
        }
    }
}

/// Section of Preferences > About.
pub fn prefs_section(app: &mut FalconApp, ui: &mut Ui, pal: &Palette) {
    ui.add_space(12.0);
    ui.separator();
    ui.label(RichText::new("Updates").strong());
    ui.checkbox(&mut app.settings.check_updates, "Check for updates automatically (at start-up, every hour and when FalconGit gets the focus back)");
    ui.horizontal(|ui| {
        let checking = app.updater.checking;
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

/// Renders the release notes (the small Markdown subset the CI writes: headings,
/// nested bullets, **bold**, links).
fn release_notes(ui: &mut Ui, notes: &str, pal: &Palette) {
    ui.spacing_mut().item_spacing.y = 2.0;
    // join wrapped continuation lines to their bullet
    let mut items: Vec<(usize, bool, String)> = Vec::new(); // (indent, bullet, text)
    for raw in notes.lines() {
        let indent = raw.len() - raw.trim_start().len();
        let line = raw.trim();
        if line.is_empty() {
            items.push((0, false, String::new()));
            continue;
        }
        if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            items.push((indent, true, rest.to_string()));
        } else if line.starts_with('#') {
            items.push((0, false, line.to_string()));
        } else if let Some(last) = items.last_mut().filter(|l| l.1 && indent > l.0) {
            last.2.push(' ');
            last.2.push_str(line);
        } else {
            items.push((indent, false, line.to_string()));
        }
    }
    for (indent, bullet, text) in items {
        if text.is_empty() {
            ui.add_space(4.0);
            continue;
        }
        if let Some(h) = text.strip_prefix('#') {
            ui.add_space(4.0);
            ui.label(RichText::new(h.trim_start_matches('#').trim()).strong().size(14.0));
            continue;
        }
        let bold = text.contains("**");
        let plain = text.replace("**", "");
        let style = |t: RichText| if bold && bullet && indent == 0 { t.strong() } else if indent > 0 { t.color(pal.text_weak) } else { t };
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if bullet {
                ui.add_space(4.0 + indent as f32 * 6.0);
                ui.label(RichText::new(if indent == 0 { "•" } else { "◦" }).color(pal.accent));
            }
            // the text wraps in its own column (hanging indent); links stay clickable
            ui.vertical(|ui| {
                if plain.contains("https://") {
                    ui.horizontal_wrapped(|ui| {
                        for word in plain.split(' ') {
                            if word.starts_with("https://") {
                                ui.hyperlink(word);
                            } else {
                                ui.label(style(RichText::new(word)));
                            }
                        }
                    });
                } else {
                    ui.add(egui::Label::new(style(RichText::new(plain.as_str()))).wrap());
                }
            });
        });
    }
}
