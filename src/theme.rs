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
        // Darker surfaces in the spirit of GitKraken's dark theme / Material Design 3 tonal surfaces
        Palette {
            dark,
            bg: Color32::from_rgb(0x13, 0x14, 0x18),
            panel: Color32::from_rgb(0x1a, 0x1b, 0x20),
            panel_alt: Color32::from_rgb(0x23, 0x25, 0x2c),
            header: Color32::from_rgb(0x0e, 0x0f, 0x12),
            border: Color32::from_rgb(0x2a, 0x2c, 0x34),
            text: Color32::from_rgb(0xe3, 0xe3, 0xe8),
            text_weak: Color32::from_rgb(0x95, 0x98, 0xa3),
            accent: Color32::from_rgb(0x1e, 0xc8, 0xa5),
            selection: Color32::from_rgba_unmultiplied(0x1e, 0xc8, 0xa5, 0x30),
            hover: Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 0x0b),
            add_bg: Color32::from_rgba_unmultiplied(0x2e, 0xa0, 0x43, 0x2a),
            add_fg: Color32::from_rgb(0x8f, 0xe0, 0x9f),
            add_strong: Color32::from_rgba_unmultiplied(0x2e, 0xa0, 0x43, 0x68),
            del_bg: Color32::from_rgba_unmultiplied(0xf8, 0x51, 0x49, 0x26),
            del_fg: Color32::from_rgb(0xff, 0xa1, 0x98),
            del_strong: Color32::from_rgba_unmultiplied(0xf8, 0x51, 0x49, 0x60),
            warn: Color32::from_rgb(0xf2, 0xb1, 0x33),
            error: Color32::from_rgb(0xf2, 0x5c, 0x5a),
            success: Color32::from_rgb(0x4c, 0xc3, 0x6a),
            hunk_bg: Color32::from_rgb(0x1f, 0x26, 0x33),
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
    v.extreme_bg_color = if p.dark { Color32::from_rgb(0x0f, 0x10, 0x13) } else { Color32::WHITE };
    // crisper glyphs: no sub-pixel binning (it blurs small text)
    v.text_options.subpixel_binning = false;
    v.text_options.font_hinting = true;
    v.faint_bg_color = p.panel_alt;
    v.code_bg_color = p.panel_alt;
    v.selection.bg_fill = p.accent.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.hyperlink_color = p.accent;
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(6);
    v.window_stroke = Stroke::new(1.0, p.border);
    v.override_text_color = Some(p.text);
    // Material-like tonal buttons: visible fill + subtle outline, accent on hover
    let r = CornerRadius::same(6);
    let btn = if p.dark { Color32::from_rgb(0x2a, 0x2d, 0x36) } else { Color32::from_rgb(0xe9, 0xec, 0xf1) };
    let btn_hover = if p.dark { Color32::from_rgb(0x35, 0x39, 0x45) } else { Color32::from_rgb(0xdc, 0xe1, 0xe8) };
    let outline = if p.dark { Color32::from_rgb(0x3a, 0x3e, 0x4a) } else { Color32::from_rgb(0xc9, 0xcf, 0xd8) };
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    v.widgets.noninteractive.corner_radius = r;
    v.widgets.inactive.corner_radius = r;
    v.widgets.hovered.corner_radius = r;
    v.widgets.active.corner_radius = r;
    v.widgets.open.corner_radius = r;
    v.widgets.inactive.weak_bg_fill = btn;
    v.widgets.inactive.bg_fill = btn;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, outline);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.hovered.weak_bg_fill = btn_hover;
    v.widgets.hovered.bg_fill = btn_hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.accent.gamma_multiply(0.8));
    v.widgets.hovered.fg_stroke = Stroke::new(1.5, p.text);
    v.widgets.open.weak_bg_fill = btn_hover;
    v.widgets.open.bg_stroke = Stroke::new(1.0, p.accent.gamma_multiply(0.8));
    v.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
    v.widgets.noninteractive.bg_fill = p.panel;
    v.widgets.noninteractive.weak_bg_fill = p.panel_alt;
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

/// Installs the interface / code fonts (built-in or system), the Material Symbols icon font
/// and text sizes. Returns warnings (e.g. a system font that could not be loaded).
pub fn install_fonts(ctx: &egui::Context, r: &crate::settings::RenderSettings) -> Vec<String> {
    use egui::{FontFamily, FontId, TextStyle};
    let (defs, native, mut warnings) = font_definitions(r);
    ctx.set_fonts(defs);
    if let Err(e) = crate::native_text::install(ctx, native, if cfg!(windows) { r.text_engine } else { crate::settings::TextEngine::Egui }) {
        warnings.push(e);
    }
    ctx.all_styles_mut(|s| {
        s.text_styles.insert(TextStyle::Body, FontId::proportional(13.5));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(13.5));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(11.0));
        s.text_styles.insert(TextStyle::Monospace, FontId::monospace(12.5));
        s.text_styles.insert(TextStyle::Heading, FontId::new(17.0, FontFamily::Name("medium".into())));
    });
    warnings
}

/// The font definitions for `r`, the first font of each family (for native rendering) and warnings.
pub fn font_definitions(r: &crate::settings::RenderSettings) -> (egui::FontDefinitions, Vec<crate::native_text::NativeFace>, Vec<String>) {
    use egui::epaint::text::{HintingTarget, SmoothHinting};
    use egui::{FontData, FontDefinitions, FontFamily};
    use std::sync::Arc;
    let mut warnings = Vec::new();
    let mut defs = FontDefinitions::default();
    let builtin_regular = || FontData::from_static(include_bytes!("../assets/fonts/GoogleSansFlex-Regular.ttf"));
    let builtin_medium = || FontData::from_static(include_bytes!("../assets/fonts/GoogleSansFlex-Medium.ttf"));
    let (regular, medium) = if r.ui_font.is_empty() {
        (builtin_regular(), builtin_medium())
    } else {
        // families without a 500 weight (Segoe UI…) would fall back to Regular: use Semibold instead
        let medium = load_system_font(&r.ui_font, 500.0).filter(|(_, w)| *w >= 450.0).or_else(|| load_system_font(&r.ui_font, 600.0).filter(|(_, w)| *w > 450.0));
        match (load_system_font(&r.ui_font, 400.0), medium) {
            (Some((a, _)), b) => {
                let b = b.map(|(fd, _)| fd).unwrap_or_else(|| a.clone());
                (a, b)
            }
            _ => {
                warnings.push(format!("Interface font \"{}\" not found: using Google Sans Flex", r.ui_font));
                (builtin_regular(), builtin_medium())
            }
        }
    };
    let body = if r.ui_medium { medium.clone() } else { regular };
    defs.font_data.insert("ui".into(), Arc::new(body));
    defs.font_data.insert("ui-medium".into(), Arc::new(medium));
    let mut icons = FontData::from_static(include_bytes!("../assets/fonts/MaterialSymbolsRounded-subset.ttf"));
    icons.tweak.scale = 1.15;
    icons.tweak.y_offset_factor = 0.08;
    defs.font_data.insert("icons".into(), Arc::new(icons));
    let prop = defs.families.entry(FontFamily::Proportional).or_default();
    prop.insert(0, "ui".into());
    prop.insert(1, "icons".into());
    let mono = defs.families.entry(FontFamily::Monospace).or_default();
    if !r.mono_font.is_empty() {
        match load_system_font(&r.mono_font, 400.0) {
            Some((fd, _)) => {
                defs.font_data.insert("code".into(), Arc::new(fd));
                mono.insert(0, "code".into());
            }
            None => warnings.push(format!("Code font \"{}\" not found: using Hack", r.mono_font)),
        }
    }
    let at = mono.len().min(1);
    mono.insert(at, "icons".into());
    let mut medium_family = vec!["ui-medium".to_string(), "icons".to_string()];
    medium_family.extend(defs.families[&FontFamily::Proportional].iter().skip(2).cloned());
    defs.families.insert(FontFamily::Name("medium".into()), medium_family);
    // hinting flavour for every font
    let target = match r.hinting {
        crate::settings::Hinting::Light => Some(HintingTarget::Smooth(SmoothHinting { light: true, ..Default::default() })),
        crate::settings::Hinting::Full => Some(HintingTarget::Smooth(SmoothHinting { light: false, symmetric_rendering: false, preserve_linear_metrics: false })),
        _ => None,
    };
    if let Some(t) = target {
        for fd in defs.font_data.values_mut() {
            let mut f = (**fd).clone();
            f.tweak.hinting_target = t;
            *fd = Arc::new(f);
        }
    }
    // the first font of each family, for DirectWrite
    let mut native = Vec::new();
    for family in [FontFamily::Proportional, FontFamily::Monospace, FontFamily::Name("medium".into())] {
        let Some(name) = defs.families.get(&family).and_then(|v| v.first()) else { continue };
        let Some(data) = defs.font_data.get(name) else { continue };
        let weight = if name == "ui-medium" || (name == "ui" && r.ui_medium) { 500.0 } else { 400.0 };
        native.push(crate::native_text::NativeFace { family, data: (**data).clone(), weight });
    }
    (defs, native, warnings)
}

/// Applies the text rasterisation and shape anti-aliasing options.
pub fn apply_render(ctx: &egui::Context, r: &crate::settings::RenderSettings) {
    use crate::settings::{Hinting, TextContrast};
    use egui::epaint::FontColorTransferFunction as F;
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        ctx.style_mut_of(theme, |s| {
            let t = &mut s.visuals.text_options;
            t.font_hinting = r.hinting != Hinting::Off;
            t.subpixel_binning = r.subpixel_positioning;
            t.color_transfer_function = if r.text_engine.is_native() {
                // DirectWrite glyphs come with Windows' own gamma / contrast correction
                F::Off
            } else {
                match r.contrast {
                TextContrast::Auto => {
                    if theme == egui::Theme::Dark {
                        F::DARK_MODE_DEFAULT
                    } else {
                        F::LIGHT_MODE_DEFAULT
                    }
                }
                TextContrast::Thin => F::Off,
                TextContrast::Bold => F::TwoCoverageMinusCoverageSq,
                TextContrast::Custom => F::Gamma(r.text_gamma.clamp(0.2, 3.0)),
                }
            };
        });
    }
    ctx.tessellation_options_mut(|o| {
        o.feathering = r.antialiasing;
        o.feathering_size_in_pixels = r.aa_width.clamp(0.25, 3.0);
        o.round_text_to_pixels = r.snap_text;
        o.round_line_segments_to_pixels = r.snap_shapes;
        o.round_rects_to_pixels = r.snap_shapes;
    });
}

/// Font families installed on the system (sorted, deduplicated). Cached after the first call.
pub fn system_font_families() -> Vec<String> {
    static CACHE: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    CACHE
        .get_or_init(|| {
            let mut col = fontique::Collection::new(fontique::CollectionOptions { shared: false, system_fonts: true });
            let mut v: Vec<String> = col.family_names().filter(|n| !n.starts_with('.')).map(|n| n.to_string()).collect();
            v.sort_by_key(|a| a.to_lowercase());
            v.dedup();
            v
        })
        .clone()
}

/// Loads the face of a system font family closest to `weight` (400 regular, 500 medium).
/// The font of `family` closest to `weight`, and the weight it was given (`weight` for variable fonts).
pub fn load_system_font(family: &str, weight: f32) -> Option<(egui::FontData, f32)> {
    use fontique::{FontStyle, FontWeight, FontWidth};
    let mut col = fontique::Collection::new(fontique::CollectionOptions { shared: false, system_fonts: true });
    let fam = col.family_by_name(family)?;
    let font = fam.match_font(FontWidth::NORMAL, FontStyle::Normal, FontWeight::new(weight), false)?;
    let blob = font.load(None)?;
    let mut fd = egui::FontData::from_blob(std::sync::Arc::new(blob), font.index());
    if font.has_weight_axis() {
        fd.tweak.coords.push("wght", weight);
        return Some((fd, weight));
    }
    Some((fd, font.weight().value()))
}

/// Medium weight font (titles, strong labels).
pub fn medium(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("medium".into()))
}
