//! Choice of the graphics card (GPU) FalconGit renders with.
//!
//! The renderer is OpenGL, which has no API to pick a GPU: the choice is made before the
//! window is created, the way the operating system expects it.
//! - Windows: the per-application graphics preference of Windows (Settings > System >
//!   Display > Graphics, stored under `HKCU\Software\Microsoft\DirectX\UserGpuPreferences`),
//!   which the GPU drivers follow since Windows 10 20H1.
//! - Linux: PRIME offloading variables (`DRI_PRIME` for Mesa, `__NV_PRIME_RENDER_OFFLOAD`
//!   for the NVIDIA driver), unless they are already set in the environment.

use crate::settings::GpuPreference;

/// Applies `pref` for the next GPU context. `written` remembers whether FalconGit set the
/// Windows preference itself, so that "Auto" only removes a value FalconGit wrote (and
/// never one the user chose in the Windows settings). Returns true when `written` changed.
pub fn apply(pref: GpuPreference, written: &mut bool) -> bool {
    let before = *written;
    #[cfg(windows)]
    imp::apply_windows(pref, written);
    #[cfg(target_os = "linux")]
    apply_linux(pref);
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = pref;
    before != *written
}

#[cfg(target_os = "linux")]
fn apply_linux(pref: GpuPreference) {
    let set_default = |k: &str, v: &str| {
        if std::env::var_os(k).is_none() {
            // called at start-up, before any other thread exists
            std::env::set_var(k, v);
        }
    };
    match pref {
        GpuPreference::Auto => {}
        GpuPreference::HighPerformance => {
            set_default("DRI_PRIME", "1");
            if std::path::Path::new("/proc/driver/nvidia").exists() {
                set_default("__NV_PRIME_RENDER_OFFLOAD", "1");
                set_default("__GLX_VENDOR_LIBRARY_NAME", "nvidia");
            }
        }
        GpuPreference::PowerSaving => set_default("DRI_PRIME", "0"),
    }
}

/// The graphics cards of this machine, as far as they can be listed.
#[derive(Clone, Debug, Default)]
pub struct GpuList {
    /// every hardware adapter
    pub all: Vec<String>,
    /// adapter Windows picks for "High performance"
    pub high_performance: Option<String>,
    /// adapter Windows picks for "Power saving"
    pub power_saving: Option<String>,
}

pub fn list() -> GpuList {
    #[cfg(windows)]
    return imp::list_windows();
    #[cfg(target_os = "linux")]
    return list_linux();
    #[cfg(not(any(windows, target_os = "linux")))]
    GpuList::default()
}

/// Display controllers from sysfs (vendor name and PCI ids; no product names without pci.ids).
#[cfg(target_os = "linux")]
fn list_linux() -> GpuList {
    let mut all = Vec::new();
    let Ok(dir) = std::fs::read_dir("/sys/class/drm") else { return GpuList::default() };
    let mut cards: Vec<_> = dir.flatten().map(|e| e.path()).filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("card") && !n.contains('-'))).collect();
    cards.sort();
    for c in cards {
        let read = |f: &str| std::fs::read_to_string(c.join("device").join(f)).ok().map(|s| s.trim().to_string());
        let (Some(vendor), Some(device)) = (read("vendor"), read("device")) else { continue };
        let name = match vendor.as_str() {
            "0x10de" => "NVIDIA",
            "0x1002" => "AMD",
            "0x8086" => "Intel",
            _ => "GPU",
        };
        let boot = read("boot_vga").as_deref() == Some("1");
        all.push(format!("{name} ({}:{}){}", vendor.trim_start_matches("0x"), device.trim_start_matches("0x"), if boot { " — drives the screen" } else { "" }));
    }
    GpuList { all, ..Default::default() }
}

/// "GL renderer — GL vendor" of the running context.
pub fn current(gl: &eframe::glow::Context) -> String {
    use eframe::glow::HasContext as _;
    // SAFETY: plain queries on the context eframe created and made current
    let (renderer, vendor) = unsafe { (gl.get_parameter_string(eframe::glow::RENDERER), gl.get_parameter_string(eframe::glow::VENDOR)) };
    if vendor.is_empty() || renderer.contains(&vendor) {
        renderer
    } else {
        format!("{renderer} — {vendor}")
    }
}

#[cfg(windows)]
mod imp {
    use super::GpuList;
    use crate::settings::GpuPreference;
    use windows_sys::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};

    const KEY: &str = "Software\\Microsoft\\DirectX\\UserGpuPreferences";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn apply_windows(pref: GpuPreference, written: &mut bool) {
        // the value is named after the full path of the executable, as Windows writes it
        let Ok(exe) = std::env::current_exe() else { return };
        let exe = exe.to_string_lossy().trim_start_matches(r"\\?\").to_string();
        let (key, name) = (wide(KEY), wide(&exe));
        let data = match pref {
            GpuPreference::Auto => {
                if *written {
                    // SAFETY: valid NUL-terminated wide strings
                    let rc = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
                    if rc == 0 || rc == 2 {
                        *written = false;
                    }
                }
                return;
            }
            GpuPreference::HighPerformance => wide("GpuPreference=2;"),
            GpuPreference::PowerSaving => wide("GpuPreference=1;"),
        };
        // SAFETY: valid NUL-terminated wide strings; the size includes the terminating NUL
        let rc = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32) };
        if rc == 0 {
            *written = true;
        }
    }

    pub fn list_windows() -> GpuList {
        use windows::Win32::Graphics::Dxgi::{
            CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory6, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_GPU_PREFERENCE, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, DXGI_GPU_PREFERENCE_MINIMUM_POWER,
        };
        let name_of = |a: &IDXGIAdapter1| -> Option<String> {
            // SAFETY: COM call on a valid adapter
            let d = unsafe { a.GetDesc1() }.ok()?;
            if (d.Flags as i32) & DXGI_ADAPTER_FLAG_SOFTWARE.0 != 0 {
                return None;
            }
            let end = d.Description.iter().position(|&c| c == 0).unwrap_or(d.Description.len());
            Some(String::from_utf16_lossy(&d.Description[..end]))
        };
        let mut out = GpuList::default();
        // SAFETY: COM calls on interfaces returned by DXGI
        unsafe {
            let Ok(f) = CreateDXGIFactory1::<IDXGIFactory6>() else { return out };
            let mut i = 0;
            while let Ok(a) = f.EnumAdapterByGpuPreference::<IDXGIAdapter1>(i, DXGI_GPU_PREFERENCE(0)) {
                if let Some(n) = name_of(&a) {
                    if !out.all.contains(&n) {
                        out.all.push(n);
                    }
                }
                i += 1;
            }
            out.high_performance = f.EnumAdapterByGpuPreference::<IDXGIAdapter1>(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE).ok().and_then(|a| name_of(&a));
            out.power_saving = f.EnumAdapterByGpuPreference::<IDXGIAdapter1>(0, DXGI_GPU_PREFERENCE_MINIMUM_POWER).ok().and_then(|a| name_of(&a));
        }
        out
    }
}
