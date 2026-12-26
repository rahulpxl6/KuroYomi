//! Optional WebDAV backup upload/download using centralized `crate::net` (no extra crates).
use base64::Engine;
use std::sync::atomic::{AtomicBool, Ordering};

pub use crate::net::{redact_log, redact_sensitive};

static SYNC_BUSY: AtomicBool = AtomicBool::new(false);

/// RAII guard preventing overlapping WebDAV continuous-sync and manual upload/restore calls.
pub struct SyncBusyGuard;

impl Drop for SyncBusyGuard {
    fn drop(&mut self) {
        SYNC_BUSY.store(false, Ordering::SeqCst);
    }
}

pub fn try_acquire_sync() -> Option<SyncBusyGuard> {
    if SYNC_BUSY.swap(true, Ordering::SeqCst) {
        None
    } else {
        Some(SyncBusyGuard)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteVersion {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

impl RemoteVersion {
    pub fn token(&self) -> Option<&str> {
        self.etag.as_deref().or(self.last_modified.as_deref())
    }

    pub fn upload_condition(&self) -> UploadCondition {
        // RFC 9110: If-Match uses strong comparison, so weak ETags (`W/"..."`) would 412 forever.
        if let Some(etag) = self.etag.as_deref().filter(|t| !t.trim_start().starts_with("W/")) {
            UploadCondition::IfMatch(etag.to_owned())
        } else if let Some(lm) = &self.last_modified {
            UploadCondition::IfUnmodifiedSince(lm.clone())
        } else {
            UploadCondition::Unconditional
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeadStatus {
    Found(RemoteVersion),
    NotFound,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UploadCondition {
    Unconditional,
    IfMatch(String),
    IfUnmodifiedSince(String),
    IfNoneMatchStar,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UploadOutcome {
    Uploaded { message: String, version: Option<RemoteVersion> },
    PreconditionFailed,
}

#[derive(Clone, Debug)]
pub struct DownloadedBackup {
    pub bytes: Vec<u8>,
    pub version: RemoteVersion,
    pub is_json: bool,
}

fn auth_header(user: &str, pass: &str) -> String {
    let token = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"));
    format!("Basic {token}")
}

fn split_url_tail(raw: &str) -> (&str, &str) {
    match raw.find(['?', '#']) {
        Some(idx) => raw.split_at(idx),
        None => (raw, ""),
    }
}

fn is_json_path(path: &str) -> bool {
    path.len() >= 5 && path[path.len() - 5..].eq_ignore_ascii_case(".json")
}

fn has_backup_ext(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".tachibk") || lower.ends_with(".gz") || lower.ends_with(".json")
}

fn target_url(base: &str) -> Result<String, String> {
    let raw = base.trim();
    if raw.is_empty() {
        return Err("Enter a WebDAV URL first.".into());
    }
    let lower = raw.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err("WebDAV URL must start with http:// or https://".into());
    }
    let (base_part, tail) = split_url_tail(raw);
    let b = base_part.trim_end_matches('/');
    if has_backup_ext(b) {
        Ok(format!("{b}{tail}"))
    } else {
        Ok(format!("{b}/kuroyomi.tachibk{tail}"))
    }
}

/// Returns true when the resolved WebDAV backup URL targets a `.json` backup file.
pub fn is_json_target(base_url: &str) -> bool {
    let Ok(url) = target_url(base_url) else {
        return false;
    };
    let (path, _) = split_url_tail(&url);
    is_json_path(path)
}

/// Returns a display/log-safe URL string with userinfo, query string, and fragment stripped.
pub fn safe_url_summary(url: &str) -> String {
    let (base, tail) = split_url_tail(url.trim());
    let no_user = if let Some((scheme, rest)) = base.split_once("://") {
        let end = rest.find('/').unwrap_or(rest.len());
        let (auth, path) = rest.split_at(end);
        match auth.rsplit_once('@') {
            Some((_, host)) => format!("{scheme}://[redacted]@{host}{path}"),
            None => format!("{scheme}://{auth}{path}"),
        }
    } else {
        base.to_owned()
    };
    let with_marker = if tail.is_empty() {
        no_user
    } else if tail.starts_with('#') {
        format!("{no_user}#[redacted]")
    } else {
        format!("{no_user}?[redacted]")
    };
    redact_log(&with_marker)
}

fn redact_err_for_url(err: &str, url: &str) -> String {
    let safe = safe_url_summary(url);
    let replaced = err.replace(url, &safe);
    let (base, _) = split_url_tail(url);
    let replaced = if !base.is_empty() && base != url {
        replaced.replace(base, &safe)
    } else {
        replaced
    };
    redact_log(&replaced)
}

fn extract_version(resp: &ureq::http::Response<ureq::Body>) -> RemoteVersion {
    let etag = resp
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let last_modified = resp
        .headers()
        .get("last-modified")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    RemoteVersion { etag, last_modified }
}

fn check_url_policy(url: &str, user: &str, pass: &str) -> Result<(), String> {
    let has_creds = !user.trim().is_empty() || !pass.is_empty() || crate::net::url_has_userinfo(url);
    crate::net::check_remote_https("WebDAV", url, has_creds, crate::net::allow_insecure_http())
}

pub fn upload_with_meta(
    base_url: &str,
    user: &str,
    pass: &str,
    data: Vec<u8>,
    condition: UploadCondition,
) -> Result<UploadOutcome, String> {
    let url = target_url(base_url)?;
    check_url_policy(&url, user, pass)?;
    let (path, _) = split_url_tail(&url);
    let content_type = if is_json_path(path) {
        "application/json; charset=utf-8"
    } else {
        "application/octet-stream"
    };
    let ag = crate::net::agent(crate::net::Profile::Default);
    let resp = crate::net::execute_with_retry_for(&url, 2, true, false, || {
        let mut req = ag
            .put(&url)
            .config()
            .http_status_as_error(false)
            .build()
            .header("Content-Type", content_type);
        match &condition {
            UploadCondition::Unconditional => {}
            UploadCondition::IfMatch(tag) => req = req.header("If-Match", tag.as_str()),
            UploadCondition::IfUnmodifiedSince(lm) => req = req.header("If-Unmodified-Since", lm.as_str()),
            UploadCondition::IfNoneMatchStar => req = req.header("If-None-Match", "*"),
        }
        if !user.trim().is_empty() || !pass.is_empty() {
            req = req.header("Authorization", auth_header(user.trim(), pass));
        }
        req.send(&data)
    })
    .map_err(|e| format!("Upload failed ({}): {}", safe_url_summary(&url), redact_err_for_url(&e.to_string(), &url)))?;
    let status = resp.status().as_u16();
    if status == 412 {
        return Ok(UploadOutcome::PreconditionFailed);
    }
    if (200..300).contains(&status) {
        let mut version = extract_version(&resp);
        drop(resp);
        if version.token().is_none()
            && let Ok(HeadStatus::Found(head_ver)) = head_version(base_url, user, pass)
        {
            version = head_ver;
        }
        let version = version.token().is_some().then_some(version);
        return Ok(UploadOutcome::Uploaded {
            message: format!("Uploaded backup ({} KB) to {}", data.len() / 1024, safe_url_summary(&url)),
            version,
        });
    }
    Err(format!("WebDAV returned HTTP {status} for {}", safe_url_summary(&url)))
}

#[cfg(test)]
pub fn upload(base_url: &str, user: &str, pass: &str, data: Vec<u8>) -> Result<String, String> {
    match upload_with_meta(base_url, user, pass, data, UploadCondition::Unconditional)? {
        UploadOutcome::Uploaded { message, .. } => Ok(message),
        UploadOutcome::PreconditionFailed => Err("WebDAV precondition failed (HTTP 412)".into()),
    }
}

pub fn download_with_meta(base_url: &str, user: &str, pass: &str) -> Result<Option<DownloadedBackup>, String> {
    let url = target_url(base_url)?;
    check_url_policy(&url, user, pass)?;
    let (path, _) = split_url_tail(&url);
    let url_is_json = is_json_path(path);
    let ag = crate::net::agent(crate::net::Profile::Default);
    let resp = crate::net::execute_with_retry_for(&url, 2, true, false, || {
        let mut req = ag.get(&url).config().http_status_as_error(false).build();
        if !user.trim().is_empty() || !pass.is_empty() {
            req = req.header("Authorization", auth_header(user.trim(), pass));
        }
        req.call()
    })
    .map_err(|e| format!("Download failed ({}): {}", safe_url_summary(&url), redact_err_for_url(&e.to_string(), &url)))?;
    let status = resp.status().as_u16();
    if status == 404 {
        return Ok(None);
    }
    if !(200..300).contains(&status) {
        return Err(format!("WebDAV returned HTTP {status} for {}", safe_url_summary(&url)));
    }
    let version = extract_version(&resp);
    let bytes = crate::net::read_bytes_capped(resp, 64 * 1024 * 1024)
        .map_err(|e| format!("Read failed ({}): {}", safe_url_summary(&url), redact_err_for_url(&e, &url)))?;
    let is_json = url_is_json || bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{');
    Ok(Some(DownloadedBackup { bytes, version, is_json }))
}

/// Checks remote backup ETag / Last-Modified fingerprint via HTTP HEAD for continuous sync.
pub fn head_version(base_url: &str, user: &str, pass: &str) -> Result<HeadStatus, String> {
    let url = target_url(base_url)?;
    check_url_policy(&url, user, pass)?;
    let ag = crate::net::agent(crate::net::Profile::Default);
    let resp = crate::net::execute_with_retry_for(&url, 2, true, false, || {
        let mut req = ag.head(&url).config().http_status_as_error(false).build();
        if !user.trim().is_empty() || !pass.is_empty() {
            req = req.header("Authorization", auth_header(user.trim(), pass));
        }
        req.call()
    })
    .map_err(|e| format!("HEAD failed ({}): {}", safe_url_summary(&url), redact_err_for_url(&e.to_string(), &url)))?;
    let status = resp.status().as_u16();
    if status == 404 {
        return Ok(HeadStatus::NotFound);
    }
    if status == 405 || status == 501 {
        return Ok(HeadStatus::Unsupported);
    }
    if !(200..300).contains(&status) {
        return Err(format!("WebDAV HEAD returned HTTP {status} for {}", safe_url_summary(&url)));
    }
    Ok(HeadStatus::Found(extract_version(&resp)))
}

/// First step of continuous WebDAV sync: probes remote version and pulls when remote exists and
/// either has never been synced (`last_token` empty) or differs from `last_token`.
pub enum SyncProbe {
    PullRemote(DownloadedBackup),
    ReadyToUpload(UploadCondition),
}

pub fn probe_for_sync(
    base_url: &str,
    user: &str,
    pass: &str,
    last_token: &str,
) -> Result<SyncProbe, String> {
    match head_version(base_url, user, pass)? {
        HeadStatus::NotFound => Ok(SyncProbe::ReadyToUpload(UploadCondition::IfNoneMatchStar)),
        HeadStatus::Found(ver) => {
            let remote_tok = ver.token();
            if !last_token.is_empty() && remote_tok == Some(last_token) {
                Ok(SyncProbe::ReadyToUpload(ver.upload_condition()))
            } else {
                match download_with_meta(base_url, user, pass)? {
                    Some(dl) => Ok(SyncProbe::PullRemote(dl)),
                    None => Ok(SyncProbe::ReadyToUpload(UploadCondition::IfNoneMatchStar)),
                }
            }
        }
        HeadStatus::Unsupported => match download_with_meta(base_url, user, pass)? {
            Some(dl) if !last_token.is_empty() && dl.version.token() == Some(last_token) => {
                Ok(SyncProbe::ReadyToUpload(dl.version.upload_condition()))
            }
            Some(dl) => Ok(SyncProbe::PullRemote(dl)),
            None => Ok(SyncProbe::ReadyToUpload(UploadCondition::IfNoneMatchStar)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn read_http_req(stream: &mut std::net::TcpStream) -> (String, String, Vec<(String, String)>, Vec<u8>) {
        stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let header_end;
        loop {
            let n = stream.read(&mut tmp).unwrap();
            assert!(n > 0);
            buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = pos + 4;
                break;
            }
        }
        let head = String::from_utf8_lossy(&buf[..header_end - 4]).to_string();
        let mut lines = head.split("\r\n");
        let req_line = lines.next().unwrap();
        let mut parts = req_line.split_whitespace();
        let method = parts.next().unwrap().to_string();
        let path = parts.next().unwrap().to_string();
        let mut headers = Vec::new();
        let mut content_len = 0usize;
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                let kl = k.trim().to_ascii_lowercase();
                let vv = v.trim().to_string();
                if kl == "content-length" {
                    content_len = vv.parse().unwrap_or(0);
                }
                headers.push((kl, vv));
            }
        }
        let mut body = buf[header_end..].to_vec();
        while body.len() < content_len {
            let n = stream.read(&mut tmp).unwrap();
            if n == 0 {
                break;
            }
            body.extend_from_slice(&tmp[..n]);
        }
        body.truncate(content_len);
        (method, path, headers, body)
    }

    fn hdr<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
        headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    #[test]
    fn resolves_webdav_target_and_redacts_secrets() {
        assert_eq!(target_url("https://dav.example.com/backups/").unwrap(), "https://dav.example.com/backups/kuroyomi.tachibk");
        assert_eq!(target_url("https://dav.example.com/b.tachibk").unwrap(), "https://dav.example.com/b.tachibk");
        assert_eq!(target_url("https://dav.example.com/b.JSON?s=topsecret").unwrap(), "https://dav.example.com/b.JSON?s=topsecret");
        assert!(is_json_target("https://dav.example.com/b.json?s=topsecret"));
        assert!(!is_json_target("https://dav.example.com/b.tachibk"));
        assert!(target_url("ftp://bad").is_err());

        let safe = safe_url_summary("https://alice:hunter2@dav.example.com/dav/b.json?custom=verysecret#frag");
        assert!(!safe.contains("alice"));
        assert!(!safe.contains("hunter2"));
        assert!(!safe.contains("verysecret"));
        assert!(safe.contains("https://[redacted]@dav.example.com/dav/b.json?[redacted]"));
        assert_eq!(safe_url_summary("https://dav.example.com/b.json#sec"), "https://dav.example.com/b.json#[redacted]");
        let weak = RemoteVersion { etag: Some("W/\"abc\"".into()), last_modified: None };
        assert_eq!(weak.upload_condition(), UploadCondition::Unconditional);
        let weak_lm = RemoteVersion { etag: Some("W/\"abc\"".into()), last_modified: Some("Wed, 01 Jan 2025 00:00:00 GMT".into()) };
        assert_eq!(weak_lm.upload_condition(), UploadCondition::IfUnmodifiedSince("Wed, 01 Jan 2025 00:00:00 GMT".into()));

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

    #[test]
    fn webdav_head_404_405_conditional_put_and_json_round_trip() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            // 1. HEAD -> 404 (not unreachable!)
            let (mut s, _) = listener.accept().unwrap();
            let (m, p, _, _) = read_http_req(&mut s);
            assert_eq!((m.as_str(), p.as_str()), ("HEAD", "/backup.json"));
            s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();

            // 2. PUT with If-None-Match: * -> 201 + ETag
            let (mut s, _) = listener.accept().unwrap();
            let (m, p, h, b) = read_http_req(&mut s);
            assert_eq!((m.as_str(), p.as_str()), ("PUT", "/backup.json"));
            assert_eq!(hdr(&h, "if-none-match"), Some("*"));
            assert_eq!(hdr(&h, "content-type"), Some("application/json; charset=utf-8"));
            assert_eq!(b, br#"{"v":1}"#);
            s.write_all(b"HTTP/1.1 201 Created\r\nETag: \"v1\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();

            // 3. HEAD -> 200 ETag v2 (changed remotely)
            let (mut s, _) = listener.accept().unwrap();
            let (m, _, _, _) = read_http_req(&mut s);
            assert_eq!(m, "HEAD");
            s.write_all(b"HTTP/1.1 200 OK\r\nETag: \"v2\"\r\nContent-Length: 7\r\nConnection: close\r\n\r\n").unwrap();

            // 4. GET triggered by probe_for_sync when remote ETag differs
            let (mut s, _) = listener.accept().unwrap();
            let (m, _, _, _) = read_http_req(&mut s);
            assert_eq!(m, "GET");
            s.write_all(b"HTTP/1.1 200 OK\r\nETag: \"v2\"\r\nContent-Length: 7\r\nConnection: close\r\n\r\n{\"v\":2}").unwrap();

            // 5. Conditional PUT with stale If-Match -> 412 Precondition Failed
            let (mut s, _) = listener.accept().unwrap();
            let (m, _, h, _) = read_http_req(&mut s);
            assert_eq!(m, "PUT");
            assert_eq!(hdr(&h, "if-match"), Some("\"v1\""));
            s.write_all(b"HTTP/1.1 412 Precondition Failed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();

            // 6. HEAD -> 405 Method Not Allowed -> probe falls back to GET
            let (mut s, _) = listener.accept().unwrap();
            let (m, _, _, _) = read_http_req(&mut s);
            assert_eq!(m, "HEAD");
            s.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();

            let (mut s, _) = listener.accept().unwrap();
            let (m, _, _, _) = read_http_req(&mut s);
            assert_eq!(m, "GET");
            s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();

            // 7. HEAD -> 405, fallback GET returns matching weak ETag -> ReadyToUpload(Unconditional)
            let (mut s, _) = listener.accept().unwrap();
            let (m, _, _, _) = read_http_req(&mut s);
            assert_eq!(m, "HEAD");
            s.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();

            let (mut s, _) = listener.accept().unwrap();
            let (m, _, _, _) = read_http_req(&mut s);
            assert_eq!(m, "GET");
            s.write_all(b"HTTP/1.1 200 OK\r\nETag: W/\"w1\"\r\nContent-Length: 7\r\nConnection: close\r\n\r\n{\"v\":2}").unwrap();

            // 8. PUT error redacts query secret and userinfo
            let (mut s, _) = listener.accept().unwrap();
            let (m, p, _, _) = read_http_req(&mut s);
            assert_eq!(m, "PUT");
            assert!(p.starts_with("/backup.json?custom="));
            s.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        });

        let url = format!("http://127.0.0.1:{}/backup.json", addr.port());
        match probe_for_sync(&url, "", "", "").unwrap() {
            SyncProbe::ReadyToUpload(UploadCondition::IfNoneMatchStar) => {}
            _ => panic!("expected IfNoneMatchStar on 404"),
        }
        match upload_with_meta(&url, "", "", br#"{"v":1}"#.to_vec(), UploadCondition::IfNoneMatchStar).unwrap() {
            UploadOutcome::Uploaded { message, version } => {
                assert!(message.contains("/backup.json"));
                assert_eq!(version.and_then(|v| v.etag), Some("\"v1\"".into()));
            }
            UploadOutcome::PreconditionFailed => panic!("unexpected 412"),
        }
        match probe_for_sync(&url, "", "", "\"v1\"").unwrap() {
            SyncProbe::PullRemote(dl) => {
                assert!(dl.is_json);
                assert_eq!(dl.version.etag.as_deref(), Some("\"v2\""));
                assert_eq!(dl.bytes, br#"{"v":2}"#);
            }
            SyncProbe::ReadyToUpload(_) => panic!("expected PullRemote when ETag changed"),
        }
        assert_eq!(
            upload_with_meta(&url, "", "", b"{}".to_vec(), UploadCondition::IfMatch("\"v1\"".into())).unwrap(),
            UploadOutcome::PreconditionFailed
        );
        match probe_for_sync(&url, "", "", "\"v2\"").unwrap() {
            SyncProbe::ReadyToUpload(UploadCondition::IfNoneMatchStar) => {}
            _ => panic!("expected fallback GET 404 -> IfNoneMatchStar on 405"),
        }
        match probe_for_sync(&url, "", "", "W/\"w1\"").unwrap() {
            SyncProbe::ReadyToUpload(UploadCondition::Unconditional) => {}
            _ => panic!("expected 405 matching weak ETag -> ReadyToUpload(Unconditional)"),
        }
        let secret_url = format!("http://bob:pwsecret@127.0.0.1:{}/backup.json?custom=leakme", addr.port());
        let err = upload(&secret_url, "", "", b"{}".to_vec()).unwrap_err();
        assert!(!err.contains("bob") && !err.contains("pwsecret") && !err.contains("leakme"), "leaked in: {err}");
        assert!(err.contains("HTTP 403"));
        server.join().unwrap();
    }
}
