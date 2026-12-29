//! Bangumi API v0 manga-subject filtering, search, entry fetch, and partial push.

use super::*;

pub(super) const BANGUMI_API: &str = "https://api.bgm.tv";

// Bangumi (v0 REST API)

pub(super) fn bgm_is_manga_subject(m: &Value) -> bool {
    let is_book = m["type"].as_i64().is_none_or(|t| t == 1);
    let plat_ok = m["platform"].as_str().is_none_or(|p| p.is_empty() || p == "漫画");
    is_book && plat_ok
}

pub(super) fn bgm_found(m: &Value) -> Found {
    let id = m["id"].as_i64().unwrap_or(0);
    let title = m["name_cn"].as_str().map(str::trim).filter(|s| !s.is_empty()).or_else(|| m["name"].as_str()).unwrap_or_default().to_string();
    Found {
        id,
        title,
        kind: m["platform"].as_str().filter(|s| !s.is_empty()).unwrap_or("manga").to_string(),
        year: m["date"].as_str().unwrap_or_default().chars().take(4).collect(),
        chapters: m["eps"].as_i64().unwrap_or(0),
        url: format!("https://bangumi.tv/subject/{id}"),
        cover: m["images"]["common"].as_str().unwrap_or_default().to_string(),
    }
}

pub(super) fn bgm_search_page(login: &Login, query: &str, page: u32) -> Result<SearchPage, TrackErr> {
    if let Some(raw_id) = parse_id_query(query) {
        let Ok(id) = raw_id.parse::<i64>() else {
            return Ok(SearchPage { items: vec![], has_next: false, next_cursor: None });
        };
        return match http::call_ua(login, "GET", &format!("{BANGUMI_API}/v0/subjects/{id}"), None) {
            Err(e) if e.kind == TrackErrKind::NotFound => Ok(SearchPage { items: vec![], has_next: false, next_cursor: None }),
            Err(e) => Err(e),
            Ok(v) if bgm_is_manga_subject(&v) => Ok(SearchPage { items: vec![bgm_found(&v)], has_next: false, next_cursor: None }),
            Ok(_) => Ok(SearchPage { items: vec![], has_next: false, next_cursor: None }),
        };
    }
    let offset = (page - 1) * 20;
    let v = http::call_ua(
        login,
        "POST",
        &format!("{BANGUMI_API}/v0/search/subjects?limit=20&offset={offset}"),
        Some(json!({ "keyword": query, "sort": "match", "filter": { "type": [1] } })),
    )?;
    let raw_len = v["data"].as_array().map_or(0, Vec::len);
    let items: Vec<Found> = v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| bgm_is_manga_subject(m))
        .map(bgm_found)
        .collect();
    let has_next = v["total"]
        .as_u64()
        .map_or_else(|| raw_len >= 20, |total| (offset as u64) + (raw_len as u64) < total && raw_len > 0);
    Ok(SearchPage { items, has_next, next_cursor: None })
}

pub(super) fn bgm_entry_extra(login: &Login, t: &mut Track) -> Result<Option<TrackExtra>, TrackErr> {
    let user = encode(&login.user);
    let v = match http::call_ua(login, "GET", &format!("{BANGUMI_API}/v0/users/{user}/collections/{}", t.media_id), None) {
        Err(e) if e.kind == TrackErrKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
        Ok(v) => v,
    };
    let status = v["type"].as_i64().unwrap_or(1);
    t.status = if (1..=5).contains(&status) { status } else { 1 };
    t.last_read = v["ep_status"].as_f64().unwrap_or(0.) as f32;
    t.score = v["rate"].as_f64().unwrap_or(0.) as f32;
    t.private = v["private"].as_bool().unwrap_or(false);
    if let Some(eps) = v["subject"]["eps"].as_i64().filter(|&n| n > 0) {
        t.total = eps;
    }
    Ok(Some(TrackExtra {
        rereads: None,
        notes: v["comment"].as_str().map(str::to_string),
    }))
}

pub(super) fn bgm_build_push_body(t: &Track, opts: PushOpts, comment: Option<&str>) -> Value {
    let status = if (1..=5).contains(&t.status) { t.status } else { 3 };
    let mut map = serde_json::Map::new();
    map.insert("type".into(), json!(status));
    map.insert("ep_status".into(), json!(t.last_read as i64));
    if t.score > 0. || opts.score_dirty {
        map.insert("rate".into(), json!((t.score.round() as i64).clamp(0, 10)));
    }
    if opts.private_dirty || t.private {
        map.insert("private".into(), json!(t.private));
    }
    if let Some(c) = comment {
        map.insert("comment".into(), json!(c));
    }
    Value::Object(map)
}

pub(super) fn bgm_push_with_opts(login: &Login, t: &mut Track, opts: PushOpts, comment: Option<&str>) -> Result<(), TrackErr> {
    let body = bgm_build_push_body(t, opts, comment);
    http::call_ua(login, "POST", &format!("{BANGUMI_API}/v0/users/-/collections/{}", t.media_id), Some(body)).map(|_| ())
}

