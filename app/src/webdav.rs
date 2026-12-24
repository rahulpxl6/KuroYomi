//! Optional WebDAV backup upload/download using existing `ureq` (no extra crates).
use base64::Engine;
use std::time::Duration;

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
        Ok(format!("{b}/nanoyomi-plus.tachibk"))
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
    let resp = req.send(&data).map_err(|e| format!("Upload failed: {}", redact_sensitive(&e.to_string())))?;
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
    let resp = req.call().map_err(|e| format!("Download failed: {}", redact_sensitive(&e.to_string())))?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("WebDAV returned HTTP {status}"));
    }
    resp.into_body()
        .with_config()
        .limit(64 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| format!("Read failed: {e}"))
}

/// Redacts Authorization/Cookie/Bearer/API-key values before writing diagnostic text.
pub fn redact_sensitive(input: &str) -> String {
    let mut out = Vec::new();
    for line in input.lines() {
        let lower = line.to_ascii_lowercase();
        let masked = ["authorization:", "cookie:", "set-cookie:", "x-api-key:", "proxy-authorization:"]
            .iter()
            .any(|k| lower.trim_start().starts_with(k));
        if masked
            && let Some((name, _)) = line.split_once(':')
        {
            out.push(format!("{name}: [redacted]"));
            continue;
        }
        if let Some(pos) = lower.find("bearer ") {
            out.push(format!("{}Bearer [redacted]", &line[..pos]));
        } else {
            out.push(line.to_owned());
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_webdav_target_and_redacts_secrets() {
        assert_eq!(target_url("https://dav.example.com/backups/").unwrap(), "https://dav.example.com/backups/nanoyomi-plus.tachibk");
        assert_eq!(target_url("https://dav.example.com/b.tachibk").unwrap(), "https://dav.example.com/b.tachibk");
        assert!(target_url("ftp://bad").is_err());
        let cleaned = redact_sensitive("Authorization: Basic abc123\nCookie: sid=xyz\nOK\nBearer secret999");
        assert!(!cleaned.contains("abc123"));
        assert!(!cleaned.contains("xyz"));
        assert!(!cleaned.contains("secret999"));
        assert!(cleaned.contains("OK"));
    }
}
