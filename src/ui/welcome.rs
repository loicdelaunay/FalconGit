//! Start page / repository management: open, clone, init and recent repositories.

use super::widgets::icon;
use super::Ctx;
use crate::app::Action;
use crate::tab::Busy;
use egui::{CornerRadius, RichText, Sense, Ui, Vec2};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum WelcomePage {
    #[default]
    Home,
    Clone,
    Init,
}

#[derive(Default)]
pub struct WelcomeState {
    pub page: WelcomePage,
    pub clone_url: String,
    pub clone_parent: String,
    pub clone_name: String,
    pub clone_recurse: bool,
    pub init_name: String,
    pub init_parent: String,
    pub init_branch: String,
    pub init_gitignore: usize,
    pub init_license: usize,
    pub init_readme: bool,
    pub recent_filter: String,
    pub browser: super::integrations_ui::RepoBrowser,
}

fn name_from_url(url: &str) -> String {
    let u = url.trim().trim_end_matches('/').trim_end_matches(".git");
    u.rsplit(['/', ':']).next().unwrap_or_default().to_string()
}

pub fn show(w: &mut WelcomeState, ui: &mut Ui, cx: &mut Ctx, busy: &[Busy]) {
    let pal = cx.pal;
    if w.clone_parent.is_empty() {
        w.clone_parent = cx.settings.default_clone_dir.clone();
        w.init_parent = cx.settings.default_clone_dir.clone();
        w.init_branch = "main".into();
        w.init_readme = true;
        w.clone_recurse = true;
    }
    ui.horizontal_top(|ui| {
        // ---------------- navigation
        egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::same(14)).corner_radius(CornerRadius::same(8)).show(ui, |ui| {
            ui.set_width(220.0);
            ui.set_min_height(ui.available_height() - 30.0);
            ui.add_space(6.0);
            ui.label(RichText::new("🦅 FalconGit").size(22.0).strong().color(pal.accent));
            ui.label(RichText::new("Fast native Git client").color(pal.text_weak).size(11.0));
            ui.add_space(18.0);
            let mut nav = |ui: &mut Ui, page: WelcomePage, label: &str| {
                if ui.add_sized(Vec2::new(200.0, 30.0), egui::Button::selectable(w.page == page, RichText::new(label).size(14.0))).clicked() {
                    w.page = page;
                }
            };
            nav(ui, WelcomePage::Home, &format!("{}  Open / Recent", icon::FOLDER));
            nav(ui, WelcomePage::Clone, "⬇  Clone");
            nav(ui, WelcomePage::Init, "✚  Init");
            ui.add_space(20.0);
            if ui.add_sized(Vec2::new(200.0, 28.0), egui::Button::new(format!("{} Preferences", icon::SETTINGS))).clicked() {
                cx.actions.push(Action::ShowPrefs);
            }
            if !busy.is_empty() {
                ui.add_space(20.0);
                for b in busy {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(&b.label);
                    });
                    ui.add(egui::Label::new(RichText::new(&b.progress).size(11.0).color(pal.text_weak)).wrap());
                }
            }
        });
        ui.add_space(12.0);
        egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::same(20)).corner_radius(CornerRadius::same(8)).show(ui, |ui| {
            ui.set_width(ui.available_width() - 12.0);
            ui.set_min_height(ui.available_height() - 30.0);
            match w.page {
                WelcomePage::Home => home(w, ui, cx),
                WelcomePage::Clone => clone_page(w, ui, cx),
                WelcomePage::Init => init_page(w, ui, cx),
            }
        });
    });
}

fn home(w: &mut WelcomeState, ui: &mut Ui, cx: &mut Ctx) {
    let pal = cx.pal;
    ui.heading("Open a repository");
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if ui.add(egui::Button::new(RichText::new(format!("{} Browse for a repository…", icon::FOLDER)).size(14.0)).min_size(Vec2::new(260.0, 34.0))).clicked() {
            if let Some(p) = rfd::FileDialog::new().set_title("Open repository").pick_folder() {
                cx.actions.push(Action::OpenRepo(p.to_string_lossy().to_string()));
            }
        }
        if ui.add(egui::Button::new(RichText::new("⬇ Clone a repository").size(14.0)).min_size(Vec2::new(200.0, 34.0))).clicked() {
            w.page = WelcomePage::Clone;
        }
        if ui.add(egui::Button::new(RichText::new("✚ Start a local repository").size(14.0)).min_size(Vec2::new(220.0, 34.0))).clicked() {
            w.page = WelcomePage::Init;
        }
    });
    ui.add_space(22.0);
    ui.horizontal(|ui| {
        ui.heading("Recent repositories");
        ui.add_space(20.0);
        ui.add(egui::TextEdit::singleline(&mut w.recent_filter).hint_text(format!("{} filter", icon::SEARCH)).desired_width(220.0));
    });
    ui.add_space(6.0);
    let f = w.recent_filter.to_lowercase();
    let mut remove = None;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        if cx.settings.recent_repos.is_empty() {
            ui.label(RichText::new("No recent repositories yet").color(pal.text_weak));
        }
        for (i, r) in cx.settings.recent_repos.iter().enumerate() {
            if !f.is_empty() && !r.to_lowercase().contains(&f) {
                continue;
            }
            let exists = std::path::Path::new(r).exists();
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 42.0), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(rect, CornerRadius::same(6), pal.hover);
            }
            let name = crate::git::repo::repo_name(r);
            ui.painter().text(rect.left_top() + Vec2::new(12.0, 6.0), egui::Align2::LEFT_TOP, format!("{}  {name}", icon::FOLDER), egui::FontId::proportional(14.5), if exists { pal.text } else { pal.text_weak });
            ui.painter().text(rect.left_top() + Vec2::new(34.0, 25.0), egui::Align2::LEFT_TOP, r, egui::FontId::proportional(11.0), pal.text_weak);
            if resp.clicked() && exists {
                cx.actions.push(Action::OpenRepo(r.clone()));
            }
            resp.context_menu(|ui| {
                if ui.button("Open").clicked() {
                    cx.actions.push(Action::OpenRepo(r.clone()));
                    ui.close();
                }
                if ui.button(format!("{} Open in file manager", icon::FOLDER)).clicked() {
                    cx.actions.push(Action::OpenInExplorer(r.clone()));
                    ui.close();
                }
                if ui.button("Remove from list").clicked() {
                    remove = Some(i);
                    ui.close();
                }
            });
        }
    });
    if let Some(i) = remove {
        cx.settings.recent_repos.remove(i);
    }
}

fn clone_page(w: &mut WelcomeState, ui: &mut Ui, cx: &mut Ctx) {
    let pal = cx.pal;
    ui.heading("Clone a repository");
    ui.add_space(10.0);
    egui::Grid::new("clone_grid").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
        ui.label("URL");
        let r = ui.add(egui::TextEdit::singleline(&mut w.clone_url).hint_text("https://github.com/owner/repo.git or git@host:owner/repo.git").desired_width(460.0));
        if r.changed() {
            w.clone_name = name_from_url(&w.clone_url);
        }
        ui.end_row();
        ui.label("Where to clone to");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut w.clone_parent).desired_width(400.0));
            if ui.button("Browse").clicked() {
                if let Some(p) = rfd::FileDialog::new().pick_folder() {
                    w.clone_parent = p.to_string_lossy().replace('\\', "/");
                }
            }
        });
        ui.end_row();
        ui.label("Folder name");
        ui.add(egui::TextEdit::singleline(&mut w.clone_name).desired_width(460.0));
        ui.end_row();
        ui.label("");
        ui.checkbox(&mut w.clone_recurse, "Recursively clone submodules");
        ui.end_row();
    });
    let full = format!("{}/{}", w.clone_parent.trim_end_matches(['/', '\\']), w.clone_name);
    ui.label(RichText::new(format!("Full path: {full}")).color(pal.text_weak));
    ui.add_space(8.0);
    let exists = std::path::Path::new(&full).exists() && std::fs::read_dir(&full).map(|mut d| d.next().is_some()).unwrap_or(false);
    if exists {
        ui.label(RichText::new("⚠ The destination folder already exists and is not empty").color(pal.warn));
    }
    let can = !w.clone_url.trim().is_empty() && !w.clone_name.trim().is_empty() && !exists;
    if ui.add_enabled(can, egui::Button::new(RichText::new("Clone the repo!").strong().color(egui::Color32::WHITE)).fill(pal.accent).min_size(Vec2::new(180.0, 32.0))).clicked() {
        cx.actions.push(Action::Clone { url: w.clone_url.trim().to_string(), path: full, recurse: w.clone_recurse });
        cx.toasts.info("Clone started…");
    }
    ui.add_space(18.0);
    ui.separator();
    super::integrations_ui::repo_browser(ui, cx, &mut w.browser, &mut w.clone_url, &mut w.clone_name);
}

fn init_page(w: &mut WelcomeState, ui: &mut Ui, cx: &mut Ctx) {
    let pal = cx.pal;
    ui.heading("Initialize a repository");
    ui.add_space(10.0);
    egui::Grid::new("init_grid").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
        ui.label("Name");
        ui.add(egui::TextEdit::singleline(&mut w.init_name).desired_width(420.0));
        ui.end_row();
        ui.label("Initialize in");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut w.init_parent).desired_width(360.0));
            if ui.button("Browse").clicked() {
                if let Some(p) = rfd::FileDialog::new().pick_folder() {
                    w.init_parent = p.to_string_lossy().replace('\\', "/");
                }
            }
        });
        ui.end_row();
        ui.label("Default branch");
        ui.add(egui::TextEdit::singleline(&mut w.init_branch).desired_width(200.0));
        ui.end_row();
        ui.label(".gitignore template");
        egui::ComboBox::from_id_salt("gi").selected_text(crate::templates::GITIGNORES[w.init_gitignore].0).show_ui(ui, |ui| {
            for (i, (n, _)) in crate::templates::GITIGNORES.iter().enumerate() {
                ui.selectable_value(&mut w.init_gitignore, i, *n);
            }
        });
        ui.end_row();
        ui.label("License");
        egui::ComboBox::from_id_salt("lic").selected_text(crate::templates::LICENSES[w.init_license]).show_ui(ui, |ui| {
            for (i, n) in crate::templates::LICENSES.iter().enumerate() {
                ui.selectable_value(&mut w.init_license, i, *n);
            }
        });
        ui.end_row();
        ui.label("");
        ui.checkbox(&mut w.init_readme, "Create README.md");
        ui.end_row();
    });
    let full = format!("{}/{}", w.init_parent.trim_end_matches(['/', '\\']), w.init_name.trim());
    ui.label(RichText::new(format!("Full path: {full}")).color(pal.text_weak));
    ui.add_space(8.0);
    let can = !w.init_name.trim().is_empty() && !w.init_parent.trim().is_empty();
    if ui.add_enabled(can, egui::Button::new(RichText::new("Create Repository").strong().color(egui::Color32::WHITE)).fill(pal.accent).min_size(Vec2::new(180.0, 32.0))).clicked() {
        let author = cx.settings.profiles.get(cx.settings.active_profile).map(|p| p.author_name.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| {
            git2::Config::open_default().ok().and_then(|c| c.get_string("user.name").ok()).unwrap_or_default()
        });
        let year = chrono::Datelike::year(&chrono::Local::now());
        let lic_name = crate::templates::LICENSES[w.init_license];
        cx.actions.push(Action::InitRepo {
            path: full,
            branch: w.init_branch.trim().to_string(),
            gitignore: crate::templates::GITIGNORES[w.init_gitignore].1.to_string(),
            license: crate::templates::license(lic_name, &author, year),
            readme: w.init_readme,
        });
    }
}
