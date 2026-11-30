//! Shared widgets and helpers.

use crate::app::{ToastKind, Toasts};
use crate::git::ChangeKind;
use crate::settings::DateStyle;
use crate::theme::{self, Palette};
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

pub mod icon {
    pub const UNDO: &str = "⟲";
    pub const REDO: &str = "⟳";
    pub const PULL: &str = "⬇";
    pub const PUSH: &str = "⬆";
    pub const BRANCH: &str = "🌿";
    pub const STASH: &str = "📥";
    pub const POP: &str = "📤";
    pub const TERMINAL: &str = "🖥";
    pub const SEARCH: &str = "🔍";
    pub const SETTINGS: &str = "⛭";
    pub const FOLDER: &str = "🗁";
    pub const COMPUTER: &str = "💻";
    pub const CLOUD: &str = "☁";
    pub const TAG: &str = "🏷";
    pub const CHECK: &str = "✔";
    pub const CROSS: &str = "✖";
    pub const PLUS: &str = "➕";
    pub const MINUS: &str = "➖";
    pub const FETCH: &str = "🔄";
    pub const PR: &str = "⤴";
    pub const ISSUE: &str = "⊙";
    pub const SUBMODULE: &str = "📦";
    pub const WORKTREE: &str = "🌲";
    pub const WARN: &str = "⚠";
    pub const INFO: &str = "ℹ";
    pub const COPY: &str = "📋";
    pub const FILE: &str = "🗋";
    pub const HISTORY: &str = "🕘";
    pub const BLAME: &str = "👤";
    pub const MERGE: &str = "🔀";
    pub const EYE: &str = "👁";
    pub const LOCK: &str = "🔒";
    pub const PENCIL: &str = "✏";
    pub const COMMAND: &str = "⌘";
    pub const LINK: &str = "🔗";
    pub const TRASH: &str = "🗑";
    pub const STAR: &str = "★";
    pub const DOT: &str = "•";
}

pub fn relative_time(ts: i64) -> String {
    let now = chrono::Utc::now().timestamp();
    let d = now - ts;
    if d < 0 {
        return "in the future".into();
    }
    let (n, unit) = if d < 60 {
        return "just now".into();
    } else if d < 3600 {
        (d / 60, "minute")
    } else if d < 86400 {
        (d / 3600, "hour")
    } else if d < 86400 * 30 {
        (d / 86400, "day")
    } else if d < 86400 * 365 {
        (d / (86400 * 30), "month")
    } else {
        (d / (86400 * 365), "year")
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

pub fn absolute_time(ts: i64) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_opt(ts, 0) {
        chrono::LocalResult::Single(t) => t.format("%Y-%m-%d %H:%M").to_string(),
        _ => String::new(),
    }
}

pub fn format_time(ts: i64, style: DateStyle) -> String {
    match style {
        DateStyle::Relative => relative_time(ts),
        DateStyle::Absolute => absolute_time(ts),
        DateStyle::Iso => {
            use chrono::TimeZone;
            match chrono::Local.timestamp_opt(ts, 0) {
                chrono::LocalResult::Single(t) => t.to_rfc3339(),
                _ => String::new(),
            }
        }
    }
}

pub fn full_time(ts: i64, offset_min: i32) -> String {
    use chrono::TimeZone;
    let off = chrono::FixedOffset::east_opt(offset_min * 60).unwrap_or(chrono::FixedOffset::east_opt(0).unwrap());
    match off.timestamp_opt(ts, 0) {
        chrono::LocalResult::Single(t) => t.format("%a %d %b %Y %H:%M:%S %z").to_string(),
        _ => String::new(),
    }
}

pub fn paint_avatar(painter: &egui::Painter, center: Pos2, radius: f32, name: &str, email: &str) {
    let color = theme::avatar_color(if email.is_empty() { name } else { email });
    painter.circle_filled(center, radius, color);
    let text = theme::initials(name);
    painter.text(center, Align2::CENTER_CENTER, text, FontId::proportional(radius * 0.85), Color32::WHITE);
}

pub fn avatar(ui: &mut Ui, size: f32, name: &str, email: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_avatar(ui.painter(), rect.center(), size / 2.0, name, email);
    resp.on_hover_text(format!("{name} <{email}>"))
}

pub fn change_color(kind: ChangeKind, pal: &Palette) -> Color32 {
    match kind {
        ChangeKind::Added | ChangeKind::Untracked | ChangeKind::Copied => pal.success,
        ChangeKind::Deleted => pal.error,
        ChangeKind::Conflicted => pal.warn,
        ChangeKind::Renamed | ChangeKind::Typechange => Color32::from_rgb(0x5b, 0x9b, 0xf5),
        ChangeKind::Modified => Color32::from_rgb(0xe0, 0xa4, 0x3c),
    }
}

/// Small coloured badge with the change letter.
pub fn change_badge(ui: &mut Ui, kind: ChangeKind, pal: &Palette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::hover());
    let c = change_color(kind, pal);
    ui.painter().rect_filled(rect.shrink(1.0), CornerRadius::same(3), c.gamma_multiply(0.25));
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, kind.letter(), FontId::monospace(11.0), c);
}

/// GitKraken-like toolbar button: icon above a small label.
pub fn tool_button(ui: &mut Ui, icon: &str, label: &str, enabled: bool, pal: &Palette) -> Response {
    let size = Vec2::new(56.0, 44.0);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let hovered = resp.hovered() && enabled;
    if hovered {
        ui.painter().rect_filled(rect, CornerRadius::same(5), pal.hover.gamma_multiply(2.0));
    }
    let color = if enabled { pal.text } else { pal.text_weak.gamma_multiply(0.6) };
    ui.painter().text(rect.center_top() + Vec2::new(0.0, 14.0), Align2::CENTER_CENTER, icon, FontId::proportional(18.0), color);
    ui.painter().text(rect.center_bottom() - Vec2::new(0.0, 9.0), Align2::CENTER_CENTER, label, FontId::proportional(11.0), color);
    if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp }
}

pub fn icon_button(ui: &mut Ui, icon: &str, tooltip: &str) -> Response {
    ui.add(egui::Button::new(RichText::new(icon).size(14.0)).frame(false).min_size(Vec2::new(22.0, 20.0)))
        .on_hover_text(tooltip)
}

pub fn small_icon_button(ui: &mut Ui, icon: &str, tooltip: &str) -> Response {
    ui.add(egui::Button::new(RichText::new(icon).size(12.0)).small().frame(false)).on_hover_text(tooltip)
}

/// Collapsible section header used in the left panel.
pub fn section_header(ui: &mut Ui, title: &str, count: usize, collapsed: bool, pal: &Palette) -> Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::ZERO, pal.hover);
    }
    let arrow = if collapsed { "⏵" } else { "⏷" };
    ui.painter().text(rect.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, arrow, FontId::proportional(11.0), pal.text_weak);
    ui.painter().text(
        rect.left_center() + Vec2::new(22.0, 0.0),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(12.5),
        pal.text,
    );
    if count > 0 {
        ui.painter().text(rect.right_center() - Vec2::new(8.0, 0.0), Align2::RIGHT_CENTER, count.to_string(), FontId::proportional(11.5), pal.text_weak);
    }
    resp
}

/// Draws a rounded label ("pill") and returns its rect. Text is truncated to `max_w`.
pub fn paint_pill(painter: &egui::Painter, ui: &Ui, left_center: Pos2, text: &str, icon: &str, color: Color32, max_w: f32, bold: bool) -> Rect {
    let font = FontId::proportional(12.0);
    let label = if icon.is_empty() { text.to_string() } else { format!("{icon} {text}") };
    let galley = ui.fonts_mut(|f| f.layout_no_wrap(label.clone(), font.clone(), Color32::WHITE));
    let mut w = galley.size().x + 12.0;
    let truncated = w > max_w;
    if truncated {
        w = max_w.max(30.0);
    }
    let rect = Rect::from_min_size(Pos2::new(left_center.x, left_center.y - 9.0), Vec2::new(w, 18.0));
    painter.rect_filled(rect, CornerRadius::same(4), color.gamma_multiply(if bold { 1.0 } else { 0.85 }));
    if bold {
        painter.rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.5, Color32::WHITE.gamma_multiply(0.8)), StrokeKind::Inside);
    }
    let clip = painter.with_clip_rect(rect.shrink2(Vec2::new(5.0, 0.0)).intersect(painter.clip_rect()));
    clip.galley(Pos2::new(rect.left() + 6.0, rect.center().y - galley.size().y / 2.0), galley, Color32::WHITE);
    if truncated {
        painter.text(rect.right_center() - Vec2::new(4.0, 0.0), Align2::RIGHT_CENTER, "…", font, Color32::WHITE);
    }
    rect
}

pub fn show_toasts(toasts: &mut Toasts, ctx: &egui::Context, pal: &Palette) {
    if toasts.items.is_empty() {
        return;
    }
    let mut remove = None;
    egui::Area::new(egui::Id::new("toasts"))
        .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-16.0, -36.0))
        .order(egui::Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            ui.set_max_width(420.0);
            for (i, t) in toasts.items.iter().enumerate() {
                let (accent, ic) = match t.kind {
                    ToastKind::Info => (pal.accent, icon::INFO),
                    ToastKind::Success => (pal.success, icon::CHECK),
                    ToastKind::Warning => (pal.warn, icon::WARN),
                    ToastKind::Error => (pal.error, icon::CROSS),
                };
                let r = egui::Frame::new()
                    .fill(pal.panel_alt)
                    .stroke(Stroke::new(1.0, accent))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .shadow(egui::Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(80) })
                    .show(ui, |ui| {
                        ui.set_width(380.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(ic).color(accent).size(15.0));
                            ui.add(egui::Label::new(RichText::new(&t.text).color(pal.text)).wrap());
                        });
                    });
                if r.response.interact(Sense::click()).clicked() {
                    remove = Some(i);
                }
                ui.add_space(6.0);
            }
        });
    if let Some(i) = remove {
        toasts.items.remove(i);
    }
}

/// Text with ellipsis if it does not fit into `width`.
pub fn truncated_label(ui: &mut Ui, text: impl Into<RichText>, width: f32) -> Response {
    ui.add_sized(Vec2::new(width, 18.0), egui::Label::new(text.into()).truncate())
}

pub fn copy_to_clipboard(ui: &Ui, text: impl Into<String>) {
    ui.ctx().copy_text(text.into());
}

/// Builds a nested tree from slash separated paths: returns (depth, name, full path, is_leaf, index).
pub fn path_tree(paths: &[&str]) -> Vec<(usize, String, String, bool, usize)> {
    let mut idx: Vec<usize> = (0..paths.len()).collect();
    idx.sort_by(|a, b| paths[*a].cmp(paths[*b]));
    let mut out = Vec::new();
    let mut prev: Vec<&str> = Vec::new();
    for i in idx {
        let parts: Vec<&str> = paths[i].split('/').collect();
        let dirs = &parts[..parts.len() - 1];
        let mut common = 0;
        while common < dirs.len() && common < prev.len() && dirs[common] == prev[common] {
            common += 1;
        }
        for (d, name) in dirs.iter().enumerate().skip(common) {
            out.push((d, name.to_string(), dirs[..=d].join("/"), false, usize::MAX));
        }
        out.push((dirs.len(), parts[parts.len() - 1].to_string(), paths[i].to_string(), true, i));
        prev = dirs.to_vec();
    }
    out
}

pub fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub fn parent_dir(path: &str) -> &str {
    match path.rfind('/') {
        Some(i) => &path[..i],
        None => "",
    }
}
