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
    if args.get(1).map(|s| s == "--bench").unwrap_or(false) {
        let max = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1_000_000);
        bench(args.get(2).map(|s| s.as_str()).unwrap_or("."), max);
        return Ok(());
    }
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
