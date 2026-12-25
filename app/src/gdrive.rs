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

fn find_existing_id(token: &str) -> Result<Option<String>, String> {
    let q = format!("name='{FILE_NAME}' and trashed=false");
    let url = format!("{DRIVE_FILES}?spaces=appDataFolder&q={}&fields=files(id,name,modifiedTime)&pageSize=5", url_encode(&q));
    let ag = agent();
    let res = crate::net::execute_with_retry(2, true, true, || {
        ag.get(&url)
            .config()
            .http_status_as_error(false)
            .build()
            .header("Authorization", format!("Bearer {}", token.trim()))
            .call()
    })
    .map_err(|e| format!("Google Drive list failed: {}", crate::net::redact_log(&e.to_string())))?;
    let text = crate::net::read_string_capped(res, 2 * 1024 * 1024)?;
    let val: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    Ok(val["files"]
        .as_array()
        .and_then(|arr| arr.first())
        .and_then(|f| f["id"].as_str())
        .map(str::to_owned))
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
    let token = token.trim();
    if token.is_empty() {
        return Err("Enter a Google Drive OAuth access token first.".into());
    }
    if let Some(id) = find_existing_id(token)? {
        let url = format!("{DRIVE_UPLOAD}/{id}?uploadType=media");
        let ag = agent();
        let resp = crate::net::execute_with_retry(2, false, false, || {
            ag.patch(&url)
                .config()
                .http_status_as_error(false)
                .build()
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
    let ag = agent();
    let resp = crate::net::execute_with_retry(2, false, false, || {
        ag.post(format!("{DRIVE_UPLOAD}?uploadType=multipart"))
            .config()
            .http_status_as_error(false)
            .build()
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
    let token = token.trim();
    if token.is_empty() {
        return Err("Enter a Google Drive OAuth access token first.".into());
    }
    let id = find_existing_id(token)?.ok_or_else(|| format!("No {FILE_NAME} backup found in Google Drive appDataFolder."))?;
    let url = format!("{DRIVE_FILES}/{id}?alt=media");
    let ag = agent();
    let resp = crate::net::execute_with_retry(2, true, false, || {
        ag.get(&url)
            .config()
            .http_status_as_error(false)
            .build()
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

    #[test]
    fn encodes_drive_query_safely() {
        assert_eq!(url_encode("name='a b'"), "name%3D%27a%20b%27");
        assert!(upload("", vec![]).is_err());
        assert!(download("").is_err());
    }
}
