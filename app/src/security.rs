//! Security primitives: Windows DPAPI secret storage, hardened PBKDF2-HMAC-SHA256 PIN hashing,
//! and Windows Hello (fingerprint / face / Windows PIN) verification via `UserConsentVerifier`.

use base64::{Engine, engine::general_purpose::STANDARD as B64};
use sha2::{Digest, Sha256};
use std::fmt;
use zeroize::{Zeroize, Zeroizing};

const PBKDF2_ITERS: u32 = 100_000;
const MIN_PBKDF2_ITERS: u32 = 10_000;
const MAX_PBKDF2_ITERS: u32 = 1_000_000;
const PBKDF2_PREFIX: &str = "pbkdf2-v1$";
// Kept stable across the KuroYomi rebrand so existing DPAPI secrets and legacy PIN hashes stay readable.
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
    k_pad.zeroize();
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let mut inner_hash = inner.finalize();
    ipad.zeroize();
    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let mut out = outer.finalize();
    opad.zeroize();
    inner_hash.zeroize();
    let mut buf = [0u8; 32];
    buf.copy_from_slice(&out);
    out.zeroize();
    buf
}

fn pbkdf2_sha256(password: &[u8], salt: &[u8], iters: u32) -> [u8; 32] {
    let mut block = Vec::with_capacity(salt.len() + 4);
    block.extend_from_slice(salt);
    block.extend_from_slice(&1u32.to_be_bytes());
    let mut u = hmac_sha256(password, &block);
    block.zeroize();
    let mut dk = u;
    for _ in 1..iters {
        u = hmac_sha256(password, &u);
        for (a, b) in dk.iter_mut().zip(u.iter()) {
            *a ^= *b;
        }
    }
    u.zeroize();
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
/// Returns an error if the OS CSPRNG fails rather than silently hashing with a zero salt.
pub fn try_pin_hash(pin: &str) -> Result<String, &'static str> {
    let trimmed = pin.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|_| "OS randomness generator failed while hashing PIN")?;
    let mut dk = pbkdf2_sha256(trimmed.as_bytes(), &salt, PBKDF2_ITERS);
    let out = format!("{PBKDF2_PREFIX}{PBKDF2_ITERS}${}${}", B64.encode(salt), B64.encode(dk));
    salt.zeroize();
    dk.zeroize();
    Ok(out)
}

/// Computes a salted PBKDF2-HMAC-SHA256 PIN hash (`pbkdf2-v1$<iters>$<salt_b64>$<dk_b64>`).
#[cfg(test)]
pub fn pin_hash(pin: &str) -> String {
    try_pin_hash(pin).expect("OS randomness generator unavailable")
}

fn legacy_sha256(pin: &str) -> String {
    let mut h = Sha256::new();
    h.update(LEGACY_PREFIX);
    h.update(pin.trim().as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Verifies a PIN against either `pbkdf2-v1$...` or legacy SHA-256 hashes.
/// Returns `(matched, needs_rehash)`. Run off the UI thread.
pub fn verify_pin(pin: &str, stored: &str) -> (bool, bool) {
    let trimmed = pin.trim();
    let stored = stored.trim();
    if stored.is_empty() || trimmed.is_empty() {
        return (false, false);
    }
    if let Some(rest) = stored.strip_prefix(PBKDF2_PREFIX) {
        let mut parts = rest.split('$');
        let (Some(iters_s), Some(salt_b64), Some(hash_b64), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
            return (false, false);
        };
        let Ok(iters) = iters_s.parse::<u32>() else { return (false, false) };
        let (Ok(mut salt), Ok(mut expected)) = (B64.decode(salt_b64), B64.decode(hash_b64)) else {
            return (false, false);
        };
        if !(MIN_PBKDF2_ITERS..=MAX_PBKDF2_ITERS).contains(&iters) || salt.is_empty() || expected.len() != 32 {
            salt.zeroize();
            expected.zeroize();
            return (false, false);
        }
        let mut dk = pbkdf2_sha256(trimmed.as_bytes(), &salt, iters);
        let ok = ct_eq(&dk, &expected);
        salt.zeroize();
        dk.zeroize();
        expected.zeroize();
        (ok, ok && iters < PBKDF2_ITERS)
    } else {
        let mut leg = legacy_sha256(trimmed);
        let ok = ct_eq(leg.as_bytes(), stored.as_bytes());
        leg.zeroize();
        (ok, ok)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecryptError {
    InvalidEncoding,
    DpapiFailed,
    InvalidUtf8,
    #[cfg_attr(windows, allow(dead_code))]
    UnsupportedPlatform,
}

impl fmt::Display for DecryptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidEncoding => f.write_str("invalid base64 encoding"),
            Self::DpapiFailed => f.write_str("Windows DPAPI decryption failed"),
            Self::InvalidUtf8 => f.write_str("decrypted secret is not valid UTF-8"),
            Self::UnsupportedPlatform => f.write_str("DPAPI secrets cannot be decrypted on this platform"),
        }
    }
}

impl std::error::Error for DecryptError {}

#[cfg(not(windows))]
fn warn_no_os_keyring() {
    static WARNED: std::sync::Once = std::sync::Once::new();
    WARNED.call_once(|| {
        crate::diag::record(1, "security", "OS keyring encryption is not configured on this platform; secrets are stored unprotected at rest.");
    });
}

/// Encrypts a secret at rest using Windows DPAPI (`CryptProtectData`), returning `"dpapi:<base64>"`.
/// Empty strings remain empty; non-Windows targets warn once and pass through unchanged.
pub fn protect_secret(plain: &str) -> String {
    if plain.is_empty() || plain.starts_with(DPAPI_PREFIX) {
        return plain.to_owned();
    }
    #[cfg(windows)]
    {
        if let Some(enc) = dpapi_protect(plain.as_bytes()) {
            return format!("{DPAPI_PREFIX}{}", B64.encode(enc));
        }
        tracing::warn!(target: "security", "DPAPI CryptProtectData failed; secret could not be encrypted");
    }
    #[cfg(not(windows))]
    warn_no_os_keyring();
    plain.to_owned()
}

/// Decrypts a `"dpapi:<base64>"` secret, returning a typed error instead of silently returning `""`.
/// Legacy plaintext strings are returned as `Ok(stored)`.
pub fn unprotect_secret_checked(stored: &str) -> Result<String, DecryptError> {
    let Some(b64) = stored.strip_prefix(DPAPI_PREFIX) else {
        return Ok(stored.to_owned());
    };
    #[cfg(windows)]
    {
        let raw = B64.decode(b64).map_err(|_| DecryptError::InvalidEncoding)?;
        let dec = dpapi_unprotect(&raw).ok_or(DecryptError::DpapiFailed)?;
        String::from_utf8(dec.to_vec()).map_err(|_| DecryptError::InvalidUtf8)
    }
    #[cfg(not(windows))]
    {
        let _ = b64;
        warn_no_os_keyring();
        Err(DecryptError::UnsupportedPlatform)
    }
}

/// Decrypts a `"dpapi:<base64>"` secret, or transparently returns legacy plaintext strings as-is.
#[cfg(test)]
pub fn unprotect_secret(stored: &str) -> String {
    unprotect_secret_checked(stored).unwrap_or_default()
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
        if output.pbData.is_null() {
            return (output.cbData == 0).then(Vec::new);
        }
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let out = slice.to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as *mut _)));
        Some(out)
    }
}

#[cfg(windows)]
fn dpapi_unprotect(data: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData};
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let entropy = CRYPT_INTEGER_BLOB { cbData: DPAPI_ENTROPY.len() as u32, pbData: DPAPI_ENTROPY.as_ptr() as *mut u8 };
        let mut output = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(&input, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output).ok()?;
        if output.pbData.is_null() {
            return (output.cbData == 0).then(|| Zeroizing::new(Vec::new()));
        }
        let slice = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let out = Zeroizing::new(slice.to_vec());
        slice.zeroize();
        let _ = LocalFree(Some(HLOCAL(output.pbData as *mut _)));
        Some(out)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelloAvailability {
    Checking,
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
            Self::Checking => "Checking Windows Hello availability…",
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
            let outcome = (|| -> Result<Option<UserConsentVerificationResult>, windows::core::Error> {
                let op = if let Some(raw) = hwnd.filter(|&h| h != 0) {
                    let owner = HWND(raw as *mut _);
                    if !windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(owner)).as_bool() {
                        crate::diag::record(1, "hello", "Owner HWND is no longer valid; cancelling Windows Hello prompt.");
                        return Ok(None);
                    }
                    let interop: IUserConsentVerifierInterop = windows::core::factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
                    crate::diag::record(3, "hello", &format!("RequestVerificationForWindowAsync hwnd=0x{raw:x}"));
                    interop.RequestVerificationForWindowAsync(owner, &msg)?
                } else {
                    crate::diag::record(1, "hello", "Missing owner HWND; falling back to RequestVerificationAsync");
                    UserConsentVerifier::RequestVerificationAsync(&msg)?
                };
                op.join().map(Some)
            })();
            if hr.is_ok() {
                RoUninitialize();
            }
            match outcome {
                Ok(None) => HelloResult::Cancelled,
                Ok(Some(UserConsentVerificationResult::Verified)) => HelloResult::Verified,
                Ok(Some(UserConsentVerificationResult::Canceled)) => HelloResult::Cancelled,
                Ok(Some(UserConsentVerificationResult::DeviceNotPresent)) => HelloResult::Failed("No Windows Hello device present.".into()),
                Ok(Some(UserConsentVerificationResult::NotConfiguredForUser)) => HelloResult::Failed("Windows Hello is not configured for this user.".into()),
                Ok(Some(UserConsentVerificationResult::RetriesExhausted)) => HelloResult::Failed("Too many failed attempts.".into()),
                Ok(Some(UserConsentVerificationResult::DeviceBusy)) => HelloResult::Failed("Windows Hello device is busy.".into()),
                Ok(Some(UserConsentVerificationResult::DisabledByPolicy)) => HelloResult::Failed("Windows Hello is disabled by policy.".into()),
                Ok(Some(_)) => HelloResult::Failed("Windows Hello verification failed.".into()),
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

    #[test]
    fn unprotect_checked_returns_typed_errors_and_verify_bounds_iters() {
        assert_eq!(unprotect_secret_checked("plain").unwrap(), "plain");
        assert!(unprotect_secret_checked("dpapi:!!!not-base64!!!").is_err());

        let salt = B64.encode([1u8; 16]);
        let dk = B64.encode(pbkdf2_sha256(b"2468", &[1u8; 16], 10_000));
        let too_low = format!("{PBKDF2_PREFIX}1000${salt}${dk}");
        let too_high = format!("{PBKDF2_PREFIX}2000000${salt}${dk}");
        let valid_upgrade = format!("{PBKDF2_PREFIX}10000${salt}${dk}");
        let trailing = format!("{valid_upgrade}$extra");
        assert_eq!(verify_pin("2468", &too_low), (false, false));
        assert_eq!(verify_pin("2468", &too_high), (false, false));
        assert_eq!(verify_pin("2468", &trailing), (false, false));
        assert_eq!(verify_pin("2468", &valid_upgrade), (true, true));
    }
}
