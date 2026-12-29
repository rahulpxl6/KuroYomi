//! Kitsu GraphQL/OAuth constants, search, entry fetch, and progress push.

use super::*;

pub(super) const KITSU_CLIENT: &str = "dd031b32d2f56c990b1425efe6c42ad847e7fe3ab46bf1299f05ecd856bdb7dd";
pub(super) const KITSU_SECRET: &str = "54d7307928f63414defd96399fc31ba847961ceaecef3a5fd93144e960c0e151";
pub(super) const KITSU_TOKEN: &str = "https://kitsu.app/api/oauth/token";
pub(super) const KITSU_GRAPHQL: &str = "https://kitsu.app/api/graphql";

// Kitsu

const KITSU_STATUSES: [(i64, &str); 5] = [(READING, "CURRENT"), (5, "PLANNED"), (COMPLETED, "COMPLETED"), (ON_HOLD, "ON_HOLD"), (DROPPED, "DROPPED")];

pub(super) fn kitsu_search_page(login: &Login, query: &str, cursor: Option<&str>) -> Result<SearchPage, TrackErr> {
    let map_node = |m: &Value| Found {
        id: m["id"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0),
        title: m["titles"]["preferred"].as_str().unwrap_or_default().to_string(),
        kind: m["subtype"].as_str().unwrap_or_default().to_lowercase(),
        year: m["startDate"].as_str().unwrap_or_default().chars().take(4).collect(),
        chapters: m["chapterCount"].as_i64().unwrap_or(0),
        url: format!("https://kitsu.app/manga/{}", m["slug"].as_str().unwrap_or_default()),
        cover: m["posterImage"]["views"][0]["url"].as_str().or(m["posterImage"]["original"]["url"].as_str()).unwrap_or_default().to_string(),
    };
    if let Some(raw_id) = parse_id_query(query) {
        let v = if raw_id.chars().all(|c| c.is_ascii_digit()) {
            http::graphql(
                KITSU_GRAPHQL,
                login,
                "query ($id: ID!) { findMangaById(id: $id) { id titles { preferred } chapterCount subtype startDate slug posterImage { views(names: \"small\") { url } original { url } } } }",
                json!({ "id": raw_id }),
            )?
        } else {
            http::graphql(
                KITSU_GRAPHQL,
                login,
                "query ($slug: String!) { findMangaBySlug(slug: $slug) { id titles { preferred } chapterCount subtype startDate slug posterImage { views(names: \"small\") { url } original { url } } } }",
                json!({ "slug": raw_id }),
            )?
        };
        let node = if raw_id.chars().all(|c| c.is_ascii_digit()) { &v["findMangaById"] } else { &v["findMangaBySlug"] };
        return Ok(SearchPage {
            items: node.is_object().then(|| map_node(node)).into_iter().collect(),
            has_next: false,
            next_cursor: None,
        });
    }
    let after = cursor.filter(|c| !c.is_empty());
    let v = http::graphql(
        KITSU_GRAPHQL,
        login,
        "query ($q: String!, $after: String) { searchMangaByTitle(title: $q, first: 20, after: $after) { pageInfo { hasNextPage endCursor } nodes { id titles { preferred } chapterCount subtype startDate slug posterImage { views(names: \"small\") { url } original { url } } } } }",
        json!({ "q": query, "after": after }),
    )?;
    let pi = &v["searchMangaByTitle"]["pageInfo"];
    let has_next = pi["hasNextPage"].as_bool().unwrap_or(false);
    let next_cursor = has_next.then(|| pi["endCursor"].as_str().map(str::to_string)).flatten();
    let items = v["searchMangaByTitle"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["subtype"] != "NOVEL")
        .map(map_node)
        .collect();
    Ok(SearchPage { items, has_next, next_cursor })
}

/// Fills `t` from your Kitsu entry, if there is one.
pub(super) fn kitsu_entry_extra(login: &Login, t: &mut Track) -> Result<Option<TrackExtra>, TrackErr> {
    let v = http::graphql(
        KITSU_GRAPHQL,
        login,
        "query ($id: ID!) { findMangaById(id: $id) { chapterCount myLibraryEntry { id private progress rating status startedAt finishedAt reconsumeCount notes } } }",
        json!({ "id": t.media_id.to_string() }),
    )?;
    if let Some(ch) = v["findMangaById"]["chapterCount"].as_i64().filter(|&n| n > 0) {
        t.total = ch;
    }
    let e = &v["findMangaById"]["myLibraryEntry"];
    Ok(e.is_object().then(|| {
        t.library_id = e["id"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0);
        t.status = KITSU_STATUSES.iter().find(|(_, s)| e["status"] == *s).map_or(5, |(n, _)| *n);
        t.last_read = e["progress"].as_f64().unwrap_or(0.) as f32;
        t.score = e["rating"].as_f64().unwrap_or(0.) as f32;
        t.private = e["private"].as_bool().unwrap_or(false);
        t.started = parse_iso_date_ms(&e["startedAt"]);
        t.finished = parse_iso_date_ms(&e["finishedAt"]);
        TrackExtra {
            rereads: e["reconsumeCount"].as_i64(),
            notes: e["notes"].as_str().map(str::to_string),
        }
    }))
}

/// Adds the entry first if Kitsu doesn't have it, since adding takes no dates.
/// Callers receive `t` back via `signed_in_push`/`signed_in_bind` so a newly created `t.library_id`
/// is persisted even if the follow-up `update` fails.
pub(super) fn kitsu_push(login: &Login, t: &mut Track) -> Result<(), TrackErr> {
    let status = KITSU_STATUSES.iter().find(|(n, _)| *n == t.status).map_or("CURRENT", |(_, s)| *s);
    // Kitsu rates 2 to 20, and null clears it.
    let rating = (t.score >= 2.).then(|| t.score.round() as i64);
    let fail = |v: &Value, op: &str| {
        v["libraryEntry"][op]["errors"][0]["message"]
            .as_str()
            .map(|m| Err(TrackErr::permanent(crate::net::redact_log(m))))
    };
    if t.library_id == 0 {
        let v = http::graphql(
            KITSU_GRAPHQL,
            login,
            "mutation ($m: ID!, $s: LibraryEntryStatusEnum!, $p: Int!, $private: Boolean!, $r: Int) { libraryEntry { create(input: { mediaId: $m, mediaType: MANGA, status: $s, progress: $p, private: $private, rating: $r }) { errors { message } libraryEntry { id } } } }",
            json!({ "m": t.media_id.to_string(), "s": status, "p": t.last_read as i64, "private": t.private, "r": rating }),
        )?;
        fail(&v, "create").unwrap_or(Ok(()))?;
        t.library_id = v["libraryEntry"]["create"]["libraryEntry"]["id"]
            .as_str()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| TrackErr::permanent("Kitsu didn't add it"))?;
    }
    let iso = |ms: i64| if ms == 0 { Value::Null } else { json!(format!("{}T00:00:00Z", crate::time::ymd_utc(ms))) };
    let v = http::graphql(
        KITSU_GRAPHQL,
        login,
        "mutation ($id: ID!, $s: LibraryEntryStatusEnum!, $p: Int!, $private: Boolean!, $r: Int, $start: ISO8601DateTime, $end: ISO8601DateTime) { libraryEntry { update(input: { id: $id, status: $s, progress: $p, private: $private, rating: $r, startedAt: $start, finishedAt: $end }) { errors { message } } } }",
        json!({ "id": t.library_id.to_string(), "s": status, "p": t.last_read as i64, "private": t.private, "r": rating, "start": iso(t.started), "end": iso(t.finished) }),
    )?;
    fail(&v, "update").unwrap_or(Ok(()))
}

