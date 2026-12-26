//! Self-hosted Komga, Kavita, and Suwayomi-Server connection test preview helpers.
//! Full browsing and progress sync clients are not implemented yet.

use base64::{Engine, engine::general_purpose::STANDARD as B64};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerKind {
    Komga,
    Kavita,
    Suwayomi,
}

impl ServerKind {
    pub fn from_key(s: &str) -> Self {
        match s {
            "kavita" => Self::Kavita,
            "suwayomi" => Self::Suwayomi,
            _ => Self::Komga,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Komga => "komga",
            Self::Kavita => "kavita",
            Self::Suwayomi => "suwayomi",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Komga => "Komga",
            Self::Kavita => "Kavita",
            Self::Suwayomi => "Suwayomi",
        }
    }

    #[cfg(test)]
    pub fn tracker_id(self) -> i64 {
        match self {
            Self::Komga => 6,
            Self::Kavita => 8,
            Self::Suwayomi => 9,
        }
    }
}

fn agent() -> ureq::Agent {
    crate::net::agent(crate::net::Profile::Default)
}

fn normalize_base(url: &str) -> Result<String, String> {
    let base = url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("Enter a server URL first.".into());
    }
    let lower = base.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err("Server URL must start with http:// or https://".into());
    }
    Ok(base.to_owned())
}

fn basic_auth(user: &str, secret: &str) -> String {
    format!("Basic {}", B64.encode(format!("{user}:{secret}")))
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

fn redact_secret(msg: &str, secret: &str) -> String {
    let mut out = msg.to_owned();
    let s = secret.trim();
    if !s.is_empty() {
        out = out.replace(s, "[redacted]");
        let enc = url_encode(s);
        if enc != s {
            out = out.replace(&enc, "[redacted]");
        }
    }
    crate::net::redact_log(&out)
}

fn looks_like_jwt(s: &str) -> bool {
    let mut parts = s.split('.');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(a), Some(b), Some(c), None) => {
            !a.is_empty()
                && !b.is_empty()
                && !c.is_empty()
                && [a, b, c].iter().all(|p| {
                    p.bytes()
                        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_' | b'='))
                })
        }
        _ => false,
    }
}

fn parse_json_response(
    label: &str,
    resp: ureq::http::Response<ureq::Body>,
    secret: &str,
) -> Result<(u16, Value), String> {
    let status = resp.status().as_u16();
    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let text = crate::net::read_string_capped(resp, 2 * 1024 * 1024)
        .map_err(|e| format!("{label} read error: {}", redact_secret(&e, secret)))?;
    if !(200..300).contains(&status) {
        return Ok((status, Value::Null));
    }
    if ct.contains("text/html") || text.trim_start().starts_with('<') {
        return Err(format!(
            "{label} returned an HTML page instead of JSON (check server URL or login redirect)."
        ));
    }
    let val: Value = serde_json::from_str(&text)
        .map_err(|e| format!("{label} returned invalid JSON: {e}"))?;
    if !val.is_object() {
        return Err(format!("{label} returned an unexpected JSON response."));
    }
    Ok((status, val))
}

/// Tests connectivity and returns a concise preview summary (with redacted errors).
pub fn test_connection(kind: ServerKind, base_url: &str, user: &str, secret: &str) -> Result<String, String> {
    let base = normalize_base(base_url)?;
    let has_creds = !user.trim().is_empty() || !secret.trim().is_empty() || crate::net::url_has_userinfo(&base);
    crate::net::check_remote_https(kind.label(), &base, has_creds, crate::net::allow_insecure_http())?;
    crate::net::ensure_proxy_valid_for(&base)?;
    let ag = agent();
    let ua = crate::net::user_agent("KuroYomi");
    let user = user.trim();
    let secret = secret.trim();

    match kind {
        ServerKind::Komga => {
            let endpoint = format!("{base}/api/v1/series?size=1");
            let call_komga = |use_api_key: bool| {
                let mut req = ag
                    .get(&endpoint)
                    .config()
                    .http_status_as_error(false)
                    .build()
                    .header("User-Agent", &ua)
                    .header("Accept", "application/json");
                if use_api_key {
                    req = req.header("X-API-Key", secret);
                } else if !user.is_empty() {
                    req = req.header("Authorization", basic_auth(user, secret));
                } else if !secret.is_empty() {
                    req = req.header("X-API-Key", secret);
                }
                req.call()
            };
            let res = call_komga(false)
                .map_err(|e| format!("Komga error: {}", redact_secret(&e.to_string(), secret)))?;
            let (mut status, mut val) = parse_json_response("Komga", res, secret)?;
            // If both user and an API key were entered, retry once with X-API-Key on 401.
            if status == 401 && !user.is_empty() && !secret.is_empty() {
                let retry = call_komga(true)
                    .map_err(|e| format!("Komga error: {}", redact_secret(&e.to_string(), secret)))?;
                (status, val) = parse_json_response("Komga", retry, secret)?;
            }
            if !(200..300).contains(&status) {
                return Err(format!("Komga returned HTTP {status} (check credentials or API key)."));
            }
            let total = val["totalElements"]
                .as_u64()
                .ok_or("Komga response omitted totalElements (check server URL or auth).")?;
            Ok(format!("Connected to Komga · {total} series (preview test)"))
        }
        ServerKind::Kavita => {
            let bearer = if secret.is_empty() {
                None
            } else {
                let auth_url = format!(
                    "{base}/api/Plugin/authenticate?apiKey={}&pluginName=KuroYomi",
                    url_encode(secret)
                );
                let auth_res = ag
                    .post(&auth_url)
                    .config()
                    .http_status_as_error(false)
                    .build()
                    .header("User-Agent", &ua)
                    .header("Accept", "application/json")
                    .send("")
                    .map_err(|e| format!("Kavita auth error: {}", redact_secret(&e.to_string(), secret)))?;
                let (auth_status, auth_val) = parse_json_response("Kavita auth", auth_res, secret)?;
                if (200..300).contains(&auth_status) {
                    let tok = auth_val["token"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or("Kavita /api/Plugin/authenticate omitted token.")?;
                    Some(tok.to_owned())
                } else if looks_like_jwt(secret) {
                    Some(secret.to_owned())
                } else {
                    return Err(format!("Kavita API key authentication failed (HTTP {auth_status})."));
                }
            };
            let endpoint = format!("{base}/api/Server/server-info");
            let mut req = ag
                .get(&endpoint)
                .config()
                .http_status_as_error(false)
                .build()
                .header("User-Agent", &ua)
                .header("Accept", "application/json");
            if let Some(tok) = bearer.as_deref() {
                req = req.header("Authorization", format!("Bearer {tok}"));
            }
            let res = req
                .call()
                .map_err(|e| {
                    let msg = redact_secret(&e.to_string(), secret);
                    let msg = bearer.as_deref().map_or(msg.clone(), |t| redact_secret(&msg, t));
                    format!("Kavita error: {msg}")
                })?;
            let (status, val) = parse_json_response("Kavita", res, bearer.as_deref().unwrap_or(secret))?;
            if !(200..300).contains(&status) {
                return Err(format!("Kavita returned HTTP {status}."));
            }
            let ver = val["kavitaVersion"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("Kavita response omitted kavitaVersion (check server URL or auth).")?;
            Ok(format!("Connected to Kavita ({ver}, preview test)"))
        }
        ServerKind::Suwayomi => {
            let endpoint = format!("{base}/api/graphql");
            let mut req = ag
                .post(&endpoint)
                .config()
                .http_status_as_error(false)
                .build()
                .header("User-Agent", &ua)
                .header("Accept", "application/json")
                .header("Content-Type", "application/json");
            if !user.is_empty() {
                req = req.header("Authorization", basic_auth(user, secret));
            } else if !secret.is_empty() {
                req = req.header("Authorization", format!("Bearer {secret}"));
            }
            let body = json!({ "query": "{ mangas { totalCount } }" }).to_string();
            let res = req
                .send(&body)
                .map_err(|e| format!("Suwayomi error: {}", redact_secret(&e.to_string(), secret)))?;
            let (status, val) = parse_json_response("Suwayomi", res, secret)?;
            if !(200..300).contains(&status) {
                return Err(format!("Suwayomi returned HTTP {status}."));
            }
            if let Some(errs) = val["errors"].as_array().filter(|a| !a.is_empty()) {
                let msg = errs[0]["message"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("GraphQL query failed");
                return Err(format!("Suwayomi GraphQL error: {}", redact_secret(msg, secret)));
            }
            let total = val["data"]["mangas"]["totalCount"]
                .as_u64()
                .ok_or("Suwayomi response omitted data.mangas.totalCount.")?;
            Ok(format!("Connected to Suwayomi-Server · {total} series (preview test)"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn read_req(stream: &mut std::net::TcpStream) -> (String, String, Vec<(String, String)>) {
        stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let end;
        loop {
            let n = stream.read(&mut tmp).unwrap();
            buf.extend_from_slice(&tmp[..n]);
            if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                end = p + 4;
                break;
            }
        }
        let head = String::from_utf8_lossy(&buf[..end - 4]).to_string();
        let mut lines = head.split("\r\n");
        let mut parts = lines.next().unwrap().split_whitespace();
        let method = parts.next().unwrap().to_string();
        let path = parts.next().unwrap().to_string();
        let mut content_len = 0usize;
        let headers: Vec<(String, String)> = lines
            .filter_map(|l| {
                l.split_once(':').map(|(k, v)| {
                    let kl = k.trim().to_ascii_lowercase();
                    let vv = v.trim().to_string();
                    if kl == "content-length" {
                        content_len = vv.parse().unwrap_or(0);
                    }
                    (kl, vv)
                })
            })
            .collect();
        let mut have = buf.len() - end;
        while have < content_len {
            let n = stream.read(&mut tmp).unwrap();
            if n == 0 {
                break;
            }
            have += n;
        }
        (method, path, headers)
    }

    #[test]
    fn maps_self_hosted_tracker_ids_and_validates_urls() {
        assert_eq!(ServerKind::Komga.tracker_id(), 6);
        assert_eq!(ServerKind::Kavita.tracker_id(), 8);
        assert_eq!(ServerKind::Suwayomi.tracker_id(), 9);
        assert_eq!(ServerKind::from_key("kavita"), ServerKind::Kavita);
        assert!(normalize_base("ftp://bad").is_err());
        assert_eq!(normalize_base("https://komga.local/").unwrap(), "https://komga.local");
        assert!(looks_like_jwt("eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.sig_val"));
        assert!(!looks_like_jwt("plain-api-key"));
    }

    #[test]
    fn tests_komga_fallback_kavita_exchange_html_rejection_and_graphql_errors() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = std::thread::spawn(move || {
            // 1. Komga with non-empty user + API key: Basic gets 401 -> retry with X-API-Key -> 200
            let (mut s, _) = listener.accept().unwrap();
            let (_, p, h) = read_req(&mut s);
            assert_eq!(p, "/api/v1/series?size=1");
            assert!(h.iter().any(|(k, v)| k == "authorization" && v.starts_with("Basic ")));
            s.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();

            let (mut s, _) = listener.accept().unwrap();
            let (_, _, h) = read_req(&mut s);
            assert!(h.iter().any(|(k, v)| k == "x-api-key" && v == "komga_key_99"));
            let body = r#"{"totalElements":42}"#;
            s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();

            // 2. Komga returning HTML login page -> must error, NOT "0 series"
            let (mut s, _) = listener.accept().unwrap();
            let _ = read_req(&mut s);
            let html = "<!doctype html><html>login</html>";
            s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}", html.len()).as_bytes()).unwrap();

            // 3. Kavita exchanges API key at /api/Plugin/authenticate -> Bearer on server-info
            let (mut s, _) = listener.accept().unwrap();
            let (m, p, _) = read_req(&mut s);
            assert_eq!(m, "POST");
            assert!(p.starts_with("/api/Plugin/authenticate?apiKey=kavita_secret_77&pluginName=KuroYomi"));
            let tok = r#"{"token":"jwt_exchanged"}"#;
            s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{tok}", tok.len()).as_bytes()).unwrap();

            let (mut s, _) = listener.accept().unwrap();
            let (_, p, h) = read_req(&mut s);
            assert_eq!(p, "/api/Server/server-info");
            assert!(h.iter().any(|(k, v)| k == "authorization" && v == "Bearer jwt_exchanged"));
            let info = r#"{"kavitaVersion":"0.8.4"}"#;
            s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{info}", info.len()).as_bytes()).unwrap();

            // 4. Suwayomi GraphQL errors array must fail
            let (mut s, _) = listener.accept().unwrap();
            let (m, p, _) = read_req(&mut s);
            assert_eq!((m.as_str(), p.as_str()), ("POST", "/api/graphql"));
            let gql = r#"{"data":null,"errors":[{"message":"Unauthorized query"}]}"#;
            s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{gql}", gql.len()).as_bytes()).unwrap();
        });

        let base = format!("http://127.0.0.1:{}", addr.port());
        let ok = test_connection(ServerKind::Komga, &base, "alice", "komga_key_99").unwrap();
        assert!(ok.contains("42 series") && ok.contains("preview test"), "got: {ok}");

        let html_err = test_connection(ServerKind::Komga, &base, "", "k").unwrap_err();
        assert!(html_err.contains("HTML"), "got: {html_err}");

        let kav = test_connection(ServerKind::Kavita, &base, "", "kavita_secret_77").unwrap();
        assert!(kav.contains("0.8.4") && kav.contains("preview test"), "got: {kav}");

        let suw_err = test_connection(ServerKind::Suwayomi, &base, "", "tok").unwrap_err();
        assert!(suw_err.contains("Unauthorized query"), "got: {suw_err}");
        srv.join().unwrap();
    }
}
