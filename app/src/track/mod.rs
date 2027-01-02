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

mod anilist;
mod bangumi;
mod comick;
mod hikka;
mod http;
mod kitsu;
mod mal;
mod mangabaka;
mod mangadex;
mod mu;
mod oauth;
mod shikimori;

use anilist::{ANILIST_CLIENT, ANILIST_GRAPHQL};
use bangumi::BANGUMI_API;
use hikka::HIKKA_API;
use kitsu::KITSU_GRAPHQL;
use mal::MAL_CLIENT;
use mangabaka::{MANGABAKA_API, MANGABAKA_CLIENT};
use mu::MU;
use shikimori::SHIKIMORI_API;

pub use mangadex::{refresh_mangadex_auth, try_begin_mangadex_renew};
pub use oauth::{clear_refresh_cache, finish_login_cancellable, login_url, password_login, revoke, signed_in, signed_in_bind, signed_in_delete, signed_in_fetch_extra, signed_in_push, signed_in_push_extra, token_login};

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
        ScoreScale::Range { max, factor, .. } => {
            let clamped = stored.clamp(0., *max * *factor);
            format!("Score {}/{}", scale.format_range(clamped), *max as i64)
        }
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

/// Normalizes a tracker score to a `0..=10` scale matching `score_scale` for cross-tracker averaging.
pub fn normalized_score_10(tracker: i64, score: f32) -> Option<f32> {
    if !score.is_finite() || score <= 0. {
        return None;
    }
    let max = match tracker {
        ANILIST | MANGABAKA => 100.,
        KITSU => 20.,
        MAL | MANGAUPDATES | SHIKIMORI | BANGUMI | HIKKA | COMICK => 10.,
        _ => return None,
    };
    (score <= max).then(|| score * 10. / max)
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
        KOMGA | KAVITA | SUWAYOMI => return String::new(),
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
        MANGABAKA => ("icons/tracker-mangabaka.svg", "icons/tracker-mangabaka-color.svg"),
        COMICK => ("icons/tracker-comick.svg", "icons/tracker-comick-color.svg"),
        KOMGA | KAVITA | SUWAYOMI => ("icons/archive.svg", "icons/archive.svg"),
        _ => ("icons/tracker-mangaupdates.svg", "icons/tracker-mangaupdates-color.svg"),
    }
}

#[cfg(test)]
#[test]
fn search_pages_take_an_encoded_title() {
    assert_eq!(search_url(ANILIST, "A & B?"), "https://anilist.co/search/manga?search=A%20%26%20B%3F");
    assert!(search_url(MAL, &"a".repeat(90)).ends_with(&format!("q={}", "a".repeat(64))));
}


/// Fetches the user's current rating-scale preference from trackers that support configurable scales.
pub fn fetch_score_format(tracker: i64, login: &Login) -> Result<String, TrackErr> {
    match tracker {
        ANILIST => {
            let me = http::graphql(ANILIST_GRAPHQL, login, "query { Viewer { mediaListOptions { scoreFormat } } }", json!({}))?;
            Ok(me["Viewer"]["mediaListOptions"]["scoreFormat"].as_str().unwrap_or_default().to_string())
        }
        KITSU => {
            let me = http::graphql(KITSU_GRAPHQL, login, "query { currentAccount { ratingSystem } }", json!({}))?;
            Ok(me["currentAccount"]["ratingSystem"].as_str().unwrap_or_default().to_lowercase())
        }
        MANGABAKA => {
            let me = mangabaka::mb_get(Some(login), &format!("{MANGABAKA_API}/my/profile"), &[])?;
            Ok(me["data"]["rating_steps"].as_i64().map(|n| n.to_string()).unwrap_or_default())
        }
        _ => Ok(String::new()),
    }
}


fn parse_id_query(query: &str) -> Option<&str> {
    let q = query.trim();
    let (prefix, rest) = q.split_at_checked(3)?;
    prefix.eq_ignore_ascii_case("id:").then(|| rest.trim()).filter(|s| !s.is_empty())
}


pub fn search_page(tracker: i64, login: &Login, query: &str, page: u32, cursor: Option<&str>) -> Result<SearchPage, TrackErr> {
    let page = page.max(1);
    match tracker {
        KITSU => return kitsu::kitsu_search_page(login, query, cursor),
        SHIKIMORI => return shikimori::shiki_search_page(login, query, page),
        BANGUMI => return bangumi::bgm_search_page(login, query, page),
        MANGAUPDATES => return mu::mu_search_page(login, query, page),
        HIKKA => return hikka::hikka_search_page(login, query, page),
        MANGABAKA => return mangabaka::mb_search_page(query, page),
        COMICK => return comick::comick_search_page(login, query, page),
        _ => {}
    }
    if tracker == MAL {
        if let Some(raw_id) = parse_id_query(query) {
            let Ok(id) = raw_id.parse::<i64>() else {
                return Ok(SearchPage { items: vec![], has_next: false, next_cursor: None });
            };
            return match mal::mal_get(login, &format!("https://api.myanimelist.net/v2/manga/{id}"), &[("fields", "id,title,num_chapters,media_type,start_date,main_picture")]) {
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
        let v = mal::mal_get(login, "https://api.myanimelist.net/v2/manga", &[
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
            let v = match http::graphql(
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
        let v = http::graphql(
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


/// Fetches both `Track` fields and optional `TrackExtra` (`rereads`/`notes`).
pub fn fetch_progress_and_extra(login: &Login, t: &mut Track) -> Result<Option<TrackExtra>, TrackErr> {
    match t.tracker {
        KITSU => kitsu::kitsu_entry_extra(login, t),
        SHIKIMORI => shikimori::shiki_entry_extra(login, t),
        BANGUMI => bangumi::bgm_entry_extra(login, t),
        MANGAUPDATES => mu::mu_entry(login, t).map(|o| o.map(|()| TrackExtra::default())),
        HIKKA => hikka::hikka_entry_extra(login, t),
        MANGABAKA => mangabaka::mb_entry_extra(login, t),
        COMICK => comick::comick_entry(login, t).map(|o| o.map(|()| TrackExtra::default())),
        MAL => {
            let v = mal::mal_get(login, &format!("https://api.myanimelist.net/v2/manga/{}", t.media_id), &[("fields", "num_chapters,my_list_status{start_date,finish_date,num_times_reread,comments}")])?;
            Ok(mal::mal_apply_entry(&v, t))
        }
        _ => {
            let v = http::graphql(
                ANILIST_GRAPHQL,
                login,
                "query ($u: Int, $m: Int) { Page { mediaList(userId: $u, type: MANGA, mediaId: $m) { id status scoreRaw: score(format: POINT_100) progress private repeat notes startedAt { year month day } completedAt { year month day } media { chapters } } } }",
                json!({ "u": login.user_id, "m": t.media_id }),
            )?;
            Ok(v["Page"]["mediaList"].as_array().and_then(|a| a.first()).map(|e| {
                t.library_id = e["id"].as_i64().unwrap_or(0);
                t.status = anilist::anilist_status_from(e["status"].as_str().unwrap_or(""));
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
            let ag = http::agent();
            let auth = format!("Bearer {}", login.access);
            let res = crate::net::execute_with_retry(2, false, false, || {
                ag.put(&url)
                    .config()
                    .http_status_as_error(false)
                    .build()
                    .header("Authorization", &auth)
                    .send_form(refs.iter().copied())
            });
            http::read_response(res).map(|_| ())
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
            let v = http::graphql(ANILIST_GRAPHQL, login, &query, Value::Object(vars))?;
            t.library_id = v["SaveMediaListEntry"]["id"].as_i64().unwrap_or(t.library_id);
            Ok(())
        }
        KITSU => {
            if t.library_id == 0 {
                let _ = kitsu::kitsu_entry_extra(login, t)?;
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
            let v = http::graphql(KITSU_GRAPHQL, login, &query, Value::Object(input))?;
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
                let _ = shikimori::shiki_entry_extra(login, &mut copy)?;
                t.library_id = copy.library_id;
            }
            if t.library_id == 0 {
                return shikimori::shiki_push_with_extra(login, t, Some(patch));
            }
            match http::call_ua(login, "PUT", &format!("{SHIKIMORI_API}/v2/user_rates/{}", t.library_id), Some(json!({ "user_rate": Value::Object(ur) }))) {
                Ok(_) => Ok(()),
                Err(e) if e.kind == TrackErrKind::NotFound => {
                    t.library_id = 0;
                    shikimori::shiki_push_with_extra(login, t, Some(patch))
                }
                Err(e) => Err(e),
            }
        }
        BANGUMI => {
            if let Some(note) = &patch.notes {
                http::call_ua(login, "PATCH", &format!("{BANGUMI_API}/v0/users/-/collections/{}", t.media_id), Some(json!({ "comment": note }))).map(|_| ())
            } else {
                Ok(())
            }
        }
        HIKKA => hikka::hikka_push_with_extra(login, t, PushOpts::default(), Some(patch)),
        MANGABAKA => mangabaka::mb_push_with_extra(login, t, PushOpts::default(), Some(patch)),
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
        MAL => ignore_404(http::call(login, "DELETE", &format!("https://api.myanimelist.net/v2/manga/{}/my_list_status", t.media_id), None)),
        ANILIST => {
            let mut copy = t.clone();
            if copy.library_id == 0
                && (fetch_progress(login, &mut copy)?.is_none() || copy.library_id == 0)
            {
                return Ok(());
            }
            match http::graphql(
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
                && (kitsu::kitsu_entry_extra(login, &mut copy)?.is_none() || copy.library_id == 0)
            {
                return Ok(());
            }
            ignore_404(http::call(login, "DELETE", &format!("https://kitsu.app/api/edge/library-entries/{}", copy.library_id), None))
        }
        SHIKIMORI => {
            let mut copy = t.clone();
            if copy.library_id == 0
                && (shikimori::shiki_entry_extra(login, &mut copy)?.is_none() || copy.library_id == 0)
            {
                return Ok(());
            }
            ignore_404(http::call_ua(login, "DELETE", &format!("{SHIKIMORI_API}/v2/user_rates/{}", copy.library_id), None))
        }
        MANGAUPDATES => ignore_404(http::call(login, "POST", &format!("{MU}/lists/series/delete"), Some(json!([t.media_id])))),
        HIKKA => {
            let slug = hikka::hikka_slug_from_url(&t.url).ok_or_else(|| TrackErr::permanent("Missing Hikka series URL"))?;
            ignore_404(http::call_ua(login, "DELETE", &format!("{HIKKA_API}/read/manga/{}", encode(slug)), None))
        }
        MANGABAKA => ignore_404(http::call_ua(login, "DELETE", &format!("{MANGABAKA_API}/my/library/{}", t.media_id), None)),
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
            http::call(login, "POST", &format!("{MU}/lists/series"), Some(json!([{ "series": { "id": t.media_id }, "list_id": t.status }])))?;
        }
    }
    let caught_up = advance(t, read, now_ms());
    if listed.is_none() || caught_up {
        if tracker == MANGABAKA && listed.is_none() {
            mangabaka::mb_add(login, t)?;
        } else {
            push_with_opts(login, t, PushOpts::default())?;
        }
    }
    Ok(())
}

/// Sends a track's status, progress, score and dates using explicit dirty flags.
pub fn push_with_opts(login: &Login, t: &mut Track, opts: PushOpts) -> Result<(), TrackErr> {
    match t.tracker {
        KITSU => return kitsu::kitsu_push(login, t),
        SHIKIMORI => return shikimori::shiki_push_with_extra(login, t, None),
        BANGUMI => return bangumi::bgm_push_with_opts(login, t, opts, None),
        MANGAUPDATES => return mu::mu_push_with_opts(login, t, opts),
        HIKKA => return hikka::hikka_push_with_extra(login, t, opts, None),
        MANGABAKA => return mangabaka::mb_push_with_extra(login, t, opts, None),
        COMICK => return comick::comick_push_with_opts(login, t, opts),
        _ => {}
    }
    let date = |ms: i64| if ms == 0 { String::new() } else { crate::time::ymd_utc(ms) };
    if t.tracker == MAL {
        let fields = mal::mal_build_push_fields(t, opts, None);
        let refs: Vec<(&str, &str)> = fields.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let url = format!("https://api.myanimelist.net/v2/manga/{}/my_list_status", t.media_id);
        let ag = http::agent();
        let auth = format!("Bearer {}", login.access);
        let res = crate::net::execute_with_retry(2, false, false, || {
            ag.put(&url)
                .config()
                .http_status_as_error(false)
                .build()
                .header("Authorization", &auth)
                .send_form(refs.iter().copied())
        });
        http::read_response(res).map(|_| ())
    } else {
        let fuzzy = |ms: i64| {
            if ms == 0 {
                return json!({ "year": null, "month": null, "day": null });
            }
            let d = date(ms);
            let n = |r: std::ops::Range<usize>| d[r].parse::<i64>().ok();
            json!({ "year": n(0..4), "month": n(5..7), "day": n(8..10) })
        };
        let v = http::graphql(
            ANILIST_GRAPHQL,
            login,
            "mutation ($m: Int, $p: Int, $s: MediaListStatus, $private: Boolean, $score: Int, $start: FuzzyDateInput, $end: FuzzyDateInput) { SaveMediaListEntry(mediaId: $m, progress: $p, status: $s, private: $private, scoreRaw: $score, startedAt: $start, completedAt: $end) { id } }",
            json!({
                "m": t.media_id, "p": t.last_read as i64, "s": anilist::anilist_status_to(t.status), "private": t.private,
                "score": t.score.round() as i64, "start": fuzzy(t.started), "end": fuzzy(t.finished),
            }),
        )?;
        t.library_id = v["SaveMediaListEntry"]["id"].as_i64().unwrap_or(t.library_id);
        Ok(())
    }
}


/// MangaUpdates titles come HTML-escaped.
fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"").replace("&#039;", "'").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}


/// Days since 1970 for a civil date (delegates to shared `crate::time::days_from_civil`).
fn days(y: i64, m: i64, d: i64) -> i64 {
    crate::time::days_from_civil(y, m.clamp(1, 12) as u32, d.clamp(1, 31) as u32)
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


#[cfg(test)]
mod tests {
    use super::*;
    use super::{bangumi::*, comick::*, hikka::*, http::*, mal::*, mangabaka::*, mangadex::refresh_mangadex_auth_at, mu::{MuRatingOp, mu_rating_action, mu_rating_from_result}, oauth::*, shikimori::*};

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
        assert_eq!(crate::time::ymd_utc(ms_of("2025-11-17")), "2025-11-17");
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
        assert_eq!(t.started, 0, "Shikimori createdAt must not populate started");
        assert_eq!(t.finished, 0, "Shikimori updatedAt must not populate finished");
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
            assert_eq!(crate::time::ymd_utc(ms), d, "UTC round-trip shifted {d}");
            assert_eq!(parse_date_input(d), Some(ms), "parse_date_input failed for {d}");
            // Even at 23:59:59 UTC (next day in UTC+1..+14), ymd_utc must keep the exact civil date.
            assert_eq!(crate::time::ymd_utc(ms + 86_399_000), d);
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
        assert_eq!(format_score_badge(ANILIST, "POINT_10_DECIMAL", 120.), "Score 10.0/10");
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
