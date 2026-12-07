//! Windows native text rendering.
//!
//! egui draws text from a glyph atlas that it normally fills with its own rasteriser.
//! A priority [`GlyphRasterizer`] lets us fill that atlas with bitmaps rendered by
//! DirectWrite instead: the same TrueType hinting, grid fitting, advances and
//! gamma / contrast correction as native Windows applications (grayscale anti-aliasing).
//!
//! Clusters DirectWrite cannot handle here (several code points, icons in the private-use
//! area, characters missing from the font) return `None` and keep egui's rendering.

use crate::settings::TextEngine;

/// A font egui uses as the first font of a family, handed to DirectWrite as well.
#[cfg_attr(not(windows), allow(dead_code))]
pub struct NativeFace {
    pub family: egui::FontFamily,
    pub data: egui::FontData,
    /// weight for variable fonts (400 regular, 500 medium)
    pub weight: f32,
}

/// Installs (or removes) the DirectWrite rasteriser for `engine`.
/// Returns a message when native rendering was requested but is not available.
pub fn install(ctx: &egui::Context, faces: Vec<NativeFace>, engine: TextEngine) -> Result<(), String> {
    if engine == TextEngine::Egui {
        imp::forget();
        ctx.set_glyph_rasterizers(Vec::new());
        return Ok(());
    }
    match imp::Engine::new(&faces, engine, ctx.theme() == egui::Theme::Dark) {
        Ok(engine) => {
            ctx.set_glyph_rasterizers(vec![imp::rasterizer(engine)]);
            Ok(())
        }
        Err(e) => {
            imp::forget();
            ctx.set_glyph_rasterizers(Vec::new());
            Err(e)
        }
    }
}

/// Keeps the glyph opacity correction in line with the current (dark / light) theme.
pub fn sync_theme(ctx: &egui::Context) {
    imp::sync_theme(ctx);
}

/// DirectWrite's grayscale alpha correction for text of colour `fg`
/// (enhanced contrast, then gamma correction), as a lookup table over the coverage.
///
/// Same maths as DirectWrite / Direct2D, as published in Windows Terminal (MIT):
/// `src/renderer/atlas/dwrite_helpers.{cpp,hlsl}`.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn alpha_lut(fg: egui::Color32, gamma: f32, grayscale_contrast: f32) -> [u8; 256] {
    const RATIOS: [[f32; 4]; 13] = [
        [0.0000, 0.0000, 0.0000, 0.0000], // gamma 1.0
        [0.0166, -0.0807, 0.2227, -0.0751],
        [0.0350, -0.1760, 0.4325, -0.1370],
        [0.0543, -0.2821, 0.6302, -0.1876],
        [0.0739, -0.3963, 0.8167, -0.2287],
        [0.0933, -0.5161, 0.9926, -0.2616],
        [0.1121, -0.6395, 1.1588, -0.2877],
        [0.1300, -0.7649, 1.3159, -0.3080],
        [0.1469, -0.8911, 1.4644, -0.3234], // gamma 1.8
        [0.1627, -1.0170, 1.6051, -0.3347],
        [0.1773, -1.1420, 1.7385, -0.3426],
        [0.1908, -1.2652, 1.8650, -0.3476],
        [0.2031, -1.3864, 1.9851, -0.3501], // gamma 2.2
    ];
    let norm13 = (0x10000 as f64 / (255.0 * 255.0) * 4.0) as f32;
    let norm24 = (0x100 as f64 / 255.0 * 4.0) as f32;
    let idx = ((gamma * 10.0 + 0.5) as i32).clamp(10, 22) as usize - 10;
    let r = RATIOS[idx];
    let g = [norm13 * r[0] / 4.0, norm24 * r[1] / 4.0, norm13 * r[2] / 4.0, norm24 * r[3] / 4.0];
    let [fr, fg_, fb, _] = fg.to_normalized_gamma_f32();
    let lightness = 0.30 * fr + 0.59 * fg_ + 0.11 * fb;
    // light text on a dark background gets less contrast enhancement
    let k = grayscale_contrast * (3.0 - 4.0 * lightness).clamp(0.0, 1.0);
    let intensity = 0.25 * fr + 0.5 * fg_ + 0.25 * fb;
    let mut lut = [0u8; 256];
    for (i, out) in lut.iter_mut().enumerate() {
        let a = i as f32 / 255.0;
        let a = a * (k + 1.0) / (a * k + 1.0);
        let a = a + a * (1.0 - a) * ((g[0] * intensity + g[1]) * a + (g[2] * intensity + g[3]));
        *out = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    lut
}

#[cfg(test)]
mod tests {
    #[test]
    fn alpha_correction() {
        let dark_fg = crate::theme::palette(true).text;
        let light_fg = crate::theme::palette(false).text;
        for fg in [dark_fg, light_fg] {
            let lut = super::alpha_lut(fg, 1.8, 1.0);
            assert_eq!((lut[0], lut[255]), (0, 255));
            assert!(lut.windows(2).all(|w| w[0] <= w[1]), "monotonic");
        }
        // gamma 1, no contrast: identity
        let id = super::alpha_lut(dark_fg, 1.0, 0.0);
        assert!(id.iter().enumerate().all(|(i, &v)| v as usize == i));
        // dark text on a light background is made heavier
        assert!(super::alpha_lut(light_fg, 1.8, 1.0)[128] > 128);
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{NativeFace, TextEngine};
    use egui::epaint::text::GlyphRasterizer;
    use std::sync::Arc;

    pub struct Engine;

    impl Engine {
        pub fn new(_faces: &[NativeFace], _engine: TextEngine, _dark: bool) -> Result<Arc<Self>, String> {
            Err("Native text rendering is only available on Windows".into())
        }
    }

    pub fn rasterizer(_engine: Arc<Engine>) -> GlyphRasterizer {
        unreachable!()
    }

    pub fn forget() {}

    pub fn sync_theme(_ctx: &egui::Context) {}
}

#[cfg(windows)]
mod imp {
    use super::{NativeFace, TextEngine};
    use egui::epaint::text::{FontPriority, GlyphBitmap, GlyphRasterizer, GlyphRasterizerRequest, RasterizedGlyph};
    use egui::{Color32, ColorImage};
    use std::collections::HashMap;
    use std::mem::ManuallyDrop;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use windows::core::Interface;
    use windows::Win32::Graphics::DirectWrite::*;

    struct Face {
        face: IDWriteFontFace,
        units_per_em: f32,
        /// egui's `FontTweak::scale` of this font
        scale: f32,
    }

    struct Inner {
        factory: IDWriteFactory2,
        faces: HashMap<egui::FontFamily, Face>,
    }

    // DirectWrite objects are free-threaded; the mutex serialises our use of them anyway.
    unsafe impl Send for Inner {}

    pub struct Engine {
        inner: Mutex<Inner>,
        /// GDI-style rendering: whole-pixel em sizes and advances, full grid fitting
        sharp: bool,
        dark: AtomicBool,
        /// opacity correction for the light (0) and dark (1) theme text colour
        luts: [[u8; 256]; 2],
    }

    static CURRENT: Mutex<Option<Arc<Engine>>> = Mutex::new(None);

    const KEY: &str = "falcongit-directwrite";

    impl Engine {
        pub fn new(faces: &[NativeFace], engine: TextEngine, dark: bool) -> Result<Arc<Self>, String> {
            let err = |what: &str, e: windows::core::Error| format!("Windows text rendering unavailable ({what}: {e})");
            unsafe {
                let factory: IDWriteFactory2 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED).map_err(|e| err("DirectWrite", e))?;
                // in-memory fonts: Windows 10 1703+
                let f5: IDWriteFactory5 = factory.cast().map_err(|e| err("Windows 10 1703 or later required", e))?;
                let loader = f5.CreateInMemoryFontFileLoader().map_err(|e| err("font loader", e))?;
                factory.RegisterFontFileLoader(&loader).map_err(|e| err("font loader", e))?;
                let mut map = HashMap::new();
                let mut failures = Vec::new();
                for f in faces {
                    match load_face(&factory, &f5, &loader, f) {
                        Ok(face) => {
                            let mut m = DWRITE_FONT_METRICS::default();
                            face.GetMetrics(&mut m);
                            if m.designUnitsPerEm > 0 {
                                map.insert(f.family.clone(), Face { face, units_per_em: m.designUnitsPerEm as f32, scale: f.data.tweak.scale });
                            }
                        }
                        Err(e) => failures.push(format!("{:?}: {e}", f.family)),
                    }
                }
                if map.is_empty() {
                    return Err(format!("Windows text rendering unavailable: no font could be loaded ({})", failures.join(", ")));
                }
                // the user's ClearType tuner settings
                let (gamma, contrast) = match factory.CreateRenderingParams() {
                    Ok(p) => {
                        let gamma = p.GetGamma();
                        let contrast = p.cast::<IDWriteRenderingParams1>().map(|p1| p1.GetGrayscaleEnhancedContrast()).unwrap_or_else(|_| p.GetEnhancedContrast());
                        (gamma, contrast)
                    }
                    Err(_) => (1.8, 1.0),
                };
                let fg_light = crate::theme::palette(false).text;
                let fg_dark = crate::theme::palette(true).text;
                let engine = Arc::new(Engine {
                    inner: Mutex::new(Inner { factory, faces: map }),
                    sharp: engine != TextEngine::DirectWriteNatural,
                    dark: AtomicBool::new(dark),
                    luts: [super::alpha_lut(fg_light, gamma, contrast), super::alpha_lut(fg_dark, gamma, contrast)],
                });
                *CURRENT.lock().unwrap_or_else(|p| p.into_inner()) = Some(engine.clone());
                Ok(engine)
            }
        }

        fn rasterize(&self, req: &GlyphRasterizerRequest<'_>) -> Option<RasterizedGlyph> {
            let mut chars = req.cluster.chars();
            let c = chars.next()?;
            if chars.next().is_some() || c.is_control() {
                return None;
            }
            let cp = c as u32;
            // icon font (private use areas): keep egui's rendering
            if (0xE000..=0xF8FF).contains(&cp) || cp >= 0xF0000 {
                return None;
            }
            if !req.font_size_px.is_finite() || req.font_size_px < 1.0 || req.font_size_px > 400.0 {
                return None;
            }
            let inner = self.inner.lock().ok()?;
            let face = inner.faces.get(req.family)?;
            unsafe {
                let mut gid = 0u16;
                face.face.GetGlyphIndices(&cp, 1, &mut gid).ok()?;
                if gid == 0 {
                    return None; // not in this font: egui's fallback fonts
                }
                let mut em = req.font_size_px * face.scale;
                if self.sharp {
                    em = em.round().max(1.0);
                }
                let mut m = DWRITE_GLYPH_METRICS::default();
                if self.sharp {
                    face.face.GetGdiCompatibleGlyphMetrics(em, 1.0, None, false, &gid, 1, &mut m, false).ok()?;
                } else {
                    face.face.GetDesignGlyphMetrics(&gid, 1, &mut m, false).ok()?;
                }
                let mut advance = m.advanceWidth as f32 * em / face.units_per_em;
                if self.sharp {
                    advance = advance.round();
                }
                let zero = 0.0f32;
                let mut run = DWRITE_GLYPH_RUN {
                    fontFace: ManuallyDrop::new(Some(face.face.clone())),
                    fontEmSize: em,
                    glyphCount: 1,
                    glyphIndices: &gid,
                    glyphAdvances: &zero,
                    glyphOffsets: std::ptr::null(),
                    isSideways: false.into(),
                    bidiLevel: 0,
                };
                let (rendering, measuring) = if self.sharp {
                    (DWRITE_RENDERING_MODE_GDI_CLASSIC, DWRITE_MEASURING_MODE_GDI_CLASSIC)
                } else {
                    (DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC, DWRITE_MEASURING_MODE_NATURAL)
                };
                let analysis = inner.factory.CreateGlyphRunAnalysis(&run, None, rendering, measuring, DWRITE_GRID_FIT_MODE_DEFAULT, DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE, 0.0, 0.0);
                ManuallyDrop::drop(&mut run.fontFace);
                let analysis = analysis.ok()?;
                let b = analysis.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1).ok()?;
                let (w, h) = ((b.right - b.left).max(0) as usize, (b.bottom - b.top).max(0) as usize);
                let bitmap = if w == 0 || h == 0 || w > 1024 || h > 1024 {
                    // nothing to draw (space): a transparent pixel keeps our advance
                    GlyphBitmap { image: ColorImage::new([1, 1], vec![Color32::TRANSPARENT]), offset_px: egui::Vec2::ZERO, is_color: false }
                } else {
                    let mut alpha = vec![0u8; w * h];
                    analysis.CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &b, &mut alpha).ok()?;
                    let lut = &self.luts[usize::from(self.dark.load(Ordering::Relaxed))];
                    let px = alpha
                        .iter()
                        .map(|&a| {
                            let a = lut[a as usize];
                            Color32::from_rgba_premultiplied(a, a, a, a)
                        })
                        .collect();
                    GlyphBitmap { image: ColorImage::new([w, h], px), offset_px: egui::vec2(b.left as f32, b.top as f32), is_color: false }
                };
                Some(RasterizedGlyph { bitmap, advance_px: advance })
            }
        }
    }

    unsafe fn load_face(factory: &IDWriteFactory2, f5: &IDWriteFactory5, loader: &IDWriteInMemoryFontFileLoader, f: &NativeFace) -> windows::core::Result<IDWriteFontFace> {
        let bytes: &[u8] = (*f.data.font).as_ref();
        unsafe {
            // no owner object: DirectWrite keeps its own copy of the bytes
            let file = loader.CreateInMemoryFontFileReference(f5, bytes.as_ptr() as _, bytes.len() as u32, None)?;
            if let Ok(f6) = factory.cast::<IDWriteFactory6>() {
                // variable fonts: pick the weight egui uses
                let res = f6.CreateFontResource(&file, f.data.index)?;
                let n = res.GetFontAxisCount() as usize;
                let mut axes = vec![DWRITE_FONT_AXIS_VALUE::default(); n];
                if n > 0 {
                    res.GetDefaultFontAxisValues(&mut axes)?;
                    for a in &mut axes {
                        if a.axisTag == DWRITE_FONT_AXIS_TAG_WEIGHT {
                            a.value = f.weight;
                        }
                    }
                }
                return res.CreateFontFace(DWRITE_FONT_SIMULATIONS_NONE, &axes)?.cast();
            }
            let mut supported = windows::core::BOOL::default();
            let mut file_type = DWRITE_FONT_FILE_TYPE_UNKNOWN;
            let mut face_type = DWRITE_FONT_FACE_TYPE_UNKNOWN;
            let mut n = 0u32;
            file.Analyze(&mut supported, &mut file_type, Some(&mut face_type), &mut n)?;
            factory.CreateFontFace(face_type, &[Some(file)], f.data.index, DWRITE_FONT_SIMULATIONS_NONE)
        }
    }

    pub fn rasterizer(engine: Arc<Engine>) -> GlyphRasterizer {
        GlyphRasterizer::new(KEY, move |req: &GlyphRasterizerRequest<'_>| engine.rasterize(req)).with_priority(FontPriority::Highest)
    }

    pub fn forget() {
        *CURRENT.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    pub fn sync_theme(ctx: &egui::Context) {
        let Some(engine) = CURRENT.lock().ok().and_then(|c| c.clone()) else { return };
        let dark = ctx.theme() == egui::Theme::Dark;
        if engine.dark.swap(dark, Ordering::Relaxed) != dark {
            // re-installing drops the glyphs rendered for the other theme
            ctx.set_glyph_rasterizers(vec![rasterizer(engine)]);
        }
    }

    #[cfg(test)]
    pub(crate) fn engine_for_test(faces: &[NativeFace], engine: TextEngine, dark: bool) -> Result<Arc<Engine>, String> {
        Engine::new(faces, engine, dark)
    }
}

#[cfg(all(test, windows))]
pub(crate) use imp::{engine_for_test, rasterizer};

/// Windows only: renders the same text with GDI (the native reference), egui's rasteriser and
/// both DirectWrite engines into `target/text-compare.png`, to compare them side by side.
/// Run with `cargo test text_compare -- --nocapture` (CI uploads the image).
#[cfg(all(test, windows))]
mod compare {
    use super::*;
    use crate::settings::RenderSettings;
    use egui::epaint::text::{Fonts, TextOptions};
    use egui::epaint::FontColorTransferFunction;
    use egui::{Color32, FontFamily, FontId};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{COLORREF, RECT};
    use windows::Win32::Graphics::Gdi::*;

    const W: i32 = 1180;
    const COL: i32 = W / 2;
    const BLOCK: i32 = 118;

    /// (text, family, size) of the sample lines
    fn lines() -> Vec<(&'static str, FontFamily, f32)> {
        vec![
            ("The quick brown fox jumps over the lazy dog — 0123456789", FontFamily::Proportional, 13.5),
            ("feature/login-form · 3 commits ahead · il1| O0 Wg", FontFamily::Proportional, 11.0),
            ("fn main() { let id = 0x1F; } // il1| O0 {}[] => !=", FontFamily::Monospace, 12.5),
            ("Commit details — Stage all changes", FontFamily::Name("medium".into()), 17.0),
        ]
    }

    fn baselines(top: i32) -> [i32; 4] {
        [top + 36, top + 56, top + 78, top + 106]
    }

    fn colorref(c: Color32) -> COLORREF {
        COLORREF(c.r() as u32 | (c.g() as u32) << 8 | (c.b() as u32) << 16)
    }

    struct Canvas {
        hdc: HDC,
        bits: *mut u8,
        h: i32,
    }

    impl Canvas {
        fn new(h: i32) -> Self {
            unsafe {
                let hdc = CreateCompatibleDC(None);
                let bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: W, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
                    ..Default::default()
                };
                let mut bits = std::ptr::null_mut();
                let dib = CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).expect("DIB");
                SelectObject(hdc, dib.into());
                SetBkMode(hdc, TRANSPARENT);
                SetTextAlign(hdc, TA_BASELINE);
                Canvas { hdc, bits: bits as *mut u8, h }
            }
        }

        fn fill(&self, x: i32, y: i32, w: i32, h: i32, c: Color32) {
            unsafe {
                let b = CreateSolidBrush(colorref(c));
                FillRect(self.hdc, &RECT { left: x, top: y, right: x + w, bottom: y + h }, b);
                let _ = DeleteObject(b.into());
            }
        }

        fn gdi_text(&self, x: i32, baseline: i32, text: &str, face: &str, px: i32, bold: bool, quality: FONT_QUALITY, c: Color32) {
            let name: Vec<u16> = face.encode_utf16().chain(Some(0)).collect();
            let s: Vec<u16> = text.encode_utf16().collect();
            unsafe {
                let font = CreateFontW(-px, 0, 0, 0, if bold { 600 } else { FW_NORMAL.0 as i32 }, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, quality, (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32, PCWSTR(name.as_ptr()));
                let old = SelectObject(self.hdc, font.into());
                SetTextColor(self.hdc, colorref(c));
                let _ = TextOutW(self.hdc, x, baseline, &s);
                SelectObject(self.hdc, old);
                let _ = DeleteObject(font.into());
                let _ = GdiFlush();
            }
        }

        fn px(&self, x: i32, y: i32) -> *mut u8 {
            unsafe { self.bits.add(((y * W + x) * 4) as usize) }
        }

        /// Draws egui galleys like the GPU would at 1 physical pixel per point.
        fn egui_text(&self, fonts: &mut Fonts, x: i32, baselines: [i32; 4], fg: Color32) {
            for ((text, family, size), baseline) in lines().into_iter().zip(baselines) {
                let galley = fonts.with_pixels_per_point(1.0).layout_no_wrap(text.to_owned(), FontId::new(size, family), fg);
                let atlas = fonts.image();
                let Some(first) = galley.rows.first() else { continue };
                let ascent = first.row.glyphs.first().map(|g| g.font_ascent).unwrap_or(size);
                let top = baseline as f32 - ascent;
                for placed in &galley.rows {
                    for g in &placed.row.glyphs {
                        let uv = g.uv_rect;
                        if uv.is_nothing() {
                            continue;
                        }
                        let lt = (g.pos + uv.offset).round() + placed.pos.to_vec2() + egui::vec2(x as f32, top.round());
                        let (w, h) = ((uv.max[0] - uv.min[0]) as i32, (uv.max[1] - uv.min[1]) as i32);
                        for dy in 0..h {
                            for dx in 0..w {
                                let (px, py) = (lt.x as i32 + dx, lt.y as i32 + dy);
                                if px < 0 || py < 0 || px >= W || py >= self.h {
                                    continue;
                                }
                                let t = atlas[(uv.min[0] as usize + dx as usize, uv.min[1] as usize + dy as usize)];
                                let a = t.a() as u32;
                                unsafe {
                                    let p = self.px(px, py);
                                    // premultiplied "over", in gamma space like egui_glow
                                    let (sr, sg, sb) = if g.is_color { (t.r() as u32, t.g() as u32, t.b() as u32) } else { (fg.r() as u32 * a / 255, fg.g() as u32 * a / 255, fg.b() as u32 * a / 255) };
                                    *p.add(2) = (sr + *p.add(2) as u32 * (255 - a) / 255).min(255) as u8;
                                    *p.add(1) = (sg + *p.add(1) as u32 * (255 - a) / 255).min(255) as u8;
                                    *p = (sb + *p as u32 * (255 - a) / 255).min(255) as u8;
                                }
                            }
                        }
                    }
                }
            }
        }

        fn save(&self, path: &std::path::Path) {
            let mut img = image::RgbImage::new(W as u32, self.h as u32);
            for y in 0..self.h {
                for x in 0..W {
                    let p = self.px(x, y);
                    unsafe { img.put_pixel(x as u32, y as u32, image::Rgb([*p.add(2), *p.add(1), *p])) };
                }
            }
            img.save(path).expect("save png");
        }
    }

    fn fonts_for(r: &RenderSettings, dark: bool) -> Fonts {
        let (defs, native, warnings) = crate::theme::font_definitions(r);
        assert!(warnings.is_empty(), "{warnings:?}");
        let mut o = TextOptions::default();
        o.font_hinting = true;
        o.subpixel_binning = false;
        o.color_transfer_function = if r.text_engine.is_native() {
            FontColorTransferFunction::Off
        } else if dark {
            FontColorTransferFunction::DARK_MODE_DEFAULT
        } else {
            FontColorTransferFunction::LIGHT_MODE_DEFAULT
        };
        let fonts = Fonts::new(o, defs);
        if r.text_engine.is_native() {
            let engine = super::engine_for_test(&native, r.text_engine, dark).expect("DirectWrite engine");
            fonts.with_glyph_rasterizer(super::rasterizer(engine))
        } else {
            fonts
        }
    }

    #[test]
    fn text_compare() {
        let segoe = |engine| RenderSettings { ui_font: "Segoe UI".into(), mono_font: "Consolas".into(), text_engine: engine, ..Default::default() };
        let builtin = |engine| RenderSettings { text_engine: engine, ..Default::default() };
        let blocks: Vec<(&str, Option<RenderSettings>)> = vec![
            ("GDI ClearType (native reference) - Segoe UI / Consolas", None),
            ("GDI grayscale (native reference) - Segoe UI / Consolas", None),
            ("egui built-in rasteriser - Segoe UI / Consolas", Some(segoe(TextEngine::Egui))),
            ("Windows - sharp (DirectWrite GDI mode) - Segoe UI / Consolas", Some(segoe(TextEngine::DirectWriteSharp))),
            ("Windows - natural (DirectWrite) - Segoe UI / Consolas", Some(segoe(TextEngine::DirectWriteNatural))),
            ("egui built-in rasteriser - Google Sans Flex / Hack (default)", Some(builtin(TextEngine::Egui))),
            ("Windows - sharp - Google Sans Flex / Hack", Some(builtin(TextEngine::DirectWriteSharp))),
        ];
        let canvas = Canvas::new(BLOCK * blocks.len() as i32);
        let pals = [crate::theme::palette(true), crate::theme::palette(false)];
        for (i, (label, settings)) in blocks.iter().enumerate() {
            let top = i as i32 * BLOCK;
            for (col, pal) in pals.iter().enumerate() {
                let x0 = col as i32 * COL;
                canvas.fill(x0, top, COL, BLOCK, pal.bg);
                canvas.fill(x0, top + BLOCK - 1, COL, 1, pal.border);
                canvas.gdi_text(x0 + 12, top + 16, label, "Segoe UI", 12, false, CLEARTYPE_QUALITY, pal.accent);
                let b = baselines(top);
                match settings {
                    None => {
                        let q = if i == 0 { CLEARTYPE_QUALITY } else { ANTIALIASED_QUALITY };
                        for ((text, family, size), y) in lines().into_iter().zip(b) {
                            let (face, bold) = match family {
                                FontFamily::Monospace => ("Consolas", false),
                                FontFamily::Name(_) => ("Segoe UI", true),
                                _ => ("Segoe UI", false),
                            };
                            canvas.gdi_text(x0 + 12, y, text, face, size.round() as i32, bold, q, pal.text);
                        }
                    }
                    Some(r) => {
                        let mut fonts = fonts_for(r, col == 0);
                        canvas.egui_text(&mut fonts, x0 + 12, b, pal.text);
                    }
                }
            }
        }
        let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("text-compare.png");
        canvas.save(&out);
        println!("wrote {}", out.display());
    }

    #[test]
    fn directwrite_glyphs() {
        let r = RenderSettings { ui_font: "Segoe UI".into(), text_engine: TextEngine::DirectWriteSharp, ..Default::default() };
        let (_, native, _) = crate::theme::font_definitions(&r);
        let engine = super::engine_for_test(&native, TextEngine::DirectWriteSharp, true).expect("DirectWrite engine");
        let ras = super::rasterizer(engine);
        let ask = |c: &str| (ras.rasterize)(&egui::epaint::text::GlyphRasterizerRequest { cluster: c, family: &FontFamily::Proportional, font_size_px: 14.0, subpixel_offset_px: 0.0 });
        let a = ask("A").expect("A rasterised by DirectWrite");
        println!("A: {:?} offset {:?} advance {}", a.bitmap.image.size, a.bitmap.offset_px, a.advance_px);
        assert!(a.bitmap.image.size[0] >= 6 && a.bitmap.image.size[1] >= 8);
        assert!(a.bitmap.offset_px.y < -6.0, "glyph above the baseline");
        assert!(a.advance_px >= 7.0 && a.advance_px == a.advance_px.round());
        let space = ask(" ").expect("space");
        assert!(space.advance_px >= 3.0);
        assert!(ask("\u{f0166}").is_none(), "icons stay with egui");
        assert!(ask("e\u{301}").is_none(), "multi-char clusters stay with egui");
    }
}
