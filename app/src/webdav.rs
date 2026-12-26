//! Optional WebDAV backup upload/download using centralized `crate::net` (no extra crates).
use base64::Engine;

pub use crate::net::{redact_log, redact_sensitive};

fn auth_header(user: &str, pass: &str) -> String {
    let token = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"));
    format!("Basic {token}")
}

fn target_url(base: &str) -> Result<String, String> {
    let b = base.trim().trim_end_matches('/');
    if b.is_empty() {
        return Err("Enter a WebDAV URL first.".into());
    }
    if !(b.starts_with("http://") || b.starts_with("https://")) {
        return Err("WebDAV URL must start with http:// or https://".into());
    }
    if b.ends_with(".tachibk") || b.ends_with(".gz") {
        Ok(b.to_owned())
    } else {
        Ok(format!("{b}/kuroyomi.tachibk"))
    }
}

pub fn upload(base_url: &str, user: &str, pass: &str, data: Vec<u8>) -> Result<String, String> {
    let url = target_url(base_url)?;
    let has_creds = !user.trim().is_empty() || !pass.is_empty() || crate::net::url_has_userinfo(&url);
    crate::net::check_remote_https("WebDAV", &url, has_creds, crate::net::allow_insecure_http())?;
    let ag = crate::net::agent(crate::net::Profile::Default);
    let resp = crate::net::execute_with_retry_for(&url, 2, true, false, || {
        let mut req = ag
            .put(&url)
            .config()
            .http_status_as_error(false)
            .build()
            .header("Content-Type", "application/octet-stream");
        if !user.trim().is_empty() || !pass.is_empty() {
            req = req.header("Authorization", auth_header(user.trim(), pass));
        }
        req.send(&data)
    })
    .map_err(|e| format!("Upload failed: {}", redact_log(&e.to_string())))?;
    let status = resp.status().as_u16();
    if (200..300).contains(&status) {
        Ok(format!("Uploaded backup ({} KB) to {}", data.len() / 1024, redact_log(&url)))
    } else {
        Err(format!("WebDAV returned HTTP {status}"))
    }
}

pub fn download(base_url: &str, user: &str, pass: &str) -> Result<Vec<u8>, String> {
    let url = target_url(base_url)?;
    let has_creds = !user.trim().is_empty() || !pass.is_empty() || crate::net::url_has_userinfo(&url);
    crate::net::check_remote_https("WebDAV", &url, has_creds, crate::net::allow_insecure_http())?;
    let ag = crate::net::agent(crate::net::Profile::Default);
    let resp = crate::net::execute_with_retry_for(&url, 2, true, false, || {
        let mut req = ag.get(&url).config().http_status_as_error(false).build();
        if !user.trim().is_empty() || !pass.is_empty() {
            req = req.header("Authorization", auth_header(user.trim(), pass));
        }
        req.call()
    })
    .map_err(|e| format!("Download failed: {}", redact_log(&e.to_string())))?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("WebDAV returned HTTP {status}"));
    }
    crate::net::read_bytes_capped(resp, 64 * 1024 * 1024)
        .map_err(|e| format!("Read failed: {e}"))
}

/// Checks remote backup ETag / Content-Length fingerprint via HTTP HEAD for continuous sync.
pub fn head_etag(base_url: &str, user: &str, pass: &str) -> Result<Option<String>, String> {
    let url = target_url(base_url)?;
    let has_creds = !user.trim().is_empty() || !pass.is_empty() || crate::net::url_has_userinfo(&url);
    crate::net::check_remote_https("WebDAV", &url, has_creds, crate::net::allow_insecure_http())?;
    let ag = crate::net::agent(crate::net::Profile::Default);
    let resp = crate::net::execute_with_retry_for(&url, 2, true, false, || {
        let mut req = ag.head(&url).config().http_status_as_error(false).build();
        if !user.trim().is_empty() || !pass.is_empty() {
            req = req.header("Authorization", auth_header(user.trim(), pass));
        }
        req.call()
    })
    .map_err(|e| format!("HEAD failed: {}", redact_log(&e.to_string())))?;
    let status = resp.status().as_u16();
    if status == 404 {
        return Ok(None);
    }
    if !(200..300).contains(&status) {
        return Err(format!("WebDAV HEAD returned HTTP {status}"));
    }
    let etag = resp.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_owned);
    let lm = resp.headers().get("last-modified").and_then(|v| v.to_str().ok()).map(str::to_owned);
    Ok(etag.or(lm))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_webdav_target_and_redacts_secrets() {
        assert_eq!(target_url("https://dav.example.com/backups/").unwrap(), "https://dav.example.com/backups/kuroyomi.tachibk");
        assert_eq!(target_url("https://dav.example.com/b.tachibk").unwrap(), "https://dav.example.com/b.tachibk");
        assert!(target_url("ftp://bad").is_err());
        let cleaned = redact_sensitive(concat!(
            "Authorization: Basic abc123\n",
            "Cookie: sid=xyz\n",
            "X-API-Token: tok555\n",
            "X-Auth-Token: auth777\n",
            "https://alice:hunter2@dav.example.com/dav?token=q1&key=q2&access_token=q3&refresh_token=q4&password=q5&api_key=q6\n",
            "proxy failed: Basic dXNlcjpwYXNz Token tok_abc Digest realm_secret Bearer secret999\n",
            r#"{"access_token":"j_acc","refresh_token":"j_ref","api_key":"j_api","theme":"kuro"}"#,
            "\nOK",
        ));
        for secret in [
            "abc123", "xyz", "tok555", "auth777", "alice", "hunter2",
            "q1", "q2", "q3", "q4", "q5", "q6",
            "dXNlcjpwYXNz", "tok_abc", "realm_secret", "secret999",
            "j_acc", "j_ref", "j_api",
        ] {
            assert!(!cleaned.contains(secret), "leaked secret `{secret}` in:\n{cleaned}");
        }
        assert!(cleaned.contains("https://[redacted]@dav.example.com/dav"), "bad URL redaction:\n{cleaned}");
        assert!(!cleaned.contains("https://:[redacted]@"), "extra colon remained:\n{cleaned}");
        assert!(cleaned.contains(r#""theme":"kuro""#));
        assert!(cleaned.contains("OK"));
    }
}
