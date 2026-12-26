//! Google Drive backup upload/restore using REST v3 and a user-provided OAuth Bearer token
//! (no embedded third-party client secret). Token is encrypted at rest via Windows DPAPI.

use serde_json::Value;

const FILE_NAME: &str = "kuroyomi.tachibk";
const DRIVE_FILES: &str = "https://www.googleapis.com/drive/v3/files";
const DRIVE_UPLOAD: &str = "https://www.googleapis.com/upload/drive/v3/files";
pub const OAUTH_HELP_URL: &str = "https://developers.google.com/oauthplayground/";

fn agent() -> ureq::Agent {
    crate::net::agent(crate::net::Profile::HttpsStrict)
}

fn find_existing_id_at(ag: &ureq::Agent, files_base: &str, token: &str) -> Result<Option<String>, String> {
    let q = format!("name='{FILE_NAME}' and trashed=false");
    let order = url_encode("modifiedTime desc");
    let url = format!(
        "{files_base}?spaces=appDataFolder&q={}&orderBy={order}&fields=files(id,name,modifiedTime)&pageSize=5",
        url_encode(&q)
    );
    let ua = crate::net::user_agent("KuroYomi");
    let res = crate::net::execute_with_retry_for(&url, 2, true, false, || {
        ag.get(&url)
            .config()
            .http_status_as_error(false)
            .build()
            .header("User-Agent", &ua)
            .header("Authorization", format!("Bearer {}", token.trim()))
            .call()
    })
    .map_err(|e| format!("Google Drive list failed: {}", crate::net::redact_log(&e.to_string())))?;
    let status = res.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("Google Drive list failed (HTTP {status})"));
    }
    let text = crate::net::read_string_capped(res, 2 * 1024 * 1024)?;
    let val: Value = serde_json::from_str(&text)
        .map_err(|e| format!("Google Drive list returned invalid JSON: {e}"))?;
    let arr = val["files"]
        .as_array()
        .ok_or("Google Drive list response omitted files array")?;
    if arr.is_empty() {
        return Ok(None);
    }
    let id = arr[0]["id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("Google Drive list returned a file entry without an id")?;
    Ok(Some(id.to_owned()))
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn upload(token: &str, data: Vec<u8>) -> Result<String, String> {
    let ag = agent();
    upload_at(&ag, DRIVE_FILES, DRIVE_UPLOAD, token, data)
}

fn upload_at(ag: &ureq::Agent, files_base: &str, upload_base: &str, token: &str, data: Vec<u8>) -> Result<String, String> {
    let token = token.trim();
    if token.is_empty() {
        return Err("Enter a Google Drive OAuth access token first.".into());
    }
    let ua = crate::net::user_agent("KuroYomi");
    if let Some(id) = find_existing_id_at(ag, files_base, token)? {
        let url = format!("{upload_base}/{}?uploadType=media", url_encode(&id));
        let resp = crate::net::execute_with_retry_for(&url, 2, false, false, || {
            ag.patch(&url)
                .config()
                .http_status_as_error(false)
                .build()
                .header("User-Agent", &ua)
                .header("Authorization", format!("Bearer {token}"))
                .header("Content-Type", "application/octet-stream")
                .send(&data)
        })
        .map_err(|e| format!("Google Drive update failed: {}", crate::net::redact_log(&e.to_string())))?;
        if (200..300).contains(&resp.status().as_u16()) {
            return Ok(format!("Updated {FILE_NAME} on Google Drive ({} KB)", data.len() / 1024));
        }
        return Err(format!("Google Drive returned HTTP {}", resp.status().as_u16()));
    }
    let boundary = "kuroyomi_boundary";
    let meta = format!(r#"{{"name":"{FILE_NAME}","parents":["appDataFolder"]}}"#);
    let mut body = Vec::with_capacity(data.len() + 256);
    body.extend_from_slice(format!("--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n--{boundary}\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes());
    body.extend_from_slice(&data);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let url = format!("{upload_base}?uploadType=multipart");
    let resp = crate::net::execute_with_retry_for(&url, 2, false, false, || {
        ag.post(&url)
            .config()
            .http_status_as_error(false)
            .build()
            .header("User-Agent", &ua)
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", format!("multipart/related; boundary={boundary}"))
            .send(&body)
    })
    .map_err(|e| format!("Google Drive upload failed: {}", crate::net::redact_log(&e.to_string())))?;
    if (200..300).contains(&resp.status().as_u16()) {
        Ok(format!("Uploaded {FILE_NAME} to Google Drive ({} KB)", data.len() / 1024))
    } else {
        Err(format!("Google Drive returned HTTP {}", resp.status().as_u16()))
    }
}

pub fn download(token: &str) -> Result<Vec<u8>, String> {
    let ag = agent();
    download_at(&ag, DRIVE_FILES, token)
}

fn download_at(ag: &ureq::Agent, files_base: &str, token: &str) -> Result<Vec<u8>, String> {
    let token = token.trim();
    if token.is_empty() {
        return Err("Enter a Google Drive OAuth access token first.".into());
    }
    let ua = crate::net::user_agent("KuroYomi");
    let id = find_existing_id_at(ag, files_base, token)?
        .ok_or_else(|| format!("No {FILE_NAME} backup found in Google Drive appDataFolder."))?;
    let url = format!("{files_base}/{}?alt=media", url_encode(&id));
    let resp = crate::net::execute_with_retry_for(&url, 2, true, false, || {
        ag.get(&url)
            .config()
            .http_status_as_error(false)
            .build()
            .header("User-Agent", &ua)
            .header("Authorization", format!("Bearer {token}"))
            .call()
    })
    .map_err(|e| format!("Google Drive download failed: {}", crate::net::redact_log(&e.to_string())))?;
    if !(200..300).contains(&resp.status().as_u16()) {
        return Err(format!("Google Drive returned HTTP {}", resp.status().as_u16()));
    }
    crate::net::read_bytes_capped(resp, 64 * 1024 * 1024)
        .map_err(|e| format!("Read failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn encodes_drive_query_safely() {
        assert_eq!(url_encode("name='a b'"), "name%3D%27a%20b%27");
        assert!(upload("", vec![]).is_err());
        assert!(download("").is_err());
    }

    #[test]
    fn drive_orders_newest_sends_ua_and_refuses_duplicate_on_list_error() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = std::thread::spawn(move || {
            let responses = [
                ("200 OK", r#"{"files":[{"id":"newest_id"}]}"#, true),
                ("200 OK", r#"{"id":"newest_id"}"#, false),
                ("401 Unauthorized", r#"{"error":"expired"}"#, true),
                ("200 OK", "not-json", true),
            ];
            for (i, (status, body, check_list)) in responses.into_iter().enumerate() {
                let (mut s, _) = listener.accept().unwrap();
                s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let head_end;
                loop {
                    let n = s.read(&mut tmp).unwrap();
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        head_end = p + 4;
                        break;
                    }
                }
                let req = String::from_utf8_lossy(&buf[..head_end]).to_string();
                let content_len = req
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.trim().eq_ignore_ascii_case("content-length").then(|| v.trim().parse::<usize>().ok())?
                    })
                    .unwrap_or(0);
                let mut body_len = buf.len() - head_end;
                while body_len < content_len {
                    let n = s.read(&mut tmp).unwrap();
                    if n == 0 {
                        break;
                    }
                    body_len += n;
                }
                let req_lower = req.to_ascii_lowercase();
                assert!(req_lower.contains("user-agent:"), "missing User-Agent on req {i}: {req}");
                if check_list {
                    assert!(req.contains("orderBy=modifiedTime%20desc"), "missing orderBy on req {i}: {req}");
                }
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                s.write_all(resp.as_bytes()).unwrap();
            }
        });

        let ag = crate::net::agent(crate::net::Profile::Default);
        let base = format!("http://127.0.0.1:{}/drive/v3/files", addr.port());
        let up = format!("http://127.0.0.1:{}/upload/drive/v3/files", addr.port());
        let msg = upload_at(&ag, &base, &up, "tok123", b"abc".to_vec()).unwrap();
        assert!(msg.contains("Updated"), "expected PATCH update, got: {msg}");

        let err_401 = upload_at(&ag, &base, &up, "tok123", b"abc".to_vec()).unwrap_err();
        assert!(err_401.contains("HTTP 401"), "got: {err_401}");

        let err_bad = upload_at(&ag, &base, &up, "tok123", b"abc".to_vec()).unwrap_err();
        assert!(err_bad.contains("invalid JSON"), "got: {err_bad}");
        srv.join().unwrap();
    }
}
