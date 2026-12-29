//! MangaDex personal OAuth refresh-token renewal and concurrency guard.

use super::*;

static MD_RENEWING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static MD_LAST_ATTEMPT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// RAII guard preventing overlapping MangaDex refresh-token rotations across startup, scheduler, and manual clicks.
pub struct MangaDexRenewGuard;

impl Drop for MangaDexRenewGuard {
    fn drop(&mut self) {
        MD_RENEWING.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Attempts to start a MangaDex token refresh; if `respect_backoff` is true, enforces a 5m cooldown after the last attempt.
pub fn try_begin_mangadex_renew(now: i64, respect_backoff: bool) -> Option<MangaDexRenewGuard> {
    if respect_backoff {
        let last = MD_LAST_ATTEMPT.load(std::sync::atomic::Ordering::Relaxed);
        if last != 0 && now >= last && now - last < 5 * 60_000 {
            return None;
        }
    }
    if MD_RENEWING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return None;
    }
    MD_LAST_ATTEMPT.store(now, std::sync::atomic::Ordering::Relaxed);
    Some(MangaDexRenewGuard)
}

/// Auto-renews a MangaDex OAuth access token using a user-supplied personal refresh token.
/// Returns `(access_token, new_refresh_token, expires_epoch_ms)`.
pub fn refresh_mangadex_auth(refresh_token: &str) -> Result<(String, String, i64), String> {
    let ag = http::agent();
    refresh_mangadex_auth_at(
        &ag,
        "https://auth.mangadex.org/realms/mangadex/protocol/openid-connect/token",
        refresh_token,
    )
}

pub(crate) fn refresh_mangadex_auth_at(ag: &ureq::Agent, endpoint: &str, refresh_token: &str) -> Result<(String, String, i64), String> {
    let rt = refresh_token.trim();
    if rt.is_empty() {
        return Err("Enter a MangaDex refresh token first.".into());
    }
    if rt.bytes().any(|b| b < b' ' || b == 0x7f) {
        return Err("MangaDex refresh token contains invalid control characters.".into());
    }
    let form = [("grant_type", "refresh_token"), ("refresh_token", rt), ("client_id", "personal-client")];
    let res = crate::net::execute_with_retry_for(endpoint, 2, false, false, || {
        ag.post(endpoint)
            .config()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(15)))
            .build()
            .header("User-Agent", http::ua())
            .send_form(form)
    })
    .map_err(|e| format!("MangaDex auth renewal failed: {}", crate::net::redact_log(&e.to_string().replace(rt, "[redacted]"))))?;
    let status = res.status().as_u16();
    let text = crate::net::read_string_capped(res, 1024 * 1024)
        .map_err(|e| crate::net::redact_log(&e.replace(rt, "[redacted]")))?;
    let parsed: Result<Value, _> = serde_json::from_str(&text);
    if !(200..300).contains(&status) {
        let detail = parsed
            .ok()
            .and_then(|v| {
                let desc = v["error_description"].as_str().map(str::trim).filter(|s| !s.is_empty());
                let code = v["error"].as_str().map(str::trim).filter(|s| !s.is_empty());
                match (code, desc) {
                    (Some(c), Some(d)) => Some(format!("{c}: {d}")),
                    (None, Some(d)) => Some(d.to_owned()),
                    (Some(c), None) => Some(c.to_owned()),
                    (None, None) => None,
                }
            });
        return match detail {
            Some(d) => Err(format!("MangaDex auth error (HTTP {status}): {}", crate::net::redact_log(&d.replace(rt, "[redacted]")))),
            None => Err(format!("MangaDex auth returned HTTP {status}")),
        };
    }
    let val = parsed.map_err(|e| format!("MangaDex auth returned invalid JSON: {}", crate::net::redact_log(&e.to_string().replace(rt, "[redacted]"))))?;
    let access = val["access_token"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("MangaDex response omitted access_token")?;
    if access.bytes().any(|b| b <= b' ' || b == 0x7f) {
        return Err("MangaDex returned an invalid access_token.".into());
    }
    let access = access.to_string();
    let new_rt = val["refresh_token"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.bytes().any(|b| b <= b' ' || b == 0x7f))
        .unwrap_or(rt)
        .to_string();
    let expires_in = val["expires_in"]
        .as_i64()
        .or_else(|| val["expires_in"].as_f64().filter(|f| f.is_finite()).map(|f| f as i64))
        .or_else(|| val["expires_in"].as_str().and_then(|s| s.trim().parse::<i64>().ok()))
        .unwrap_or(900)
        .clamp(60, 86_400 * 30);
    Ok((access, new_rt, now_ms().saturating_add(expires_in.saturating_mul(1000))))
}

