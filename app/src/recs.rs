//! Recommendations fetched from AniList's public GraphQL API and cached in cache.db for 7 days.

use crate::cache_db;
use crate::store::now_ms;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const ENDPOINT: &str = "https://graphql.anilist.co";
const CACHE_TTL_MS: i64 = 7 * 24 * 60 * 60 * 1000;

const QUERY: &str = "query ($search: String) {
  Media(search: $search, type: MANGA) {
    title { romaji english }
    recommendations(sort: RATING_DESC, perPage: 12) {
      nodes {
        rating
        mediaRecommendation {
          title { english romaji userPreferred }
          coverImage { large medium }
          siteUrl
          status
          format
          averageScore
        }
      }
    }
  }
}";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rec {
    pub title: String,
    pub cover_url: String,
    pub site_url: String,
    pub status: String,
    pub format: String,
    pub score: Option<u32>,
    pub rating: i64,
}

fn title_key(title: &str) -> String {
    crate::text_norm::title_key(title)
}

pub fn parse_response(text: &str) -> Result<Vec<Rec>, String> {
    let val: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if let Some(errs) = val["errors"].as_array().filter(|a| !a.is_empty()) {
        let msg = errs
            .first()
            .and_then(|e| e["message"].as_str())
            .unwrap_or("AniList returned an error");
        return Err(format!("Recommendations unavailable: {msg}"));
    }
    let Some(nodes) = val["data"]["Media"]["recommendations"]["nodes"].as_array() else {
        return Ok(vec![]);
    };
    let mut out = Vec::new();
    for node in nodes {
        if out.len() >= 12 {
            break;
        }
        let m = &node["mediaRecommendation"];
        if m.is_null() {
            continue;
        }
        let title = m["title"]["english"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| m["title"]["userPreferred"].as_str())
            .or_else(|| m["title"]["romaji"].as_str())
            .unwrap_or_default()
            .to_string();
        if title.is_empty() {
            continue;
        }
        let cover_url = m["coverImage"]["large"]
            .as_str()
            .or_else(|| m["coverImage"]["medium"].as_str())
            .filter(|s| s.starts_with("https://"))
            .unwrap_or_default()
            .to_string();
        let site_url = m["siteUrl"]
            .as_str()
            .filter(|s| s.starts_with("https://"))
            .unwrap_or_default()
            .to_string();
        out.push(Rec {
            title,
            cover_url,
            site_url,
            status: m["status"].as_str().unwrap_or_default().to_string(),
            format: m["format"].as_str().unwrap_or_default().to_string(),
            score: m["averageScore"].as_u64().map(|n| n as u32),
            rating: node["rating"].as_i64().unwrap_or(0),
        });
    }
    Ok(out)
}

fn load_cached(key: &str) -> Option<Vec<Rec>> {
    let now = now_ms();
    let (raw, fetched_at): (String, i64) = cache_db::with(|conn| {
        conn.query_row(
            "SELECT json, fetched_at FROM anilist_recs WHERE title_key = ?1",
            [key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    })?;
    if now - fetched_at > CACHE_TTL_MS {
        return None;
    }
    serde_json::from_str(&raw).ok()
}

fn save_cached(key: &str, recs: &[Rec]) {
    if let Ok(raw) = serde_json::to_string(recs) {
        let now = now_ms();
        let _ = cache_db::with(|conn| {
            conn.execute(
                "INSERT INTO anilist_recs(title_key, json, fetched_at) VALUES(?1, ?2, ?3)
                 ON CONFLICT(title_key) DO UPDATE SET json = excluded.json, fetched_at = excluded.fetched_at",
                rusqlite::params![key, raw, now],
            )
        });
    }
}

/// Checks whether AniList recommendations may be fetched/cached for this series.
pub fn check_privacy(incognito: bool, hidden: bool) -> Result<(), String> {
    if incognito {
        return Err("Recommendations are paused in Incognito mode.".into());
    }
    if hidden {
        return Err("Recommendations are disabled for hidden series.".into());
    }
    Ok(())
}

/// Fetches AniList recommendations off the main thread, using a 7-day cache when available.
/// Refuses both cache lookup/write and network access in Incognito or for hidden series.
pub fn fetch_checked(title: &str, incognito: bool, hidden: bool) -> Result<Vec<Rec>, String> {
    check_privacy(incognito, hidden)?;
    let key = title_key(title);
    if key.is_empty() {
        return Ok(vec![]);
    }
    if let Some(cached) = load_cached(&key) {
        return Ok(cached);
    }
    let agent = crate::net::agent(crate::net::Profile::HttpsStrict);
    let body = json!({
        "query": QUERY,
        "variables": { "search": title.trim() }
    })
    .to_string();
    let res = crate::net::execute_with_retry(2, false, true, || {
        agent
            .post(ENDPOINT)
            .config()
            .http_status_as_error(false)
            .timeout_global(Some(std::time::Duration::from_secs(12)))
            .build()
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .send(&body)
    })
    .map_err(|e| format!("Recommendations unavailable: {}", crate::net::redact_log(&e.to_string())))?;
    let status = res.status().as_u16();
    if status != 200 {
        return Err(format!("Recommendations unavailable (HTTP {status})."));
    }
    let text = crate::net::read_string_capped(res, 4 * 1024 * 1024)?;
    let recs = parse_response(&text)?;
    if !recs.is_empty() {
        save_cached(&key, &recs);
    }
    Ok(recs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_anilist_recommendations_payload() {
        let sample = r#"{
            "data": {
                "Media": {
                    "recommendations": {
                        "nodes": [
                            {
                                "rating": 42,
                                "mediaRecommendation": {
                                    "title": { "english": "Look Back", "romaji": "Look Back" },
                                    "coverImage": { "large": "https://img/a.jpg" },
                                    "siteUrl": "https://anilist.co/manga/1",
                                    "status": "FINISHED",
                                    "format": "ONE_SHOT",
                                    "averageScore": 86
                                }
                            },
                            {
                                "rating": 10,
                                "mediaRecommendation": null
                            }
                        ]
                    }
                }
            }
        }"#;
        let recs = parse_response(sample).unwrap();
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].title, "Look Back");
        assert_eq!(recs[0].score, Some(86));
        assert_eq!(recs[0].rating, 42);
    }

    #[test]
    fn parse_response_rejects_graphql_errors_and_caps_at_12() {
        assert!(parse_response(r#"{"errors":[{"message":"Too Many Requests"}]}"#).is_err());
        let nodes: Vec<Value> = (0..15)
            .map(|i| {
                json!({
                    "rating": i,
                    "mediaRecommendation": {
                        "title": { "english": format!("Rec {i}") },
                        "coverImage": {},
                        "siteUrl": "",
                        "status": "FINISHED",
                        "format": "MANGA",
                        "averageScore": 80
                    }
                })
            })
            .collect();
        let payload = json!({ "data": { "Media": { "recommendations": { "nodes": nodes } } } }).to_string();
        assert_eq!(parse_response(&payload).unwrap().len(), 12);
        let http_payload = json!({
            "data": {
                "Media": {
                    "recommendations": {
                        "nodes": [{
                            "rating": 5,
                            "mediaRecommendation": {
                                "title": { "english": "Insecure" },
                                "coverImage": { "large": "http://img.example/a.jpg" },
                                "siteUrl": "http://anilist.co/manga/1"
                            }
                        }]
                    }
                }
            }
        }).to_string();
        let insecure = parse_response(&http_payload).unwrap();
        assert!(insecure[0].cover_url.is_empty());
        assert!(insecure[0].site_url.is_empty());
    }

    #[test]
    fn fetch_checked_blocks_incognito_and_hidden_series() {
        assert!(fetch_checked("Solo Leveling", true, false).is_err());
        assert!(fetch_checked("Solo Leveling", false, true).is_err());
        assert!(check_privacy(false, false).is_ok());
    }

    #[test]
    fn title_key_folds_unicode_scripts() {
        assert_eq!(title_key("Café"), title_key("Cafe\u{0301}"));
        assert_eq!(title_key("ナルト"), title_key("ﾅﾙﾄ"));
        assert_eq!(title_key("한글"), title_key("\u{1112}\u{1161}\u{11AB}\u{1100}\u{1173}\u{11AF}"));
        assert_eq!(title_key("الفارس الأسود"), title_key("الفَارِسُ الاسود"));
    }
}
