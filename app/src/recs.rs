//! Recommendations fetched from AniList's public GraphQL API and cached in cache.db for 7 days.

use crate::cache_db;
use crate::store::now_ms;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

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
    title.trim().to_ascii_lowercase()
}

pub fn parse_response(text: &str) -> Result<Vec<Rec>, String> {
    let val: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let Some(nodes) = val["data"]["Media"]["recommendations"]["nodes"].as_array() else {
        return Ok(vec![]);
    };
    let mut out = Vec::new();
    for node in nodes {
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
            .unwrap_or_default()
            .to_string();
        out.push(Rec {
            title,
            cover_url,
            site_url: m["siteUrl"].as_str().unwrap_or_default().to_string(),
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
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(12)))
            .build(),
    );
    let body = json!({
        "query": QUERY,
        "variables": { "search": title.trim() }
    })
    .to_string();
    let ua = crate::custom_user_agent().unwrap_or_else(|| "nanoyomi-plus".into());
    let mut res = agent
        .post(ENDPOINT)
        .header("User-Agent", ua)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .send(body)
        .map_err(|e| format!("Recommendations unavailable: {e}"))?;
    let text = res.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let recs = parse_response(&text)?;
    save_cached(&key, &recs);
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
    fn fetch_checked_blocks_incognito_and_hidden_series() {
        assert!(fetch_checked("Solo Leveling", true, false).is_err());
        assert!(fetch_checked("Solo Leveling", false, true).is_err());
        assert!(check_privacy(false, false).is_ok());
    }
}
