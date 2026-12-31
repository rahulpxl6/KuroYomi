//! Core library data types, chapter visibility/stats logic, and time formatting.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

pub const MERGED_KEY_PREFIX: &str = "\u{1}m:";

pub(super) mod arc_series {
    use super::Series;
    use serde::{Deserialize, Deserializer, Serializer};
    use std::sync::Arc;

    pub fn serialize<S: Serializer>(v: &[Arc<Series>], s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        let mut seq = s.serialize_seq(Some(v.len()))?;
        for item in v {
            seq.serialize_element(item.as_ref())?;
        }
        seq.end()
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Arc<Series>>, D::Error> {
        Vec::<Series>::deserialize(d).map(|list| list.into_iter().map(Arc::new).collect())
    }
}

/// Precomputed immutable view model honoring `SeriesOverride` and cached cover existence.
#[allow(dead_code)] // Full immutable VM snapshot fields exposed for L6.1d-q consumers
#[derive(Clone, Debug)]
pub struct SeriesViewModel {
    pub source: String,
    pub url: String,
    pub source_name: String,
    pub raw_title: String,
    pub display_title: String,
    pub title_key: String,
    pub status: Option<i64>,
    pub author: String,
    pub artist: String,
    pub genre: String,
    pub description: String,
    pub notes: String,
    pub thumb_url: Option<String>,
    pub override_cover: Option<PathBuf>,
    pub in_library: bool,
    pub added_at: i64,
    pub categories: Arc<Vec<i64>>,
    pub tracks_count: usize,
    pub chapter_count: usize,
    pub unread_count: usize,
    pub has_progress: bool,
    pub last_active: i64,
}

impl SeriesViewModel {
    pub fn from_series(s: &Series, ov: Option<&SeriesOverride>, cover_exists: bool) -> Self {
        let raw_title = s.title().to_string();
        let display_title = ov
            .map(|o| o.title.trim())
            .filter(|t| !t.is_empty())
            .unwrap_or(&raw_title)
            .to_string();
        let status = ov.and_then(|o| o.status).or_else(|| s.manga["status"].as_i64());
        let author = ov
            .map(|o| o.author.trim())
            .filter(|t| !t.is_empty())
            .or_else(|| s.manga["author"].as_str())
            .unwrap_or_default()
            .to_string();
        let artist = ov
            .map(|o| o.artist.trim())
            .filter(|t| !t.is_empty())
            .or_else(|| s.manga["artist"].as_str())
            .unwrap_or_default()
            .to_string();
        let genre = ov
            .map(|o| o.genre.trim())
            .filter(|t| !t.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| match &s.manga["genre"] {
                Value::Array(arr) => arr.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
                Value::String(raw) => raw.clone(),
                _ => String::new(),
            });
        let description = ov
            .map(|o| o.description.trim())
            .filter(|t| !t.is_empty())
            .or_else(|| s.manga["description"].as_str())
            .unwrap_or_default()
            .to_string();
        let notes = ov.map(|o| o.notes.trim().to_string()).unwrap_or_default();
        let thumb_url = s.manga["thumbnailUrl"]
            .as_str()
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .map(str::to_string);
        let override_cover = if cover_exists {
            ov.map(|o| o.cover_path.trim())
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
        } else {
            None
        };
        let chapter_count = if s.chapters_loaded { s.chapters.len() } else { s.chapter_count };
        let unread_count = if s.chapters_loaded { s.stats().unread } else { s.unread_count };
        Self {
            source: s.source.clone(),
            url: s.url().to_string(),
            source_name: s.source_name.clone(),
            raw_title,
            title_key: Series::title_key(&display_title),
            display_title,
            status,
            author,
            artist,
            genre,
            description,
            notes,
            thumb_url,
            override_cover,
            in_library: s.in_library,
            added_at: s.added_at,
            categories: Arc::new(s.categories.clone()),
            tracks_count: s.tracks.len(),
            chapter_count,
            unread_count,
            has_progress: s.progress.is_some(),
            last_active: s.last_active(),
        }
    }
}

pub(crate) fn effective_chapter_source<'a>(primary_source: &'a str, ch: &'a Value) -> &'a str {
    ch["_sourceId"].as_str().filter(|s| !s.is_empty()).unwrap_or(primary_source)
}

pub(crate) fn scoped_merged_key(source_id: &str, url: &str) -> String {
    format!("{MERGED_KEY_PREFIX}{source_id}\u{1}{url}")
}

/// Returns chapter URLs that appear under more than one source within `chapters`.
/// Fast-paths to `None` with zero allocations when no merged chapters exist.
pub(crate) fn colliding_chapter_urls<'a>(primary_source: &'a str, chapters: &'a [Value]) -> Option<HashSet<&'a str>> {
    let has_merged = chapters.iter().any(|c| {
        c["_sourceId"].as_str().is_some_and(|id| !id.is_empty() && id != primary_source)
    });
    if !has_merged {
        return None;
    }
    let mut first_src: std::collections::HashMap<&'a str, &'a str> = std::collections::HashMap::new();
    let mut colliding: HashSet<&'a str> = HashSet::new();
    for ch in chapters {
        let Some(url) = ch["url"].as_str().filter(|u| !u.is_empty()) else { continue };
        let src = effective_chapter_source(primary_source, ch);
        match first_src.get(url) {
            None => {
                first_src.insert(url, src);
            }
            Some(&prev) if prev != src => {
                colliding.insert(url);
            }
            Some(_) => {}
        }
    }
    (!colliding.is_empty()).then_some(colliding)
}

pub(crate) fn chapter_state_key_with<'a>(
    primary_source: &str,
    ch: &'a Value,
    colliding: Option<&HashSet<&str>>,
) -> Cow<'a, str> {
    let url = ch["url"].as_str().unwrap_or_default();
    let src = effective_chapter_source(primary_source, ch);
    if src != primary_source && colliding.is_some_and(|set| set.contains(url)) {
        Cow::Owned(scoped_merged_key(src, url))
    } else {
        Cow::Borrowed(url)
    }
}

/// Migrates secondary chapter state (`marks`, `bookmarks`, `chapter_progress`, `progress`) between
/// bare URLs and `\u{1}m:{src}\u{1}{url}` keys whenever chapter collisions appear or disappear.
pub(crate) fn reconcile_collision_keys(s: &mut Series, old_chapters: &[Value], new_chapters: &[Value]) {
    let old_col: HashSet<String> = colliding_chapter_urls(&s.source, old_chapters)
        .map(|set| set.into_iter().map(str::to_owned).collect())
        .unwrap_or_default();
    let new_col: HashSet<String> = colliding_chapter_urls(&s.source, new_chapters)
        .map(|set| set.into_iter().map(str::to_owned).collect())
        .unwrap_or_default();
    if old_col == new_col {
        return;
    }
    let migrate_key = |s: &mut Series, from: &str, to: &str| {
        if from == to {
            return;
        }
        if let Some(mark) = s.marks.remove(from) {
            s.marks.entry(to.to_owned()).or_insert(mark);
        }
        if s.bookmarks.remove(from) {
            s.bookmarks.insert(to.to_owned());
        }
        if let Some(cp) = s.chapter_progress.remove(from) {
            s.chapter_progress.entry(to.to_owned()).or_insert(cp);
        }
        if let Some(pr) = s.progress.as_mut()
            && pr.chapter_url == from
        {
            pr.chapter_url = to.to_owned();
        }
    };
    let mut moves: Vec<(String, String)> = Vec::new();
    // Newly colliding URLs: promote previously-bare secondary state from old_chapters to scoped keys.
    for ch in old_chapters {
        let Some(ch_url) = ch["url"].as_str().filter(|u| !u.is_empty()) else { continue };
        if old_col.contains(ch_url) || !new_col.contains(ch_url) {
            continue;
        }
        let ch_src = effective_chapter_source(&s.source, ch);
        if ch_src != s.source {
            moves.push((ch_url.to_owned(), scoped_merged_key(ch_src, ch_url)));
        }
    }
    // Resolved collisions: demote sole remaining secondary in new_chapters back to its bare URL.
    for ch in new_chapters {
        let Some(ch_url) = ch["url"].as_str().filter(|u| !u.is_empty()) else { continue };
        if !old_col.contains(ch_url) || new_col.contains(ch_url) {
            continue;
        }
        let ch_src = effective_chapter_source(&s.source, ch);
        if ch_src != s.source {
            moves.push((scoped_merged_key(ch_src, ch_url), ch_url.to_owned()));
        }
    }
    for (from, to) in moves {
        migrate_key(s, &from, &to);
    }
}

mod arc_vec {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::sync::Arc;

    pub fn serialize<S: Serializer, T: Serialize>(v: &Arc<Vec<T>>, s: S) -> Result<S::Ok, S::Error> {
        v.as_slice().serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Arc<Vec<T>>, D::Error> {
        Vec::<T>::deserialize(d).map(Arc::new)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub unread: usize,
    /// Every chapter not read yet, new or not.
    pub not_read: usize,
    /// Deduplicated counted chapter total (matches `not_read` denominator).
    pub total_chapters: usize,
    pub caught_up: bool,
    pub read_fraction: Option<f32>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Series {
    pub source: String,
    pub source_name: String,
    pub manga: Value,
    pub in_library: bool,
    pub added_at: i64,
    #[serde(with = "arc_vec")]
    pub chapters: Arc<Vec<Value>>,
    pub progress: Option<Progress>,
    /// Hidden scanlators (or languages, on multi-language sources).
    #[serde(default)]
    pub hidden_scanlators: Vec<String>,
    /// Until the user picks, only the main scanlator shows.
    #[serde(default)]
    pub scanlators_chosen: bool,
    #[serde(default)]
    pub sync: Option<crate::sync::Meta>,
    /// Same as `sync`, for the old whole-library file.
    #[serde(default)]
    pub sync1: Option<crate::sync::Meta>,
    /// Chapters marked read (true) or unread (false) by hand, by url. They win over what the progress implies.
    #[serde(default)]
    pub marks: std::collections::BTreeMap<String, bool>,
    /// Bookmarked chapters, by url.
    #[serde(default)]
    pub bookmarks: std::collections::BTreeSet<String>,
    /// The categories it's in, by internal `id` (sync/backup translates to `order`).
    #[serde(default)]
    pub categories: Vec<i64>,
    /// Tracker entries, as Mihon's backup keeps them.
    #[serde(default)]
    pub tracks: Vec<Track>,
    //
    #[serde(default)]
    pub independent_chapters: bool,
    /// Timestamp of the last explicit history clear, so sync does not resurrect older progress.
    #[serde(default)]
    pub history_cleared_at: i64,
    #[serde(default)]
    pub chapter_progress: std::collections::BTreeMap<String, ChapterProgress>,
    /// Per-series reader overrides (mode, layout, background, scaling, width).
    #[serde(default)]
    pub reader: Option<ReaderPrefs>,
    /// Per-series auto-download override: `Some(true)` = Always, `Some(false)` = Never, `None` = follow Settings.
    #[serde(default)]
    pub auto_download: Option<bool>,
    /// Materialized chapter count from SQLite when chapters are lazily unloaded.
    #[serde(skip)]
    pub chapter_count: usize,
    /// Materialized unread count from SQLite when chapters are lazily unloaded.
    #[serde(skip)]
    pub unread_count: usize,
    /// Whether `chapters` has been loaded from SQLite (false only for lazily skipped rows).
    #[serde(skip, default = "default_true")]
    pub chapters_loaded: bool,
    /// Stable SQLite `series.key` identity loaded from disk so duplicate removals/reorders never shift keys.
    #[serde(skip)]
    pub(crate) db_key: Option<String>,
}

fn default_true() -> bool {
    true
}

/// Optional per-series reader overrides. Empty fields inherit the global reading preferences.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct ReaderPrefs {
    /// "", "ltr", "rtl", or "vertical".
    pub mode: String,
    pub double_page: Option<bool>,
    pub shift_pages: Option<bool>,
    pub page_gap: Option<u32>,
    /// "", "theme", "black", "dark", "white", "paper", or "auto".
    pub bg: String,
    /// "", "screen", "width", "height", or "original".
    pub scale: String,
    pub column_w: Option<u32>,
    pub crop_borders: Option<bool>,
    pub split_wide: Option<bool>,
    pub side_padding: Option<u32>,
    pub warm_strength: Option<u32>,
    /// "", "single", "double", or "auto".
    pub page_layout: String,
    pub rotate_wide: Option<bool>,
    /// Per-series remembered reader page zoom (None inherits default 100%).
    pub zoom: Option<f32>,
}

/// One chapter read event stored locally for the multi-chapter History log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadEvent {
    #[serde(default)]
    pub id: i64,
    pub source: String,
    pub url: String,
    pub chapter_url: String,
    pub chapter_name: String,
    pub page: usize,
    pub pages: usize,
    pub at: i64,
}

/// Aggregated reading time and volume for one calendar day and series.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionStat {
    pub day: String,
    pub series_key: String,
    pub seconds: u64,
    pub pages: u64,
    pub chapters: u64,
}

/// Local metadata and note overrides for a series (kept outside sync/backup payloads).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeriesOverride {
    pub title: String,
    pub author: String,
    pub artist: String,
    pub description: String,
    pub genre: String,
    pub status: Option<i64>,
    pub cover_path: String,
    pub notes: String,
}

impl SeriesOverride {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}

pub(crate) fn merge_reader_prefs_into(target: &mut Option<ReaderPrefs>, donor: &Option<ReaderPrefs>) {
    let Some(d) = donor else { return };
    let t = target.get_or_insert_with(ReaderPrefs::default);
    if t.mode.is_empty() && !d.mode.is_empty() {
        t.mode = d.mode.clone();
    }
    if t.bg.is_empty() && !d.bg.is_empty() {
        t.bg = d.bg.clone();
    }
    if t.scale.is_empty() && !d.scale.is_empty() {
        t.scale = d.scale.clone();
    }
    if t.page_layout.is_empty() && !d.page_layout.is_empty() {
        t.page_layout = d.page_layout.clone();
    }
    t.double_page = t.double_page.or(d.double_page);
    t.shift_pages = t.shift_pages.or(d.shift_pages);
    t.page_gap = t.page_gap.or(d.page_gap);
    t.column_w = t.column_w.or(d.column_w);
    t.crop_borders = t.crop_borders.or(d.crop_borders);
    t.split_wide = t.split_wide.or(d.split_wide);
    t.side_padding = t.side_padding.or(d.side_padding);
    t.warm_strength = t.warm_strength.or(d.warm_strength);
    t.rotate_wide = t.rotate_wide.or(d.rotate_wide);
    t.zoom = t.zoom.or(d.zoom);
    if t.is_empty() {
        *target = None;
    }
}

pub(crate) fn merge_series_override_into(target: &mut SeriesOverride, donor: &SeriesOverride) -> bool {
    let mut changed = false;
    for (t, d) in [
        (&mut target.title, &donor.title),
        (&mut target.author, &donor.author),
        (&mut target.artist, &donor.artist),
        (&mut target.description, &donor.description),
        (&mut target.genre, &donor.genre),
        (&mut target.cover_path, &donor.cover_path),
    ] {
        if t.is_empty() && !d.is_empty() {
            *t = d.clone();
            changed = true;
        }
    }
    if target.status.is_none() && donor.status.is_some() {
        target.status = donor.status;
        changed = true;
    }
    if !donor.notes.is_empty() && !target.notes.contains(donor.notes.as_str()) {
        if !target.notes.is_empty() {
            target.notes.push_str("\n\n");
        }
        target.notes.push_str(&donor.notes);
        changed = true;
    }
    changed
}

/// Saved source query + filter preset stored locally.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSearch {
    #[serde(default)]
    pub id: i64,
    pub source: String,
    pub name: String,
    pub query: String,
    pub filters_json: String,
    pub created_at: i64,
}

pub fn verify_pin(pin: &str, stored: &str) -> (bool, bool) {
    crate::security::verify_pin(pin, stored)
}

impl ReaderPrefs {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    pub fn layout_is_empty(&self) -> bool {
        let mut without_zoom = self.clone();
        without_zoom.zoom = None;
        without_zoom.is_empty()
    }
}

/// A series on a tracker. Mihon's BackupTracking fields, so sync carries them unchanged.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Track {
    /// Mihon's tracker id: 1 MyAnimeList, 2 AniList, 3 Kitsu, 4 Shikimori, 5 Bangumi, 7 MangaUpdates, 10 Hikka, 11 MangaBaka, 12 Comick.
    pub tracker: i64,
    /// AniList's or Kitsu's list entry id. The others have none.
    pub library_id: i64,
    pub media_id: i64,
    pub url: String,
    pub title: String,
    pub last_read: f32,
    pub total: i64,
    /// 0 to 10 on MyAnimeList and MangaUpdates, 2 to 20 on Kitsu, 0 to 100 on AniList and MangaBaka.
    pub score: f32,
    pub status: i64,
    pub started: i64,
    pub finished: i64,
    pub private: bool,
}

/// Durable offline tracker update queued in `library.db`, coalesced per `(tracker, media_id)`.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingTrackMutation {
    pub tracker: i64,
    pub media_id: i64,
    pub series_source: String,
    pub series_url: String,
    pub track: Track,
    pub dirty_flags: u32,
    pub attempts: u32,
    pub next_attempt_at: i64,
    pub last_error: String,
    /// Strictly monotonic per-process/DB timestamp guard so an older flush never deletes a newer edit.
    pub updated_at: i64,
}

/// A library shelf. All fields except id are Mihon's backup fields.
/// Id is used internally but order is sent for backup and syncing.
/// So phones and Nano agree on them through sync.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Category {
    #[serde(default)]
    pub id: i64,
    pub name: String,
    pub order: i64,
    #[serde(default)]
    pub flags: i64,
    #[serde(default)]
    pub uid: i64,
    #[serde(default)]
    pub version: i64,
    /// Seconds, 0 until first sent. Phones drop a new category without it.
    #[serde(default)]
    pub modified: i64,
}

pub(crate) fn category_id_from_order(categories: &[Category], order: i64) -> Option<i64> {
    categories.iter().find(|c| c.order == order).map(|c| c.id)
}

pub(crate) fn category_order_from_id(categories: &[Category], id: i64) -> Option<i64> {
    categories.iter().find(|c| c.id == id).map(|c| c.order)
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Progress {
    pub chapter_url: String,
    pub chapter_name: String,
    pub page: usize,
    pub pages: usize,
    pub at: i64,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct ChapterProgress {
    pub page: usize,
    pub pages: usize,
}

impl ChapterProgress {
    pub fn fraction(&self) -> f32 {
        if self.pages == 0 { 0. } else { ((self.page + 1) as f32 / self.pages as f32).min(1.) }
    }

    pub fn partial(&self) -> bool {
        self.pages > 0 && self.page + 1 < self.pages
    }
}

impl Series {
    pub fn new(source: String, source_name: String, manga: Value) -> Self {
        Series {
            source,
            source_name,
            manga,
            in_library: false,
            added_at: 0,
            chapters: Arc::default(),
            progress: None,
            hidden_scanlators: vec![],
            scanlators_chosen: false,
            sync: None,
            sync1: None,
            marks: Default::default(),
            bookmarks: Default::default(),
            categories: vec![],
            tracks: vec![],
            independent_chapters: true,
            history_cleared_at: 0,
            chapter_progress: Default::default(),
            reader: None,
            auto_download: None,
            chapter_count: 0,
            unread_count: 0,
            chapters_loaded: true,
            db_key: None,
        }
    }

    /// In the library, read, tracked, or with an unsynced change.
    pub(crate) fn kept(&self) -> bool {
        self.in_library
            || self.progress.is_some()
            || !self.chapter_progress.is_empty()
            || !self.marks.is_empty()
            || !self.bookmarks.is_empty()
            || !self.tracks.is_empty()
            || self.reader.as_ref().is_some_and(|r| !r.is_empty())
            || crate::sync::unsent(self)
            || crate::sync::unsent_v1(self)
    }

    pub fn url(&self) -> &str {
        self.manga["url"].as_str().unwrap_or_default()
    }

    /// Its new address, if the site moved/renamed the series.
    pub fn site_url(&self) -> Option<&str> {
        self.manga["siteUrl"].as_str().filter(|s| !s.is_empty())
    }

    pub fn title_key(title: &str) -> String {
        crate::text_norm::title_key(title)
    }

    #[cfg(test)]
    pub fn matches_add(&self, source: &str, url: &str, title_key: &str, tracks: &[Track]) -> bool {
        self.in_library && (self.source != source || self.url() != url)
            && ((!title_key.is_empty() && Self::title_key(self.title()) == title_key)
                || tracks.iter().any(|t| t.tracker > 0 && t.media_id > 0
                    && self.tracks.iter().any(|other| other.tracker == t.tracker && other.media_id == t.media_id)))
    }

    pub fn title(&self) -> &str {
        self.manga["title"].as_str().unwrap_or("Untitled")
    }

    pub fn effective_status(&self, ov: Option<&SeriesOverride>) -> Option<i64> {
        ov.and_then(|o| o.status).or_else(|| self.manga["status"].as_i64())
    }

    /// Returns the state map key (`marks`/`bookmarks`/`chapter_progress`/`progress.chapter_url`)
    /// for `ch`, scoping merged secondary chapters by `(source, url)` when sources collide.
    pub fn chapter_key<'a>(&self, ch: &'a Value) -> Cow<'a, str> {
        let colliding = colliding_chapter_urls(&self.source, &self.chapters);
        chapter_state_key_with(&self.source, ch, colliding.as_ref())
    }

    pub fn chapter_key_for_list<'a>(&self, list: &'a [Value], ch: &'a Value) -> Cow<'a, str> {
        let self_col = colliding_chapter_urls(&self.source, &self.chapters);
        let list_col = colliding_chapter_urls(&self.source, list);
        match (self_col, list_col) {
            (None, None) => chapter_state_key_with(&self.source, ch, None),
            (Some(a), None) => chapter_state_key_with(&self.source, ch, Some(&a)),
            (None, Some(b)) => chapter_state_key_with(&self.source, ch, Some(&b)),
            (Some(mut a), Some(b)) => {
                a.extend(b);
                chapter_state_key_with(&self.source, ch, Some(&a))
            }
        }
    }

    pub fn is_chapter_read(&self, ch: &Value) -> bool {
        let key = self.chapter_key(ch);
        self.marks.get(key.as_ref()) == Some(&true)
    }

    pub fn is_chapter_bookmarked(&self, ch: &Value) -> bool {
        let key = self.chapter_key(ch);
        self.bookmarks.contains(key.as_ref())
    }

    pub fn chapter_progress_for(&self, ch: &Value) -> Option<ChapterProgress> {
        let key = self.chapter_key(ch);
        self.chapter_progress.get(key.as_ref()).copied()
    }

    pub fn chapter_keys_in(&self, list: &[Value]) -> Vec<String> {
        let mut colliding = colliding_chapter_urls(&self.source, &self.chapters);
        if let Some(list_col) = colliding_chapter_urls(&self.source, list) {
            match &mut colliding {
                Some(a) => a.extend(list_col),
                None => colliding = Some(list_col),
            }
        }
        list.iter()
            .map(|c| chapter_state_key_with(&self.source, c, colliding.as_ref()).into_owned())
            .collect()
    }

    pub fn colliding_urls(&self) -> Option<HashSet<&str>> {
        colliding_chapter_urls(&self.source, &self.chapters)
    }

    pub fn visible(&self) -> Vec<Value> {
        if self.scanlators_chosen {
            visible_chapters(&self.chapters, &self.hidden_scanlators)
        } else {
            default_visible_for(
                &self.source,
                &self.chapters,
                self.progress.as_ref().map(|p| p.chapter_url.as_str()),
                &self.marks,
            )
        }
    }

    /// One group's release of each number, a read one first.
    pub fn counted(&self) -> Vec<Value> {
        if !self.scanlators_chosen {
            return self.visible();
        }
        let shown = |c: &Value| !self.hidden_scanlators.iter().any(|h| h == scanlator(c));
        let numbers: Vec<Option<i64>> = self.chapters.iter().map(number_key).collect();
        let visible: std::collections::HashSet<i64> = self.chapters.iter().zip(&numbers).filter(|(c, _)| shown(c)).filter_map(|(_, n)| *n).collect();
        let newest = visible.iter().max().copied();
        let flags = self.read_flags(&self.chapters);
        let reading = self.progress.as_ref().map(|p| p.chapter_url.as_str());
        let colliding = self.colliding_urls();

        // Each group's rank for a number, where the lowest wins
        let mut ranks: std::collections::HashMap<(i64, &str), (bool, bool, bool, usize)> = Default::default();
        for (i, c) in self.chapters.iter().enumerate() {
            // Older numbers only a hidden group has don't count
            let Some(n) = numbers[i].filter(|n| visible.contains(n) || newest.is_none_or(|top| *n > top)) else { continue };
            let rank = ranks.entry((n, scanlator(c))).or_insert((false, !shown(c), true, i));
            // One group can use a number twice, for parts
            rank.0 |= !flags[i];
            let k = chapter_state_key_with(&self.source, c, colliding.as_ref());
            rank.2 &= Some(k.as_ref()) != reading;
        }
        type ChapterRank = (bool, bool, bool, usize);
        let mut best: std::collections::HashMap<i64, (&str, ChapterRank)> = Default::default();
        for ((n, group), rank) in ranks {
            let top = best.entry(n).or_insert((group, rank));
            if rank < top.1 {
                *top = (group, rank);
            }
        }
        let counts = |(c, n): &(&Value, &Option<i64>)| match n {
            Some(n) => best.get(n).is_some_and(|(group, _)| *group == scanlator(c)),
            None => shown(c),
        };
        self.chapters.iter().zip(&numbers).filter(counts).map(|(c, _)| c.clone()).collect()
    }

    /// How far through the series you are, from 0 to 1. The current chapter counts by page. Kept to check `stats_of` against.
    #[cfg(test)]
    pub fn read_fraction(&self) -> Option<f32> {
        let p = self.progress.as_ref()?;
        let list = self.counted();
        let total = list.len();
        if total == 0 {
            return None;
        }
        let flags = self.read_flags(&list);
        let read_count = flags.iter().filter(|r| **r).count() as f32;
        let colliding = self.colliding_urls();
        let current_partial = match list.iter().position(|c| chapter_state_key_with(&self.source, c, colliding.as_ref()) == p.chapter_url.as_str()) {
            Some(i) if !flags[i] && p.pages > 0 => ((p.page + 1) as f32 / p.pages as f32).min(1.),
            _ => 0.,
        };
        Some(((read_count + current_partial) / total as f32).min(1.))
    }

    /// Whether each chapter in `list` (newest first) is read: older than the one being read, finished, or marked by hand.
    pub fn read_flags(&self, list: &[Value]) -> Vec<bool> {
        let colliding = self.colliding_urls();
        list.iter()
            .map(|c| {
                let key = chapter_state_key_with(&self.source, c, colliding.as_ref());
                self.marks.get(key.as_ref()) == Some(&true)
            })
            .collect()
    }
    /// Whether each chapter counts as new: explicitly marked unread, or unread and newer than the latest read chapter.
    /// An unstarted series without manual unread marks has nothing new, so its whole list isn't a backlog.
    pub fn new_flags(&self, list: &[Value]) -> Vec<bool> {
        let flags = self.read_flags(list);
        let latest_read = flags.iter().position(|r| *r);
        let colliding = self.colliding_urls();
        list.iter()
            .enumerate()
            .map(|(i, c)| {
                let key = chapter_state_key_with(&self.source, c, colliding.as_ref());
                self.marks.get(key.as_ref()) == Some(&false)
                    || latest_read.is_some_and(|r| i < r && !flags[i])
            })
            .collect()
    }

    pub fn caught_up(&self) -> bool {
        let list = self.counted();
        (self.progress.is_some() || !self.marks.is_empty()) && !list.is_empty() && self.read_flags(&list).iter().all(|r| *r)
    }

    pub fn unread(&self) -> usize {
        if !self.chapters_loaded {
            return self.unread_count;
        }
        self.new_flags(&self.counted()).iter().filter(|n| **n).count()
    }

    /// What the library shows for this series.
    pub fn stats(&self) -> Stats {
        if !self.chapters_loaded {
            let not_read = if self.progress.is_none() && self.marks.is_empty() {
                self.chapter_count
            } else {
                self.unread_count
            };
            return Stats {
                unread: self.unread_count,
                not_read,
                total_chapters: self.chapter_count,
                caught_up: false,
                read_fraction: None,
            };
        }
        self.stats_of(&self.counted())
    }

    /// Computes stats and visible chapters from a single `default_visible` pass when unchosen.
    pub fn stats_and_visible(&self) -> (Stats, Vec<Value>) {
        if !self.scanlators_chosen {
            let visible = self.visible();
            let stats = self.stats_of(&visible);
            (stats, visible)
        } else {
            (self.stats(), self.visible())
        }
    }

    /// Single-pass unread, caught-up, and progress fraction over an already-filtered slice.
    pub fn stats_of(&self, list: &[Value]) -> Stats {
        let colliding = self.colliding_urls();
        let mark = |c: &Value| {
            let key = chapter_state_key_with(&self.source, c, colliding.as_ref());
            self.marks.get(key.as_ref()).copied()
        };
        let latest_read = list.iter().position(|c| mark(c) == Some(true));
        let (mut read_count, mut unread) = (0usize, 0usize);
        for (i, c) in list.iter().enumerate() {
            match mark(c) {
                Some(true) => read_count += 1,
                Some(false) => unread += 1,
                None => unread += latest_read.is_some_and(|r| i < r) as usize,
            }
        }
        let caught_up = (self.progress.is_some() || !self.marks.is_empty()) && !list.is_empty() && read_count == list.len();
        let read_fraction = self.progress.as_ref().filter(|_| !list.is_empty()).map(|p| {
            let partial = match list.iter().position(|c| chapter_state_key_with(&self.source, c, colliding.as_ref()) == p.chapter_url.as_str()) {
                Some(i) if mark(&list[i]) != Some(true) && p.pages > 0 => ((p.page + 1) as f32 / p.pages as f32).min(1.),
                _ => 0.,
            };
            ((read_count as f32 + partial) / list.len() as f32).min(1.)
        });
        Stats { unread, not_read: list.len() - read_count, total_chapters: list.len(), caught_up, read_fraction }
    }

    /// Marks chapters read or unread by hand.
    pub fn mark_chapters(&mut self, urls: &[String], read: bool, duplicates: bool) {
        if read && duplicates {
            let selected: std::collections::HashSet<&str> = urls.iter().map(String::as_str).collect();
            let colliding = colliding_chapter_urls(&self.source, &self.chapters);
            let mut extra = Vec::new();
            for group in duplicate_chapters(&self.chapters) {
                let keys: Vec<String> = group
                    .iter()
                    .map(|i| chapter_state_key_with(&self.source, &self.chapters[*i], colliding.as_ref()).into_owned())
                    .collect();
                if keys.iter().any(|k| selected.contains(k.as_str())) {
                    extra.extend(keys);
                }
            }
            drop(colliding);
            for k in extra {
                self.marks.insert(k.clone(), true);
                self.chapter_progress.remove(&k);
            }
        }
        self.mark(urls, read);
    }

    pub fn mark(&mut self, urls: &[String], read: bool) {
        for url in urls {
            self.marks.insert(url.clone(), read);
            self.chapter_progress.remove(url);
        }
    }

    pub fn set_progress(&mut self, p: Progress) {
        let pages = if p.pages > 0 { p.pages } else { self.chapter_progress.get(&p.chapter_url).map_or(0, |old| old.pages) };
        self.chapter_progress.insert(p.chapter_url.clone(), ChapterProgress { page: p.page, pages });
        self.progress = Some(p);
    }

    pub fn clear_progress(&mut self) {
        self.progress = None;
        self.chapter_progress.clear();
    }

    #[cfg(test)]
    pub fn resume_page(&self, url: &str) -> usize {
        self.resume_page_with(url, false)
    }

    pub fn resume_page_with(&self, url: &str, preserve_read: bool) -> usize {
        if !preserve_read && self.marks.get(url) == Some(&true) {
            return 0;
        }
        self.chapter_progress.get(url).filter(|p| p.partial()).map_or(0, |p| p.page)
    }

    /// Where Continue reading lands in `list`, which is newest first.
    pub fn resume_at(&self, list: &[Value]) -> Option<(usize, usize)> {
        let colliding = self.colliding_urls();
        let src = self.source.as_str();
        let first_unread = || {
            list.iter()
                .enumerate()
                .rev()
                .find(|(_, c)| {
                    let k = chapter_state_key_with(src, c, colliding.as_ref());
                    self.marks.get(k.as_ref()) != Some(&true)
                })
                .map(|(i, _)| (i, 0))
        };
        let Some(p) = &self.progress else { return first_unread() };
        if let Some(i) = list.iter().position(|c| chapter_state_key_with(src, c, colliding.as_ref()) == p.chapter_url.as_str()) {
            return Some((i, p.page));
        }
        // The saved chapter isn't listed, so go on to the next unread one after it and never back.
        // If it no longer exists in the chapter list at all, fall back to the first unread chapter.
        let Some(at) = self.chapters.iter().position(|c| chapter_state_key_with(src, c, colliding.as_ref()) == p.chapter_url.as_str()) else {
            return first_unread();
        };
        self.chapters[..at]
            .iter()
            .rev()
            .filter(|c| {
                let k = chapter_state_key_with(src, c, colliding.as_ref());
                self.marks.get(k.as_ref()) != Some(&true)
            })
            .find_map(|c| {
                let ck = chapter_state_key_with(src, c, colliding.as_ref());
                list.iter().position(|l| chapter_state_key_with(src, l, colliding.as_ref()) == ck)
            })
            .map(|i| (i, 0))
    }

    pub fn seed_chapter_progress(&mut self) {
        if let Some(p) = &self.progress
            && !self.marks.contains_key(&p.chapter_url)
        {
            self.chapter_progress
                .entry(p.chapter_url.clone())
                .or_insert(ChapterProgress { page: p.page, pages: p.pages });
        }
    }

    /// Migrates legacy linear `progress` into explicit per-chapter `marks` once.
    pub fn migrate_read_marks(&mut self) {
        if self.independent_chapters {
            return;
        }
        self.independent_chapters = true;
        let Some(p) = &self.progress else { return };
        let mut list = self.visible();
        let colliding = colliding_chapter_urls(&self.source, &self.chapters);
        if !list.iter().any(|c| chapter_state_key_with(&self.source, c, colliding.as_ref()) == p.chapter_url.as_str()) {
            list = self.chapters.to_vec();
        }
        let Some(r) = list.iter().position(|c| chapter_state_key_with(&self.source, c, colliding.as_ref()) == p.chapter_url.as_str()) else { return };
        let finished = p.pages > 0 && p.page + 1 >= p.pages;
        let keys: Vec<String> = list
            .iter()
            .enumerate()
            .filter(|(i, _)| *i > r || (*i == r && finished))
            .filter_map(|(_, c)| {
                let k = chapter_state_key_with(&self.source, c, colliding.as_ref());
                (!k.is_empty()).then(|| k.into_owned())
            })
            .collect();
        drop(colliding);
        for key in keys {
            self.marks.entry(key).or_insert(true);
        }
    }

    /// The highest chapter number read, which is what trackers count. Falls back to how many chapters are read.
    pub fn read_number(&self) -> f32 {
        let mut list = self.visible();
        let colliding = self.colliding_urls();
        if self.progress.as_ref().is_some_and(|p| !list.iter().any(|c| chapter_state_key_with(&self.source, c, colliding.as_ref()) == p.chapter_url.as_str())) {
            list = (*self.chapters).clone();
        }
        let flags = self.read_flags(&list);
        let read: Vec<&Value> = list.iter().zip(flags).filter(|(_, r)| *r).map(|(c, _)| c).collect();
        let highest = read.iter().filter_map(|c| crate::chapter_num::chapter_number(c)).fold(0., f64::max) as f32;
        match highest {
            n if n > 0. => n,
            _ if !read.is_empty() => read.len() as f32,
            _ => self.progress.as_ref().and_then(|p| crate::chapter_num::name_number(&p.chapter_name)).unwrap_or(0.) as f32,
        }
    }

    pub fn toggle_bookmark(&mut self, url: &str) {
        if !self.bookmarks.remove(url) {
            self.bookmarks.insert(url.to_string());
        }
    }

    pub(super) fn last_active(&self) -> i64 {
        self.progress.as_ref().map_or(self.added_at, |p| p.at.max(self.added_at))
    }
}

pub fn scanlator(c: &Value) -> &str {
    c["scanlator"].as_str().filter(|s| !s.is_empty()).unwrap_or("Unknown")
}

pub fn scanlator_counts(chapters: &[Value]) -> Vec<(String, usize)> {
    let mut index: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    let mut groups: Vec<(String, usize)> = vec![];
    for c in chapters {
        let s = scanlator(c);
        match index.get(s) {
            Some(&i) => groups[i].1 += 1,
            None => {
                index.insert(s, groups.len());
                groups.push((s.to_string(), 1));
            }
        }
    }
    groups.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| crate::chapter_num::natural_cmp(&a.0, &b.0)));
    groups
}

/// A chapter's number as a whole one, so it can be compared.
pub(super) fn number_key(c: &Value) -> Option<i64> {
    crate::chapter_num::number_key(c)
}

/// The language in names like "[en] Group", from MangaDex.
fn group_language(group: &str) -> Option<String> {
    crate::chapter_num::group_language(group)
}

/// Keep language variants and ambiguous multi-part releases independent.
pub fn duplicate_chapters(chapters: &[Value]) -> Vec<Vec<usize>> {
    use std::collections::{HashMap, HashSet};
    let mut groups = HashMap::new();
    for (i, c) in chapters.iter().enumerate() {
        if c["url"].as_str().is_none_or(str::is_empty) {
            continue;
        }
        let parsed = crate::chapter_num::parse_value(c);
        let Some(n) = parsed.number.filter(|v| v.is_finite() && *v >= 0.0 && *v < (i64::MAX as f64 / 2000.0)).map(|v| (v * 1000.0).round() as i64) else {
            continue;
        };
        groups.entry((n, parsed.part, parsed.lang)).or_insert_with(Vec::new).push(i);
    }
    groups.into_values().filter(|rows| {
        if rows.len() < 2 {
            return false;
        }
        let mut seen = HashSet::new();
        rows.iter().all(|&i| seen.insert(scanlator(&chapters[i])))
    }).collect()
}

/// Collision-aware variant of default chapter selection that resolves merged chapter state keys by `(source, url)` when sources collide.
pub fn default_visible_for(
    primary_source: &str,
    chapters: &[Value],
    reading: Option<&str>,
    marks: &std::collections::BTreeMap<String, bool>,
) -> Vec<Value> {
    use std::collections::HashMap;
    let colliding = (!primary_source.is_empty())
        .then(|| colliding_chapter_urls(primary_source, chapters))
        .flatten();
    let is_read = |c: &Value| {
        let k = chapter_state_key_with(primary_source, c, colliding.as_ref());
        !k.is_empty() && marks.get(k.as_ref()) == Some(&true)
    };
    let is_reading = |c: &Value| {
        reading.is_some() && Some(chapter_state_key_with(primary_source, c, colliding.as_ref()).as_ref()) == reading
    };
    let groups = scanlator_counts(chapters);
    let mut history: HashMap<&str, (usize, bool)> = HashMap::new();
    for c in chapters {
        let h = history.entry(scanlator(c)).or_default();
        h.0 += is_read(c) as usize;
        h.1 |= is_reading(c);
    }
    // The most read group, then the one being read, then the biggest
    let Some(main) = groups.iter().rev().map(|(g, _)| g.as_str()).max_by_key(|g| history[g]) else { return vec![] };

    let mut numbers: HashMap<&str, HashSet<i64>> = HashMap::new();
    let mut read_by: HashMap<i64, Vec<&str>> = HashMap::new();
    let main_lang = group_language(main);
    for c in chapters.iter().filter(|c| group_language(scanlator(c)) == main_lang) {
        let Some(n) = number_key(c) else { continue };
        numbers.entry(scanlator(c)).or_default().insert(n);
        if is_read(c) {
            read_by.entry(n).or_default().push(scanlator(c));
        }
    }
    let mut pick: HashMap<i64, &str> = HashMap::new();
    let mut next = Some(main);
    while let Some(group) = next {
        for n in numbers.remove(group).unwrap_or_default() {
            pick.entry(n).or_insert(group);
        }
        // Whichever group fills the most gaps goes next
        next = groups
            .iter()
            .rev()
            .filter_map(|(g, _)| Some((numbers.get(g.as_str())?.iter().filter(|n| !pick.contains_key(n)).count(), g.as_str())))
            .filter(|(gaps, _)| *gaps > 0)
            .max_by_key(|(gaps, _)| *gaps)
            .map(|(_, g)| g);
    }
    // A release that was read stands in for an unread one
    for (n, by) in read_by {
        if !by.contains(&pick[&n]) {
            pick.insert(n, by[0]);
        }
    }
    if let Some(c) = chapters.iter().find(|c| is_reading(c))
        && let Some(n) = number_key(c)
    {
        pick.insert(n, scanlator(c));
    }

    let (mut list, others): (Vec<&Value>, Vec<&Value>) = chapters
        .iter()
        .filter(|c| match number_key(c) {
            Some(n) => pick.get(&n) == Some(&scanlator(c)),
            None => scanlator(c) == main || is_reading(c),
        })
        .partition(|c| scanlator(c) == main);
    // Late uploads still go where their number belongs
    for c in others {
        let n = number_key(c);
        let at = list.iter().rposition(|o| number_key(o).is_some_and(|o| Some(o) >= n)).map_or(0, |i| i + 1);
        list.insert(at, c);
    }
    list.into_iter().cloned().collect()
}

pub fn visible_chapters(chapters: &[Value], hidden: &[String]) -> Vec<Value> {
    chapters.iter().filter(|c| !hidden.iter().any(|h| h == scanlator(c))).cloned().collect()
}


pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}


pub fn ago(ms: i64, now: i64) -> String {
    let mins = (now - ms).max(0) / 60_000;
    match mins {
        0 => "just now".into(),
        1..60 => format!("{mins} min ago"),
        60..1440 => format!("{}h ago", mins / 60),
        1440..2880 => "Yesterday".into(),
        2880..10080 => format!("{} days ago", mins / 1440),
        10080..20160 => "1 week ago".into(),
        _ => crate::time::ymd(ms),
    }
}

/// Whether the extension saved opaque site data (such as a stable numeric ID) on a manga or chapter.
pub fn has_memo(memo: &Value) -> bool {
    memo.as_object().is_some_and(|m| !m.is_empty())
}

/// Returns a copy of `saved` with `found["memo"]` attached when non-empty and different.
pub fn with_found_id(saved: &Value, found: &Value) -> Option<Value> {
    let memo = Some(&found["memo"]).filter(|m| has_memo(m) && **m != saved["memo"])?;
    let mut manga = saved.clone();
    manga["memo"] = memo.clone();
    Some(manga)
}

/// Finds a series by its exact saved URL (preferring library over history entries) or by its recorded `siteUrl`.
pub(crate) fn find_series_arc(series: &[Arc<Series>], source: &str, url: &str) -> Option<usize> {
    let rank = |s: &Series| if s.in_library { 2u8 } else if s.progress.is_some() { 1 } else { 0 };
    series
        .iter()
        .enumerate()
        .filter(|(_, s)| s.source == source && (s.url() == url || s.site_url() == Some(url)))
        .max_by_key(|(ix, s)| (rank(s), s.url() == url, std::cmp::Reverse(*ix)))
        .map(|(ix, _)| ix)
}

fn ch_url(c: &Value) -> &str {
    c["url"].as_str().unwrap_or_default()
}

fn url_tail(url: &str) -> &str {
    url.trim_end_matches('/').rsplit('/').next().unwrap_or_default()
}

fn ch_release(c: &Value) -> Option<(i64, &str)> {
    crate::migrate::chapter_number(c).map(|n| ((n * 1000.).round() as i64, scanlator(c)))
}

/// Compares chapter lists by release number, scanlator, and approximate upload date (>=3 known, >=90% match).
pub(crate) fn same_chapters(old: &[Value], new: &[Value]) -> bool {
    const MONTH: i64 = 31 * 24 * 3600 * 1000;
    let mut dates: std::collections::HashMap<(i64, &str), Vec<i64>> = std::collections::HashMap::new();
    for c in new {
        if let Some(r) = ch_release(c) {
            dates.entry(r).or_default().push(c["dateUpload"].as_i64().unwrap_or(0));
        }
    }
    let known: Vec<_> = old
        .iter()
        .filter_map(|c| Some((ch_release(c)?, c["dateUpload"].as_i64().unwrap_or(0))))
        .collect();
    let near = |a: i64, b: i64| a <= 0 || b <= 0 || (a - b).abs() <= MONTH;
    let found = known
        .iter()
        .filter(|(r, at)| dates.get(r).is_some_and(|d| d.iter().any(|&d| near(d, *at))))
        .count();
    known.len() >= 3 && found * 10 >= known.len() * 9
}

pub(crate) fn moved_chapters(s: &Series, new: &[Value]) -> std::collections::HashMap<String, String> {
    const MONTH: i64 = 31 * 24 * 3600 * 1000;
    let listed: std::collections::HashSet<&str> = new.iter().map(ch_url).collect();
    let mut tails: std::collections::HashMap<&str, Vec<&str>> = Default::default();
    let mut releases: std::collections::HashMap<(i64, &str), Vec<(i64, &str)>> = Default::default();
    for c in new {
        tails.entry(url_tail(ch_url(c))).or_default().push(ch_url(c));
        if let Some(r) = ch_release(c) {
            releases.entry(r).or_default().push((c["dateUpload"].as_i64().unwrap_or(0), ch_url(c)));
        }
    }
    let is_primary = |c: &Value| c["_sourceId"].as_str().is_none_or(|x| x.is_empty() || x == s.source.as_str());
    let saved: std::collections::HashMap<&str, &Value> = s
        .chapters
        .iter()
        .filter(|c| is_primary(c))
        .map(|c| (ch_url(c), c))
        .collect();
    let used = s
        .marks
        .keys()
        .chain(&s.bookmarks)
        .chain(s.chapter_progress.keys())
        .chain(s.progress.as_ref().map(|p| &p.chapter_url));
    let gone = saved
        .keys()
        .copied()
        .chain(used.map(String::as_str))
        .filter(|u| !u.is_empty() && !u.starts_with(MERGED_KEY_PREFIX) && !listed.contains(u));
    gone.filter_map(|u| {
        let by_tail = tails.get(url_tail(u)).filter(|l| l.len() == 1).map(|l| l[0]);
        let to = by_tail.or_else(|| {
            let old_ch = saved.get(u)?;
            let r = ch_release(old_ch)?;
            let list = releases.get(&r)?;
            if list.len() == 1 {
                return Some(list[0].1);
            }
            let at = old_ch["dateUpload"].as_i64().unwrap_or(0);
            let near: Vec<&str> = list
                .iter()
                .filter(|(d, _)| at <= 0 || *d <= 0 || (*d - at).abs() <= MONTH)
                .map(|(_, url)| *url)
                .collect();
            (near.len() == 1).then(|| near[0])
        })?;
        Some((u.to_string(), to.to_string()))
    })
    .collect()
}

pub(crate) fn move_chapters(s: &mut Series, new: &[Value]) {
    let moved = moved_chapters(s, new);
    if moved.is_empty() {
        return;
    }
    for (from, to) in &moved {
        if let Some(read) = s.marks.remove(from) {
            s.marks.entry(to.clone()).and_modify(|r| *r |= read).or_insert(read);
        }
        if s.bookmarks.remove(from) {
            s.bookmarks.insert(to.clone());
        }
        if let Some(p) = s.chapter_progress.remove(from) {
            s.chapter_progress.entry(to.clone()).or_insert(p);
        }
    }
    if let Some(p) = &mut s.progress
        && let Some(to) = moved.get(&p.chapter_url)
    {
        p.chapter_url = to.clone();
    }
    let primary_src = s.source.clone();
    let is_primary = |c: &Value| c["_sourceId"].as_str().is_none_or(|x| x.is_empty() || x == primary_src.as_str());
    if s.chapters.iter().any(|c| is_primary(c) && moved.contains_key(ch_url(c))) {
        for c in Arc::make_mut(&mut s.chapters) {
            if is_primary(c)
                && let Some(to) = moved.get(ch_url(c))
            {
                c["url"] = to.clone().into();
            }
        }
    }
}

fn join_series(s: &mut Series, other: &Series, new: &[Value]) {
    let mut other = other.clone();
    move_chapters(&mut other, new);
    s.history_cleared_at = s.history_cleared_at.max(other.history_cleared_at);
    for (url, read) in other.marks {
        s.marks.entry(url).and_modify(|r| *r |= read).or_insert(read);
    }
    s.bookmarks.extend(other.bookmarks);
    for (url, p) in other.chapter_progress {
        s.chapter_progress.entry(url).or_insert(p);
    }
    if let Some(p) = other
        .progress
        .filter(|p| p.at > s.history_cleared_at && s.progress.as_ref().is_none_or(|mine| p.at > mine.at))
    {
        s.progress = Some(p);
    }
    for t in other.tracks {
        if !s.tracks.iter().any(|mine| mine.tracker == t.tracker) {
            s.tracks.push(t);
        }
    }
    for c in other.categories {
        if !s.categories.contains(&c) {
            s.categories.push(c);
        }
    }
    for g in other.hidden_scanlators {
        if !s.hidden_scanlators.contains(&g) {
            s.hidden_scanlators.push(g);
        }
    }
    s.scanlators_chosen |= other.scanlators_chosen;
    s.independent_chapters |= other.independent_chapters;
    if s.manga.get("memo").is_none()
        && let Some(memo) = other.manga.get("memo").filter(|v| v.is_object() && v.as_object().is_some_and(|o| !o.is_empty()))
    {
        s.manga["memo"] = memo.clone();
    }
    merge_reader_prefs_into(&mut s.reader, &other.reader);
    s.auto_download = s.auto_download.or(other.auto_download);
    if other.in_library && !s.in_library {
        (s.in_library, s.added_at) = (true, other.added_at);
    }
}

/// Records a verified site URL move/rename on `series`, remapping chapter URLs and merging any split duplicate entry.
pub(crate) fn follow_rename_slice(
    series: &mut [Arc<Series>],
    source: &str,
    url: &str,
    site: Option<&str>,
    chapters: &[Value],
) -> bool {
    let Some(ix) = series.iter().position(|s| s.source == source && s.url() == url) else {
        return false;
    };
    let Some(site) = site.filter(|site| !site.is_empty() && *site != url && same_chapters(&series[ix].chapters, chapters)) else {
        if series[ix].site_url().is_some()
            && let Some(m) = Arc::make_mut(&mut series[ix]).manga.as_object_mut()
        {
            m.remove("siteUrl");
            return true;
        }
        return false;
    };
    let mut changed = series[ix].site_url() != Some(site);
    let moved_any = !moved_chapters(&series[ix], chapters).is_empty();
    if changed || moved_any {
        let s = Arc::make_mut(&mut series[ix]);
        if moved_any {
            move_chapters(s, chapters);
            changed = true;
        }
        s.manga["siteUrl"] = site.into();
    }
    let other = series
        .iter()
        .position(|s| s.source == source && s.url() == site && (s.in_library || s.progress.is_some()));
    if let Some(other_ix) = other.filter(|&o| o != ix && same_chapters(&series[o].chapters, chapters)) {
        let copy = {
            let gone = Arc::make_mut(&mut series[other_ix]);
            let copy = gone.clone();
            // Keep a synced entry until the removal propagates through sync.
            gone.in_library = false;
            gone.progress = None;
            if gone.sync.is_none() && gone.sync1.is_none() {
                gone.marks.clear();
                gone.bookmarks.clear();
                gone.chapter_progress.clear();
                gone.tracks.clear();
                gone.reader = None;
            }
            copy
        };
        join_series(Arc::make_mut(&mut series[ix]), &copy, chapters);
        changed = true;
    }
    changed
}
