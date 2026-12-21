//! Crash log: panics are written to `crash.log` in the configuration folder (the Windows
//! build has no console), and a crash is reported at the next start.

use std::io::Write;
use std::path::PathBuf;

const MAX_LOG: u64 = 256 * 1024;

pub fn log_path() -> PathBuf {
    crate::settings::config_dir().join("crash.log")
}

/// Holds the message of a crash not reported to the user yet.
fn pending_path() -> PathBuf {
    crate::settings::config_dir().join("crash.pending")
}

/// Logs every panic. Those of the main thread close the application; those of background
/// jobs are caught (see `jobs`) and only logged.
pub fn install() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("?").to_string();
        let what = describe(info.payload(), info.location());
        let line = format!("{} FalconGit {} [{name}] {what}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), env!("CARGO_PKG_VERSION"));
        let path = log_path();
        let _ = std::fs::create_dir_all(crate::settings::config_dir());
        if path.metadata().map(|m| m.len() > MAX_LOG).unwrap_or(false) {
            let _ = std::fs::remove_file(&path);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = f.write_all(line.as_bytes());
        }
        if name == "main" {
            let _ = std::fs::write(pending_path(), what);
        }
        default(info);
    }));
}

fn describe(payload: &(dyn std::any::Any + Send), at: Option<&std::panic::Location>) -> String {
    let msg = payload.downcast_ref::<String>().cloned().or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_else(|| "unknown panic".into());
    match at {
        Some(l) => format!("{msg} ({}:{})", l.file(), l.line()),
        None => msg,
    }
}

/// The crash that closed the previous session, reported once.
pub fn take_pending() -> Option<String> {
    let p = pending_path();
    let s = std::fs::read_to_string(&p).ok()?;
    let _ = std::fs::remove_file(&p);
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_panics() {
        assert_eq!(describe(&"boom", None), "boom");
        assert_eq!(describe(&"boom".to_string(), None), "boom");
        assert_eq!(describe(&42u8, None), "unknown panic");
    }
}
