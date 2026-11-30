//! Colours and egui visuals.

use egui::{Color32, CornerRadius, Stroke, Visuals};

/// Lane colours of the commit graph.
pub const LANES: [Color32; 10] = [
    Color32::from_rgb(0x15, 0xa0, 0xbf),
    Color32::from_rgb(0x06, 0x69, 0xf7),
    Color32::from_rgb(0x8e, 0x00, 0xc2),
    Color32::from_rgb(0xc5, 0x17, 0xb6),
    Color32::from_rgb(0xd9, 0x01, 0x71),
    Color32::from_rgb(0xcd, 0x01, 0x01),
    Color32::from_rgb(0xf2, 0x5d, 0x2e),
    Color32::from_rgb(0xf2, 0xca, 0x33),
    Color32::from_rgb(0x7b, 0xd9, 0x38),
    Color32::from_rgb(0x2e, 0xce, 0x9d),
];

pub fn lane_color(i: usize) -> Color32 {
    LANES[i % LANES.len()]
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color32,
    pub panel: Color32,
    pub panel_alt: Color32,
    pub header: Color32,
    pub border: Color32,
    pub text: Color32,
    pub text_weak: Color32,
    pub accent: Color32,
    pub selection: Color32,
    pub hover: Color32,
    pub add_bg: Color32,
    pub add_fg: Color32,
    pub add_strong: Color32,
    pub del_bg: Color32,
    pub del_fg: Color32,
    pub del_strong: Color32,
    pub warn: Color32,
    pub error: Color32,
    pub success: Color32,
    pub hunk_bg: Color32,
}

pub fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            dark,
            bg: Color32::from_rgb(0x1c, 0x1e, 0x24),
            panel: Color32::from_rgb(0x23, 0x26, 0x2e),
            panel_alt: Color32::from_rgb(0x2a, 0x2d, 0x36),
            header: Color32::from_rgb(0x17, 0x19, 0x1e),
            border: Color32::from_rgb(0x34, 0x38, 0x42),
            text: Color32::from_rgb(0xdd, 0xe1, 0xe8),
            text_weak: Color32::from_rgb(0x8a, 0x91, 0x9e),
            accent: Color32::from_rgb(0x1a, 0xbc, 0x9c),
            selection: Color32::from_rgba_unmultiplied(0x1a, 0xbc, 0x9c, 0x38),
            hover: Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 0x0c),
            add_bg: Color32::from_rgba_unmultiplied(0x2e, 0xa0, 0x43, 0x30),
            add_fg: Color32::from_rgb(0x8f, 0xe0, 0x9f),
            add_strong: Color32::from_rgba_unmultiplied(0x2e, 0xa0, 0x43, 0x70),
            del_bg: Color32::from_rgba_unmultiplied(0xf8, 0x51, 0x49, 0x2c),
            del_fg: Color32::from_rgb(0xff, 0xa1, 0x98),
            del_strong: Color32::from_rgba_unmultiplied(0xf8, 0x51, 0x49, 0x68),
            warn: Color32::from_rgb(0xf2, 0xb1, 0x33),
            error: Color32::from_rgb(0xef, 0x53, 0x50),
            success: Color32::from_rgb(0x4c, 0xc3, 0x6a),
            hunk_bg: Color32::from_rgb(0x2b, 0x31, 0x40),
        }
    } else {
        Palette {
            dark,
            bg: Color32::from_rgb(0xf6, 0xf7, 0xf9),
            panel: Color32::from_rgb(0xff, 0xff, 0xff),
            panel_alt: Color32::from_rgb(0xee, 0xf0, 0xf3),
            header: Color32::from_rgb(0xe4, 0xe7, 0xec),
            border: Color32::from_rgb(0xd3, 0xd7, 0xde),
            text: Color32::from_rgb(0x1f, 0x23, 0x28),
            text_weak: Color32::from_rgb(0x65, 0x6d, 0x76),
            accent: Color32::from_rgb(0x0f, 0x8f, 0x76),
            selection: Color32::from_rgba_unmultiplied(0x0f, 0x8f, 0x76, 0x30),
            hover: Color32::from_rgba_unmultiplied(0, 0, 0, 0x0a),
            add_bg: Color32::from_rgb(0xe6, 0xff, 0xec),
            add_fg: Color32::from_rgb(0x1a, 0x7f, 0x37),
            add_strong: Color32::from_rgb(0xab, 0xf2, 0xbc),
            del_bg: Color32::from_rgb(0xff, 0xeb, 0xe9),
            del_fg: Color32::from_rgb(0xcf, 0x22, 0x2e),
            del_strong: Color32::from_rgb(0xff, 0xc1, 0xbc),
            warn: Color32::from_rgb(0xbf, 0x87, 0x00),
            error: Color32::from_rgb(0xcf, 0x22, 0x2e),
            success: Color32::from_rgb(0x1a, 0x7f, 0x37),
            hunk_bg: Color32::from_rgb(0xdd, 0xf4, 0xff),
        }
    }
}

pub fn visuals(p: &Palette) -> Visuals {
    let mut v = if p.dark { Visuals::dark() } else { Visuals::light() };
    v.panel_fill = p.panel;
    v.window_fill = p.panel;
    v.extreme_bg_color = if p.dark { Color32::from_rgb(0x16, 0x18, 0x1d) } else { Color32::WHITE };
    v.faint_bg_color = p.panel_alt;
    v.code_bg_color = p.panel_alt;
    v.selection.bg_fill = p.accent.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.hyperlink_color = p.accent;
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(6);
    v.window_stroke = Stroke::new(1.0, p.border);
    v.override_text_color = Some(p.text);
    let r = CornerRadius::same(4);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    v.widgets.noninteractive.corner_radius = r;
    v.widgets.inactive.corner_radius = r;
    v.widgets.hovered.corner_radius = r;
    v.widgets.active.corner_radius = r;
    v.widgets.open.corner_radius = r;
    v.widgets.inactive.weak_bg_fill = p.panel_alt;
    v.widgets.inactive.bg_fill = p.panel_alt;
    v.widgets.hovered.weak_bg_fill = if p.dark { Color32::from_rgb(0x36, 0x3a, 0x45) } else { Color32::from_rgb(0xe2, 0xe5, 0xea) };
    v.widgets.active.weak_bg_fill = p.accent.gamma_multiply(0.5);
    v
}

pub fn avatar_color(seed: &str) -> Color32 {
    let mut h: u32 = 2166136261;
    for b in seed.to_lowercase().bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    let hue = (h % 360) as f32 / 360.0;
    let c = egui::ecolor::Hsva::new(hue, 0.55, 0.62, 1.0);
    c.into()
}

pub fn initials(name: &str) -> String {
    let mut parts = name.split(|c: char| c.is_whitespace() || c == '.' || c == '-' || c == '_').filter(|s| !s.is_empty());
    let a = parts.next().and_then(|p| p.chars().next());
    let b = parts.last().and_then(|p| p.chars().next());
    let mut s = String::new();
    if let Some(a) = a {
        s.extend(a.to_uppercase());
    }
    if let Some(b) = b {
        s.extend(b.to_uppercase());
    }
    if s.is_empty() {
        s.push('?');
    }
    s
}
