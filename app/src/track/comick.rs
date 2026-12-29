//! Comick integrations API v1 HID encoding, search, status/progress mapping, and push.

use super::*;

pub(super) const COMICK_API: &str = "https://api.comick.dev/integrations/v1";

pub(super) const COMICK_NON8_FLAG: i64 = 1i64 << 48;
const COMICK_HASH_MASK: i64 = (1i64 << 48) - 1;


/// Deterministic 8-char base64url HID <-> 48-bit integer matching Mihon's `ComickUtil.kt`.
pub(super) fn comick_hid_to_i64(hid: &str) -> Option<i64> {
    if hid.len() != 8 {
        return None;
    }
    let bytes = URL_SAFE_NO_PAD.decode(hid).ok()?;
    if bytes.len() != 6 {
        return None;
    }
    Some(bytes.iter().fold(0i64, |acc, &b| (acc << 8) | i64::from(b)))
}

pub(super) fn comick_i64_to_hid(id: i64) -> Option<String> {
    if !(0..(1i64 << 48)).contains(&id) {
        return None;
    }
    let bytes: [u8; 6] = [
        (id >> 40) as u8,
        (id >> 32) as u8,
        (id >> 24) as u8,
        (id >> 16) as u8,
        (id >> 8) as u8,
        id as u8,
    ];
    Some(URL_SAFE_NO_PAD.encode(bytes))
}

fn is_valid_comick_hid(hid: &str) -> bool {
    !hid.is_empty()
        && hid.len() <= 64
        && hid != "."
        && hid != ".."
        && hid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Maps any Comick HID to a positive `i64`: exact 8-char base64url HIDs use Mihon's reversible 48-bit
/// encoding, while non-8-char HIDs map into `[1<<48, 1<<49)` and resolve back from `Track.url`.
pub(super) fn comick_media_id(hid: &str) -> Option<i64> {
    if !is_valid_comick_hid(hid) {
        return None;
    }
    if let Some(exact) = comick_hid_to_i64(hid) {
        return Some(exact);
    }
    let digest = Sha256::digest(hid.as_bytes());
    let mut b = [0u8; 8];
    b.copy_from_slice(&digest[..8]);
    let hash = i64::from_be_bytes(b) & COMICK_HASH_MASK;
    Some(COMICK_NON8_FLAG | hash)
}

pub(super) fn comick_hid_from_url(url: &str) -> Option<&str> {
    if let Some((_, frag)) = url.split_once('#') {
        for kv in frag.split('&') {
            if let Some(val) = kv.strip_prefix("hid=")
                && is_valid_comick_hid(val)
            {
                return Some(val);
            }
        }
    }
    let no_frag = url.split('#').next().unwrap_or(url);
    let no_query = no_frag.split('?').next().unwrap_or(no_frag);
    if let Some((_, rest)) = no_query.split_once("/titles/") {
        let seg = rest.split('/').next().unwrap_or_default();
        if is_valid_comick_hid(seg) {
            return Some(seg);
        }
    }
    None
}

pub(super) fn comick_resolve_hid(t: &Track) -> Option<String> {
    comick_i64_to_hid(t.media_id)
        .or_else(|| comick_hid_from_url(&t.url).map(str::to_string))
}

pub(super) fn comick_status_from(s: i64) -> i64 {
    match s {
        1..=5 => s,
        6 | 7 => READING,
        _ => 5,
    }
}

pub(super) fn comick_status_to(s: i64) -> i64 {
    match s {
        1..=5 => s,
        6 | 7 => READING,
        _ => 5,
    }
}

pub(super) fn parse_comick_last_read(d: &Value) -> f32 {
    d["progress"]["number"]
        .as_f64()
        .or_else(|| d["progress"]["number"].as_str().and_then(|s| s.parse::<f64>().ok()))
        .or_else(|| d["progress"].as_f64())
        .or_else(|| d["progress"].as_str().and_then(|s| s.parse::<f64>().ok()))
        .filter(|v| v.is_finite() && *v >= 0.)
        .unwrap_or(0.) as f32
}

fn parse_comick_total(v: &Value) -> Option<i64> {
    for candidate in [&v["total_chapters"], &v["last_chapter"], &v["chapters"]] {
        if let Some(n) = candidate.as_i64().filter(|&n| n > 0) {
            return Some(n);
        }
        if let Some(f) = candidate.as_f64().filter(|f| f.is_finite() && *f > 0.) {
            return Some(f.floor() as i64);
        }
        if let Some(f) = candidate.as_str().and_then(|s| s.trim().parse::<f64>().ok()).filter(|f| f.is_finite() && *f > 0.) {
            return Some(f.floor() as i64);
        }
    }
    None
}

pub(super) fn comick_apply_entry(d: &Value, t: &mut Track) {
    t.status = comick_status_from(d["status"].as_i64().unwrap_or(5));
    t.last_read = parse_comick_last_read(d);
    t.score = d["rating"].as_f64().unwrap_or(0.) as f32;
    if let Some(priv_flag) = d["private"].as_bool().or_else(|| d["is_private"].as_bool()) {
        t.private = priv_flag;
    }
    if let Some(started) = d.get("started_at").filter(|v| !v.is_null()).or_else(|| d.get("start_date").filter(|v| !v.is_null())) {
        t.started = parse_iso_date_ms(started);
    } else if d.get("started_at").is_some() || d.get("start_date").is_some() {
        t.started = 0;
    }
    if let Some(finished) = d
        .get("finished_at")
        .filter(|v| !v.is_null())
        .or_else(|| d.get("completed_at").filter(|v| !v.is_null()))
        .or_else(|| d.get("finish_date").filter(|v| !v.is_null()))
    {
        t.finished = parse_iso_date_ms(finished);
    } else if d.get("finished_at").is_some() || d.get("completed_at").is_some() || d.get("finish_date").is_some() {
        t.finished = 0;
    }
    if let Some(total) = parse_comick_total(d).or_else(|| parse_comick_total(&d["title"])) {
        t.total = total;
    }
}

pub(super) fn comick_build_push_body(t: &Track, opts: PushOpts) -> Value {
    let progress = if t.last_read > 0. {
        let ch = ((t.last_read as f64) * 100.).round() / 100.;
        json!({ "number": format!("{ch}") })
    } else {
        Value::Null
    };
    let mut map = serde_json::Map::new();
    map.insert("status".into(), json!(comick_status_to(t.status)));
    if t.score >= 1. {
        map.insert("rating".into(), json!((t.score.round() as i64).clamp(1, 10)));
    } else if opts.score_dirty {
        map.insert("rating".into(), Value::Null);
    }
    map.insert("progress".into(), progress);
    if opts.private_dirty || t.private {
        map.insert("private".into(), json!(t.private));
    }
    if t.started > 0 {
        map.insert("started_at".into(), json!(crate::time::ymd_utc(t.started)));
    } else if opts.started_dirty {
        map.insert("started_at".into(), Value::Null);
    }
    if t.finished > 0 {
        map.insert("finished_at".into(), json!(crate::time::ymd_utc(t.finished)));
    } else if opts.finished_dirty {
        map.insert("finished_at".into(), Value::Null);
    }
    Value::Object(map)
}


// Comick (integrations/v1 REST API)

pub(super) fn comick_found(m: &Value) -> Option<Found> {
    let hid = m["hid"].as_str()?;
    let id = comick_media_id(hid)?;
    let kind = match m["country"].as_str() {
        Some("kr") => "manhwa",
        Some("cn") => "manhua",
        Some("fr") => "manfra",
        _ => "manga",
    };
    let mut url = m["url"].as_str().unwrap_or_default().trim().to_string();
    if url.is_empty() {
        url = format!("https://comick.dev/titles/{hid}");
    } else if comick_i64_to_hid(id).is_none() && comick_hid_from_url(&url) != Some(hid) {
        let sep = if url.contains('#') { '&' } else { '#' };
        url = format!("{url}{sep}hid={hid}");
    }
    Some(Found {
        id,
        title: m["title"].as_str().unwrap_or_default().to_string(),
        kind: kind.to_string(),
        year: m["year"].as_i64().map(|y| y.to_string()).unwrap_or_default(),
        chapters: parse_comick_total(m).unwrap_or(0),
        url,
        cover: m["cover_url"].as_str().unwrap_or_default().to_string(),
    })
}

pub(super) fn comick_search_page(login: &Login, query: &str, page: u32) -> Result<SearchPage, TrackErr> {
    if let Some(hid) = parse_id_query(query) {
        return match http::call_ua(login, "GET", &format!("{COMICK_API}/titles/{}", encode(hid)), None) {
            Err(e) if e.kind == TrackErrKind::NotFound => Ok(SearchPage { items: vec![], has_next: false, next_cursor: None }),
            Err(e) => Err(e),
            Ok(v) => Ok(SearchPage {
                items: comick_found(&v["data"]).into_iter().collect(),
                has_next: false,
                next_cursor: None,
            }),
        };
    }
    let q: String = query.chars().take(100).collect();
    let ag = http::agent();
    let user_agent = http::ua();
    let auth = format!("Bearer {}", login.access);
    let page_str = page.to_string();
    let v = http::read_response(crate::net::execute_with_retry(2, true, false, || {
        ag.get(&format!("{COMICK_API}/titles"))
            .config()
            .http_status_as_error(false)
            .build()
            .header("User-Agent", &user_agent)
            .header("Accept", "application/json")
            .header("Authorization", &auth)
            .query_pairs([("q", q.as_str()), ("media_type", "manga"), ("limit", "20"), ("page", page_str.as_str())])
            .call()
    }))?;
    let raw_len = v["data"].as_array().map_or(0, Vec::len);
    let items: Vec<Found> = v["data"].as_array().into_iter().flatten().filter_map(comick_found).collect();
    let has_next = v["pagination"]["has_next"]
        .as_bool()
        .or_else(|| v["meta"]["has_next"].as_bool())
        .unwrap_or(raw_len >= 20);
    Ok(SearchPage { items, has_next, next_cursor: None })
}

pub(super) fn comick_entry(login: &Login, t: &mut Track) -> Result<Option<()>, TrackErr> {
    let Some(hid) = comick_resolve_hid(t) else { return Ok(None) };
    let v = match http::call_ua(login, "GET", &format!("{COMICK_API}/me/library/{}", encode(&hid)), None) {
        Err(e) if e.kind == TrackErrKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
        Ok(v) => v,
    };
    let d = &v["data"];
    Ok(d.is_object().then(|| comick_apply_entry(d, t)))
}

pub(super) fn comick_push_with_opts(login: &Login, t: &mut Track, opts: PushOpts) -> Result<(), TrackErr> {
    let hid = comick_resolve_hid(t).ok_or_else(|| TrackErr::permanent("Invalid Comick series ID"))?;
    let body = comick_build_push_body(t, opts);
    let url = format!("{COMICK_API}/me/library/{}", encode(&hid));
    match http::call_ua(login, "PATCH", &url, Some(body.clone())) {
        Err(e) if e.kind == TrackErrKind::NotFound => http::call_ua(login, "PUT", &url, Some(body)).map(|_| ()),
        other => other.map(|_| ()),
    }
}

