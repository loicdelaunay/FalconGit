#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! FalconGit — a fast, native Git client.

mod app;
mod avatars;
#[allow(dead_code)]
mod git;
#[allow(dead_code)]
mod integrations;
mod jobs;
mod mcp;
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
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("FalconGit")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([900.0, 560.0])
            .with_icon(app_icon())
            .with_decorations(!ui::shell::CUSTOM_TITLEBAR),
        persist_window: true,
        ..Default::default()
    };
    eframe::run_native("FalconGit", options, Box::new(|cc| Ok(Box::new(app::FalconApp::new(cc)))))
}
