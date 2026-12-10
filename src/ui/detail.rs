//! Right panel: commit details, comparison, or the staging area (WIP).

use super::dialogs::{ConfirmAction, TabDialog};
use super::widgets::{self, avatar, change_badge, icon};
use super::Ctx;
use crate::app::Action;
use crate::git::diff::DiffSource;
use crate::git::{ChangeKind, FileChange};
use crate::tab::{CenterView, RepoTab, Selection};
use egui::{Align2, CornerRadius, FontId, RichText, Sense, Ui, Vec2};
use git2::Oid;

pub fn show(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx) {
    match tab.selection.clone() {
        Selection::Wip => wip(tab, ui, cx),
        Selection::Commit(oid) => commit(tab, ui, cx, oid),
        Selection::Compare(a, b) => compare(tab, ui, cx, a, b),
        Selection::None => {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Select a commit to see its details").color(cx.pal.text_weak));
            });
        }
    }
}

pub(crate) fn file_row(ui: &mut Ui, f: &FileChange, selected: bool, cx: &Ctx, tree_depth: Option<usize>, hover_btn: Option<(&str, &str)>) -> (egui::Response, bool) {
    let pal = cx.pal;
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::click());
    if selected {
        ui.painter().rect_filled(rect.shrink2(Vec2::new(4.0, 1.0)), CornerRadius::same(5), pal.selection);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect.shrink2(Vec2::new(4.0, 1.0)), CornerRadius::same(5), pal.hover);
    }
    let indent = tree_depth.map(|d| 18.0 + d as f32 * 14.0).unwrap_or(4.0);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(6.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    child.add_space(indent);
    change_badge(&mut child, f.kind, &pal);
    let name = widgets::file_name(&f.path);
    let dir = widgets::parent_dir(&f.path);
    let mut btn_clicked = false;
    let btn_w = if hover_btn.is_some() { 92.0 } else { 0.0 };
    let stats_w = if f.additions + f.deletions > 0 { 70.0 } else { 0.0 };
    let badge_w = if f.noise.is_some() { 44.0 } else { 0.0 };
    let avail = (child.available_width() - btn_w - stats_w - badge_w).max(40.0);
    let (lrect, _) = child.allocate_exact_size(Vec2::new(avail, 20.0), Sense::hover());
    let mut job = egui::text::LayoutJob::default();
    let name_color = if f.kind == ChangeKind::Unchanged || f.noise.is_some() { pal.text_weak } else { pal.text };
    job.append(name, 0.0, egui::TextFormat::simple(FontId::proportional(13.5), name_color));
    if tree_depth.is_none() && !dir.is_empty() {
        job.append(&format!("  {dir}"), 0.0, egui::TextFormat::simple(FontId::proportional(11.5), pal.text_weak));
    }
    let galley = child.fonts_mut(|f| f.layout_job(job));
    child.painter().with_clip_rect(lrect).galley(egui::pos2(lrect.left() + 2.0, lrect.center().y - galley.size().y / 2.0), galley, pal.text);
    if let Some(n) = f.noise {
        let (br, _) = child.allocate_exact_size(Vec2::new(badge_w - 4.0, 16.0), Sense::hover());
        child.painter().rect_filled(br, CornerRadius::same(4), pal.panel_alt);
        child.painter().rect_stroke(br, CornerRadius::same(4), egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
        child.painter().text(br.center(), Align2::CENTER_CENTER, n.badge(), FontId::proportional(10.0), pal.text_weak);
    }
    if stats_w > 0.0 {
        child.label(RichText::new(format!("+{}", f.additions)).size(11.0).color(pal.success));
        child.label(RichText::new(format!("-{}", f.deletions)).size(11.0).color(pal.error));
    }
    if let Some((label, tip)) = hover_btn {
        if resp.hovered() || child.rect_contains_pointer(rect) {
            child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(label).on_hover_text(tip).clicked() {
                    btn_clicked = true;
                }
            });
        }
    }
    let mut tip = match &f.old_path {
        Some(o) => format!("{o} → {}", f.path),
        None => f.path.clone(),
    };
    if let Some(n) = f.noise {
        tip.push_str(&format!("\nNo real change: {}", n.label()));
    }
    let resp = resp.on_hover_text(tip);
    (resp, btn_clicked)
}

fn file_context_menu(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, f: &FileChange, at: Option<Oid>, staged: Option<bool>) {
    ui.set_min_width(220.0);
    let full = format!("{}/{}", tab.workdir(), f.path);
    // edit the file of the working directory (also from a commit: its current version)
    if std::path::Path::new(&full).is_file() {
        let (label, tip) = if staged.is_some() {
            ("Edit file", "Edit this file in FalconGit (Ctrl+S to save)")
        } else {
            ("Edit file (working copy)", "Edit the current version of this file in the working directory (Ctrl+S to save)")
        };
        if ui.button(RichText::new(format!("{} {label}", icon::PENCIL)).strong()).on_hover_text(tip).clicked() {
            super::editor::open(tab, cx, f.path.clone());
            ui.close();
        }
        ui.separator();
    }
    match staged {
        Some(false) => {
            if ui.button("Stage file").clicked() {
                tab.stage_files(cx.jobs, vec![f.path.clone()]);
                ui.close();
            }
            if ui.button(format!("{} Discard changes", icon::TRASH)).clicked() {
                tab.dialog = Some(TabDialog::Confirm {
                    title: "Discard changes".into(),
                    text: format!("Discard all changes to {}? (Ctrl+Z to undo)", f.path),
                    action: ConfirmAction::Discard(vec![f.clone()]),
                });
                ui.close();
            }
            if ui.button("Stash file").clicked() {
                tab.dialog = Some(TabDialog::Stash { message: String::new(), keep_index: false, paths: vec![f.path.clone()] });
                ui.close();
            }
            ui.menu_button("Ignore", |ui| {
                let name = widgets::file_name(&f.path).to_string();
                let ext = name.rsplit_once('.').map(|x| x.1.to_string());
                let dir = widgets::parent_dir(&f.path).to_string();
                let mut opts = vec![(format!("Ignore '{}'", f.path), format!("/{}", f.path))];
                if let Some(e) = ext {
                    opts.push((format!("Ignore all '.{e}' files"), format!("*.{e}")));
                }
                if !dir.is_empty() {
                    opts.push((format!("Ignore '{dir}/'"), format!("/{dir}/")));
                }
                for (label, pat) in opts {
                    if ui.button(label).clicked() {
                        tab.op(cx.jobs, "Ignore", move |r, _| {
                            crate::git::status::ignore_pattern(r, &pat)?;
                            Ok(crate::tab::Done::msg(format!("Added {pat} to .gitignore")))
                        });
                        ui.close();
                    }
                }
            });
        }
        Some(true) => {
            if ui.button("Unstage file").clicked() {
                tab.unstage_files(cx.jobs, vec![f.path.clone()]);
                ui.close();
            }
        }
        None => {
            if let Some(oid) = at {
                if ui.button("Reset file to this commit").on_hover_text("Restores the file content of this commit into the working directory and index").clicked() {
                    let p = f.path.clone();
                    tab.op(cx.jobs, "Checkout file", move |r, _| {
                        crate::git::ops::checkout_file_at(r, oid, &p)?;
                        Ok(crate::tab::Done::msg(format!("Restored {p} from {}", &oid.to_string()[..7])))
                    });
                    ui.close();
                }
            }
        }
    }
    ui.separator();
    if ui.button(format!("{} File history", icon::HISTORY)).clicked() {
        super::blame_view::open_history(tab, cx, f.path.clone());
        ui.close();
    }
    if f.kind != ChangeKind::Deleted && ui.button(format!("{} Blame", icon::BLAME)).clicked() {
        super::blame_view::open_blame(tab, cx, f.path.clone(), at);
        ui.close();
    }
    if ui.button("Open in external editor").clicked() {
        let editor = cx.settings.external_editor.clone();
        let wd = tab.workdir();
        if editor.trim().is_empty() {
            cx.actions.push(Action::OpenInExplorer(full.clone()));
        } else if let Err(e) = crate::git::cli::launch_template(&editor, &wd, &[("file", &full)]) {
            cx.toasts.error(format!("Cannot launch editor: {e}"));
        }
        ui.close();
    }
    if !cx.settings.external_diff.trim().is_empty() && ui.button("Open in external diff tool").clicked() {
        launch_external_diff(tab, cx, f, at, staged);
        ui.close();
    }
    if ui.button(format!("{} Show in folder", icon::FOLDER)).clicked() {
        let dir = std::path::Path::new(&full).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or(full.clone());
        cx.actions.push(Action::OpenInExplorer(dir));
        ui.close();
    }
    if ui.button(format!("{} Copy file path", icon::COPY)).clicked() {
        ui.ctx().copy_text(f.path.clone());
        ui.close();
    }
}

fn launch_external_diff(tab: &RepoTab, cx: &mut Ctx, f: &FileChange, at: Option<Oid>, staged: Option<bool>) {
    let tmp = std::env::temp_dir().join("falcongit-diff");
    let _ = std::fs::create_dir_all(&tmp);
    let res = (|| -> anyhow::Result<()> {
        let repo = git2::Repository::open(&tab.path)?;
        let name = widgets::file_name(&f.path);
        let (old, new): (Vec<u8>, String) = match (at, staged) {
            (Some(oid), _) => {
                let parent = repo.find_commit(oid)?.parent_id(0).ok();
                let old = parent.and_then(|p| crate::git::diff::file_at(&repo, Some(p), f.old_path.as_deref().unwrap_or(&f.path)).ok()).unwrap_or_default();
                let newc = crate::git::diff::file_at(&repo, Some(oid), &f.path).unwrap_or_default();
                let np = tmp.join(format!("new_{name}"));
                std::fs::write(&np, newc)?;
                (old, np.to_string_lossy().to_string())
            }
            _ => {
                let head = repo.head().ok().and_then(|h| h.target());
                let old = head.and_then(|h| crate::git::diff::file_at(&repo, Some(h), &f.path).ok()).unwrap_or_default();
                (old, format!("{}/{}", tab.workdir(), f.path))
            }
        };
        let op = tmp.join(format!("old_{name}"));
        std::fs::write(&op, old)?;
        crate::git::cli::launch_template(&cx.settings.external_diff, &tab.workdir(), &[("local", &op.to_string_lossy()), ("remote", &new)])?;
        Ok(())
    })();
    if let Err(e) = res {
        cx.toasts.error(format!("External diff failed: {e}"));
    }
}

fn is_open(tab: &RepoTab, path: &str, src: &DiffSource) -> bool {
    matches!(&tab.view, CenterView::Diff(d) if d.path == path && &d.source == src)
}

enum TreeItem {
    Dir { depth: usize, name: String, key: String, collapsed: bool, files: Vec<String> },
    File { depth: usize, idx: usize },
}

/// Flattens files into visible tree rows, honouring collapsed folders.
fn tree_items(files: &[FileChange], list: &str, collapsed: &std::collections::HashSet<String>) -> Vec<TreeItem> {
    let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
    let mut out = Vec::new();
    let mut skip: Option<usize> = None;
    for (depth, name, full, leaf, idx) in widgets::path_tree(&paths) {
        if let Some(d) = skip {
            if depth > d {
                continue;
            }
            skip = None;
        }
        if leaf {
            out.push(TreeItem::File { depth, idx });
        } else {
            let key = format!("{list}:{full}");
            let is_collapsed = collapsed.contains(&key);
            let prefix = format!("{full}/");
            let dir_files: Vec<String> = files.iter().filter(|f| f.path.starts_with(&prefix)).map(|f| f.path.clone()).collect();
            out.push(TreeItem::Dir { depth, name, key, collapsed: is_collapsed, files: dir_files });
            if is_collapsed {
                skip = Some(depth);
            }
        }
    }
    out
}

/// Folder row of a file tree. Returns the response (click toggles).
fn dir_row(ui: &mut Ui, depth: usize, name: &str, collapsed: bool, count: usize, pal: &crate::theme::Palette) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect.shrink2(Vec2::new(4.0, 1.0)), CornerRadius::same(5), pal.hover);
    }
    let x = rect.left() + 12.0 + depth as f32 * 14.0;
    let cy = rect.center().y;
    ui.painter().text(egui::pos2(x, cy), Align2::CENTER_CENTER, if collapsed { icon::CHEVRON } else { icon::EXPAND }, FontId::proportional(14.0), pal.text_weak);
    ui.painter().text(egui::pos2(x + 17.0, cy), Align2::CENTER_CENTER, if collapsed { icon::FOLDER } else { icon::FOLDER_OPEN }, FontId::proportional(15.0), pal.text_weak);
    let tr = egui::Rect::from_min_max(egui::pos2(x + 29.0, rect.top()), egui::pos2(rect.right() - 30.0, rect.bottom()));
    ui.painter().with_clip_rect(tr).text(egui::pos2(tr.left(), cy), Align2::LEFT_CENTER, name, FontId::proportional(13.5), pal.text);
    ui.painter().text(rect.right_center() - Vec2::new(10.0, 0.0), Align2::RIGHT_CENTER, count.to_string(), FontId::proportional(11.0), pal.text_weak);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn toggle_dir(tab: &mut RepoTab, key: &str) {
    if !tab.collapsed_dirs.remove(key) {
        tab.collapsed_dirs.insert(key.to_string());
    }
}

/// "Expand all / Collapse all" for a list.
fn set_all_dirs(tab: &mut RepoTab, files: &[FileChange], list: &str, collapse: bool) {
    let prefix = format!("{list}:");
    tab.collapsed_dirs.retain(|k| !k.starts_with(&prefix));
    if collapse {
        for f in files {
            let mut p = f.path.as_str();
            while let Some(i) = p.rfind('/') {
                p = &p[..i];
                tab.collapsed_dirs.insert(format!("{list}:{p}"));
            }
        }
    }
}

/// Header with change counts, Path | Tree switch and (optionally) "View all files".
fn files_toolbar(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, files: &[FileChange], list: &str, view_all: bool) {
    let pal = cx.pal;
    let hide = cx.settings.ignore_whitespace;
    let n_noise = files.iter().filter(|f| f.noise.is_some()).count();
    let count = |k: &[ChangeKind]| files.iter().filter(|f| !(hide && f.noise.is_some()) && k.contains(&f.kind)).count();
    let modified = count(&[ChangeKind::Modified, ChangeKind::Renamed, ChangeKind::Typechange, ChangeKind::Conflicted]);
    let added = count(&[ChangeKind::Added, ChangeKind::Untracked, ChangeKind::Copied]);
    let deleted = count(&[ChangeKind::Deleted]);
    egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            if modified > 0 {
                widgets::count_pill(ui, icon::PENCIL, &format!("{modified} modified"), widgets::change_color(ChangeKind::Modified, &pal), &pal);
            }
            if added > 0 {
                widgets::count_pill(ui, icon::PLUS, &format!("{added} added"), pal.success, &pal);
            }
            if deleted > 0 {
                widgets::count_pill(ui, icon::MINUS, &format!("{deleted} deleted"), pal.error, &pal);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ignore_ws_toggle(ui, cx, n_noise, false) {
                    tab.needs_diff_reload = true;
                }
            });
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            let mut tree = cx.settings.file_tree_view;
            if widgets::segmented(ui, &mut tree, &[(false, icon::LOG, "Path"), (true, icon::WORKTREE, "Tree")], &pal) {
                cx.settings.file_tree_view = tree;
            }
            if view_all {
                ui.add_space(6.0);
                ui.checkbox(&mut cx.settings.view_all_files, "View all files");
            }
            if cx.settings.file_tree_view {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::small_icon_button(ui, icon::UP, "Collapse all folders").clicked() {
                        set_all_dirs(tab, files, list, true);
                    }
                    if widgets::small_icon_button(ui, icon::DOWN, "Expand all folders").clicked() {
                        set_all_dirs(tab, files, list, false);
                    }
                });
            }
        });
    });
}

/// "Ignore whitespace" switch shared by the file lists and the diff view. Returns true when toggled.
pub fn ignore_ws_toggle(ui: &mut Ui, cx: &mut Ctx, n_noise: usize, compact: bool) -> bool {
    let pal = cx.pal;
    let on = cx.settings.ignore_whitespace;
    let ic = if on { icon::EYE_OFF } else { icon::EYE };
    let mut label = if compact { ic.to_string() } else { format!("{ic} Ignore whitespace") };
    if n_noise > 0 {
        label.push_str(&format!(" · {n_noise}"));
    }
    let (fill, stroke, color) = if on { (pal.accent.gamma_multiply(0.25), pal.accent.gamma_multiply(0.8), pal.text) } else { (pal.panel_alt, pal.border, pal.text_weak) };
    let tip = format!(
        "{}\n\nHides the files whose only changes are whitespace, line endings (CRLF / LF) or the file mode, and ignores whitespace in diffs.{}",
        if on { "Whitespace is ignored (click to show everything)" } else { "Click to ignore whitespace" },
        if n_noise > 0 { format!("\n{n_noise} file(s) here only change whitespace / line endings / mode.") } else { String::new() }
    );
    let r = ui.add(egui::Button::new(RichText::new(label).size(11.5).color(color)).fill(fill).stroke(egui::Stroke::new(1.0, stroke)).corner_radius(CornerRadius::same(5))).on_hover_text(tip);
    if r.clicked() {
        cx.settings.ignore_whitespace = !on;
        return true;
    }
    false
}

/// Splits `files` into (shown, hidden) according to the "Ignore whitespace" switch.
fn split_noise(files: &[FileChange], hide: bool) -> (Vec<FileChange>, Vec<FileChange>) {
    if !hide {
        return (files.to_vec(), Vec::new());
    }
    files.iter().cloned().partition(|f| f.noise.is_none())
}

/// Row summarising the files hidden by "Ignore whitespace". `staged`: Some for WIP lists.
fn hidden_row(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, hidden: &[FileChange], staged: Option<bool>) {
    if hidden.is_empty() {
        return;
    }
    let pal = cx.pal;
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect.shrink2(Vec2::new(4.0, 1.0)), CornerRadius::same(5), pal.hover);
    }
    let eol = hidden.iter().filter(|f| f.noise.is_some_and(|n| n.eol)).count();
    let mode = hidden.iter().filter(|f| f.noise.is_some_and(|n| n.mode)).count();
    let mut what = Vec::new();
    if eol > 0 {
        what.push(format!("{eol} line endings"));
    }
    if mode > 0 {
        what.push(format!("{mode} mode"));
    }
    let text = format!("{}  {} file(s) hidden — whitespace / line endings / mode only", icon::EYE_OFF, hidden.len());
    ui.painter().with_clip_rect(rect.shrink2(Vec2::new(8.0, 0.0))).text(rect.left_center() + Vec2::new(14.0, 0.0), Align2::LEFT_CENTER, text, FontId::proportional(12.0), pal.text_weak);
    let detail = if what.is_empty() { String::new() } else { format!(" ({})", what.join(", ")) };
    let resp = resp
        .on_hover_text(format!("{} file(s) only change whitespace, line endings or the file mode{detail}.\nClick to show them (turns off \"Ignore whitespace\"). Right-click for actions.", hidden.len()))
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        cx.settings.ignore_whitespace = false;
        tab.needs_diff_reload = true;
    }
    let files = hidden.to_vec();
    resp.context_menu(|ui| {
        if ui.button(format!("{} Show them", icon::EYE)).clicked() {
            cx.settings.ignore_whitespace = false;
            tab.needs_diff_reload = true;
            ui.close();
        }
        let paths: Vec<String> = files.iter().map(|f| f.path.clone()).collect();
        match staged {
            Some(false) => {
                if ui.button(format!("Stage these {} file(s)", files.len())).clicked() {
                    tab.stage_files(cx.jobs, paths.clone());
                    ui.close();
                }
                if ui.button(format!("{} Discard these {} file(s)…", icon::TRASH, files.len())).on_hover_text("Restore them from the index (drops the whitespace / line-ending / mode changes)").clicked() {
                    tab.dialog = Some(TabDialog::Confirm {
                        title: "Discard whitespace-only changes".into(),
                        text: format!("Discard the whitespace / line-ending / mode changes of {} file(s)?", files.len()),
                        action: ConfirmAction::Discard(files.clone()),
                    });
                    ui.close();
                }
            }
            Some(true) => {
                if ui.button(format!("Unstage these {} file(s)", files.len())).clicked() {
                    tab.unstage_files(cx.jobs, paths.clone());
                    ui.close();
                }
            }
            None => {}
        }
        if ui.button(format!("{} Copy their paths", icon::COPY)).clicked() {
            ui.ctx().copy_text(paths.join("\n"));
            ui.close();
        }
    });
}

fn file_list(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, files: &[FileChange], src: DiffSource, at: Option<Oid>) {
    let (files, hidden) = split_noise(files, cx.settings.ignore_whitespace);
    let files = &files[..];
    let list = if at.is_some() { "c" } else { "r" };
    let open_file = |tab: &mut RepoTab, cx: &mut Ctx, f: &FileChange| {
        if f.kind == ChangeKind::Unchanged {
            super::blame_view::open_file(tab, cx, f.path.clone(), at);
        } else {
            tab.open_diff(src.clone(), f, false, cx.settings, cx.jobs);
        }
    };
    if cx.settings.file_tree_view {
        let items = tree_items(files, list, &tab.collapsed_dirs);
        for it in items {
            match it {
                TreeItem::Dir { depth, name, key, collapsed, files: dir_files } => {
                    if dir_row(ui, depth, &name, collapsed, dir_files.len(), &cx.pal).clicked() {
                        toggle_dir(tab, &key);
                    }
                }
                TreeItem::File { depth, idx } => {
                    let f = &files[idx];
                    let (resp, _) = file_row(ui, f, is_open(tab, &f.path, &src), cx, Some(depth), None);
                    if resp.clicked() {
                        open_file(tab, cx, f);
                    }
                    let f2 = f.clone();
                    resp.context_menu(|ui| file_context_menu(tab, ui, cx, &f2, at, None));
                }
            }
        }
    } else {
        for f in files {
            let (resp, _) = file_row(ui, f, is_open(tab, &f.path, &src), cx, None, None);
            if resp.clicked() {
                open_file(tab, cx, f);
            }
            let f2 = f.clone();
            resp.context_menu(|ui| file_context_menu(tab, ui, cx, &f2, at, None));
        }
    }
    hidden_row(tab, ui, cx, &hidden, None);
}

fn commit(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, oid: Oid) {
    let pal = cx.pal;
    tab.ensure_details(oid, cx.jobs);
    let Some(d) = tab.details.get(&oid).cloned() else {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| ui.spinner());
        return;
    };
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        egui::Frame::new().inner_margin(egui::Margin::same(10)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("commit:").color(pal.text_weak));
                if ui.add(egui::Label::new(RichText::new(&oid.to_string()[..10]).monospace()).sense(Sense::click())).on_hover_text("Click to copy full SHA").clicked() {
                    ui.ctx().copy_text(oid.to_string());
                    cx.toasts.info("SHA copied");
                }
                if tab.graph.stash_oids.contains(&oid) {
                    ui.label(RichText::new("stash").color(pal.warn));
                }
                if d.signature.is_some() {
                    ui.label(RichText::new(format!("{} signed", icon::LOCK)).color(pal.success)).on_hover_text(d.signature.clone().unwrap_or_default());
                }
            });
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(&d.summary).font(crate::theme::medium(15.5))).wrap());
            if !d.body.is_empty() {
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(&d.body).color(pal.text)).wrap());
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                avatar(ui, 30.0, &d.author, &d.author_email);
                ui.vertical(|ui| {
                    ui.label(RichText::new(&d.author).strong());
                    ui.label(RichText::new(format!("authored {}", widgets::full_time(d.author_time, d.author_offset))).size(11.0).color(pal.text_weak));
                });
            });
            if d.committer_email != d.author_email || d.committer != d.author {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    avatar(ui, 24.0, &d.committer, &d.committer_email);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&d.committer).size(12.0));
                        ui.label(RichText::new(format!("committed {}", widgets::full_time(d.committer_time, d.committer_offset))).size(11.0).color(pal.text_weak));
                    });
                });
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(if d.parents.len() > 1 { "parents:" } else { "parent:" }).color(pal.text_weak));
                for p in &d.parents {
                    if ui.link(RichText::new(&p.to_string()[..7]).monospace()).clicked() {
                        let p = *p;
                        tab.select_commit(p, cx.jobs);
                        if let Some(&r) = tab.graph.index.get(&p) {
                            tab.graph_ui.scroll_to_row = Some(r);
                        }
                    }
                }
            });
            ui.add_space(8.0);
            ui.separator();
            ui.horizontal(|ui| {
                let adds: usize = d.files.iter().map(|f| f.additions).sum();
                let dels: usize = d.files.iter().map(|f| f.deletions).sum();
                ui.label(RichText::new(format!("{} changed file(s)", d.files.len())).strong());
                ui.label(RichText::new(format!("+{adds}")).color(pal.success).size(11.5));
                ui.label(RichText::new(format!("-{dels}")).color(pal.error).size(11.5));
            });
        });
        let changed_files = d.files.clone();
        files_toolbar(tab, ui, cx, &changed_files, "c", true);
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut files = d.files.clone();
        if cx.settings.view_all_files {
            tab.ensure_all_files(oid, cx.jobs);
            match &tab.all_files {
                Some((o, all)) if *o == oid => {
                    let changed: std::collections::HashSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
                    let extra: Vec<FileChange> = all
                        .iter()
                        .filter(|p| !changed.contains(p.as_str()))
                        .map(|p| FileChange::new(p.clone(), None, ChangeKind::Unchanged))
                        .collect();
                    files.extend(extra);
                }
                _ => {
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.spinner();
                    });
                }
            }
        }
        file_list(tab, ui, cx, &files, DiffSource::Commit(oid), Some(oid));
    });
}

fn compare(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, a: Oid, b: Oid) {
    let pal = cx.pal;
    egui::Frame::new().inner_margin(egui::Margin::same(10)).show(ui, |ui| {
        ui.label(RichText::new("Comparing").strong());
        ui.horizontal(|ui| {
            ui.monospace(&a.to_string()[..7]);
            ui.label("→");
            ui.monospace(&b.to_string()[..7]);
        });
        ui.label(RichText::new("Ctrl/Shift+click another commit to change the comparison").size(11.0).color(pal.text_weak));
    });
    ui.separator();
    match tab.compare_files.clone() {
        Some((x, y, files)) if x == a && y == b => {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                file_list(tab, ui, cx, &files, DiffSource::Range(a, b), None);
            });
        }
        _ => {
            ui.vertical_centered(|ui| ui.spinner());
        }
    }
}

fn wip(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx) {
    let pal = cx.pal;
    let n_unstaged = tab.status.unstaged.len();
    let n_staged = tab.status.staged.len();
    let n_conf = tab.status.conflicted.len();

    egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} file change(s) on", tab.status.total())).color(pal.text_weak));
            ui.label(RichText::new(tab.head_branch().unwrap_or("detached HEAD")).strong());
        });
    });
    let all_wip: Vec<FileChange> = tab.status.unstaged.iter().chain(tab.status.staged.iter()).cloned().collect();
    files_toolbar(tab, ui, cx, &all_wip, "w", false);

    egui::Panel::bottom(egui::Id::unique(("commit_box", tab.id)))
        .frame(egui::Frame::new().stroke(egui::Stroke::new(1.0, pal.border)))
        .show(ui, |ui| commit_box(tab, ui, cx));
    {
        egui::ScrollArea::vertical().id_salt("wip_lists").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if n_conf > 0 {
                list_header(ui, &format!("{} Conflicted files ({n_conf})", icon::WARN), None, &pal);
                let files = tab.status.conflicted.clone();
                for f in &files {
                    let (resp, clicked) = file_row(ui, f, matches!(&tab.view, CenterView::Merge(m) if m.path == f.path), cx, None, Some(("Resolve", "Open merge tool")));
                    if resp.clicked() || clicked {
                        super::merge_tool::open(tab, cx, f.path.clone());
                    }
                    let p = f.path.clone();
                    resp.context_menu(|ui| {
                        let (ours, theirs) = side_names(ui, tab);
                        if ui.button("Open merge tool").clicked() {
                            super::merge_tool::open(tab, cx, p.clone());
                            ui.close();
                        }
                        if std::path::Path::new(&format!("{}/{p}", tab.workdir())).is_file()
                            && ui.button(format!("{} Edit file", icon::PENCIL)).on_hover_text("Edit the file with its conflict markers by hand (Ctrl+S to save)").clicked()
                        {
                            super::editor::open(tab, cx, p.clone());
                            ui.close();
                        }
                        if ui.button(format!("Take {ours}")).clicked() {
                            let p2 = p.clone();
                            tab.op(cx.jobs, "Resolve (ours)", move |r, _| {
                                crate::git::ops::resolve_take_side(r, &p2, true)?;
                                Ok(crate::tab::Done::msg(format!("Resolved {p2} with the current branch version")))
                            });
                            ui.close();
                        }
                        if ui.button(format!("Take {theirs}")).clicked() {
                            let p2 = p.clone();
                            tab.op(cx.jobs, "Resolve (theirs)", move |r, _| {
                                crate::git::ops::resolve_take_side(r, &p2, false)?;
                                Ok(crate::tab::Done::msg(format!("Resolved {p2} with the incoming version")))
                            });
                            ui.close();
                        }
                        if ui.button("Mark as resolved (stage working copy)").clicked() {
                            tab.stage_files(cx.jobs, vec![p.clone()]);
                            ui.close();
                        }
                        if !cx.settings.external_merge.trim().is_empty() && ui.button("Open in external merge tool").clicked() {
                            let full = format!("{}/{}", tab.workdir(), p);
                            if let Err(e) = crate::git::cli::launch_template(&cx.settings.external_merge, &tab.workdir(), &[("merged", &full)]) {
                                cx.toasts.error(format!("Cannot launch merge tool: {e}"));
                            }
                            ui.close();
                        }
                    });
                }
                ui.add_space(6.0);
            }
            // unstaged
            let hide = cx.settings.ignore_whitespace;
            let (files, hidden) = split_noise(&tab.status.unstaged, hide);
            let mut stage_all = false;
            let title = if hidden.is_empty() { format!("Unstaged Files ({n_unstaged})") } else { format!("Unstaged Files ({} · {} hidden)", files.len(), hidden.len()) };
            list_header(ui, &title, Some((if hidden.is_empty() { "Stage all changes" } else { "Stage visible files" }, &mut stage_all)), &pal);
            if stage_all {
                if hidden.is_empty() {
                    tab.stage_all(cx.jobs);
                } else {
                    tab.stage_files(cx.jobs, files.iter().map(|f| f.path.clone()).collect());
                }
            }
            staged_list(tab, ui, cx, &files, false);
            hidden_row(tab, ui, cx, &hidden, Some(false));
            ui.add_space(8.0);
            let (files, hidden) = split_noise(&tab.status.staged, hide);
            let mut unstage_all = false;
            let title = if hidden.is_empty() { format!("Staged Files ({n_staged})") } else { format!("Staged Files ({} · {} hidden)", files.len(), hidden.len()) };
            list_header(ui, &title, Some((if hidden.is_empty() { "Unstage all changes" } else { "Unstage visible files" }, &mut unstage_all)), &pal);
            if unstage_all {
                if hidden.is_empty() {
                    tab.unstage_all(cx.jobs);
                } else {
                    tab.unstage_files(cx.jobs, files.iter().map(|f| f.path.clone()).collect());
                }
            }
            staged_list(tab, ui, cx, &files, true);
            hidden_row(tab, ui, cx, &hidden, Some(true));
        });
    }
}

fn staged_list(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, files: &[FileChange], staged: bool) {
    let src = if staged { DiffSource::Staged } else { DiffSource::Unstaged };
    let btn = if staged { ("Unstage File", "Unstage this file") } else { ("Stage File", "Stage this file") };
    let render = |tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, f: &FileChange, depth: Option<usize>| {
        let (resp, clicked) = file_row(ui, f, is_open(tab, &f.path, &src), cx, depth, Some(btn));
        if clicked {
            if staged {
                tab.unstage_files(cx.jobs, vec![f.path.clone()]);
            } else {
                tab.stage_files(cx.jobs, vec![f.path.clone()]);
            }
        } else if resp.clicked() {
            tab.open_diff(src.clone(), f, staged, cx.settings, cx.jobs);
        }
        if resp.double_clicked() {
            if staged {
                tab.unstage_files(cx.jobs, vec![f.path.clone()]);
            } else {
                tab.stage_files(cx.jobs, vec![f.path.clone()]);
            }
        }
        let f2 = f.clone();
        resp.context_menu(|ui| file_context_menu(tab, ui, cx, &f2, None, Some(staged)));
    };
    if cx.settings.file_tree_view {
        let list = if staged { "s" } else { "u" };
        for it in tree_items(files, list, &tab.collapsed_dirs) {
            match it {
                TreeItem::Dir { depth, name, key, collapsed, files: dir_files } => {
                    let r = dir_row(ui, depth, &name, collapsed, dir_files.len(), &cx.pal);
                    if r.clicked() {
                        toggle_dir(tab, &key);
                    }
                    r.context_menu(|ui| {
                        if ui.button(if staged { "Unstage folder" } else { "Stage folder" }).clicked() {
                            if staged {
                                tab.unstage_files(cx.jobs, dir_files.clone());
                            } else {
                                tab.stage_files(cx.jobs, dir_files.clone());
                            }
                            ui.close();
                        }
                    });
                }
                TreeItem::File { depth, idx } => render(tab, ui, cx, &files[idx], Some(depth)),
            }
        }
    } else {
        for f in files {
            render(tab, ui, cx, f, None);
        }
    }
}

fn list_header(ui: &mut Ui, title: &str, button: Option<(&str, &mut bool)>, pal: &crate::theme::Palette) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, pal.panel_alt);
    ui.painter().text(rect.left_center() + Vec2::new(12.0, 0.0), Align2::LEFT_CENTER, title, crate::theme::medium(13.0), pal.text);
    if let Some((label, clicked)) = button {
        let br = egui::Rect::from_min_size(rect.right_top() + Vec2::new(-150.0, 4.0), Vec2::new(142.0, 24.0));
        let resp = ui.put(br, egui::Button::new(RichText::new(label).size(12.0)).fill(pal.accent.gamma_multiply(0.22)).stroke(egui::Stroke::new(1.0, pal.accent.gamma_multiply(0.6))));
        if resp.clicked() {
            *clicked = true;
        }
    }
}

fn commit_box(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx) {
    let pal = cx.pal;
    egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Commit").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let had = tab.amend;
                if ui.checkbox(&mut tab.amend, "Amend").on_hover_text("Amend the previous commit").changed() && tab.amend && !had && tab.commit_summary.is_empty() {
                    tab.prefill_amend();
                }
            });
        });
        let limit = cx.settings.commit_summary_limit;
        let len = tab.commit_summary.chars().count();
        let resp = ui.add(
            egui::TextEdit::singleline(&mut tab.commit_summary)
                .id(egui::Id::unique("commit_summary"))
                .hint_text("Summary")
                .desired_width(ui.available_width() - 40.0)
                .char_limit(1000),
        );
        let rect = resp.rect;
        let color = if len > limit { pal.error } else { pal.text_weak };
        ui.painter().text(rect.right_center() + Vec2::new(18.0, 0.0), Align2::CENTER_CENTER, format!("{}", limit as i64 - len as i64), FontId::proportional(11.0), color);
        ui.add(
            egui::TextEdit::multiline(&mut tab.commit_body)
                .hint_text("Description")
                .desired_rows(4)
                .desired_width(ui.available_width()),
        );
        let (cmd_enter, shift) = ui.input(|i| (i.modifiers.command && i.key_pressed(egui::Key::Enter), i.modifiers.shift));
        let n = tab.status.staged.len();
        let state_active = tab.info.as_ref().map(|i| i.state != crate::git::RepoOpState::Clean).unwrap_or(false);
        let can = (!tab.commit_summary.trim().is_empty()) && (n > 0 || tab.amend || state_active) && tab.status.conflicted.is_empty();

        // push after commit
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let push_on = cx.settings.push_after_commit;
            let mut on = push_on;
            let tip = "Push the branch as soon as the commit is done (Ctrl+Shift+Enter commits and pushes once, whatever this switch)";
            if widgets::toggle_switch(ui, &mut on, "Push after commit", &pal).on_hover_text(tip).changed() {
                cx.settings.push_after_commit = on;
            }
            if on {
                let info = tab.info.as_ref();
                let (text, color) = match info.and_then(|i| i.head_branch_info().filter(|_| !i.detached)) {
                    Some(b) => match &b.upstream {
                        Some(u) => (format!("→ {u}"), pal.text_weak),
                        None if info.is_some_and(|i| i.remotes.is_empty()) => ("no remote configured".to_string(), pal.warn),
                        None => ("→ choose a remote branch".to_string(), pal.text_weak),
                    },
                    None => ("detached HEAD: nothing to push".to_string(), pal.warn),
                };
                ui.add(egui::Label::new(RichText::new(text).color(color).size(11.5)).truncate());
            }
        });
        let push = cx.settings.push_after_commit;
        let label = if tab.amend {
            if push { "Amend previous commit & push".to_string() } else { "Amend previous commit".to_string() }
        } else if n == 0 {
            "Stage files to commit".to_string()
        } else {
            let files = format!("{n} file{}", if n == 1 { "" } else { "s" });
            if push { format!("Commit {files} & push") } else { format!("Commit changes to {files}") }
        };
        ui.add_space(4.0);
        let icon_label = if push && (n > 0 || tab.amend) { format!("{} {label}", widgets::icon::PUSH) } else { label };
        let btn = egui::Button::new(RichText::new(icon_label).strong().color(if can { egui::Color32::WHITE } else { pal.text_weak }))
            .fill(if can { pal.accent } else { pal.panel_alt })
            .min_size(Vec2::new(ui.available_width(), 30.0));
        let keys = if push { "Ctrl+Enter" } else { "Ctrl+Enter · Ctrl+Shift+Enter: commit and push" };
        if (ui.add_enabled(can, btn).on_hover_text(keys).clicked() || (cmd_enter && can)) && !tab.is_busy() {
            tab.commit(cx.jobs, cx.settings, push || (cmd_enter && shift), false);
        }
        if n == 0 && !tab.status.unstaged.is_empty() && !tab.amend {
            ui.add_space(2.0);
            let label = if push { "Stage all, commit & push" } else { "Stage all & commit" };
            if ui.add(egui::Button::new(label).min_size(Vec2::new(ui.available_width(), 22.0))).clicked() && !tab.commit_summary.trim().is_empty() {
                tab.commit(cx.jobs, cx.settings, push, true);
            }
        }
        if cx.settings.identity_for(&tab.path).is_none() && tab.info.as_ref().map(|i| !i.has_identity).unwrap_or(false) {
            ui.label(RichText::new("\u{f1083} No Git identity: set a name and e-mail in Preferences > Profiles").color(pal.warn).size(11.0));
        }
        let _ = Some(Selection::Wip);
    });
}

/// "main (current branch)" / "feature/x (incoming)" for the conflict menu, cached for a moment.
fn side_names(ui: &Ui, tab: &RepoTab) -> (String, String) {
    let id = egui::Id::unique(("conflict_side_names", tab.id));
    let now = ui.input(|i| i.time);
    if let Some((t, names)) = ui.data(|d| d.get_temp::<(f64, (String, String))>(id)) {
        if now - t < 2.0 {
            return names;
        }
    }
    let names = git2::Repository::open(&tab.path)
        .map(|r| crate::git::ops::merge_sides(&r))
        .map(|(o, t)| {
            let ours = if o.name.is_empty() { tab.head_branch().unwrap_or("HEAD").to_string() } else { o.name };
            let theirs = if t.name.is_empty() { "incoming".to_string() } else { t.name };
            (format!("{ours} ({})", o.role), format!("{theirs} ({})", t.role))
        })
        .unwrap_or_else(|_| ("current branch".into(), "incoming".into()));
    ui.data_mut(|d| d.insert_temp(id, (now, names.clone())));
    names
}
