#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! FalconGit — a fast, native Git client.

mod app;
mod avatars;
mod crash;
#[allow(dead_code)]
mod git;
#[allow(dead_code)]
mod integrations;
mod jobs;
mod media;
mod mcp;
mod gpu;
mod native_text;
mod secrets;
mod settings;
mod syntax;
mod tab;
mod updater;
mod templates;
mod theme;
mod ui;

/// Window icon (64x64 RGBA, generated from assets/icon.png).
fn app_icon() -> egui::IconData {
    egui::IconData { rgba: include_bytes!("../assets/icon64.rgba").to_vec(), width: 64, height: 64 }
}

/// `falcongit --bench <repo> [max_commits]` prints loading timings (used for performance checks).
fn bench(path: &str, max: usize) {
    let t = std::time::Instant::now();
    let mut repo = git::repo::open(path).expect("open");
    let info = git::repo::load_info(&mut repo).expect("info");
    let t_info = t.elapsed();
    let opts = git::graph::GraphOptions { max_commits: max, ..Default::default() };
    let g = git::graph::load_graph(&repo, &info, &opts).expect("graph");
    let t_graph = t.elapsed();
    let st = git::status::load_status(&repo).expect("status");
    let t_status = t.elapsed();
    println!(
        "refs: {} local, {} remote, {} tags | commits: {} (lanes max {}) | info {:?}, graph {:?}, status {:?} ({} changes)",
        info.local.len(),
        info.remote_branches.len(),
        info.tags.len(),
        g.commits.len(),
        g.max_lanes,
        t_info,
        t_graph - t_info,
        t_status - t_graph,
        st.total()
    );
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if matches!(args.get(1).map(|s| s.as_str()), Some("--update-check") | Some("--self-update")) {
        // headless update: token from FALCONGIT_GITHUB_TOKEN, else the one saved in the settings
        let token = std::env::var("FALCONGIT_GITHUB_TOKEN").ok().or_else(|| settings::Settings::load().update_token());
        println!("FalconGit {} — releases of {}", updater::current_version(), updater::repo_slug());
        match updater::check(token.as_deref()) {
            Ok(None) => println!("Up to date"),
            Ok(Some(r)) => {
                println!("New version {} ({}) asset: {:?}", r.version, r.published, r.asset.as_ref().map(|a| (&a.name, a.size, &a.sha256)));
                if args[1] == "--self-update" {
                    let p = updater::Progress::default();
                    match updater::install(&r, token.as_deref(), &p) {
                        Ok(exe) => println!("Installed {} into {}", r.version, exe.display()),
                        Err(e) => {
                            eprintln!("Update failed: {e:#}");
                            std::process::exit(1);
                        }
                    }
                }
            }
            Err(e) => {
                eprintln!("Update check failed: {e:#}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    if args.iter().any(|a| a == "--mcp") {
        // Model Context Protocol server over stdio (Claude Desktop / Claude Code / Cursor / VS Code)
        mcp::run(&args[1..]);
        return Ok(());
    }
    if args.get(1).map(|s| s == "--bench").unwrap_or(false) {
        let max = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1_000_000);
        bench(args.get(2).map(|s| s.as_str()).unwrap_or("."), max);
        return Ok(());
    }
    updater::cleanup_previous();
    let render = startup_render_settings();
    crash::install();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("FalconGit")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([900.0, 560.0])
            .with_icon(app_icon())
            .with_decorations(!ui::shell::CUSTOM_TITLEBAR),
        persist_window: true,
        multisampling: render.msaa,
        dithering: render.dithering,
        glow_options: eframe::egui_glow::GlowConfiguration {
            vsync: render.vsync,
            hardware_acceleration: match render.hw_accel {
                settings::HwAccel::Preferred => eframe::egui_glow::HardwareAcceleration::Preferred,
                settings::HwAccel::Required => eframe::egui_glow::HardwareAcceleration::Required,
                settings::HwAccel::Off => eframe::egui_glow::HardwareAcceleration::Off,
            },
            ..Default::default()
        },
        ..Default::default()
    };
    let risky = risky_render(&render);
    let res = eframe::run_native("FalconGit", options, Box::new(|cc| Ok(Box::new(app::FalconApp::new(cc)))));
    if res.is_err() && risky && render_probe_path().exists() {
        // the window could not be created with these GPU options (e.g. unsupported MSAA level):
        // start again, the new process resets them and says so
        eprintln!("Could not start with the chosen GPU options ({:?}); restarting with the defaults", res.as_ref().err());
        if let Ok(exe) = std::env::current_exe() {
            if updater::relaunch(&exe).is_ok() {
                return Ok(());
            }
        }
    }
    res
}

/// Set when the GPU options of the settings were reset because the previous start failed.
pub static RENDER_RESET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Marker written before starting with non-default GPU options and removed after the first
/// frame: if it is still there at the next start, those options crashed the app.
pub fn render_probe_path() -> std::path::PathBuf {
    settings::config_dir().join("render-probe")
}

fn risky_render(r: &settings::RenderSettings) -> bool {
    r.msaa > 0 || r.hw_accel != settings::HwAccel::Preferred || r.gpu != settings::GpuPreference::Auto
}

fn startup_render_settings() -> settings::RenderSettings {
    let mut st = settings::Settings::load();
    let risky = risky_render;
    let probe = render_probe_path();
    if probe.exists() {
        let _ = std::fs::remove_file(&probe);
        if risky(&st.render) {
            st.render.msaa = 0;
            st.render.hw_accel = settings::HwAccel::Preferred;
            st.render.gpu = settings::GpuPreference::Auto;
            st.save();
            RENDER_RESET.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
    // graphics card choice, before the GPU context exists
    if gpu::apply(st.render.gpu, &mut st.gpu_pref_written) {
        st.save();
    }
    if risky(&st.render) {
        let _ = std::fs::create_dir_all(settings::config_dir());
        let _ = std::fs::write(&probe, b"starting");
    }
    st.render
}
