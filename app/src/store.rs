//! What Nano remembers between runs, in one JSON file saved a second after each change.

use gpui::Context;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod actor;
mod db;
mod maintenance;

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
    /// The categories it's in, by their `order`, as Mihon's backup does.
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
    /// Materialized chapter count from SQLite when chapters are lazily unloaded.
    #[serde(skip)]
    pub chapter_count: usize,
    /// Materialized unread count from SQLite when chapters are lazily unloaded.
    #[serde(skip)]
    pub unread_count: usize,
    /// Whether `chapters` has been loaded from SQLite (false only for lazily skipped rows).
    #[serde(skip, default = "default_true")]
    pub chapters_loaded: bool,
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
}

/// One chapter read event stored locally for the multi-chapter History log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadEvent {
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
#[derive(Clone, Debug, PartialEq, Eq)]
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

pub(super) fn merge_reader_prefs_into(target: &mut Option<ReaderPrefs>, donor: &Option<ReaderPrefs>) {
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
    if t.is_empty() {
        *target = None;
    }
}

pub(super) fn merge_series_override_into(target: &mut SeriesOverride, donor: &SeriesOverride) -> bool {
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedSearch {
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

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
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
            chapter_count: 0,
            unread_count: 0,
            chapters_loaded: true,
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

    pub fn title_key(title: &str) -> String {
        title.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
    }

    pub fn matches_add(&self, source: &str, url: &str, title_key: &str, tracks: &[Track]) -> bool {
        self.in_library && (self.source != source || self.url() != url)
            && ((!title_key.is_empty() && Self::title_key(self.title()) == title_key)
                || tracks.iter().any(|t| t.tracker > 0 && t.media_id > 0
                    && self.tracks.iter().any(|other| other.tracker == t.tracker && other.media_id == t.media_id)))
    }

    pub fn title(&self) -> &str {
        self.manga["title"].as_str().unwrap_or("Untitled")
    }

    pub fn visible(&self) -> Vec<Value> {
        if self.scanlators_chosen {
            visible_chapters(&self.chapters, &self.hidden_scanlators)
        } else {
            default_visible(&self.chapters, self.progress.as_ref().map(|p| p.chapter_url.as_str()), &self.marks)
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

        // Each group's rank for a number, where the lowest wins
        let mut ranks: std::collections::HashMap<(i64, &str), (bool, bool, bool, usize)> = Default::default();
        for (i, c) in self.chapters.iter().enumerate() {
            // Older numbers only a hidden group has don't count
            let Some(n) = numbers[i].filter(|n| visible.contains(n) || newest.is_none_or(|top| *n > top)) else { continue };
            let rank = ranks.entry((n, scanlator(c))).or_insert((false, !shown(c), true, i));
            // One group can use a number twice, for parts
            rank.0 |= !flags[i];
            rank.2 &= c["url"].as_str() != reading;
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

    pub fn reading_index(&self) -> Option<usize> {
        let p = self.progress.as_ref()?;
        self.visible().iter().position(|c| c["url"] == p.chapter_url.as_str())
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
        let current_partial = match list.iter().position(|c| c["url"] == p.chapter_url.as_str()) {
            Some(i) if !flags[i] && p.pages > 0 => ((p.page + 1) as f32 / p.pages as f32).min(1.),
            _ => 0.,
        };
        Some(((read_count + current_partial) / total as f32).min(1.))
    }

    /// Whether each chapter in `list` (newest first) is read: older than the one being read, finished, or marked by hand.
    pub fn read_flags(&self, list: &[Value]) -> Vec<bool> {
        list.iter()
            .map(|c| self.marks.get(c["url"].as_str().unwrap_or_default()) == Some(&true))
            .collect()
    }
    /// Whether each chapter counts as new: newer than the one being read, or marked unread.
    /// An unstarted series has nothing new, so its whole list isn't a backlog.
    /// Whether each chapter counts as new: explicitly marked unread, or unread and newer than the latest read chapter.
    /// An unstarted series without manual unread marks has nothing new, so its whole list isn't a backlog.
    pub fn new_flags(&self, list: &[Value]) -> Vec<bool> {
        let flags = self.read_flags(list);
        let latest_read = flags.iter().position(|r| *r);
        list.iter()
            .enumerate()
            .map(|(i, c)| {
                let url = c["url"].as_str().unwrap_or_default();
                self.marks.get(url) == Some(&false)
                    || latest_read.is_some_and(|r| i < r && !flags[i])
            })
            .collect()
    }

    #[cfg(test)]
    pub fn caught_up(&self) -> bool {
        let list = self.counted();
        (self.progress.is_some() || !self.marks.is_empty()) && !list.is_empty() && self.read_flags(&list).iter().all(|r| *r)
    }

    pub fn unread(&self) -> usize {
        self.new_flags(&self.counted()).iter().filter(|n| **n).count()
    }

    /// What the library shows for this series.
    pub fn stats(&self) -> Stats {
        if !self.chapters_loaded {
            return Stats {
                unread: self.unread_count,
                not_read: self.unread_count,
                caught_up: self.chapter_count > 0 && self.unread_count == 0,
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
        let mark = |c: &Value| self.marks.get(c["url"].as_str().unwrap_or_default()).copied();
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
            let partial = match list.iter().position(|c| c["url"] == p.chapter_url.as_str()) {
                Some(i) if mark(&list[i]) != Some(true) && p.pages > 0 => ((p.page + 1) as f32 / p.pages as f32).min(1.),
                _ => 0.,
            };
            ((read_count as f32 + partial) / list.len() as f32).min(1.)
        });
        Stats { unread, not_read: list.len() - read_count, caught_up, read_fraction }
    }

    /// Marks chapters read or unread by hand.
    pub fn mark_chapters(&mut self, urls: &[String], read: bool, duplicates: bool) {
        if read && duplicates {
            let selected: std::collections::HashSet<_> = urls.iter().map(String::as_str).collect();
            for group in duplicate_chapters(&self.chapters) {
                let url = |i: &usize| self.chapters[*i]["url"].as_str().unwrap_or_default();
                if group.iter().any(|i| selected.contains(url(i))) {
                    for i in &group {
                        self.marks.insert(url(i).into(), true);
                        self.chapter_progress.remove(url(i));
                    }
                }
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
        fn url(c: &Value) -> &str {
            c["url"].as_str().unwrap_or_default()
        }
        let first_unread = || {
            list.iter()
                .enumerate()
                .rev()
                .find(|(_, c)| self.marks.get(url(c)) != Some(&true))
                .map(|(i, _)| (i, 0))
        };
        let Some(p) = &self.progress else { return first_unread() };
        if let Some(i) = list.iter().position(|c| url(c) == p.chapter_url) {
            return Some((i, p.page));
        }
        // The saved chapter isn't listed, so go on to the next unread one after it and never back.
        // If it no longer exists in the chapter list at all, fall back to the first unread chapter.
        let Some(at) = self.chapters.iter().position(|c| url(c) == p.chapter_url) else {
            return first_unread();
        };
        self.chapters[..at]
            .iter()
            .rev()
            .filter(|c| self.marks.get(url(c)) != Some(&true))
            .find_map(|c| list.iter().position(|l| url(l) == url(c)))
            .map(|i| (i, 0))
    }

    pub fn seed_chapter_progress(&mut self) {
        if !self.chapter_progress.is_empty() {
            return;
        }
        if let Some(p) = &self.progress
            && self.marks.get(&p.chapter_url) != Some(&false)
        {
            self.chapter_progress.insert(p.chapter_url.clone(), ChapterProgress { page: p.page, pages: p.pages });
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
        if !list.iter().any(|c| c["url"] == p.chapter_url.as_str()) {
            list = self.chapters.to_vec();
        }
        let Some(r) = list.iter().position(|c| c["url"] == p.chapter_url.as_str()) else { return };
        let finished = p.pages > 0 && p.page + 1 >= p.pages;
        for (i, c) in list.iter().enumerate() {
            if (i > r || (i == r && finished))
                && let Some(url) = c["url"].as_str().filter(|u| !u.is_empty()) {
                    self.marks.entry(url.to_string()).or_insert(true);
                }
        }
    }

    /// The highest chapter number read, which is what trackers count. Falls back to how many chapters are read.
    pub fn read_number(&self) -> f32 {
        let mut list = self.visible();
        if self.progress.as_ref().is_some_and(|p| !list.iter().any(|c| c["url"] == p.chapter_url.as_str())) {
            list = (*self.chapters).clone();
        }
        let flags = self.read_flags(&list);
        let read: Vec<&Value> = list.iter().zip(flags).filter(|(_, r)| *r).map(|(c, _)| c).collect();
        let highest = read.iter().filter_map(|c| crate::migrate::chapter_number(c)).fold(0., f64::max) as f32;
        match highest {
            n if n > 0. => n,
            _ if !read.is_empty() => read.len() as f32,
            _ => self.progress.as_ref().and_then(|p| crate::migrate::name_number(&p.chapter_name)).unwrap_or(0.) as f32,
        }
    }

    pub fn toggle_bookmark(&mut self, url: &str) {
        if !self.bookmarks.remove(url) {
            self.bookmarks.insert(url.to_string());
        }
    }

    fn last_active(&self) -> i64 {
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
    groups.sort_by_key(|(g, n)| (std::cmp::Reverse(*n), g.clone()));
    groups
}

/// A chapter's number as a whole one, so it can be compared.
fn number_key(c: &Value) -> Option<i64> {
    crate::migrate::chapter_number(c).map(|n| (n * 1000.).round() as i64)
}

/// The language in names like "[en] Group", from MangaDex.
fn group_language(group: &str) -> Option<&str> {
    let (tag, _) = group.strip_prefix('[')?.split_once(']')?;
    let lang = tag.split('-').next()?;
    ((2..=3).contains(&lang.len()) && lang.bytes().all(|b| b.is_ascii_lowercase())).then_some(tag)
}

/// Keep language variants and ambiguous multi-part releases independent.
pub fn duplicate_chapters(chapters: &[Value]) -> Vec<Vec<usize>> {
    use std::collections::{HashMap, HashSet};
    let mut groups = HashMap::new();
    for (i, c) in chapters.iter().enumerate() {
        if c["url"].as_str().is_none_or(str::is_empty) {
            continue;
        }
        let Some(n) = number_key(c) else { continue };
        groups.entry((n, group_language(scanlator(c)))).or_insert_with(Vec::new).push(i);
    }
    groups.into_values().filter(|rows| {
        if rows.len() < 2 {
            return false;
        }
        let mut seen = HashSet::new();
        rows.iter().all(|&i| seen.insert(scanlator(&chapters[i])))
    }).collect()
}

/// Until the user picks, one main group with its gaps filled by others.
pub fn default_visible(chapters: &[Value], reading: Option<&str>, marks: &std::collections::BTreeMap<String, bool>) -> Vec<Value> {
    use std::collections::{HashMap, HashSet};
    let is_read = |c: &Value| c["url"].as_str().is_some_and(|u| marks.get(u) == Some(&true));
    let is_reading = |c: &Value| reading.is_some() && c["url"].as_str() == reading;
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
    for c in chapters.iter().filter(|c| group_language(scanlator(c)) == group_language(main)) {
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

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct CardOptions {
    pub columns: usize,
    pub hide_subtitle: bool,
    pub resume_button: bool,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct CategoryView {
    pub sort: String,
    pub reversed: bool,
    pub display: String,
    pub size: String,
    pub cards: CardOptions,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct FetchTimes {
    pub checked: i64,
    pub fetched: i64,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct MergedSource {
    pub source: String,
    pub source_name: String,
    pub url: String,
    pub title: String,
    pub was_in_library: bool,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct DynamicCategory {
    pub id: i64,
    pub name: String,
    pub query: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct LibraryOptions {
    pub group: String,
    pub separate_views: bool,
    pub cards: CardOptions,
    pub categories: std::collections::BTreeMap<i64, CategoryView>,
    pub times: std::collections::BTreeMap<String, FetchTimes>,
    pub recent_sources: Vec<String>,
    pub updated_at: i64,
    pub merged_sources: std::collections::BTreeMap<String, Vec<MergedSource>>,
    /// When true, active Library filters match with OR instead of AND.
    pub filter_or: bool,
    /// Persisted Global Search history (most recent first, max 8).
    pub recent_global_searches: Vec<String>,
    /// Chapter list sort key: 0 = Source order, 1 = Number, 2 = Upload date, 3 = Alphabetical.
    pub chapter_sort: u8,
    /// Saved query-driven smart categories shown alongside regular categories.
    pub dynamic_categories: Vec<DynamicCategory>,
    /// Custom source categories mapping category name -> sorted source IDs.
    pub source_categories: std::collections::BTreeMap<String, Vec<String>>,
    /// Active canonical tracker-status filter buckets (1..=5).
    pub tracker_statuses: Vec<i64>,
}

impl LibraryOptions {
    pub fn series_key(source: &str, url: &str) -> String {
        format!("{source}\u{1}{url}")
    }
}

/// Plain settings with no side effects, changed through `edit_prefs`.
#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Prefs {
    /// Unset means sized for this machine.
    #[serde(default)]
    pub host_heap_mb: Option<u32>,
    #[serde(default)]
    pub vertical_reader: bool,
    /// Paged mode turns pages right to left, as most manga reads.
    #[serde(default)]
    pub right_to_left: bool,
    /// Paged mode shows two pages side by side when neither is a wide spread.
    #[serde(default)]
    pub double_page: bool,
    /// Double mode shows the first page alone, for chapters whose spreads pair one page off.
    #[serde(default)]
    pub shift_pages: bool,
    /// Space in px between side-by-side pages (double mode) and stacked pages (vertical mode).
    #[serde(default)]
    pub page_gap: u32,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    #[serde(default)]
    pub auto_download: bool,
    #[serde(default)]
    pub fonts: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub reader_fullscreen: bool,
    #[serde(default)]
    pub chapters_oldest_first: bool,
    /// No cover behind the series header.
    #[serde(default)]
    pub hide_cover_hero: bool,
    /// Empty for the Library, else "updates", "history" or a category id.
    #[serde(default)]
    pub start_on: String,
    #[serde(default)]
    pub updates_off: bool,
    #[serde(default)]
    pub last_update_check: i64,
    #[serde(default)]
    pub dismissed_update: String,
    #[serde(default)]
    pub source_order: Vec<String>,
    /// Packages of the extensions kept at the top of the sidebar and the installed list
    #[serde(default)]
    pub pinned: Vec<String>,
    /// What a migration leaves behind, and whether it deletes the old downloads
    #[serde(default)]
    pub migrate_skip_chapters: bool,
    #[serde(default)]
    pub migrate_skip_categories: bool,
    #[serde(default)]
    pub migrate_delete_downloads: bool,
    /// Empty means the default folder inside Nano's data.
    #[serde(default)]
    pub download_dir: String,
    #[serde(default)]
    pub download_format: crate::downloads::Format,
    /// Show downloaded chapter counts on Library covers.
    #[serde(default)]
    pub download_badge: bool,
    /// Where NSFW sources are hidden.
    #[serde(default)]
    pub nsfw: Nsfw,
    /// Ids of the sources the repos flag as NSFW, remembered so they stay hidden after their extension is removed.
    #[serde(default)]
    pub nsfw_sources: Vec<String>,
    /// Same, for sources in extensions that mix 18+ content in with the rest.
    #[serde(default)]
    pub mixed_sources: Vec<String>,
    /// Categories marked NSFW, by their `order`.
    #[serde(default)]
    pub nsfw_categories: Vec<i64>,
    /// Theme preset id ("" or "kuro" for the default warm-dark Kuro theme with Violet accent; "yomi" for dark-void Violet; legacy "nano" maps to "kuro").
    #[serde(default)]
    pub theme: String,
    /// Accent override preset id ("" keeps the theme's accent).
    #[serde(default)]
    pub accent: String,
    /// Tint series page accents from the cover art.
    #[serde(default)]
    pub adaptive_accent: bool,
    /// Persisted Library view state.
    #[serde(default)]
    pub library_filter: String,
    #[serde(default)]
    pub library_sort: String,
    #[serde(default)]
    pub library_reversed: bool,
    /// "", "compact", "cover", or "list".
    #[serde(default)]
    pub library_display: String,
    /// "", "small", or "large".
    #[serde(default)]
    pub library_card_size: String,
    /// Show horizontal category tabs with series counts instead of only the dial.
    #[serde(default)]
    pub category_tabs: bool,
    /// Category automatically assigned to newly added library entries.
    #[serde(default)]
    pub default_category: Option<i64>,
    /// Categories hidden from Library tabs until revealed.
    #[serde(default)]
    pub hidden_categories: Vec<i64>,
    /// Show compact source badges on Library covers.
    #[serde(default)]
    pub show_source_badge: bool,
    /// Show History as a date-grouped list instead of a cover grid.
    #[serde(default)]
    pub history_list: bool,
    /// Reader background: "", "black", "dark", "white", "paper", or "auto".
    #[serde(default)]
    pub reader_bg: String,
    /// Paged scaling: "", "width", "height", or "original".
    #[serde(default)]
    pub reader_scale: String,
    /// Max column width in vertical mode (0 = 900, 9999 = full width).
    #[serde(default)]
    pub reader_column_w: u32,
    /// Show a minimal progress corner indicator while reader controls are hidden.
    #[serde(default)]
    pub reader_hud: bool,
    /// Reader page brightness dim preset (0 = 100%, else 85 / 70 / 55).
    #[serde(default)]
    pub reader_brightness: u32,
    /// Reader colour filter: "", "warm", "grayscale", or "invert".
    #[serde(default)]
    pub reader_tint: String,
    /// Paged tap zone layout: "", "kindle", or "none".
    #[serde(default)]
    pub reader_tap_zones: String,
    /// Vertical auto-scroll speed in px/s (0 = 65).
    #[serde(default)]
    pub auto_scroll_speed: u32,
    /// Updates tab layout: "" = compact rows, "cards", or "grouped".
    #[serde(default)]
    pub updates_view: String,
    #[serde(default)]
    pub hide_unread_badge: bool,
    #[serde(default)]
    pub show_lang_badge: bool,
    #[serde(default)]
    pub show_status_badge: bool,
    #[serde(default)]
    pub reader_crop_borders: bool,
    #[serde(default)]
    pub reader_split_wide: bool,
    #[serde(default)]
    pub reader_keep_zoom: bool,
    /// "", "fit", "top", or "center".
    #[serde(default)]
    pub reader_zoom_start: String,
    /// Pages to preload ahead (0 = 3).
    #[serde(default)]
    pub reader_preload: u32,
    /// Mark chapter read threshold % (0 = 100%, else 75 or 90).
    #[serde(default)]
    pub reader_mark_read_pct: u32,
    /// Horizontal padding % in vertical reader (0, 5, 10, 15, 20).
    #[serde(default)]
    pub reader_side_padding: u32,
    #[serde(default)]
    pub reader_disable_vertical_zoom: bool,
    /// Warm tint overlay alpha (0 = default 28, else 10..60).
    #[serde(default)]
    pub reader_warm_strength: u32,
    #[serde(default)]
    pub reader_skip_read: bool,
    #[serde(default)]
    pub reader_skip_duplicates: bool,
    #[serde(default)]
    pub skip_fetch_metadata: bool,
    #[serde(default)]
    pub skip_fetch_chapters: bool,
    #[serde(default)]
    pub smart_updates: bool,
    #[serde(default)]
    pub aggressive_pages: bool,
    #[serde(default)]
    pub split_tall: bool,
    #[serde(default)]
    pub auto_webtoon: bool,
    #[serde(default)]
    pub chapter_numbers: bool,
    #[serde(default)]
    pub show_excluded_updates: bool,
    #[serde(default)]
    pub download_ahead: u32,
    #[serde(default)]
    pub chapter_filter: String,
    #[serde(default)]
    pub library_options: LibraryOptions,
    #[serde(default)]
    pub mark_duplicates_read: bool,
    #[serde(default)]
    pub hide_library_feed: bool,
    #[serde(default)]
    pub hide_library_browse: bool,
    #[serde(default)]
    pub reader_skip_filtered: bool,
    #[serde(default)]
    pub auto_delete_read: bool,
    #[serde(default)]
    pub auto_delete_keep_bookmarked: bool,
    /// Max parallel chapter downloads (0 = 2).
    #[serde(default)]
    pub download_concurrency: u32,
    /// Automatic .tachibk backup interval in hours (0 = off, 24 = daily, 168 = weekly).
    #[serde(default)]
    pub auto_backup_hours: u32,
    /// Auto backups to retain (0 = 5).
    #[serde(default)]
    pub auto_backup_count: u32,
    #[serde(default)]
    pub auto_backup_dir: String,
    #[serde(default)]
    pub last_auto_backup: i64,
    /// Automatic library refresh interval in hours (0 = off).
    #[serde(default)]
    pub auto_update_hours: u32,
    #[serde(default)]
    pub last_library_update: i64,
    #[serde(default)]
    pub update_skip_completed: bool,
    #[serde(default)]
    pub update_skip_with_unread: bool,
    #[serde(default)]
    pub update_skip_not_started: bool,
    /// Custom folder for Local Source CBZ/ZIP/image folders (empty = data_dir/local).
    #[serde(default)]
    pub local_dir: String,
    /// Scanlator label format: "" = full, "title" = group only, "compact" = hidden.
    #[serde(default)]
    pub scanlator_display: String,
    #[serde(default)]
    pub auto_link_tracker: bool,
    /// SHA-256 hash for optional hidden-category privacy lock.
    #[serde(default)]
    pub privacy_pin_hash: String,
    /// JSON list of user-created themes.
    #[serde(default)]
    pub custom_themes_json: String,
    #[serde(default)]
    pub pure_black: bool,
    #[serde(default)]
    pub relative_timestamps: bool,
    /// "", "dmy", "mdy", or "short".
    #[serde(default)]
    pub date_format: String,
    #[serde(default)]
    pub custom_user_agent: String,
    #[serde(default)]
    pub auto_delete_on_manual_mark: bool,
    #[serde(default)]
    pub auto_delete_excluded_cats: Vec<i64>,
    #[serde(default)]
    pub reader_hidden_buttons: Vec<String>,
    #[serde(default)]
    pub preserve_position_on_read: bool,
    #[serde(default)]
    pub track_on_mark_read: bool,
    #[serde(default)]
    pub track_two_way_sync: bool,
    #[serde(default)]
    pub discord_rpc: bool,
    #[serde(default)]
    pub discord_client_id: String,
    #[serde(default)]
    pub tag_sort_tags: String,
    #[serde(default)]
    pub show_empty_categories: bool,
    #[serde(default)]
    pub reader_smart_scale: bool,
    #[serde(default)]
    pub reader_invert_double: bool,
    #[serde(default)]
    pub reader_center_margin: u32,
    #[serde(default)]
    pub reader_show_tap_zones: bool,
    /// "", "12h", or "24h".
    #[serde(default)]
    pub time_format: String,
    #[serde(default)]
    pub hide_updates_nav: bool,
    #[serde(default)]
    pub hide_history_nav: bool,
    #[serde(default)]
    pub hide_feed_nav: bool,
    #[serde(default)]
    pub allow_unredacted_logs: bool,
    #[serde(default)]
    pub webdav_url: String,
    #[serde(default)]
    pub webdav_user: String,
    #[serde(default)]
    pub webdav_pass: String,
    /// "", "auto" (double on wide viewports, single on narrow viewports).
    #[serde(default)]
    pub reader_page_layout: String,
    #[serde(default)]
    pub reader_rotate_wide: bool,
    #[serde(default)]
    pub reader_disable_zoom_in: bool,
    #[serde(default)]
    pub reader_disable_zoom_out: bool,
    #[serde(default)]
    pub reader_tap_invert: bool,
    #[serde(default)]
    pub reader_tap_smaller: bool,
    /// "", "standard", or "kindle".
    #[serde(default)]
    pub reader_vertical_tap_zones: String,
    #[serde(default)]
    pub reader_always_transition: bool,
    #[serde(default)]
    pub reader_force_horizontal_seekbar: bool,
    /// Max concurrent page downloads per chapter (0 = 2, range 1..=3).
    #[serde(default)]
    pub download_page_concurrency: u32,
    #[serde(default)]
    pub download_skip_queue_retry: bool,
    #[serde(default)]
    pub download_group_by_source: bool,
    /// Opt-in: delete downloaded files after a library removal commits past the undo window.
    #[serde(default)]
    pub auto_delete_on_remove: bool,
    /// Package names of sideloaded extensions explicitly trusted by the user.
    #[serde(default)]
    pub trusted_extensions: Vec<String>,
    /// Show History entries in wide Panorama cover cards instead of vertical Grid/List.
    #[serde(default)]
    pub history_panorama: bool,
    /// Require PIN or Windows Hello on launch (and optionally after idle).
    #[serde(default)]
    pub app_lock_enabled: bool,
    /// Minutes of inactivity before auto-locking (0 = launch only).
    #[serde(default)]
    pub app_lock_idle_mins: u32,
    /// Allow Windows Hello (fingerprint / face / Windows PIN) to unlock App Lock & hidden categories.
    #[serde(default)]
    pub app_lock_hello: bool,
    /// Optional AES-256 password for newly packed and opened CBZ archives (DPAPI-encrypted in DB).
    #[serde(default)]
    pub cbz_password: String,
    /// Optional Google Drive OAuth Bearer token (DPAPI-encrypted in DB).
    #[serde(default)]
    pub gdrive_token: String,
    /// Continuously sync backup snapshots to WebDAV in the background.
    #[serde(default)]
    pub webdav_auto_sync: bool,
    #[serde(default)]
    pub webdav_last_sync: i64,
    /// Self-hosted server type: "komga", "kavita", or "suwayomi".
    #[serde(default)]
    pub self_hosted_kind: String,
    #[serde(default)]
    pub self_hosted_url: String,
    #[serde(default)]
    pub self_hosted_user: String,
    /// API key / password / Bearer token (DPAPI-encrypted in DB).
    #[serde(default)]
    pub self_hosted_key: String,
    /// DNS-over-HTTPS provider: "", "cloudflare", "google", "quad9", "adguard", or "custom".
    #[serde(default)]
    pub doh_provider: String,
    #[serde(default)]
    pub doh_url: String,
    /// Optional HTTP/HTTPS/SOCKS proxy URL for Rust HTTP callers (DPAPI-encrypted in DB).
    #[serde(default)]
    pub proxy_url: String,
    /// Trust OS native root certificates (`rustls-native-certs`) in addition to Mozilla WebPki.
    #[serde(default)]
    pub use_native_certs: bool,
    /// Explicit opt-in allowing plain `http://` outside localhost for remote credentials/proxies.
    #[serde(default)]
    pub allow_insecure_http: bool,
    /// Data Saver image compression/proxy mode.
    #[serde(default)]
    pub data_saver: bool,
    /// Compression quality 40..=90 (0 = 65).
    #[serde(default)]
    pub data_saver_quality: u32,
    #[serde(default)]
    pub data_saver_proxy: String,
    /// Session diagnostic log level: "" (info), "error", "warn", "debug".
    #[serde(default)]
    pub log_level: String,
    /// Optional MangaDex OAuth refresh token for auto-renewal (DPAPI-encrypted in DB).
    #[serde(default)]
    pub mangadex_refresh_token: String,
    /// Windows Media OCR language tag ("", "ja", "ko", "en-US").
    #[serde(default)]
    pub ocr_lang: String,
    /// App icon mode: "" (auto match theme), "dark" (Obsidian), "amoled" (True Black), "light" (Crisp Pearl).
    #[serde(default)]
    pub app_icon_mode: String,
    /// App icon style: "" (`GlyphOnly` default transparent kanji), "brush", "borderless", "bordered", "neon", "panel", "eclipse",
    /// "glass", "hanko", "cyber", "peel", or "filled".
    #[serde(default)]
    pub app_icon_shape: String,
    /// App icon kanji slug ("" defaults to `"gen"` / `玄`).
    #[serde(default)]
    pub app_icon_glyph: String,
    /// When true, keeps the signature KuroYomi Violet palette instead of tinting to the app accent.
    #[serde(default)]
    pub app_icon_fixed_accent: bool,
    /// off again on next launch
    #[serde(skip)]
    pub incognito: bool,
}

impl Prefs {
    /// Returns a privacy-safe copy of preferences for diagnostic bundle export.
    pub fn redacted_for_diag(&self) -> Self {
        let mut p = self.clone();
        p.webdav_pass.clear();
        p.gdrive_token.clear();
        p.self_hosted_key.clear();
        p.cbz_password.clear();
        p.mangadex_refresh_token.clear();
        p.privacy_pin_hash.clear();
        p.webdav_url.clear();
        p.webdav_user.clear();
        p.self_hosted_url.clear();
        p.self_hosted_user.clear();
        p.doh_url.clear();
        p.proxy_url.clear();
        p.data_saver_proxy.clear();
        p.download_dir.clear();
        p.auto_backup_dir.clear();
        p.local_dir.clear();
        p.discord_client_id.clear();
        p.trusted_extensions.clear();
        p.library_options.recent_sources.clear();
        p.library_options.recent_global_searches.clear();
        p.library_options.merged_sources.clear();
        p.library_options.dynamic_categories.clear();
        p.hidden_categories.clear();
        p.nsfw_categories.clear();
        p.nsfw_sources.clear();
        p.mixed_sources.clear();
        p
    }

    pub fn toggle_pin(&mut self, pkg: &str) {
        match self.pinned.iter().position(|p| p == pkg) {
            Some(i) => _ = self.pinned.remove(i),
            None => self.pinned.push(pkg.into()),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Area {
    Library,
    Updates,
    History,
    Downloaded,
    Sources,
    Extensions,
}

/// One switch per place NSFW can show up.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Nsfw {
    /// Hides everywhere, whatever the switches below say.
    pub all: bool,
    /// Counts sources from extensions that mix in 18+ content as NSFW too.
    pub mixed: bool,
    pub library: bool,
    pub updates: bool,
    pub history: bool,
    pub downloaded: bool,
    pub sources: bool,
    pub extensions: bool,
}

impl Default for Nsfw {
    fn default() -> Self {
        Nsfw {
            all: false,
            mixed: true,
            library: false,
            updates: false,
            history: false,
            downloaded: false,
            sources: false,
            extensions: false,
        }
    }
}

impl Nsfw {
    pub fn get(&self, area: Area) -> bool {
        self.all
            || match area {
            Area::Library => self.library,
            Area::Updates => self.updates,
            Area::History => self.history,
            Area::Downloaded => self.downloaded,
            Area::Sources => self.sources,
            Area::Extensions => self.extensions,
        }
    }
}

#[derive(Serialize, Deserialize, Default, Clone)]
struct Data {
    #[serde(default)]
    series: Vec<Series>,
    #[serde(default)]
    languages: std::collections::HashMap<String, Vec<String>>,
    #[serde(default)]
    sites: std::collections::HashMap<String, Vec<String>>,
    #[serde(default)]
    zoom: Option<f32>,
    #[serde(default)]
    solver_url: String,
    #[serde(default)]
    page_cache_mb: Option<u32>,
    #[serde(flatten)]
    prefs: Prefs,
    #[serde(default)]
    sync: crate::sync::Config,
    #[serde(default)]
    repos: Vec<crate::extensions::Repo>,
    #[serde(default)]
    categories: Vec<Category>,
    /// Categories were added, renamed or removed here since the last sync.
    #[serde(default)]
    categories_changed: bool,
    /// Deleted categories that have no uid, by name.
    #[serde(default)]
    deleted_categories: Vec<String>,
    /// Deletions still to send, by uid.
    #[serde(default)]
    deleted_category_uids: Vec<i64>,
    /// Tracker sign-ins, by Mihon's tracker id.
    #[serde(default)]
    trackers: std::collections::BTreeMap<i64, crate::track::Login>,
}

#[derive(Clone)]
pub enum SyncStatus {
    Idle,
    Syncing,
    Done(i64),
    Failed(String),
}

/// Tracks background persistence/delete threads (`keep_a_backup`, `record_read_event`,
/// `record_session`, `downloads::delete`) so shutdown drains them before closing SQLite.
static BG_THREADS: std::sync::LazyLock<Mutex<Vec<std::thread::JoinHandle<()>>>> =
    std::sync::LazyLock::new(|| Mutex::new(Vec::new()));

pub fn spawn_bg(name: &'static str, f: impl FnOnce() + Send + 'static) {
    let handle = std::thread::Builder::new().name(name.into()).spawn(f);
    if let Ok(h) = handle {
        let mut guard = BG_THREADS.lock().unwrap_or_else(|e| e.into_inner());
        guard.retain(|t| !t.is_finished());
        guard.push(h);
    }
}

pub fn drain_bg() {
    let handles = {
        let mut guard = BG_THREADS.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *guard)
    };
    for h in handles {
        let _ = h.join();
    }
}

pub struct Store {
    library_urls: std::cell::OnceCell<std::collections::HashMap<String, std::collections::HashSet<String>>>,
    path: PathBuf,
    db: actor::DbActor,
    history_undo_gen: u64,
    /// What was just removed from the library, for Undo, and when
    library_undo: Vec<Series>,
    library_undo_at: Instant,
    data: Data,
    saving: bool,
    dirty: bool,
    meta_dirty: bool,
    series_dirty_all: bool,
    dirty_series_keys: std::collections::HashSet<(String, String)>,
    library_gen: u64,
    pub sync_status: SyncStatus,
    /// A sync was asked for while one was running
    sync_again: bool,
    /// The last tracker update that failed, shown on the series page.
    pub track_error: Option<String>,
    pub update: Option<crate::update::Update>,
    pub update_note: &'static str,
    history_undo: Vec<HistoryEntry>,
    history_events_undo: Vec<ReadEvent>,
    overrides: HashMap<(String, String), SeriesOverride>,
    saved_searches: Vec<SavedSearch>,
}

/// How long a removal can be undone
const UNDO_FOR: Duration = Duration::from_secs(8);

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn remove_wal_files(db_path: &Path) {
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", db_path.display()));
    }
}

impl Store {
    /// Builds the database from a JSON copy of the library, and sets that file aside when it was the live one.
    fn rebuild_from(src: &Path, db_path: &Path, db: &mut db::Db, set_aside: bool) -> Option<Data> {
        let mut data = std::fs::read(src).ok().and_then(|b| {
            serde_json::from_slice::<Data>(&b)
                .map_err(|e| tracing::warn!(target: "store", "{}: {e}", src.display()))
                .ok()
        })?;
        Self::migrate_legacy_category_ids(&mut data);
        for s in &mut data.series {
            s.migrate_read_marks();
            s.seed_chapter_progress();
        }
        // Built beside the real file and moved in once complete, so a crash can't leave half a library.
        let staging = db_path.with_extension("db.new");
        let _ = std::fs::remove_file(&staging);
        remove_wal_files(&staging);
        let built = {
            let mut tmp = db::Db::new(staging.clone());
            let res = tmp.save(data.clone());
            tmp.checkpoint_and_close();
            res
        };
        remove_wal_files(&staging);
        if let Err(e) = built {
            let _ = std::fs::remove_file(&staging);
            tracing::error!(target: "store", "{}: {e}", staging.display());
            return Some(data);
        }
        db.checkpoint_and_close();
        remove_wal_files(db_path);
        if crate::fs_util::rename_retry(&staging, db_path).is_err() {
            let _ = std::fs::remove_file(&staging);
            return Some(data);
        }
        *db = db::Db::new(db_path.to_path_buf());
        match db.load() {
            Ok(Some(stored)) => {
                if set_aside {
                    let _ = crate::fs_util::rename_retry(src, &src.with_extension("json.pre-sqlite"));
                }
                Some(stored)
            }
            _ => Some(data),
        }
    }

    fn migrate_legacy_category_ids(data: &mut Data) {
        if data.categories.is_empty()
            || !data.categories.iter().all(|category| category.id == 0)
        {
            return;
        }

        let mut category_ids = HashMap::new();

        for category in &mut data.categories {
            category.id = category.order + 1;
            category_ids.insert(category.order, category.id);
        }

        let category_orders: HashMap<i64, i64> = data
            .categories
            .iter()
            .map(|category| (category.id, category.order))
            .collect();

        // Convert the series' category references from orders to IDs.
        for series in &mut data.series {
            series.categories = series
                .categories
                .iter()
                .filter_map(|order| category_ids.get(order).copied())
                .collect();

            // Convert category references in the previous sync snapshots too.
            if let Some(meta) = &mut series.sync {
                meta.sent.categories = meta
                    .sent
                    .categories
                    .iter()
                    .filter_map(|order| category_ids.get(order).copied())
                    .collect();

                meta.sent.category_orders = meta.sent.categories
                    .iter()
                    .filter_map(|id| category_orders.get(id).copied())
                    .collect();
            }

            if let Some(meta) = &mut series.sync1 {
                meta.sent.categories = meta
                    .sent
                    .categories
                    .iter()
                    .filter_map(|order| category_ids.get(order).copied())
                    .collect();

                meta.sent.category_orders = meta.sent.categories
                    .iter()
                    .filter_map(|id| category_orders.get(id).copied())
                    .collect();
            }
        }

        // Convert NSFW category preferences.
        data.prefs.nsfw_categories = data
            .prefs
            .nsfw_categories
            .iter()
            .filter_map(|order| category_ids.get(order).copied())
            .collect();
    }

    /// Puts the last good database back, atomically replacing the damaged file after clearing stale WAL/SHM files.
    fn restore_backup(db_path: &Path, db: &mut db::Db) -> Option<Data> {
        let backup = db_path.with_extension("db.bak");
        let tmp = db_path.with_extension("db.restore");
        let _ = std::fs::remove_file(&tmp);
        std::fs::copy(&backup, &tmp).ok()?;
        db.checkpoint_and_close();
        remove_wal_files(db_path);
        if crate::fs_util::rename_retry(&tmp, db_path).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return None;
        }
        *db = db::Db::new(db_path.to_path_buf());
        match db.load() {
            Ok(Some(data)) => {
                tracing::warn!(target: "store", "{} restored from {}", db_path.display(), backup.display());
                Some(data)
            }
            _ => {
                *db = db::Db::new(db_path.to_path_buf());
                let _ = std::fs::remove_file(db_path);
                remove_wal_files(db_path);
                None
            }
        }
    }

    /// With no usable database, takes the library from the first copy that reads: library.json, the last backup, the copy kept at the upgrade.
    fn recover(path: &Path, db_path: &Path, db: &mut db::Db) -> Data {
        Self::rebuild_from(path, db_path, db, true)
            .or_else(|| Self::restore_backup(db_path, db))
            .or_else(|| Self::rebuild_from(&path.with_extension("json.pre-sqlite"), db_path, db, false))
            .unwrap_or_default()
    }

    /// Keeps an unreadable database, and its write-ahead log so that is not applied to the next one.
    fn set_aside(db_path: &Path) {
        for (from, to) in [("db", "db.broken"), ("db-wal", "db.broken-wal"), ("db-shm", "db.broken-shm")] {
            let to = db_path.with_extension(to);
            let _ = std::fs::remove_file(&to);
            let _ = crate::fs_util::rename_retry(&db_path.with_extension(from), &to);
        }
    }

    /// A fresh copy of the database once per launch, so a bad one costs the last session and not the library.
    fn keep_a_backup(db_path: &Path) {
        let (from, to) = (db_path.to_path_buf(), db_path.with_extension("db.bak"));
        let run = move || {
            if let Err(e) = db::backup(&from, &to) {
                tracing::warn!(target: "store", "backup {}: {e}", to.display());
            }
        };
        if cfg!(test) {
            run();
        } else {
            spawn_bg("db-backup", run);
        }
    }

    /// Ask before `load`, which would set a newer library aside.
    pub fn too_new(path: &Path) -> bool {
        db::too_new(&path.with_extension("db"))
    }

    pub fn load(path: PathBuf) -> Self {
        let db_path = path.with_extension("db");
        let mut db = db::Db::new(db_path.clone());
        let mut data: Data = match db.load_lazy_non_library() {
            Ok(Some(data)) => data,
            Ok(None) => Self::recover(&path, &db_path, &mut db),
            Err(e) => {
                tracing::error!(target: "store", "{}: {e}", db_path.display());
                db = db::Db::new(db_path.clone());
                Self::set_aside(&db_path);
                Self::recover(&path, &db_path, &mut db)
            }
        };
        if db_path.exists() {
            Self::keep_a_backup(&db_path);
        }
        for s in &mut data.series {
            if !s.chapters_loaded && !s.independent_chapters {
                let key = format!("{}\u{1}{}", s.source, s.url());
                if let Ok(ch) = db.load_chapters_for(&key) {
                    s.chapters = ch;
                    s.chapters_loaded = true;
                }
            }
            s.migrate_read_marks();
            s.seed_chapter_progress();
        }
        let overrides = db.load_overrides().unwrap_or_default();
        let saved_searches = db.load_saved_searches().unwrap_or_default();
        crate::net::set_redact_logs(!data.prefs.allow_unredacted_logs);
        crate::net::configure(
            &data.prefs.doh_provider,
            &data.prefs.doh_url,
            &data.prefs.proxy_url,
            data.prefs.use_native_certs,
            data.prefs.allow_insecure_http,
            &data.prefs.custom_user_agent,
        );
        crate::downloads::set_cbz_password(&data.prefs.cbz_password);
        crate::downloads::set_data_saver(data.prefs.data_saver, data.prefs.data_saver_quality);
        crate::diag::set_level(&data.prefs.log_level);
        crate::app_icon::configure(
            &data.prefs.app_icon_mode,
            &data.prefs.app_icon_shape,
            &data.prefs.app_icon_glyph,
            data.prefs.app_icon_fixed_accent,
        );
        Store {
            library_urls: Default::default(),
            history_undo_gen: 0,
            library_undo: vec![],
            library_undo_at: Instant::now(),
            path,
            db: actor::DbActor::spawn(db),
            data,
            saving: false,
            dirty: false,
            meta_dirty: false,
            series_dirty_all: false,
            dirty_series_keys: Default::default(),
            library_gen: 1,
            sync_again: false,
            sync_status: SyncStatus::Idle,
            track_error: None,
            update: None,
            update_note: "",
            history_undo: vec![],
            history_events_undo: vec![],
            overrides,
            saved_searches,
        }
    }

    /// One lookup per discovery card, rebuilt only when the library changes.
    pub fn in_library(&self, source: &str, url: &str) -> bool {
        self.library_urls.get_or_init(|| {
            let mut index = std::collections::HashMap::new();
            for s in self.data.series.iter().filter(|s| s.in_library) {
                index.entry(s.source.clone()).or_insert_with(std::collections::HashSet::new).insert(s.url().to_string());
            }
            index
        }).get(source).is_some_and(|urls| urls.contains(url))
    }

    pub fn get(&self, source: &str, url: &str) -> Option<&Series> {
        self.data
            .series
            .iter()
            .find(|s| s.source == source && s.url() == url)
    }

    /// Whether series from this source stay out of `area`.
    pub fn hides(&self, area: Area, source: &str) -> bool {
        let p = &self.data.prefs;
        p.nsfw.get(area)
            && (p.nsfw_sources.iter().any(|s| s == source)
                || (p.nsfw.mixed && p.mixed_sources.iter().any(|s| s == source)))
    }

    /// Whether a series stays out of `area` because of NSFW settings (source or category).
    /// Prefer [`Self::is_visible`] for UI/export gates so PIN-locked `hidden_categories` apply too.
    pub fn hides_series(&self, area: Area, s: &Series) -> bool {
        let p = &self.data.prefs;
        self.hides(area, &s.source)
            || (p.nsfw.get(area) && s.categories.iter().any(|c| p.nsfw_categories.contains(c)))
    }

    /// Whether all of a series's assigned categories are marked hidden (PIN-locked).
    /// Uncategorized series and series also belonging to a visible category return `false`.
    pub fn is_in_hidden_category(&self, s: &Series) -> bool {
        let hidden = &self.data.prefs.hidden_categories;
        !hidden.is_empty() && !s.categories.is_empty() && s.categories.iter().all(|c| hidden.contains(c))
    }

    /// Single visibility check combining NSFW rules for `area` and PIN-locked `hidden_categories`.
    /// When `hidden_unlocked` is `false`, series whose categories are all hidden stay hidden.
    pub fn is_visible(&self, area: Area, s: &Series, hidden_unlocked: bool) -> bool {
        !self.hides_series(area, s) && (hidden_unlocked || !self.is_in_hidden_category(s))
    }

    /// Whether a series is in the library AND visible in `area` while hidden categories are locked.
    /// Uses the cached `in_library` index first so non-library cards remain O(1).
    pub fn in_visible_library(&self, area: Area, source: &str, url: &str) -> bool {
        self.in_library(source, url)
            && self.get(source, url).is_some_and(|s| self.is_visible(area, s, false))
    }

    #[cfg(test)]
    pub(crate) fn test_setup(&mut self, cats: Vec<Category>, series: Vec<Series>, f: impl FnOnce(&mut Prefs)) {
        self.data.categories = cats;
        self.data.series = series;
        f(&mut self.data.prefs);
        self.library_urls = Default::default();
    }

    /// Whether the category's tab is left off the Library page.
    pub fn hides_category(&self, id: i64) -> bool {
        let p = &self.data.prefs;
        p.nsfw.get(Area::Library) && p.nsfw_categories.contains(&id)
    }

    pub fn library(&self) -> Vec<&Series> {
        let mut list: Vec<_> = self.data.series.iter().filter(|s| s.in_library).collect();
        list.sort_by_key(|s| -s.last_active());
        list
    }

    pub fn history(&self) -> Vec<&Series> {
        let mut list: Vec<_> = self
            .data
            .series
            .iter()
            .filter(|s| s.progress.is_some())
            .collect();
        list.sort_by_key(|s| -s.progress.as_ref().map_or(0, |p| p.at));
        list
    }

    pub fn update<T>(
        &mut self,
        source: &str,
        source_name: &str,
        manga: &Value,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Series) -> T,
    ) -> T {
        let url = manga["url"].as_str().unwrap_or_default();
        let existed = self.data.series.iter().position(|s| s.source == source && s.url() == url);
        let ix = match existed {
            Some(ix) => ix,
            None => {
                self.data.series.push(Series::new(source.into(), source_name.into(), manga.clone()));
                self.data.series.len() - 1
            }
        };
        if existed.is_some() && !self.data.series[ix].chapters_loaded {
            self.ensure_chapters_at(ix);
        }
        let was_saved = self.data.series[ix].in_library;
        let has_tracks = !self.data.series[ix].tracks.is_empty();
        let before = if has_tracks { self.data.series[ix].read_number() } else { 0. };
        let before_progress = self.data.series[ix].progress.clone();
        let old_list = self.data.series[ix].chapters.clone();
        let out = f(&mut self.data.series[ix]);
        let current = &self.data.series[ix];
        if current.in_library && !current.chapters.is_empty()
            && (!was_saved || !Arc::ptr_eq(&old_list, &current.chapters))
        {
            let key = LibraryOptions::series_key(source, url);
            let times = self.data.prefs.library_options.times.entry(key).or_default();
            times.checked = now_ms();
            if !was_saved || old_list.len() != current.chapters.len() ||
                !old_list.iter().zip(current.chapters.iter()).all(|(a, b)| a["url"] == b["url"])
            {
                times.fetched = times.checked;
            }
            self.meta_dirty = true;
        } else if was_saved && !current.in_library {
            self.data.prefs.library_options.times.remove(&LibraryOptions::series_key(source, url));
            self.meta_dirty = true;
        }
        let s = &mut self.data.series[ix];
        if was_saved != s.in_library || (s.in_library && s.url() != url) {
            self.library_urls.take();
        }
        if s.progress.as_ref().map(|p| (&p.chapter_url, p.page, p.at)) != before_progress.as_ref().map(|p| (&p.chapter_url, p.page, p.at))
            && let Some(p) = s.progress.clone()
        {
            s.set_progress(p);
        }
        let after_progress = s.progress.clone();
        let final_src = source.to_string();
        let final_url = s.url().to_string();
        let moved_tracks: Vec<Track> = if self.data.prefs.track_on_mark_read && has_tracks && !s.tracks.is_empty() {
            let after = s.read_number();
            if after > before {
                let now = now_ms();
                s.tracks.iter_mut().filter_map(|t| crate::track::advance(t, after, now).then(|| t.clone())).collect()
            } else {
                vec![]
            }
        } else {
            vec![]
        };
        let merged_keys = self.merged_target_keys();
        if !moved_tracks.is_empty() {
            let key = (final_src.clone(), final_url.clone());
            for t in moved_tracks {
                self.push_track(key.clone(), t, cx);
            }
        }
        if after_progress.is_some() && after_progress != before_progress {
            self.history_undo.clear();
            self.history_events_undo.clear();
            if !self.data.prefs.incognito && let Some(p) = &after_progress && !cfg!(test) {
                self.db.record_read_event(
                    final_src.clone(),
                    final_url.clone(),
                    p.chapter_url.clone(),
                    p.chapter_name.clone(),
                    p.page,
                    p.pages,
                    p.at,
                );
            }
        }
        // Re-find index after push_track() because edit_series() may retain/reorder self.data.series.
        if let Some(cur_ix) = self.data.series.iter().position(|s| s.source == final_src && s.url() == final_url) {
            if !Self::keep_series(&self.data.series[cur_ix], &merged_keys) {
                self.data.series.remove(cur_ix);
                self.series_dirty_all = true;
            } else {
                self.dirty_series_keys.insert((final_src, final_url));
            }
        }
        self.save_soon(cx);
        cx.notify();
        out
    }

    fn merged_target_keys(&self) -> std::collections::HashSet<String> {
        self.data
            .prefs
            .library_options
            .merged_sources
            .values()
            .flatten()
            .map(|m| LibraryOptions::series_key(&m.source, &m.url))
            .collect()
    }

    fn keep_series(s: &Series, merged_keys: &std::collections::HashSet<String>) -> bool {
        s.kept() || merged_keys.contains(&LibraryOptions::series_key(&s.source, s.url()))
    }

    pub(crate) fn apply_series_edit<T>(&mut self, f: impl FnOnce(&mut Vec<Series>) -> T) -> T {
        let out = f(&mut self.data.series);
        let merged_keys = self.merged_target_keys();
        self.library_urls.take();
        self.data.series.retain(|s| Self::keep_series(s, &merged_keys));
        self.series_dirty_all = true;
        out
    }

    pub(crate) fn edit_prefs_direct(&mut self, f: impl FnOnce(&mut Prefs)) {
        f(&mut self.data.prefs);
    }

    pub fn local_dir(&self) -> PathBuf {
        let raw = self.data.prefs.local_dir.trim();
        let resolved = crate::portable::resolve(raw);
        if raw.is_empty() || resolved.as_os_str().is_empty() {
            self.dir().join("local")
        } else {
            resolved
        }
    }

    pub fn backup_dir(&self) -> PathBuf {
        let raw = self.data.prefs.auto_backup_dir.trim();
        let resolved = crate::portable::resolve(raw);
        if raw.is_empty() || resolved.as_os_str().is_empty() {
            self.dir().join("backups")
        } else {
            resolved
        }
    }

    pub fn prepare_auto_backup(&self) -> Result<(Vec<u8>, PathBuf, usize), String> {
        let (bytes, _) = self.backup()?;
        let dir = self.backup_dir();
        let keep = if self.data.prefs.auto_backup_count == 0 { 5 } else { self.data.prefs.auto_backup_count as usize };
        Ok((bytes, dir, keep))
    }

    pub fn write_auto_backup(bytes: Vec<u8>, dir: PathBuf, keep: usize) -> Result<PathBuf, String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let secs = now_ms() / 1000;
        let dest = dir.join(format!("kuroyomi-{secs}.tachibk"));
        if let Err(e) = crate::fs_util::atomic_write(&dest, bytes) {
            return Err(format!("{}: {e}", dest.display()));
        }
        if let Ok(entries) = std::fs::read_dir(&dir) {
            let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| {
                    p.extension().is_some_and(|x| x == "tachibk")
                        && p.file_name().is_some_and(|n| {
                            let name = n.to_string_lossy();
                            name.starts_with("kuroyomi-") || name.starts_with("nanoyomi-plus-")
                        })
                })
                .filter_map(|p| std::fs::metadata(&p).ok()?.modified().ok().map(|m| (m, p)))
                .collect();
            files.sort_by_key(|a| std::cmp::Reverse(a.0));
            for (_, old) in files.into_iter().skip(keep) {
                let _ = std::fs::remove_file(old);
            }
        }
        Ok(dest)
    }

    /// Smart library update rules (Mihon/Komikku).
    pub fn should_update_series(&self, s: &Series) -> bool {
        let p = &self.data.prefs;
        if p.update_skip_completed && s.manga["status"].as_i64() == Some(2) {
            return false;
        }
        if p.update_skip_with_unread && s.progress.is_some() && s.stats().not_read > 0 {
            return false;
        }
        if p.update_skip_not_started && s.progress.is_none() && s.marks.is_empty() {
            return false;
        }
        true
    }

    pub fn read_events(&self, limit: usize, cx: &gpui::App) -> gpui::Task<Vec<ReadEvent>> {
        let db = self.db.clone();
        cx.background_executor().spawn(async move {
            db.read_events_ro(limit)
        })
    }

    pub fn remove_history_selection(
        &mut self,
        ids: &[i64],
        timeline: bool,
        keys: &std::collections::HashSet<(String, String)>,
        cx: &mut Context<Self>,
    ) -> bool {
        let deleted_events = if ids.is_empty() {
            vec![]
        } else {
            match self.db.snapshot_and_delete_read_events(ids.to_vec()) {
                Ok(ev) => ev,
                Err(e) => {
                    tracing::warn!(target: "store", "could not snapshot/delete read events: {e}");
                    return false;
                }
            }
        };
        let at = now_ms();
        let merged_keys = self.merged_target_keys();
        let mut dropped = false;
        let mut removed_any = !deleted_events.is_empty();
        self.history_events_undo.extend(deleted_events);
        for series in &mut self.data.series {
            if series.progress.is_none() { continue }
            let key = (series.source.clone(), series.url().to_string());
            if keys.contains(&key) && let Some(entry) = take_progress(series, at, timeline) {
                dropped |= !Self::keep_series(series, &merged_keys);
                self.history_undo.push(entry);
                self.dirty_series_keys.insert(key);
                removed_any = true;
            }
        }
        if dropped {
            self.data.series.retain(|s| Self::keep_series(s, &merged_keys));
            self.series_dirty_all = true;
        }
        if removed_any {
            if !keys.is_empty() {
                self.save_soon(cx);
            }
            self.schedule_undo_dismiss(cx);
        }
        cx.notify();
        true
    }

    pub fn record_session(&self, source: &str, url: &str, seconds: u64, pages: u64, chapters: u64) {
        if self.data.prefs.incognito || (seconds == 0 && pages == 0 && chapters == 0) {
            return;
        }
        let day = crate::manga::ymd(now_ms());
        let key = format!("{source}\u{1}{url}");
        // Routed strictly through the single-writer actor FIFO — zero detached thread races.
        self.db.record_session(day, key, seconds, pages, chapters);
    }

    pub fn session_stats(&self, cx: &gpui::App) -> gpui::Task<Vec<SessionStat>> {
        let db = self.db.clone();
        cx.background_executor().spawn(async move {
            db.session_stats_ro()
        })
    }

    pub fn override_for(&self, source: &str, url: &str) -> Option<&SeriesOverride> {
        self.overrides.get(&(source.to_string(), url.to_string()))
    }

    pub fn display_title<'a>(&'a self, source: &str, url: &str, fallback: &'a str) -> &'a str {
        self.overrides
            .get(&(source.to_string(), url.to_string()))
            .map(|o| o.title.as_str())
            .filter(|t| !t.is_empty())
            .unwrap_or(fallback)
    }

    pub fn set_override(&mut self, source: &str, url: &str, ov: SeriesOverride, cx: &mut Context<Self>) {
        let key = (source.to_string(), url.to_string());
        let db_key = format!("{source}\u{1}{url}");
        if self.db.set_override(db_key, ov.clone()).is_ok() {
            if ov.is_empty() {
                self.overrides.remove(&key);
            } else {
                self.overrides.insert(key, ov);
            }
            self.library_gen = self.library_gen.wrapping_add(1);
            cx.notify();
        }
    }

    pub fn saved_searches(&self, source: &str) -> Vec<SavedSearch> {
        self.saved_searches.iter().filter(|s| s.source == source).cloned().collect()
    }

    pub fn add_saved_search(&mut self, source: &str, name: &str, query: &str, filters_json: &str, cx: &mut Context<Self>) {
        let at = now_ms();
        if let Ok(id) = self.db.add_saved_search(source.to_string(), name.to_string(), query.to_string(), filters_json.to_string(), at) {
            self.saved_searches.insert(0, SavedSearch {
                id,
                source: source.to_string(),
                name: name.to_string(),
                query: query.to_string(),
                filters_json: filters_json.to_string(),
                created_at: at,
            });
            cx.notify();
        }
    }

    pub fn remove_saved_search(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.db.remove_saved_search(id).is_ok() {
            self.saved_searches.retain(|s| s.id != id);
            cx.notify();
        }
    }

    pub fn dir(&self) -> std::path::PathBuf {
        self.path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_default()
    }

    pub fn all_series(&self) -> &[Series] {
        &self.data.series
    }

    pub(crate) fn ensure_chapters_at(&mut self, ix: usize) {
        let Some(s) = self.data.series.get(ix) else { return };
        if s.chapters_loaded {
            return;
        }
        let key = format!("{}\u{1}{}", s.source, s.url());
        if let Ok(ch) = self.db.load_chapters_writer(key) {
            let s = &mut self.data.series[ix];
            s.chapters = ch;
            s.chapters_loaded = true;
            s.chapter_count = s.chapters.len();
            s.unread_count = s.stats().unread;
        }
    }

    /// Lazily loads normalized chapters for one series if it was skipped at startup.
    pub fn ensure_chapters(&mut self, source: &str, url: &str) {
        if let Some(ix) = self.data.series.iter().position(|s| s.source == source && s.url() == url) {
            self.ensure_chapters_at(ix);
        }
    }

    /// Lazily loads chapters for all unloaded series (e.g. before full sync).
    pub fn ensure_all_chapters(&mut self) {
        for ix in 0..self.data.series.len() {
            if !self.data.series[ix].chapters_loaded {
                self.ensure_chapters_at(ix);
            }
        }
    }

    /// Returns a series' chapters without mutating `Store`, loading from the RO connection on demand when lazy.
    pub fn chapters_of(&self, s: &Series) -> Arc<Vec<Value>> {
        if s.chapters_loaded {
            return s.chapters.clone();
        }
        let key = format!("{}\u{1}{}", s.source, s.url());
        self.db
            .chapters_of_ro(&key)
            .unwrap_or_else(|_| s.chapters.clone())
    }

    pub fn edit_series<T>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Vec<Series>) -> T,
    ) -> T {
        let out = self.apply_series_edit(f);
        self.save_soon(cx);
        cx.notify();
        out
    }

    fn merge_overrides(&mut self, keep: &(String, String), donors: &[(String, String)]) {
        let mut merged = self.overrides.get(keep).cloned().unwrap_or_default();
        let mut changed = false;
        for d_key in donors {
            if d_key == keep {
                continue;
            }
            if let Some(d_ov) = self.overrides.get(d_key)
                && merge_series_override_into(&mut merged, d_ov)
            {
                changed = true;
            }
        }
        if changed && !merged.is_empty() {
            let db_key = format!("{}\u{1}{}", keep.0, keep.1);
            if self.db.set_override(db_key, merged.clone()).is_ok() {
                self.overrides.insert(keep.clone(), merged);
            }
        }
    }

    /// Merges duplicate library entries into `keep`, carrying over read marks, bookmarks,
    /// chapter progress, categories, tracks, reader prefs, overrides, and newer progress
    /// matched in O(D + T) by chapter number/name.
    /// Does not delete downloads on disk or erase history on merged-away entries.
    pub fn merge_duplicate_group(
        &mut self,
        keep: &(String, String),
        drop_keys: &[(String, String)],
        cx: &mut Context<Self>,
    ) -> usize {
        let now = now_ms();
        let keep = keep.clone();
        let drop_keys = drop_keys.to_vec();
        let mut merged_donor_keys = Vec::new();
        let merged = self.edit_series(cx, |series| {
            let Some(keep_idx) = series
                .iter()
                .position(|s| s.source == keep.0 && s.url() == keep.1)
            else {
                return 0;
            };
            let mut merged = 0usize;
            let mut donors: Vec<Series> = Vec::new();
            for (src, url) in &drop_keys {
                if src == &keep.0 && url == &keep.1 {
                    continue;
                }
                if let Some(d) = series
                    .iter_mut()
                    .find(|s| s.source == *src && s.url() == *url && s.in_library)
                {
                    let mut snap = d.clone();
                    snap.migrate_read_marks();
                    merged_donor_keys.push((src.clone(), url.clone()));
                    donors.push(snap);
                    d.in_library = false;
                    d.added_at = now;
                    merged += 1;
                }
            }
            if merged == 0 {
                return 0;
            }
            Self::merge_series_into(&mut series[keep_idx], donors);
            merged
        });
        if merged > 0 {
            self.merge_overrides(&keep, &merged_donor_keys);
        }
        merged
    }

    fn merge_series_into(target: &mut Series, donors: Vec<Series>) {
        target.in_library = true;
        target.migrate_read_marks();
        // Build O(T) lookup maps once instead of scanning target chapters per donor chapter.
        let mut by_num: HashMap<i64, String> = HashMap::with_capacity(target.chapters.len());
        let mut by_name: HashMap<String, String> = HashMap::with_capacity(target.chapters.len());
        for nc in target.chapters.iter() {
            let Some(nu) = nc["url"].as_str() else { continue };
            if let Some(k) = number_key(nc) {
                by_num.entry(k).or_insert_with(|| nu.to_owned());
            }
            if let Some(nm) = nc["name"].as_str().filter(|s| !s.is_empty()) {
                by_name.entry(nm.to_lowercase()).or_insert_with(|| nu.to_owned());
            }
        }
        let match_url = |ch: &Value| -> Option<&str> {
            if let Some(k) = number_key(ch)
                && let Some(u) = by_num.get(&k)
            {
                return Some(u.as_str());
            }
            let nm = ch["name"].as_str()?;
            if nm.is_empty() {
                return None;
            }
            by_name.get(&nm.to_lowercase()).map(String::as_str)
        };
        for d in donors {
            target.added_at = match (target.added_at, d.added_at) {
                (0, b) => b,
                (a, 0) => a,
                (a, b) => a.min(b),
            };
            for c in d.categories {
                if !target.categories.contains(&c) {
                    target.categories.push(c);
                }
            }
            for track in d.tracks {
                if !target.tracks.iter().any(|t| t.tracker == track.tracker) {
                    target.tracks.push(track);
                }
            }
            merge_reader_prefs_into(&mut target.reader, &d.reader);
            let mut read_urls = Vec::new();
            let mut unread_urls = Vec::new();
            let mut bm_urls = Vec::new();
            for old_ch in d.chapters.iter() {
                let Some(old_url) = old_ch["url"].as_str() else {
                    continue;
                };
                let mark = d.marks.get(old_url).copied();
                let is_bm = d.bookmarks.contains(old_url);
                let cp = d.chapter_progress.get(old_url).copied();
                if mark.is_none() && !is_bm && cp.is_none() {
                    continue;
                }
                if let Some(nu) = match_url(old_ch) {
                    match mark {
                        Some(true) => read_urls.push(nu.to_string()),
                        Some(false) => unread_urls.push(nu.to_string()),
                        None => {}
                    }
                    if is_bm {
                        bm_urls.push(nu.to_string());
                    }
                    if let Some(cp) = cp {
                        target.chapter_progress.entry(nu.to_string()).or_insert(cp);
                    }
                }
            }
            for u in unread_urls {
                target.marks.entry(u).or_insert(false);
            }
            if !read_urls.is_empty() {
                target.mark(&read_urls, true);
            }
            target.bookmarks.extend(bm_urls);
            if let Some(dp) = d.progress.as_ref() {
                let newer = target.progress.as_ref().is_none_or(|kp| dp.at > kp.at);
                if newer
                    && let Some(mapped) =
                        crate::migrate::map_progress(dp, &d.chapters, &target.chapters)
                {
                    target.set_progress(mapped);
                }
            }
        }
    }

    pub fn best_duplicate_index(
        group: &[Series],
        installed: &dyn Fn(&str) -> bool,
        dl_counts: &[usize],
    ) -> usize {
        group
            .iter()
            .enumerate()
            .max_by_key(|(idx, s)| {
                let dl = dl_counts.get(*idx).copied().unwrap_or(0);
                let read = s
                    .chapters
                    .iter()
                    .filter(|c| c["url"].as_str().is_some_and(|u| s.marks.get(u) == Some(&true)))
                    .count();
                (
                    !s.tracks.is_empty(),
                    dl > 0,
                    dl,
                    s.chapters.len(),
                    read,
                    installed(&s.source),
                    s.progress.is_some(),
                )
            })
            .map_or(0, |(idx, _)| idx)
    }

    pub fn library_undo(&self) -> &[Series] {
        &self.library_undo
    }

    pub fn remove_from_library(&mut self, source: &str, url: &str, cx: &mut Context<Self>) {
        let now = now_ms();
        let removed = self.edit_series(cx, |series| {
            let s = series.iter_mut().find(|s| s.source == source && s.url() == url && s.in_library)?;
            let old = s.clone();
            s.in_library = false;
            s.added_at = now;
            Some(old)
        });
        let Some(old) = removed else { return };
        self.library_undo.push(old);
        let stamp = Instant::now();
        self.library_undo_at = stamp;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(UNDO_FOR).await;
            let _ = this.update(cx, |s, cx| {
                if s.library_undo_at == stamp {
                    s.dismiss_library_undo(cx);
                }
            });
        })
        .detach();
    }

    pub fn undo_library_removal(&mut self, cx: &mut Context<Self>) {
        let removed = std::mem::take(&mut self.library_undo);
        self.edit_series(cx, |series| restore_removed(series, removed));
    }

    fn take_library_undo_deletes(&mut self) -> Vec<(String, String, String)> {
        let removed = std::mem::take(&mut self.library_undo);
        if !self.data.prefs.auto_delete_on_remove || removed.is_empty() {
            return vec![];
        }
        let excluded = self.data.prefs.auto_delete_excluded_cats.clone();
        removed
            .into_iter()
            .filter(|s| excluded.is_empty() || !s.categories.iter().any(|c| excluded.contains(c)))
            .map(|s| (s.source.clone(), s.source_name.clone(), s.title().to_string()))
            .collect()
    }

    pub fn dismiss_library_undo(&mut self, cx: &mut Context<Self>) {
        let dirs_to_delete = self.take_library_undo_deletes();
        if !dirs_to_delete.is_empty() {
            spawn_bg("undo-auto-delete", move || {
                for (id, name, title) in dirs_to_delete {
                    crate::downloads::delete_series_by_name(&id, &name, &title);
                }
            });
        }
        cx.notify();
    }

    pub fn history_undo_count(&self) -> usize {
        if !self.history_undo.is_empty() {
            self.history_undo.len()
        } else {
            self.history_events_undo.len()
        }
    }

    pub fn remove_from_history(&mut self, source: &str, url: &str, cx: &mut Context<Self>) {
        let at = now_ms();
        if let Some(entry) =
            self.edit_series(cx, |series| clear_progress_for(series, source, url, at))
        {
            self.history_undo.push(entry);
            self.schedule_undo_dismiss(cx);
        }
    }

    /// Clears reading progress and Timeline events, keeping snapshots of both for Undo.
    pub fn clear_history(&mut self, cx: &mut Context<Self>) {
        let events = match self.db.snapshot_and_clear_read_events() {
            Ok(snap) => snap,
            Err(e) => {
                tracing::warn!(target: "store", "could not snapshot/clear read events: {e}");
                vec![]
            }
        };
        let at = now_ms();
        let cleared = self.edit_series(cx, |series| clear_all_progress(series, at));
        let any = !cleared.is_empty() || !events.is_empty();
        self.history_undo.extend(cleared);
        self.history_events_undo.extend(events);
        if any {
            self.schedule_undo_dismiss(cx);
        }
    }

    /// Restores series progress and Timeline events from the current Undo snapshot without overwriting newer reading progress.
    pub fn undo_history(&mut self, cx: &mut Context<Self>) {
        if self.history_undo.is_empty() && self.history_events_undo.is_empty() {
            return;
        }
        let saved_events = std::mem::take(&mut self.history_events_undo);
        if !saved_events.is_empty()
            && let Err(e) = self.db.restore_read_events(saved_events)
        {
            tracing::warn!(target: "store", "could not restore read events on undo: {e}");
        }
        let saved = std::mem::take(&mut self.history_undo);
        if !saved.is_empty() {
            self.edit_series(cx, |series| restore_progress_entries(series, saved));
        } else {
            cx.notify();
        }
    }

    pub fn dismiss_history_undo(&mut self, cx: &mut Context<Self>) {
        if !self.history_undo.is_empty() || !self.history_events_undo.is_empty() {
            self.history_undo.clear();
            self.history_events_undo.clear();
            cx.notify();
        }
    }

    fn schedule_undo_dismiss(&mut self, cx: &mut Context<Self>) {
        self.history_undo_gen = self.history_undo_gen.wrapping_add(1);
        let stamp = self.history_undo_gen;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(UNDO_FOR).await;
            let _ = this.update(cx, |s, cx| {
                if s.history_undo_gen == stamp {
                    s.dismiss_history_undo(cx);
                }
            });
        })
        .detach();
    }

    pub fn sync_config(&self) -> &crate::sync::Config {
        &self.data.sync
    }

    /// A new server or key starts over.
    pub fn set_sync_account(&mut self, host: &str, key: &str, cx: &mut Context<Self>) {
        let (host, key) = (host.trim().trim_end_matches('/'), key.trim());
        if self.data.sync.host == host && self.data.sync.key == key {
            return;
        }
        self.data.sync.host = host.into();
        self.data.sync.key = key.into();
        self.data.sync.cursor = 0;
        self.data.sync.v1_etag.clear();
        self.edit_series(cx, |series| {
            series
                .iter_mut()
                .for_each(|s| (s.sync, s.sync1) = (None, None))
        });
    }

    pub fn set_v1_etag(&mut self, etag: String, cx: &mut Context<Self>) {
        self.data.sync.v1_etag = etag;
        self.save_meta(cx);
    }

    pub fn set_sync_cursor(&mut self, cursor: i64, cx: &mut Context<Self>) {
        self.data.sync.cursor = cursor;
        self.save_meta(cx);
    }

    pub fn start_sync(&mut self, cx: &mut Context<Self>) -> Option<crate::sync::Config> {
        let c = &mut self.data.sync;
        if c.host.is_empty() || c.key.is_empty() {
            return None;
        }
        if matches!(self.sync_status, SyncStatus::Syncing) {
            self.sync_again = true;
            return None;
        }
        if c.device_id.is_empty() {
            c.device_id = format!("nano-{:x}-{:x}", now_ms(), std::process::id());
        }
        self.sync_status = SyncStatus::Syncing;
        cx.notify();
        Some(self.data.sync.clone())
    }

    /// True when another sync was asked for in the meantime
    pub fn finish_sync(&mut self, result: Result<usize, String>, cx: &mut Context<Self>) -> bool {
        self.sync_status = match result {
            Ok(_) => SyncStatus::Done(now_ms()),
            Err(e) => SyncStatus::Failed(crate::webdav::redact_log(&e)),
        };
        cx.notify();
        std::mem::take(&mut self.sync_again)
    }

    pub fn zoom(&self) -> f32 {
        self.data.zoom.unwrap_or(1.)
    }

    pub fn set_zoom(&mut self, z: f32, cx: &mut Context<Self>) {
        self.data.zoom = Some(z);
        self.save_meta(cx);
    }

    pub fn repos(&self) -> &[crate::extensions::Repo] {
        &self.data.repos
    }

    pub fn add_repo(&mut self, repo: crate::extensions::Repo, cx: &mut Context<Self>) {
        self.data.repos.retain(|r| r.url != repo.url);
        self.data.repos.push(repo);
        self.save_meta(cx);
    }

    pub fn remove_repo(&mut self, url: &str, cx: &mut Context<Self>) {
        self.data.repos.retain(|r| r.url != url);
        self.save_meta(cx);
    }

    /// In display order.
    pub fn categories(&self) -> Vec<Category> {
        let mut list = self.data.categories.clone();
        list.sort_by_key(|c| c.order);
        list
    }

    fn get_new_category_id(&self) -> i64 {
        self.data.categories.iter().map(|c| c.id).max().unwrap_or(0) + 1
    }

    fn new_category_uid(&self) -> i64 {
        loop {
            let mut buf = [0u8; 8];
            if getrandom::fill(&mut buf).is_err() {
                let base = now_ms().wrapping_abs() ^ ((std::process::id() as i64) << 20);
                let mut candidate = base.max(1);
                while self.data.categories.iter().any(|c| c.uid == candidate) {
                    candidate = candidate.saturating_add(1);
                }
                return candidate;
            }
            let uid = (i64::from_le_bytes(buf) & 0x7fff_ffff_ffff_ffff).max(1);
            if !self.data.categories.iter().any(|c| c.uid == uid) {
                return uid;
            }
        }
    }

    pub fn add_category(&mut self, name: &str, cx: &mut Context<Self>) {
        let name = name.trim();
        if name.is_empty() || self.data.categories.iter().any(|c| c.name.eq_ignore_ascii_case(name)) {
            return;
        }
        // A deleted name can be reused.
        self.data.deleted_categories.retain(|n| *n != name.to_lowercase());
        let id = self.get_new_category_id();
        let order = self.data.categories.iter().map(|c| c.order).max().map_or(1, |o| o + 1);
        // Mihon gives each category a random uid for sync to match on.
        let uid = self.new_category_uid();
        self.data.categories.push(Category { id, name: name.into(), order, flags: 0, uid, version: 1, modified: 0 });
        self.data.categories_changed = true;
        self.save_meta(cx);
        cx.notify();
    }

    pub fn rename_category(&mut self, id: i64, name: &str, cx: &mut Context<Self>) -> bool {
        let name = name.trim();
        if name.is_empty() || self.data.categories.iter().any(|c| c.id != id && c.name.eq_ignore_ascii_case(name)) {
            return false;
        }
        let Some(c) = self.data.categories.iter_mut().find(|c| c.id == id) else { return false };
        if c.name == name {
            return false;
        }
        c.name = name.into();
        c.modified = 0;
        self.data.categories_changed = true;
        self.save_meta(cx);
        cx.notify();
        true
    }

    pub fn default_category_ids(&self) -> Vec<i64> {
        self.data
            .prefs
            .default_category
            .filter(|id| self.data.categories.iter().any(|c| c.id == *id))
            .into_iter()
            .collect()
    }

    pub fn remove_category(&mut self, id: i64, cx: &mut Context<Self>) {
        self.drop_category(id);
        self.series_dirty_all = true;
        self.save_meta(cx);
        cx.notify();
    }

    fn drop_category(&mut self, id: i64) {
        if let Some(c) = self.data.categories.iter().find(|c| c.id == id) {
            // The server only takes deletions by uid.
            if c.uid != 0 {
                self.data.deleted_category_uids.push(c.uid);
            } else {
                self.data.deleted_categories.push(c.name.to_lowercase());
            }
        }
        self.forget_category(id, false);
        self.data.categories_changed = true;
    }

    /// `gone` means the server already dropped it.
    fn forget_category(&mut self, id: i64, gone: bool) {
        self.data.categories.retain(|c| c.id != id);
        for s in &mut self.data.series {
            s.categories.retain(|i| *i != id);
            if gone {
                for m in [&mut s.sync, &mut s.sync1].into_iter().flatten() {
                    if let Some(at) = m.sent.categories.iter().position(|i| *i == id) {
                        m.sent.categories.remove(at);
                        if at < m.sent.category_orders.len() {
                            m.sent.category_orders.remove(at);
                        }
                    }
                }
            }
        }
        // A new category can reuse the number, so forget it here too
        self.data.prefs.nsfw_categories.retain(|i| *i != id);
        self.data.prefs.hidden_categories.retain(|i| *i != id);
        self.data.prefs.auto_delete_excluded_cats.retain(|i| *i != id);
        self.data.prefs.library_options.categories.remove(&id);
        if self.data.prefs.default_category == Some(id) {
            self.data.prefs.default_category = None;
        }
        if self.data.prefs.start_on == id.to_string() {
            self.data.prefs.start_on.clear();
        }
    }

    pub(crate) fn categories_changed(&self) -> bool {
        self.data.categories_changed
    }

    pub(crate) fn deleted_category_uids(&self) -> Vec<i64> {
        self.data.deleted_category_uids.clone()
    }

    /// Clears what a merge carried.
    pub(crate) fn categories_sent(&mut self, sent: &[Category], deleted: &[i64]) {
        self.data.deleted_category_uids.retain(|u| !deleted.contains(u));
        let now = &self.data.categories;
        // Later changes stay marked.
        if now.len() == sent.len() && now.iter().all(|c| sent.iter().any(|s| s.id == c.id && s.order == c.order && s.name == c.name)) {
            self.data.categories_changed = false;
        }
    }

    /// `sent` is what a merge uploaded, or none for a snapshot.
    pub(crate) fn take_categories(&mut self, server: Vec<Category>, sent: Option<&[Category]>) {
        // Forget names the server no longer has.
        self.data.deleted_categories.retain(|n| server.iter().any(|c| c.name.to_lowercase() == *n));
        let absent = self.adopt(server);
        // Only drop what the server has seen.
        let all = sent.is_none() && !self.data.categories_changed;
        for id in absent {
            if all || sent.is_some_and(|s| s.iter().any(|c| c.id == id)) {
                self.forget_category(id, true);
            }
        }
        // Renumbering isn't a change to send.
        let categories = &self.data.categories;
        for s in &mut self.data.series {
            if let Some(m) = &mut s.sync {
                m.sent.category_orders = m.sent.categories.iter().filter_map(|id| category_order_from_id(categories, *id)).collect();
            }
        }
    }

    /// Matches by uid then name, and returns the ids the server lacks.
    fn adopt(&mut self, server: Vec<Category>) -> Vec<i64> {
        let server: Vec<Category> = server
            .into_iter()
            .filter(|c| !(c.uid != 0 && self.data.deleted_category_uids.contains(&c.uid)) && !self.data.deleted_categories.contains(&c.name.to_lowercase()))
            .collect();
        let local = &mut self.data.categories;
        let mut next_id = local.iter().map(|c| c.id).max().unwrap_or(0) + 1;
        let mut left = vec![true; local.len()];
        let mut found: Vec<Option<usize>> = vec![None; server.len()];
        for by_uid in [true, false] {
            for (c, slot) in server.iter().zip(&mut found) {
                if slot.is_none() {
                    *slot = (0..left.len()).find(|&i| left[i] && if by_uid { c.uid != 0 && local[i].uid == c.uid } else { local[i].name.eq_ignore_ascii_case(&c.name) });
                    if let Some(i) = *slot {
                        left[i] = false;
                    }
                }
            }
        }
        for (mut c, slot) in server.into_iter().zip(found) {
            if let Some(i) = slot {
                c.id = local[i].id;
                local[i] = c;
            } else {
                c.id = next_id;
                next_id += 1;
                local.push(c);
            }
        }
        // On a clash the local one moves.
        let mut free = local.iter().map(|c| c.order).max().unwrap_or(0) + 1;
        let mut seen = std::collections::HashSet::new();
        let mut by_rank: Vec<usize> = (0..local.len()).collect();
        by_rank.sort_by_key(|&i| (left.get(i) == Some(&true), local[i].order));
        for i in by_rank {
            if !seen.insert(local[i].order) {
                local[i].order = free;
                free += 1;
                self.data.categories_changed = true;
            }
        }
        (0..left.len()).filter(|&i| left[i]).map(|i| local[i].id).collect()
    }

    /// Categories from a backup file, sent on the next sync.
    pub(crate) fn restore_categories(&mut self, categories: Vec<Category>) {
        if !categories.is_empty() {
            // An old stamp would have the phone drop them again.
            self.adopt(categories.into_iter().map(|c| Category { modified: 0, ..c }).collect());
            self.data.categories_changed = true;
        }
    }

    pub fn reorder_category(
        &mut self,
        from_id: i64,
        to_id: i64,
        cx: &mut Context<Self>,
    ) {
        self.data.categories.sort_by_key(|c| c.order);

        let Some(from) = self.data.categories.iter().position(|c| c.id == from_id) else {
            return;
        };
        let Some(to) = self.data.categories.iter().position(|c| c.id == to_id) else {
            return;
        };

        if from == to {
            return;
        }

        let category = self.data.categories.remove(from);
        self.data.categories.insert(to, category);

        // The vector is now the desired order. Update the Mihon order values.
        for (i, category) in self.data.categories.iter_mut().enumerate() {
            category.order = i as i64;
        }

        self.data.categories_changed = true;
        self.save_meta(cx);
        cx.notify();
    }

    pub fn login(&self, tracker: i64) -> Option<&crate::track::Login> {
        self.data.trackers.get(&tracker)
    }

    pub fn set_login(
        &mut self,
        tracker: i64,
        login: Option<crate::track::Login>,
        cx: &mut Context<Self>,
    ) {
        match login {
            Some(l) => self.data.trackers.insert(tracker, l),
            None => self.data.trackers.remove(&tracker),
        };
        self.save_meta(cx);
        cx.notify();
    }

    /// Saves a track and sends it, refreshing the sign-in first if needed.
    pub fn push_track(&mut self, key: (String, String), mut t: Track, cx: &mut Context<Self>) {
        let Some(login) = self.login(t.tracker).cloned() else { return };
        self.put_track(&key, t.clone(), cx);
        cx.spawn(async move |this, cx| {
            let tracker = t.tracker;
            let (fresh, result) = cx
                .background_executor()
                .spawn(async move {
                    crate::track::signed_in(tracker, login, move |l| {
                        crate::track::push(l, &mut t)?;
                        Ok(t)
                    })
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                if let Some(l) = fresh {
                    store.set_login(tracker, Some(l), cx);
                }
                match result {
                    Ok(t) => {
                        store.put_track(&key, t, cx);
                        store.track_error = None;
                    }
                    Err(e) => {
                        let e = crate::webdav::redact_log(&e);
                        tracing::warn!(target: "track", "{}: {e}", crate::track::name(tracker));
                        store.track_error = Some(format!("{}: {e}", crate::track::name(tracker)));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Replaces or adds a series' entry for that tracker, or removes it when `t.media_id` is 0.
    pub fn put_track(&mut self, key: &(String, String), t: Track, cx: &mut Context<Self>) {
        self.edit_series(cx, |series| {
            if let Some(s) = series
                .iter_mut()
                .find(|s| s.source == key.0 && s.url() == key.1)
            {
                s.tracks.retain(|x| x.tracker != t.tracker);
                if t.media_id != 0 {
                    s.tracks.push(t);
                }
            }
        });
    }

    pub fn prefs(&self) -> &Prefs {
        &self.data.prefs
    }

    // View-only changes must not invalidate the library's cached chapters on every slider tick.
    pub fn edit_view(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Prefs)) {
        f(&mut self.data.prefs);
        self.save_meta(cx);
    }

    /// Pulls latest remote progress for every linked tracker on a series, then marks local chapters read if two-way sync is enabled.
    pub fn sync_tracks_from_remote(&mut self, source: &str, url: &str, cx: &mut Context<Self>) {
        if !self.data.prefs.track_two_way_sync {
            return;
        }
        let Some(tracks) = self.get(source, url).map(|s| s.tracks.clone()) else { return };
        let jobs: Vec<(Track, crate::track::Login)> = tracks
            .into_iter()
            .filter_map(|t| self.login(t.tracker).cloned().map(|l| (t, l)))
            .collect();
        if jobs.is_empty() {
            return;
        }
        let key = (source.to_owned(), url.to_owned());
        cx.spawn(async move |this, cx| {
            let mut updated_tracks = Vec::new();
            let mut fresh_logins = Vec::new();
            for (mut t, login) in jobs {
                let tracker = t.tracker;
                let (fresh, res) = cx
                    .background_executor()
                    .spawn(async move {
                        crate::track::signed_in(tracker, login, move |l| {
                            let found = crate::track::fetch_progress(l, &mut t)?;
                            Ok(found.map(|()| t))
                        })
                    })
                    .await;
                if let Some(l) = fresh {
                    fresh_logins.push((tracker, l));
                }
                if let Ok(Some(remote)) = res {
                    updated_tracks.push(remote);
                }
            }
            let _ = this.update(cx, |store, cx| {
                for (tracker, l) in fresh_logins {
                    store.set_login(tracker, Some(l), cx);
                }
                for t in updated_tracks {
                    store.put_track(&key, t, cx);
                }
                store.sync_tracks_to_local(&key.0, &key.1, cx);
            });
        })
        .detach();
    }

    pub fn library_gen(&self) -> u64 {
        self.library_gen
    }

    pub fn edit_prefs(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Prefs)) {
        let was_incognito = self.data.prefs.incognito;
        let before = (
            self.data.prefs.nsfw,
            self.data.prefs.nsfw_sources.clone(),
            self.data.prefs.nsfw_categories.clone(),
            self.data.prefs.hidden_categories.clone(),
            self.data.prefs.show_excluded_updates,
        );
        f(&mut self.data.prefs);
        if !was_incognito && self.data.prefs.incognito {
            crate::discord::clear();
        }
        let after = (
            &self.data.prefs.nsfw,
            &self.data.prefs.nsfw_sources,
            &self.data.prefs.nsfw_categories,
            &self.data.prefs.hidden_categories,
            self.data.prefs.show_excluded_updates,
        );
        if before.0 != *after.0
            || before.1 != *after.1
            || before.2 != *after.2
            || before.3 != *after.3
            || before.4 != after.4
        {
            self.library_gen = self.library_gen.wrapping_add(1);
        }
        crate::net::set_redact_logs(!self.data.prefs.allow_unredacted_logs);
        crate::net::configure(
            &self.data.prefs.doh_provider,
            &self.data.prefs.doh_url,
            &self.data.prefs.proxy_url,
            self.data.prefs.use_native_certs,
            self.data.prefs.allow_insecure_http,
            &self.data.prefs.custom_user_agent,
        );
        crate::downloads::set_cbz_password(&self.data.prefs.cbz_password);
        crate::downloads::set_data_saver(self.data.prefs.data_saver, self.data.prefs.data_saver_quality);
        crate::diag::set_level(&self.data.prefs.log_level);
        crate::app_icon::configure(
            &self.data.prefs.app_icon_mode,
            &self.data.prefs.app_icon_shape,
            &self.data.prefs.app_icon_glyph,
            self.data.prefs.app_icon_fixed_accent,
        );
        self.save_meta(cx);
        cx.notify();
    }

    pub fn solver_url(&self) -> &str {
        &self.data.solver_url
    }

    pub fn set_solver_url(&mut self, url: &str, cx: &mut Context<Self>) {
        if self.data.solver_url != url {
            self.data.solver_url = url.to_string();
            crate::solver::set_url(url);
            self.save_meta(cx);
        }
    }

    pub fn page_cache_mb(&self) -> u32 {
        self.data.page_cache_mb.unwrap_or(crate::page_cache::DEFAULT_MB)
    }

    pub fn set_page_cache_mb(&mut self, mb: u32, cx: &mut Context<Self>) {
        self.data.page_cache_mb = Some(mb);
        crate::page_cache::set_cap_mb(mb);
        self.save_meta(cx);
        cx.notify();
    }

        pub fn languages(&self, pkg: &str) -> Option<&Vec<String>> {
        self.data.languages.get(pkg)
    }

    pub fn set_languages(&mut self, pkg: &str, langs: Vec<String>, cx: &mut Context<Self>) {
        self.data.languages.insert(pkg.to_string(), langs);
        self.save_meta(cx);
        cx.notify();
    }

    pub fn sites(&self, pkg: &str) -> Option<&Vec<String>> {
        self.data.sites.get(pkg)
    }

    pub fn set_sites(&mut self, pkg: &str, sites: Vec<String>, cx: &mut Context<Self>) {
        self.data.sites.insert(pkg.to_string(), sites);
        self.save_meta(cx);
        cx.notify();
    }

    pub(crate) fn save_meta(&mut self, cx: &mut Context<Self>) {
        self.meta_dirty = true;
        if self.data.categories_changed {
            self.library_gen = self.library_gen.wrapping_add(1);
        }
        self.save_soon(cx);
    }

    fn clone_meta(&self) -> Data {
        Data {
            series: vec![],
            languages: self.data.languages.clone(),
            sites: self.data.sites.clone(),
            zoom: self.data.zoom,
            solver_url: self.data.solver_url.clone(),
            page_cache_mb: self.data.page_cache_mb,
            prefs: self.data.prefs.clone(),
            sync: self.data.sync.clone(),
            repos: self.data.repos.clone(),
            categories: self.data.categories.clone(),
            categories_changed: self.data.categories_changed,
            deleted_categories: self.data.deleted_categories.clone(),
            deleted_category_uids: self.data.deleted_category_uids.clone(),
            trackers: self.data.trackers.clone(),
        }
    }

    fn take_pending(&mut self) -> Option<actor::SaveJob> {
        if !self.dirty {
            self.saving = false;
            return None;
        }
        self.dirty = false;
        let all = std::mem::take(&mut self.series_dirty_all);
        let meta_dirty = std::mem::take(&mut self.meta_dirty);
        let keys = std::mem::take(&mut self.dirty_series_keys);
        let job = if all {
            actor::SaveJob::Full(self.data.clone())
        } else if keys.is_empty() {
            actor::SaveJob::Groups(self.clone_meta())
        } else {
            let mut unique = true;
            let mut subset = Vec::with_capacity(keys.len());
            for (src, url) in &keys {
                let mut matches = self.data.series.iter().enumerate().filter(|(_, x)| x.source == *src && x.url() == *url);
                if let Some((pos, item)) = matches.next() {
                    if matches.next().is_some() {
                        unique = false;
                        break;
                    }
                    subset.push((pos, item.clone()));
                }
            }
            if unique && subset.len() <= 128 {
                actor::SaveJob::Subset(meta_dirty.then(|| self.clone_meta()), subset)
            } else {
                actor::SaveJob::Full(self.data.clone())
            }
        };
        Some(job)
    }

    /// Synchronously drains pending undo auto-deletes, background backup/delete threads, dirty state,
    /// and shuts down the DB writer actor after checkpointing `library.db`.
    /// Idempotent so both `on_app_quit` and `Drop` can call it.
    pub fn flush(&mut self) {
        let dirs_to_delete = self.take_library_undo_deletes();
        if !dirs_to_delete.is_empty() {
            for (id, name, title) in dirs_to_delete {
                crate::downloads::delete_series_by_name(&id, &name, &title);
            }
        }
        drain_bg();
        if let Some(job) = self.take_pending() {
            self.db.enqueue_save_noreply(job);
            self.saving = false;
        }
        self.db.shutdown();
    }

    pub(crate) fn save_soon(&mut self, cx: &mut Context<Self>) {
        if self.series_dirty_all || !self.dirty_series_keys.is_empty() {
            self.library_gen = self.library_gen.wrapping_add(1);
        }
        self.dirty = true;
        if self.saving {
            return;
        }
        self.saving = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let Ok(Some(done)) = this.update(cx, |s, _| {
                    let job = s.take_pending()?;
                    Some(s.db.enqueue_save(job))
                }) else {
                    return;
                };
                // Await completion off the UI thread so edits during a slow write coalesce naturally.
                cx.background_executor()
                    .spawn(async move {
                        let _ = done.recv();
                    })
                    .await;
                let more = this
                    .update(cx, |s, _| {
                        if s.dirty {
                            true
                        } else {
                            s.saving = false;
                            false
                        }
                    })
                    .unwrap_or(false);
                if !more {
                    break;
                }
            }
        })
        .detach();
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.flush();
    }
}

#[derive(Clone)]
pub enum HistoryEntry {
    /// Series stays in `data.series`, so only progress fields are kept for Undo.
    Progress {
        source: String,
        url: String,
        progress: Progress,
        chapter_progress: std::collections::BTreeMap<String, ChapterProgress>,
        cleared_at: i64,
    },
    /// Series will be dropped by `Series::kept`, so keep the full record to re-insert on Undo.
    Dropped(Box<Series>),
}

fn take_history_entry(s: &mut Series, at: i64) -> Option<HistoryEntry> {
    take_progress(s, at, false)
}

fn take_progress(s: &mut Series, at: i64, timeline: bool) -> Option<HistoryEntry> {
    let progress = s.progress.clone()?;
    let chapter_progress = s.chapter_progress.clone();
    let prev_cleared_at = s.history_cleared_at;
    if timeline {
        s.progress = None;
        s.chapter_progress.remove(&progress.chapter_url);
    } else {
        s.clear_progress();
    }
    s.history_cleared_at = prev_cleared_at.max(at).max(progress.at);
    if s.kept() {
        Some(HistoryEntry::Progress {
            source: s.source.clone(),
            url: s.url().to_string(),
            progress,
            chapter_progress,
            cleared_at: prev_cleared_at,
        })
    } else {
        let mut snapshot = s.clone();
        snapshot.progress = Some(progress);
        snapshot.chapter_progress = chapter_progress;
        snapshot.history_cleared_at = prev_cleared_at;
        Some(HistoryEntry::Dropped(Box::new(snapshot)))
    }
}

pub(crate) fn clear_progress_for(
    series: &mut [Series],
    source: &str,
    url: &str,
    at: i64,
) -> Option<HistoryEntry> {
    series
        .iter_mut()
        .find(|s| s.source == source && s.url() == url)
        .and_then(|s| take_history_entry(s, at))
}

pub(crate) fn clear_all_progress(series: &mut [Series], at: i64) -> Vec<HistoryEntry> {
    series
        .iter_mut()
        .filter_map(|s| take_history_entry(s, at))
        .collect()
}

pub(crate) fn restore_removed(series: &mut Vec<Series>, removed: Vec<Series>) {
    for mut old in removed {
        match series.iter_mut().find(|s| s.source == old.source && s.url() == old.url()) {
            Some(s) => {
                s.in_library = true;
                s.added_at = old.added_at;
            }
            None => {
                // The removal may already have been synced, so send the series again
                for meta in [&mut old.sync, &mut old.sync1].into_iter().flatten() {
                    meta.sent.in_library = false;
                }
                series.push(old);
            }
        }
    }
}

pub(crate) fn restore_progress_entries(series: &mut Vec<Series>, saved: Vec<HistoryEntry>) {
    for entry in saved {
        let (source, url, progress, chapter_progress, cleared_at, dropped) = match entry {
            HistoryEntry::Progress {
                source,
                url,
                progress,
                chapter_progress,
                cleared_at,
            } => (source, url, progress, chapter_progress, cleared_at, None),
            HistoryEntry::Dropped(mut old) => {
                let Some(progress) = old.progress.take() else {
                    continue;
                };
                let chapter_progress = std::mem::take(&mut old.chapter_progress);
                let cleared_at = old.history_cleared_at;
                (
                    old.source.clone(),
                    old.url().to_string(),
                    progress,
                    chapter_progress,
                    cleared_at,
                    Some(old),
                )
            }
        };
        match series
            .iter_mut()
            .find(|s| s.source == source && s.url() == url)
        {
            Some(s) if s.progress.is_none() => {
                s.progress = Some(progress);
                s.chapter_progress = chapter_progress;
                s.history_cleared_at = cleared_at;
            }
            Some(_) => {} // read again after clearing; keep the newer progress
            None => {
                if let Some(mut old) = dropped {
                    old.progress = Some(progress);
                    old.chapter_progress = chapter_progress;
                    old.history_cleared_at = cleared_at;
                    series.push(*old);
                }
            }
        }
    }
}

pub fn ago(ms: i64, now: i64) -> String {
    let mins = (now - ms).max(0) / 60_000;
    match mins {
        0 => "just now".into(),
        1..60 => format!("{mins} min ago"),
        60..1440 => format!("{} h ago", mins / 60),
        1440..2880 => "Yesterday".into(),
        2880..10080 => format!("{} days ago", mins / 1440),
        _ => crate::manga::ymd(ms),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn add_matches_normalized_titles_or_a_nonzero_media_id_on_the_same_tracker() {
        let mut s = Series::new("a".into(), "A".into(), json!({"url":"/one","title":"Moon: Rise!"}));
        let key = Series::title_key("MOON-rise");
        assert!(!s.matches_add("b", "/one", &key, &[]));
        s.in_library = true;
        assert!(s.matches_add("b", "/one", &key, &[]));
        assert!(!s.matches_add("a", "/one", &key, &[]));
        let track = |tracker, media_id| Track { tracker, media_id, ..Default::default() };
        s.tracks = vec![track(1, 42), track(2, 0)];
        assert!(s.matches_add("b", "/two", "other", &[track(1, 42)]));
        assert!(!s.matches_add("b", "/two", "other", &[track(2, 42), track(2, 0)]));
    }

    #[test]
    fn duplicate_marks_respect_languages_parts_fractions_and_manual_unread() {
        let mut s = Series::new("a".into(), "A".into(), json!({"url":"/one"}));
        let chapter = |url, group, n| json!({"url":url, "scanlator":group, "chapterNumber":n});
        s.chapters = Arc::new(vec![
            chapter("a", "[en] A", 2.5), chapter("b", "[en] B", 2.5), chapter("c", "[fr] C", 2.5),
            chapter("d", "[en] A", 2.), chapter("e", "[en] B", 2.), chapter("f", "[en] B", 2.),
            chapter("g", "[en] A", -1.), chapter("h", "[en] B", -1.),
        ]);
        s.mark_chapters(&["a".into()], true, false);
        assert_eq!(s.marks.len(), 1);
        s.mark_chapters(&["a".into(), "d".into(), "g".into()], true, true);
        assert_eq!(s.read_flags(&s.chapters), [true, true, false, true, false, false, true, false]);
        s.mark_chapters(&["a".into()], false, true);
        assert!(s.marks["b"]);
        assert!(!s.marks["a"]);
    }

    #[test]
    fn relative_times() {
        let now = 1_763_337_600_000;
        assert_eq!(ago(now - 30_000, now), "just now");
        assert_eq!(ago(now - 5 * 60_000, now), "5 min ago");
        assert_eq!(ago(now - 3 * 3_600_000, now), "3 h ago");
        assert_eq!(ago(now - 30 * 3_600_000, now), "Yesterday");
        assert_eq!(ago(now - 4 * 86_400_000, now), "4 days ago");
        assert_eq!(ago(now - 40 * 86_400_000, now), "2025-10-08");
    }

    #[test]
    fn continue_reading_never_falls_back_to_an_older_chapter() {
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.chapters = Arc::new((0..4).rev().map(|i| json!({ "url": format!("/c{i}") })).collect());
        let all = s.chapters.to_vec();
        let some = vec![all[0].clone(), all[3].clone()]; // c3 and c0
        assert_eq!(s.resume_at(&all), Some((3, 0)));
        s.progress = Some(Progress { chapter_url: "/c1".into(), chapter_name: "".into(), page: 5, pages: 9, at: 0 });
        assert_eq!(s.resume_at(&all), Some((2, 5)));
        assert_eq!(s.resume_at(&some), Some((0, 0)));
        assert_eq!(s.resume_at(&all[3..]), None);
        s.mark(&["/c3".into()], true);
        assert_eq!(s.resume_at(&some), None);
    }

    #[test]
    fn read_number_survives_unnumbered_and_hidden_chapters() {
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.chapters = Arc::new((0..5).rev().map(|i| json!({ "url": format!("/c{i}"), "chapterNumber": -1.0 })).collect());
        s.mark(&["/c0".into(), "/c1".into()], true);
        s.progress = Some(Progress { chapter_url: "/c2".into(), chapter_name: "".into(), page: 0, pages: 2, at: 0 });
        assert_eq!(s.read_number(), 2.);
        Arc::make_mut(&mut s.chapters)[3] = json!({ "url": "/c1", "chapterNumber": -1.0, "name": "Chapter 7" });
        assert_eq!(s.read_number(), 7.);
        s.marks.clear();
        s.progress = Some(Progress { chapter_url: "/gone".into(), chapter_name: "Ch. 9".into(), page: 1, pages: 2, at: 0 });
        assert_eq!(s.read_number(), 9.);
    }

    #[test]
    fn unread_counts_chapters_newer_than_the_latest_read() {
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.in_library = true;
        s.chapters = Arc::new((0..5).rev().map(|i| json!({ "url": format!("/c{i}") })).collect());
        assert_eq!(s.unread(), 0);
        s.mark(&["/c1".into()], true);
        s.progress = Some(Progress { chapter_url: "/c1".into(), chapter_name: "".into(), page: 0, pages: 2, at: 0 });
        assert_eq!(s.unread(), 3); // c4, c3, c2
        assert_eq!(s.read_fraction(), Some(0.2));
        assert!(!s.caught_up());
        s.mark(&["/c0".into(), "/c2".into(), "/c3".into(), "/c4".into()], true);
        s.progress = Some(Progress { chapter_url: "/c4".into(), chapter_name: "".into(), page: 1, pages: 2, at: 0 });
        assert!(s.caught_up());
    }

    #[test]
    fn server_categories_take_over_their_numbers() {
        let mut store = Store::load(std::env::temp_dir().join("nano-no-such-library.json"));

        let cat = |id: i64, name: &str, order: i64, uid: i64| Category {
            id,
            name: name.into(),
            order,
            flags: 0,
            uid,
            version: 1,
            modified: 1,
        };

        store.data.categories = vec![
            cat(1, "Reading", 1, 11),
            cat(2, "Plan", 2, 22),
        ];

        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.categories = vec![2]; // Plan's internal ID
        store.data.series.push(s);

        // The phone has Reading at 2 and a new Done at 3.
        store.take_categories(
            vec![cat(0, "reading", 2, 33), cat(0, "Done", 3, 44)],
            Some(&[]),
        );

        let reading = store.data.categories.iter()
            .find(|c| c.name.eq_ignore_ascii_case("Reading"))
            .unwrap();

        assert_eq!(reading.order, 2);

        let plan = store.data.categories.iter()
            .find(|c| c.name.eq_ignore_ascii_case("Plan"))
            .unwrap();

        assert!(plan.order != 2 && plan.order != 3, "Plan moved out of the way");

        // Its ID stays the same, even though its order changed.
        assert_eq!(store.data.series[0].categories, [plan.id]);

        let done = store.data.categories.iter()
            .find(|c| c.name.eq_ignore_ascii_case("Done"))
            .unwrap();

        assert_eq!(done.order, 3);
        assert!(store.categories_changed(), "the move gets sent");
    }

    #[test]
    fn deleting_a_category_clears_its_nsfw_mark() {
        let mut store = Store::load(std::env::temp_dir().join("nano-no-such-library.json"));
        let cat = |name: &str, order: i64| Category {
            id: order + 1,
            name: name.into(),
            order,
            flags: 0,
            uid: order,
            version: 1,
            modified: 1,
        };
        store.data.categories = vec![cat("Reading", 1), cat("Spicy", 2)];
        store.data.prefs.nsfw_categories = vec![2];
        store.data.prefs.start_on = "2".into();
        store.drop_category(2);
        assert!(store.data.prefs.nsfw_categories.is_empty());
        assert!(store.data.prefs.start_on.is_empty());
        // The next category gets number 2 again and starts unmarked.
        let order = store
            .data
            .categories
            .iter()
            .map(|c| c.order)
            .max()
            .map_or(1, |o| o + 1);
        assert!(!store.data.prefs.nsfw_categories.contains(&order));
    }

    fn cat(id: i64, name: &str, order: i64, uid: i64, version: i64) -> Category {
        Category { id, name: name.into(), order, flags: 0, uid, version, modified: 1 }
    }

    fn two_categories() -> Store {
        let mut store = Store::load(std::env::temp_dir().join("nano-no-such-library.json"));
        store.data.categories = vec![cat(1, "Reading", 1, 11, 1), cat(2, "Done", 2, 22, 1)];
        store
    }

    #[test]
    fn a_deleted_category_waits_for_the_server_by_uid_and_stays_gone() {
        let mut store = two_categories();
        store.drop_category(2);
        assert_eq!(store.deleted_category_uids(), [22]);
        // Not sent yet
        store.take_categories(vec![cat(0, "Reading", 1, 11, 1), cat(0, "Done", 2, 22, 1)], None);
        assert_eq!(store.data.categories.len(), 1, "not brought back");
        let sent = store.categories();
        store.categories_sent(&sent, &[22]);
        assert!(store.deleted_category_uids().is_empty());
        assert!(!store.categories_changed());
    }

    #[test]
    fn a_deletion_sent_while_another_was_made_keeps_the_new_one() {
        let mut store = two_categories();
        store.drop_category(2);
        let (sent, deleted) = (store.categories(), store.deleted_category_uids());
        store.drop_category(1);
        store.categories_sent(&sent, &deleted);
        assert_eq!(store.deleted_category_uids(), [11]);
        assert!(store.categories_changed(), "the second deletion still has to go");
    }

    #[test]
    fn a_category_made_again_takes_nothing_from_the_one_it_replaced() {
        let mut store = two_categories();
        store.drop_category(2);
        store.data.categories.push(cat(3, "Done", 2, 33, 1));
        // The server still has the old Done
        let mut old = cat(0, "Done", 2, 22, 9);
        old.flags = 5;
        store.take_categories(vec![cat(0, "Reading", 1, 11, 1), old], None);
        let done = store.data.categories.iter().find(|c| c.name == "Done").unwrap();
        assert_eq!((done.uid, done.flags, done.version), (33, 0, 1));
    }

    #[test]
    fn a_category_deleted_on_the_phone_goes_from_here_and_from_its_series() {
        let mut store = two_categories();
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.categories = vec![1, 2];
        let mut meta = crate::sync::Meta::default();
        meta.sent.categories = vec![1, 2];
        meta.sent.category_orders = vec![1, 2];
        s.sync = Some(meta);
        store.data.series.push(s);
        store.data.prefs.nsfw_categories = vec![2];
        store.take_categories(vec![cat(0, "Reading", 1, 11, 1)], None);
        assert_eq!(store.data.categories.len(), 1);
        let s = &store.data.series[0];
        assert_eq!(s.categories, [1]);
        let sent = &s.sync.as_ref().unwrap().sent;
        assert_eq!((sent.categories.clone(), sent.category_orders.clone()), (vec![1], vec![1]), "so the series isn't sent again for it");
        assert!(store.data.prefs.nsfw_categories.is_empty());
        assert!(!store.categories_changed());
    }

    #[test]
    fn only_what_a_merge_carried_can_be_dropped_by_its_answer() {
        let mut store = two_categories();
        let sent = store.categories();
        // Made while the merge was on its way
        store.data.categories.push(cat(3, "Plan", 3, 33, 1));
        store.take_categories(vec![cat(0, "Reading", 1, 11, 1)], Some(&sent));
        let names: Vec<_> = store.categories().into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["Reading", "Plan"]);
    }

    #[test]
    fn a_snapshot_keeps_categories_that_have_not_been_sent_yet() {
        let mut store = two_categories();
        store.data.categories_changed = true;
        store.take_categories(vec![cat(0, "Reading", 1, 11, 1)], None);
        assert_eq!(store.data.categories.len(), 2);
    }

    #[test]
    fn a_rename_on_the_phone_is_the_same_category() {
        let mut store = two_categories();
        store.take_categories(vec![cat(0, "Now reading", 1, 11, 2), cat(0, "Done", 2, 22, 1)], None);
        let names: Vec<_> = store.data.categories.iter().map(|c| (c.id, c.name.as_str(), c.uid)).collect();
        assert_eq!(names, [(1, "Now reading", 11), (2, "Done", 22)]);
        assert!(!store.categories_changed());
    }

    #[test]
    fn two_categories_swapped_on_the_phone_are_taken_without_sending_them_back() {
        let mut store = two_categories();
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.categories = vec![1];
        let mut meta = crate::sync::Meta::default();
        meta.sent.categories = vec![1];
        meta.sent.category_orders = vec![1];
        s.sync = Some(meta);
        store.data.series.push(s);
        store.take_categories(vec![cat(0, "Reading", 2, 11, 2), cat(0, "Done", 1, 22, 2)], None);
        let orders: Vec<_> = store.categories().into_iter().map(|c| (c.name, c.order, c.version)).collect();
        assert_eq!(orders, [("Done".to_string(), 1, 2), ("Reading".to_string(), 2, 2)]);
        assert!(!store.categories_changed(), "nothing here changed");
        assert_eq!(store.data.series[0].sync.as_ref().unwrap().sent.category_orders, [2], "the series is where the server has it");
    }

    #[test]
    fn a_category_only_here_that_clashes_moves_up() {
        let mut store = two_categories();
        store.data.categories.push(cat(3, "Plan", 3, 33, 1));
        // The phone put a new one at Plan's number
        store.take_categories(vec![cat(0, "Reading", 1, 11, 1), cat(0, "Done", 2, 22, 1), cat(0, "Later", 3, 44, 1)], Some(&[]));
        let orders: Vec<_> = store.categories().into_iter().map(|c| (c.name, c.order)).collect();
        assert_eq!(orders, [("Reading".to_string(), 1), ("Done".to_string(), 2), ("Later".to_string(), 3), ("Plan".to_string(), 4)]);
        assert!(store.categories_changed(), "the move gets sent");
    }

    #[test]
    fn marks_determine_read_state_independently_of_progress() {
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.chapters = Arc::new((0..5).rev().map(|i| json!({ "url": format!("/c{i}") })).collect());
        s.mark(&["/c1".into(), "/c0".into()], true);
        s.progress = Some(Progress { chapter_url: "/c2".into(), chapter_name: "".into(), page: 0, pages: 4, at: 0 });
        assert_eq!(s.read_flags(&s.chapters), [false, false, false, true, true]); // c4 c3 c2 c1 c0
        assert_eq!(s.unread(), 3);
        s.mark(&["/c4".into(), "/c3".into()], true);
        s.mark(&["/c0".into()], false);
        assert_eq!(s.read_flags(&s.chapters), [true, true, false, true, false]);
        assert_eq!(s.new_flags(&s.chapters), [false, false, false, false, true]);
        assert_eq!(s.unread(), 1);
        assert!(!s.caught_up());
        s.mark(&["/c2".into(), "/c0".into()], true);
        assert!(s.caught_up());
        s.toggle_bookmark("/c3");
        assert!(s.bookmarks.contains("/c3"));
        s.toggle_bookmark("/c3");
        assert!(s.bookmarks.is_empty());
    }

    #[test]
    fn chapters_are_marked_independently() {
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.in_library = true;
        s.chapters = Arc::new((1..=10).rev().map(|i| json!({ "url": format!("/c{i}"), "chapterNumber": i as f64 })).collect());

        // Jumping to chapter 10 and finishing it marks only chapter 10 read.
        s.mark(&["/c10".into()], true);
        s.progress = Some(Progress { chapter_url: "/c10".into(), chapter_name: "Ch. 10".into(), page: 9, pages: 10, at: 100 });
        assert!(s.read_flags(&s.chapters)[0]);
        assert!(s.read_flags(&s.chapters)[1..].iter().all(|r| !*r));
        assert_eq!(s.unread(), 0);
        assert!(!s.caught_up());

        // Going back to chapter 5 and finishing it marks chapter 5 without clearing chapter 10.
        s.mark(&["/c5".into()], true);
        s.progress = Some(Progress { chapter_url: "/c5".into(), chapter_name: "Ch. 5".into(), page: 7, pages: 8, at: 200 });
        assert_eq!(s.marks.get("/c10"), Some(&true));
        assert_eq!(s.marks.get("/c5"), Some(&true));
        assert_eq!(s.marks.get("/c4"), None);
        assert_eq!(s.read_number(), 10.);
        assert_eq!(s.read_fraction(), Some(0.2));
    }

    #[test]
    fn legacy_progress_migrates_once_to_independent_marks() {
        let mut s: Series = serde_json::from_value(json!({
            "source": "1",
            "source_name": "S",
            "manga": { "url": "/m" },
            "in_library": true,
            "added_at": 0,
            "chapters": (0..5).rev().map(|i| json!({ "url": format!("/c{i}") })).collect::<Vec<_>>(),
            "progress": { "chapter_url": "/c2", "chapter_name": "", "page": 1, "pages": 2, "at": 100 },
            "marks": { "/c0": false }
        }))
        .unwrap();
        assert!(!s.independent_chapters);
        s.migrate_read_marks();
        assert!(s.independent_chapters);
        assert_eq!(s.marks.get("/c2"), Some(&true));
        assert_eq!(s.marks.get("/c1"), Some(&true));
        assert_eq!(s.marks.get("/c0"), Some(&false));
        assert_eq!(s.marks.get("/c3"), None);
        assert_eq!(s.marks.get("/c4"), None);

        // Second call does not re-migrate if user later marks c1 unread.
        s.mark(&["/c1".into()], false);
        s.migrate_read_marks();
        assert_eq!(s.marks.get("/c1"), Some(&false));
    }

    #[test]
    fn gaps_in_the_main_group_are_filled_by_others() {
        let ch = |url: &str, g: &str, n: f64| json!({ "url": url, "scanlator": g, "chapterNumber": n });
        let urls = |s: &Series| s.visible().iter().map(|c| c["url"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        assert!(s.visible().is_empty());
        // B starts at 3 and skips 5, and A's 1 was uploaded last
        s.chapters = Arc::new(vec![
            ch("/a1", "A", 1.), ch("/b7", "B", 7.), ch("/b6", "B", 6.), ch("/a5", "A", 5.), ch("/c5", "C", 5.), ch("/b4", "B", 4.), ch("/a4", "A", 4.), ch("/b3", "B", 3.), ch("/a2", "A", 2.), ch("/bx", "B", -1.),
        ]);
        assert_eq!(urls(&s), ["/b7", "/b6", "/a5", "/b4", "/b3", "/a2", "/a1", "/bx"]);

        // Reading a filled gap doesn't switch the main group
        s.mark(&["/a1".into(), "/a2".into(), "/b3".into(), "/b4".into(), "/bx".into()], true);
        s.progress = Some(Progress { chapter_url: "/a5".into(), chapter_name: "5".into(), page: 0, pages: 9, at: 1 });
        assert_eq!(urls(&s), ["/b7", "/b6", "/a5", "/b4", "/b3", "/a2", "/a1", "/bx"]);
        assert_eq!(s.stats().not_read, 3);
        s.mark(&["/a5".into(), "/b6".into(), "/b7".into()], true);
        assert!(s.stats().caught_up);

        // The release that was read is the one shown
        s.mark(&["/b4".into()], false);
        s.mark(&["/a4".into()], true);
        assert!(urls(&s).contains(&"/a4".to_string()) && !urls(&s).contains(&"/b4".to_string()));

        // A picked filter is left alone
        s.scanlators_chosen = true;
        s.hidden_scanlators = vec!["A".into(), "C".into()];
        assert_eq!(urls(&s), ["/b7", "/b6", "/b4", "/b3", "/bx"]);
    }

    #[test]
    fn gaps_are_not_filled_from_another_language() {
        let ch = |url: &str, g: &str, n: f64| json!({ "url": url, "scanlator": g, "chapterNumber": n });
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.chapters = Arc::new(vec![ch("/4", "[es-la] C", 4.), ch("/3", "[en] A", 3.), ch("/2", "[en] A", 2.), ch("/1", "[en] B", 1.)]);
        let urls: Vec<Value> = s.visible().iter().map(|c| c["url"].clone()).collect();
        assert_eq!(urls, ["/3", "/2", "/1"]);
    }

    #[test]
    fn a_number_only_a_hidden_group_has_stays_unread() {
        let ch = |url: &str, g: &str, n: f64| json!({ "url": url, "scanlator": g, "chapterNumber": n });
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.chapters = Arc::new(vec![ch("/b2", "B", 2.), ch("/a2", "A", 2.), ch("/a1", "A", 1.), ch("/b1", "B", 1.)]);
        s.hidden_scanlators = vec!["B".into()];
        s.scanlators_chosen = true;
        s.mark(&["/a1".into(), "/a2".into()], true);

        // Hidden releases of numbers already read add nothing
        assert!(s.stats().caught_up);
        assert_eq!(s.unread(), 0);

        // Chapter 3 is only out from the hidden group, twice over
        let mut list = vec![ch("/b3", "B", 3.), ch("/c3", "C", 3.)];
        list.extend(s.chapters.iter().cloned());
        s.chapters = Arc::new(list);
        s.hidden_scanlators.push("C".into());
        assert_eq!(s.stats(), Stats { unread: 1, not_read: 1, caught_up: false, read_fraction: None });
        assert_eq!(s.unread(), 1);
        assert_eq!(s.visible().len(), 2);

        // Reading either release of it is enough
        s.mark(&["/c3".into()], true);
        assert!(s.stats().caught_up);
        assert_eq!(s.unread(), 0);
    }

    #[test]
    fn older_numbers_only_a_hidden_group_has_are_left_out() {
        let ch = |url: &str, g: &str, n: f64| json!({ "url": url, "scanlator": g, "chapterNumber": n });
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.chapters = Arc::new(vec![ch("/a3", "A", 3.), ch("/b2.5", "B", 2.5), ch("/b2", "B", 2.), ch("/a1", "A", 1.)]);
        s.hidden_scanlators = vec!["B".into()];
        s.scanlators_chosen = true;
        s.mark(&["/a1".into(), "/a3".into()], true);
        assert_eq!(s.stats(), Stats { unread: 0, not_read: 0, caught_up: true, read_fraction: None });

        // A newer one still counts
        let mut list = vec![ch("/b4", "B", 4.)];
        list.extend(s.chapters.iter().cloned());
        s.chapters = Arc::new(list);
        assert_eq!(s.stats(), Stats { unread: 1, not_read: 1, caught_up: false, read_fraction: None });
    }

    #[test]
    fn reading_one_groups_release_covers_the_others() {
        let ch = |url: &str, g: &str, n: f64| json!({ "url": url, "scanlator": g, "chapterNumber": n });
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.chapters = Arc::new(vec![ch("/b16", "B", 16.), ch("/a16", "A", 16.), ch("/b15", "B", 15.), ch("/a15", "A", 15.)]);
        s.scanlators_chosen = true;
        s.mark(&["/a15".into(), "/a16".into()], true);
        let done = Stats { unread: 0, not_read: 0, caught_up: true, read_fraction: None };
        // Both shown, then only the one that wasn't read, then only the one that was
        for hidden in [vec![], vec!["A".to_string()], vec!["B".to_string()]] {
            s.hidden_scanlators = hidden;
            assert_eq!(s.stats(), done);
        }

        // A chapter nobody's release of was read counts once
        let mut list = vec![ch("/b17", "B", 17.), ch("/a17", "A", 17.)];
        list.extend(s.chapters.iter().cloned());
        s.chapters = Arc::new(list);
        s.hidden_scanlators.clear();
        assert_eq!(s.stats(), Stats { unread: 1, not_read: 1, caught_up: false, read_fraction: None });

        // Two parts from one group share a number, and each needs reading
        s.hidden_scanlators.clear();
        s.chapters = Arc::new(vec![ch("/a16-2", "A", 16.), ch("/a16", "A", 16.)]);
        assert_eq!(s.stats().unread, 1);
        assert!(!s.stats().caught_up);
    }

    #[test]
    fn stats_of_matches_individual_methods() {
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        let assert_parity = |s: &Series| {
            let mut copy = s.clone();
            copy.chapters = Arc::new(s.counted());
            copy.hidden_scanlators.clear();
            copy.scanlators_chosen = true;
            assert_eq!(
                copy.stats_of(&copy.chapters),
                Stats {
                    unread: copy.unread(),
                    not_read: copy.read_flags(&copy.chapters).iter().filter(|r| !**r).count(),
                    caught_up: copy.caught_up(),
                    read_fraction: copy.read_fraction(),
                }
            );
        };
        assert_parity(&s);
        s.chapters = Arc::new((0..5).rev().map(|i| json!({ "url": format!("/c{i}") })).collect());
        s.scanlators_chosen = true;
        assert_parity(&s);
        s.progress = Some(Progress { chapter_url: "/c2".into(), chapter_name: "".into(), page: 0, pages: 4, at: 0 });
        assert_parity(&s);
        s.mark(&["/c4".into(), "/c3".into()], true);
        s.mark(&["/c0".into()], false);
        assert_parity(&s);
        s.mark(&["/c2".into(), "/c0".into()], true);
        assert_parity(&s);
        s.progress = Some(Progress { chapter_url: "/c4".into(), chapter_name: "".into(), page: 1, pages: 2, at: 0 });
        s.marks.clear();
        assert_parity(&s);
    }

    #[test]
    fn arc_vec_json_round_trip() {
        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.chapters = Arc::new(vec![json!({ "url": "/c1", "memo": { "k": "v" } })]);
        let encoded = serde_json::to_string(&s).unwrap();
        assert!(encoded.contains(r#""chapters":[{"#));
        let decoded: Series = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.chapters.as_ref(), s.chapters.as_ref());
    }

    #[test]
    fn deleting_a_timeline_entry_preserves_other_partial_chapters() {
        let mut s = Series::new("1".into(), "Test".into(), json!({"url":"/a"}));
        for chapter in ["earlier", "current"] {
            s.set_progress(Progress { chapter_url: chapter.into(), chapter_name: chapter.into(), page: 4, pages: 10, at: 100 });
        }
        let undo = take_progress(&mut s, 200, true).unwrap();
        assert!(s.kept() && s.progress.is_none());
        assert_eq!(s.resume_page("earlier"), 4);
        assert_eq!(s.resume_page("current"), 0);
        let mut series = vec![s];
        restore_progress_entries(&mut series, vec![undo]);
        assert_eq!(series[0].resume_page("current"), 4);
    }

    #[test]
    fn clear_and_undo_history() {
        let mut lib = Series::new("1".into(), "S".into(), json!({ "url": "/a" }));
        lib.in_library = true;
        lib.progress = Some(Progress {
            chapter_url: "/c1".into(),
            chapter_name: "Ch.1".into(),
            page: 1,
            pages: 5,
            at: 100,
        });

        let mut transient = Series::new("1".into(), "S".into(), json!({ "url": "/b" }));
        transient.progress = Some(Progress {
            chapter_url: "/c2".into(),
            chapter_name: "Ch.2".into(),
            page: 2,
            pages: 5,
            at: 200,
        });

        let mut series = vec![lib, transient];
        let single = clear_progress_for(&mut series, "1", "/b", 500).unwrap();
        assert!(matches!(single, HistoryEntry::Dropped(_)));
        series.retain(Series::kept);
        assert_eq!(series.len(), 1);
        assert_eq!(series[0].url(), "/a");

        // Undo re-inserts a dropped non-library series.
        restore_progress_entries(&mut series, vec![single]);
        assert_eq!(series.len(), 2);
        assert_eq!(series[1].url(), "/b");
        assert_eq!(series[1].progress.as_ref().map(|p| p.at), Some(200));

        // Clear all produces Progress for library series and Dropped for transient ones.
        let snapshot = clear_all_progress(&mut series, 600);
        assert_eq!(snapshot.len(), 2);
        series.retain(Series::kept);
        assert_eq!(series.len(), 1);
        assert!(series[0].in_library);
        assert!(series[0].progress.is_none());
        assert_eq!(series[0].history_cleared_at, 600);

        // Reading /a again before Undo must not be overwritten by Undo.
        series[0].progress = Some(Progress {
            chapter_url: "/c9".into(),
            chapter_name: "Ch.9".into(),
            page: 0,
            pages: 4,
            at: 700,
        });
        restore_progress_entries(&mut series, snapshot);
        assert_eq!(series.len(), 2, "dropped transient series is restored");
        assert_eq!(
            series[0].progress.as_ref().map(|p| p.chapter_url.as_str()),
            Some("/c9")
        );
        // Sequential individual removals accumulate and restore together.
        let e1 = clear_progress_for(&mut series, "1", "/a", 800).unwrap();
        let e2 = clear_progress_for(&mut series, "1", "/b", 810).unwrap();
        series.retain(Series::kept);
        assert_eq!(series.len(), 1);
        assert!(series[0].progress.is_none());
        restore_progress_entries(&mut series, vec![e1, e2]);
        assert_eq!(series.len(), 2);
        assert_eq!(
            series[0].progress.as_ref().map(|p| p.chapter_url.as_str()),
            Some("/c9")
        );
        assert_eq!(
            series[1].progress.as_ref().map(|p| p.chapter_url.as_str()),
            Some("/c2")
        );
    }

    #[test]
    fn chapter_progress_is_per_chapter() {
        let p = ChapterProgress { page: 11, pages: 30 };
        assert!(p.partial());
        assert!(!ChapterProgress { page: 29, pages: 30 }.partial());

        let mut s = Series::new("1".into(), "S".into(), json!({ "url": "/m" }));
        s.set_progress(Progress { chapter_url: "/c1".into(), chapter_name: "Ch. 1".into(), page: 11, pages: 30, at: 100 });
        assert_eq!(s.resume_page("/c1"), 11);
        s.mark(&["/c1".into()], false);
        assert!(s.chapter_progress.is_empty());
        assert_eq!(s.resume_page("/c1"), 0);

        s.set_progress(Progress { chapter_url: "/c2".into(), chapter_name: "Ch. 2".into(), page: 5, pages: 20, at: 200 });
        let mut list = vec![s];
        clear_all_progress(&mut list, 300);
        assert!(list[0].chapter_progress.is_empty());
    }
}

#[cfg(test)]
#[test]
fn prefs_read_from_old_files() {
    let d: Data =
        serde_json::from_str(r#"{"series":[],"vertical_reader":true,"host_heap_mb":128}"#).unwrap();
    assert!(d.prefs.vertical_reader && !d.prefs.auto_download);
    assert_eq!(d.prefs.host_heap_mb, Some(128));
    assert!(
        serde_json::to_string(&d)
            .unwrap()
            .contains(r#""vertical_reader":true"#)
    );
}

#[cfg(test)]
#[test]
fn the_old_json_library_moves_into_sqlite_once() {
    let dir = std::env::temp_dir().join(format!("nano-move-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let json = dir.join("library.json");
    let mut s = Series::new("1".into(), "S".into(), serde_json::json!({ "url": "/m", "title": "T" }));
    s.in_library = true;
    s.chapters = Arc::new(vec![serde_json::json!({ "url": "/c1" })]);
    let data = Data { series: vec![s], ..Default::default() };
    std::fs::write(&json, serde_json::to_vec(&data).unwrap()).unwrap();

    let store = Store::load(json.clone());
    assert_eq!(store.all_series().len(), 1);
    assert!(dir.join("library.db").exists());
    assert!(!json.exists() && dir.join("library.json.pre-sqlite").exists());

    let again = Store::load(json);
    assert_eq!(again.all_series()[0].chapters.len(), 1);
    assert!(again.all_series()[0].in_library);
}

#[cfg(test)]
#[test]
#[ignore]
fn sqlite_matches_json_on_a_real_library() {
    use std::time::Instant;
    let src: PathBuf = std::env::var_os("NANO_BENCH_FILE").expect("set NANO_BENCH_FILE").into();
    let dir = std::env::temp_dir().join(format!("nano-real-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let json = dir.join("library.json");
    std::fs::copy(&src, &json).unwrap();
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;

    let t = Instant::now();
    let mut expected: Data = serde_json::from_slice(&std::fs::read(&json).unwrap()).unwrap();
    for s in &mut expected.series {
        s.migrate_read_marks();
    }
    println!("BENCH json_load_ms {:.1}", ms(t));
    let want = serde_json::to_value(&expected.series).unwrap();

    let t = Instant::now();
    let first = Store::load(json.clone());
    println!("BENCH migrate_ms {:.1}", ms(t));
    assert_eq!(serde_json::to_value(first.all_series()).unwrap(), want, "migrated library differs");
    drop(first);

    let t = Instant::now();
    let second = Store::load(json.clone());
    println!("BENCH sqlite_load_ms {:.1}", ms(t));
    assert_eq!(serde_json::to_value(second.all_series()).unwrap(), want, "reloaded library differs");
    drop(second);

    let json_bytes = std::fs::metadata(dir.join("library.json.pre-sqlite")).unwrap().len();
    let db_bytes = std::fs::metadata(dir.join("library.db")).unwrap().len();
    println!("BENCH json_bytes {json_bytes} db_bytes {db_bytes}");

    // Reading on in one series, saved the old way and the new way.
    let mut db = db::Db::new(dir.join("library.db"));
    let mut data = db.load().unwrap().unwrap();
    let p = data.series.iter().position(|s| s.progress.is_some()).unwrap_or(0);
    data.series[p].progress = Some(Progress { chapter_url: "/x".into(), chapter_name: "x".into(), page: 7, pages: 9, at: 1 });
    let t = Instant::now();
    let rows = db.save(data.clone()).unwrap();
    println!("BENCH sqlite_one_change_save_ms {:.2} rows {rows}", ms(t));
    let t = Instant::now();
    let rows = db.save(data.clone()).unwrap();
    println!("BENCH sqlite_no_change_save_ms {:.2} rows {rows}", ms(t));
    let t = Instant::now();
    std::fs::write(dir.join("old.json"), serde_json::to_vec(&data).unwrap()).unwrap();
    println!("BENCH json_save_ms {:.2}", ms(t));
}

#[cfg(test)]
fn migrated(name: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("nano-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let json = dir.join("library.json");
    let mut s = Series::new("1".into(), "S".into(), serde_json::json!({ "url": "/m", "title": "T" }));
    s.in_library = true;
    s.chapters = Arc::new(vec![serde_json::json!({ "url": "/c1" })]);
    std::fs::write(&json, serde_json::to_vec(&Data { series: vec![s], ..Default::default() }).unwrap()).unwrap();
    drop(Store::load(json.clone()));
    (dir, json)
}

#[cfg(test)]
fn wreck(dir: &Path) {
    std::fs::write(dir.join("library.db"), vec![0xAB; 4096]).unwrap();
    let _ = std::fs::remove_file(dir.join("library.db-wal"));
    let _ = std::fs::remove_file(dir.join("library.db-shm"));
}

#[cfg(test)]
#[test]
fn a_broken_database_comes_back_from_the_last_backup() {
    let (dir, json) = migrated("from-backup");
    assert!(dir.join("library.db.bak").exists(), "the first launch keeps a backup");
    // Something done after the upgrade, then another backup, then the database breaks.
    let mut db = db::Db::new(dir.join("library.db"));
    let mut data = db.load().unwrap().unwrap();
    data.series[0].added_at = 42;
    db.save(data).unwrap();
    drop(db);
    db::backup(&dir.join("library.db"), &dir.join("library.db.bak")).unwrap();
    wreck(&dir);

    let store = Store::load(json);
    assert_eq!(store.all_series().len(), 1);
    assert_eq!(store.all_series()[0].added_at, 42, "newer than the copy kept at the upgrade");
    assert!(dir.join("library.db.broken").exists());
}

#[cfg(test)]
#[test]
fn backup_keeps_previous_file_on_failure_and_auto_backup_is_atomic() {
    let dir = std::env::temp_dir().join(format!("nano-bak-atomic-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dest = dir.join("library.db.bak");
    std::fs::write(&dest, b"GOOD_PREV_BACKUP").unwrap();
    // Missing or corrupt source must fail without creating an empty DB, deleting the existing backup, or leaving .bak.new.
    let missing_src = dir.join("missing.db");
    assert!(db::backup(&missing_src, &dest).is_err());
    assert!(!missing_src.exists());
    assert_eq!(std::fs::read(&dest).unwrap(), b"GOOD_PREV_BACKUP");
    assert!(!dest.with_extension("bak.new").exists());
    let corrupt_src = dir.join("corrupt.db");
    std::fs::write(&corrupt_src, vec![0xABu8; 4096]).unwrap();
    assert!(db::backup(&corrupt_src, &dest).is_err());
    assert_eq!(std::fs::read(&dest).unwrap(), b"GOOD_PREV_BACKUP");
    assert!(!dest.with_extension("bak.new").exists());

    let auto_dir = dir.join("auto");
    let written = Store::write_auto_backup(b"AUTO".to_vec(), auto_dir.clone(), 3).unwrap();
    assert_eq!(std::fs::read(&written).unwrap(), b"AUTO");
    assert!(!written.with_extension("tachibk.tmp").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(test)]
#[test]
fn restore_backup_ignores_stale_wal_file() {
    let (dir, _json) = migrated("stale-wal");
    let db_path = dir.join("library.db");
    let bak = dir.join("library.db.bak");
    assert!(bak.exists());
    // Leave stale corrupt -wal/-shm directly beside db_path and call restore_backup directly.
    std::fs::write(&db_path, vec![0xAB; 4096]).unwrap();
    std::fs::write(format!("{}-wal", db_path.display()), vec![0xFF; 4096]).unwrap();
    std::fs::write(format!("{}-shm", db_path.display()), vec![0xEE; 4096]).unwrap();
    let mut db = db::Db::new(db_path.clone());
    let data = Store::restore_backup(&db_path, &mut db).expect("restore_backup must succeed after removing stale WAL/SHM");
    assert_eq!(data.series.len(), 1);
    assert!(data.series[0].in_library);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(test)]
#[test]
fn kept_preserves_tracked_and_merged_non_library_series() {
    let mut tracked = Series::new("1".into(), "S".into(), serde_json::json!({ "url": "/tracked" }));
    assert!(!tracked.kept());
    tracked.tracks.push(Track { tracker: 1, media_id: 42, ..Default::default() });
    assert!(tracked.kept(), "non-library series with tracker link must stay kept");

    let dir = std::env::temp_dir().join(format!("nano-kept-merged-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut store = Store::load(dir.join("library.json"));
    store.edit_prefs_direct(|p| {
        p.library_options.merged_sources.insert(
            LibraryOptions::series_key("1", "/primary"),
            vec![MergedSource { source: "2".into(), source_name: "S2".into(), url: "/secondary".into(), title: "Sec".into(), was_in_library: false }],
        );
    });
    let sec = Series::new("2".into(), "S2".into(), serde_json::json!({ "url": "/secondary" }));
    assert!(!sec.kept());
    store.apply_series_edit(|list| list.push(sec));
    assert!(store.get("2", "/secondary").is_some(), "merged secondary must not be dropped by apply_series_edit");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(test)]
#[test]
fn without_a_backup_it_falls_back_to_the_copy_kept_at_the_upgrade() {
    let (dir, json) = migrated("from-snapshot");
    std::fs::remove_file(dir.join("library.db.bak")).unwrap();
    wreck(&dir);

    let store = Store::load(json.clone());
    assert_eq!(store.all_series().len(), 1);
    assert!(store.all_series()[0].in_library);
    assert!(dir.join("library.db.broken").exists());
    assert!(dir.join("library.json.pre-sqlite").exists(), "the snapshot stays for next time");
    assert!(!json.exists());
    drop(store);
    assert_eq!(Store::load(json).all_series().len(), 1, "the rebuilt database loads");
}

#[cfg(test)]
#[test]
fn with_nothing_left_it_starts_empty_instead_of_failing() {
    let (dir, json) = migrated("nothing-left");
    std::fs::remove_file(dir.join("library.db.bak")).unwrap();
    std::fs::remove_file(dir.join("library.json.pre-sqlite")).unwrap();
    wreck(&dir);
    assert!(Store::load(json).all_series().is_empty());
}

#[cfg(test)]
#[test]
fn a_library_from_a_newer_nano_is_spotted_and_left_alone() {
    let (dir, json) = migrated("too-new");
    assert!(!Store::too_new(&json));
    let db = dir.join("library.db");
    rusqlite::Connection::open(&db).unwrap().pragma_update(None, "user_version", 999).unwrap();
    let before = std::fs::read(&db).unwrap();
    assert!(Store::too_new(&json));
    assert_eq!(std::fs::read(&db).unwrap(), before);
    assert!(!dir.join("library.db.broken").exists());
    wreck(&dir);
    assert!(!Store::too_new(&json), "a broken one still goes to recovery");
    assert!(!Store::too_new(&dir.join("none.json")));
}

#[cfg(test)]
#[test]
fn undoing_a_removal_brings_the_series_back_and_resends_it() {
    let mut old = Series::new("1".into(), "A".into(), serde_json::json!({ "url": "/a" }));
    old.in_library = true;
    old.added_at = 42;
    let mut meta = crate::sync::Meta::default();
    meta.sent.in_library = true;
    old.sync = Some(meta);
    let mut kept = vec![old.clone()];
    kept[0].in_library = false;
    restore_removed(&mut kept, vec![old.clone()]);
    assert!(kept.len() == 1 && kept[0].in_library && kept[0].added_at == 42);
    let mut dropped = vec![];
    restore_removed(&mut dropped, vec![old]);
    assert!(dropped[0].in_library && crate::sync::unsent(&dropped[0]));
}

#[cfg(test)]
#[test]
fn old_json_category_orders_are_migrated_to_ids() {
    use crate::sync::{Meta, Snapshot};

    let mut series = Series::new(
        "1".into(),
        "S".into(),
        serde_json::json!({ "url": "/m" }),
    );

    series.categories = vec![0, 2, 99];

    series.sync = Some(Meta {
        sent: Snapshot {
            categories: vec![0, 2, 99],
            ..Default::default()
        },
    });

    series.sync1 = Some(Meta {
        sent: Snapshot {
            categories: vec![0, 2, 99],
            ..Default::default()
        },
    });

    let data = Data {
        series: vec![series],
        categories: vec![
            Category {
                id: 0,
                name: "Reading".into(),
                order: 0,
                flags: 0,
                uid: 0,
                version: 1,
                modified: 1,
            },
            Category {
                id: 0,
                name: "Plan to Read".into(),
                order: 2,
                flags: 0,
                uid: 2,
                version: 1,
                modified: 1,
            },
        ],
        prefs: Prefs {
            nsfw_categories: vec![2, 99],
            ..Default::default()
        },
        ..Default::default()
    };

    let mut json = serde_json::to_value(&data).unwrap();

    // Simulate an older library.json where Category.id did not exist.
    for category in json["categories"].as_array_mut().unwrap() {
        category.as_object_mut().unwrap().remove("id");
    }

    let mut migrated: Data = serde_json::from_value(json).unwrap();

    Store::migrate_legacy_category_ids(&mut migrated);

    assert_eq!(migrated.categories[0].id, 1);
    assert_eq!(migrated.categories[1].id, 3);

    assert_eq!(migrated.series[0].categories, vec![1, 3]);

    assert_eq!(
        migrated.series[0].sync.as_ref().unwrap().sent.categories,
        vec![1, 3]
    );

    assert_eq!(
        migrated.series[0].sync1.as_ref().unwrap().sent.categories,
        vec![1, 3]
    );

    assert_eq!(migrated.prefs.nsfw_categories, vec![3]);
    assert_eq!(
        migrated.series[0].sync.as_ref().unwrap().sent.category_orders,
        vec![0, 2]
    );

    assert_eq!(
        migrated.series[0].sync1.as_ref().unwrap().sent.category_orders,
        vec![0, 2]
    );
}

#[cfg(test)]
#[test]
fn merging_duplicates_carries_reads_bookmarks_categories_tracks_and_newer_progress() {
    let ch = |url: &str, n: f64| serde_json::json!({ "url": url, "name": format!("Ch. {n}"), "chapterNumber": n });
    let mut keep = Series::new("a".into(), "Src A".into(), serde_json::json!({ "url": "/a", "title": "Test" }));
    keep.in_library = true;
    keep.added_at = 200;
    keep.categories = vec![1];
    keep.chapters = Arc::new(vec![ch("/a/1", 1.), ch("/a/2", 2.), ch("/a/3", 3.)]);
    keep.set_progress(Progress { chapter_url: "/a/1".into(), chapter_name: "Ch. 1".into(), page: 2, pages: 10, at: 10 });
    keep.tracks.push(Track { tracker: 1, media_id: 10, ..Track::default() });

    let mut donor = Series::new("b".into(), "Src B".into(), serde_json::json!({ "url": "/b", "title": "Test!" }));
    donor.in_library = true;
    donor.added_at = 100;
    donor.categories = vec![1, 2];
    donor.chapters = Arc::new(vec![ch("/b/1", 1.), ch("/b/2", 2.), ch("/b/3", 3.)]);
    donor.mark(&["/b/1".into(), "/b/2".into()], true);
    donor.marks.insert("/b/3".into(), false);
    donor.chapter_progress.insert("/b/3".into(), ChapterProgress { page: 4, pages: 12 });
    donor.reader = Some(ReaderPrefs { mode: "vertical".into(), page_gap: Some(8), ..ReaderPrefs::default() });
    donor.toggle_bookmark("/b/3");
    donor.set_progress(Progress { chapter_url: "/b/2".into(), chapter_name: "Ch. 2".into(), page: 5, pages: 15, at: 50 });
    donor.tracks.push(Track { tracker: 1, media_id: 99, ..Track::default() });
    donor.tracks.push(Track { tracker: 2, media_id: 20, ..Track::default() });

    Store::merge_series_into(&mut keep, vec![donor]);

    assert_eq!(keep.added_at, 100);
    assert_eq!(keep.categories, vec![1, 2]);
    assert_eq!(keep.marks.get("/a/1"), Some(&true));
    assert_eq!(keep.marks.get("/a/2"), Some(&true));
    assert_eq!(keep.marks.get("/a/3"), Some(&false));
    assert_eq!(keep.chapter_progress.get("/a/3").map(|c| (c.page, c.pages)), Some((4, 12)));
    assert_eq!(keep.reader.as_ref().map(|r| (r.mode.as_str(), r.page_gap)), Some(("vertical", Some(8))));
    assert!(keep.bookmarks.contains("/a/3"));
    assert_eq!(keep.progress.as_ref().unwrap().chapter_url, "/a/2");
    assert_eq!(keep.progress.as_ref().unwrap().page, 5);
    assert_eq!(keep.tracks.len(), 2);
    assert_eq!(keep.tracks.iter().find(|t| t.tracker == 1).unwrap().media_id, 10);

    let mut ov = SeriesOverride { title: "KeepTitle".into(), notes: "keep note".into(), ..SeriesOverride::default() };
    let d_ov = SeriesOverride { title: "DonorTitle".into(), artist: "DonorArtist".into(), status: Some(2), notes: "donor note".into(), ..SeriesOverride::default() };
    assert!(merge_series_override_into(&mut ov, &d_ov));
    assert_eq!(ov.title, "KeepTitle");
    assert_eq!(ov.artist, "DonorArtist");
    assert_eq!(ov.status, Some(2));
    assert_eq!(ov.notes, "keep note\n\ndonor note");
}

#[cfg(test)]
#[test]
fn resume_at_falls_back_to_first_unread_when_unstarted_or_missing() {
    let mut s = Series::new("1".into(), "S".into(), serde_json::json!({ "url": "/m" }));
    s.chapters = Arc::new((0..3).rev().map(|i| serde_json::json!({ "url": format!("/c{i}") })).collect());
    let all = s.chapters.to_vec();
    s.mark(&["/c0".into()], true);
    assert_eq!(s.resume_at(&all), Some((1, 0)), "unstarted skips read chapter /c0 and picks /c1");
    s.progress = Some(Progress { chapter_url: "/removed".into(), chapter_name: "".into(), page: 2, pages: 5, at: 1 });
    assert_eq!(s.resume_at(&all), Some((1, 0)), "missing progress url falls back to first unread");
    s.mark(&["/c1".into(), "/c2".into()], true);
    s.progress = None;
    assert_eq!(s.resume_at(&all), None, "all read returns None");
}

#[cfg(test)]
#[test]
fn category_uids_are_unique_nonzero_and_forget_cleans_prefs() {
    let dir = std::env::temp_dir().join(format!("kuro-catuid-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut store = Store::load(dir.join("library.json"));
    let mut seen = std::collections::HashSet::new();
    for i in 0..32 {
        let uid = store.new_category_uid();
        assert!(uid > 0, "category uid must be positive and non-zero");
        assert!(seen.insert(uid), "category uids must not collide");
        store.data.categories.push(Category { id: i + 1, name: format!("C{i}"), order: i, flags: 0, uid, version: 1, modified: 0 });
    }
    store.data.prefs.auto_delete_excluded_cats = vec![1, 2];
    store.data.prefs.library_options.categories.insert(1, CategoryView::default());
    store.data.prefs.library_options.categories.insert(2, CategoryView::default());
    store.forget_category(1, false);
    assert_eq!(store.data.prefs.auto_delete_excluded_cats, vec![2]);
    assert!(!store.data.prefs.library_options.categories.contains_key(&1));
    assert!(store.data.prefs.library_options.categories.contains_key(&2));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(test)]
#[test]
fn best_duplicate_prefers_tracked_downloaded_and_more_chapters() {
    let ch = |u: &str| serde_json::json!({ "url": u, "name": u });
    let mut s1 = Series::new("a".into(), "A".into(), serde_json::json!({ "url": "/1", "title": "X" }));
    s1.chapters = Arc::new(vec![ch("/1")]);
    let mut s2 = Series::new("b".into(), "B".into(), serde_json::json!({ "url": "/2", "title": "X" }));
    s2.chapters = Arc::new(vec![ch("/1"), ch("/2"), ch("/3")]);
    assert_eq!(Store::best_duplicate_index(&[s1.clone(), s2.clone()], &|_| true, &[0, 0]), 1);
    assert_eq!(Store::best_duplicate_index(&[s1.clone(), s2.clone()], &|_| true, &[2, 0]), 0);
    s2.tracks.push(Track { tracker: 1, media_id: 42, ..Track::default() });
    assert_eq!(Store::best_duplicate_index(&[s1, s2], &|_| true, &[5, 0]), 1);
}

#[cfg(test)]
#[test]
fn is_visible_combines_nsfw_and_hidden_categories_consistently() {
    let dir = std::env::temp_dir().join(format!("kuro-vis-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut store = Store::load(dir.join("library.json"));
    store.data.prefs.hidden_categories = vec![10];
    store.data.prefs.nsfw_categories = vec![20];
    store.data.prefs.nsfw_sources = vec!["nsfw-src".into()];
    store.data.prefs.nsfw.library = true;
    store.data.prefs.nsfw.history = true;
    store.data.prefs.nsfw.downloaded = true;
    store.data.prefs.nsfw.updates = false;

    let mk = |src: &str, url: &str, cats: Vec<i64>, in_lib: bool| {
        let mut s = Series::new(src.into(), src.into(), serde_json::json!({ "url": url, "title": url }));
        s.categories = cats;
        s.in_library = in_lib;
        s
    };

    let uncat = mk("safe", "/uncat", vec![], true);
    let visible = mk("safe", "/vis", vec![1], true);
    let hidden_only = mk("safe", "/hid", vec![10], true);
    let dual = mk("safe", "/dual", vec![1, 10], true);
    let nsfw_cat = mk("safe", "/ncat", vec![20], true);
    let nsfw_src = mk("nsfw-src", "/nsrc", vec![1], true);
    let not_in_lib = mk("safe", "/out", vec![1], false);

    assert!(store.is_visible(Area::Library, &uncat, false));
    assert!(store.is_visible(Area::Library, &visible, false));
    assert!(!store.is_visible(Area::Library, &hidden_only, false));
    assert!(store.is_visible(Area::Library, &hidden_only, true));
    assert!(store.is_visible(Area::Library, &dual, false));
    assert!(!store.is_visible(Area::Library, &nsfw_cat, false));
    assert!(!store.is_visible(Area::Library, &nsfw_cat, true));
    assert!(!store.is_visible(Area::Library, &nsfw_src, true));
    // Updates NSFW toggle is off, so NSFW source/category are visible there when hidden cats unlocked.
    assert!(store.is_visible(Area::Updates, &nsfw_cat, false));
    assert!(store.is_visible(Area::Updates, &nsfw_src, false));
    assert!(!store.is_visible(Area::Updates, &hidden_only, false));

    store.data.series = vec![uncat, visible, hidden_only, dual, nsfw_cat, nsfw_src, not_in_lib];
    store.library_urls = Default::default();
    assert!(store.in_visible_library(Area::Library, "safe", "/vis"));
    assert!(store.in_visible_library(Area::Library, "safe", "/dual"));
    assert!(!store.in_visible_library(Area::Library, "safe", "/hid"));
    assert!(!store.in_visible_library(Area::Library, "safe", "/ncat"));
    assert!(!store.in_visible_library(Area::Library, "nsfw-src", "/nsrc"));
    assert!(!store.in_visible_library(Area::Library, "safe", "/out"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(test)]
#[test]
fn redacted_for_diag_strips_secrets_hosts_paths_recents_and_ids() {
    let mut p = Prefs {
        webdav_pass: "secret_pw_91".into(),
        ..Prefs::default()
    };
    p.gdrive_token = "secret_gt_92".into();
    p.self_hosted_key = "secret_sk_93".into();
    p.cbz_password = "secret_cp_94".into();
    p.mangadex_refresh_token = "secret_mr_95".into();
    p.privacy_pin_hash = "secret_ph_96".into();
    p.webdav_url = "https://private.dav".into();
    p.webdav_user = "alice_user".into();
    p.self_hosted_url = "https://komga.local".into();
    p.self_hosted_user = "bob_user".into();
    p.doh_url = "https://dns.private/query".into();
    p.proxy_url = "http://user:proxy_pw_97@proxy.private:8080".into();
    p.data_saver_proxy = "https://proxy.private/".into();
    p.download_dir = r"C:\Users\Alice\Downloads".into();
    p.auto_backup_dir = r"C:\Users\Alice\Backups".into();
    p.local_dir = r"C:\Users\Alice\Manga".into();
    p.discord_client_id = "123456789".into();
    p.trusted_extensions = vec!["eu.kanade.test".into()];
    p.library_options.recent_sources = vec!["src1_recent".into()];
    p.library_options.recent_global_searches = vec!["secret query".into()];
    p.library_options.merged_sources.insert("s1\u{1}/secret-url".into(), vec![]);
    p.hidden_categories = vec![42];
    p.nsfw_categories = vec![77];
    p.nsfw_sources = vec!["nsfw_src_88".into()];
    p.mixed_sources = vec!["mixed_src_99".into()];
    let j = serde_json::to_string(&p.redacted_for_diag()).unwrap();
    for needle in [
        "secret_pw_91", "secret_gt_92", "secret_sk_93", "secret_cp_94", "secret_mr_95", "secret_ph_96",
        "private.dav", "alice_user", "komga.local", "bob_user",
        "dns.private", "proxy_pw_97", "proxy.private", "Alice", "123456789", "eu.kanade.test", "src1_recent", "secret query",
        "secret-url", "42", "77", "nsfw_src_88", "mixed_src_99",
    ] {
        assert!(!j.contains(needle), "leaked `{needle}` in redacted prefs:\n{j}");
    }
}

#[cfg(test)]
#[test]
fn spawn_bg_drains_and_store_flush_persists_dirty_state() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let done = Arc::new(AtomicBool::new(false));
    let flag = done.clone();
    spawn_bg("test-drain", move || {
        std::thread::sleep(std::time::Duration::from_millis(20));
        flag.store(true, Ordering::SeqCst);
    });
    drain_bg();
    assert!(done.load(Ordering::SeqCst));

    let dir = std::env::temp_dir().join(format!("kuro-flush-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let json_path = dir.join("library.json");
    let mut store = Store::load(json_path.clone());
    store.data.prefs.theme = "yomi".into();
    store.dirty = true;
    store.meta_dirty = true;
    store.flush();
    // Second call must stay idempotent after shutdown(), and closed actor must refuse late saves.
    store.flush();
    assert!(store.db.save_sync(actor::SaveJob::Full(store.data.clone())).is_err());
    drop(store);

    let reloaded = Store::load(json_path);
    assert_eq!(reloaded.prefs().theme, "yomi");
    drop(reloaded);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(test)]
#[test]
fn db_actor_serializes_events_sessions_and_serves_ro_reads() {
    let dir = std::env::temp_dir().join(format!("kuro-actor-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("library.db");
    let mut db = db::Db::new(db_path.clone());
    let mut data = Data::default();
    let mut s = Series::new("1".into(), "S".into(), serde_json::json!({ "url": "/a", "title": "A" }));
    s.chapters = Arc::new(vec![serde_json::json!({ "url": "/a/c1", "name": "Ch.1" })]);
    data.series.push(s);
    db.save(data).unwrap();

    let actor = actor::DbActor::spawn(db);
    // Fire-and-forget FIFO writes followed immediately by snapshot+clear must observe ALL queued writes!
    actor.record_read_event("1".into(), "/a".into(), "/a/c1".into(), "Ch.1".into(), 1, 10, 1_763_337_600_000);
    actor.record_read_event("1".into(), "/a".into(), "/a/c2".into(), "Ch.2".into(), 2, 10, 1_763_337_601_000);
    actor.record_session("2026-12-26".into(), "1\u{1}/a".into(), 30, 5, 1);
    actor.record_session("2026-12-26".into(), "1\u{1}/a".into(), 45, 7, 0);

    let cleared = actor.snapshot_and_clear_read_events().unwrap();
    assert_eq!(cleared.len(), 2, "FIFO order guarantees both queued events landed before clear");
    assert!(actor.read_events_ro(10).is_empty());

    actor.restore_read_events(cleared).unwrap();
    let ro_events = actor.read_events_ro(10);
    assert_eq!(ro_events.len(), 2);

    let ro_sessions = actor.session_stats_ro();
    assert_eq!(ro_sessions.len(), 1);
    assert_eq!((ro_sessions[0].seconds, ro_sessions[0].pages, ro_sessions[0].chapters), (75, 12, 1));

    let ro_chapters = actor.chapters_of_ro("1\u{1}/a").unwrap();
    assert_eq!(ro_chapters.len(), 1);
    assert_eq!(ro_chapters[0]["url"], "/a/c1");

    // Shut down twice to verify idempotency and closed-channel errors.
    actor.shutdown();
    actor.shutdown();
    assert!(actor.save_sync(actor::SaveJob::Full(Data::default())).is_err());
    assert!(actor.set_override("1\u{1}/a".into(), SeriesOverride::default()).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
