//! Preferences window.

use super::widgets;
use crate::app::{Action, FalconApp};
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
    Rendering,
    Editor,
    Shortcuts,
    Mcp,
    Advanced,
    About,
}

#[derive(Default)]
pub struct PrefsState {
    pub page: Page,
    pub ssh_pubkey: Option<String>,
    pub keygen_email: String,
    pub integ: super::integrations_ui::PrefsInteg,
    /// system font families (loaded when the rendering page is first shown)
    pub font_families: Option<Vec<String>>,
    pub ui_font_filter: String,
    pub mono_font_filter: String,
    /// graphics cards of the machine (listed when the Advanced page is first shown)
    pub gpus: Option<crate::gpu::GpuList>,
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
                        (Page::Rendering, "Fonts & rendering"),
                        (Page::Editor, "Editor & Tools"),
                        (Page::Shortcuts, "Keyboard shortcuts"),
                        (Page::Mcp, "MCP server"),
                        (Page::Advanced, "Advanced"),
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
                        Page::Rendering => rendering_page(app, ui, &mut st, pal),
                        Page::Editor => editor(app, ui, pal),
                        Page::Shortcuts => shortcuts(ui, pal),
                        Page::Mcp => mcp_page(app, ui, pal),
                        Page::Advanced => advanced_page(app, ui, &mut st, pal),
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
            if ui.small_button("\u{f014d} Copy").clicked() {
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
    if ui.button("\u{f0145} Add profile").clicked() {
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
            if ui.button("\u{f014d} Copy").clicked() {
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

const UI_FONT_SUGGESTIONS: &[&str] = &[
    "Segoe UI Variable Text",
    "Segoe UI",
    "Inter",
    "SF Pro Text",
    "SF Pro",
    "Helvetica Neue",
    "Roboto",
    "Noto Sans",
    "Open Sans",
    "Ubuntu",
    "Cantarell",
    "DejaVu Sans",
    "Arial",
];
const MONO_FONT_SUGGESTIONS: &[&str] = &[
    "JetBrains Mono",
    "Cascadia Code",
    "Cascadia Mono",
    "Fira Code",
    "Consolas",
    "SF Mono",
    "Menlo",
    "Monaco",
    "Source Code Pro",
    "Ubuntu Mono",
    "DejaVu Sans Mono",
    "Noto Sans Mono",
    "Liberation Mono",
    "Courier New",
];

/// Font family picker with a search box; "" = the built-in font.
fn font_combo(ui: &mut Ui, id: &str, value: &mut String, builtin: &str, families: &[String], suggestions: &[&str], filter: &mut String, pal: &Palette) {
    let shown = if value.is_empty() { format!("{builtin} (built-in)") } else { value.clone() };
    egui::ComboBox::from_id_salt(id)
        .width(300.0)
        .height(420.0)
        .selected_text(shown)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            ui.add(egui::TextEdit::singleline(filter).hint_text("Search installed fonts…").desired_width(f32::INFINITY));
            let mut pick = |ui: &mut Ui, v: String, label: String| {
                if ui.selectable_label(*value == v, label).clicked() {
                    *value = v;
                    ui.close();
                }
            };
            pick(ui, String::new(), format!("{builtin} (built-in)"));
            let f = filter.trim().to_lowercase();
            if f.is_empty() {
                let sugg: Vec<&String> = suggestions.iter().filter_map(|s| families.iter().find(|n| n.eq_ignore_ascii_case(s))).collect();
                if !sugg.is_empty() {
                    ui.label(RichText::new("Suggested").size(11.0).color(pal.text_weak));
                    for n in sugg {
                        pick(ui, n.clone(), n.clone());
                    }
                }
                ui.separator();
                ui.label(RichText::new(format!("All installed fonts ({})", families.len())).size(11.0).color(pal.text_weak));
            }
            for n in families.iter().filter(|n| f.is_empty() || n.to_lowercase().contains(&f)) {
                pick(ui, n.clone(), n.clone());
            }
        });
}

fn rendering_page(app: &mut FalconApp, ui: &mut Ui, st: &mut PrefsState, pal: &Palette) {
    use crate::settings::{Hinting, RenderSettings, TextContrast, TextEngine};
    let families = st.font_families.get_or_insert_with(crate::theme::system_font_families).clone();
    let started = app.started_render.clone();
    let r = &mut app.settings.render;
    ui.heading("Fonts & rendering");
    ui.label(RichText::new("Changes apply immediately, except the GPU options marked ⟳ which apply at the next start.").color(pal.text_weak));
    ui.add_space(6.0);

    // live preview
    egui::Frame::new().fill(pal.bg).stroke(egui::Stroke::new(1.0, pal.border)).corner_radius(egui::CornerRadius::same(6)).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Preview").font(crate::theme::medium(15.0)));
                ui.label("The quick brown fox jumps over the lazy dog — 0123456789");
                ui.label(RichText::new("Small text: feature/login-form · 3 commits ahead · il1| O0").size(11.0).color(pal.text_weak));
                ui.label(RichText::new("fn main() { let id = 0x1F; } // il1| O0 {}[] => != ->").monospace());
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(120.0, 64.0), egui::Sense::hover());
                let p = ui.painter();
                p.circle(rect.left_center() + egui::vec2(22.0, 0.0), 16.0, pal.accent.gamma_multiply(0.35), egui::Stroke::new(1.5, pal.accent));
                p.line_segment([rect.left_top() + egui::vec2(48.0, 6.0), rect.right_bottom() - egui::vec2(6.0, 6.0)], egui::Stroke::new(1.5, pal.text));
                p.rect_stroke(egui::Rect::from_min_size(rect.left_top() + egui::vec2(52.0, 30.0), egui::vec2(60.0, 26.0)), egui::CornerRadius::same(7), egui::Stroke::new(1.0, pal.text_weak), egui::StrokeKind::Inside);
            });
        });
    });
    ui.add_space(8.0);

    if cfg!(windows) {
        ui.horizontal(|ui| {
            if ui
                .button(format!("{} Windows look", super::widgets::icon::COMPUTER))
                .on_hover_text("Segoe UI + Cascadia Mono (or Consolas), rendered by Windows (DirectWrite, sharp): the same text as native Windows applications")
                .clicked()
            {
                r.text_engine = TextEngine::DirectWriteSharp;
                r.ui_font = "Segoe UI".into();
                r.ui_medium = false;
                r.mono_font = if families.iter().any(|f| f == "Cascadia Mono") { "Cascadia Mono".into() } else { "Consolas".into() };
            }
            ui.label(RichText::new("One click: native Windows fonts and text rendering").size(11.0).color(pal.text_weak));
        });
        ui.add_space(6.0);
    }

    ui.label(RichText::new("Fonts").font(crate::theme::medium(14.5)));
    egui::Grid::new("fonts_grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
        ui.label("Interface font");
        font_combo(ui, "ui_font", &mut r.ui_font, "Google Sans Flex", &families, UI_FONT_SUGGESTIONS, &mut st.ui_font_filter, pal);
        ui.end_row();
        ui.label("Interface weight");
        ui.horizontal(|ui| {
            ui.radio_value(&mut r.ui_medium, false, "Regular");
            ui.radio_value(&mut r.ui_medium, true, "Medium (bolder, more readable on dark themes)");
        });
        ui.end_row();
        ui.label("Code font");
        ui.vertical(|ui| {
            font_combo(ui, "mono_font", &mut r.mono_font, "Hack", &families, MONO_FONT_SUGGESTIONS, &mut st.mono_font_filter, pal);
            ui.label(RichText::new("Diffs, blame, merge tool, editor and terminal").size(11.0).color(pal.text_weak));
        });
        ui.end_row();
    });
    ui.add_space(10.0);

    ui.label(RichText::new("Text rendering").font(crate::theme::medium(14.5)));
    let native = r.text_engine.is_native();
    egui::Grid::new("text_grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
        ui.label("Text engine").on_hover_text("Who draws the letters");
        ui.vertical(|ui| {
            ui.add_enabled_ui(cfg!(windows), |ui| {
                ui.horizontal(|ui| {
                    ui.radio_value(&mut r.text_engine, TextEngine::Egui, "Built-in");
                    ui.radio_value(&mut r.text_engine, TextEngine::DirectWriteSharp, "Windows — sharp");
                    ui.radio_value(&mut r.text_engine, TextEngine::DirectWriteNatural, "Windows — natural");
                });
            });
            let help = if !cfg!(windows) {
                "The Windows engines (DirectWrite) are only available on Windows."
            } else {
                match r.text_engine {
                    TextEngine::Egui => "FalconGit's own rasteriser, tuned with the options below. Same look on every OS.",
                    TextEngine::DirectWriteSharp => "DirectWrite in GDI mode: whole-pixel sizes and letter positions, full hinting. Crispest, like classic Windows apps (Explorer, Office…). Best with hinted fonts such as Segoe UI, Consolas or Cascadia.",
                    TextEngine::DirectWriteNatural => "DirectWrite natural rendering, like modern Windows apps (Settings, Windows Terminal): smoother shapes, more faithful spacing.",
                }
            };
            ui.label(RichText::new(help).size(11.0).color(pal.text_weak));
            if native {
                ui.label(RichText::new("Uses your ClearType tuner gamma and contrast, with grayscale anti-aliasing.").size(11.0).color(pal.text_weak));
            }
        });
        ui.end_row();
        ui.add_enabled_ui(!native, |ui| ui.label("Hinting")).inner.on_hover_text(if native { "Handled by Windows with the Windows engines" } else { "Grid-fitting of glyph outlines to the pixel grid" });
        ui.add_enabled_ui(!native, |ui| ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.radio_value(&mut r.hinting, Hinting::Off, "Off");
                ui.radio_value(&mut r.hinting, Hinting::Light, "Light");
                ui.radio_value(&mut r.hinting, Hinting::Normal, "Normal");
                ui.radio_value(&mut r.hinting, Hinting::Full, "Full");
            });
            let help = match r.hinting {
                Hinting::Off => "Smooth unhinted outlines, faithful to the font design (macOS-like). Best on high-DPI screens.",
                Hinting::Light => "Snaps horizontal stems only: keeps the font's proportions, slightly crisper.",
                Hinting::Normal => "Default: snaps vertically, balanced sharpness.",
                Hinting::Full => "Also snaps vertical stems horizontally: crispest text on low-DPI (100 %) screens.",
            };
            ui.label(RichText::new(help).size(11.0).color(pal.text_weak));
        }));
        ui.end_row();
        ui.add_enabled_ui(!native, |ui| ui.label("Text contrast")).inner.on_hover_text(if native { "Handled by Windows with the Windows engines" } else { "How the anti-aliased coverage of glyphs is turned into opacity (perceived weight)" });
        ui.add_enabled_ui(!native, |ui| ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.radio_value(&mut r.contrast, TextContrast::Auto, "Auto");
                ui.radio_value(&mut r.contrast, TextContrast::Thin, "Thin");
                ui.radio_value(&mut r.contrast, TextContrast::Bold, "Bold");
                ui.radio_value(&mut r.contrast, TextContrast::Custom, "Custom");
            });
            if r.contrast == TextContrast::Custom {
                ui.add(egui::Slider::new(&mut r.text_gamma, 0.3..=2.0).step_by(0.05).text("gamma (lower = bolder)"));
            } else {
                let help = match r.contrast {
                    TextContrast::Auto => "Bold on dark themes, thin on light themes.",
                    TextContrast::Thin => "Raw coverage: thinnest, lightest text.",
                    _ => "Heavier anti-aliased edges: bolder, higher contrast text.",
                };
                ui.label(RichText::new(help).size(11.0).color(pal.text_weak));
            }
        }));
        ui.end_row();
        ui.add_enabled_ui(!native, |ui| ui.label("Sub-pixel positioning"));
        ui.add_enabled_ui(!native, |ui| ui.checkbox(&mut r.subpixel_positioning, "Even letter spacing (text is slightly softer)"));
        ui.end_row();
        ui.label("Snap text to pixels");
        ui.checkbox(&mut r.snap_text, "Sharper text (recommended)");
        ui.end_row();
    });
    ui.add_space(10.0);

    ui.label(RichText::new("Anti-aliasing").font(crate::theme::medium(14.5)));
    egui::Grid::new("aa_grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
        ui.label("Shape anti-aliasing");
        ui.checkbox(&mut r.antialiasing, "Smooth edges of lines, circles and rounded corners");
        ui.end_row();
        ui.label("Edge softness");
        ui.add_enabled(r.antialiasing, egui::Slider::new(&mut r.aa_width, 0.25..=3.0).step_by(0.05).suffix(" px"));
        ui.end_row();
        ui.label("Snap shapes to pixels");
        ui.checkbox(&mut r.snap_shapes, "Crisp 1 px borders and separators");
        ui.end_row();
        ui.label("Multisampling (MSAA) ⟳");
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                for (v, l) in [(0u16, "Off"), (2, "2×"), (4, "4×"), (8, "8×")] {
                    ui.radio_value(&mut r.msaa, v, l);
                }
            });
            ui.label(RichText::new("GPU anti-aliasing on top of the above. Usually not needed; costs GPU memory.").size(11.0).color(pal.text_weak));
        });
        ui.end_row();
    });
    ui.add_space(10.0);

    ui.label(RichText::new(format!("{} Graphics card, GPU acceleration, VSync and dithering: Preferences › Advanced.", super::widgets::icon::INFO)).size(11.5).color(pal.text_weak));
    ui.add_space(10.0);

    ui.horizontal(|ui| {
        if ui.button("Reset to defaults").clicked() {
            app.settings.render = RenderSettings::default();
        }
        restart_banner(app, ui, &started, pal);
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

/// "GPU options changed: restart to apply" with a Restart button.
fn restart_banner(app: &mut FalconApp, ui: &mut Ui, started: &crate::settings::RenderSettings, pal: &Palette) {
    if app.settings.render.startup_key() == started.startup_key() {
        return;
    }
    ui.label(RichText::new(format!("{} GPU options changed: restart to apply", super::widgets::icon::WARN)).color(pal.warn));
    if ui.button("Restart now").clicked() {
        app.settings.save();
        if let Ok(exe) = std::env::current_exe() {
            match crate::updater::relaunch(&exe) {
                Ok(()) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                Err(e) => app.toasts.error(format!("Cannot restart: {e:#}")),
            }
        }
    }
}

fn advanced_page(app: &mut FalconApp, ui: &mut Ui, st: &mut PrefsState, pal: &Palette) {
    use crate::settings::{GpuPreference, HwAccel};
    let gpus = st.gpus.get_or_insert_with(crate::gpu::list).clone();
    let started = app.started_render.clone();
    ui.heading("Advanced");
    ui.label(RichText::new("Options marked ⟳ apply at the next start.").color(pal.text_weak));
    ui.add_space(8.0);

    ui.label(RichText::new("Graphics").font(crate::theme::medium(14.5)));
    let r = &mut app.settings.render;
    egui::Grid::new("gpu_grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
        ui.label("Graphics card ⟳");
        ui.vertical(|ui| {
            let hint = |n: &Option<String>| n.as_ref().map(|n| format!(" — {n}")).unwrap_or_default();
            ui.radio_value(&mut r.gpu, GpuPreference::Auto, "Auto — let the system decide (default)");
            ui.radio_value(&mut r.gpu, GpuPreference::HighPerformance, format!("High performance{}", hint(&gpus.high_performance)));
            ui.radio_value(&mut r.gpu, GpuPreference::PowerSaving, format!("Power saving{}", hint(&gpus.power_saving)));
            if let Some(cur) = &app.gpu_in_use {
                ui.label(RichText::new(format!("In use now: {cur}")).size(11.5).color(pal.text));
            }
            if gpus.all.len() > 1 || (gpus.all.len() == 1 && app.gpu_in_use.is_none()) {
                ui.label(RichText::new(format!("Graphics cards found: {}", gpus.all.join(", "))).size(11.0).color(pal.text_weak));
            }
            let note = if cfg!(windows) {
                "Sets the FalconGit entry of Windows Settings › System › Display › Graphics. \
                 On a laptop with two GPUs, Task Manager (GPU column) shows which one FalconGit uses."
            } else if cfg!(target_os = "linux") {
                "Uses PRIME offloading (DRI_PRIME, or the NVIDIA offload variables) unless they are already set."
            } else {
                "The system chooses the graphics card on this platform."
            };
            ui.label(RichText::new(note).size(11.0).color(pal.text_weak));
        });
        ui.end_row();
        ui.label("GPU acceleration ⟳");
        ui.horizontal(|ui| {
            ui.radio_value(&mut r.hw_accel, HwAccel::Preferred, "Preferred");
            ui.radio_value(&mut r.hw_accel, HwAccel::Required, "Required");
            ui.radio_value(&mut r.hw_accel, HwAccel::Off, "Off (software)");
        });
        ui.end_row();
        ui.label("VSync ⟳");
        ui.checkbox(&mut r.vsync, "Sync with the screen refresh (no tearing, lower GPU use)");
        ui.end_row();
        ui.label("Dithering ⟳");
        ui.checkbox(&mut r.dithering, "Avoid colour banding in gradients");
        ui.end_row();
    });
    ui.label(RichText::new("If FalconGit fails to start with these GPU options, they are reset automatically at the next start.").size(11.0).color(pal.text_weak));
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if ui.button("Reset graphics options").clicked() {
            let d = crate::settings::RenderSettings::default();
            let r = &mut app.settings.render;
            (r.gpu, r.hw_accel, r.vsync, r.dithering) = (d.gpu, d.hw_accel, d.vsync, d.dithering);
        }
        restart_banner(app, ui, &started, pal);
    });

    ui.add_space(14.0);
    ui.label(RichText::new("Video comparison").font(crate::theme::medium(14.5)));
    ui.label(RichText::new("Videos are compared frame by frame with the ffmpeg installed on this computer (not bundled with FalconGit). Images need nothing.").size(11.5).color(pal.text_weak));
    egui::Grid::new("ffmpeg_grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
        ui.label("ffmpeg");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut app.settings.ffmpeg_path).hint_text("found on the PATH").desired_width(320.0));
            if ui.button("Browse…").clicked() {
                if let Some(p) = rfd::FileDialog::new().set_title("ffmpeg").pick_file() {
                    app.settings.ffmpeg_path = p.to_string_lossy().to_string();
                }
            }
        });
        ui.end_row();
        ui.label("");
        match crate::media::find_ffmpeg(&app.settings.ffmpeg_path) {
            Some(p) => {
                let (t, c) = match crate::media::find_ffprobe(&p) {
                    Some(_) => (format!("{} Using {}", widgets::icon::CHECK, p.display()), pal.success),
                    None => (format!("{} Using {} (ffprobe not found: no video properties)", widgets::icon::WARN, p.display()), pal.warn),
                };
                ui.label(RichText::new(t).size(11.5).color(c));
            }
            None => {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} ffmpeg not found", widgets::icon::WARN)).size(11.5).color(pal.warn));
                    if ui.link("Download ffmpeg").clicked() {
                        app.actions.push(Action::OpenUrl("https://ffmpeg.org/download.html".into()));
                    }
                });
            }
        }
        ui.end_row();
    });
}
