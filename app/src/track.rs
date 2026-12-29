//! MyAnimeList, AniList, Kitsu, Shikimori, Bangumi, MangaUpdates, Hikka, MangaBaka and Comick tracking,
//! with Mihon's tracker ids, statuses and scores so phones read the entries as their own.

use crate::store::{Track, now_ms};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const MAL: i64 = 1;
pub const ANILIST: i64 = 2;
pub const KITSU: i64 = 3;
pub const SHIKIMORI: i64 = 4;
pub const BANGUMI: i64 = 5;
pub const KOMGA: i64 = 6;
pub const MANGAUPDATES: i64 = 7;
pub const KAVITA: i64 = 8;
pub const SUWAYOMI: i64 = 9;
pub const HIKKA: i64 = 10;
pub const MANGABAKA: i64 = 11;
pub const COMICK: i64 = 12;
pub const TRACKERS: [i64; 9] = [MAL, ANILIST, KITSU, SHIKIMORI, BANGUMI, MANGAUPDATES, HIKKA, MANGABAKA, COMICK];

const SHIKIMORI_BASE: &str = "https://shikimori.io";
const SHIKIMORI_API: &str = "https://shikimori.io/api";
const BANGUMI_API: &str = "https://api.bgm.tv";
const HIKKA_API: &str = "https://api.hikka.io";
const HIKKA_SITE: &str = "https://hikka.io";
const COMICK_API: &str = "https://api.comick.dev/integrations/v1";

const MAL_CLIENT: &str = "ec51dd01e909b73bd7873a2e62e742b4";
const ANILIST_CLIENT: &str = "57476";
// Public Native App on MangaBaka (PKCE S256, redirect URI: http://127.0.0.1:47621/mangabaka).
const MANGABAKA_CLIENT: &str = "ioEOMuVxzvSEXhXrjQLkVQnhXQsZymDd";
const MANGABAKA_OAUTH: &str = "https://mangabaka.org/auth/oauth2";
const MANGABAKA_API: &str = "https://api.mangabaka.org/v1";
const MANGABAKA_SCOPES: &str = "library.read library.write offline_access openid";
const USER_AGENT: &str = concat!("KuroYomi/", env!("CARGO_PKG_VERSION"), " (https://github.com/rahulpxl6/KuroYomi)");
// Kitsu's public app, the same one Mihon signs in with.
const KITSU_CLIENT: &str = "dd031b32d2f56c990b1425efe6c42ad847e7fe3ab46bf1299f05ecd856bdb7dd";
const KITSU_SECRET: &str = "54d7307928f63414defd96399fc31ba847961ceaecef3a5fd93144e960c0e151";
const KITSU_TOKEN: &str = "https://kitsu.app/api/oauth/token";
const KITSU_GRAPHQL: &str = "https://kitsu.app/api/graphql";
const MU: &str = "https://api.mangaupdates.com/v1";
const ANILIST_GRAPHQL: &str = "https://graphql.anilist.co";
/// Where both sites send you after sign-in. Registered with each, so don't change it.
const PORT: u16 = 47621;

/// Statuses MyAnimeList, AniList and Kitsu share, under Mihon's numbers. MangaUpdates numbers its lists differently, see the functions below.
pub const READING: i64 = 1;
pub const COMPLETED: i64 = 2;
pub const ON_HOLD: i64 = 3;
pub const DROPPED: i64 = 4;

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
#[serde(default)]
pub struct Login {
    pub access: String,
    pub refresh: String,
    /// When `access` expires, in epoch ms. 0 means unknown (AniList tokens last a year).
    pub expires: i64,
    pub user: String,
    pub user_id: i64,
    /// Account-level rating preference fetched from the tracker (e.g. AniList's `POINT_100`, Kitsu's `advanced`, MangaBaka's `5`).
    pub score_format: String,
}

/// Structured failure classification for tracker HTTP and GraphQL calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackErrKind {
    Unauthorized,
    RateLimited,
    NotFound,
    Transient,
    Permanent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackErr {
    pub kind: TrackErrKind,
    pub message: String,
    /// Server-provided `Retry-After` wait hint in ms (clamped to 1 hour), if present.
    pub retry_after_ms: Option<u64>,
}

impl TrackErr {
    pub(crate) fn unauthorized(msg: impl Into<String>) -> Self {
        Self { kind: TrackErrKind::Unauthorized, message: msg.into(), retry_after_ms: None }
    }

    pub(crate) fn rate_limited(retry_after_ms: Option<u64>, msg: impl Into<String>) -> Self {
        Self { kind: TrackErrKind::RateLimited, message: msg.into(), retry_after_ms }
    }

    pub(crate) fn not_found(msg: impl Into<String>) -> Self {
        Self { kind: TrackErrKind::NotFound, message: msg.into(), retry_after_ms: None }
    }

    pub(crate) fn transient(msg: impl Into<String>) -> Self {
        Self { kind: TrackErrKind::Transient, message: msg.into(), retry_after_ms: None }
    }

    pub(crate) fn permanent(msg: impl Into<String>) -> Self {
        Self { kind: TrackErrKind::Permanent, message: msg.into(), retry_after_ms: None }
    }

    pub fn should_queue(&self) -> bool {
        matches!(self.kind, TrackErrKind::Transient | TrackErrKind::RateLimited | TrackErrKind::Unauthorized)
    }
}

impl std::fmt::Display for TrackErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<TrackErr> for String {
    fn from(e: TrackErr) -> Self {
        e.message
    }
}

/// Explicit field-dirty flags so partial tracker updates never clear untouched remote fields.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PushOpts {
    pub score_dirty: bool,
    pub private_dirty: bool,
    pub started_dirty: bool,
    pub finished_dirty: bool,
}

impl PushOpts {
    pub const BIT_SCORE: u32 = 1 << 0;
    pub const BIT_PRIVATE: u32 = 1 << 1;
    pub const BIT_STARTED: u32 = 1 << 2;
    pub const BIT_FINISHED: u32 = 1 << 3;

    pub fn to_bits(self) -> u32 {
        (u32::from(self.score_dirty) * Self::BIT_SCORE)
            | (u32::from(self.private_dirty) * Self::BIT_PRIVATE)
            | (u32::from(self.started_dirty) * Self::BIT_STARTED)
            | (u32::from(self.finished_dirty) * Self::BIT_FINISHED)
    }

    pub fn from_bits(bits: u32) -> Self {
        Self {
            score_dirty: bits & Self::BIT_SCORE != 0,
            private_dirty: bits & Self::BIT_PRIVATE != 0,
            started_dirty: bits & Self::BIT_STARTED != 0,
            finished_dirty: bits & Self::BIT_FINISHED != 0,
        }
    }
}

/// Capabilities supported by each tracker's remote API.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrackerCaps {
    pub dates: bool,
    pub private: bool,
    pub rereads: bool,
    pub notes: bool,
    pub delete: bool,
    pub decimal_chapters: bool,
}

pub fn caps(tracker: i64) -> TrackerCaps {
    match tracker {
        MAL => TrackerCaps { dates: true, private: false, rereads: true, notes: true, delete: true, decimal_chapters: false },
        ANILIST => TrackerCaps { dates: true, private: true, rereads: true, notes: true, delete: true, decimal_chapters: false },
        KITSU => TrackerCaps { dates: true, private: true, rereads: true, notes: true, delete: true, decimal_chapters: false },
        SHIKIMORI => TrackerCaps { dates: false, private: false, rereads: true, notes: true, delete: true, decimal_chapters: false },
        BANGUMI => TrackerCaps { dates: false, private: true, rereads: false, notes: true, delete: false, decimal_chapters: false },
        MANGAUPDATES => TrackerCaps { dates: false, private: false, rereads: false, notes: false, delete: true, decimal_chapters: false },
        HIKKA => TrackerCaps { dates: true, private: true, rereads: true, notes: true, delete: true, decimal_chapters: false },
        MANGABAKA => TrackerCaps { dates: true, private: true, rereads: true, notes: true, delete: true, decimal_chapters: true },
        COMICK => TrackerCaps { dates: true, private: true, rereads: false, notes: false, delete: false, decimal_chapters: true },
        _ => TrackerCaps::default(),
    }
}

/// Optional tracker-remote metadata kept outside Mihon's `BackupTracking` fields.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackExtra {
    pub rereads: Option<i64>,
    pub notes: Option<String>,
}

/// Partial update for tracker-remote `rereads` and/or `notes`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackExtraPatch {
    pub rereads: Option<i64>,
    pub notes: Option<String>,
}

/// Formats chapter counts cleanly (`48`, `48.5`, `48.25`) without trailing `.0` noise.
pub fn format_chapter(ch: f32) -> String {
    if !ch.is_finite() || ch <= 0. {
        return "0".into();
    }
    let rounded = ((ch as f64) * 100.).round() / 100.;
    if (rounded - rounded.round()).abs() < 1e-6 {
        format!("{}", rounded.round() as i64)
    } else {
        let s = format!("{rounded:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Parses a user-entered chapter string (supports decimals like `48.5`); rejects negative/NaN/infinity.
pub fn parse_chapter(raw: &str) -> Option<f32> {
    let s = raw.trim();
    if s.is_empty() {
        return Some(0.);
    }
    let v: f64 = s.parse().ok()?;
    if !v.is_finite() || v < 0. {
        return None;
    }
    Some((((v.min(999_999.) * 100.).round()) / 100.) as f32)
}

/// Strict `YYYY-MM-DD` date parser (`""` clears to `0`). Rejects invalid months/days.
pub fn parse_date_input(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.is_empty() {
        return Some(0);
    }
    let bytes = s.as_bytes();
    if bytes.len() != 10
        || !bytes.iter().enumerate().all(|(i, &b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })
    {
        return None;
    }
    let y: i64 = s[0..4].parse().ok()?;
    let m: i64 = s[5..7].parse().ok()?;
    let d: i64 = s[8..10].parse().ok()?;
    if !(1900..=2100).contains(&y) || !(1..=12).contains(&m) || d < 1 {
        return None;
    }
    let max_d = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0);
            if leap { 29 } else { 28 }
        }
        _ => return None,
    };
    if d > max_d {
        return None;
    }
    Some(days(y, m, d) * 86_400_000)
}

/// Formats a `Track.score` into the concise PDF `#21 D` badge string (`Score 8.5/10`, `Score 8/10`, `Score 85/100`).
pub fn format_score_badge(tracker: i64, format: &str, stored: f32) -> String {
    if !stored.is_finite() || stored <= 0. {
        return "Unrated".into();
    }
    let scale = score_scale(tracker, format);
    let uses_stars = score_uses_stars(tracker, format);
    match &scale {
        ScoreScale::Chips(opts) => {
            let sel = scale.selected_chip(tracker, stored);
            match opts.get(sel) {
                Some((l, _)) if sel > 0 && uses_stars => format!("Score {l}/5"),
                Some((l, _)) if sel > 0 && l.chars().all(|c| c.is_ascii_digit() || c == '.') => {
                    let denom = opts.last().map(|(x, _)| *x).unwrap_or("10");
                    format!("Score {l}/{denom}")
                }
                Some((l, _)) if sel > 0 => format!("Score {l}"),
                _ => format!("Score {:.1}", stored),
            }
        }
        ScoreScale::Range { max, .. } => format!("Score {}/{}", scale.format_range(stored), *max as i64),
    }
}

/// One paginated tracker search response.
#[derive(Clone, Debug)]
pub struct SearchPage {
    pub items: Vec<Found>,
    pub has_next: bool,
    /// Opaque continuation token for cursor-based APIs (Kitsu).
    pub next_cursor: Option<String>,
}

const MAX_QUEUE_RETRY_AFTER_MS: u64 = 60 * 60_000;
const MAX_QUEUE_EXP_BACKOFF_MS: u64 = 30 * 60_000;
const QUEUE_BASE_BACKOFF_MS: u64 = 15_000;
const COMICK_NON8_FLAG: i64 = 1i64 << 48;
const COMICK_HASH_MASK: i64 = (1i64 << 48) - 1;

/// Exponential retry delay for the durable offline tracker queue, honoring `Retry-After` when present.
pub fn queue_backoff_ms(attempts: u32, retry_after_ms: Option<u64>) -> u64 {
    if let Some(ra) = retry_after_ms {
        return ra.clamp(1_000, MAX_QUEUE_RETRY_AFTER_MS);
    }
    QUEUE_BASE_BACKOFF_MS
        .saturating_mul(1u64 << attempts.min(7))
        .min(MAX_QUEUE_EXP_BACKOFF_MS)
}

/// Parses an HTTP `Retry-After` header into milliseconds (clamped to 1 hour) for the offline queue.
pub fn parse_retry_after_ms(raw: &str, now_epoch_secs: u64) -> Option<u64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(secs) = s.parse::<u64>() {
        return Some(secs.saturating_mul(1000).min(MAX_QUEUE_RETRY_AFTER_MS));
    }
    let d = crate::net::parse_retry_after(s, now_epoch_secs)?;
    Some((d.as_millis() as u64).min(MAX_QUEUE_RETRY_AFTER_MS))
}

/// Normalizes OAuth `expires_at` values from either epoch seconds or epoch milliseconds into epoch ms.
pub(crate) fn normalize_expires_at(raw: i64) -> i64 {
    if raw <= 0 {
        0
    } else if raw >= 100_000_000_000 {
        raw
    } else {
        raw.saturating_mul(1000)
    }
}

/// Returns true only when applying a background remote fetch cannot overwrite a pending or concurrent local edit.
pub fn should_apply_remote_track(initial: &Track, current: Option<&Track>, has_pending_mutation: bool) -> bool {
    if has_pending_mutation {
        return false;
    }
    let Some(cur) = current else {
        return false;
    };
    cur.media_id == initial.media_id && cur == initial
}

fn state_matches(expected: &str, actual: &str) -> bool {
    if expected.is_empty() || expected.len() != actual.len() {
        return false;
    }
    expected
        .bytes()
        .zip(actual.bytes())
        .fold(0u8, |acc, (a, b)| acc | (a ^ b))
        == 0
}

/// Accepts only loopback HTTP `Host` headers matching the listener port to block DNS-rebinding callbacks.
fn is_allowed_loopback_host(raw: &str, expected_port: u16) -> bool {
    let host_hdr = raw.trim();
    if host_hdr.is_empty() || host_hdr.contains('@') || host_hdr.contains('/') || host_hdr.chars().any(char::is_whitespace) {
        return false;
    }
    let (host, port) = if let Some(after) = host_hdr.strip_prefix('[') {
        let Some((ip, rest)) = after.split_once(']') else { return false };
        if ip != "::1" {
            return false;
        }
        let port = if rest.is_empty() {
            None
        } else if let Some(p) = rest.strip_prefix(':') {
            let Ok(num) = p.parse::<u16>() else { return false };
            Some(num)
        } else {
            return false;
        };
        ("[::1]", port)
    } else if let Some((h, p)) = host_hdr.rsplit_once(':') {
        if h.contains(':') {
            return false;
        }
        let Ok(num) = p.parse::<u16>() else { return false };
        (h, Some(num))
    } else {
        (host_hdr, None)
    };
    if !host.eq_ignore_ascii_case("localhost") && host != "127.0.0.1" && host != "[::1]" {
        return false;
    }
    match port {
        Some(p) => p == expected_port,
        None => expected_port == 80,
    }
}

fn parse_iso_date_ms(v: &Value) -> i64 {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or(0, |s| ms_of(s.get(..10).unwrap_or(s)))
}

/// A search result to pick from.
#[derive(Clone, Debug)]
pub struct Found {
    pub id: i64,
    pub title: String,
    pub kind: String,
    pub year: String,
    pub chapters: i64,
    pub url: String,
    /// A small cover's address, empty when the site has none
    pub cover: String,
}

pub fn name(tracker: i64) -> &'static str {
    match tracker {
        MAL => "MyAnimeList",
        ANILIST => "AniList",
        KITSU => "Kitsu",
        SHIKIMORI => "Shikimori",
        BANGUMI => "Bangumi",
        KOMGA => "Komga",
        MANGAUPDATES => "MangaUpdates",
        KAVITA => "Kavita",
        SUWAYOMI => "Suwayomi",
        HIKKA => "Hikka",
        MANGABAKA => "MangaBaka",
        COMICK => "Comick",
        _ => "Tracker",
    }
}

pub fn configured(tracker: i64) -> bool {
    match tracker {
        MAL => !MAL_CLIENT.is_empty(),
        ANILIST => !ANILIST_CLIENT.is_empty(),
        MANGABAKA => !MANGABAKA_CLIENT.is_empty(),
        _ => true,
    }
}

/// Kitsu and MangaUpdates sign in with a username and password instead of the browser.
pub fn uses_password(tracker: i64) -> bool {
    matches!(tracker, KITSU | MANGAUPDATES)
}

/// Trackers authenticated with a personal/OAuth bearer token so KuroYomi embeds no third-party client secrets.
pub fn uses_token(tracker: i64) -> bool {
    matches!(tracker, SHIKIMORI | BANGUMI | HIKKA | COMICK)
}

pub fn token_help(tracker: i64) -> Option<(&'static str, &'static str)> {
    match tracker {
        SHIKIMORI => Some(("https://shikimori.io/oauth/applications", "Get OAuth token")),
        BANGUMI => Some(("https://next.bgm.tv/demo/access-token", "Generate access token")),
        HIKKA => Some(("https://hikka.io/settings/applications", "Get API token")),
        COMICK => Some(("https://comick.dev/docs", "API / OAuth docs")),
        _ => None,
    }
}

/// MangaUpdates and Hikka number their reading list as 0, where the others use 0 for unset.
fn reading(tracker: i64) -> i64 {
    if matches!(tracker, MANGAUPDATES | HIKKA) { 0 } else { READING }
}

fn completed(tracker: i64) -> i64 {
    if tracker == HIKKA { 1 } else { COMPLETED }
}

fn plan(tracker: i64) -> i64 {
    match tracker {
        MAL => 6,
        MANGAUPDATES | BANGUMI => 1,
        HIKKA => 4,
        _ => 5,
    }
}

fn reread(tracker: i64) -> Option<i64> {
    match tracker {
        MAL => Some(7),
        ANILIST | SHIKIMORI | MANGABAKA => Some(6),
        HIKKA => Some(5),
        _ => None,
    }
}

pub fn statuses(tracker: i64) -> Vec<(i64, &'static str)> {
    let mut list = match tracker {
        BANGUMI => vec![(3, "Reading"), (1, "Plan to read"), (2, "Completed"), (4, "On hold"), (5, "Dropped")],
        HIKKA => vec![(0, "Reading"), (4, "Plan to read"), (1, "Completed"), (2, "On hold"), (3, "Dropped")],
        MANGAUPDATES => vec![(0, "Reading"), (1, "Plan to read"), (COMPLETED, "Completed"), (4, "On hold"), (3, "Dropped")],
        _ => vec![(reading(tracker), "Reading"), (plan(tracker), "Plan to read"), (completed(tracker), "Completed"), (ON_HOLD, "On hold"), (DROPPED, "Dropped")],
    };
    list.extend(reread(tracker).map(|s| (s, "Rereading")));
    if tracker == MANGABAKA {
        list.push((7, "Considering"));
    }
    list
}

/// Maps any tracker's native status id to canonical filter buckets:
/// `1` Reading/Rereading, `2` Completed, `3` On hold, `4` Dropped, `5` Plan to read.
pub fn status_bucket(tracker: i64, status: i64) -> Option<i64> {
    Some(match tracker {
        BANGUMI => match status {
            3 => 1,
            2 => 2,
            4 => 3,
            5 => 4,
            1 => 5,
            _ => return None,
        },
        HIKKA => match status {
            0 | 5 => 1,
            1 => 2,
            2 => 3,
            3 => 4,
            4 => 5,
            _ => return None,
        },
        MANGAUPDATES => match status {
            0 => 1,
            2 => 2,
            4 => 3,
            3 => 4,
            1 => 5,
            _ => return None,
        },
        MAL => match status {
            1 | 7 => 1,
            2 => 2,
            3 => 3,
            4 => 4,
            6 => 5,
            _ => return None,
        },
        _ => match status {
            1 | 6 => 1,
            2 => 2,
            3 => 3,
            4 => 4,
            5 | 7 => 5,
            _ => return None,
        },
    })
}

/// How a tracker lets the user pick a score, matching its site setting and Mihon's stored units.
#[derive(Clone, PartialEq, Debug)]
pub enum ScoreScale {
    /// A small set of discrete labels paired with their stored `Track.score` (index 0 is unrated).
    Chips(Vec<(&'static str, f32)>),
    /// A fine-grained numeric range rendered as a stepper + text input.
    Range {
        min: f32,
        max: f32,
        step: f32,
        /// Multiplier from the displayed value to the stored `Track.score`.
        factor: f32,
        decimals: u8,
    },
}

pub fn score_scale(tracker: i64, format: &str) -> ScoreScale {
    match tracker {
        MAL => ScoreScale::Chips(vec![
            ("–", 0.), ("1", 1.), ("2", 2.), ("3", 3.), ("4", 4.), ("5", 5.),
            ("6", 6.), ("7", 7.), ("8", 8.), ("9", 9.), ("10", 10.),
        ]),
        ANILIST => match format {
            "POINT_100" => ScoreScale::Range { min: 1., max: 100., step: 1., factor: 1., decimals: 0 },
            "POINT_10_DECIMAL" => ScoreScale::Range { min: 0.1, max: 10., step: 0.1, factor: 10., decimals: 1 },
            "POINT_5" => ScoreScale::Chips(vec![("–", 0.), ("1", 10.), ("2", 30.), ("3", 50.), ("4", 70.), ("5", 90.)]),
            "POINT_3" => ScoreScale::Chips(vec![("–", 0.), ("Bad", 35.), ("Okay", 60.), ("Good", 85.)]),
            _ => ScoreScale::Chips(vec![
                ("–", 0.), ("1", 10.), ("2", 20.), ("3", 30.), ("4", 40.), ("5", 50.),
                ("6", 60.), ("7", 70.), ("8", 80.), ("9", 90.), ("10", 100.),
            ]),
        },
        KITSU => match format.to_ascii_lowercase().as_str() {
            "simple" => ScoreScale::Chips(vec![("–", 0.), ("Awful", 2.), ("Meh", 8.), ("Good", 14.), ("Great", 20.)]),
            "advanced" => ScoreScale::Range { min: 1., max: 10., step: 0.5, factor: 2., decimals: 1 },
            _ => ScoreScale::Chips(vec![
                ("–", 0.), ("0.5", 2.), ("1", 4.), ("1.5", 6.), ("2", 8.), ("2.5", 10.),
                ("3", 12.), ("3.5", 14.), ("4", 16.), ("4.5", 18.), ("5", 20.),
            ]),
        },
        MANGAUPDATES => ScoreScale::Range { min: 1., max: 10., step: 0.1, factor: 1., decimals: 1 },
        MANGABAKA => match format {
            "1" => ScoreScale::Range { min: 1., max: 100., step: 1., factor: 1., decimals: 0 },
            "5" => ScoreScale::Range { min: 5., max: 100., step: 5., factor: 1., decimals: 0 },
            "20" => ScoreScale::Chips(vec![("–", 0.), ("20", 20.), ("40", 40.), ("60", 60.), ("80", 80.), ("100", 100.)]),
            "25" => ScoreScale::Chips(vec![("–", 0.), ("25", 25.), ("50", 50.), ("75", 75.), ("100", 100.)]),
            _ => ScoreScale::Chips(vec![
                ("–", 0.), ("10", 10.), ("20", 20.), ("30", 30.), ("40", 40.), ("50", 50.),
                ("60", 60.), ("70", 70.), ("80", 80.), ("90", 90.), ("100", 100.),
            ]),
        },
        _ => ScoreScale::Chips(vec![
            ("–", 0.), ("1", 1.), ("2", 2.), ("3", 3.), ("4", 4.), ("5", 5.),
            ("6", 6.), ("7", 7.), ("8", 8.), ("9", 9.), ("10", 10.),
        ]),
    }
}

/// Returns true when `ScoreScale::Chips` represents a 5-star rating scale (rendered with `icons/star.svg`).
pub fn score_uses_stars(tracker: i64, format: &str) -> bool {
    (tracker == ANILIST && format == "POINT_5")
        || (tracker == KITSU && !matches!(format.to_ascii_lowercase().as_str(), "simple" | "advanced"))
}

impl ScoreScale {
    /// Index of the active chip for a stored `Track.score`, matching Mihon's bucket boundaries.
    pub fn selected_chip(&self, tracker: i64, stored: f32) -> usize {
        let ScoreScale::Chips(opts) = self else { return 0 };
        if !stored.is_finite() || stored <= 0. {
            return 0;
        }
        if tracker == ANILIST {
            let s = stored.round() as i64;
            return match opts.len() {
                0 | 1 => 0,
                4 => if s <= 35 { 1 } else if s <= 60 { 2 } else { 3 },
                6 => ((s + 10) / 20).clamp(1, 5) as usize,
                _ => (stored / 10.).round().clamp(1., (opts.len() - 1) as f32) as usize,
            };
        }
        if tracker == KITSU {
            let s = stored.round();
            return opts.iter().rposition(|&(_, v)| v <= s).unwrap_or(0);
        }
        opts.iter()
            .enumerate()
            .skip(1)
            .min_by(|(_, a), (_, b)| (a.1 - stored).abs().total_cmp(&(b.1 - stored).abs()))
            .map_or(0, |(i, _)| i)
    }

    /// Formats a stored score for the range input, or `""` when unrated.
    pub fn format_range(&self, stored: f32) -> String {
        let ScoreScale::Range { factor, decimals, .. } = *self else { return String::new() };
        if stored <= 0. {
            return String::new();
        }
        let disp = (stored as f64) / (factor as f64);
        format!("{disp:.prec$}", prec = decimals as usize)
    }

    /// Parses user input for a range scale, clamping and snapping to the nearest valid step.
    /// Empty, `"-"`, `"–"`, or `<= 0` clears the score to `0.`. Returns `None` on invalid text.
    pub fn parse_range(&self, text: &str) -> Option<f32> {
        let ScoreScale::Range { min, max, step, factor, decimals } = *self else { return None };
        let s = text.trim();
        if s.is_empty() || s == "-" || s == "–" {
            return Some(0.);
        }
        let v: f64 = s.parse().ok()?;
        if !v.is_finite() {
            return None;
        }
        if v <= 0. {
            return Some(0.);
        }
        let (min, max, step, factor) = (min as f64, max as f64, step as f64, factor as f64);
        let steps = ((v.clamp(min, max) - min) / step).round();
        let snapped = (min + steps * step).clamp(min, max);
        Some(round_stored(snapped * factor, factor, decimals))
    }

    /// Moves a range score by one step (`dir = 1` or `-1`). Stepping up from unrated starts at `min`; stepping below `min` clears to `0.`.
    pub fn step_range(&self, stored: f32, dir: i32) -> f32 {
        let ScoreScale::Range { min, max, step, factor, decimals } = *self else { return stored };
        let (min, max, step, factor) = (min as f64, max as f64, step as f64, factor as f64);
        if stored <= 0. {
            return if dir > 0 { round_stored(min * factor, factor, decimals) } else { 0. };
        }
        let cur = (((stored as f64) / factor - min) / step).round();
        let next = cur + dir as f64;
        if next < 0. {
            return 0.;
        }
        let snapped = (min + next * step).clamp(min, max);
        round_stored(snapped * factor, factor, decimals)
    }
}

fn round_stored(raw: f64, factor: f64, decimals: u8) -> f32 {
    let out = if factor > 1. || decimals == 0 {
        raw.round()
    } else {
        let p = 10f64.powi(decimals as i32);
        (raw * p).round() / p
    };
    out as f32
}

/// Moves a track up to chapter `number` the way Mihon does after reading. Never moves it back.
pub fn advance(t: &mut Track, number: f32, now: i64) -> bool {
    if number <= t.last_read {
        return false;
    }
    let read_st = reading(t.tracker);
    let done_st = completed(t.tracker);
    t.last_read = number;
    if t.status == 0 && t.tracker != HIKKA && t.tracker != MANGAUPDATES
        || t.status == plan(t.tracker)
        || (t.tracker == MANGABAKA && t.status == 7)
    {
        t.status = read_st;
    }
    if t.status == read_st && t.started == 0 {
        t.started = now;
    }
    if t.total > 0 && number as i64 >= t.total && t.status != done_st {
        t.status = done_st;
        if t.finished == 0 {
            t.finished = now;
        }
    }
    true
}

// Signing in

fn random_hex(bytes: usize) -> Result<String, String> {
    let mut b = vec![0u8; bytes];
    getrandom::fill(&mut b).map_err(|e| e.to_string())?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// The site's own search page for a title, which needs no sign-in
pub fn search_url(tracker: i64, title: &str) -> String {
    let page = match tracker {
        MAL => "https://myanimelist.net/manga.php?q=",
        ANILIST => "https://anilist.co/search/manga?search=",
        KITSU => "https://kitsu.app/manga?text=",
        SHIKIMORI => "https://shikimori.io/mangas?search=",
        BANGUMI => "https://bangumi.tv/subject_search/",
        HIKKA => "https://hikka.io/manga?search=",
        MANGABAKA => "https://mangabaka.org/search?q=",
        COMICK => "https://comick.dev/search?q=",
        _ => "https://www.mangaupdates.com/site/search/result?search=",
    };
    // MyAnimeList refuses queries over 64 characters
    let title: String = title.chars().take(if tracker == MAL { 64 } else { usize::MAX }).collect();
    format!("{page}{}", encode(&title))
}

/// The one-colour logo, and the site's own colours for hover
pub fn icons(tracker: i64) -> (&'static str, &'static str) {
    match tracker {
        MAL => ("icons/tracker-myanimelist.svg", "icons/tracker-myanimelist-color.svg"),
        ANILIST => ("icons/tracker-anilist.svg", "icons/tracker-anilist-color.svg"),
        KITSU => ("icons/tracker-kitsu.svg", "icons/tracker-kitsu-color.svg"),
        SHIKIMORI => ("icons/tracker-shikimori.svg", "icons/tracker-shikimori-color.svg"),
        BANGUMI => ("icons/tracker-bangumi.svg", "icons/tracker-bangumi-color.svg"),
        HIKKA => ("icons/tracker-hikka.svg", "icons/tracker-hikka-color.svg"),
        MANGABAKA => ("icons/tracker-mangabaka.png", "icons/tracker-mangabaka-color.png"),
        COMICK => ("icons/tracker-comick.svg", "icons/tracker-comick-color.svg"),
        _ => ("icons/tracker-mangaupdates.svg", "icons/tracker-mangaupdates-color.svg"),
    }
}

#[cfg(test)]
#[test]
fn search_pages_take_an_encoded_title() {
    assert_eq!(search_url(ANILIST, "A & B?"), "https://anilist.co/search/manga?search=A%20%26%20B%3F");
    assert!(search_url(MAL, &"a".repeat(90)).ends_with(&format!("q={}", "a".repeat(64))));
}

fn redirect(tracker: i64) -> String {
    match tracker {
        MAL => format!("http://localhost:{PORT}/mal"),
        MANGABAKA => format!("http://127.0.0.1:{PORT}/mangabaka"),
        _ => format!("http://localhost:{PORT}/anilist"),
    }
}

/// Where to send the browser. Pass the result's state and verifier to `finish_login`.
pub fn login_url(tracker: i64) -> Result<(String, String, String), String> {
    let (state, verifier) = (random_hex(16)?, random_hex(48)?);
    let url = if tracker == MAL {
        // PKCE "plain", the only kind MyAnimeList takes.
        format!(
            "https://myanimelist.net/v1/oauth2/authorize?response_type=code&client_id={MAL_CLIENT}&code_challenge={verifier}&code_challenge_method=plain&state={state}&redirect_uri={}",
            encode(&redirect(MAL))
        )
    } else if tracker == MANGABAKA {
        let challenge = pkce_s256(&verifier);
        format!(
            "{MANGABAKA_OAUTH}/authorize?response_type=code&client_id={MANGABAKA_CLIENT}&code_challenge={challenge}&code_challenge_method=S256&scope={}&state={state}&redirect_uri={}",
            encode(MANGABAKA_SCOPES),
            encode(&redirect(MANGABAKA))
        )
    } else {
        format!(
            "https://anilist.co/api/v2/oauth/authorize?client_id={ANILIST_CLIENT}&response_type=token&state={state}"
        )
    };
    Ok((url, state, verifier))
}

/// Blocks until the browser comes back or `cancel` turns true, then swaps what it brought for a login.
pub fn finish_login_cancellable(tracker: i64, state: &str, verifier: &str, cancel: &AtomicBool) -> Result<Login, String> {
    let params = wait_for_redirect_cancellable(tracker, cancel)?;
    let get = |k: &str| params.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone()).unwrap_or_default();
    if !get("error").is_empty() {
        return Err(if get("error") == "access_denied" { "Signing in was cancelled.".into() } else { format!("{} said: {}", name(tracker), get("error")) });
    }
    if !state_matches(state, &get("state")) {
        return Err("The sign-in reply didn't match. Try again.".into());
    }
    if tracker == MAL {
        let code = get("code");
        if code.is_empty() {
            return Err("MyAnimeList sent no authorization code. Try again.".into());
        }
        let v = form("https://myanimelist.net/v1/oauth2/token", &[
            ("client_id", MAL_CLIENT),
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("code_verifier", verifier),
            ("redirect_uri", &redirect(MAL)),
        ])?;
        let mut login = tokens(&v)?;
        let me = mal_get(&login, "https://api.myanimelist.net/v2/users/@me", &[])?;
        login.user = me["name"].as_str().unwrap_or_default().to_string();
        login.user_id = me["id"].as_i64().unwrap_or(0);
        Ok(login)
    } else if tracker == MANGABAKA {
        let code = get("code");
        if code.is_empty() {
            return Err("MangaBaka sent no authorization code. Try again.".into());
        }
        let v = form(&format!("{MANGABAKA_OAUTH}/token"), &[
            ("client_id", MANGABAKA_CLIENT),
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("code_verifier", verifier),
            ("code_challenge_method", "S256"),
            ("redirect_uri", &redirect(MANGABAKA)),
            ("scope", MANGABAKA_SCOPES),
        ])?;
        let mut login = tokens(&v)?;
        let me = mb_get(Some(&login), &format!("{MANGABAKA_API}/my/profile"), &[])?;
        let d = &me["data"];
        login.user = d["nickname"]
            .as_str()
            .or_else(|| d["preferred_username"].as_str())
            .or_else(|| d["id"].as_str())
            .unwrap_or_default()
            .to_string();
        if login.user.is_empty() {
            return Err("MangaBaka returned no account profile. Try again.".into());
        }
        login.score_format = d["rating_steps"].as_i64().map(|n| n.to_string()).unwrap_or_default();
        Ok(login)
    } else {
        let mut login = Login { access: get("access_token"), ..Login::default() };
        if login.access.is_empty() {
            return Err("AniList sent no token. Try again.".into());
        }
        let me = graphql(ANILIST_GRAPHQL, &login, "query { Viewer { id name mediaListOptions { scoreFormat } } }", json!({}))?;
        login.user = me["Viewer"]["name"].as_str().unwrap_or_default().to_string();
        login.user_id = me["Viewer"]["id"].as_i64().unwrap_or(0);
        login.score_format = me["Viewer"]["mediaListOptions"]["scoreFormat"].as_str().unwrap_or_default().to_string();
        Ok(login)
    }
}

/// Serves the redirect page for up to five minutes on both loopback addresses, stopping immediately when `cancel` is set.
fn wait_for_redirect_cancellable(tracker: i64, cancel: &AtomicBool) -> Result<Vec<(String, String)>, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Signing in was cancelled.".into());
    }
    let mut listeners: Vec<TcpListener> = Vec::new();
    for attempt in 0..7 {
        if cancel.load(Ordering::Acquire) {
            return Err("Signing in was cancelled.".into());
        }
        listeners = ["127.0.0.1", "[::1]"].iter().filter_map(|h| TcpListener::bind(format!("{h}:{PORT}")).ok()).collect();
        if !listeners.is_empty() {
            break;
        }
        if attempt < 6 {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    if listeners.is_empty() {
        return Err(format!("Port {PORT} is busy, so the sign-in can't finish. Close whatever is using it and try again."));
    }
    for l in &listeners {
        l.set_nonblocking(true).map_err(|e| e.to_string())?;
    }
    let deadline = Instant::now() + Duration::from_secs(300);
    while Instant::now() < deadline {
        if cancel.load(Ordering::Acquire) {
            return Err("Signing in was cancelled.".into());
        }
        for l in &listeners {
            let Ok((stream, _)) = l.accept() else { continue };
            if let Some(params) = answer(stream, tracker, PORT) {
                return Ok(params);
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err("Signing in timed out.".into())
}

fn read_http_head(stream: &mut TcpStream) -> Option<String> {
    let mut buf = Vec::with_capacity(1024);
    let mut tmp = [0u8; 1024];
    loop {
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 {
            break;
        }
        let remain = 8192usize.saturating_sub(buf.len());
        if remain == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n.min(remain)]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    if buf.is_empty() {
        return None;
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn extract_validated_host(head: &str, expected_port: u16) -> bool {
    let mut seen: Option<&str> = None;
    for line in head.lines().skip(1) {
        if line.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("host")
        {
            if seen.is_some() {
                return false;
            }
            seen = Some(v.trim());
        }
    }
    seen.is_some_and(|h| is_allowed_loopback_host(h, expected_port))
}

/// Answers one browser request. AniList's token sits after a #, which servers never see, so the first visit bounces it back as a query.
fn answer(mut stream: TcpStream, tracker: i64, expected_port: u16) -> Option<Vec<(String, String)>> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let head = read_http_head(&mut stream)?;
    let mut req_line = head.lines().next()?.split_whitespace();
    let method = req_line.next()?;
    let target = req_line.next().unwrap_or("/");
    if !extract_validated_host(&head, expected_port) {
        let _ = stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return None;
    }
    if method != "GET" {
        let _ = stream.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return None;
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let page = |body: &str| format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    let done = "<!doctype html><title>KuroYomi</title><body style=\"font:16px system-ui;padding:40px\">Signed in. You can close this tab and go back to KuroYomi.</body>";
    if tracker == ANILIST && path == "/anilist" {
        let hop = "<!doctype html><title>KuroYomi</title><script>var q=location.hash.length>1?location.hash.slice(1):(location.search.length>1?location.search.slice(1):'');location.replace('/anilist/token?'+q)</script>";
        let _ = stream.write_all(page(hop).as_bytes());
        return None;
    }
    let wanted = match tracker {
        MAL => "/mal",
        MANGABAKA => "/mangabaka",
        _ => "/anilist/token",
    };
    if path != wanted {
        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return None;
    }
    let cancelled = "<!doctype html><title>KuroYomi</title><body style=\"font:16px system-ui;padding:40px\">Not signed in. You can close this tab and try again from KuroYomi.</body>";
    let has_error = query.split('&').any(|kv| kv.starts_with("error="));
    let _ = stream.write_all(page(if has_error { cancelled } else { done }).as_bytes());
    fn pct_decode(raw: &str) -> String {
        let mut out = Vec::with_capacity(raw.len());
        let bytes = raw.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%'
                && i + 2 < bytes.len()
                && let (Some(hi), Some(lo)) = ((bytes[i + 1] as char).to_digit(16), (bytes[i + 2] as char).to_digit(16))
            {
                out.push(((hi << 4) | lo) as u8);
                i += 3;
                continue;
            }
            out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }
    Some(query.split('&').filter_map(|kv| kv.split_once('=')).map(|(k, v)| (pct_decode(k), pct_decode(v))).collect())
}

/// Signs in to Kitsu or MangaUpdates with what was typed in Settings.
pub fn password_login(tracker: i64, user: &str, password: &str) -> Result<Login, String> {
    let refused = |e: ureq::Error| match e {
        ureq::Error::StatusCode(400 | 401) if tracker == KITSU => "Kitsu didn't accept that email and password.".to_string(),
        ureq::Error::StatusCode(400 | 401) => format!("{} didn't accept that username and password.", name(tracker)),
        e => crate::net::redact_log(&e.to_string()),
    };
    if tracker == KITSU {
        let fields = [("grant_type", "password"), ("username", user), ("password", password), ("client_id", KITSU_CLIENT), ("client_secret", KITSU_SECRET)];
        let res = try_agent()?.post(KITSU_TOKEN).config().http_status_as_error(false).build().send_form(fields).map_err(refused)?;
        if matches!(res.status().as_u16(), 400 | 401) {
            return Err("Kitsu didn't accept that email and password.".into());
        }
        let mut login = tokens(&read_response(Ok(res))?)?;
        let me = graphql(KITSU_GRAPHQL, &login, "query { currentAccount { id ratingSystem profile { name } } }", json!({}))?;
        login.user = me["currentAccount"]["profile"]["name"].as_str().unwrap_or(user).to_string();
        login.user_id = me["currentAccount"]["id"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0);
        login.score_format = me["currentAccount"]["ratingSystem"].as_str().unwrap_or_default().to_lowercase();
        Ok(login)
    } else {
        let body = json!({ "username": user, "password": password }).to_string();
        let res = try_agent()?.put(format!("{MU}/account/login")).config().http_status_as_error(false).build().header("Content-Type", "application/json").send(body).map_err(refused)?;
        if matches!(res.status().as_u16(), 400 | 401) {
            return Err(format!("{} didn't accept that username and password.", name(tracker)));
        }
        let v = read_response(Ok(res))?;
        let mut login = Login { access: v["context"]["session_token"].as_str().ok_or("MangaUpdates sent no session")?.to_string(), ..Login::default() };
        login.user_id = v["context"]["uid"].as_i64().unwrap_or(0);
        login.user = call(&login, "GET", &format!("{MU}/account/profile"), None)?["username"].as_str().unwrap_or(user).to_string();
        Ok(login)
    }
}

fn tokens(v: &Value) -> Result<Login, TrackErr> {
    let access = v["access_token"].as_str().ok_or_else(|| TrackErr::permanent("No token in the reply"))?.to_string();
    let expires = match v["expires_in"].as_i64() {
        Some(s) if s > 0 => now_ms().saturating_add(s.saturating_mul(1000)),
        _ => v["expires_at"].as_i64().map_or(0, normalize_expires_at),
    };
    Ok(Login {
        access,
        refresh: v["refresh_token"].as_str().unwrap_or_default().to_string(),
        expires,
        ..Login::default()
    })
}

struct CachedRefresh {
    old_refresh: String,
    old_access: String,
    fresh: Login,
}

fn refresh_cache() -> &'static Mutex<HashMap<i64, CachedRefresh>> {
    static CACHE: OnceLock<Mutex<HashMap<i64, CachedRefresh>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn refresh_flight_lock(tracker: i64) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<i64, Arc<Mutex<()>>>>> = OnceLock::new();
    let mut locks = LOCKS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    locks.entry(tracker).or_default().clone()
}

/// Refreshes a token without holding the global `CACHE` mutex across HTTP I/O, while serializing
/// per-tracker refreshes so rotating refresh tokens (MangaBaka) are never reused concurrently.
fn refresh_inner(
    tracker: i64,
    login: &mut Login,
    force: bool,
    cache: &Mutex<HashMap<i64, CachedRefresh>>,
    flight: &Mutex<()>,
    mut do_refresh: impl FnMut(i64, &str) -> Result<Login, TrackErr>,
) -> Result<bool, TrackErr> {
    if !matches!(tracker, MAL | KITSU | MANGABAKA) {
        return Ok(false);
    }
    if !force && (login.expires == 0 || login.expires > now_ms().saturating_add(60_000)) {
        return Ok(false);
    }
    let _flight = flight.lock().unwrap_or_else(|e| e.into_inner());
    {
        let guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.get(&tracker) {
            let fresh_valid = entry.fresh.expires == 0 || entry.fresh.expires > now_ms().saturating_add(60_000);
            let refresh_hit = !login.refresh.is_empty() && entry.old_refresh == login.refresh;
            let access_hit = force && !login.access.is_empty() && entry.old_access == login.access && entry.fresh.access != login.access;
            if fresh_valid && (refresh_hit || access_hit) {
                login.access = entry.fresh.access.clone();
                login.refresh = entry.fresh.refresh.clone();
                login.expires = entry.fresh.expires;
                return Ok(true);
            }
        }
    }
    if login.refresh.is_empty() {
        return Err(TrackErr::unauthorized(format!("{} signed you out. Sign in again in Settings.", name(tracker))));
    }
    let old_refresh = login.refresh.clone();
    let old_access = login.access.clone();
    let fresh = do_refresh(tracker, &old_refresh).map_err(|e| match e.kind {
        TrackErrKind::Transient | TrackErrKind::RateLimited => e,
        _ => TrackErr::unauthorized(format!("{} signed you out. Sign in again in Settings.", name(tracker))),
    })?;
    login.access = fresh.access;
    if !fresh.refresh.is_empty() {
        login.refresh = fresh.refresh;
    }
    login.expires = fresh.expires;
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    guard.insert(tracker, CachedRefresh { old_refresh, old_access, fresh: login.clone() });
    Ok(true)
}

fn fetch_refreshed_token(tracker: i64, refresh_token: &str) -> Result<Login, TrackErr> {
    let v = match tracker {
        MAL => form("https://myanimelist.net/v1/oauth2/token", &[("client_id", MAL_CLIENT), ("grant_type", "refresh_token"), ("refresh_token", refresh_token)]),
        MANGABAKA => form(&format!("{MANGABAKA_OAUTH}/token"), &[
            ("client_id", MANGABAKA_CLIENT),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("redirect_uri", &redirect(MANGABAKA)),
        ]),
        _ => form(KITSU_TOKEN, &[("client_id", KITSU_CLIENT), ("client_secret", KITSU_SECRET), ("grant_type", "refresh_token"), ("refresh_token", refresh_token)]),
    }?;
    tokens(&v)
}

/// Clears cached token-rotation state for a tracker on sign-out or account switch.
pub fn clear_refresh_cache(tracker: i64) {
    if let Ok(mut guard) = refresh_cache().lock() {
        guard.remove(&tracker);
    }
}

/// Refreshes a token that's about to expire (or when `force` is true after HTTP 401).
fn refresh_with_mode(tracker: i64, login: &mut Login, force: bool) -> Result<bool, TrackErr> {
    let lock = refresh_flight_lock(tracker);
    refresh_inner(tracker, login, force, refresh_cache(), &lock, fetch_refreshed_token)
}

/// Runs `f` with a fresh sign-in, auto-refreshing once on HTTP 401 for refreshable trackers,
/// and hands back any updated tokens even when `f` fails.
pub fn signed_in<T>(tracker: i64, mut login: Login, mut f: impl FnMut(&Login) -> Result<T, TrackErr>) -> (Option<Login>, Result<T, TrackErr>) {
    let mut refreshed = match refresh_with_mode(tracker, &mut login, false) {
        Err(e) => return (None, Err(e)),
        Ok(r) => r,
    };
    let out = f(&login);
    if !refreshed
        && matches!(&out, Err(e) if e.kind == TrackErrKind::Unauthorized)
        && matches!(tracker, MAL | KITSU | MANGABAKA)
        && !login.refresh.is_empty()
    {
        match refresh_with_mode(tracker, &mut login, true) {
            Ok(true) => {
                refreshed = true;
                let retry_out = f(&login);
                return (refreshed.then_some(login), retry_out);
            }
            Ok(false) => return (refreshed.then_some(login), out),
            Err(refresh_err) => return (refreshed.then_some(login), Err(refresh_err)),
        }
    }
    (refreshed.then_some(login), out)
}

/// Runs a track push while returning `t` even on error so newly assigned `library_id`s (Kitsu) are persisted before retry.
pub fn signed_in_push(tracker: i64, login: Login, mut t: Track, opts: PushOpts) -> (Option<Login>, Track, Result<(), TrackErr>) {
    let (fresh, res) = signed_in(tracker, login, |l| push_with_opts(l, &mut t, opts));
    (fresh, t, res)
}

/// Runs `bind` while returning any partially created `Track` (e.g. Kitsu `library_id`) if a follow-up update fails.
pub fn signed_in_bind(tracker: i64, login: Login, found: &Found, read: f32) -> (Option<Login>, Option<Track>, Result<Track, TrackErr>) {
    let mut partial: Option<Track> = None;
    let (fresh, res) = signed_in(tracker, login, |l| {
        let mut t = partial.take().unwrap_or_else(|| Track {
            tracker,
            media_id: found.id,
            url: found.url.clone(),
            title: found.title.clone(),
            total: found.chapters,
            ..Track::default()
        });
        let r = bind_into(l, &mut t, read);
        if r.is_err() && t.library_id > 0 {
            partial = Some(t.clone());
        }
        r.map(|()| t)
    });
    (fresh, partial, res)
}

/// Best-effort revocation when signing out; logs and returns any remote error so callers can inform the user.
pub fn revoke(tracker: i64, login: &Login) -> Result<(), TrackErr> {
    let ag = agent();
    revoke_at_with_agent(&ag, &format!("{MANGABAKA_OAUTH}/revoke"), tracker, login)
}

pub(crate) fn revoke_at_with_agent(ag: &ureq::Agent, endpoint: &str, tracker: i64, login: &Login) -> Result<(), TrackErr> {
    if tracker != MANGABAKA || MANGABAKA_CLIENT.is_empty() {
        return Ok(());
    }
    let (token, hint) = if !login.refresh.trim().is_empty() {
        (login.refresh.trim(), "refresh_token")
    } else if !login.access.trim().is_empty() {
        (login.access.trim(), "access_token")
    } else {
        return Ok(());
    };
    if token.bytes().any(|b| b <= b' ' || b == 0x7f) {
        return Err(TrackErr::permanent("Invalid session token characters."));
    }
    let scrub = |raw: &str| {
        let mut s = raw.replace(token, "[redacted]");
        let acc = login.access.trim();
        if !acc.is_empty() {
            s = s.replace(acc, "[redacted]");
        }
        let rt = login.refresh.trim();
        if !rt.is_empty() {
            s = s.replace(rt, "[redacted]");
        }
        crate::net::redact_log(&s)
    };
    let res = read_response(crate::net::execute_with_retry_for(endpoint, 2, false, false, || {
        ag.post(endpoint)
            .config()
            .http_status_as_error(false)
            .build()
            .send_form([
                ("token", token),
                ("token_type_hint", hint),
                ("client_id", MANGABAKA_CLIENT),
            ])
    }));
    if let Err(ref e) = res {
        let safe = scrub(&e.message);
        tracing::warn!(target: "track", "MangaBaka revoke failed: {safe}");
        crate::diag::record(1, "track", &format!("MangaBaka revoke failed: {safe}"));
    }
    res.map(|_| ()).map_err(|e| TrackErr {
        kind: e.kind,
        message: scrub(&e.message),
        retry_after_ms: e.retry_after_ms,
    })
}

/// Fetches `rereads` / `notes` metadata alongside `Track` fields for trackers that support them.
pub fn signed_in_fetch_extra(tracker: i64, login: Login, mut t: Track) -> (Option<Login>, Track, Result<Option<TrackExtra>, TrackErr>) {
    let (fresh, res) = signed_in(tracker, login, |l| fetch_progress_and_extra(l, &mut t));
    (fresh, t, res)
}

/// Updates tracker-remote `rereads` and/or `notes` without clobbering unrelated fields.
pub fn signed_in_push_extra(tracker: i64, login: Login, mut t: Track, patch: TrackExtraPatch) -> (Option<Login>, Track, Result<(), TrackErr>) {
    let (fresh, res) = signed_in(tracker, login, |l| push_extra(l, &mut t, &patch));
    (fresh, t, res)
}

/// Deletes a linked entry from the remote tracker list (treating HTTP 404 as already removed).
pub fn signed_in_delete(tracker: i64, login: Login, t: Track) -> (Option<Login>, Result<(), TrackErr>) {
    signed_in(tracker, login, |l| delete_entry(l, &t))
}

/// Fetches the user's current rating-scale preference from trackers that support configurable scales.
pub fn fetch_score_format(tracker: i64, login: &Login) -> Result<String, TrackErr> {
    match tracker {
        ANILIST => {
            let me = graphql(ANILIST_GRAPHQL, login, "query { Viewer { mediaListOptions { scoreFormat } } }", json!({}))?;
            Ok(me["Viewer"]["mediaListOptions"]["scoreFormat"].as_str().unwrap_or_default().to_string())
        }
        KITSU => {
            let me = graphql(KITSU_GRAPHQL, login, "query { currentAccount { ratingSystem } }", json!({}))?;
            Ok(me["currentAccount"]["ratingSystem"].as_str().unwrap_or_default().to_lowercase())
        }
        MANGABAKA => {
            let me = mb_get(Some(login), &format!("{MANGABAKA_API}/my/profile"), &[])?;
            Ok(me["data"]["rating_steps"].as_i64().map(|n| n.to_string()).unwrap_or_default())
        }
        _ => Ok(String::new()),
    }
}

fn pkce_s256(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

// HTTP

fn parse_graphql_response(v: Value) -> Result<Value, TrackErr> {
    if let Some(errs) = v["errors"].as_array()
        && !errs.is_empty()
    {
        let mut kind = TrackErrKind::Permanent;
        for e in errs {
            let code = e["status"]
                .as_u64()
                .or_else(|| e["extensions"]["status"].as_u64());
            match code {
                Some(401) => {
                    kind = TrackErrKind::Unauthorized;
                    break;
                }
                Some(429) => kind = TrackErrKind::RateLimited,
                Some(404) if kind == TrackErrKind::Permanent => kind = TrackErrKind::NotFound,
                Some(500..=599) if kind == TrackErrKind::Permanent => kind = TrackErrKind::Transient,
                _ => {}
            }
        }
        let msg = errs[0]["message"]
            .as_str()
            .unwrap_or("The tracker refused that");
        let safe = crate::net::redact_log(msg);
        return Err(TrackErr { kind, message: safe, retry_after_ms: None });
    }
    Ok(v["data"].clone())
}

fn read_response(res: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Value, TrackErr> {
    let res = res.map_err(|e| match e {
        ureq::Error::StatusCode(401) => TrackErr::unauthorized("Signed out. Sign in again in Settings."),
        ureq::Error::StatusCode(404) => TrackErr::not_found("Not found."),
        ureq::Error::StatusCode(429) => TrackErr::rate_limited(None, "Too many requests. Queued for retry."),
        ureq::Error::StatusCode(code @ 500..=599) => TrackErr::transient(format!("Tracker returned HTTP {code}.")),
        ureq::Error::StatusCode(code) => TrackErr::permanent(format!("Tracker returned HTTP {code}.")),
        other => TrackErr::transient(crate::net::redact_log(&other.to_string())),
    })?;
    let status = res.status().as_u16();
    let now_secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let retry_after_ms = res
        .headers()
        .get("Retry-After")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| parse_retry_after_ms(s, now_secs));
    let text = crate::net::read_string_capped(res, crate::net::DEFAULT_BODY_LIMIT).map_err(TrackErr::transient)?;
    if status == 401 {
        return Err(TrackErr::unauthorized("Signed out. Sign in again in Settings."));
    }
    if status == 404 {
        return Err(TrackErr::not_found("Not found."));
    }
    if status == 429 {
        return Err(TrackErr::rate_limited(retry_after_ms, "Too many requests. Queued for retry."));
    }
    if (500..=599).contains(&status) {
        return Err(TrackErr::transient(format!("Tracker returned HTTP {status}.")));
    }
    if !(200..400).contains(&status) {
        let detail = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| {
                v["message"]
                    .as_str()
                    .or_else(|| v["error_description"].as_str())
                    .or_else(|| v["error"].as_str())
                    .or_else(|| v["errors"].as_array().and_then(|a| a.first()).and_then(|e| e["message"].as_str()))
                    .map(|s| crate::net::redact_log(s.trim()))
            })
            .filter(|s| !s.is_empty());
        let msg = match detail {
            Some(d) => format!("Tracker returned HTTP {status}: {}", d.chars().take(180).collect::<String>()),
            None => format!("Tracker returned HTTP {status}."),
        };
        return Err(TrackErr::permanent(msg));
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).map_err(|e| TrackErr::permanent(e.to_string()))
}

fn ua() -> String {
    crate::net::user_agent(USER_AGENT)
}

fn agent() -> ureq::Agent {
    crate::net::agent(crate::net::Profile::HttpsStrict)
}

fn try_agent() -> Result<ureq::Agent, String> {
    crate::net::ensure_proxy_valid_remote()?;
    Ok(agent())
}

fn form(url: &str, fields: &[(&str, &str)]) -> Result<Value, TrackErr> {
    let ag = agent();
    read_response(crate::net::execute_with_retry(2, false, false, || {
        ag.post(url)
            .config()
            .http_status_as_error(false)
            .build()
            .send_form(fields.iter().copied())
    }))
}

fn mal_get(login: &Login, url: &str, query: &[(&str, &str)]) -> Result<Value, TrackErr> {
    let ag = agent();
    let auth = format!("Bearer {}", login.access);
    read_response(crate::net::execute_with_retry(2, true, false, || {
        ag.get(url)
            .config()
            .http_status_as_error(false)
            .build()
            .header("Authorization", &auth)
            .query_pairs(query.iter().copied())
            .call()
    }))
}

/// A JSON request with the sign-in's token.
fn call(login: &Login, method: &str, url: &str, body: Option<Value>) -> Result<Value, TrackErr> {
    let auth = format!("Bearer {}", login.access);
    let ag = agent();
    let payload = body.unwrap_or_default().to_string();
    let retry_500 = matches!(method, "GET" | "DELETE" | "PUT");
    read_response(crate::net::execute_with_retry(2, retry_500, false, || match method {
        "GET" => ag.get(url).config().http_status_as_error(false).build().header("Authorization", &auth).call(),
        "DELETE" => ag.delete(url).config().http_status_as_error(false).build().header("Authorization", &auth).call(),
        _ => if method == "PUT" { ag.put(url) } else { ag.post(url) }
            .config()
            .http_status_as_error(false)
            .build()
            .header("Authorization", &auth)
            .header("Content-Type", "application/json")
            .send(&payload),
    }))
}

fn graphql(endpoint: &str, login: &Login, query: &str, variables: Value) -> Result<Value, TrackErr> {
    let body = json!({ "query": query, "variables": variables }).to_string();
    let ag = agent();
    let auth = format!("Bearer {}", login.access);
    let v = read_response(crate::net::execute_with_retry(2, false, false, || {
        ag.post(endpoint)
            .config()
            .http_status_as_error(false)
            .build()
            .header("Authorization", &auth)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .send(&body)
    }))?;
    parse_graphql_response(v)
}

/// Validates and stores a user-supplied Bearer token for Shikimori, Bangumi, Hikka, or Comick.
pub fn token_login(tracker: i64, raw_token: &str) -> Result<Login, String> {
    let token = raw_token.trim().strip_prefix("Bearer ").unwrap_or(raw_token.trim()).trim();
    if token.is_empty() {
        return Err("Paste a valid access token first.".into());
    }
    let mut login = Login { access: token.to_string(), ..Login::default() };
    match tracker {
        SHIKIMORI => {
            let me = graphql_ua(&format!("{SHIKIMORI_API}/graphql"), &login, "query { currentUser { id nickname } }", json!({}))?;
            let u = &me["currentUser"];
            login.user = u["nickname"].as_str().unwrap_or_default().to_string();
            login.user_id = u["id"].as_str().and_then(|s| s.parse().ok()).or_else(|| u["id"].as_i64()).unwrap_or(0);
            if login.user.is_empty() && login.user_id == 0 {
                return Err("Shikimori didn't accept that token.".into());
            }
        }
        BANGUMI => {
            let me = call_ua(&login, "GET", &format!("{BANGUMI_API}/v0/me"), None)?;
            login.user = me["username"].as_str().or_else(|| me["nickname"].as_str()).unwrap_or_default().to_string();
            login.user_id = me["id"].as_i64().unwrap_or(0);
            if login.user.is_empty() {
                return Err("Bangumi didn't accept that token.".into());
            }
        }
        HIKKA => {
            let me = call_ua(&login, "GET", &format!("{HIKKA_API}/user/me"), None)?;
            login.user = me["username"].as_str().unwrap_or_default().to_string();
            if login.user.is_empty() {
                return Err("Hikka didn't accept that token.".into());
            }
        }
        COMICK => {
            let me = call_ua(&login, "GET", &format!("{COMICK_API}/me"), None)?;
            login.user = me["username"].as_str().or_else(|| me["id"].as_str()).unwrap_or_default().to_string();
            if login.user.is_empty() {
                return Err("Comick didn't accept that token.".into());
            }
        }
        _ => return Err("This tracker doesn't use token sign-in.".into()),
    }
    Ok(login)
}

/// A JSON request with User-Agent and bearer token, supporting GET, POST, PUT, PATCH, and DELETE.
fn call_ua(login: &Login, method: &str, url: &str, body: Option<Value>) -> Result<Value, TrackErr> {
    let auth = format!("Bearer {}", login.access);
    let user_agent = ua();
    let ag = agent();
    let payload = body.unwrap_or_default().to_string();
    let retry_500 = matches!(method, "GET" | "DELETE" | "PUT");
    read_response(crate::net::execute_with_retry(2, retry_500, false, || match method {
        "GET" => ag.get(url).config().http_status_as_error(false).build().header("User-Agent", &user_agent).header("Accept", "application/json").header("Authorization", &auth).call(),
        "DELETE" => ag.delete(url).config().http_status_as_error(false).build().header("User-Agent", &user_agent).header("Accept", "application/json").header("Authorization", &auth).call(),
        "PATCH" => ag.patch(url).config().http_status_as_error(false).build().header("User-Agent", &user_agent).header("Accept", "application/json").header("Authorization", &auth).header("Content-Type", "application/json").send(&payload),
        "PUT" => ag.put(url).config().http_status_as_error(false).build().header("User-Agent", &user_agent).header("Accept", "application/json").header("Authorization", &auth).header("Content-Type", "application/json").send(&payload),
        _ => ag.post(url).config().http_status_as_error(false).build().header("User-Agent", &user_agent).header("Accept", "application/json").header("Authorization", &auth).header("Content-Type", "application/json").send(&payload),
    }))
}

fn graphql_ua(endpoint: &str, login: &Login, query: &str, variables: Value) -> Result<Value, TrackErr> {
    let body = json!({ "query": query, "variables": variables }).to_string();
    let ag = agent();
    let user_agent = ua();
    let auth = format!("Bearer {}", login.access);
    let v = read_response(crate::net::execute_with_retry(2, false, false, || {
        ag.post(endpoint)
            .config()
            .http_status_as_error(false)
            .build()
            .header("User-Agent", &user_agent)
            .header("Authorization", &auth)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .send(&body)
    }))?;
    parse_graphql_response(v)
}

fn parse_id_query(query: &str) -> Option<&str> {
    let q = query.trim();
    let (prefix, rest) = q.split_at_checked(3)?;
    prefix.eq_ignore_ascii_case("id:").then(|| rest.trim()).filter(|s| !s.is_empty())
}

/// Deterministic 8-char base64url HID <-> 48-bit integer matching Mihon's `ComickUtil.kt`.
fn comick_hid_to_i64(hid: &str) -> Option<i64> {
    if hid.len() != 8 {
        return None;
    }
    let bytes = URL_SAFE_NO_PAD.decode(hid).ok()?;
    if bytes.len() != 6 {
        return None;
    }
    Some(bytes.iter().fold(0i64, |acc, &b| (acc << 8) | i64::from(b)))
}

fn comick_i64_to_hid(id: i64) -> Option<String> {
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
fn comick_media_id(hid: &str) -> Option<i64> {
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

fn comick_hid_from_url(url: &str) -> Option<&str> {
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

fn comick_resolve_hid(t: &Track) -> Option<String> {
    comick_i64_to_hid(t.media_id)
        .or_else(|| comick_hid_from_url(&t.url).map(str::to_string))
}

fn comick_status_from(s: i64) -> i64 {
    match s {
        1..=5 => s,
        6 | 7 => READING,
        _ => 5,
    }
}

fn comick_status_to(s: i64) -> i64 {
    match s {
        1..=5 => s,
        6 | 7 => READING,
        _ => 5,
    }
}

fn parse_comick_last_read(d: &Value) -> f32 {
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

fn comick_apply_entry(d: &Value, t: &mut Track) {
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

fn comick_build_push_body(t: &Track, opts: PushOpts) -> Value {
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
        map.insert("started_at".into(), json!(crate::manga::ymd_utc(t.started)));
    } else if opts.started_dirty {
        map.insert("started_at".into(), Value::Null);
    }
    if t.finished > 0 {
        map.insert("finished_at".into(), json!(crate::manga::ymd_utc(t.finished)));
    } else if opts.finished_dirty {
        map.insert("finished_at".into(), Value::Null);
    }
    Value::Object(map)
}

fn hikka_slug_id(slug: &str) -> i64 {
    let digest = Sha256::digest(slug.as_bytes());
    let mut b = [0u8; 8];
    b.copy_from_slice(&digest[..8]);
    i64::from_be_bytes(b) & i64::MAX
}

fn hikka_slug_from_url(url: &str) -> Option<&str> {
    url.split('/').nth(4).filter(|s| !s.is_empty())
}

// Search, link and update

pub fn search_page(tracker: i64, login: &Login, query: &str, page: u32, cursor: Option<&str>) -> Result<SearchPage, TrackErr> {
    let page = page.max(1);
    match tracker {
        KITSU => return kitsu_search_page(login, query, cursor),
        SHIKIMORI => return shiki_search_page(login, query, page),
        BANGUMI => return bgm_search_page(login, query, page),
        MANGAUPDATES => return mu_search_page(login, query, page),
        HIKKA => return hikka_search_page(login, query, page),
        MANGABAKA => return mb_search_page(query, page),
        COMICK => return comick_search_page(login, query, page),
        _ => {}
    }
    if tracker == MAL {
        if let Some(raw_id) = parse_id_query(query) {
            let Ok(id) = raw_id.parse::<i64>() else {
                return Ok(SearchPage { items: vec![], has_next: false, next_cursor: None });
            };
            return match mal_get(login, &format!("https://api.myanimelist.net/v2/manga/{id}"), &[("fields", "id,title,num_chapters,media_type,start_date,main_picture")]) {
                Err(e) if e.kind == TrackErrKind::NotFound => Ok(SearchPage { items: vec![], has_next: false, next_cursor: None }),
                Err(e) => Err(e),
                Ok(n) => {
                    let id = n["id"].as_i64().unwrap_or(0);
                    let items = (id > 0).then(|| Found {
                        id,
                        title: n["title"].as_str().unwrap_or_default().to_string(),
                        kind: n["media_type"].as_str().unwrap_or_default().replace('_', " "),
                        year: n["start_date"].as_str().unwrap_or_default().chars().take(4).collect(),
                        chapters: n["num_chapters"].as_i64().unwrap_or(0),
                        url: format!("https://myanimelist.net/manga/{id}"),
                        cover: n["main_picture"]["medium"].as_str().unwrap_or_default().to_string(),
                    }).into_iter().collect();
                    Ok(SearchPage { items, has_next: false, next_cursor: None })
                }
            };
        }
        // MyAnimeList refuses queries over 64 characters.
        let q: String = query.chars().take(64).collect();
        let offset = ((page - 1) * 30).to_string();
        let v = mal_get(login, "https://api.myanimelist.net/v2/manga", &[
            ("q", &q),
            ("limit", "30"),
            ("offset", &offset),
            ("nsfw", "true"),
            ("fields", "id,title,num_chapters,media_type,start_date,main_picture"),
        ])?;
        let has_next = v["paging"]["next"].as_str().is_some();
        let items = v["data"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|d| &d["node"])
            .filter(|n| !n["media_type"].as_str().unwrap_or("").contains("novel"))
            .map(|n| {
                let id = n["id"].as_i64().unwrap_or(0);
                Found {
                    id,
                    title: n["title"].as_str().unwrap_or_default().to_string(),
                    kind: n["media_type"].as_str().unwrap_or_default().replace('_', " "),
                    year: n["start_date"].as_str().unwrap_or_default().chars().take(4).collect(),
                    chapters: n["num_chapters"].as_i64().unwrap_or(0),
                    url: format!("https://myanimelist.net/manga/{id}"),
                    cover: n["main_picture"]["medium"].as_str().unwrap_or_default().to_string(),
                }
            })
            .collect();
        Ok(SearchPage { items, has_next, next_cursor: None })
    } else {
        if let Some(raw_id) = parse_id_query(query) {
            let Ok(id) = raw_id.parse::<i64>() else {
                return Ok(SearchPage { items: vec![], has_next: false, next_cursor: None });
            };
            let v = match graphql(
                ANILIST_GRAPHQL,
                login,
                "query ($id: Int) { Media(id: $id, type: MANGA) { id title { userPreferred } format chapters startDate { year } siteUrl coverImage { medium } } }",
                json!({ "id": id }),
            ) {
                Ok(v) => v,
                Err(e) if e.kind == TrackErrKind::NotFound => {
                    return Ok(SearchPage { items: vec![], has_next: false, next_cursor: None });
                }
                Err(e) => return Err(e),
            };
            let m = &v["Media"];
            let items = m.is_object().then(|| Found {
                id: m["id"].as_i64().unwrap_or(0),
                title: m["title"]["userPreferred"].as_str().unwrap_or_default().to_string(),
                kind: m["format"].as_str().unwrap_or_default().to_lowercase().replace('_', " "),
                year: m["startDate"]["year"].as_i64().map(|y| y.to_string()).unwrap_or_default(),
                chapters: m["chapters"].as_i64().unwrap_or(0),
                url: m["siteUrl"].as_str().unwrap_or_default().to_string(),
                cover: m["coverImage"]["medium"].as_str().unwrap_or_default().to_string(),
            }).into_iter().collect();
            return Ok(SearchPage { items, has_next: false, next_cursor: None });
        }
        let v = graphql(
            ANILIST_GRAPHQL,
            login,
            "query ($q: String, $page: Int) { Page(page: $page, perPage: 30) { pageInfo { hasNextPage } media(search: $q, type: MANGA, format_not_in: [NOVEL]) { id title { userPreferred } format chapters startDate { year } siteUrl coverImage { medium } } } }",
            json!({ "q": query, "page": page }),
        )?;
        let has_next = v["Page"]["pageInfo"]["hasNextPage"].as_bool().unwrap_or(false);
        let items = v["Page"]["media"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|m| Found {
                id: m["id"].as_i64().unwrap_or(0),
                title: m["title"]["userPreferred"].as_str().unwrap_or_default().to_string(),
                kind: m["format"].as_str().unwrap_or_default().to_lowercase().replace('_', " "),
                year: m["startDate"]["year"].as_i64().map(|y| y.to_string()).unwrap_or_default(),
                chapters: m["chapters"].as_i64().unwrap_or(0),
                url: m["siteUrl"].as_str().unwrap_or_default().to_string(),
                cover: m["coverImage"]["medium"].as_str().unwrap_or_default().to_string(),
            })
            .collect();
        Ok(SearchPage { items, has_next, next_cursor: None })
    }
}

/// Fetches the user's current remote entry for `t` into `t` without pushing anything.
pub fn fetch_progress(login: &Login, t: &mut Track) -> Result<Option<()>, TrackErr> {
    fetch_progress_and_extra(login, t).map(|o| o.map(|_| ()))
}

fn mal_apply_entry(v: &Value, t: &mut Track) -> Option<TrackExtra> {
    if let Some(ch) = v["num_chapters"].as_i64().filter(|&n| n > 0) {
        t.total = ch;
    }
    let s = &v["my_list_status"];
    s.is_object().then(|| {
        t.status = if s["is_rereading"].as_bool() == Some(true) { 7 } else { mal_status_from(s["status"].as_str().unwrap_or("")) };
        t.last_read = s["num_chapters_read"].as_f64().unwrap_or(0.) as f32;
        t.score = s["score"].as_f64().unwrap_or(0.) as f32;
        t.started = s["start_date"].as_str().map_or(0, ms_of);
        t.finished = s["finish_date"].as_str().map_or(0, ms_of);
        TrackExtra {
            rereads: s["num_times_reread"].as_i64(),
            notes: s["comments"].as_str().map(str::to_string),
        }
    })
}

fn mal_build_push_fields(t: &Track, opts: PushOpts, extra: Option<&TrackExtraPatch>) -> Vec<(&'static str, String)> {
    let date = |ms: i64| if ms == 0 { String::new() } else { crate::manga::ymd_utc(ms) };
    let (started, finished) = (date(t.started), date(t.finished));
    let mut fields = vec![
        ("status", mal_status_to(t.status).to_string()),
        ("is_rereading", (t.status == 7).to_string()),
        ("num_chapters_read", (t.last_read as i64).to_string()),
    ];
    if t.score > 0. || opts.score_dirty {
        fields.push(("score", (t.score.round() as i64).clamp(0, 10).to_string()));
    }
    if !started.is_empty() || opts.started_dirty {
        fields.push(("start_date", started));
    }
    if !finished.is_empty() || opts.finished_dirty {
        fields.push(("finish_date", finished));
    }
    if let Some(ex) = extra {
        if let Some(rr) = ex.rereads {
            fields.push(("num_times_reread", rr.max(0).to_string()));
        }
        if let Some(note) = &ex.notes {
            fields.push(("comments", note.clone()));
        }
    }
    fields
}

/// Fetches both `Track` fields and optional `TrackExtra` (`rereads`/`notes`).
pub fn fetch_progress_and_extra(login: &Login, t: &mut Track) -> Result<Option<TrackExtra>, TrackErr> {
    match t.tracker {
        KITSU => kitsu_entry_extra(login, t),
        SHIKIMORI => shiki_entry_extra(login, t),
        BANGUMI => bgm_entry_extra(login, t),
        MANGAUPDATES => mu_entry(login, t).map(|o| o.map(|()| TrackExtra::default())),
        HIKKA => hikka_entry_extra(login, t),
        MANGABAKA => mb_entry_extra(login, t),
        COMICK => comick_entry(login, t).map(|o| o.map(|()| TrackExtra::default())),
        MAL => {
            let v = mal_get(login, &format!("https://api.myanimelist.net/v2/manga/{}", t.media_id), &[("fields", "num_chapters,my_list_status{start_date,finish_date,num_times_reread,comments}")])?;
            Ok(mal_apply_entry(&v, t))
        }
        _ => {
            let v = graphql(
                ANILIST_GRAPHQL,
                login,
                "query ($u: Int, $m: Int) { Page { mediaList(userId: $u, type: MANGA, mediaId: $m) { id status scoreRaw: score(format: POINT_100) progress private repeat notes startedAt { year month day } completedAt { year month day } media { chapters } } } }",
                json!({ "u": login.user_id, "m": t.media_id }),
            )?;
            Ok(v["Page"]["mediaList"].as_array().and_then(|a| a.first()).map(|e| {
                t.library_id = e["id"].as_i64().unwrap_or(0);
                t.status = anilist_status_from(e["status"].as_str().unwrap_or(""));
                t.last_read = e["progress"].as_f64().unwrap_or(0.) as f32;
                t.score = e["scoreRaw"].as_f64().unwrap_or(0.) as f32;
                t.private = e["private"].as_bool().unwrap_or(false);
                t.started = fuzzy_ms(&e["startedAt"]);
                t.finished = fuzzy_ms(&e["completedAt"]);
                if let Some(ch) = e["media"]["chapters"].as_i64().filter(|&n| n > 0) {
                    t.total = ch;
                }
                TrackExtra {
                    rereads: e["repeat"].as_i64(),
                    notes: e["notes"].as_str().map(str::to_string),
                }
            }))
        }
    }
}

/// Pushes only the specified `rereads`/`notes` patch to trackers that support them.
pub fn push_extra(login: &Login, t: &mut Track, patch: &TrackExtraPatch) -> Result<(), TrackErr> {
    if patch.rereads.is_none() && patch.notes.is_none() {
        return Ok(());
    }
    match t.tracker {
        MAL => {
            let mut fields = Vec::new();
            if let Some(rr) = patch.rereads {
                fields.push(("num_times_reread", rr.max(0).to_string()));
            }
            if let Some(note) = &patch.notes {
                fields.push(("comments", note.clone()));
            }
            let refs: Vec<(&str, &str)> = fields.iter().map(|(k, v)| (*k, v.as_str())).collect();
            let url = format!("https://api.myanimelist.net/v2/manga/{}/my_list_status", t.media_id);
            let ag = agent();
            let auth = format!("Bearer {}", login.access);
            let res = crate::net::execute_with_retry(2, false, false, || {
                ag.put(&url)
                    .config()
                    .http_status_as_error(false)
                    .build()
                    .header("Authorization", &auth)
                    .send_form(refs.iter().copied())
            });
            read_response(res).map(|_| ())
        }
        ANILIST => {
            let mut vars = serde_json::Map::new();
            vars.insert("m".into(), json!(t.media_id));
            let mut args = vec!["mediaId: $m"];
            let mut decls = vec!["$m: Int"];
            if let Some(rr) = patch.rereads {
                decls.push("$repeat: Int");
                args.push("repeat: $repeat");
                vars.insert("repeat".into(), json!(rr.max(0)));
            }
            if let Some(note) = &patch.notes {
                decls.push("$notes: String");
                args.push("notes: $notes");
                vars.insert("notes".into(), json!(note));
            }
            let query = format!("mutation ({}) {{ SaveMediaListEntry({}) {{ id }} }}", decls.join(", "), args.join(", "));
            let v = graphql(ANILIST_GRAPHQL, login, &query, Value::Object(vars))?;
            t.library_id = v["SaveMediaListEntry"]["id"].as_i64().unwrap_or(t.library_id);
            Ok(())
        }
        KITSU => {
            if t.library_id == 0 {
                let _ = kitsu_entry_extra(login, t)?;
            }
            if t.library_id == 0 {
                return Err(TrackErr::permanent("Refresh first before editing Kitsu details."));
            }
            let mut input = serde_json::Map::new();
            input.insert("id".into(), json!(t.library_id.to_string()));
            let mut decls = vec!["$id: ID!"];
            let mut fields = vec!["id: $id"];
            if let Some(rr) = patch.rereads {
                decls.push("$reconsume: Int");
                fields.push("reconsumeCount: $reconsume");
                input.insert("reconsume".into(), json!(rr.max(0)));
            }
            if let Some(note) = &patch.notes {
                decls.push("$notes: String");
                fields.push("notes: $notes");
                input.insert("notes".into(), json!(note));
            }
            let query = format!(
                "mutation ({}) {{ libraryEntry {{ update(input: {{ {} }}) {{ errors {{ message }} }} }} }}",
                decls.join(", "),
                fields.join(", ")
            );
            let v = graphql(KITSU_GRAPHQL, login, &query, Value::Object(input))?;
            if let Some(m) = v["libraryEntry"]["update"]["errors"][0]["message"].as_str() {
                return Err(TrackErr::permanent(crate::net::redact_log(m)));
            }
            Ok(())
        }
        SHIKIMORI => {
            let mut ur = serde_json::Map::new();
            if let Some(rr) = patch.rereads {
                ur.insert("rewatches".into(), json!(rr.max(0)));
            }
            if let Some(note) = &patch.notes {
                ur.insert("text".into(), json!(note));
            }
            if t.library_id == 0 {
                let mut copy = t.clone();
                let _ = shiki_entry_extra(login, &mut copy)?;
                t.library_id = copy.library_id;
            }
            if t.library_id == 0 {
                return shiki_push_with_extra(login, t, Some(patch));
            }
            match call_ua(login, "PUT", &format!("{SHIKIMORI_API}/v2/user_rates/{}", t.library_id), Some(json!({ "user_rate": Value::Object(ur) }))) {
                Ok(_) => Ok(()),
                Err(e) if e.kind == TrackErrKind::NotFound => {
                    t.library_id = 0;
                    shiki_push_with_extra(login, t, Some(patch))
                }
                Err(e) => Err(e),
            }
        }
        BANGUMI => {
            if let Some(note) = &patch.notes {
                call_ua(login, "PATCH", &format!("{BANGUMI_API}/v0/users/-/collections/{}", t.media_id), Some(json!({ "comment": note }))).map(|_| ())
            } else {
                Ok(())
            }
        }
        HIKKA => hikka_push_with_extra(login, t, PushOpts::default(), Some(patch)),
        MANGABAKA => mb_push_with_extra(login, t, PushOpts::default(), Some(patch)),
        _ => Ok(()),
    }
}

/// Removes an entry from the user's remote tracker list (treating HTTP 404 as already removed).
pub fn delete_entry(login: &Login, t: &Track) -> Result<(), TrackErr> {
    let ignore_404 = |r: Result<Value, TrackErr>| match r {
        Ok(_) => Ok(()),
        Err(e) if e.kind == TrackErrKind::NotFound => Ok(()),
        Err(e) => Err(e),
    };
    match t.tracker {
        MAL => ignore_404(call(login, "DELETE", &format!("https://api.myanimelist.net/v2/manga/{}/my_list_status", t.media_id), None)),
        ANILIST => {
            let mut copy = t.clone();
            if copy.library_id == 0
                && (fetch_progress(login, &mut copy)?.is_none() || copy.library_id == 0)
            {
                return Ok(());
            }
            match graphql(
                ANILIST_GRAPHQL,
                login,
                "mutation ($id: Int) { DeleteMediaListEntry(id: $id) { deleted } }",
                json!({ "id": copy.library_id }),
            ) {
                Ok(v) if v["DeleteMediaListEntry"]["deleted"].as_bool() == Some(false) => {
                    Err(TrackErr::permanent("AniList didn't remove the entry."))
                }
                Ok(_) => Ok(()),
                Err(e) if e.kind == TrackErrKind::NotFound => Ok(()),
                Err(e) => Err(e),
            }
        }
        KITSU => {
            let mut copy = t.clone();
            if copy.library_id == 0
                && (kitsu_entry_extra(login, &mut copy)?.is_none() || copy.library_id == 0)
            {
                return Ok(());
            }
            ignore_404(call(login, "DELETE", &format!("https://kitsu.app/api/edge/library-entries/{}", copy.library_id), None))
        }
        SHIKIMORI => {
            let mut copy = t.clone();
            if copy.library_id == 0
                && (shiki_entry_extra(login, &mut copy)?.is_none() || copy.library_id == 0)
            {
                return Ok(());
            }
            ignore_404(call_ua(login, "DELETE", &format!("{SHIKIMORI_API}/v2/user_rates/{}", copy.library_id), None))
        }
        MANGAUPDATES => ignore_404(call(login, "POST", &format!("{MU}/lists/series/delete"), Some(json!([t.media_id])))),
        HIKKA => {
            let slug = hikka_slug_from_url(&t.url).ok_or_else(|| TrackErr::permanent("Missing Hikka series URL"))?;
            ignore_404(call_ua(login, "DELETE", &format!("{HIKKA_API}/read/manga/{}", encode(slug)), None))
        }
        MANGABAKA => ignore_404(call_ua(login, "DELETE", &format!("{MANGABAKA_API}/my/library/{}", t.media_id), None)),
        _ => Err(TrackErr::permanent(format!("{} doesn't support removing entries via its API. Unlink locally instead.", name(t.tracker)))),
    }
}

fn bind_into(login: &Login, t: &mut Track, read: f32) -> Result<(), TrackErr> {
    let tracker = t.tracker;
    // If a previous attempt in this bind already created a remote entry (e.g. Kitsu library_id),
    // finish pushing it directly instead of overwriting local dates/status with an incomplete server row.
    if t.library_id > 0 && tracker == KITSU {
        return push_with_opts(login, t, PushOpts::default());
    }
    // Non-404 errors must abort bind() so we never overwrite or delete existing remote entries/ratings.
    let listed = fetch_progress(login, t)?;
    if listed.is_none() {
        t.status = plan(tracker);
        if tracker == MANGAUPDATES {
            // MangaUpdates only updates series already on a list.
            call(login, "POST", &format!("{MU}/lists/series"), Some(json!([{ "series": { "id": t.media_id }, "list_id": t.status }])))?;
        }
    }
    let caught_up = advance(t, read, now_ms());
    if listed.is_none() || caught_up {
        if tracker == MANGABAKA && listed.is_none() {
            mb_add(login, t)?;
        } else {
            push_with_opts(login, t, PushOpts::default())?;
        }
    }
    Ok(())
}

/// Sends a track's status, progress, score and dates using explicit dirty flags.
pub fn push_with_opts(login: &Login, t: &mut Track, opts: PushOpts) -> Result<(), TrackErr> {
    match t.tracker {
        KITSU => return kitsu_push(login, t),
        SHIKIMORI => return shiki_push_with_extra(login, t, None),
        BANGUMI => return bgm_push_with_opts(login, t, opts, None),
        MANGAUPDATES => return mu_push_with_opts(login, t, opts),
        HIKKA => return hikka_push_with_extra(login, t, opts, None),
        MANGABAKA => return mb_push_with_extra(login, t, opts, None),
        COMICK => return comick_push_with_opts(login, t, opts),
        _ => {}
    }
    let date = |ms: i64| if ms == 0 { String::new() } else { crate::manga::ymd_utc(ms) };
    if t.tracker == MAL {
        let fields = mal_build_push_fields(t, opts, None);
        let refs: Vec<(&str, &str)> = fields.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let url = format!("https://api.myanimelist.net/v2/manga/{}/my_list_status", t.media_id);
        let ag = agent();
        let auth = format!("Bearer {}", login.access);
        let res = crate::net::execute_with_retry(2, false, false, || {
            ag.put(&url)
                .config()
                .http_status_as_error(false)
                .build()
                .header("Authorization", &auth)
                .send_form(refs.iter().copied())
        });
        read_response(res).map(|_| ())
    } else {
        let fuzzy = |ms: i64| {
            if ms == 0 {
                return json!({ "year": null, "month": null, "day": null });
            }
            let d = date(ms);
            let n = |r: std::ops::Range<usize>| d[r].parse::<i64>().ok();
            json!({ "year": n(0..4), "month": n(5..7), "day": n(8..10) })
        };
        let v = graphql(
            ANILIST_GRAPHQL,
            login,
            "mutation ($m: Int, $p: Int, $s: MediaListStatus, $private: Boolean, $score: Int, $start: FuzzyDateInput, $end: FuzzyDateInput) { SaveMediaListEntry(mediaId: $m, progress: $p, status: $s, private: $private, scoreRaw: $score, startedAt: $start, completedAt: $end) { id } }",
            json!({
                "m": t.media_id, "p": t.last_read as i64, "s": anilist_status_to(t.status), "private": t.private,
                "score": t.score.round() as i64, "start": fuzzy(t.started), "end": fuzzy(t.finished),
            }),
        )?;
        t.library_id = v["SaveMediaListEntry"]["id"].as_i64().unwrap_or(t.library_id);
        Ok(())
    }
}

// Kitsu

const KITSU_STATUSES: [(i64, &str); 5] = [(READING, "CURRENT"), (5, "PLANNED"), (COMPLETED, "COMPLETED"), (ON_HOLD, "ON_HOLD"), (DROPPED, "DROPPED")];

fn kitsu_search_page(login: &Login, query: &str, cursor: Option<&str>) -> Result<SearchPage, TrackErr> {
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
            graphql(
                KITSU_GRAPHQL,
                login,
                "query ($id: ID!) { findMangaById(id: $id) { id titles { preferred } chapterCount subtype startDate slug posterImage { views(names: \"small\") { url } original { url } } } }",
                json!({ "id": raw_id }),
            )?
        } else {
            graphql(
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
    let v = graphql(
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
fn kitsu_entry_extra(login: &Login, t: &mut Track) -> Result<Option<TrackExtra>, TrackErr> {
    let v = graphql(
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
fn kitsu_push(login: &Login, t: &mut Track) -> Result<(), TrackErr> {
    let status = KITSU_STATUSES.iter().find(|(n, _)| *n == t.status).map_or("CURRENT", |(_, s)| *s);
    // Kitsu rates 2 to 20, and null clears it.
    let rating = (t.score >= 2.).then(|| t.score.round() as i64);
    let fail = |v: &Value, op: &str| {
        v["libraryEntry"][op]["errors"][0]["message"]
            .as_str()
            .map(|m| Err(TrackErr::permanent(crate::net::redact_log(m))))
    };
    if t.library_id == 0 {
        let v = graphql(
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
    let iso = |ms: i64| if ms == 0 { Value::Null } else { json!(format!("{}T00:00:00Z", crate::manga::ymd_utc(ms))) };
    let v = graphql(
        KITSU_GRAPHQL,
        login,
        "mutation ($id: ID!, $s: LibraryEntryStatusEnum!, $p: Int!, $private: Boolean!, $r: Int, $start: ISO8601DateTime, $end: ISO8601DateTime) { libraryEntry { update(input: { id: $id, status: $s, progress: $p, private: $private, rating: $r, startedAt: $start, finishedAt: $end }) { errors { message } } } }",
        json!({ "id": t.library_id.to_string(), "s": status, "p": t.last_read as i64, "private": t.private, "r": rating, "start": iso(t.started), "end": iso(t.finished) }),
    )?;
    fail(&v, "update").unwrap_or(Ok(()))
}

// MangaUpdates

fn mu_search_page(login: &Login, query: &str, page: u32) -> Result<SearchPage, TrackErr> {
    if let Some(raw_id) = parse_id_query(query) {
        let Ok(id) = raw_id.parse::<i64>() else {
            return Ok(SearchPage { items: vec![], has_next: false, next_cursor: None });
        };
        return match call(login, "GET", &format!("{MU}/series/{id}"), None) {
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
    let v = call(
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
enum MuRatingOp {
    Put(f64),
    Delete,
}

fn mu_rating_action(score: f32, score_dirty: bool) -> Option<MuRatingOp> {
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

fn mu_rating_from_result(res: Result<Value, TrackErr>) -> Result<Option<f32>, TrackErr> {
    match res {
        Err(e) if e.kind == TrackErrKind::NotFound => Ok(None),
        Err(e) => Err(e),
        Ok(v) => Ok(v["rating"].as_f64().map(|r| r as f32)),
    }
}

/// Fills `t` from your MangaUpdates lists. A 404 counts as not listed; transport/auth errors bubble up.
fn mu_entry(login: &Login, t: &mut Track) -> Result<Option<()>, TrackErr> {
    let v = match call(login, "GET", &format!("{MU}/lists/series/{}", t.media_id), None) {
        Err(e) if e.kind == TrackErrKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
        Ok(v) => v,
    };
    t.status = v["list_id"].as_i64().unwrap_or(0);
    t.last_read = v["status"]["chapter"].as_f64().unwrap_or(0.) as f32;
    // Preserve fetch state: only a 404 means "unrated"; GET failures bubble up instead of becoming 0.0.
    let rating: Option<f32> = mu_rating_from_result(call(login, "GET", &format!("{MU}/series/{}/rating", t.media_id), None))?;
    t.score = rating.unwrap_or(0.);
    Ok(Some(()))
}

fn mu_push_with_opts(login: &Login, t: &mut Track, opts: PushOpts) -> Result<(), TrackErr> {
    let entry = json!([{ "series": { "id": t.media_id }, "list_id": t.status, "status": { "chapter": t.last_read as i64 } }]);
    call(login, "POST", &format!("{MU}/lists/series/update"), Some(entry))?;
    let url = format!("{MU}/series/{}/rating", t.media_id);
    match mu_rating_action(t.score, opts.score_dirty) {
        Some(MuRatingOp::Put(rating)) => {
            call(login, "PUT", &url, Some(json!({ "rating": rating })))?;
        }
        Some(MuRatingOp::Delete) => match call(login, "DELETE", &url, None) {
            Ok(_) => {}
            Err(e) if e.kind == TrackErrKind::NotFound => {}
            Err(e) => return Err(e),
        },
        None => {}
    }
    Ok(())
}

/// MangaUpdates titles come HTML-escaped.
fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"").replace("&#039;", "'").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

// MangaBaka

const MB_STATUSES: [(i64, &str); 7] = [
    (READING, "reading"),
    (COMPLETED, "completed"),
    (ON_HOLD, "paused"),
    (DROPPED, "dropped"),
    (5, "plan_to_read"),
    (6, "rereading"),
    (7, "considering"),
];

fn mb_status_from(s: &str) -> i64 {
    MB_STATUSES.iter().find(|(_, name)| *name == s).map_or(5, |(id, _)| *id)
}

fn mb_status_to(s: i64) -> &'static str {
    MB_STATUSES.iter().find(|(id, _)| *id == s).map_or("reading", |(_, name)| *name)
}

fn mb_get(login: Option<&Login>, url: &str, query: &[(&str, &str)]) -> Result<Value, TrackErr> {
    let ag = agent();
    let user_agent = ua();
    let auth = login.map(|l| format!("Bearer {}", l.access));
    read_response(crate::net::execute_with_retry(2, true, false, || {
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

fn mb_found(m: &Value) -> Found {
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

fn mb_search_page(query: &str, page: u32) -> Result<SearchPage, TrackErr> {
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
fn mb_entry_extra(login: &Login, t: &mut Track) -> Result<Option<TrackExtra>, TrackErr> {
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

fn mb_build_push_body(existing: Option<&Value>, t: &Track, opts: PushOpts, extra: Option<&TrackExtraPatch>) -> Value {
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
        map.insert("start_date".into(), json!(crate::manga::ymd_utc(t.started)));
    } else if opts.started_dirty {
        map.insert("start_date".into(), Value::Null);
    } else if let Some(d) = existing.and_then(|e| e.get("start_date")).filter(|v| !v.is_null()) {
        map.insert("start_date".into(), d.clone());
    }
    if t.finished > 0 {
        map.insert("finish_date".into(), json!(crate::manga::ymd_utc(t.finished)));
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
fn mb_body(t: &Track, include_nulls: bool) -> Value {
    let opts = if include_nulls {
        PushOpts { score_dirty: true, private_dirty: true, started_dirty: true, finished_dirty: true }
    } else {
        PushOpts::default()
    };
    let dummy_existing = include_nulls.then(|| json!({}));
    mb_build_push_body(dummy_existing.as_ref(), t, opts, None)
}

fn mb_add(login: &Login, t: &Track) -> Result<(), TrackErr> {
    if login.access.trim().is_empty() {
        return Err(TrackErr::unauthorized("MangaBaka signed you out. Sign in again in Settings."));
    }
    let url = format!("{MANGABAKA_API}/my/library/{}", t.media_id);
    call_ua(login, "POST", &url, Some(mb_build_push_body(None, t, PushOpts::default(), None))).map(|_| ())
}

fn mb_push_with_extra(login: &Login, t: &mut Track, opts: PushOpts, extra: Option<&TrackExtraPatch>) -> Result<(), TrackErr> {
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
        None => call_ua(login, "POST", &url, Some(body)).map(|_| ()),
        Some(_) => match call_ua(login, "PUT", &url, Some(body.clone())) {
            Err(e) if e.kind == TrackErrKind::NotFound => call_ua(login, "POST", &url, Some(body)).map(|_| ()),
            other => other.map(|_| ()),
        },
    }
}

// Shikimori (GraphQL search/read + REST v2 user_rates write)

fn shiki_parse_id(raw: &str) -> Option<String> {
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

fn shiki_found(m: &Value) -> Found {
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

fn shiki_search_page(login: &Login, query: &str, page: u32) -> Result<SearchPage, TrackErr> {
    let v = if let Some(raw_id) = parse_id_query(query) {
        let Some(id) = shiki_parse_id(raw_id) else {
            return Ok(SearchPage { items: vec![], has_next: false, next_cursor: None });
        };
        let v = graphql_ua(
            &format!("{SHIKIMORI_API}/graphql"),
            login,
            "query ($ids: String!) { mangas(ids: $ids, limit: 1, kind: \"!light_novel,!novel\") { id name chapters kind poster { mainUrl } url airedOn { date } } }",
            json!({ "ids": id }),
        )?;
        let items = v["mangas"].as_array().into_iter().flatten().map(shiki_found).collect();
        return Ok(SearchPage { items, has_next: false, next_cursor: None });
    } else {
        graphql_ua(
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

fn shiki_apply_entry(m: &Value, t: &mut Track) -> Option<TrackExtra> {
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

fn shiki_entry_extra(login: &Login, t: &mut Track) -> Result<Option<TrackExtra>, TrackErr> {
    let v = graphql_ua(
        &format!("{SHIKIMORI_API}/graphql"),
        login,
        "query ($id: String!) { mangas(ids: $id, limit: 1) { id chapters url userRate { id chapters status score rewatches text createdAt updatedAt } } }",
        json!({ "id": t.media_id.to_string() }),
    )?;
    let Some(m) = v["mangas"].as_array().and_then(|a| a.first()) else { return Ok(None) };
    Ok(shiki_apply_entry(m, t))
}

fn shiki_push_with_extra(login: &Login, t: &mut Track, extra: Option<&TrackExtraPatch>) -> Result<(), TrackErr> {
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
        match call_ua(login, "PUT", &format!("{SHIKIMORI_API}/v2/user_rates/{}", t.library_id), Some(build_rate(false))) {
            Ok(_) => return Ok(()),
            Err(e) if e.kind == TrackErrKind::NotFound => {
                t.library_id = 0;
            }
            Err(e) => return Err(e),
        }
    }
    let v = call_ua(login, "POST", &format!("{SHIKIMORI_API}/v2/user_rates"), Some(build_rate(true)))?;
    t.library_id = v["id"].as_str().and_then(|s| s.parse().ok()).or_else(|| v["id"].as_i64()).unwrap_or(t.library_id);
    Ok(())
}

// Bangumi (v0 REST API)

fn bgm_is_manga_subject(m: &Value) -> bool {
    let is_book = m["type"].as_i64().is_none_or(|t| t == 1);
    let plat_ok = m["platform"].as_str().is_none_or(|p| p.is_empty() || p == "漫画");
    is_book && plat_ok
}

fn bgm_found(m: &Value) -> Found {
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

fn bgm_search_page(login: &Login, query: &str, page: u32) -> Result<SearchPage, TrackErr> {
    if let Some(raw_id) = parse_id_query(query) {
        let Ok(id) = raw_id.parse::<i64>() else {
            return Ok(SearchPage { items: vec![], has_next: false, next_cursor: None });
        };
        return match call_ua(login, "GET", &format!("{BANGUMI_API}/v0/subjects/{id}"), None) {
            Err(e) if e.kind == TrackErrKind::NotFound => Ok(SearchPage { items: vec![], has_next: false, next_cursor: None }),
            Err(e) => Err(e),
            Ok(v) if bgm_is_manga_subject(&v) => Ok(SearchPage { items: vec![bgm_found(&v)], has_next: false, next_cursor: None }),
            Ok(_) => Ok(SearchPage { items: vec![], has_next: false, next_cursor: None }),
        };
    }
    let offset = (page - 1) * 20;
    let v = call_ua(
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

fn bgm_entry_extra(login: &Login, t: &mut Track) -> Result<Option<TrackExtra>, TrackErr> {
    let user = encode(&login.user);
    let v = match call_ua(login, "GET", &format!("{BANGUMI_API}/v0/users/{user}/collections/{}", t.media_id), None) {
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

fn bgm_build_push_body(t: &Track, opts: PushOpts, comment: Option<&str>) -> Value {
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

fn bgm_push_with_opts(login: &Login, t: &mut Track, opts: PushOpts, comment: Option<&str>) -> Result<(), TrackErr> {
    let body = bgm_build_push_body(t, opts, comment);
    call_ua(login, "POST", &format!("{BANGUMI_API}/v0/users/-/collections/{}", t.media_id), Some(body)).map(|_| ())
}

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

fn hikka_search_page(login: &Login, query: &str, page: u32) -> Result<SearchPage, TrackErr> {
    if let Some(slug) = parse_id_query(query) {
        return match call_ua(login, "GET", &format!("{HIKKA_API}/manga/{}", encode(slug)), None) {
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
    let v = call_ua(login, "POST", &format!("{HIKKA_API}/manga?page={page}&size=30"), Some(body))?;
    let items: Vec<Found> = v["list"].as_array().into_iter().flatten().map(hikka_found).collect();
    let has_next = v["pagination"]["page"]
        .as_u64()
        .zip(v["pagination"]["pages"].as_u64())
        .map_or_else(|| items.len() >= 30, |(cur, pages)| cur < pages);
    Ok(SearchPage { items, has_next, next_cursor: None })
}

fn hikka_get_raw(login: &Login, slug: &str) -> Result<Option<Value>, TrackErr> {
    match call_ua(login, "GET", &format!("{HIKKA_API}/read/manga/{}", encode(slug)), None) {
        Err(e) if e.kind == TrackErrKind::NotFound => Ok(None),
        Err(e) => Err(e),
        Ok(v) => Ok(Some(v)),
    }
}

fn hikka_apply_entry(v: &Value, t: &mut Track) {
    t.status = hikka_status_from(v["status"].as_str().unwrap_or(""));
    t.last_read = v["chapters"].as_f64().unwrap_or(0.) as f32;
    t.score = v["score"].as_f64().unwrap_or(0.) as f32;
    t.started = v["start_date"].as_i64().unwrap_or(0).saturating_mul(1000);
    t.finished = v["end_date"].as_i64().unwrap_or(0).saturating_mul(1000);
    if let Some(priv_flag) = v["private"].as_bool() {
        t.private = priv_flag;
    }
}

fn hikka_build_push_body(existing: Option<&Value>, t: &Track, opts: PushOpts) -> Value {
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

fn hikka_entry_extra(login: &Login, t: &mut Track) -> Result<Option<TrackExtra>, TrackErr> {
    let Some(slug) = hikka_slug_from_url(&t.url) else { return Ok(None) };
    let Some(v) = hikka_get_raw(login, slug)? else { return Ok(None) };
    hikka_apply_entry(&v, t);
    Ok(Some(TrackExtra {
        rereads: v["rereads"].as_i64(),
        notes: v["note"].as_str().map(str::to_string),
    }))
}

fn hikka_push_with_extra(login: &Login, t: &mut Track, opts: PushOpts, extra: Option<&TrackExtraPatch>) -> Result<(), TrackErr> {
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
    call_ua(login, "PUT", &format!("{HIKKA_API}/read/manga/{}", encode(slug)), Some(body)).map(|_| ())
}

// Comick (integrations/v1 REST API)

fn comick_found(m: &Value) -> Option<Found> {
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

fn comick_search_page(login: &Login, query: &str, page: u32) -> Result<SearchPage, TrackErr> {
    if let Some(hid) = parse_id_query(query) {
        return match call_ua(login, "GET", &format!("{COMICK_API}/titles/{}", encode(hid)), None) {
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
    let ag = agent();
    let user_agent = ua();
    let auth = format!("Bearer {}", login.access);
    let page_str = page.to_string();
    let v = read_response(crate::net::execute_with_retry(2, true, false, || {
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

fn comick_entry(login: &Login, t: &mut Track) -> Result<Option<()>, TrackErr> {
    let Some(hid) = comick_resolve_hid(t) else { return Ok(None) };
    let v = match call_ua(login, "GET", &format!("{COMICK_API}/me/library/{}", encode(&hid)), None) {
        Err(e) if e.kind == TrackErrKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
        Ok(v) => v,
    };
    let d = &v["data"];
    Ok(d.is_object().then(|| comick_apply_entry(d, t)))
}

fn comick_push_with_opts(login: &Login, t: &mut Track, opts: PushOpts) -> Result<(), TrackErr> {
    let hid = comick_resolve_hid(t).ok_or_else(|| TrackErr::permanent("Invalid Comick series ID"))?;
    let body = comick_build_push_body(t, opts);
    let url = format!("{COMICK_API}/me/library/{}", encode(&hid));
    match call_ua(login, "PATCH", &url, Some(body.clone())) {
        Err(e) if e.kind == TrackErrKind::NotFound => call_ua(login, "PUT", &url, Some(body)).map(|_| ()),
        other => other.map(|_| ()),
    }
}

fn mal_status_from(s: &str) -> i64 {
    match s {
        "reading" => READING,
        "completed" => COMPLETED,
        "on_hold" => ON_HOLD,
        "dropped" => DROPPED,
        _ => plan(MAL),
    }
}

fn mal_status_to(s: i64) -> &'static str {
    match s {
        COMPLETED => "completed",
        ON_HOLD => "on_hold",
        DROPPED => "dropped",
        6 => "plan_to_read",
        _ => "reading",
    }
}

fn anilist_status_from(s: &str) -> i64 {
    match s {
        "CURRENT" => READING,
        "COMPLETED" => COMPLETED,
        "PAUSED" => ON_HOLD,
        "DROPPED" => DROPPED,
        "REPEATING" => 6,
        _ => 5,
    }
}

fn anilist_status_to(s: i64) -> &'static str {
    match s {
        COMPLETED => "COMPLETED",
        ON_HOLD => "PAUSED",
        DROPPED => "DROPPED",
        5 => "PLANNING",
        6 => "REPEATING",
        _ => "CURRENT",
    }
}

/// Days since 1970 for a civil date (Howard Hinnant's days_from_civil).
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// "2024-05-01", "2024-05" or "2024" to epoch ms.
fn ms_of(s: &str) -> i64 {
    let mut parts = s.split('-').map(|p| p.parse::<i64>().ok());
    match (parts.next().flatten(), parts.next().flatten().unwrap_or(1), parts.next().flatten().unwrap_or(1)) {
        (Some(y), m, d) if (1900..=2100).contains(&y) => days(y, m.clamp(1, 12), d.clamp(1, 31)) * 86_400_000,
        _ => 0,
    }
}

fn fuzzy_ms(v: &Value) -> i64 {
    match v["year"].as_i64() {
        Some(y) => days(y, v["month"].as_i64().unwrap_or(1), v["day"].as_i64().unwrap_or(1)) * 86_400_000,
        None => 0,
    }
}

static MD_RENEWING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static MD_LAST_ATTEMPT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// RAII guard preventing overlapping MangaDex refresh-token rotations across startup, scheduler, and manual clicks.
pub struct MangaDexRenewGuard;

impl Drop for MangaDexRenewGuard {
    fn drop(&mut self) {
        MD_RENEWING.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Attempts to start a MangaDex token refresh; if `respect_backoff` is true, enforces a 5m cooldown after the last attempt.
pub fn try_begin_mangadex_renew(now: i64, respect_backoff: bool) -> Option<MangaDexRenewGuard> {
    if respect_backoff {
        let last = MD_LAST_ATTEMPT.load(std::sync::atomic::Ordering::Relaxed);
        if last != 0 && now >= last && now - last < 5 * 60_000 {
            return None;
        }
    }
    if MD_RENEWING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return None;
    }
    MD_LAST_ATTEMPT.store(now, std::sync::atomic::Ordering::Relaxed);
    Some(MangaDexRenewGuard)
}

/// Auto-renews a MangaDex OAuth access token using a user-supplied personal refresh token.
/// Returns `(access_token, new_refresh_token, expires_epoch_ms)`.
pub fn refresh_mangadex_auth(refresh_token: &str) -> Result<(String, String, i64), String> {
    let ag = agent();
    refresh_mangadex_auth_at(
        &ag,
        "https://auth.mangadex.org/realms/mangadex/protocol/openid-connect/token",
        refresh_token,
    )
}

pub(crate) fn refresh_mangadex_auth_at(ag: &ureq::Agent, endpoint: &str, refresh_token: &str) -> Result<(String, String, i64), String> {
    let rt = refresh_token.trim();
    if rt.is_empty() {
        return Err("Enter a MangaDex refresh token first.".into());
    }
    if rt.bytes().any(|b| b < b' ' || b == 0x7f) {
        return Err("MangaDex refresh token contains invalid control characters.".into());
    }
    let form = [("grant_type", "refresh_token"), ("refresh_token", rt), ("client_id", "personal-client")];
    let res = crate::net::execute_with_retry_for(endpoint, 2, false, false, || {
        ag.post(endpoint)
            .config()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(15)))
            .build()
            .header("User-Agent", ua())
            .send_form(form)
    })
    .map_err(|e| format!("MangaDex auth renewal failed: {}", crate::net::redact_log(&e.to_string().replace(rt, "[redacted]"))))?;
    let status = res.status().as_u16();
    let text = crate::net::read_string_capped(res, 1024 * 1024)
        .map_err(|e| crate::net::redact_log(&e.replace(rt, "[redacted]")))?;
    let parsed: Result<Value, _> = serde_json::from_str(&text);
    if !(200..300).contains(&status) {
        let detail = parsed
            .ok()
            .and_then(|v| {
                let desc = v["error_description"].as_str().map(str::trim).filter(|s| !s.is_empty());
                let code = v["error"].as_str().map(str::trim).filter(|s| !s.is_empty());
                match (code, desc) {
                    (Some(c), Some(d)) => Some(format!("{c}: {d}")),
                    (None, Some(d)) => Some(d.to_owned()),
                    (Some(c), None) => Some(c.to_owned()),
                    (None, None) => None,
                }
            });
        return match detail {
            Some(d) => Err(format!("MangaDex auth error (HTTP {status}): {}", crate::net::redact_log(&d.replace(rt, "[redacted]")))),
            None => Err(format!("MangaDex auth returned HTTP {status}")),
        };
    }
    let val = parsed.map_err(|e| format!("MangaDex auth returned invalid JSON: {}", crate::net::redact_log(&e.to_string().replace(rt, "[redacted]"))))?;
    let access = val["access_token"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("MangaDex response omitted access_token")?;
    if access.bytes().any(|b| b <= b' ' || b == 0x7f) {
        return Err("MangaDex returned an invalid access_token.".into());
    }
    let access = access.to_string();
    let new_rt = val["refresh_token"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.bytes().any(|b| b <= b' ' || b == 0x7f))
        .unwrap_or(rt)
        .to_string();
    let expires_in = val["expires_in"]
        .as_i64()
        .or_else(|| val["expires_in"].as_f64().filter(|f| f.is_finite()).map(|f| f as i64))
        .or_else(|| val["expires_in"].as_str().and_then(|s| s.trim().parse::<i64>().ok()))
        .unwrap_or(900)
        .clamp(60, 86_400 * 30);
    Ok((access, new_rt, now_ms().saturating_add(expires_in.saturating_mul(1000))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mangadex_auth_renew_parses_success_and_oauth_errors() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = std::thread::spawn(move || {
            let responses = [
                ("200 OK", r#"{"access_token":"acc_123","refresh_token":"rt_rotated","expires_in":900}"#),
                ("400 Bad Request", r#"{"error":"invalid_grant","error_description":"Token is not active"}"#),
                ("500 Internal Server Error", "<html>bad gateway</html>"),
                ("200 OK", "not-json"),
            ];
            for (status, body) in responses {
                let (mut s, _) = listener.accept().unwrap();
                s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
                let mut buf = Vec::new();
                let mut tmp = [0u8; 2048];
                let head_end;
                loop {
                    let n = s.read(&mut tmp).unwrap();
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        head_end = p + 4;
                        break;
                    }
                }
                let head = String::from_utf8_lossy(&buf[..head_end]);
                let content_len = head
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.trim().eq_ignore_ascii_case("content-length").then(|| v.trim().parse::<usize>().ok())?
                    })
                    .unwrap_or(0);
                let mut have = buf.len() - head_end;
                while have < content_len {
                    let n = s.read(&mut tmp).unwrap();
                    if n == 0 {
                        break;
                    }
                    have += n;
                }
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                s.write_all(resp.as_bytes()).unwrap();
            }
        });
        let ag = crate::net::agent(crate::net::Profile::Default);
        let ep = format!("http://127.0.0.1:{}/token", addr.port());
        let (acc, new_rt, exp) = refresh_mangadex_auth_at(&ag, &ep, "old_rt").unwrap();
        assert_eq!(acc, "acc_123");
        assert_eq!(new_rt, "rt_rotated");
        assert!(exp > now_ms() + 60_000);

        let err_oauth = refresh_mangadex_auth_at(&ag, &ep, "expired_rt").unwrap_err();
        assert!(err_oauth.contains("HTTP 400") && err_oauth.contains("invalid_grant") && err_oauth.contains("not active"), "got: {err_oauth}");

        let err_500 = refresh_mangadex_auth_at(&ag, &ep, "rt").unwrap_err();
        assert!(err_500.contains("HTTP 500"), "got: {err_500}");

        let err_json = refresh_mangadex_auth_at(&ag, &ep, "rt").unwrap_err();
        assert!(err_json.contains("invalid JSON"), "got: {err_json}");

        srv.join().unwrap();
    }

    #[test]
    fn dates_round_trip() {
        assert_eq!(ms_of("2000-02-29"), 951_782_400_000);
        assert_eq!(crate::manga::ymd_utc(ms_of("2025-11-17")), "2025-11-17");
        assert_eq!(fuzzy_ms(&json!({ "year": 2025, "month": 11, "day": 17 })), ms_of("2025-11-17"));
        assert_eq!(fuzzy_ms(&json!({ "year": null })), 0);
    }

    #[test]
    fn selected_chip_handles_empty_single_and_nan_scores() {
        assert_eq!(ScoreScale::Chips(vec![]).selected_chip(ANILIST, 80.), 0);
        assert_eq!(ScoreScale::Chips(vec![("–", 0.)]).selected_chip(ANILIST, 80.), 0);
        assert_eq!(ScoreScale::Chips(vec![("–", 0.), ("10", 10.)]).selected_chip(ANILIST, f32::NAN), 0);
    }

    #[test]
    fn reading_moves_tracks_like_mihon() {
        let mut t = Track { tracker: MAL, status: 6, total: 10, ..Track::default() };
        assert!(advance(&mut t, 3., 100));
        assert_eq!((t.status, t.last_read, t.started), (READING, 3., 100));
        assert!(!advance(&mut t, 2., 200), "never moves back");
        assert!(advance(&mut t, 10., 300));
        assert_eq!((t.status, t.finished), (COMPLETED, 300));
        assert_eq!(score_scale(ANILIST, "POINT_10").selected_chip(ANILIST, 80.), 8);
        assert_eq!(score_scale(KITSU, "regular").selected_chip(KITSU, 14.), 7);
    }

    #[test]
    fn mangaupdates_counts_lists_from_zero() {
        // Wish list is 1 and reading is 0 there.
        let mut t = Track { tracker: MANGAUPDATES, status: 1, ..Track::default() };
        assert!(advance(&mut t, 2., 100));
        assert_eq!((t.status, t.started), (0, 100));
        assert_eq!(statuses(MANGAUPDATES).len(), 5, "no rereading");
        assert_eq!(unescape("Kaguya-sama: Love Is War &amp; &quot;More&quot;"), "Kaguya-sama: Love Is War & \"More\"");
    }

    #[test]
    fn pkce_s256_matches_rfc_7636() {
        // RFC 7636 Appendix B test vector.
        assert_eq!(
            pkce_s256("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn mangabaka_statuses_scores_and_payloads() {
        assert!(configured(MANGABAKA));
        assert_eq!(statuses(MANGABAKA).len(), 7);
        for (id, name) in MB_STATUSES {
            assert_eq!(mb_status_from(name), id);
            assert_eq!(mb_status_to(id), name);
        }

        let mut t = Track { tracker: MANGABAKA, status: 7, total: 10, ..Track::default() };
        assert!(advance(&mut t, 2.5, 100));
        assert_eq!((t.status, t.last_read, t.started), (READING, 2.5, 100));
        t.score = 90.;
        assert_eq!(score_scale(MANGABAKA, "10").selected_chip(MANGABAKA, t.score), 9);

        let create = mb_body(&Track { tracker: MANGABAKA, status: 5, ..Track::default() }, false);
        assert_eq!(create, json!({ "state": "plan_to_read", "is_private": false }));

        let update = mb_body(&Track { tracker: MANGABAKA, status: 5, ..Track::default() }, true);
        assert_eq!(update["rating"], Value::Null);
        assert_eq!(update["progress_chapter"], Value::Null);
        assert_eq!(update["start_date"], Value::Null);
        assert_eq!(update["finish_date"], Value::Null);

        let populated = mb_body(&t, true);
        assert_eq!(populated["state"], "reading");
        assert_eq!(populated["progress_chapter"], 2.5);
        assert_eq!(populated["rating"], 90);

        let found = mb_found(&json!({
            "id": 377,
            "title": "ONE PIECE",
            "type": "manga",
            "total_chapters": "1200",
            "published": { "start_date": "1997-07-22" },
            "canonical_url": "https://mangabaka.org/manga/377/ONE-PIECE"
        }));
        assert_eq!((found.id, found.chapters, found.year.as_str(), found.url.as_str()), (377, 1200, "1997", "https://mangabaka.org/manga/377/ONE-PIECE"));

        let (url, state, verifier) = login_url(MANGABAKA).unwrap();
        assert!(url.starts_with("https://mangabaka.org/auth/oauth2/authorize?"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains(&format!("code_challenge={}", pkce_s256(&verifier))));
        assert!(url.contains(&format!("state={state}")));
        assert!(url.contains(&encode(&redirect(MANGABAKA))));
    }

    #[test]
    fn score_scales_match_each_tracker_and_preference() {
        // MyAnimeList: fixed 0..=10 integer chips.
        let mal = score_scale(MAL, "");
        assert!(matches!(&mal, ScoreScale::Chips(o) if o.len() == 11 && o[10] == ("10", 10.)));
        assert_eq!(mal.selected_chip(MAL, 0.), 0);
        assert_eq!(mal.selected_chip(MAL, 8.), 8);

        // AniList: POINT_100, POINT_10_DECIMAL, POINT_10, POINT_5, POINT_3.
        let al100 = score_scale(ANILIST, "POINT_100");
        assert_eq!(al100.format_range(0.), "");
        assert_eq!(al100.format_range(87.), "87");
        assert_eq!(al100.parse_range("87"), Some(87.));
        assert_eq!(al100.parse_range("150"), Some(100.));
        assert_eq!(al100.parse_range(""), Some(0.));
        assert_eq!(al100.parse_range("0"), Some(0.));
        assert_eq!(al100.parse_range("nope"), None);
        assert_eq!(al100.step_range(0., 1), 1.);
        assert_eq!(al100.step_range(1., -1), 0.);
        assert_eq!(al100.step_range(100., 1), 100.);

        let al10d = score_scale(ANILIST, "POINT_10_DECIMAL");
        assert_eq!(al10d.format_range(85.), "8.5");
        assert_eq!(al10d.format_range(1.), "0.1");
        assert_eq!(al10d.parse_range("8.5"), Some(85.));
        assert_eq!(al10d.parse_range("8.56"), Some(86.));
        assert_eq!(al10d.parse_range("0.0"), Some(0.));
        assert_eq!(al10d.step_range(0., 1), 1.);
        assert_eq!(al10d.step_range(85., 1), 86.);
        assert_eq!(al10d.step_range(1., -1), 0.);

        let al5 = score_scale(ANILIST, "POINT_5");
        assert_eq!(al5.selected_chip(ANILIST, 0.), 0);
        assert_eq!(al5.selected_chip(ANILIST, 1.), 1);
        assert_eq!(al5.selected_chip(ANILIST, 29.), 1);
        assert_eq!(al5.selected_chip(ANILIST, 30.), 2);
        assert_eq!(al5.selected_chip(ANILIST, 50.), 3);
        assert_eq!(al5.selected_chip(ANILIST, 70.), 4);
        assert_eq!(al5.selected_chip(ANILIST, 90.), 5);
        assert_eq!(al5.selected_chip(ANILIST, 100.), 5);

        let al3 = score_scale(ANILIST, "POINT_3");
        assert_eq!(al3.selected_chip(ANILIST, 0.), 0);
        assert_eq!(al3.selected_chip(ANILIST, 35.), 1);
        assert_eq!(al3.selected_chip(ANILIST, 36.), 2);
        assert_eq!(al3.selected_chip(ANILIST, 60.), 2);
        assert_eq!(al3.selected_chip(ANILIST, 61.), 3);

        let al10 = score_scale(ANILIST, "");
        assert_eq!(al10.selected_chip(ANILIST, 0.), 0);
        assert_eq!(al10.selected_chip(ANILIST, 5.), 1);
        assert_eq!(al10.selected_chip(ANILIST, 80.), 8);

        // Kitsu: simple (round-down), regular (half-star round-down), advanced (0.5 steps on 1..10, stored 2..20).
        let ks = score_scale(KITSU, "SIMPLE");
        assert_eq!(ks.selected_chip(KITSU, 0.), 0);
        assert_eq!(ks.selected_chip(KITSU, 1.), 0);
        assert_eq!(ks.selected_chip(KITSU, 7.), 1);
        assert_eq!(ks.selected_chip(KITSU, 8.), 2);
        assert_eq!(ks.selected_chip(KITSU, 13.), 2);
        assert_eq!(ks.selected_chip(KITSU, 14.), 3);
        assert_eq!(ks.selected_chip(KITSU, 20.), 4);

        let kr = score_scale(KITSU, "regular");
        assert_eq!(kr.selected_chip(KITSU, 0.), 0);
        assert_eq!(kr.selected_chip(KITSU, 2.), 1);
        assert_eq!(kr.selected_chip(KITSU, 3.), 1);
        assert_eq!(kr.selected_chip(KITSU, 15.), 7);
        assert_eq!(kr.selected_chip(KITSU, 20.), 10);

        let ka = score_scale(KITSU, "advanced");
        assert_eq!(ka.format_range(15.), "7.5");
        assert_eq!(ka.parse_range("7.5"), Some(15.));
        assert_eq!(ka.parse_range("7.3"), Some(15.));
        assert_eq!(ka.parse_range("7.2"), Some(14.));
        assert_eq!(ka.parse_range("0.5"), Some(2.));
        assert_eq!(ka.step_range(0., 1), 2.);
        assert_eq!(ka.step_range(2., -1), 0.);
        assert_eq!(ka.step_range(14., 1), 15.);
        assert_eq!(ka.step_range(20., 1), 20.);

        // MangaUpdates: 1.0..=10.0 in 0.1 steps.
        let mu = score_scale(MANGAUPDATES, "");
        assert_eq!(mu.format_range(8.6), "8.6");
        assert_eq!(mu.parse_range("8.64"), Some(8.6));
        assert_eq!(mu.parse_range("8.66"), Some(8.7));
        assert_eq!(mu.parse_range("0.4"), Some(1.0));
        assert_eq!(mu.step_range(0., 1), 1.0);
        assert_eq!(mu.step_range(1.0, -1), 0.);
        assert_eq!(mu.step_range(8.6, 1), 8.7);

        // MangaBaka: rating_steps 1, 5, 10, 20, 25.
        let mb1 = score_scale(MANGABAKA, "1");
        assert_eq!(mb1.parse_range("73"), Some(73.));
        let mb5 = score_scale(MANGABAKA, "5");
        assert_eq!(mb5.parse_range("83"), Some(85.));
        assert_eq!(mb5.parse_range("82"), Some(80.));
        assert_eq!(mb5.step_range(0., 1), 5.);
        assert_eq!(mb5.step_range(5., -1), 0.);
        assert_eq!(mb5.step_range(80., 1), 85.);
        let mb20 = score_scale(MANGABAKA, "20");
        assert!(matches!(&mb20, ScoreScale::Chips(o) if o.len() == 6));
        assert_eq!(mb20.selected_chip(MANGABAKA, 55.), 3);
        let mb25 = score_scale(MANGABAKA, "25");
        assert!(matches!(&mb25, ScoreScale::Chips(o) if o.len() == 5));
        assert_eq!(mb25.selected_chip(MANGABAKA, 75.), 3);
    }

    #[test]
    fn comick_hid_and_new_tracker_mappings_round_trip() {
        assert_eq!(TRACKERS.len(), 9);
        assert!(uses_token(SHIKIMORI) && uses_token(BANGUMI) && uses_token(HIKKA) && uses_token(COMICK));
        assert_eq!(parse_id_query("id:12345"), Some("12345"));
        assert_eq!(parse_id_query("ID: abc_123 "), Some("abc_123"));
        assert_eq!(parse_id_query("solo leveling"), None);

        let hid = "abCD12_-";
        let num = comick_hid_to_i64(hid).unwrap();
        assert_eq!(comick_i64_to_hid(num).unwrap(), hid);

        assert_eq!(hikka_slug_from_url("https://hikka.io/manga/berserk-123"), Some("berserk-123"));
        assert!(hikka_slug_id("berserk-123") > 0);
        assert_eq!(statuses(BANGUMI).len(), 5);
        assert_eq!(statuses(HIKKA).len(), 6);
        assert_eq!(statuses(SHIKIMORI).len(), 6);
        assert_eq!(statuses(COMICK).len(), 5);

        let mut h = Track { tracker: HIKKA, status: 4, total: 5, ..Track::default() };
        assert!(advance(&mut h, 2., 100));
        assert_eq!((h.status, h.started), (0, 100));
        assert!(advance(&mut h, 5., 200));
        assert_eq!((h.status, h.finished), (1, 200));
        assert_eq!(name(KOMGA), "Komga");
        assert_eq!(name(KAVITA), "Kavita");
        assert_eq!(name(SUWAYOMI), "Suwayomi");
    }

    #[test]
    fn mu_rating_errors_bubble_up_and_hikka_preserves_metadata() {
        assert_eq!(mu_rating_from_result(read_response(Err(ureq::Error::StatusCode(404)))).unwrap(), None);
        assert!(mu_rating_from_result(read_response(Err(ureq::Error::StatusCode(500)))).is_err());
        assert_eq!(mu_rating_from_result(Ok(json!({ "rating": 8.5 }))).unwrap(), Some(8.5));

        let existing = json!({
            "status": "reading",
            "chapters": 10,
            "score": 8,
            "note": "Keep this note",
            "volumes": 3,
            "rereads": 2,
            "private": true,
            "start_date": 100,
            "end_date": 200
        });
        let mut t = Track { tracker: HIKKA, ..Track::default() };
        hikka_apply_entry(&existing, &mut t);
        assert!(t.private);
        t.last_read = 12.;
        let body = hikka_build_push_body(Some(&existing), &t, PushOpts::default());
        assert_eq!(body["note"], "Keep this note");
        assert_eq!(body["volumes"], 3);
        assert_eq!(body["rereads"], 2);
        assert_eq!(body["private"], true);
        assert_eq!(body["chapters"], 12);

        // Without private_dirty, an older local `private: false` MUST NOT overwrite remote `private: true`.
        let mut stale_local = t.clone();
        stale_local.private = false;
        let preserved = hikka_build_push_body(Some(&existing), &stale_local, PushOpts::default());
        assert_eq!(preserved["private"], true);

        // With private_dirty, explicit toggle MUST update `private` to false.
        let toggled = hikka_build_push_body(Some(&existing), &stale_local, PushOpts { private_dirty: true, ..Default::default() });
        assert_eq!(toggled["private"], false);
    }

    #[test]
    fn expires_at_normalizes_seconds_and_millis() {
        assert_eq!(normalize_expires_at(0), 0);
        assert_eq!(normalize_expires_at(-5), 0);
        assert_eq!(normalize_expires_at(1_800_000_000), 1_800_000_000_000);
        assert_eq!(normalize_expires_at(1_800_000_000_000), 1_800_000_000_000);
        let tok_sec = tokens(&json!({ "access_token": "a", "expires_at": 1_800_000_000 })).unwrap();
        assert_eq!(tok_sec.expires, 1_800_000_000_000);
        let tok_ms = tokens(&json!({ "access_token": "a", "expires_at": 1_800_000_000_123i64 })).unwrap();
        assert_eq!(tok_ms.expires, 1_800_000_000_123i64);
    }

    #[test]
    fn refresh_does_not_hold_global_cache_lock_and_deduplicates_401() {
        use std::sync::atomic::AtomicUsize;

        let cache: Arc<Mutex<HashMap<i64, CachedRefresh>>> = Arc::new(Mutex::new(HashMap::new()));
        let flight_a = Arc::new(Mutex::new(()));
        let flight_b = Arc::new(Mutex::new(()));
        let calls_a = Arc::new(AtomicUsize::new(0));

        let cache_bg = cache.clone();
        let flight_a_bg = flight_a.clone();
        let calls_a_bg = calls_a.clone();
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();

        let t1 = std::thread::spawn(move || {
            let mut login = Login { access: "old_a".into(), refresh: "rt_a".into(), expires: now_ms() + 600_000, ..Default::default() };
            refresh_inner(MAL, &mut login, true, &cache_bg, &flight_a_bg, |_, _| {
                calls_a_bg.fetch_add(1, Ordering::SeqCst);
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
                Ok(Login { access: "new_a".into(), refresh: "rt_a2".into(), expires: now_ms() + 600_000, ..Default::default() })
            })
            .unwrap();
            login
        });

        entered_rx.recv().unwrap();
        // Global cache mutex MUST remain unlocked while tracker A performs blocking HTTP refresh!
        assert!(cache.try_lock().is_ok(), "global CACHE lock held across refresh I/O");

        // Another tracker can refresh concurrently without waiting for tracker A.
        let mut login_b = Login { access: "old_b".into(), refresh: "rt_b".into(), expires: 1, ..Default::default() };
        assert!(refresh_inner(KITSU, &mut login_b, false, &cache, &flight_b, |_, _| {
            Ok(Login { access: "new_b".into(), refresh: "rt_b2".into(), expires: now_ms() + 600_000, ..Default::default() })
        })
        .unwrap());
        assert_eq!(login_b.access, "new_b");

        release_tx.send(()).unwrap();
        let updated_a = t1.join().unwrap();
        assert_eq!(updated_a.access, "new_a");

        // A second forced 401 refresh with the SAME stale access token must reuse the cached rotation.
        let mut dup_a = Login { access: "old_a".into(), refresh: "rt_a2".into(), expires: now_ms() + 600_000, ..Default::default() };
        assert!(refresh_inner(MAL, &mut dup_a, true, &cache, &flight_a, |_, _| {
            calls_a.fetch_add(1, Ordering::SeqCst);
            Err(TrackErr::permanent("should not be called"))
        })
        .unwrap());
        assert_eq!(dup_a.access, "new_a");
        assert_eq!(calls_a.load(Ordering::SeqCst), 1);

        // Empty refresh token fails cleanly as Unauthorized.
        let mut empty_rt = Login { access: "old".into(), refresh: String::new(), expires: 1, ..Default::default() };
        let err = refresh_inner(MAL, &mut empty_rt, false, &cache, &flight_a, |_, _| {
            Err(TrackErr::permanent("should not be called"))
        })
        .unwrap_err();
        assert_eq!(err.kind, TrackErrKind::Unauthorized);

        // Expired cached refresh entry MUST NOT be returned on a later cache check.
        cache.lock().unwrap().insert(
            MAL,
            CachedRefresh {
                old_refresh: "rt_exp".into(),
                old_access: "acc_exp".into(),
                fresh: Login { access: "stale_cached".into(), refresh: "rt_stale".into(), expires: 1, ..Default::default() },
            },
        );
        let mut stale_login = Login { access: "acc_exp".into(), refresh: "rt_exp".into(), expires: 1, ..Default::default() };
        assert!(refresh_inner(MAL, &mut stale_login, true, &cache, &flight_a, |_, _| {
            Ok(Login { access: "brand_new".into(), refresh: "rt_brand_new".into(), expires: now_ms() + 600_000, ..Default::default() })
        })
        .unwrap());
        assert_eq!(stale_login.access, "brand_new");
    }

    #[test]
    fn oauth_host_validation_state_csrf_and_cancel() {
        assert!(is_allowed_loopback_host("localhost:47621", 47621));
        assert!(is_allowed_loopback_host("LOCALHOST:47621", 47621));
        assert!(is_allowed_loopback_host("127.0.0.1:47621", 47621));
        assert!(is_allowed_loopback_host("[::1]:47621", 47621));
        assert!(!is_allowed_loopback_host("evil.example:47621", 47621));
        assert!(!is_allowed_loopback_host("localhost:9999", 47621));
        assert!(!is_allowed_loopback_host("localhost", 47621));
        assert!(!is_allowed_loopback_host("localhost@evil.example:47621", 47621));
        assert!(!is_allowed_loopback_host("127.0.0.1:47621/foo", 47621));

        assert!(extract_validated_host("GET /mal HTTP/1.1\r\nHost: 127.0.0.1:47621\r\n\r\n", 47621));
        assert!(!extract_validated_host("GET /mal HTTP/1.1\r\nHost: 127.0.0.1:47621\r\nHost: evil.com:47621\r\n\r\n", 47621));
        assert!(!extract_validated_host("GET /mal HTTP/1.1\r\n\r\n", 47621));

        assert!(state_matches("abc123", "abc123"));
        assert!(!state_matches("abc123", "abc124"));
        assert!(!state_matches("", ""));

        let (al_url, al_state, _) = login_url(ANILIST).unwrap();
        assert!(al_url.contains(&format!("state={al_state}")), "AniList URL missing state: {al_url}");

        let cancel = AtomicBool::new(true);
        let err = finish_login_cancellable(ANILIST, "st", "ver", &cancel).unwrap_err();
        assert!(err.to_lowercase().contains("cancel"), "unexpected cancel err: {err}");

        // Reject evil Host header with 403 and accept valid loopback Host header with 200.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = std::thread::spawn(move || {
            let (s1, _) = listener.accept().unwrap();
            assert!(answer(s1, ANILIST, port).is_none());
            let (s2, _) = listener.accept().unwrap();
            answer(s2, ANILIST, port).unwrap()
        });
        let mut c1 = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(c1, "GET /anilist/token?access_token=t&state=s HTTP/1.1\r\nHost: attacker.test:{port}\r\n\r\n").unwrap();
        let mut r1 = String::new();
        c1.read_to_string(&mut r1).unwrap();
        assert!(r1.starts_with("HTTP/1.1 403"), "got: {r1}");

        let mut c2 = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(c2, "GET /anilist/token?access_token=tok&state=xyz HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n").unwrap();
        let mut r2 = String::new();
        c2.read_to_string(&mut r2).unwrap();
        assert!(r2.starts_with("HTTP/1.1 200"), "got: {r2}");
        let params = srv.join().unwrap();
        assert!(params.contains(&("access_token".into(), "tok".into())));
        assert!(params.contains(&("state".into(), "xyz".into())));
    }

    #[test]
    fn queue_backoff_retry_after_and_conflict_check() {
        assert_eq!(queue_backoff_ms(0, None), 15_000);
        assert_eq!(queue_backoff_ms(1, None), 30_000);
        assert_eq!(queue_backoff_ms(10, None), 30 * 60_000);
        assert_eq!(queue_backoff_ms(0, Some(90_000)), 90_000);
        assert_eq!(queue_backoff_ms(0, Some(50)), 1_000);
        assert_eq!(queue_backoff_ms(0, Some(9_999_999)), 60 * 60_000);
        assert_eq!(parse_retry_after_ms("45", 1000), Some(45_000));
        assert_eq!(parse_retry_after_ms("99999", 1000), Some(60 * 60_000));

        let init = Track { tracker: MAL, media_id: 10, last_read: 5., ..Default::default() };
        assert!(should_apply_remote_track(&init, Some(&init), false));
        assert!(!should_apply_remote_track(&init, Some(&init), true));
        assert!(!should_apply_remote_track(&init, None, false));
        let edited = Track { last_read: 8., ..init.clone() };
        assert!(!should_apply_remote_track(&init, Some(&edited), false));
        let relinked = Track { media_id: 11, ..init.clone() };
        assert!(!should_apply_remote_track(&init, Some(&relinked), false));
    }

    #[test]
    fn comick_non8_hid_status_numeric_progress_dates_private_total() {
        assert_eq!(comick_status_from(6), READING);
        assert_eq!(comick_status_to(6), READING);
        assert_eq!(comick_status_to(7), READING);
        assert_eq!(comick_status_from(5), 5);

        let non8 = "abc123XYZ987";
        let mid = comick_media_id(non8).unwrap();
        assert!(mid >= COMICK_NON8_FLAG);
        assert!(comick_i64_to_hid(mid).is_none());

        let found = comick_found(&json!({
            "hid": non8,
            "title": "Test Manhwa",
            "country": "kr",
            "last_chapter": 142.5,
            "url": "https://comick.dev/comic/test-manhwa"
        })).unwrap();
        assert_eq!(found.chapters, 142);
        assert!(found.url.contains(&format!("hid={non8}")));

        let mut t = Track { tracker: COMICK, media_id: found.id, url: found.url.clone(), ..Default::default() };
        assert_eq!(comick_resolve_hid(&t).as_deref(), Some(non8));

        comick_apply_entry(&json!({
            "status": 6,
            "progress": { "number": 48.5 },
            "rating": 9,
            "private": true,
            "started_at": "2025-01-15T12:00:00Z",
            "finished_at": "2025-02-20",
            "total_chapters": 200
        }), &mut t);
        assert_eq!(t.status, READING);
        assert_eq!(t.last_read, 48.5);
        assert_eq!(t.score, 9.);
        assert!(t.private);
        assert_eq!(t.started, ms_of("2025-01-15"));
        assert_eq!(t.finished, ms_of("2025-02-20"));
        assert_eq!(t.total, 200);

        // Numeric direct progress field fallback.
        assert_eq!(parse_comick_last_read(&json!({ "progress": 12 })), 12.);
        assert_eq!(parse_comick_last_read(&json!({ "progress": { "number": "7.5" } })), 7.5);

        let body = comick_build_push_body(&t, PushOpts { private_dirty: true, ..Default::default() });
        assert_eq!(body["status"], READING);
        assert_eq!(body["private"], true);
        assert_eq!(body["started_at"], "2025-01-15");
        assert_eq!(body["finished_at"], "2025-02-20");

        let mut reread = Track { tracker: COMICK, status: 6, ..Default::default() };
        let body2 = comick_build_push_body(&reread, PushOpts::default());
        assert_eq!(body2["status"], READING);
        assert!(body2.get("rating").is_none(), "untouched 0.0 score must not wipe remote Comick rating");
        reread.started = 0;
        let body3 = comick_build_push_body(&reread, PushOpts { started_dirty: true, score_dirty: true, ..Default::default() });
        assert_eq!(body3["started_at"], Value::Null);
        assert_eq!(body3["rating"], Value::Null);

        // Null primary date field must still fall back to non-null alternate date field.
        let mut dt = Track { tracker: COMICK, ..Default::default() };
        comick_apply_entry(&json!({ "started_at": null, "start_date": "2024-06-01", "finished_at": null, "completed_at": "2024-07-02" }), &mut dt);
        assert_eq!(dt.started, ms_of("2024-06-01"));
        assert_eq!(dt.finished, ms_of("2024-07-02"));

        // Comic slug URL without #hid= must never be mistaken for a HID.
        assert_eq!(comick_hid_from_url("https://comick.dev/comic/solo-leveling"), None);
        assert_eq!(comick_hid_from_url("https://comick.dev/titles/abc123XYZ987"), Some("abc123XYZ987"));
    }

    #[test]
    fn mangaupdates_skips_delete_unless_score_dirty() {
        assert_eq!(mu_rating_action(0., false), None);
        assert_eq!(mu_rating_action(8.5, false), None);
        assert_eq!(mu_rating_action(0., true), Some(MuRatingOp::Delete));
        assert_eq!(mu_rating_action(8.56, true), Some(MuRatingOp::Put(8.6)));
        assert_eq!(PushOpts::from_bits(PushOpts { score_dirty: true, private_dirty: true, ..Default::default() }.to_bits()), PushOpts { score_dirty: true, private_dirty: true, ..Default::default() });
    }

    #[test]
    fn graphql_error_classification_and_http_404_status() {
        let e401 = parse_graphql_response(json!({ "errors": [{ "message": "Invalid token", "status": 401 }] })).unwrap_err();
        assert_eq!(e401.kind, TrackErrKind::Unauthorized);
        let e404 = parse_graphql_response(json!({ "errors": [{ "message": "Not Found.", "status": 404 }] })).unwrap_err();
        assert_eq!(e404.kind, TrackErrKind::NotFound);
        let e429 = parse_graphql_response(json!({ "errors": [{ "message": "Too Many Requests", "extensions": { "status": 429 } }] })).unwrap_err();
        assert_eq!(e429.kind, TrackErrKind::RateLimited);
        let eperm = parse_graphql_response(json!({ "errors": [{ "message": "Bad query" }] })).unwrap_err();
        assert_eq!(eperm.kind, TrackErrKind::Permanent);
        assert!(eperm.message.contains("Bad query"));

        // Non-404 Permanent error mentioning "404" in text must NOT be misclassified as NotFound!
        let fake404 = TrackErr::permanent("Tracker returned HTTP 400: item 4040 invalid");
        assert_ne!(fake404.kind, TrackErrKind::NotFound);
        assert!(!fake404.should_queue());
        assert!(TrackErr::transient("timeout").should_queue());
        assert!(TrackErr::rate_limited(Some(5000), "429").should_queue());
        assert!(TrackErr::unauthorized("401").should_queue());
    }

    #[test]
    fn read_response_preserves_404_and_429_retry_after() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = std::thread::spawn(move || {
            let responses = [
                ("404 Not Found", "Retry-After: 0", r#"{"error":"missing"}"#),
                ("429 Too Many Requests", "Retry-After: 17", r#"{"error":"slow down"}"#),
            ];
            for (status, hdr, body) in responses {
                let (mut s, _) = listener.accept().unwrap();
                let _ = read_http_head(&mut s);
                let resp = format!(
                    "HTTP/1.1 {status}\r\n{hdr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                s.write_all(resp.as_bytes()).unwrap();
            }
        });
        let ag = crate::net::agent(crate::net::Profile::Default);
        let url = format!("http://127.0.0.1:{port}/test");
        let e404 = read_response(ag.get(&url).config().http_status_as_error(false).build().call()).unwrap_err();
        assert_eq!(e404.kind, TrackErrKind::NotFound);
        let e429 = read_response(ag.get(&url).config().http_status_as_error(false).build().call()).unwrap_err();
        assert_eq!(e429.kind, TrackErrKind::RateLimited);
        assert_eq!(e429.retry_after_ms, Some(17_000));
        srv.join().unwrap();
    }

    #[test]
    fn bangumi_filter_type_and_push_preserve_untouched_fields() {
        assert!(bgm_is_manga_subject(&json!({ "type": 1, "platform": "漫画" })));
        assert!(bgm_is_manga_subject(&json!({ "type": 1, "platform": null })));
        assert!(bgm_is_manga_subject(&json!({ "type": 1, "platform": "" })));
        assert!(!bgm_is_manga_subject(&json!({ "type": 2, "platform": "TV" })));
        assert!(!bgm_is_manga_subject(&json!({ "type": 1, "platform": "小说" })));
        assert!(!bgm_is_manga_subject(&json!({ "type": 1, "platform": "画集" })));
        assert_eq!(bgm_found(&json!({ "id": 7, "name": "Test", "platform": "" })).kind, "manga");

        let t = Track { tracker: BANGUMI, status: 3, last_read: 12., score: 0., private: false, ..Default::default() };
        let body = bgm_build_push_body(&t, PushOpts::default(), None);
        assert_eq!(body["type"], 3);
        assert_eq!(body["ep_status"], 12);
        assert!(body.get("rate").is_none(), "untouched 0 score must not wipe Bangumi rating");
        assert!(body.get("private").is_none(), "untouched false private must not flip Bangumi private entry");

        let body_dirty = bgm_build_push_body(&t, PushOpts { score_dirty: true, private_dirty: true, ..Default::default() }, Some("Nice"));
        assert_eq!(body_dirty["rate"], 0);
        assert_eq!(body_dirty["private"], false);
        assert_eq!(body_dirty["comment"], "Nice");
    }

    #[test]
    fn shikimori_slug_trim_url_prefix_and_entry_dates() {
        assert_eq!(shiki_parse_id("42").as_deref(), Some("42"));
        assert_eq!(shiki_parse_id("z42-berserk").as_deref(), Some("42"));
        assert_eq!(shiki_parse_id("42-berserk").as_deref(), Some("42"));
        assert_eq!(shiki_parse_id("/mangas/42-berserk").as_deref(), Some("42"));
        assert_eq!(shiki_parse_id("https://shikimori.io/mangas/42-berserk?foo=1#bar").as_deref(), Some("42"));
        assert_eq!(shiki_parse_id("abc"), None);
        assert_eq!(shiki_parse_id("0"), None);
        assert_eq!(shiki_parse_id(""), None);

        let f = shiki_found(&json!({ "id": "2", "name": "Berserk", "url": "/mangas/2-berserk", "chapters": 376 }));
        assert_eq!(f.url, "https://shikimori.io/mangas/2-berserk");
        let f_proto = shiki_found(&json!({ "id": "2", "name": "Berserk", "url": "//shikimori.io/mangas/2-berserk", "chapters": 376 }));
        assert_eq!(f_proto.url, "https://shikimori.io/mangas/2-berserk");

        let mut t = Track { tracker: SHIKIMORI, media_id: 2, total: 100, ..Default::default() };
        let ex = shiki_apply_entry(
            &json!({
                "chapters": 0,
                "userRate": {
                    "id": "99",
                    "status": "completed",
                    "chapters": 376,
                    "score": 10,
                    "rewatches": 2,
                    "text": "Classic",
                    "createdAt": "2024-03-10T01:02:03Z",
                    "updatedAt": "2025-05-01T00:00:00Z"
                }
            }),
            &mut t,
        )
        .unwrap();
        assert_eq!(t.total, 100, "zero chapters must not clobber existing total");
        assert_eq!(t.library_id, 99);
        assert_eq!(t.status, COMPLETED);
        assert_eq!(t.started, ms_of("2024-03-10"));
        assert_eq!(t.finished, ms_of("2025-05-01"));
        assert_eq!(ex, TrackExtra { rereads: Some(2), notes: Some("Classic".into()) });
    }

    #[test]
    fn mal_num_chapters_clear_dates_and_utc_tz_round_trip() {
        let mut t = Track { tracker: MAL, media_id: 1, ..Default::default() };
        let ex = mal_apply_entry(
            &json!({
                "num_chapters": 144,
                "my_list_status": {
                    "status": "reading",
                    "is_rereading": true,
                    "num_chapters_read": 48,
                    "score": 9,
                    "start_date": "2025-03-09",
                    "finish_date": "2025-11-02",
                    "num_times_reread": 3,
                    "comments": "Peak"
                }
            }),
            &mut t,
        )
        .unwrap();
        assert_eq!(t.total, 144);
        assert_eq!(t.status, 7);
        assert_eq!(t.last_read, 48.);
        assert_eq!(t.score, 9.);
        assert_eq!(t.started, ms_of("2025-03-09"));
        assert_eq!(t.finished, ms_of("2025-11-02"));
        assert_eq!(ex, TrackExtra { rereads: Some(3), notes: Some("Peak".into()) });

        // Untouched empty dates and zero score must be omitted.
        let untouched = Track { tracker: MAL, status: READING, last_read: 5., ..Default::default() };
        let f_clean = mal_build_push_fields(&untouched, PushOpts::default(), None);
        assert!(!f_clean.iter().any(|(k, _)| *k == "start_date" || *k == "finish_date" || *k == "score"));

        // Explicitly cleared dates must send "" so MAL v2 clears them remotely.
        let f_clear = mal_build_push_fields(
            &untouched,
            PushOpts { score_dirty: true, started_dirty: true, finished_dirty: true, ..Default::default() },
            Some(&TrackExtraPatch { rereads: Some(1), notes: Some("note".into()) }),
        );
        assert!(f_clear.contains(&("start_date", String::new())));
        assert!(f_clear.contains(&("finish_date", String::new())));
        assert!(f_clear.contains(&("score", "0".into())));
        assert!(f_clear.contains(&("num_times_reread", "1".into())));
        assert!(f_clear.contains(&("comments", "note".into())));

        // UTC/TZ boundary dates (US/EU DST transitions, leap day, year boundary) must never shift a day.
        for d in ["1999-12-31", "2000-02-29", "2024-02-29", "2025-03-09", "2025-03-30", "2025-10-26", "2025-11-02", "2026-01-01"] {
            let ms = ms_of(d);
            assert_eq!(crate::manga::ymd_utc(ms), d, "UTC round-trip shifted {d}");
            assert_eq!(parse_date_input(d), Some(ms), "parse_date_input failed for {d}");
            // Even at 23:59:59 UTC (next day in UTC+1..+14), ymd_utc must keep the exact civil date.
            assert_eq!(crate::manga::ymd_utc(ms + 86_399_000), d);
        }
        assert_eq!(parse_date_input("2025-02-29"), None);
        assert_eq!(parse_date_input("2025-13-01"), None);
        assert_eq!(parse_date_input("2025-+1-+2"), None);
        assert_eq!(parse_date_input(""), Some(0));
        assert_eq!(ms_of("0000-00-00"), 0);
        assert_eq!(ms_of("1990-00-00"), days(1990, 1, 1) * 86_400_000);
    }

    #[test]
    fn mangabaka_utf8_id_query_metadata_preserve_and_revoke_errors() {
        // Multi-byte UTF-8 prefixes must never panic on byte index 3.
        assert_eq!(parse_id_query("日本語"), None);
        assert_eq!(parse_id_query("éé"), None);
        assert_eq!(parse_id_query("id:"), None);
        assert_eq!(parse_id_query("ID: 42 "), Some("42"));

        let existing = json!({
            "state": "reading",
            "is_private": true,
            "rating": 80,
            "start_date": "2024-01-05",
            "finish_date": "2024-06-01",
            "number_of_rereads": 2,
            "note": "Keep me",
            "progress_volume": 4,
            "priority": 30,
            "read_link": "https://example.org"
        });
        let t = Track { tracker: MANGABAKA, status: READING, last_read: 48.5, ..Default::default() };
        let preserved = mb_build_push_body(Some(&existing), &t, PushOpts::default(), None);
        assert_eq!(preserved["progress_chapter"], 48.5);
        assert_eq!(preserved["is_private"], true);
        assert_eq!(preserved["rating"], 80);
        assert_eq!(preserved["start_date"], "2024-01-05");
        assert_eq!(preserved["finish_date"], "2024-06-01");
        assert_eq!(preserved["number_of_rereads"], 2);
        assert_eq!(preserved["note"], "Keep me");
        assert_eq!(preserved["progress_volume"], 4);
        assert_eq!(preserved["priority"], 30);
        assert_eq!(preserved["read_link"], "https://example.org");

        let cleared = mb_build_push_body(
            Some(&existing),
            &t,
            PushOpts { score_dirty: true, private_dirty: true, started_dirty: true, finished_dirty: true },
            Some(&TrackExtraPatch { rereads: Some(0), notes: Some(String::new()) }),
        );
        assert_eq!(cleared["is_private"], false);
        assert_eq!(cleared["rating"], Value::Null);
        assert_eq!(cleared["start_date"], Value::Null);
        assert_eq!(cleared["finish_date"], Value::Null);
        assert_eq!(cleared["number_of_rereads"], 0);
        assert_eq!(cleared["note"], Value::Null);
        assert_eq!(cleared["progress_volume"], 4);

        // revoke_at surfaces HTTP failures and redacts the secret token.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 1024];
            let head_end;
            loop {
                let n = s.read(&mut tmp).unwrap();
                buf.extend_from_slice(&tmp[..n]);
                if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    head_end = p + 4;
                    break;
                }
            }
            let cl = String::from_utf8_lossy(&buf[..head_end])
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.trim().eq_ignore_ascii_case("content-length").then(|| v.trim().parse::<usize>().ok())?
                })
                .unwrap_or(0);
            let mut have = buf.len() - head_end;
            while have < cl {
                let n = s.read(&mut tmp).unwrap();
                if n == 0 { break; }
                have += n;
            }
            let body = r#"{"error_description":"bad token super_secret_rt"}"#;
            let resp = format!("HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            s.write_all(resp.as_bytes()).unwrap();
        });
        let ag = crate::net::agent(crate::net::Profile::Default);
        let ep = format!("http://127.0.0.1:{port}/revoke");
        let login = Login { refresh: "super_secret_rt".into(), ..Default::default() };
        let err = revoke_at_with_agent(&ag, &ep, MANGABAKA, &login).unwrap_err();
        assert!(!err.message.contains("super_secret_rt"), "token leaked: {}", err.message);
        assert!(err.message.contains("[redacted]"), "expected redaction: {}", err.message);
        srv.join().unwrap();
    }

    #[test]
    fn mangadex_auth_rejects_bad_tokens_and_parses_flexible_expires_in() {
        let ag = crate::net::agent(crate::net::Profile::Default);
        assert!(refresh_mangadex_auth_at(&ag, "http://127.0.0.1:1/token", "   ").is_err());
        assert!(refresh_mangadex_auth_at(&ag, "http://127.0.0.1:1/token", "rt\r\nbad").is_err());

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = std::thread::spawn(move || {
            let responses = [
                ("200 OK", r#"{"access_token":"ok_tok","refresh_token":"bad rt\n","expires_in":"1200"}"#),
                ("200 OK", r#"{"access_token":"bad header\r\ntok","refresh_token":"r2","expires_in":900}"#),
                ("200 OK", r#"{"access_token":"float_tok","expires_in":1800.5}"#),
                ("200 OK", "not-json secret_rt_echo"),
            ];
            for (status, body) in responses {
                let (mut s, _) = listener.accept().unwrap();
                s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
                let mut buf = Vec::new();
                let mut tmp = [0u8; 1024];
                let head_end;
                loop {
                    let n = s.read(&mut tmp).unwrap();
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        head_end = p + 4;
                        break;
                    }
                }
                let cl = String::from_utf8_lossy(&buf[..head_end])
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.trim().eq_ignore_ascii_case("content-length").then(|| v.trim().parse::<usize>().ok())?
                    })
                    .unwrap_or(0);
                let mut have = buf.len() - head_end;
                while have < cl {
                    let n = s.read(&mut tmp).unwrap();
                    if n == 0 { break; }
                    have += n;
                }
                let resp = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                s.write_all(resp.as_bytes()).unwrap();
            }
        });
        let ep = format!("http://127.0.0.1:{port}/token");
        let (acc, new_rt, exp) = refresh_mangadex_auth_at(&ag, &ep, "orig_rt").unwrap();
        assert_eq!(acc, "ok_tok");
        assert_eq!(new_rt, "orig_rt", "malformed rotated refresh token must fall back safely");
        assert!(exp > now_ms() + 600_000);

        assert!(refresh_mangadex_auth_at(&ag, &ep, "rt").is_err(), "CRLF in access_token must fail");

        let (acc2, _, exp2) = refresh_mangadex_auth_at(&ag, &ep, "orig_rt").unwrap();
        assert_eq!(acc2, "float_tok");
        assert!(exp2 > now_ms() + 1_200_000);

        let err_json = refresh_mangadex_auth_at(&ag, &ep, "secret_rt_echo").unwrap_err();
        assert!(!err_json.contains("secret_rt_echo"));
        srv.join().unwrap();
    }

    #[test]
    fn chapter_decimal_score_badge_and_unsupported_delete() {
        assert_eq!(format_chapter(48.5), "48.5");
        assert_eq!(format_chapter(48.0), "48");
        assert_eq!(format_chapter(0.), "0");
        assert_eq!(format_chapter(f32::NAN), "0");
        assert_eq!(parse_chapter("48.5"), Some(48.5));
        assert_eq!(parse_chapter(""), Some(0.));
        assert_eq!(parse_chapter("-1"), None);
        assert_eq!(parse_chapter("abc"), None);

        assert_eq!(format_score_badge(ANILIST, "POINT_10_DECIMAL", 85.), "Score 8.5/10");
        assert_eq!(format_score_badge(MAL, "", 8.), "Score 8/10");
        assert_eq!(format_score_badge(ANILIST, "POINT_5", 80.), "Score 4/5");
        assert_eq!(format_score_badge(MAL, "", 0.), "Unrated");

        assert!(!caps(BANGUMI).delete);
        assert!(!caps(COMICK).delete);
        assert!(caps(MAL).delete && caps(ANILIST).delete && caps(KITSU).delete && caps(SHIKIMORI).delete && caps(MANGAUPDATES).delete && caps(HIKKA).delete && caps(MANGABAKA).delete);
        let login = Login { access: "tok".into(), ..Default::default() };
        assert!(delete_entry(&login, &Track { tracker: BANGUMI, media_id: 1, ..Default::default() }).is_err());
        assert!(delete_entry(&login, &Track { tracker: COMICK, media_id: 1, ..Default::default() }).is_err());
    }
}
