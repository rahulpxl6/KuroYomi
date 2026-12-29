//! AniList GraphQL endpoint, client ID, and status mapping.

use super::*;

pub(super) const ANILIST_CLIENT: &str = "57476";
// Public Native App on MangaBaka (PKCE S256, redirect URI: http://127.0.0.1:47621/mangabaka).
pub(super) const ANILIST_GRAPHQL: &str = "https://graphql.anilist.co";

pub(super) fn anilist_status_from(s: &str) -> i64 {
    match s {
        "CURRENT" => READING,
        "COMPLETED" => COMPLETED,
        "PAUSED" => ON_HOLD,
        "DROPPED" => DROPPED,
        "REPEATING" => 6,
        _ => 5,
    }
}

pub(super) fn anilist_status_to(s: i64) -> &'static str {
    match s {
        COMPLETED => "COMPLETED",
        ON_HOLD => "PAUSED",
        DROPPED => "DROPPED",
        5 => "PLANNING",
        6 => "REPEATING",
        _ => "CURRENT",
    }
}

