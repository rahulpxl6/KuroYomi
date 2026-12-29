//! Shikimori GraphQL/REST API v2 search, slug/URL parsing, entry fetch, and push.

use super::*;

const SHIKIMORI_BASE: &str = "https://shikimori.io";
pub(super) const SHIKIMORI_API: &str = "https://shikimori.io/api";

// Shikimori (GraphQL search/read + REST v2 user_rates write)

pub(super) fn shiki_parse_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim().split('#').next().unwrap_or("").split('?').next().unwrap_or("");
    let last_seg = trimmed.rsplit('/').find(|s| !s.is_empty()).unwrap_or(trimmed);
    let after_prefix = last_seg.trim_start_matches(|c: char| !c.is_ascii_digit());
    let digits: String = after_prefix.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() || digits.parse::<i64>().ok().is_none_or(|n| n <= 0) {
        return None;
    }
    Some(digits)
}

fn shiki_status_from(s: &str) -> i64 {
    match s {
        "watching" | "reading" => READING,
        "completed" => COMPLETED,
        "on_hold" => ON_HOLD,
        "dropped" => DROPPED,
        "rewatching" | "rereading" => 6,
        _ => 5,
    }
}

fn shiki_status_to(s: i64) -> &'static str {
    match s {
        COMPLETED => "completed",
        ON_HOLD => "on_hold",
        DROPPED => "dropped",
        5 => "planned",
        6 => "rewatching",
        _ => "watching",
    }
}

pub(super) fn shiki_found(m: &Value) -> Found {
    let id = m["id"].as_str().and_then(|s| s.parse().ok()).or_else(|| m["id"].as_i64()).unwrap_or(0);
    let raw_url = m["url"].as_str().unwrap_or_default().trim();
    let url = if raw_url.is_empty() {
        format!("{SHIKIMORI_BASE}/mangas/{id}")
    } else if raw_url.starts_with("//") {
        format!("https:{raw_url}")
    } else if raw_url.starts_with('/') {
        format!("{SHIKIMORI_BASE}{raw_url}")
    } else {
        raw_url.to_string()
    };
    Found {
        id,
        title: m["name"].as_str().unwrap_or_default().to_string(),
        kind: m["kind"].as_str().unwrap_or_default().replace('_', " "),
        year: m["airedOn"]["date"].as_str().unwrap_or_default().chars().take(4).collect(),
        chapters: m["chapters"].as_i64().unwrap_or(0),
        url,
        cover: m["poster"]["mainUrl"].as_str().unwrap_or_default().to_string(),
    }
}

pub(super) fn shiki_search_page(login: &Login, query: &str, page: u32) -> Result<SearchPage, TrackErr> {
    let v = if let Some(raw_id) = parse_id_query(query) {
        let Some(id) = shiki_parse_id(raw_id) else {
            return Ok(SearchPage { items: vec![], has_next: false, next_cursor: None });
        };
        let v = http::graphql_ua(
            &format!("{SHIKIMORI_API}/graphql"),
            login,
            "query ($ids: String!) { mangas(ids: $ids, limit: 1, kind: \"!light_novel,!novel\") { id name chapters kind poster { mainUrl } url airedOn { date } } }",
            json!({ "ids": id }),
        )?;
        let items = v["mangas"].as_array().into_iter().flatten().map(shiki_found).collect();
        return Ok(SearchPage { items, has_next: false, next_cursor: None });
    } else {
        http::graphql_ua(
            &format!("{SHIKIMORI_API}/graphql"),
            login,
            "query ($q: String!, $page: Int!) { mangas(search: $q, page: $page, limit: 20, kind: \"!light_novel,!novel\") { id name chapters kind poster { mainUrl } url airedOn { date } } }",
            json!({ "q": query, "page": page }),
        )?
    };
    let items: Vec<Found> = v["mangas"].as_array().into_iter().flatten().map(shiki_found).collect();
    let has_next = items.len() >= 20;
    Ok(SearchPage { items, has_next, next_cursor: None })
}

pub(super) fn shiki_apply_entry(m: &Value, t: &mut Track) -> Option<TrackExtra> {
    if let Some(ch) = m["chapters"].as_i64().filter(|&n| n > 0) {
        t.total = ch;
    }
    let r = &m["userRate"];
    r.is_object().then(|| {
        t.library_id = r["id"].as_str().and_then(|s| s.parse().ok()).or_else(|| r["id"].as_i64()).unwrap_or(0);
        t.status = shiki_status_from(r["status"].as_str().unwrap_or(""));
        t.last_read = r["chapters"].as_f64().unwrap_or(0.) as f32;
        t.score = r["score"].as_f64().unwrap_or(0.) as f32;
        if t.started == 0 {
            t.started = parse_iso_date_ms(&r["createdAt"]);
        }
        if t.status == COMPLETED && t.finished == 0 {
            t.finished = parse_iso_date_ms(&r["updatedAt"]);
        }
        TrackExtra {
            rereads: r["rewatches"].as_i64(),
            notes: r["text"].as_str().map(str::to_string),
        }
    })
}

pub(super) fn shiki_entry_extra(login: &Login, t: &mut Track) -> Result<Option<TrackExtra>, TrackErr> {
    let v = http::graphql_ua(
        &format!("{SHIKIMORI_API}/graphql"),
        login,
        "query ($id: String!) { mangas(ids: $id, limit: 1) { id chapters url userRate { id chapters status score rewatches text createdAt updatedAt } } }",
        json!({ "id": t.media_id.to_string() }),
    )?;
    let Some(m) = v["mangas"].as_array().and_then(|a| a.first()) else { return Ok(None) };
    Ok(shiki_apply_entry(m, t))
}

pub(super) fn shiki_push_with_extra(login: &Login, t: &mut Track, extra: Option<&TrackExtraPatch>) -> Result<(), TrackErr> {
    let build_rate = |include_target: bool| {
        let mut ur = serde_json::Map::new();
        if include_target {
            if login.user_id != 0 {
                ur.insert("user_id".into(), json!(login.user_id.to_string()));
            }
            ur.insert("target_id".into(), json!(t.media_id));
            ur.insert("target_type".into(), json!("Manga"));
        }
        ur.insert("chapters".into(), json!(t.last_read as i64));
        ur.insert("score".into(), json!((t.score.round() as i64).clamp(0, 10)));
        ur.insert("status".into(), json!(shiki_status_to(t.status)));
        if let Some(ex) = extra {
            if let Some(rr) = ex.rereads {
                ur.insert("rewatches".into(), json!(rr.max(0)));
            }
            if let Some(note) = &ex.notes {
                ur.insert("text".into(), json!(note));
            }
        }
        json!({ "user_rate": Value::Object(ur) })
    };
    if t.library_id != 0 {
        match http::call_ua(login, "PUT", &format!("{SHIKIMORI_API}/v2/user_rates/{}", t.library_id), Some(build_rate(false))) {
            Ok(_) => return Ok(()),
            Err(e) if e.kind == TrackErrKind::NotFound => {
                t.library_id = 0;
            }
            Err(e) => return Err(e),
        }
    }
    let v = http::call_ua(login, "POST", &format!("{SHIKIMORI_API}/v2/user_rates"), Some(build_rate(true)))?;
    t.library_id = v["id"].as_str().and_then(|s| s.parse().ok()).or_else(|| v["id"].as_i64()).unwrap_or(t.library_id);
    Ok(())
}

