//! Author avatars: Gravatar (or GitHub for `noreply` addresses), downloaded in
//! the background, cached on disk, and shown as textures. Initials are drawn
//! while an avatar is loading or when none exists.

use crossbeam_channel::{unbounded, Sender};
use egui::{ColorImage, TextureHandle, TextureOptions};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

enum State {
    Pending,
    Ready(TextureHandle),
    Missing,
}

struct Cache {
    map: Mutex<HashMap<String, State>>,
    tx: Sender<(String, egui::Context)>,
}

static ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_enabled(on: bool) {
    ENABLED.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn cache() -> &'static Cache {
    static C: OnceLock<Cache> = OnceLock::new();
    C.get_or_init(|| {
        let (tx, rx) = unbounded::<(String, egui::Context)>();
        for _ in 0..3 {
            let rx = rx.clone();
            std::thread::Builder::new()
                .name("avatars".into())
                .spawn(move || {
                    while let Ok((email, ctx)) = rx.recv() {
                        let state = match fetch(&email).and_then(|bytes| decode(&bytes)) {
                            Some(img) => State::Ready(ctx.load_texture(format!("avatar:{email}"), img, TextureOptions::LINEAR)),
                            None => State::Missing,
                        };
                        cache().map.lock().insert(email, state);
                        ctx.request_repaint();
                    }
                })
                .ok();
        }
        Cache { map: Mutex::new(HashMap::new()), tx }
    })
}

/// Avatar texture for an e-mail, if it is already available (otherwise it is queued).
pub fn get(ctx: &egui::Context, email: &str) -> Option<TextureHandle> {
    if !ENABLED.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    let email = email.trim().to_lowercase();
    if email.is_empty() || !email.contains('@') {
        return None;
    }
    let c = cache();
    let mut map = c.map.lock();
    match map.get(&email) {
        Some(State::Ready(t)) => Some(t.clone()),
        Some(_) => None,
        None => {
            map.insert(email.clone(), State::Pending);
            let _ = c.tx.send((email, ctx.clone()));
            None
        }
    }
}

fn cache_dir() -> PathBuf {
    crate::settings::config_dir().join("avatars")
}

fn url_for(email: &str) -> String {
    // GitHub "noreply" addresses: 12345+login@users.noreply.github.com / login@users.noreply.github.com
    if let Some(local) = email.strip_suffix("@users.noreply.github.com") {
        if let Some((id, _)) = local.split_once('+') {
            if id.chars().all(|c| c.is_ascii_digit()) {
                return format!("https://avatars.githubusercontent.com/u/{id}?s=64&v=4");
            }
        }
        let login = local.split('+').next_back().unwrap_or(local);
        return format!("https://github.com/{login}.png?size=64");
    }
    format!("https://www.gravatar.com/avatar/{:x}?s=64&d=404", md5::compute(email.as_bytes()))
}

fn fetch(email: &str) -> Option<Vec<u8>> {
    let key = format!("{:x}", md5::compute(email.as_bytes()));
    let dir = cache_dir();
    let file = dir.join(format!("{key}.img"));
    let none = dir.join(format!("{key}.none"));
    let fresh = |p: &PathBuf| p.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).map(|e| e < Duration::from_secs(7 * 86400)).unwrap_or(false);
    if file.exists() && fresh(&file) {
        return std::fs::read(&file).ok();
    }
    if none.exists() && fresh(&none) {
        return None;
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .proxy(ureq::Proxy::try_from_env())
        .tls_config(ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
        .user_agent("FalconGit")
        .build()
        .into();
    let _ = std::fs::create_dir_all(&dir);
    match agent.get(&url_for(email)).call() {
        Ok(mut resp) if resp.status().as_u16() == 200 => {
            let mut bytes = Vec::new();
            resp.body_mut().with_config().limit(2 * 1024 * 1024).reader().read_to_end(&mut bytes).ok()?;
            let _ = std::fs::write(&file, &bytes);
            Some(bytes)
        }
        Ok(resp) if resp.status().as_u16() == 404 => {
            let _ = std::fs::write(&none, b"");
            None
        }
        // network errors: retry on next start
        _ => None,
    }
}

fn decode(bytes: &[u8]) -> Option<ColorImage> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn urls() {
        assert_eq!(super::url_for("12345+bob@users.noreply.github.com"), "https://avatars.githubusercontent.com/u/12345?s=64&v=4");
        assert!(super::url_for("alice@example.com").starts_with("https://www.gravatar.com/avatar/"));
    }
}
