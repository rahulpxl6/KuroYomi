//! Security primitives: Windows DPAPI secret storage, hardened PBKDF2-HMAC-SHA256 PIN hashing,
//! and Windows Hello (fingerprint / face / Windows PIN) verification via `UserConsentVerifier`.

use base64::{Engine, engine::general_purpose::STANDARD as B64};
use sha2::{Digest, Sha256};

const PBKDF2_ITERS: u32 = 100_000;
const PBKDF2_PREFIX: &str = "pbkdf2-v1$";
const LEGACY_PREFIX: &[u8] = b"nanoyomi-plus-pin-v1:";
const DPAPI_PREFIX: &str = "dpapi:";
#[cfg(windows)]
const DPAPI_ENTROPY: &[u8] = b"nanoyomi-plus-dpapi-v1";

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut k_pad = [0u8; BLOCK];
    if key.len() > BLOCK {
        let h = Sha256::digest(key);
        k_pad[..32].copy_from_slice(&h);
    } else {
        k_pad[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; BLOCK];
    let mut opad = [0x5cu8; BLOCK];
    for i in 0..BLOCK {
        ipad[i] ^= k_pad[i];
        opad[i] ^= k_pad[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_hash = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let out = outer.finalize();
    let mut buf = [0u8; 32];
    buf.copy_from_slice(&out);
    buf
}

fn pbkdf2_sha256(password: &[u8], salt: &[u8], iters: u32) -> [u8; 32] {
    let mut block = Vec::with_capacity(salt.len() + 4);
    block.extend_from_slice(salt);
    block.extend_from_slice(&1u32.to_be_bytes());
    let mut u = hmac_sha256(password, &block);
    let mut dk = u;
    for _ in 1..iters {
        u = hmac_sha256(password, &u);
        for (a, b) in dk.iter_mut().zip(u.iter()) {
            *a ^= *b;
        }
    }
    dk
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Computes a salted PBKDF2-HMAC-SHA256 PIN hash (`pbkdf2-v1$<iters>$<salt_b64>$<dk_b64>`).
pub fn pin_hash(pin: &str) -> String {
    let trimmed = pin.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut salt = [0u8; 16];
    let _ = getrandom::fill(&mut salt);
    let dk = pbkdf2_sha256(trimmed.as_bytes(), &salt, PBKDF2_ITERS);
    format!("{PBKDF2_PREFIX}{PBKDF2_ITERS}${}${}", B64.encode(salt), B64.encode(dk))
}

fn legacy_sha256(pin: &str) -> String {
    let mut h = Sha256::new();
    h.update(LEGACY_PREFIX);
    h.update(pin.trim().as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Verifies a PIN against either `pbkdf2-v1$...` or legacy SHA-256 hashes.
/// Returns `(matched, needs_rehash)`.
pub fn verify_pin(pin: &str, stored: &str) -> (bool, bool) {
    let trimmed = pin.trim();
    let stored = stored.trim();
    if stored.is_empty() || trimmed.is_empty() {
        return (false, false);
    }
    if let Some(rest) = stored.strip_prefix(PBKDF2_PREFIX) {
        let mut parts = rest.split('$');
        let (Some(iters_s), Some(salt_b64), Some(hash_b64)) = (parts.next(), parts.next(), parts.next()) else {
            return (false, false);
        };
        let Ok(iters) = iters_s.parse::<u32>() else { return (false, false) };
        let (Ok(salt), Ok(expected)) = (B64.decode(salt_b64), B64.decode(hash_b64)) else {
            return (false, false);
        };
        if iters == 0 || iters > 5_000_000 || expected.len() != 32 {
            return (false, false);
        }
        let dk = pbkdf2_sha256(trimmed.as_bytes(), &salt, iters);
        let ok = ct_eq(&dk, &expected);
        (ok, ok && iters < PBKDF2_ITERS)
    } else {
        let leg = legacy_sha256(trimmed);
        let ok = ct_eq(leg.as_bytes(), stored.as_bytes());
        (ok, ok)
    }
}

/// Encrypts a secret at rest using Windows DPAPI (`CryptProtectData`), returning `"dpapi:<base64>"`.
/// Empty strings remain empty; non-Windows targets pass through unchanged.
pub fn protect_secret(plain: &str) -> String {
    if plain.is_empty() || plain.starts_with(DPAPI_PREFIX) {
        return plain.to_owned();
    }
    #[cfg(windows)]
    {
        if let Some(enc) = dpapi_protect(plain.as_bytes()) {
            return format!("{DPAPI_PREFIX}{}", B64.encode(enc));
        }
    }
    plain.to_owned()
}

/// Decrypts a `"dpapi:<base64>"` secret, or transparently returns legacy plaintext strings as-is.
pub fn unprotect_secret(stored: &str) -> String {
    let Some(b64) = stored.strip_prefix(DPAPI_PREFIX) else {
        return stored.to_owned();
    };
    #[cfg(windows)]
    {
        if let Ok(raw) = B64.decode(b64)
            && let Some(dec) = dpapi_unprotect(&raw)
            && let Ok(text) = String::from_utf8(dec)
        {
            return text;
        }
        String::new()
    }
    #[cfg(not(windows))]
    {
        let _ = b64;
        String::new()
    }
}

#[cfg(windows)]
fn dpapi_protect(data: &[u8]) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData};
    use windows::core::PCWSTR;
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let entropy = CRYPT_INTEGER_BLOB { cbData: DPAPI_ENTROPY.len() as u32, pbData: DPAPI_ENTROPY.as_ptr() as *mut u8 };
        let mut output = CRYPT_INTEGER_BLOB::default();
        CryptProtectData(&input, PCWSTR::null(), Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output).ok()?;
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let out = slice.to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as *mut _)));
        Some(out)
    }
}

#[cfg(windows)]
fn dpapi_unprotect(data: &[u8]) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData};
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let entropy = CRYPT_INTEGER_BLOB { cbData: DPAPI_ENTROPY.len() as u32, pbData: DPAPI_ENTROPY.as_ptr() as *mut u8 };
        let mut output = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(&input, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output).ok()?;
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let out = slice.to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as *mut _)));
        Some(out)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelloAvailability {
    Available,
    NotConfigured,
    DeviceNotPresent,
    NotAvailable,
}

impl HelloAvailability {
    pub fn is_available(self) -> bool {
        self == Self::Available
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Available => "Windows Hello is ready (fingerprint, face, or PIN)",
            Self::NotConfigured => "Windows Hello is not set up in Windows Settings",
            Self::DeviceNotPresent => "No Windows Hello sensor or PIN device detected",
            Self::NotAvailable => "Windows Hello is unavailable on this system",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelloResult {
    Verified,
    Cancelled,
    Failed(String),
}

/// Checks whether Windows Hello (fingerprint / face / Windows PIN) is available. Run off the UI thread.
pub fn hello_availability() -> HelloAvailability {
    #[cfg(windows)]
    {
        use windows::Security::Credentials::UI::{UserConsentVerifier, UserConsentVerifierAvailability};
        use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
        unsafe {
            let hr = RoInitialize(RO_INIT_MULTITHREADED);
            let res = (|| {
                let op = UserConsentVerifier::CheckAvailabilityAsync().ok()?;
                op.join().ok()
            })();
            if hr.is_ok() {
                RoUninitialize();
            }
            match res {
                Some(UserConsentVerifierAvailability::Available) => HelloAvailability::Available,
                Some(UserConsentVerifierAvailability::DeviceNotPresent) => HelloAvailability::DeviceNotPresent,
                Some(UserConsentVerifierAvailability::NotConfiguredForUser) => HelloAvailability::NotConfigured,
                _ => HelloAvailability::NotAvailable,
            }
        }
    }
    #[cfg(not(windows))]
    {
        HelloAvailability::NotAvailable
    }
}

/// Extracts the native Win32 `HWND` for a GPUI window so system modals (like Windows Hello)
/// attach cleanly as owned dialogs instead of opening a separate taskbar window.
pub fn window_hwnd(window: &gpui::Window) -> Option<isize> {
    #[cfg(windows)]
    {
        use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(win32) = handle.as_raw()
        {
            return Some(win32.hwnd.get());
        }
    }
    #[cfg(not(windows))]
    let _ = window;
    None
}

/// Prompts Windows Hello verification (fingerprint / face / Windows PIN). Run off the UI thread.
pub fn verify_windows_hello(message: &str, hwnd: Option<isize>) -> HelloResult {
    #[cfg(windows)]
    {
        use windows::Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier};
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::WinRT::{IUserConsentVerifierInterop, RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
        use windows::core::HSTRING;
        unsafe {
            let hr = RoInitialize(RO_INIT_MULTITHREADED);
            let msg = HSTRING::from(message);
            let outcome = (|| -> Result<UserConsentVerificationResult, windows::core::Error> {
                let op = if let Some(raw) = hwnd.filter(|&h| h != 0) {
                    let interop: IUserConsentVerifierInterop = windows::core::factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
                    crate::diag::record(3, "hello", &format!("RequestVerificationForWindowAsync hwnd=0x{raw:x}"));
                    interop.RequestVerificationForWindowAsync(HWND(raw as *mut _), &msg)?
                } else {
                    crate::diag::record(1, "hello", "Missing owner HWND; falling back to RequestVerificationAsync");
                    UserConsentVerifier::RequestVerificationAsync(&msg)?
                };
                op.join()
            })();
            if hr.is_ok() {
                RoUninitialize();
            }
            match outcome {
                Ok(UserConsentVerificationResult::Verified) => HelloResult::Verified,
                Ok(UserConsentVerificationResult::Canceled) => HelloResult::Cancelled,
                Ok(UserConsentVerificationResult::DeviceNotPresent) => HelloResult::Failed("No Windows Hello device present.".into()),
                Ok(UserConsentVerificationResult::NotConfiguredForUser) => HelloResult::Failed("Windows Hello is not configured for this user.".into()),
                Ok(UserConsentVerificationResult::RetriesExhausted) => HelloResult::Failed("Too many failed attempts.".into()),
                Ok(UserConsentVerificationResult::DeviceBusy) => HelloResult::Failed("Windows Hello device is busy.".into()),
                Ok(UserConsentVerificationResult::DisabledByPolicy) => HelloResult::Failed("Windows Hello is disabled by policy.".into()),
                Ok(_) => HelloResult::Failed("Windows Hello verification failed.".into()),
                Err(e) => HelloResult::Failed(format!("Windows Hello error: {e}")),
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (message, hwnd);
        HelloResult::Failed("Windows Hello is only available on Windows.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pbkdf2_pin_round_trips_and_upgrades_legacy_sha256() {
        let h = pin_hash("2468");
        assert!(h.starts_with(PBKDF2_PREFIX));
        assert_eq!(verify_pin("2468", &h), (true, false));
        assert_eq!(verify_pin("9999", &h), (false, false));

        // Legacy hash must still unlock and signal rehash upgrade.
        let leg = legacy_sha256("1357");
        assert_eq!(verify_pin("1357", &leg), (true, true));
        assert_eq!(verify_pin("0000", &leg), (false, false));
    }

    #[test]
    fn dpapi_round_trips_secret_values() {
        let secret = "tok_live_987654321_abc";
        let protected = protect_secret(secret);
        #[cfg(windows)]
        {
            assert!(protected.starts_with(DPAPI_PREFIX));
            assert!(!protected.contains(secret));
        }
        assert_eq!(unprotect_secret(&protected), secret);
        assert_eq!(unprotect_secret("legacy-plain"), "legacy-plain");
        assert_eq!(protect_secret(""), "");
    }
}
