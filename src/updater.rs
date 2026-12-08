//! Self-update from GitHub releases.
//!
//! The latest release of the repository is read from the GitHub API, its
//! version (tag `vX.Y.Z`) is compared with the running version, and the asset
//! matching this platform is downloaded, checked against the SHA-256 digest
//! published by GitHub, then swapped in place of the running executable.

use anyhow::{anyhow, bail, Context as _, Result};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// `owner/name` of the repository publishing the releases.
pub fn repo_slug() -> String {
    let url = env!("CARGO_PKG_REPOSITORY");
    url.trim_end_matches('/').trim_end_matches(".git").rsplit('/').take(2).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("/")
}

pub fn current_version() -> &'static str {
    // debug builds can pretend to be another version to test updates
    #[cfg(debug_assertions)]
    if let Ok(v) = std::env::var("FALCONGIT_VERSION_OVERRIDE") {
        return Box::leak(v.into_boxed_str());
    }
    env!("CARGO_PKG_VERSION")
}

/// Name of the release asset built for this platform by the CI.
pub fn asset_name() -> Option<&'static str> {
    if cfg!(all(windows, target_arch = "x86_64")) {
        Some("FalconGit-windows-x64.exe")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("FalconGit-linux-x64")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("FalconGit-macos-arm64")
    } else {
        None
    }
}

#[derive(Clone, Debug)]
pub struct Asset {
    pub name: String,
    pub api_url: String,
    pub size: u64,
    pub sha256: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub tag: String,
    pub notes: String,
    pub page: String,
    pub published: String,
    pub asset: Option<Asset>,
}

/// Download progress shared with the UI.
#[derive(Clone, Default)]
pub struct Progress {
    pub done: Arc<AtomicU64>,
    pub total: Arc<AtomicU64>,
}

impl Progress {
    pub fn fraction(&self) -> f32 {
        let t = self.total.load(Ordering::Relaxed);
        if t == 0 {
            0.0
        } else {
            self.done.load(Ordering::Relaxed) as f32 / t as f32
        }
    }
}

fn parse_version(v: &str) -> Vec<u64> {
    v.trim()
        .trim_start_matches(['v', 'V'])
        .split(['-', '+'])
        .next()
        .unwrap_or_default()
        .split('.')
        .map(|p| p.parse().unwrap_or(0))
        .collect()
}

/// True when `remote` is strictly newer than `local` (numeric comparison of x.y.z).
pub fn is_newer(remote: &str, local: &str) -> bool {
    let (mut r, mut l) = (parse_version(remote), parse_version(local));
    let n = r.len().max(l.len());
    r.resize(n, 0);
    l.resize(n, 0);
    r > l
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(600)))
        .timeout_connect(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .proxy(ureq::Proxy::try_from_env())
        .tls_config(ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
        .user_agent(concat!("FalconGit/", env!("CARGO_PKG_VERSION")))
        .build()
        .new_agent()
}

fn get(url: &str, token: Option<&str>, accept: &str) -> Result<ureq::http::Response<ureq::Body>> {
    let mut req = agent().get(url).header("Accept", accept).header("X-GitHub-Api-Version", "2022-11-28");
    if let Some(t) = token.filter(|t| !t.trim().is_empty()) {
        req = req.header("Authorization", &format!("Bearer {}", t.trim()));
    }
    Ok(req.call()?)
}

/// Result of a (conditional) request for the latest release.
pub enum Fetched {
    /// unchanged since the request that returned this ETag
    NotModified,
    /// the release and the ETag to send next time
    Release(Box<Release>, Option<String>),
}

fn rate_limited(resp: &ureq::http::Response<ureq::Body>) -> bool {
    let status = resp.status().as_u16();
    (status == 403 || status == 429) && resp.headers().get("x-ratelimit-remaining").and_then(|v| v.to_str().ok()) == Some("0")
}

/// Fetches the latest published release. With `etag` (from a previous answer) GitHub
/// answers "not modified" without counting the request against the rate limit.
/// A token GitHub refuses (expired, revoked, no access) is dropped and the request
/// is retried anonymously, which is enough for a public repository.
pub fn fetch_latest(token: Option<&str>, etag: Option<&str>) -> Result<Fetched> {
    let slug = repo_slug();
    let url = format!("https://api.github.com/repos/{slug}/releases/latest");
    let token = token.map(str::trim).filter(|t| !t.is_empty());
    let request = |token: Option<&str>| -> Result<ureq::http::Response<ureq::Body>> {
        let mut req = agent().get(&url).header("Accept", "application/vnd.github+json").header("X-GitHub-Api-Version", "2022-11-28");
        if let Some(t) = token {
            req = req.header("Authorization", &format!("Bearer {t}"));
        }
        if let Some(e) = etag {
            req = req.header("If-None-Match", e);
        }
        Ok(req.call()?)
    };
    let mut resp = request(token)?;
    let mut status = resp.status().as_u16();
    if token.is_some() && matches!(status, 401 | 403 | 404) && !rate_limited(&resp) {
        let anon = request(None)?;
        if anon.status().is_success() || anon.status().as_u16() == 304 {
            resp = anon;
            status = resp.status().as_u16();
        }
    }
    if status == 304 {
        return Ok(Fetched::NotModified);
    }
    if rate_limited(&resp) {
        bail!("GitHub rate limit reached, FalconGit will check again later");
    }
    if status == 404 {
        if token.is_none() {
            bail!("No release found. If the repository {slug} is private, add a GitHub token (repo scope) in Preferences > About, or connect your GitHub account in Integrations.");
        }
        bail!("No published release found for {slug} (or the token has no access to it)");
    }
    if status == 401 || status == 403 {
        bail!("GitHub refused the request (HTTP {status}): check the token used for updates");
    }
    if status >= 400 {
        bail!("GitHub API error (HTTP {status})");
    }
    let new_etag = resp.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_string);
    let v: serde_json::Value = resp.body_mut().read_json()?;
    Ok(Fetched::Release(Box::new(parse_release(&v)), new_etag))
}

fn parse_release(v: &serde_json::Value) -> Release {
    let tag = v["tag_name"].as_str().unwrap_or_default().to_string();
    let wanted = asset_name();
    let asset = v["assets"].as_array().and_then(|a| {
        a.iter().find(|x| Some(x["name"].as_str().unwrap_or_default()) == wanted).map(|x| Asset {
            name: x["name"].as_str().unwrap_or_default().to_string(),
            api_url: x["url"].as_str().unwrap_or_default().to_string(),
            size: x["size"].as_u64().unwrap_or(0),
            sha256: x["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).map(|s| s.to_lowercase()),
        })
    });
    #[allow(unused_mut)]
    let mut notes = v["body"].as_str().unwrap_or_default().to_string();
    // debug builds can show other notes to test their rendering
    #[cfg(debug_assertions)]
    if let Some(n) = std::env::var("FALCONGIT_NOTES_OVERRIDE").ok().and_then(|p| std::fs::read_to_string(p).ok()) {
        notes = n;
    }
    Release {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        tag,
        notes,
        page: v["html_url"].as_str().unwrap_or_default().to_string(),
        published: v["published_at"].as_str().unwrap_or_default().chars().take(10).collect(),
        asset,
    }
}

/// Fetches the latest published release.
pub fn latest_release(token: Option<&str>) -> Result<Release> {
    match fetch_latest(token, None)? {
        Fetched::Release(r, _) => Ok(*r),
        Fetched::NotModified => bail!("unexpected \"not modified\" answer"),
    }
}

/// Returns the latest release when it is newer than the running version.
pub fn check(token: Option<&str>) -> Result<Option<Release>> {
    let r = latest_release(token)?;
    Ok(if is_newer(&r.version, current_version()) { Some(r) } else { None })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sibling(exe: &Path, suffix: &str) -> PathBuf {
    let name = exe.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "falcongit".into());
    exe.with_file_name(format!("{name}{suffix}"))
}

/// Downloads the release asset, verifies it and replaces the running executable.
/// Returns the path of the (new) executable to restart.
pub fn install(release: &Release, token: Option<&str>, progress: &Progress) -> Result<PathBuf> {
    let asset = release
        .asset
        .as_ref()
        .ok_or_else(|| anyhow!("Release {} has no build for this platform ({})", release.tag, asset_name().unwrap_or("unknown")))?;
    let exe = std::env::current_exe().context("cannot locate the running executable")?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    let tmp = sibling(&exe, ".new");

    // ---- download (the API URL redirects to the storage host; the token is not forwarded there)
    let mut resp = get(&asset.api_url, token, "application/octet-stream")?;
    let mut status = resp.status().as_u16();
    if token.is_some_and(|t| !t.trim().is_empty()) && matches!(status, 401 | 403 | 404) {
        // refused token: public repositories can be downloaded anonymously
        resp = get(&asset.api_url, None, "application/octet-stream")?;
        status = resp.status().as_u16();
    }
    if status >= 400 {
        bail!("Download failed (HTTP {status})");
    }
    let total = resp.body().content_length().unwrap_or(asset.size);
    progress.total.store(total, Ordering::Relaxed);
    progress.done.store(0, Ordering::Relaxed);
    let mut reader = resp.body_mut().with_config().limit(1024 * 1024 * 1024).reader();
    let mut file = std::fs::File::create(&tmp).with_context(|| {
        format!("Cannot write next to {} — is the folder read-only? Download the new version manually from the release page.", exe.display())
    })?;
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        ctx.update(&buf[..n]);
        done += n as u64;
        progress.done.store(done, Ordering::Relaxed);
    }
    file.flush()?;
    drop(file);

    // ---- verification
    let cleanup = |e: anyhow::Error| -> anyhow::Error {
        let _ = std::fs::remove_file(&tmp);
        e
    };
    if asset.size > 0 && done != asset.size {
        return Err(cleanup(anyhow!("Incomplete download ({done} of {} bytes)", asset.size)));
    }
    if let Some(expected) = &asset.sha256 {
        let got = hex(ctx.finish().as_ref());
        if &got != expected {
            return Err(cleanup(anyhow!("Checksum mismatch: the downloaded file is corrupted (expected sha256 {expected}, got {got})")));
        }
    }

    // ---- swap executables
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).map_err(|e| cleanup(e.into()))?;
        std::fs::rename(&tmp, &exe).map_err(|e| cleanup(anyhow!("Cannot replace {}: {e}", exe.display())))?;
    }
    #[cfg(windows)]
    {
        // A running .exe cannot be overwritten but it can be renamed.
        let old = sibling(&exe, ".old");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(&exe, &old).map_err(|e| cleanup(anyhow!("Cannot move the running executable aside: {e}")))?;
        if let Err(e) = std::fs::rename(&tmp, &exe) {
            let _ = std::fs::rename(&old, &exe);
            return Err(cleanup(anyhow!("Cannot install the new executable: {e}")));
        }
    }
    Ok(exe)
}

/// Starts the new executable (the caller then closes the current window).
pub fn relaunch(exe: &Path) -> Result<()> {
    std::process::Command::new(exe).args(std::env::args_os().skip(1)).spawn().context("cannot start the new version")?;
    Ok(())
}

/// Removes leftovers of a previous update (`<exe>.old`, `<exe>.new`).
pub fn cleanup_previous() {
    if let Ok(exe) = std::env::current_exe() {
        let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
        for s in [".old", ".new"] {
            let p = sibling(&exe, s);
            if p.exists() {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("1.0", "0.99.99"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0-beta", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
    }

    #[test]
    fn slug() {
        assert_eq!(repo_slug(), "loicdelaunay/FalconGit");
    }
}
