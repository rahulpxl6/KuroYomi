//! MangaBaka API v1/OAuth constants, search, metadata-preserving push, and add.

use super::*;

pub(super) const MANGABAKA_CLIENT: &str = "ioEOMuVxzvSEXhXrjQLkVQnhXQsZymDd";
pub(super) const MANGABAKA_OAUTH: &str = "https://mangabaka.org/auth/oauth2";
pub(super) const MANGABAKA_API: &str = "https://api.mangabaka.org/v1";
pub(super) const MANGABAKA_SCOPES: &str = "library.read library.write offline_access openid";

// MangaBaka

pub(super) const MB_STATUSES: [(i64, &str); 7] = [
    (READING, "reading"),
    (COMPLETED, "completed"),
    (ON_HOLD, "paused"),
    (DROPPED, "dropped"),
    (5, "plan_to_read"),
    (6, "rereading"),
    (7, "considering"),
];

pub(super) fn mb_status_from(s: &str) -> i64 {
    MB_STATUSES.iter().find(|(_, name)| *name == s).map_or(5, |(id, _)| *id)
}

pub(super) fn mb_status_to(s: i64) -> &'static str {
    MB_STATUSES.iter().find(|(id, _)| *id == s).map_or("reading", |(_, name)| *name)
}

pub(super) fn mb_get(login: Option<&Login>, url: &str, query: &[(&str, &str)]) -> Result<Value, TrackErr> {
    let ag = http::agent();
    let user_agent = http::ua();
    let auth = login.map(|l| format!("Bearer {}", l.access));
    http::read_response(crate::net::execute_with_retry(2, true, false, || {
        let mut req = ag
            .get(url)
            .config()
            .http_status_as_error(false)
            .build()
            .header("User-Agent", &user_agent)
            .query_pairs(query.iter().copied());
        if let Some(a) = &auth {
            req = req.header("Authorization", a);
        }
        req.call()
    }))
}

pub(super) fn mb_found(m: &Value) -> Found {
    let id = m["id"].as_i64().unwrap_or(0);
    let chapters = m["total_chapters"]
        .as_i64()
        .or_else(|| m["total_chapters"].as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(0);
    Found {
        id,
        title: m["title"].as_str().unwrap_or_default().to_string(),
        kind: m["type"].as_str().unwrap_or_default().replace('_', " "),
        year: m["published"]["start_date"].as_str().unwrap_or_default().chars().take(4).collect(),
        chapters,
        url: m["canonical_url"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("https://mangabaka.org/{id}")),
        cover: m["cover"]["x250"]["x1"]
            .as_str()
            .or(m["cover"]["x150"]["x1"].as_str())
            .unwrap_or_default()
            .to_string(),
    }
}

pub(super) fn mb_search_page(query: &str, page: u32) -> Result<SearchPage, TrackErr> {
    if let Some(id) = parse_id_query(query).and_then(|s| s.parse::<i64>().ok()) {
        return match mb_get(None, &format!("{MANGABAKA_API}/series/{id}"), &[]) {
            Err(e) if e.kind == TrackErrKind::NotFound => Ok(SearchPage { items: vec![], has_next: false, next_cursor: None }),
            Err(e) => Err(e),
            Ok(v) => Ok(SearchPage {
                items: v["data"].is_object().then(|| mb_found(&v["data"])).into_iter().collect(),
                has_next: false,
                next_cursor: None,
            }),
        };
    }
    let page_str = page.to_string();
    let v = mb_get(None, &format!("{MANGABAKA_API}/series/search"), &[("q", query), ("type_not", "novel"), ("limit", "30"), ("page", &page_str)])?;
    let items: Vec<Found> = v["data"].as_array().into_iter().flatten().map(mb_found).collect();
    let has_next = if let Some(next) = v["pagination"]["next"].as_str() {
        !next.is_empty()
    } else if let (Some(cur), Some(last)) = (v["pagination"]["page"].as_u64(), v["pagination"]["last"].as_u64()) {
        cur < last
    } else {
        items.len() >= 30
    };
    Ok(SearchPage { items, has_next, next_cursor: None })
}

fn mb_get_raw(login: &Login, media_id: i64) -> Result<Option<Value>, TrackErr> {
    if login.access.trim().is_empty() {
        return Err(TrackErr::unauthorized("MangaBaka signed you out. Sign in again in Settings."));
    }
    match mb_get(Some(login), &format!("{MANGABAKA_API}/my/library/{media_id}"), &[]) {
        Err(e) if e.kind == TrackErrKind::NotFound => Ok(None),
        Err(e) => Err(e),
        Ok(v) => Ok(v["data"].is_object().then(|| v["data"].clone())),
    }
}

/// Fills `t` from your MangaBaka library, if there is an entry.
pub(super) fn mb_entry_extra(login: &Login, t: &mut Track) -> Result<Option<TrackExtra>, TrackErr> {
    let Some(e) = mb_get_raw(login, t.media_id)? else { return Ok(None) };
    t.status = mb_status_from(e["state"].as_str().unwrap_or(""));
    t.last_read = e["progress_chapter"].as_f64().unwrap_or(0.) as f32;
    t.score = e["rating"].as_f64().unwrap_or(0.) as f32;
    t.private = e["is_private"].as_bool().unwrap_or(false);
    t.started = parse_iso_date_ms(&e["start_date"]);
    t.finished = parse_iso_date_ms(&e["finish_date"]);
    if let Some(ch) = e["series"]["total_chapters"]
        .as_i64()
        .or_else(|| e["series"]["total_chapters"].as_str().and_then(|s| s.parse().ok()))
        .filter(|&n| n > 0)
    {
        t.total = ch;
    }
    Ok(Some(TrackExtra {
        rereads: e["number_of_rereads"].as_i64(),
        notes: e["note"].as_str().map(str::to_string),
    }))
}

pub(super) fn mb_build_push_body(existing: Option<&Value>, t: &Track, opts: PushOpts, extra: Option<&TrackExtraPatch>) -> Value {
    let mut map = serde_json::Map::new();
    map.insert("state".into(), json!(mb_status_to(t.status)));
    if opts.private_dirty {
        map.insert("is_private".into(), json!(t.private));
    } else if let Some(p) = existing.and_then(|e| e.get("is_private")).filter(|v| !v.is_null()) {
        map.insert("is_private".into(), p.clone());
    } else {
        map.insert("is_private".into(), json!(t.private));
    }
    if t.last_read > 0. {
        // Round to 2 decimals to avoid f32 representation noise like 12.100000381469727.
        let ch = ((t.last_read as f64) * 100.).round() / 100.;
        map.insert("progress_chapter".into(), json!(ch));
    } else if existing.is_some() {
        map.insert("progress_chapter".into(), Value::Null);
    }
    if t.score > 0. {
        map.insert("rating".into(), json!((t.score.round() as i64).clamp(0, 100)));
    } else if opts.score_dirty {
        map.insert("rating".into(), Value::Null);
    } else if let Some(r) = existing.and_then(|e| e.get("rating")).filter(|v| !v.is_null()) {
        map.insert("rating".into(), r.clone());
    }
    if t.started > 0 {
        map.insert("start_date".into(), json!(crate::time::ymd_utc(t.started)));
    } else if opts.started_dirty {
        map.insert("start_date".into(), Value::Null);
    } else if let Some(d) = existing.and_then(|e| e.get("start_date")).filter(|v| !v.is_null()) {
        map.insert("start_date".into(), d.clone());
    }
    if t.finished > 0 {
        map.insert("finish_date".into(), json!(crate::time::ymd_utc(t.finished)));
    } else if opts.finished_dirty {
        map.insert("finish_date".into(), Value::Null);
    } else if let Some(d) = existing.and_then(|e| e.get("finish_date")).filter(|v| !v.is_null()) {
        map.insert("finish_date".into(), d.clone());
    }
    if let Some(ex) = extra {
        if let Some(rr) = ex.rereads {
            map.insert("number_of_rereads".into(), json!(rr.max(0)));
        } else if let Some(v) = existing.and_then(|e| e.get("number_of_rereads")).filter(|v| !v.is_null()) {
            map.insert("number_of_rereads".into(), v.clone());
        }
        if let Some(note) = &ex.notes {
            map.insert("note".into(), if note.is_empty() { Value::Null } else { json!(note) });
        } else if let Some(v) = existing.and_then(|e| e.get("note")).filter(|v| !v.is_null()) {
            map.insert("note".into(), v.clone());
        }
    } else if let Some(e) = existing {
        for key in ["number_of_rereads", "note", "progress_volume", "priority", "read_link"] {
            if let Some(v) = e.get(key).filter(|v| !v.is_null()) {
                map.insert(key.into(), v.clone());
            }
        }
    }
    if extra.is_some()
        && let Some(e) = existing
    {
        for key in ["progress_volume", "priority", "read_link"] {
            if let Some(v) = e.get(key).filter(|v| !v.is_null()) {
                map.insert(key.into(), v.clone());
            }
        }
    }
    Value::Object(map)
}

#[cfg(test)]
pub(super) fn mb_body(t: &Track, include_nulls: bool) -> Value {
    let opts = if include_nulls {
        PushOpts { score_dirty: true, private_dirty: true, started_dirty: true, finished_dirty: true }
    } else {
        PushOpts::default()
    };
    let dummy_existing = include_nulls.then(|| json!({}));
    mb_build_push_body(dummy_existing.as_ref(), t, opts, None)
}

pub(super) fn mb_add(login: &Login, t: &Track) -> Result<(), TrackErr> {
    if login.access.trim().is_empty() {
        return Err(TrackErr::unauthorized("MangaBaka signed you out. Sign in again in Settings."));
    }
    let url = format!("{MANGABAKA_API}/my/library/{}", t.media_id);
    http::call_ua(login, "POST", &url, Some(mb_build_push_body(None, t, PushOpts::default(), None))).map(|_| ())
}

pub(super) fn mb_push_with_extra(login: &Login, t: &mut Track, opts: PushOpts, extra: Option<&TrackExtraPatch>) -> Result<(), TrackErr> {
    if login.access.trim().is_empty() {
        return Err(TrackErr::unauthorized("MangaBaka signed you out. Sign in again in Settings."));
    }
    let existing = mb_get_raw(login, t.media_id)?;
    let url = format!("{MANGABAKA_API}/my/library/{}", t.media_id);
    let body = if let Some(ex) = extra
        && let Some(cur) = existing.as_ref().and_then(Value::as_object)
    {
        // Copy only known writable MangaBaka fields so edits never send read-only keys or clobber concurrent progress.
        let mut map = serde_json::Map::new();
        for key in ["state", "is_private", "progress_chapter", "rating", "start_date", "finish_date", "number_of_rereads", "note", "progress_volume", "priority", "read_link"] {
            if let Some(v) = cur.get(key) {
                map.insert(key.into(), v.clone());
            }
        }
        if let Some(rr) = ex.rereads {
            map.insert("number_of_rereads".into(), json!(rr.max(0)));
        }
        if let Some(note) = &ex.notes {
            map.insert("note".into(), if note.is_empty() { Value::Null } else { json!(note) });
        }
        Value::Object(map)
    } else {
        mb_build_push_body(existing.as_ref(), t, opts, extra)
    };
    match existing {
        None => http::call_ua(login, "POST", &url, Some(body)).map(|_| ()),
        Some(_) => match http::call_ua(login, "PUT", &url, Some(body.clone())) {
            Err(e) if e.kind == TrackErrKind::NotFound => http::call_ua(login, "POST", &url, Some(body)).map(|_| ()),
            other => other.map(|_| ()),
        },
    }
}

