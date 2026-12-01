//! Protection of tokens stored in the settings file.
//!
//! On Windows secrets are encrypted with DPAPI (bound to the current user).
//! On other platforms the settings file is created with 0600 permissions and
//! secrets are stored base64-encoded (obfuscated, not encrypted).

use crate::settings::Settings;
use base64::Engine as _;

const PREFIX_DPAPI: &str = "dpapi:";
const PREFIX_B64: &str = "b64:";

#[cfg(windows)]
fn protect(data: &[u8]) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CRYPT_INTEGER_BLOB};
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        let ok = CryptProtectData(&input, std::ptr::null(), std::ptr::null(), std::ptr::null(), std::ptr::null(), 0, &mut output);
        if ok == 0 {
            return None;
        }
        let v = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData as _);
        Some(v)
    }
}

#[cfg(windows)]
fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptUnprotectData, CRYPT_INTEGER_BLOB};
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        let ok = CryptUnprotectData(&input, std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null(), 0, &mut output);
        if ok == 0 {
            return None;
        }
        let v = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData as _);
        Some(v)
    }
}

fn enc(s: &str) -> String {
    if s.is_empty() || s.starts_with(PREFIX_DPAPI) || s.starts_with(PREFIX_B64) {
        return s.to_string();
    }
    #[cfg(windows)]
    if let Some(v) = protect(s.as_bytes()) {
        return format!("{PREFIX_DPAPI}{}", base64::engine::general_purpose::STANDARD.encode(v));
    }
    format!("{PREFIX_B64}{}", base64::engine::general_purpose::STANDARD.encode(s.as_bytes()))
}

fn dec(s: &str) -> String {
    if let Some(rest) = s.strip_prefix(PREFIX_B64) {
        return base64::engine::general_purpose::STANDARD
            .decode(rest)
            .ok()
            .and_then(|v| String::from_utf8(v).ok())
            .unwrap_or_default();
    }
    if let Some(_rest) = s.strip_prefix(PREFIX_DPAPI) {
        #[cfg(windows)]
        {
            return base64::engine::general_purpose::STANDARD
                .decode(_rest)
                .ok()
                .and_then(|v| unprotect(&v))
                .and_then(|v| String::from_utf8(v).ok())
                .unwrap_or_default();
        }
        #[cfg(not(windows))]
        return String::new();
    }
    s.to_string()
}

pub fn encrypt_settings(s: &mut Settings) {
    for a in &mut s.accounts {
        a.token = enc(&a.token);
    }
    for c in &mut s.saved_credentials {
        c.password = enc(&c.password);
    }
    s.update_token = enc(&s.update_token);
}

pub fn decrypt_settings(s: &mut Settings) {
    for a in &mut s.accounts {
        a.token = dec(&a.token);
    }
    for c in &mut s.saved_credentials {
        c.password = dec(&c.password);
    }
    s.update_token = dec(&s.update_token);
}

#[cfg(test)]
mod tests {
    #[test]
    fn roundtrip() {
        let e = super::enc("secret-token");
        assert_ne!(e, "secret-token");
        assert_eq!(super::dec(&e), "secret-token");
    }
}
