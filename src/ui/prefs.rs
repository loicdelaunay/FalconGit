//! Preferences window.

use crate::app::FalconApp;
use crate::settings::{DateStyle, DiffMode, Profile, ThemeChoice};
use crate::theme::Palette;
use egui::{RichText, Ui};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    General,
    Profiles,
    Ssh,
    Git,
    Integrations,
    Ui,
    Editor,
    Shortcuts,
    Mcp,
    About,
}

#[derive(Default)]
pub struct PrefsState {
    pub page: Page,
    pub ssh_pubkey: Option<String>,
    pub keygen_email: String,
    pub integ: super::integrations_ui::PrefsInteg,
}

pub fn show(app: &mut FalconApp, ctx: &egui::Context, pal: &Palette) {
    let Some(mut st) = app.prefs.take() else { return };
    let mut open = true;
    egui::Window::new("Preferences")
        .open(&mut open)
        .default_size([820.0, 560.0])
        .min_size([600.0, 400.0])
        .collapsible(false)
        .resizable(true)
        .show(ctx, |ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(150.0);
                    for (p, label) in [
                        (Page::General, "General"),
                        (Page::Profiles, "Profiles"),
                        (Page::Ssh, "SSH"),
                        (Page::Git, "Git & Signing"),
                        (Page::Integrations, "Integrations"),
                        (Page::Ui, "UI Customization"),
                        (Page::Editor, "Editor & Tools"),
                        (Page::Shortcuts, "Keyboard shortcuts"),
                        (Page::Mcp, "MCP server"),
                        (Page::About, "About"),
                    ] {
                        if ui.add_sized([150.0, 26.0], egui::Button::selectable(st.page == p, label)).clicked() {
                            st.page = p;
                        }
                    }
                });
                ui.separator();
                ui.vertical(|ui| {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match st.page {
                        Page::General => general(app, ui),
                        Page::Profiles => profiles(app, ui, pal),
                        Page::Ssh => ssh(app, ui, &mut st, pal),
                        Page::Git => git_page(app, ui, pal),
                        Page::Integrations => super::integrations_ui::prefs_page(app, ui, &mut st.integ, pal),
                        Page::Ui => ui_page(app, ui),
                        Page::Editor => editor(app, ui, pal),
                        Page::Shortcuts => shortcuts(ui, pal),
                        Page::Mcp => mcp_page(app, ui, pal),
                        Page::About => {
                            about(ui, pal, app.git_cli);
                            super::update_ui::prefs_section(app, ui, pal);
                        }
                    });
                });
            });
        });
    if open {
        app.prefs = Some(st);
    }
}

fn mcp_page(app: &mut FalconApp, ui: &mut Ui, pal: &Palette) {
    let s = &mut app.settings;
    ui.heading("MCP server");
    ui.label(
        RichText::new(
            "FalconGit can be connected to any MCP client (Claude Desktop, Claude Code, Cursor, VS Code…). \
             The client can then read your repositories (status, history, diffs, blame, conflicts), diagnose problems \
             and run git actions with FalconGit's engine and credentials — including resolving merge / rebase conflicts.",
        )
        .color(pal.text_weak),
    );
    ui.add_space(8.0);
    ui.label(RichText::new("Permissions").strong());
    ui.checkbox(&mut s.mcp_allow_write, "Allow write actions (stage, commit, branches, merge, rebase, stash, resolve conflicts…)");
    ui.add_enabled_ui(s.mcp_allow_write, |ui| {
        ui.checkbox(&mut s.mcp_allow_network, "Allow fetch / pull / push");
        ui.checkbox(&mut s.mcp_allow_destructive, "Allow destructive actions (discard changes, hard reset, force push, delete branches / tags / stashes)");
    });
    ui.label(RichText::new("Read-only tools are always available. Changes apply immediately to running MCP sessions.").small().color(pal.text_weak));
    ui.add_space(12.0);

    let snippet = |ui: &mut Ui, title: &str, hint: &str, text: String| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).strong());
            if ui.small_button("\u{e14d} Copy").clicked() {
                ui.ctx().copy_text(text.clone());
            }
        });
        if !hint.is_empty() {
            ui.label(RichText::new(hint).small().color(pal.text_weak));
        }
        let mut t = text;
        ui.add(egui::TextEdit::multiline(&mut t).code_editor().desired_rows(1).desired_width(f32::INFINITY).interactive(true));
        ui.add_space(8.0);
    };
    snippet(ui, "Claude Code", "Run in a terminal (the repository is taken from the current directory):", crate::mcp::claude_code_command());
    snippet(
        ui,
        "Claude Desktop",
        "Add to claude_desktop_config.json (Windows: %APPDATA%\\Claude, macOS: ~/Library/Application Support/Claude) and restart Claude:",
        crate::mcp::claude_desktop_config(),
    );
    snippet(
        ui,
        "Other clients (stdio)",
        "Optional flags: --repo <path> (default repository), --read-only, --allow-destructive",
        format!("\"{}\" --mcp", crate::mcp::exe_path()),
    );
    ui.label(RichText::new("Without --repo, tools use the `repo` argument, the client's working directory, or the repository active in FalconGit.").small().color(pal.text_weak));
    ui.add_space(6.0);
    egui::CollapsingHeader::new("Available tools").show(ui, |ui| {
        for line in crate::mcp::tool_summary() {
            ui.label(RichText::new(line).small());
        }
    });
}

fn general(app: &mut FalconApp, ui: &mut Ui) {
    let s = &mut app.settings;
    ui.heading("General");
    egui::Grid::new("gen").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
        ui.label("Default clone directory");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut s.default_clone_dir).desired_width(300.0));
            if ui.button("…").clicked() {
                if let Some(p) = rfd::FileDialog::new().pick_folder() {
                    s.default_clone_dir = p.to_string_lossy().replace('\\', "/");
                }
            }
        });
        ui.end_row();
        ui.label("Auto-fetch interval (minutes, 0 = off)");
        ui.add(egui::DragValue::new(&mut s.auto_fetch_minutes).range(0..=60));
        ui.end_row();
        ui.label("Prune remote branches on fetch");
        ui.checkbox(&mut s.prune_on_fetch, "");
        ui.end_row();
        ui.label("Max commits in graph");
        ui.add(egui::DragValue::new(&mut s.max_commits).range(100..=2_000_000).speed(500));
        ui.end_row();
        ui.label("Watch files for changes");
        ui.checkbox(&mut s.watch_filesystem, "(applies to newly opened tabs)");
        ui.end_row();
        ui.label("Auto-stash on checkout");
        ui.checkbox(&mut s.auto_stash_on_checkout, "Stash and re-apply local changes when switching branches");
        ui.end_row();
        ui.label("Confirm dangerous actions");
        ui.checkbox(&mut s.confirm_dangerous, "");
        ui.end_row();
        ui.label("Commit summary length guide");
        ui.add(egui::DragValue::new(&mut s.commit_summary_limit).range(20..=200));
        ui.end_row();
    });
}

fn profiles(app: &mut FalconApp, ui: &mut Ui, pal: &Palette) {
    let s = &mut app.settings;
    ui.heading("Profiles");
    ui.label(RichText::new("A profile sets the author name and e-mail used for your commits. Leave empty to use git config user.name / user.email.").color(pal.text_weak));
    ui.add_space(6.0);
    let mut remove = None;
    let n = s.profiles.len();
    for i in 0..n {
        let active = s.active_profile == i;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.radio(active, "Active").clicked() {
                    s.active_profile = i;
                }
                if n > 1 && ui.small_button("Remove").clicked() {
                    remove = Some(i);
                }
            });
            let p = &mut s.profiles[i];
            egui::Grid::new(("prof", i)).num_columns(2).show(ui, |ui| {
                ui.label("Profile name");
                ui.add(egui::TextEdit::singleline(&mut p.name).desired_width(260.0));
                ui.end_row();
                ui.label("Author name");
                ui.add(egui::TextEdit::singleline(&mut p.author_name).desired_width(260.0));
                ui.end_row();
                ui.label("Author e-mail");
                ui.add(egui::TextEdit::singleline(&mut p.author_email).desired_width(260.0));
                ui.end_row();
            });
        });
    }
    if let Some(i) = remove {
        s.profiles.remove(i);
        s.active_profile = s.active_profile.min(s.profiles.len() - 1);
    }
    if ui.button("\u{e145} Add profile").clicked() {
        s.profiles.push(Profile { name: format!("Profile {}", s.profiles.len() + 1), ..Default::default() });
    }
    ui.add_space(10.0);
    ui.separator();
    ui.label(RichText::new("Global git identity").strong());
    if let Ok(mut cfg) = git2::Config::open_default() {
        let mut name = cfg.get_string("user.name").unwrap_or_default();
        let mut email = cfg.get_string("user.email").unwrap_or_default();
        let mut changed = false;
        egui::Grid::new("gitcfg").num_columns(2).show(ui, |ui| {
            ui.label("user.name");
            changed |= ui.add(egui::TextEdit::singleline(&mut name).desired_width(260.0)).lost_focus();
            ui.end_row();
            ui.label("user.email");
            changed |= ui.add(egui::TextEdit::singleline(&mut email).desired_width(260.0)).lost_focus();
            ui.end_row();
        });
        if changed {
            if let Ok(mut global) = cfg.open_level(git2::ConfigLevel::Global) {
                let _ = global.set_str("user.name", &name);
                let _ = global.set_str("user.email", &email);
            } else {
                let _ = cfg.set_str("user.name", &name);
                let _ = cfg.set_str("user.email", &email);
            }
        }
    }
}

fn ssh(app: &mut FalconApp, ui: &mut Ui, st: &mut PrefsState, pal: &Palette) {
    let s = &mut app.settings;
    ui.heading("SSH");
    ui.checkbox(&mut s.ssh.use_agent, "Use local SSH agent");
    ui.add_space(6.0);
    egui::Grid::new("ssh").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
        ui.label("SSH private key");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut s.ssh.private_key).hint_text("~/.ssh/id_ed25519 (auto-detected when empty)").desired_width(320.0));
            if ui.button("…").clicked() {
                if let Some(p) = rfd::FileDialog::new().set_directory(crate::git::remote::home_dir().join(".ssh")).pick_file() {
                    s.ssh.private_key = p.to_string_lossy().to_string();
                    let pubk = format!("{}.pub", s.ssh.private_key);
                    if std::path::Path::new(&pubk).exists() {
                        s.ssh.public_key = pubk;
                    }
                }
            }
        });
        ui.end_row();
        ui.label("SSH public key");
        ui.add(egui::TextEdit::singleline(&mut s.ssh.public_key).desired_width(320.0));
        ui.end_row();
    });
    ui.add_space(12.0);
    ui.separator();
    ui.label(RichText::new("Generate a new SSH key").strong());
    ui.label(RichText::new("Creates an ed25519 key with ssh-keygen in ~/.ssh and selects it.").color(pal.text_weak));
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut st.keygen_email).hint_text("comment / e-mail").desired_width(240.0));
        if ui.button("Generate").clicked() {
            let dir = crate::git::remote::home_dir().join(".ssh");
            let _ = std::fs::create_dir_all(&dir);
            let mut path = dir.join("id_ed25519_falcongit");
            let mut n = 1;
            while path.exists() {
                path = dir.join(format!("id_ed25519_falcongit_{n}"));
                n += 1;
            }
            let p = path.to_string_lossy().to_string();
            let out = crate::git::cli::command("ssh-keygen").args(["-t", "ed25519", "-N", "", "-C", &st.keygen_email, "-f", &p]).output();
            match out {
                Ok(o) if o.status.success() => {
                    s.ssh.private_key = p.clone();
                    s.ssh.public_key = format!("{p}.pub");
                    st.ssh_pubkey = std::fs::read_to_string(format!("{p}.pub")).ok();
                    app.toasts.success(format!("Generated {p}"));
                }
                Ok(o) => app.toasts.error(format!("ssh-keygen failed: {}", String::from_utf8_lossy(&o.stderr))),
                Err(e) => app.toasts.error(format!("ssh-keygen not found: {e}")),
            }
        }
    });
    let s = &app.settings;
    if st.ssh_pubkey.is_none() && !s.ssh.public_key.is_empty() {
        st.ssh_pubkey = std::fs::read_to_string(&s.ssh.public_key).ok();
    }
    if let Some(k) = st.ssh_pubkey.clone() {
        ui.add_space(6.0);
        ui.label("Public key:");
        let mut kk = k.clone();
        ui.add(egui::TextEdit::multiline(&mut kk).desired_rows(3).desired_width(480.0).font(egui::TextStyle::Monospace));
        ui.horizontal_wrapped(|ui| {
            if ui.button("\u{e14d} Copy").clicked() {
                ui.ctx().copy_text(k.clone());
            }
            super::integrations_ui::add_key_buttons(app, ui, &k);
        });
    }
}

fn git_page(app: &mut FalconApp, ui: &mut Ui, pal: &Palette) {
    let git_cli = app.git_cli;
    let s = &mut app.settings;
    ui.heading("Git");
    ui.checkbox(&mut s.use_system_git, "Use the system git executable for fetch / pull / push / clone")
        .on_hover_text("Uses your installed git and its credential managers (e.g. Git Credential Manager). The built-in libgit2 engine is used otherwise.");
    if !git_cli {
        ui.label(RichText::new("git was not found in PATH").color(pal.warn));
    }
    ui.add_space(10.0);
    ui.label(RichText::new("Commit signing").strong());
    ui.checkbox(&mut s.signing.enabled, "Sign commits");
    egui::Grid::new("sign").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
        ui.label("Format");
        egui::ComboBox::from_id_salt("sigfmt").selected_text(if s.signing.format == "ssh" { "SSH" } else { "OpenPGP (GPG)" }).show_ui(ui, |ui| {
            ui.selectable_value(&mut s.signing.format, "openpgp".to_string(), "OpenPGP (GPG)");
            ui.selectable_value(&mut s.signing.format, "ssh".to_string(), "SSH");
        });
        ui.end_row();
        ui.label("Signing key");
        ui.add(egui::TextEdit::singleline(&mut s.signing.key).hint_text("GPG key id, or path to SSH public key").desired_width(320.0));
        ui.end_row();
        ui.label("Program");
        ui.add(egui::TextEdit::singleline(&mut s.signing.program).hint_text("gpg / ssh-keygen (default)").desired_width(320.0));
        ui.end_row();
    });
    ui.add_space(10.0);
    ui.label(RichText::new("Saved HTTPS credentials").strong());
    let mut remove = None;
    for (i, c) in s.saved_credentials.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(format!("{} — {}", c.host, c.username));
            if ui.small_button("Forget").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        s.saved_credentials.remove(i);
    }
    if s.saved_credentials.is_empty() {
        ui.label(RichText::new("none").color(pal.text_weak));
    }
}

fn ui_page(app: &mut FalconApp, ui: &mut Ui) {
    let s = &mut app.settings;
    ui.heading("UI Customization");
    egui::Grid::new("uip").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
        ui.label("Theme");
        ui.horizontal(|ui| {
            ui.radio_value(&mut s.theme, ThemeChoice::Dark, "Dark");
            ui.radio_value(&mut s.theme, ThemeChoice::Light, "Light");
            ui.radio_value(&mut s.theme, ThemeChoice::System, "System");
        });
        ui.end_row();
        ui.label("Zoom");
        ui.add(egui::Slider::new(&mut s.zoom, 0.5..=2.5).step_by(0.05));
        ui.end_row();
        ui.label("Dates");
        ui.horizontal(|ui| {
            ui.radio_value(&mut s.date_style, DateStyle::Relative, "Relative");
            ui.radio_value(&mut s.date_style, DateStyle::Absolute, "Absolute");
            ui.radio_value(&mut s.date_style, DateStyle::Iso, "ISO 8601");
        });
        ui.end_row();
        ui.label("Avatars in graph");
        ui.checkbox(&mut s.show_avatars, "");
        ui.end_row();
        ui.label("Author pictures");
        ui.checkbox(&mut s.gravatar, "Download from Gravatar / GitHub (sends an e-mail hash, cached 7 days)");
        ui.end_row();
        ui.label("Default diff view");
        ui.horizontal(|ui| {
            ui.radio_value(&mut s.diff_mode, DiffMode::Hunk, "Hunk");
            ui.radio_value(&mut s.diff_mode, DiffMode::Inline, "Inline");
            ui.radio_value(&mut s.diff_mode, DiffMode::Split, "Split");
        });
        ui.end_row();
        ui.label("Diff context lines");
        ui.add(egui::DragValue::new(&mut s.diff_context).range(0..=50));
        ui.end_row();
        ui.label("Tab size");
        ui.add(egui::DragValue::new(&mut s.tab_size).range(1..=16));
        ui.end_row();
        ui.label("Graph columns");
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut s.columns.show_refs, "Branch/Tag");
            ui.checkbox(&mut s.columns.show_graph, "Graph");
            ui.checkbox(&mut s.columns.show_author, "Author");
            ui.checkbox(&mut s.columns.show_date, "Date");
            ui.checkbox(&mut s.columns.show_sha, "SHA");
        });
        ui.end_row();
    });
}

fn editor(app: &mut FalconApp, ui: &mut Ui, pal: &Palette) {
    let s = &mut app.settings;
    ui.heading("Editor & external tools");
    ui.label(RichText::new("Placeholders: {file} for editors, {local} {remote} for diff tools, {merged} for merge tools, {dir} for terminals.").color(pal.text_weak));
    egui::Grid::new("tools").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
        ui.label("External editor");
        ui.add(egui::TextEdit::singleline(&mut s.external_editor).hint_text("code -g {file}").desired_width(360.0));
        ui.end_row();
        ui.label("External diff tool");
        ui.add(egui::TextEdit::singleline(&mut s.external_diff).hint_text("meld {local} {remote}").desired_width(360.0));
        ui.end_row();
        ui.label("External merge tool");
        ui.add(egui::TextEdit::singleline(&mut s.external_merge).hint_text("meld {merged}").desired_width(360.0));
        ui.end_row();
        ui.label("System terminal");
        ui.add(egui::TextEdit::singleline(&mut s.terminal_command).hint_text("auto-detected (wt / gnome-terminal / Terminal)").desired_width(360.0));
        ui.end_row();
        ui.label("Integrated terminal shell");
        ui.add(egui::TextEdit::singleline(&mut s.terminal_shell).hint_text("default: $SHELL / powershell.exe").desired_width(360.0));
        ui.end_row();
    });
}

fn shortcuts(ui: &mut Ui, pal: &Palette) {
    ui.heading("Keyboard shortcuts");
    let list = [
        ("Ctrl+P", "Command palette"),
        ("Ctrl+T / Ctrl+W", "New tab / close tab"),
        ("Ctrl+Tab / Ctrl+Shift+Tab", "Next / previous tab"),
        ("Ctrl+O", "Open repository"),
        ("Ctrl+,", "Preferences"),
        ("Ctrl+F", "Search commits"),
        ("Ctrl+Shift+F", "Fetch all"),
        ("Ctrl+Shift+L", "Pull"),
        ("Ctrl+Shift+K", "Push"),
        ("Ctrl+B", "Create branch"),
        ("Ctrl+Shift+S / Ctrl+Shift+U", "Stage all / unstage all"),
        ("Ctrl+Enter", "Commit"),
        ("Ctrl+Shift+M", "Focus commit message"),
        ("Ctrl+Z / Ctrl+Y", "Undo / redo"),
        ("Ctrl+J / Ctrl+K", "Toggle left / right panel"),
        ("Ctrl+`", "Integrated terminal"),
        ("Ctrl+= / Ctrl+- / Ctrl+0", "Zoom in / out / reset"),
        ("F5", "Refresh"),
        ("↑ / ↓", "Move selection in the graph"),
        ("Esc", "Close diff / blame / history view"),
    ];
    egui::Grid::new("keys").num_columns(2).striped(true).spacing([20.0, 6.0]).show(ui, |ui| {
        for (k, d) in list {
            ui.label(RichText::new(k).monospace().color(pal.accent));
            ui.label(d);
            ui.end_row();
        }
    });
}

fn about(ui: &mut Ui, pal: &Palette, git_cli: bool) {
    ui.heading("FalconGit");
    ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
    ui.label(RichText::new("A fast, native Git client written in Rust (egui + libgit2).").color(pal.text_weak));
    ui.add_space(8.0);
    let v = git2::Version::get();
    let (maj, min, rev) = v.libgit2_version();
    ui.label(format!("libgit2 {maj}.{min}.{rev} — https: {} — ssh: {}", v.https(), v.ssh()));
    ui.label(format!("System git: {}", if git_cli { "available" } else { "not found" }));
    ui.label(format!("Settings: {}", crate::settings::config_dir().display()));
}
