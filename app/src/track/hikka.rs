//! Hikka API search, slug/URL helpers, entry fetch, and metadata-preserving push.

use super::*;

pub(super) const HIKKA_API: &str = "https://api.hikka.io";
const HIKKA_SITE: &str = "https://hikka.io";

pub(super) fn hikka_slug_id(slug: &str) -> i64 {
    let digest = Sha256::digest(slug.as_bytes());
    let mut b = [0u8; 8];
    b.copy_from_slice(&digest[..8]);
    i64::from_be_bytes(b) & i64::MAX
}

pub(super) fn hikka_slug_from_url(url: &str) -> Option<&str> {
    url.split('/').nth(4).filter(|s| !s.is_empty())
}

// Search, link and update


// Hikka (REST API)

fn hikka_status_from(s: &str) -> i64 {
    match s {
        "reading" => 0,
        "completed" => 1,
        "on_hold" => 2,
        "dropped" => 3,
        _ => 4,
    }
}

fn hikka_status_to(s: i64) -> &'static str {
    match s {
        1 => "completed",
        2 => "on_hold",
        3 => "dropped",
        4 => "planned",
        _ => "reading",
    }
}

fn hikka_found(m: &Value) -> Found {
    let slug = m["slug"].as_str().unwrap_or_default();
    let title = m["title_en"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| m["title_original"].as_str().filter(|s| !s.is_empty()))
        .or_else(|| m["title_ua"].as_str())
        .unwrap_or_default()
        .to_string();
    Found {
        id: hikka_slug_id(slug),
        title,
        kind: m["media_type"].as_str().unwrap_or_default().replace('_', " "),
        year: m["year"].as_i64().map(|y| y.to_string()).unwrap_or_default(),
        chapters: m["chapters"].as_i64().unwrap_or(0),
        url: format!("{HIKKA_SITE}/manga/{slug}"),
        cover: m["image"].as_str().unwrap_or_default().to_string(),
    }
}

pub(super) fn hikka_search_page(login: &Login, query: &str, page: u32) -> Result<SearchPage, TrackErr> {
    if let Some(slug) = parse_id_query(query) {
        return match http::call_ua(login, "GET", &format!("{HIKKA_API}/manga/{}", encode(slug)), None) {
            Err(e) if e.kind == TrackErrKind::NotFound => Ok(SearchPage { items: vec![], has_next: false, next_cursor: None }),
            Err(e) => Err(e),
            Ok(v) => Ok(SearchPage { items: vec![hikka_found(&v)], has_next: false, next_cursor: None }),
        };
    }
    let body = json!({
        "media_type": [],
        "status": [],
        "only_translated": false,
        "magazines": [],
        "genres": [],
        "score": [0, 10],
        "query": query,
        "sort": ["score:desc", "scored_by:desc"],
    });
    let v = http::call_ua(login, "POST", &format!("{HIKKA_API}/manga?page={page}&size=30"), Some(body))?;
    let items: Vec<Found> = v["list"].as_array().into_iter().flatten().map(hikka_found).collect();
    let has_next = v["pagination"]["page"]
        .as_u64()
        .zip(v["pagination"]["pages"].as_u64())
        .map_or_else(|| items.len() >= 30, |(cur, pages)| cur < pages);
    Ok(SearchPage { items, has_next, next_cursor: None })
}

fn hikka_get_raw(login: &Login, slug: &str) -> Result<Option<Value>, TrackErr> {
    match http::call_ua(login, "GET", &format!("{HIKKA_API}/read/manga/{}", encode(slug)), None) {
        Err(e) if e.kind == TrackErrKind::NotFound => Ok(None),
        Err(e) => Err(e),
        Ok(v) => Ok(Some(v)),
    }
}

pub(super) fn hikka_apply_entry(v: &Value, t: &mut Track) {
    t.status = hikka_status_from(v["status"].as_str().unwrap_or(""));
    t.last_read = v["chapters"].as_f64().unwrap_or(0.) as f32;
    t.score = v["score"].as_f64().unwrap_or(0.) as f32;
    t.started = v["start_date"].as_i64().unwrap_or(0).saturating_mul(1000);
    t.finished = v["end_date"].as_i64().unwrap_or(0).saturating_mul(1000);
    if let Some(priv_flag) = v["private"].as_bool() {
        t.private = priv_flag;
    }
}

pub(super) fn hikka_build_push_body(existing: Option<&Value>, t: &Track, opts: PushOpts) -> Value {
    let note = existing.and_then(|e| e["note"].as_str()).unwrap_or("");
    let volumes = existing.and_then(|e| e["volumes"].as_i64()).unwrap_or(0);
    let rereads = existing.and_then(|e| e["rereads"].as_i64()).unwrap_or_else(|| i64::from(t.status == 5));
    let mut body = json!({
        "note": note,
        "chapters": t.last_read as i64,
        "volumes": volumes,
        "rereads": rereads,
        "score": (t.score.round() as i64).clamp(0, 10),
        "status": hikka_status_to(t.status),
        "start_date": (t.started > 0).then_some(t.started / 1000),
        "end_date": (t.finished > 0).then_some(t.finished / 1000),
    });
    if opts.private_dirty {
        body["private"] = json!(t.private);
    } else if let Some(priv_val) = existing.and_then(|e| e.get("private")).filter(|v| !v.is_null()) {
        body["private"] = priv_val.clone();
    } else if existing.is_none() && t.private {
        body["private"] = json!(true);
    }
    body
}

pub(super) fn hikka_entry_extra(login: &Login, t: &mut Track) -> Result<Option<TrackExtra>, TrackErr> {
    let Some(slug) = hikka_slug_from_url(&t.url) else { return Ok(None) };
    let Some(v) = hikka_get_raw(login, slug)? else { return Ok(None) };
    hikka_apply_entry(&v, t);
    Ok(Some(TrackExtra {
        rereads: v["rereads"].as_i64(),
        notes: v["note"].as_str().map(str::to_string),
    }))
}

pub(super) fn hikka_push_with_extra(login: &Login, t: &mut Track, opts: PushOpts, extra: Option<&TrackExtraPatch>) -> Result<(), TrackErr> {
    let slug = hikka_slug_from_url(&t.url).ok_or_else(|| TrackErr::permanent("Missing Hikka series URL"))?;
    // Fetch current remote state so push never wipes note, volumes, rereads, or private flag.
    let existing = hikka_get_raw(login, slug)?;
    let body = if let Some(ex) = extra
        && let Some(cur) = existing.as_ref().and_then(Value::as_object)
    {
        // Copy only known writable Hikka fields so edits never send read-only keys or clobber concurrent progress.
        let mut map = serde_json::Map::new();
        for key in ["note", "chapters", "volumes", "rereads", "score", "status", "start_date", "end_date", "private"] {
            if let Some(v) = cur.get(key) {
                map.insert(key.into(), v.clone());
            }
        }
        if let Some(rr) = ex.rereads {
            map.insert("rereads".into(), json!(rr.max(0)));
        }
        if let Some(note) = &ex.notes {
            map.insert("note".into(), json!(note));
        }
        Value::Object(map)
    } else {
        hikka_build_push_body(existing.as_ref(), t, opts)
    };
    http::call_ua(login, "PUT", &format!("{HIKKA_API}/read/manga/{}", encode(slug)), Some(body)).map(|_| ())
}

