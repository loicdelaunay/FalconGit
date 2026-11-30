#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! FalconGit — a fast, native Git client.

mod app;
#[allow(dead_code)]
mod git;
#[allow(dead_code)]
mod integrations;
mod jobs;
mod secrets;
mod settings;
mod tab;
mod templates;
mod theme;
mod ui;

/// Generates the application icon (a stylised falcon wing / branch glyph) at runtime.
fn app_icon() -> egui::IconData {
    let size = 64usize;
    let mut rgba = vec![0u8; size * size * 4];
    let accent = [0x1a, 0xbc, 0x9c];
    let dark = [0x1c, 0x1e, 0x24];
    let c = size as f32 / 2.0;
    for y in 0..size {
        for x in 0..size {
            let i = (y * size + x) * 4;
            let dx = x as f32 + 0.5 - c;
            let dy = y as f32 + 0.5 - c;
            let d = (dx * dx + dy * dy).sqrt();
            if d > c - 1.0 {
                continue;
            }
            let mut col = dark;
            // three branch dots and lines
            let pts = [(22.0, 16.0), (22.0, 48.0), (42.0, 30.0)];
            let on_line = |ax: f32, ay: f32, bx: f32, by: f32| {
                let (px, py) = (x as f32, y as f32);
                let t = (((px - ax) * (bx - ax) + (py - ay) * (by - ay)) / ((bx - ax).powi(2) + (by - ay).powi(2))).clamp(0.0, 1.0);
                let (qx, qy) = (ax + t * (bx - ax), ay + t * (by - ay));
                ((px - qx).powi(2) + (py - qy).powi(2)).sqrt() < 3.2
            };
            if on_line(22.0, 16.0, 22.0, 48.0) || on_line(42.0, 30.0, 22.0, 44.0) {
                col = accent;
            }
            for (px, py) in pts {
                let dd = ((x as f32 - px).powi(2) + (y as f32 - py).powi(2)).sqrt();
                if dd < 7.0 {
                    col = if dd < 4.0 { [0xff, 0xff, 0xff] } else { accent };
                }
            }
            rgba[i] = col[0];
            rgba[i + 1] = col[1];
            rgba[i + 2] = col[2];
            rgba[i + 3] = if d > c - 2.0 { 160 } else { 255 };
        }
    }
    egui::IconData { rgba, width: size as u32, height: size as u32 }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("FalconGit")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([900.0, 560.0])
            .with_icon(app_icon()),
        persist_window: true,
        ..Default::default()
    };
    eframe::run_native("FalconGit", options, Box::new(|cc| Ok(Box::new(app::FalconApp::new(cc)))))
}
