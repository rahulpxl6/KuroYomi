//! Reading history, Timeline events, session stats, and library/history undo snapshots.

use super::*;

/// How long a removal can be undone
pub(crate) const UNDO_FOR: Duration = Duration::from_secs(8);

impl Store {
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
        // Flush any coalesced event before deleting so the snapshot reflects latest state.
        self.flush_read_event();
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
        let positions: Vec<usize> = {
            let idx = self.ensure_indices();
            let mut pos = std::collections::BTreeSet::new();
            for (src, url) in keys {
                pos.extend(idx.positions(src, url));
            }
            pos.into_iter().collect()
        };
        for ix in positions {
            let Some(series) = self.data.series.get_mut(ix) else { continue };
            if series.progress.is_none() {
                continue;
            }
            let key = (series.source.clone(), series.url().to_string());
            if let Some(entry) = take_progress(Arc::make_mut(series), at, timeline) {
                dropped |= !Self::keep_series(series, &merged_keys);
                self.history_undo.push(entry);
                self.dirty_series_keys.insert(key);
                removed_any = true;
            }
        }
        if dropped {
            self.data.series.retain(|s| Self::keep_series(s, &merged_keys));
            self.series_dirty_all = true;
            self.invalidate_indices();
            self.bump_library_gen();
        }
        if removed_any {
            self.bump_history_gen();
            if !keys.is_empty() {
                self.bump_progress_gen();
                self.save_soon_quiet(cx);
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
        let day = crate::time::ymd(now_ms());
        let key = format!("{source}\u{1}{url}");
        // Routed strictly through the single-writer actor FIFO — zero detached thread races.
        self.db.record_session(day, key, seconds, pages, chapters);
        self.bump_history_gen();
    }

    pub fn session_stats_checked(&self, cx: &gpui::App) -> gpui::Task<Result<Vec<SessionStat>, String>> {
        let db = self.db.clone();
        cx.background_executor().spawn(async move {
            db.session_stats_ro_checked()
        })
    }


    pub fn library_undo(&self) -> &[Series] {
        &self.library_undo
    }

    pub fn library_undo_seq(&self) -> u64 {
        self.library_undo_seq
    }

    pub fn remove_from_library(&mut self, source: &str, url: &str, cx: &mut Context<Self>) {
        self.remove_many_from_library(&[(source.to_string(), url.to_string())], cx);
    }

    /// Removes one or more library entries in a single batch (one index rebuild, save, notify, and undo timer).
    pub fn remove_many_from_library(&mut self, keys: &[(String, String)], cx: &mut Context<Self>) {
        if keys.is_empty() {
            return;
        }
        let now = now_ms();
        let mut to_remove_idx: Vec<usize> = Vec::new();
        let mut removed_snapshots: Vec<Series> = Vec::new();
        let mut seen_ix = std::collections::HashSet::new();
        {
            let indices = self.ensure_indices();
            for (source, url) in keys {
                let found = indices
                    .positions(source, url)
                    .into_iter()
                    .find(|&i| self.data.series[i].in_library)
                    .or_else(|| {
                        self.data.series.iter().position(|s| {
                            s.in_library && s.source == *source && s.site_url() == Some(url.as_str())
                        })
                    });
                if let Some(ix) = found
                    && seen_ix.insert(ix)
                {
                    to_remove_idx.push(ix);
                }
            }
        }
        if to_remove_idx.is_empty() {
            return;
        }
        let merged_keys = self.merged_target_keys();
        let mut drop_indices: Vec<usize> = Vec::new();
        let mut dropped_keys: Vec<String> = Vec::new();
        for ix in to_remove_idx {
            let (old, keep) = {
                let s = Arc::make_mut(&mut self.data.series[ix]);
                let old = s.clone();
                s.in_library = false;
                s.added_at = now;
                let keep = Self::keep_series(s, &merged_keys);
                (old, keep)
            };
            removed_snapshots.push(old);
            if !keep {
                let s = &self.data.series[ix];
                dropped_keys.push(LibraryOptions::series_key(&s.source, s.url()));
                drop_indices.push(ix);
            } else {
                let s = &self.data.series[ix];
                self.dirty_series_keys.insert((s.source.clone(), s.url().to_string()));
            }
        }
        if !drop_indices.is_empty() {
            drop_indices.sort_unstable_by(|a, b| b.cmp(a));
            for ix in drop_indices {
                self.data.series.remove(ix);
            }
            let mut prefs_changed = false;
            for k in dropped_keys {
                prefs_changed |= self.data.prefs.library_options.series_chapter_sorts.remove(&k).is_some();
                prefs_changed |= self.data.prefs.library_options.series_scan_include.remove(&k).is_some();
            }
            if prefs_changed {
                self.meta_dirty = true;
                self.bump_prefs_gen();
            }
            self.series_dirty_all = true;
        }
        self.invalidate_indices();
        self.bump_library_gen();
        self.bump_progress_gen();
        self.save_soon(cx);
        cx.notify();
        self.library_undo.extend(removed_snapshots);
        self.library_undo_seq = self.library_undo_seq.wrapping_add(1);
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

    pub(super) fn take_library_undo_deletes(&mut self) -> Vec<(String, String, String)> {
        let removed = std::mem::take(&mut self.library_undo);
        if !self.data.prefs.auto_delete_on_remove || removed.is_empty() {
            return vec![];
        }
        let excluded = self.data.prefs.auto_delete_excluded_cats.clone();
        let active: std::collections::HashSet<(String, String)> = self
            .data
            .series
            .iter()
            .filter(|s| s.in_library)
            .map(|s| (s.source.clone(), s.url().to_string()))
            .collect();
        removed
            .into_iter()
            .filter(|s| !active.contains(&(s.source.clone(), s.url().to_string())))
            .filter(|s| excluded.is_empty() || !s.categories.iter().any(|c| excluded.contains(c)))
            .map(|s| (s.source.clone(), s.source_name.clone(), s.title().to_string()))
            .collect()
    }

    pub fn dismiss_library_undo(&mut self, cx: &mut Context<Self>) {
        let dirs_to_delete = self.take_library_undo_deletes();
        if !dirs_to_delete.is_empty() {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .spawn(async move {
                        for (id, name, title) in dirs_to_delete {
                            crate::downloads::delete_series_by_name(&id, &name, &title);
                        }
                        crate::downloads::bump_disk_gen();
                    })
                    .await;
                let _ = this.update(cx, |s, cx| {
                    s.bump_downloads_gen();
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    pub fn history_undo_count(&self) -> usize {
        self.history_undo.len().max(self.history_events_undo.len())
    }

    /// Returns `(series_count, timeline_events_count)` for accurate Undo banner wording.
    pub fn history_undo_counts(&self) -> (usize, usize) {
        (self.history_undo.len(), self.history_events_undo.len())
    }

    pub fn history_restore_error(&self) -> bool {
        self.history_restore_error
    }

    pub fn clear_history_restore_error(&mut self) {
        self.history_restore_error = false;
    }

    pub fn history_undo_gen(&self) -> u64 {
        self.history_undo_gen
    }

    pub fn remove_from_history(&mut self, source: &str, url: &str, cx: &mut Context<Self>) {
        self.flush_read_event();
        let at = now_ms();
        let Some(ix) = self.index_position(source, url) else { return };
        let Some(entry) = take_history_entry(Arc::make_mut(&mut self.data.series[ix]), at) else {
            return;
        };
        let merged_keys = self.merged_target_keys();
        if !Self::keep_series(&self.data.series[ix], &merged_keys) {
            let k = LibraryOptions::series_key(&self.data.series[ix].source, self.data.series[ix].url());
            self.data.series.remove(ix);
            let mut prefs_changed = false;
            prefs_changed |= self.data.prefs.library_options.series_chapter_sorts.remove(&k).is_some();
            prefs_changed |= self.data.prefs.library_options.series_scan_include.remove(&k).is_some();
            if prefs_changed {
                self.meta_dirty = true;
                self.bump_prefs_gen();
            }
            self.invalidate_indices();
            self.bump_library_gen();
            self.series_dirty_all = true;
        } else {
            self.dirty_series_keys.insert((source.to_string(), url.to_string()));
        }
        self.bump_history_gen();
        self.bump_progress_gen();
        self.history_undo.push(entry);
        self.schedule_undo_dismiss(cx);
        self.save_soon_quiet(cx);
        cx.notify();
    }

    /// Clears visible reading progress and Timeline events, keeping hidden/NSFW/PIN-locked rows untouched and snapshotting deleted rows for Undo.
    /// Returns `false` (leaving series progress untouched) if snapshotting/clearing Timeline events fails.
    pub fn clear_history(&mut self, cx: &mut Context<Self>) -> bool {
        self.flush_read_event();
        let mut hidden_sources = std::collections::HashSet::new();
        let mut hidden_series = std::collections::HashSet::new();
        for s in &self.data.series {
            if self.hides(Area::History, &s.source) {
                hidden_sources.insert(s.source.clone());
            }
            if !self.is_visible(Area::History, s, false) {
                hidden_series.insert((s.source.clone(), s.url().to_string()));
            }
        }
        for src in &self.data.prefs.nsfw_sources {
            if self.hides(Area::History, src) {
                hidden_sources.insert(src.clone());
            }
        }
        if self.data.prefs.nsfw.mixed {
            for src in &self.data.prefs.mixed_sources {
                if self.hides(Area::History, src) {
                    hidden_sources.insert(src.clone());
                }
            }
        }
        let events = match self.db.snapshot_and_clear_read_events_scoped(hidden_sources.clone(), hidden_series.clone()) {
            Ok(snap) => snap,
            Err(e) => {
                tracing::error!(target: "store", "could not snapshot/clear read events: {e}");
                return false;
            }
        };
        let at = now_ms();
        let cleared: Vec<_> = self.edit_series(cx, |series| {
            series
                .iter_mut()
                .filter(|s| {
                    s.progress.is_some()
                        && !hidden_sources.contains(&s.source)
                        && !hidden_series.contains(&(s.source.clone(), s.url().to_string()))
                })
                .filter_map(|s| take_history_entry(Arc::make_mut(s), at))
                .collect()
        });
        let any = !cleared.is_empty() || !events.is_empty();
        self.history_undo.extend(cleared);
        self.history_events_undo.extend(events);
        if any {
            self.bump_history_gen();
            self.schedule_undo_dismiss(cx);
        }
        true
    }

    /// Restores series progress and Timeline events from the current Undo snapshot without overwriting newer reading progress.
    pub fn undo_history(&mut self, cx: &mut Context<Self>) {
        if self.history_undo.is_empty() && self.history_events_undo.is_empty() {
            return;
        }
        let saved_events = std::mem::take(&mut self.history_events_undo);
        if !saved_events.is_empty() {
            match self.db.restore_read_events(saved_events.clone()) {
                Ok(()) => {
                    self.history_restore_error = false;
                    self.bump_history_gen();
                }
                Err(e) => {
                    tracing::error!(target: "store", "could not restore read events on undo: {e}");
                    self.history_events_undo = saved_events;
                    self.history_restore_error = true;
                    cx.notify();
                }
            }
        }
        let saved = std::mem::take(&mut self.history_undo);
        if !saved.is_empty() {
            self.bump_history_gen();
            self.edit_series(cx, |series| restore_progress_entries(series, saved));
        } else {
            cx.notify();
        }
    }

    pub fn dismiss_history_undo(&mut self, cx: &mut Context<Self>) {
        if !self.history_undo.is_empty() || !self.history_events_undo.is_empty() {
            self.history_undo.clear();
            self.history_events_undo.clear();
            // Bump only `history_undo_gen` so `History` hides the banner without wiping active selection or re-querying Stats.
            self.history_undo_gen = self.history_undo_gen.wrapping_add(1);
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

pub(super) fn take_progress(s: &mut Series, at: i64, timeline: bool) -> Option<HistoryEntry> {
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

#[cfg(test)]
pub(crate) fn clear_progress_for(
    series: &mut [Arc<Series>],
    source: &str,
    url: &str,
    at: i64,
) -> Option<HistoryEntry> {
    series
        .iter_mut()
        .find(|s| s.source == source && s.url() == url)
        .and_then(|s| take_history_entry(Arc::make_mut(s), at))
}

#[cfg(test)]
pub(crate) fn clear_all_progress(series: &mut [Arc<Series>], at: i64) -> Vec<HistoryEntry> {
    series
        .iter_mut()
        .filter(|s| s.progress.is_some())
        .filter_map(|s| take_history_entry(Arc::make_mut(s), at))
        .collect()
}

pub(crate) fn restore_removed(series: &mut Vec<Arc<Series>>, removed: Vec<Series>) {
    let mut idx: HashMap<(String, String), usize> = HashMap::with_capacity(series.len());
    for (i, s) in series.iter().enumerate() {
        idx.entry((s.source.clone(), s.url().to_string())).or_insert(i);
    }
    for mut old in removed {
        let key = (old.source.clone(), old.url().to_string());
        match idx.get(&key).copied() {
            Some(i) => {
                let s = Arc::make_mut(&mut series[i]);
                s.in_library = true;
                s.added_at = old.added_at;
            }
            None => {
                // The removal may already have been synced, so send the series again
                for meta in [&mut old.sync, &mut old.sync1].into_iter().flatten() {
                    meta.sent.in_library = false;
                }
                idx.insert(key, series.len());
                series.push(Arc::new(old));
            }
        }
    }
}

pub(crate) fn restore_progress_entries(series: &mut Vec<Arc<Series>>, saved: Vec<HistoryEntry>) {
    let mut idx: HashMap<(String, String), usize> = HashMap::with_capacity(series.len());
    for (i, s) in series.iter().enumerate() {
        idx.entry((s.source.clone(), s.url().to_string())).or_insert(i);
    }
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
        let key = (source, url);
        match idx.get(&key).copied() {
            Some(i) if series[i].progress.is_none() => {
                let s = Arc::make_mut(&mut series[i]);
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
                    idx.insert(key, series.len());
                    series.push(Arc::new(*old));
                }
            }
        }
    }
}
