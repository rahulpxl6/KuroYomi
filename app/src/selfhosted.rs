//! Self-hosted Komga, Kavita, and Suwayomi-Server connection and progress helpers.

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
    if !(base.starts_with("http://") || base.starts_with("https://")) {
        return Err("Server URL must start with http:// or https://".into());
    }
    Ok(base.to_owned())
}

fn basic_auth(user: &str, secret: &str) -> String {
    format!("Basic {}", B64.encode(format!("{user}:{secret}")))
}

/// Tests connectivity and returns a concise human summary (with redacted errors).
pub fn test_connection(kind: ServerKind, base_url: &str, user: &str, secret: &str) -> Result<String, String> {
    let base = normalize_base(base_url)?;
    let has_creds = !user.trim().is_empty() || !secret.trim().is_empty() || crate::net::url_has_userinfo(&base);
    crate::net::check_remote_https(kind.label(), &base, has_creds, crate::net::allow_insecure_http())?;
    crate::net::ensure_proxy_valid_for(&base)?;
    let ag = agent();
    match kind {
        ServerKind::Komga => {
            let endpoint = format!("{base}/api/v1/series?size=1");
            let mut req = ag.get(&endpoint).header("Accept", "application/json");
            if !user.trim().is_empty() {
                req = req.header("Authorization", basic_auth(user.trim(), secret));
            } else if !secret.trim().is_empty() {
                req = req.header("X-API-Key", secret.trim());
            }
            let res = req.call().map_err(|e| format!("Komga error: {}", crate::net::redact_log(&e.to_string())))?;
            let text = crate::net::read_string_capped(res, 2 * 1024 * 1024)?;
            let val: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            let total = val["totalElements"].as_u64().unwrap_or(0);
            Ok(format!("Connected to Komga · {total} series"))
        }
        ServerKind::Kavita => {
            let endpoint = format!("{base}/api/Server/server-info");
            let mut req = ag.get(&endpoint).header("Accept", "application/json");
            if !secret.trim().is_empty() {
                req = req.header("Authorization", format!("Bearer {}", secret.trim()));
            }
            let res = req.call().map_err(|e| format!("Kavita error: {}", crate::net::redact_log(&e.to_string())))?;
            let text = crate::net::read_string_capped(res, 2 * 1024 * 1024)?;
            let val: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            let ver = val["kavitaVersion"].as_str().unwrap_or("ok");
            Ok(format!("Connected to Kavita ({ver})"))
        }
        ServerKind::Suwayomi => {
            let endpoint = format!("{base}/api/graphql");
            let mut req = ag.post(&endpoint).header("Content-Type", "application/json");
            if !user.trim().is_empty() {
                req = req.header("Authorization", basic_auth(user.trim(), secret));
            } else if !secret.trim().is_empty() {
                req = req.header("Authorization", format!("Bearer {}", secret.trim()));
            }
            let body = json!({ "query": "{ mangas { totalCount } }" }).to_string();
            let res = req.send(&body).map_err(|e| format!("Suwayomi error: {}", crate::net::redact_log(&e.to_string())))?;
            let text = crate::net::read_string_capped(res, 2 * 1024 * 1024)?;
            let val: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            let total = val["data"]["mangas"]["totalCount"].as_u64().unwrap_or(0);
            Ok(format!("Connected to Suwayomi-Server · {total} series"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_self_hosted_tracker_ids_and_validates_urls() {
        assert_eq!(ServerKind::Komga.tracker_id(), 6);
        assert_eq!(ServerKind::Kavita.tracker_id(), 8);
        assert_eq!(ServerKind::Suwayomi.tracker_id(), 9);
        assert_eq!(ServerKind::from_key("kavita"), ServerKind::Kavita);
        assert!(normalize_base("ftp://bad").is_err());
        assert_eq!(normalize_base("https://komga.local/").unwrap(), "https://komga.local");
    }
}
