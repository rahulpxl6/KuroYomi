//! Shared HTTP agent, retry wrappers, User-Agent header, and GraphQL/JSON response decoders.

use super::*;

const USER_AGENT: &str = concat!("KuroYomi/", env!("CARGO_PKG_VERSION"), " (https://github.com/rahulpxl6/KuroYomi)");
// Kitsu's public app, the same one Mihon signs in with.
// HTTP

pub(super) fn parse_graphql_response(v: Value) -> Result<Value, TrackErr> {
    if let Some(errs) = v["errors"].as_array()
        && !errs.is_empty()
    {
        let mut kind = TrackErrKind::Permanent;
        for e in errs {
            let code = e["status"]
                .as_u64()
                .or_else(|| e["extensions"]["status"].as_u64());
            match code {
                Some(401) => {
                    kind = TrackErrKind::Unauthorized;
                    break;
                }
                Some(429) => kind = TrackErrKind::RateLimited,
                Some(404) if kind == TrackErrKind::Permanent => kind = TrackErrKind::NotFound,
                Some(500..=599) if kind == TrackErrKind::Permanent => kind = TrackErrKind::Transient,
                _ => {}
            }
        }
        let msg = errs[0]["message"]
            .as_str()
            .unwrap_or("The tracker refused that");
        let safe = crate::net::redact_log(msg);
        return Err(TrackErr { kind, message: safe, retry_after_ms: None });
    }
    Ok(v["data"].clone())
}

pub(super) fn read_response(res: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Value, TrackErr> {
    let res = res.map_err(|e| match e {
        ureq::Error::StatusCode(401) => TrackErr::unauthorized("Signed out. Sign in again in Settings."),
        ureq::Error::StatusCode(404) => TrackErr::not_found("Not found."),
        ureq::Error::StatusCode(429) => TrackErr::rate_limited(None, "Too many requests. Queued for retry."),
        ureq::Error::StatusCode(code @ 500..=599) => TrackErr::transient(format!("Tracker returned HTTP {code}.")),
        ureq::Error::StatusCode(code) => TrackErr::permanent(format!("Tracker returned HTTP {code}.")),
        other => TrackErr::transient(crate::net::redact_log(&other.to_string())),
    })?;
    let status = res.status().as_u16();
    let now_secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let retry_after_ms = res
        .headers()
        .get("Retry-After")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| parse_retry_after_ms(s, now_secs));
    let text = crate::net::read_string_capped(res, crate::net::DEFAULT_BODY_LIMIT).map_err(TrackErr::transient)?;
    if status == 401 {
        return Err(TrackErr::unauthorized("Signed out. Sign in again in Settings."));
    }
    if status == 404 {
        return Err(TrackErr::not_found("Not found."));
    }
    if status == 429 {
        return Err(TrackErr::rate_limited(retry_after_ms, "Too many requests. Queued for retry."));
    }
    if (500..=599).contains(&status) {
        return Err(TrackErr::transient(format!("Tracker returned HTTP {status}.")));
    }
    if !(200..400).contains(&status) {
        let detail = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| {
                v["message"]
                    .as_str()
                    .or_else(|| v["error_description"].as_str())
                    .or_else(|| v["error"].as_str())
                    .or_else(|| v["errors"].as_array().and_then(|a| a.first()).and_then(|e| e["message"].as_str()))
                    .map(|s| crate::net::redact_log(s.trim()))
            })
            .filter(|s| !s.is_empty());
        let msg = match detail {
            Some(d) => format!("Tracker returned HTTP {status}: {}", d.chars().take(180).collect::<String>()),
            None => format!("Tracker returned HTTP {status}."),
        };
        return Err(TrackErr::permanent(msg));
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).map_err(|e| TrackErr::permanent(e.to_string()))
}

pub(super) fn ua() -> String {
    crate::net::user_agent(USER_AGENT)
}

pub(super) fn agent() -> ureq::Agent {
    crate::net::agent(crate::net::Profile::HttpsStrict)
}

pub(super) fn try_agent() -> Result<ureq::Agent, String> {
    crate::net::ensure_proxy_valid_remote()?;
    Ok(agent())
}

pub(super) fn form(url: &str, fields: &[(&str, &str)]) -> Result<Value, TrackErr> {
    let ag = agent();
    read_response(crate::net::execute_with_retry(2, false, false, || {
        ag.post(url)
            .config()
            .http_status_as_error(false)
            .build()
            .send_form(fields.iter().copied())
    }))
}


/// A JSON request with the sign-in's token.
pub(super) fn call(login: &Login, method: &str, url: &str, body: Option<Value>) -> Result<Value, TrackErr> {
    let auth = format!("Bearer {}", login.access);
    let ag = agent();
    let payload = body.unwrap_or_default().to_string();
    let retry_500 = matches!(method, "GET" | "DELETE" | "PUT");
    read_response(crate::net::execute_with_retry(2, retry_500, false, || match method {
        "GET" => ag.get(url).config().http_status_as_error(false).build().header("Authorization", &auth).call(),
        "DELETE" => ag.delete(url).config().http_status_as_error(false).build().header("Authorization", &auth).call(),
        _ => if method == "PUT" { ag.put(url) } else { ag.post(url) }
            .config()
            .http_status_as_error(false)
            .build()
            .header("Authorization", &auth)
            .header("Content-Type", "application/json")
            .send(&payload),
    }))
}

pub(super) fn graphql(endpoint: &str, login: &Login, query: &str, variables: Value) -> Result<Value, TrackErr> {
    let body = json!({ "query": query, "variables": variables }).to_string();
    let ag = agent();
    let auth = format!("Bearer {}", login.access);
    let v = read_response(crate::net::execute_with_retry(2, false, false, || {
        ag.post(endpoint)
            .config()
            .http_status_as_error(false)
            .build()
            .header("Authorization", &auth)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .send(&body)
    }))?;
    parse_graphql_response(v)
}


/// A JSON request with User-Agent and bearer token, supporting GET, POST, PUT, PATCH, and DELETE.
pub(super) fn call_ua(login: &Login, method: &str, url: &str, body: Option<Value>) -> Result<Value, TrackErr> {
    let auth = format!("Bearer {}", login.access);
    let user_agent = ua();
    let ag = agent();
    let payload = body.unwrap_or_default().to_string();
    let retry_500 = matches!(method, "GET" | "DELETE" | "PUT");
    read_response(crate::net::execute_with_retry(2, retry_500, false, || match method {
        "GET" => ag.get(url).config().http_status_as_error(false).build().header("User-Agent", &user_agent).header("Accept", "application/json").header("Authorization", &auth).call(),
        "DELETE" => ag.delete(url).config().http_status_as_error(false).build().header("User-Agent", &user_agent).header("Accept", "application/json").header("Authorization", &auth).call(),
        "PATCH" => ag.patch(url).config().http_status_as_error(false).build().header("User-Agent", &user_agent).header("Accept", "application/json").header("Authorization", &auth).header("Content-Type", "application/json").send(&payload),
        "PUT" => ag.put(url).config().http_status_as_error(false).build().header("User-Agent", &user_agent).header("Accept", "application/json").header("Authorization", &auth).header("Content-Type", "application/json").send(&payload),
        _ => ag.post(url).config().http_status_as_error(false).build().header("User-Agent", &user_agent).header("Accept", "application/json").header("Authorization", &auth).header("Content-Type", "application/json").send(&payload),
    }))
}

pub(super) fn graphql_ua(endpoint: &str, login: &Login, query: &str, variables: Value) -> Result<Value, TrackErr> {
    let body = json!({ "query": query, "variables": variables }).to_string();
    let ag = agent();
    let user_agent = ua();
    let auth = format!("Bearer {}", login.access);
    let v = read_response(crate::net::execute_with_retry(2, false, false, || {
        ag.post(endpoint)
            .config()
            .http_status_as_error(false)
            .build()
            .header("User-Agent", &user_agent)
            .header("Authorization", &auth)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .send(&body)
    }))?;
    parse_graphql_response(v)
}

