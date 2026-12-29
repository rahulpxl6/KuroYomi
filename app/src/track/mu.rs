//! MangaUpdates API v1 search, rating-action guard, entry fetch, and progress push.

use super::*;

pub(super) const MU: &str = "https://api.mangaupdates.com/v1";

// MangaUpdates

pub(super) fn mu_search_page(login: &Login, query: &str, page: u32) -> Result<SearchPage, TrackErr> {
    if let Some(raw_id) = parse_id_query(query) {
        let Ok(id) = raw_id.parse::<i64>() else {
            return Ok(SearchPage { items: vec![], has_next: false, next_cursor: None });
        };
        return match http::call(login, "GET", &format!("{MU}/series/{id}"), None) {
            Err(e) if e.kind == TrackErrKind::NotFound => Ok(SearchPage { items: vec![], has_next: false, next_cursor: None }),
            Err(e) => Err(e),
            Ok(r) => {
                let sid = r["series_id"].as_i64().unwrap_or(0);
                let items = (sid > 0).then(|| Found {
                    id: sid,
                    title: unescape(r["title"].as_str().unwrap_or_default()),
                    kind: r["type"].as_str().unwrap_or_default().to_lowercase(),
                    year: r["year"].as_str().unwrap_or_default().to_string(),
                    chapters: 0,
                    url: r["url"].as_str().unwrap_or_default().to_string(),
                    cover: r["image"]["url"]["thumb"].as_str().unwrap_or_default().to_string(),
                }).into_iter().collect();
                Ok(SearchPage { items, has_next: false, next_cursor: None })
            }
        };
    }
    let v = http::call(
        login,
        "POST",
        &format!("{MU}/series/search"),
        Some(json!({ "search": query, "page": page, "perpage": 25, "filter_types": ["drama cd", "novel"] })),
    )?;
    let items: Vec<Found> = v["results"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| &r["record"])
        .map(|r| Found {
            id: r["series_id"].as_i64().unwrap_or(0),
            title: unescape(r["title"].as_str().unwrap_or_default()),
            kind: r["type"].as_str().unwrap_or_default().to_lowercase(),
            year: r["year"].as_str().unwrap_or_default().to_string(),
            // MangaUpdates has no chapter total, like in Mihon.
            chapters: 0,
            url: r["url"].as_str().unwrap_or_default().to_string(),
            cover: r["image"]["url"]["thumb"].as_str().unwrap_or_default().to_string(),
        })
        .collect();
    let has_next = v["total_hits"]
        .as_u64()
        .map_or_else(|| items.len() >= 25, |total| (page as u64) * 25 < total);
    Ok(SearchPage { items, has_next, next_cursor: None })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum MuRatingOp {
    Put(f64),
    Delete,
}

pub(super) fn mu_rating_action(score: f32, score_dirty: bool) -> Option<MuRatingOp> {
    if !score_dirty {
        return None;
    }
    if score > 0. {
        let rating = ((score as f64) * 10.).round() / 10.;
        Some(MuRatingOp::Put(rating))
    } else {
        Some(MuRatingOp::Delete)
    }
}

pub(super) fn mu_rating_from_result(res: Result<Value, TrackErr>) -> Result<Option<f32>, TrackErr> {
    match res {
        Err(e) if e.kind == TrackErrKind::NotFound => Ok(None),
        Err(e) => Err(e),
        Ok(v) => Ok(v["rating"].as_f64().map(|r| r as f32)),
    }
}

/// Fills `t` from your MangaUpdates lists. A 404 counts as not listed; transport/auth errors bubble up.
pub(super) fn mu_entry(login: &Login, t: &mut Track) -> Result<Option<()>, TrackErr> {
    let v = match http::call(login, "GET", &format!("{MU}/lists/series/{}", t.media_id), None) {
        Err(e) if e.kind == TrackErrKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
        Ok(v) => v,
    };
    t.status = v["list_id"].as_i64().unwrap_or(0);
    t.last_read = v["status"]["chapter"].as_f64().unwrap_or(0.) as f32;
    // Preserve fetch state: only a 404 means "unrated"; GET failures bubble up instead of becoming 0.0.
    let rating: Option<f32> = mu_rating_from_result(http::call(login, "GET", &format!("{MU}/series/{}/rating", t.media_id), None))?;
    t.score = rating.unwrap_or(0.);
    Ok(Some(()))
}

pub(super) fn mu_push_with_opts(login: &Login, t: &mut Track, opts: PushOpts) -> Result<(), TrackErr> {
    let entry = json!([{ "series": { "id": t.media_id }, "list_id": t.status, "status": { "chapter": t.last_read as i64 } }]);
    http::call(login, "POST", &format!("{MU}/lists/series/update"), Some(entry))?;
    let url = format!("{MU}/series/{}/rating", t.media_id);
    match mu_rating_action(t.score, opts.score_dirty) {
        Some(MuRatingOp::Put(rating)) => {
            http::call(login, "PUT", &url, Some(json!({ "rating": rating })))?;
        }
        Some(MuRatingOp::Delete) => match http::call(login, "DELETE", &url, None) {
            Ok(_) => {}
            Err(e) if e.kind == TrackErrKind::NotFound => {}
            Err(e) => return Err(e),
        },
        None => {}
    }
    Ok(())
}

