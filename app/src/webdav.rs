//! Optional WebDAV backup upload/download using existing `ureq` (no extra crates).
use base64::Engine;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static REDACT_LOGS: AtomicBool = AtomicBool::new(true);

pub fn set_redact_logs(redact: bool) {
    REDACT_LOGS.store(redact, Ordering::Relaxed);
}

pub fn redact_enabled() -> bool {
    REDACT_LOGS.load(Ordering::Relaxed)
}

pub fn redact_log(input: &str) -> String {
    if redact_enabled() {
        redact_sensitive(input)
    } else {
        input.to_owned()
    }
}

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

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .new_agent()
}

pub fn upload(base_url: &str, user: &str, pass: &str, data: Vec<u8>) -> Result<String, String> {
    let url = target_url(base_url)?;
    let mut req = agent().put(&url).header("Content-Type", "application/octet-stream");
    if let Some(ua) = crate::custom_user_agent() {
        req = req.header("User-Agent", ua);
    }
    if !user.trim().is_empty() || !pass.is_empty() {
        req = req.header("Authorization", auth_header(user.trim(), pass));
    }
    let resp = req.send(&data).map_err(|e| format!("Upload failed: {}", redact_log(&e.to_string())))?;
    let status = resp.status().as_u16();
    if (200..300).contains(&status) {
        Ok(format!("Uploaded backup ({} KB) to {url}", data.len() / 1024))
    } else {
        Err(format!("WebDAV returned HTTP {status}"))
    }
}

pub fn download(base_url: &str, user: &str, pass: &str) -> Result<Vec<u8>, String> {
    let url = target_url(base_url)?;
    let mut req = agent().get(&url);
    if let Some(ua) = crate::custom_user_agent() {
        req = req.header("User-Agent", ua);
    }
    if !user.trim().is_empty() || !pass.is_empty() {
        req = req.header("Authorization", auth_header(user.trim(), pass));
    }
    let resp = req.call().map_err(|e| format!("Download failed: {}", redact_log(&e.to_string())))?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("WebDAV returned HTTP {status}"));
    }
    resp.into_body()
        .with_config()
        .limit(64 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| format!("Read failed: {}", redact_log(&e.to_string())))
}

/// Checks remote backup ETag / Content-Length fingerprint via HTTP HEAD for continuous sync.
pub fn head_etag(base_url: &str, user: &str, pass: &str) -> Result<Option<String>, String> {
    let url = target_url(base_url)?;
    let mut req = agent().head(&url);
    if let Some(ua) = crate::custom_user_agent() {
        req = req.header("User-Agent", ua);
    }
    if !user.trim().is_empty() || !pass.is_empty() {
        req = req.header("Authorization", auth_header(user.trim(), pass));
    }
    let resp = req.call().map_err(|e| format!("HEAD failed: {}", redact_log(&e.to_string())))?;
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

fn redact_url_userinfo(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(scheme_end) = rest.find("://") {
        let after = &rest[scheme_end + 3..];
        let auth_end = after.find(['/', '?', '#', ' ', '\t', '"', '\'', '>', ')']).unwrap_or(after.len());
        let auth = &after[..auth_end];
        out.push_str(&rest[..scheme_end + 3]);
        if let Some(at) = auth.rfind('@') {
            out.push_str("[redacted]@");
            out.push_str(&after[at + 1..auth_end]);
        } else {
            out.push_str(auth);
        }
        rest = &after[auth_end..];
    }
    out.push_str(rest);
    out
}

fn redact_auth_schemes(line: &str) -> String {
    const SCHEMES: [&str; 4] = ["bearer ", "basic ", "token ", "digest "];
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    let bytes = line.as_bytes();
    while i < bytes.len() {
        let boundary = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if boundary {
            let lower_rem = line[i..].to_ascii_lowercase();
            if let Some(scheme) = SCHEMES.iter().find(|s| lower_rem.starts_with(**s)) {
                let name = &line[i..i + scheme.len()];
                let val_start = i + scheme.len();
                let val_end = line[val_start..]
                    .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | '}' | ']' | ')' | '>'))
                    .map_or(line.len(), |off| val_start + off);
                if val_end > val_start {
                    out.push_str(name);
                    out.push_str("[redacted]");
                    i = val_end;
                    continue;
                }
            }
        }
        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_query_and_kv_secrets(line: &str) -> String {
    const QUERY_KEYS: &[&str] = &[
        "access_token",
        "refresh_token",
        "id_token",
        "auth_token",
        "client_secret",
        "api_key",
        "apikey",
        "password",
        "signature",
        "secret",
        "token",
        "auth",
        "pass",
        "key",
        "sig",
    ];
    const PLAIN_KEYS: &[&str] = &[
        "access_token",
        "refresh_token",
        "id_token",
        "auth_token",
        "client_secret",
        "api_key",
        "apikey",
        "password",
        "secret",
        "token",
    ];
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    let bytes = line.as_bytes();
    while i < bytes.len() {
        let prev = if i == 0 { None } else { Some(bytes[i - 1]) };
        let is_query = matches!(prev, Some(b'?' | b'&'));
        let is_boundary = prev.is_none_or(|b| !b.is_ascii_alphanumeric() && b != b'_');
        if is_query || is_boundary {
            let keys = if is_query { QUERY_KEYS } else { PLAIN_KEYS };
            let rem_lower = line[i..].to_ascii_lowercase();
            let matched = keys.iter().find(|k| {
                rem_lower.starts_with(**k) && rem_lower.as_bytes().get(k.len()) == Some(&b'=')
            });
            if let Some(k) = matched {
                let eq_end = i + k.len() + 1;
                out.push_str(&line[i..eq_end]);
                let val_end = line[eq_end..]
                    .find(|c: char| c.is_whitespace() || matches!(c, '&' | '#' | '"' | '\'' | ',' | ';' | ')' | '>' | '}' | ']'))
                    .map_or(line.len(), |off| eq_end + off);
                out.push_str("[redacted]");
                i = val_end;
                continue;
            }
        }
        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_json_secrets(line: &str) -> String {
    const JSON_KEYS: &[&str] = &[
        "access_token",
        "refresh_token",
        "id_token",
        "auth_token",
        "client_secret",
        "api_key",
        "apikey",
        "token",
        "password",
        "pass",
        "secret",
        "webdav_pass",
        "gdrive_token",
        "self_hosted_key",
        "cbz_password",
        "mangadex_refresh_token",
        "privacy_pin_hash",
        "sync_key",
    ];
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < line.len() {
        let ch = line[i..].chars().next().unwrap();
        if ch == '"'
            && let Some(key_end_rel) = line[i + 1..].find('"')
        {
            let key_end = i + 1 + key_end_rel;
            let key_lower = line[i + 1..key_end].to_ascii_lowercase();
            if JSON_KEYS.iter().any(|k| *k == key_lower) {
                let mut cur = key_end + 1;
                while cur < line.len() && line.as_bytes()[cur].is_ascii_whitespace() {
                    cur += 1;
                }
                if cur < line.len() && line.as_bytes()[cur] == b':' {
                    cur += 1;
                    while cur < line.len() && line.as_bytes()[cur].is_ascii_whitespace() {
                        cur += 1;
                    }
                    if cur < line.len() && line.as_bytes()[cur] == b'"' {
                        let mut end = cur + 1;
                        let mut escaped = false;
                        while end < line.len() {
                            let b = line.as_bytes()[end];
                            if escaped {
                                escaped = false;
                            } else if b == b'\\' {
                                escaped = true;
                            } else if b == b'"' {
                                end += 1;
                                break;
                            }
                            end += 1;
                        }
                        out.push_str(&line[i..cur + 1]);
                        if end > cur + 2 {
                            out.push_str("[redacted]");
                        }
                        if end > cur + 1 && line.as_bytes().get(end - 1) == Some(&b'"') {
                            out.push('"');
                        }
                        i = end;
                        continue;
                    }
                }
            }
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Redacts auth headers/schemes, URL credentials, query secrets, and JSON tokens before logging/export.
pub fn redact_sensitive(input: &str) -> String {
    let mut out = Vec::new();
    for line in input.lines() {
        let lower = line.to_ascii_lowercase();
        let masked = [
            "authorization:",
            "proxy-authorization:",
            "cookie:",
            "cookie2:",
            "set-cookie:",
            "set-cookie2:",
            "x-api-key:",
            "x-api-token:",
            "x-access-token:",
            "x-auth-token:",
        ]
        .iter()
        .any(|k| lower.trim_start().starts_with(k));
        if masked
            && let Some((name, _)) = line.split_once(':')
        {
            out.push(format!("{name}: [redacted]"));
            continue;
        }
        let clean = redact_url_userinfo(line);
        let clean = redact_auth_schemes(&clean);
        let clean = redact_json_secrets(&clean);
        let clean = redact_query_and_kv_secrets(&clean);
        out.push(clean);
    }
    out.join("\n")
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
