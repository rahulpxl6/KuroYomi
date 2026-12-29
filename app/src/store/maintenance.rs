//! Database hygiene, export, auto-delete policy, two-way tracker sync and multi-source merging.
use super::*;

fn csv_cell(s: &str) -> String {
    let trimmed = s.trim_start();
    let needs_prefix = s.starts_with(['=', '+', '-', '@', '\t', '\r'])
        || trimmed.starts_with(['=', '+', '-', '@']);
    let safe = if needs_prefix {
        format!("'{s}")
    } else {
        s.to_owned()
    };
    if safe.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", safe.replace('"', "\"\""))
    } else {
        safe
    }
}

fn md_cell(s: &str) -> String {
    s.replace('|', "\\|").replace(['\n', '\r'], " ")
}

fn status_name(code: Option<i64>) -> &'static str {
    match code {
        Some(1) => "Ongoing",
        Some(2) => "Completed",
        Some(3) => "Licensed",
        Some(4) => "Publishing finished",
        Some(5) => "Cancelled",
        Some(6) => "Hiatus",
        _ => "Unknown",
    }
}

impl Store {
    /// Removes non-library entries from memory and schedules a save; read events stay intact.
    pub fn clear_non_library(&mut self, cx: &mut Context<Self>) -> usize {
        let before = self.data.series.len();
        let merged_keys: std::collections::HashSet<String> = self
            .data
            .prefs
            .library_options
            .merged_sources
            .values()
            .flatten()
            .map(|m| LibraryOptions::series_key(&m.source, &m.url))
            .collect();
        let mut dropped_progress = false;
        self.data.series.retain(|s| {
            let keep = s.in_library || merged_keys.contains(&LibraryOptions::series_key(&s.source, s.url()));
            if !keep && s.progress.is_some() {
                dropped_progress = true;
            }
            keep
        });
        let removed = before.saturating_sub(self.data.series.len());
        if removed > 0 {
            self.invalidate_indices();
            self.bump_library_gen();
            if dropped_progress {
                self.bump_progress_gen();
                self.bump_history_gen();
            }
            self.series_dirty_all = true;
            self.save_soon(cx);
            cx.notify();
        }
        removed
    }

    /// Clears saved per-series reader overrides so every title inherits global reader defaults.
    pub fn reset_reader_overrides(&mut self, cx: &mut Context<Self>) -> usize {
        let mut count = 0;
        for s in &mut self.data.series {
            if s.reader.is_some() {
                Arc::make_mut(s).reader = None;
                count += 1;
            }
        }
        if count > 0 {
            self.invalidate_indices();
            self.bump_library_gen();
            self.series_dirty_all = true;
            self.save_soon(cx);
            cx.notify();
        }
        count
    }

    /// Central auto-delete check shared by reader completion and manual mark-as-read actions.
    /// Also respects merged secondary sources (never auto-deletes Local chapters or excluded/bookmarked secondaries).
    pub fn auto_delete_allowed(&self, source: &str, url: &str, chapter: &Value, manual: bool) -> bool {
        if source == crate::local::SOURCE_ID {
            return false;
        }
        let Some(ch_url) = chapter["url"].as_str().filter(|u| !u.is_empty()) else {
            return false;
        };
        let p = &self.data.prefs;
        let enabled = if manual { p.auto_delete_on_manual_mark } else { p.auto_delete_read };
        if !enabled {
            return false;
        }
        let Some(s) = self.get(source, url) else {
            return false;
        };
        if p.auto_delete_keep_bookmarked && s.is_chapter_bookmarked(chapter) {
            return false;
        }
        if !p.auto_delete_excluded_cats.is_empty()
            && s.categories.iter().any(|c| p.auto_delete_excluded_cats.contains(c))
        {
            return false;
        }
        let ch_src = effective_chapter_source(source, chapter);
        if ch_src != source {
            if ch_src == crate::local::SOURCE_ID {
                return false;
            }
            if let Some(sec_url) = chapter["_mangaUrl"].as_str()
                && let Some(sec) = self.get(ch_src, sec_url)
            {
                if p.auto_delete_keep_bookmarked {
                    let sec_bm = sec
                        .chapters
                        .iter()
                        .find(|c| {
                            c["url"].as_str() == Some(ch_url)
                                && effective_chapter_source(&sec.source, c) == ch_src
                        })
                        .map_or_else(|| sec.bookmarks.contains(ch_url), |c| sec.is_chapter_bookmarked(c));
                    if sec_bm {
                        return false;
                    }
                }
                if !p.auto_delete_excluded_cats.is_empty()
                    && sec.categories.iter().any(|c| p.auto_delete_excluded_cats.contains(c))
                {
                    return false;
                }
            }
        }
        true
    }

    /// Formats the visible library as CSV or Markdown without writing to disk.
    pub fn format_library_export(&self, markdown: bool) -> String {
        let hidden = &self.data.prefs.hidden_categories;
        let cat_names: HashMap<i64, &str> = self
            .data
            .categories
            .iter()
            .filter(|c| !self.hides_category(c.id) && !hidden.contains(&c.id))
            .map(|c| (c.id, c.name.as_str()))
            .collect();
        let mut items: Vec<&Series> = self
            .data
            .series
            .iter()
            .filter(|s| s.in_library && self.is_visible(crate::store::Area::Library, s, false))
            .map(Arc::as_ref)
            .collect();
        items.sort_by(|a, b| {
            let ta = self.display_title(&a.source, a.url(), a.title());
            let tb = self.display_title(&b.source, b.url(), b.title());
            crate::chapter_num::natural_cmp(ta, tb)
        });
        let mut out = String::new();
        if markdown {
            out.push_str(&format!("# {} Library Export\n\n", crate::ui::APP_NAME));
            out.push_str("| Title | Source | Status | Categories | Chapters | Unread | URL |\n");
            out.push_str("| --- | --- | --- | --- | ---: | ---: | --- |\n");
        } else {
            out.push_str("title,source,status,categories,chapters,read,unread,url,trackers\n");
        }
        for s in items {
            let stats = s.stats();
            let cats = s
                .categories
                .iter()
                .filter_map(|id| cat_names.get(id).copied())
                .collect::<Vec<_>>()
                .join("; ");
            let total = if s.chapters_loaded { s.chapters.len() } else { s.chapter_count };
            let read = total.saturating_sub(stats.not_read);
            let title = self.display_title(&s.source, s.url(), s.title());
            let status = status_name(self.effective_status(&s.source, s.url(), s.manga["status"].as_i64()));
            let trackers = s
                .tracks
                .iter()
                .map(|t| format!("{}:{}", t.tracker, t.media_id))
                .collect::<Vec<_>>()
                .join("; ");
            if markdown {
                out.push_str(&format!(
                    "| {} | {} | {} | {} | {} | {} | {} |\n",
                    md_cell(title),
                    md_cell(&s.source_name),
                    status,
                    md_cell(&cats),
                    total,
                    stats.not_read,
                    md_cell(s.url()),
                ));
            } else {
                out.push_str(&format!(
                    "{},{},{},{},{},{},{},{},{}\n",
                    csv_cell(title),
                    csv_cell(&s.source_name),
                    status,
                    csv_cell(&cats),
                    total,
                    read,
                    stats.not_read,
                    csv_cell(s.url()),
                    csv_cell(&trackers),
                ));
            }
        }
        out
    }

    /// Exports the visible library to a caller-chosen CSV or Markdown path atomically.
    #[cfg(test)]
    pub fn export_library_list_to(&self, markdown: bool, path: &Path) -> Result<PathBuf, String> {
        let out = self.format_library_export(markdown);
        crate::fs_util::atomic_write(path, out).map_err(|e| e.to_string())?;
        Ok(path.to_path_buf())
    }

    /// Exports the current library to `library-export.csv` or `library-export.md` inside `data_dir`.
    #[cfg(test)]
    pub fn export_library_list(&self, markdown: bool) -> Result<PathBuf, String> {
        let path = self.dir().join(if markdown { "library-export.md" } else { "library-export.csv" });
        self.export_library_list_to(markdown, &path)
    }

    pub fn merged_sources_for(&self, source: &str, url: &str) -> Vec<MergedSource> {
        let key = LibraryOptions::series_key(source, url);
        self.data.prefs.library_options.merged_sources.get(&key).cloned().unwrap_or_default()
    }

    /// Merges secondary series' chapters and state into `primary` non-destructively, tagging each
    /// chapter with its originating source and keying duplicates by `(source, url)`.
    pub fn merge_series(
        &mut self,
        primary_source: &str,
        primary_url: &str,
        secondaries: &[(String, String)],
        cx: &mut Context<Self>,
    ) -> usize {
        let (added_chapters, merged_donor_keys) = self.apply_merge_series(primary_source, primary_url, secondaries);
        if !merged_donor_keys.is_empty() {
            let keep = (primary_source.to_owned(), primary_url.to_owned());
            self.merge_overrides(&keep, &merged_donor_keys);
            self.save_soon(cx);
            cx.notify();
        }
        added_chapters
    }

    fn apply_merge_series(
        &mut self,
        primary_source: &str,
        primary_url: &str,
        secondaries: &[(String, String)],
    ) -> (usize, Vec<(String, String)>) {
        let Some(p_ix) = self.index_position(primary_source, primary_url) else {
            return (0, Vec::new());
        };
        self.ensure_chapters_at(p_ix);
        for (src, url) in secondaries {
            if src == primary_source && url == primary_url {
                continue;
            }
            if let Some(s_ix) = self.index_position(src, url) {
                self.ensure_chapters_at(s_ix);
            }
        }
        let p_key = LibraryOptions::series_key(primary_source, primary_url);
        let mut existing_keys: std::collections::HashSet<(String, String)> = self.data.series[p_ix]
            .chapters
            .iter()
            .filter_map(|c| {
                let u = c["url"].as_str()?;
                let src = effective_chapter_source(primary_source, c);
                Some((src.to_owned(), u.to_owned()))
            })
            .collect();
        let mut url_sources: HashMap<String, String> = HashMap::new();
        let mut colliding_urls: std::collections::HashSet<String> = std::collections::HashSet::new();
        for ch in self.data.series[p_ix].chapters.iter() {
            if let Some(u) = ch["url"].as_str().filter(|u| !u.is_empty()) {
                let src = effective_chapter_source(primary_source, ch).to_owned();
                match url_sources.get(u) {
                    None => { url_sources.insert(u.to_owned(), src); }
                    Some(prev) if prev != &src => { colliding_urls.insert(u.to_owned()); }
                    Some(_) => {}
                }
            }
        }
        let prev_colliding = colliding_urls.clone();
        struct PendingMergedChapter {
            ch_src: String,
            ch_url: String,
            mark: Option<bool>,
            bookmarked: bool,
            progress: Option<ChapterProgress>,
            tagged: Value,
        }
        let mut pending_sec_ch: Vec<PendingMergedChapter> = Vec::new();
        let primary_chapters_snap = self.data.series[p_ix].chapters.clone();
        let mut added_chapters = 0usize;
        let mut new_merged: Vec<MergedSource> = Vec::new();
        let mut merged_donor_keys: Vec<(String, String)> = Vec::new();
        let mut donor_added_at: Vec<i64> = Vec::new();
        let mut donor_hidden: Vec<String> = Vec::new();
        let mut donor_cats: Vec<i64> = Vec::new();
        let mut donor_tracks: Vec<Track> = Vec::new();
        let mut donor_readers: Vec<Option<ReaderPrefs>> = Vec::new();
        let mut pending_progress: Option<(Progress, String)> = None;
        let mut newest_at: i64 = self.data.series[p_ix].progress.as_ref().map_or(i64::MIN, |p| p.at);
        for (src, url) in secondaries {
            if src == primary_source && url == primary_url {
                continue;
            }
            let Some(s_ix) = self.index_position(src, url) else {
                continue;
            };
            let sec = Arc::make_mut(&mut self.data.series[s_ix]);
            let sec_colliding = sec.colliding_urls();
            let meta = MergedSource {
                source: sec.source.clone(),
                source_name: sec.source_name.clone(),
                url: sec.url().to_owned(),
                title: sec.title().to_owned(),
                was_in_library: sec.in_library,
            };
            if sec.added_at > 0 {
                donor_added_at.push(sec.added_at);
            }
            donor_hidden.extend(sec.hidden_scanlators.iter().cloned());
            donor_cats.extend(sec.categories.iter().copied());
            donor_tracks.extend(sec.tracks.iter().cloned());
            donor_readers.push(sec.reader.clone());
            if let Some(sp) = sec.progress.as_ref()
                && sp.at > newest_at
                && let Some(sp_ch) = sec.chapters.iter().find(|c| {
                    chapter_state_key_with(&sec.source, c, sec_colliding.as_ref()) == sp.chapter_url.as_str()
                        || (sec_colliding.is_none() && c["url"].as_str() == Some(sp.chapter_url.as_str()))
                })
                && let Some(raw_sp_url) = sp_ch["url"].as_str()
            {
                let sp_src = effective_chapter_source(&meta.source, sp_ch).to_owned();
                let mut sp_norm = sp.clone();
                sp_norm.chapter_url = raw_sp_url.to_owned();
                newest_at = sp.at;
                pending_progress = Some((sp_norm, sp_src));
            }
            for ch in sec.chapters.iter() {
                let Some(ch_url) = ch["url"].as_str() else { continue };
                let ch_src = effective_chapter_source(&meta.source, ch).to_owned();
                if !existing_keys.insert((ch_src.clone(), ch_url.to_owned())) {
                    continue;
                }
                match url_sources.get(ch_url) {
                    None => { url_sources.insert(ch_url.to_owned(), ch_src.clone()); }
                    Some(prev) if prev != &ch_src => { colliding_urls.insert(ch_url.to_owned()); }
                    Some(_) => {}
                }
                let sec_state_key = chapter_state_key_with(&sec.source, ch, sec_colliding.as_ref());
                let m = sec.marks.get(sec_state_key.as_ref()).copied();
                let bm = sec.bookmarks.contains(sec_state_key.as_ref());
                let cp = sec.chapter_progress.get(sec_state_key.as_ref()).copied();
                let mut tagged = ch.clone();
                if let Some(obj) = tagged.as_object_mut()
                    && !obj.get("_sourceId").and_then(Value::as_str).is_some_and(|s| !s.is_empty())
                {
                    obj.insert("_sourceId".into(), Value::String(meta.source.clone()));
                    obj.insert("_sourceName".into(), Value::String(meta.source_name.clone()));
                    obj.insert("_mangaUrl".into(), Value::String(meta.url.clone()));
                    obj.insert("_mangaTitle".into(), Value::String(meta.title.clone()));
                }
                pending_sec_ch.push(PendingMergedChapter {
                    ch_src,
                    ch_url: ch_url.to_owned(),
                    mark: m,
                    bookmarked: bm,
                    progress: cp,
                    tagged,
                });
                added_chapters += 1;
            }
            sec.in_library = false;
            merged_donor_keys.push((meta.source.clone(), meta.url.clone()));
            new_merged.push(meta);
        }
        if new_merged.is_empty() {
            return (0, Vec::new());
        }
        let _ = prev_colliding;
        let primary = Arc::make_mut(&mut self.data.series[p_ix]);
        let mut list = (*primary_chapters_snap).clone();
        for item in &pending_sec_ch {
            list.push(item.tagged.clone());
        }
        reconcile_collision_keys(primary, &primary_chapters_snap, &list);
        for item in pending_sec_ch {
            let dst_key = if item.ch_src != primary_source && colliding_urls.contains(&item.ch_url) {
                scoped_merged_key(&item.ch_src, &item.ch_url)
            } else {
                item.ch_url
            };
            if let Some(mark) = item.mark {
                primary.marks.entry(dst_key.clone()).or_insert(mark);
            }
            if item.bookmarked {
                primary.bookmarks.insert(dst_key.clone());
            }
            if let Some(progress) = item.progress {
                primary.chapter_progress.entry(dst_key).or_insert(progress);
            }
        }
        primary.chapters = Arc::new(list);
        for ts in donor_added_at {
            primary.added_at = if primary.added_at == 0 { ts } else { primary.added_at.min(ts) };
        }
        for grp in donor_hidden {
            if !primary.hidden_scanlators.contains(&grp) {
                primary.hidden_scanlators.push(grp);
            }
        }
        for c in donor_cats {
            if !primary.categories.contains(&c) {
                primary.categories.push(c);
            }
        }
        for track in donor_tracks {
            if !primary.tracks.iter().any(|t| t.tracker == track.tracker) {
                primary.tracks.push(track);
            }
        }
        for r in donor_readers {
            merge_reader_prefs_into(&mut primary.reader, &r);
        }
        if let Some((mut sp, sp_src)) = pending_progress {
            if sp_src != primary_source && colliding_urls.contains(&sp.chapter_url) {
                sp.chapter_url = scoped_merged_key(&sp_src, &sp.chapter_url);
            }
            if primary.progress.as_ref().is_none_or(|p| sp.at > p.at) {
                primary.set_progress(sp);
            }
        }
        let entry = self.data.prefs.library_options.merged_sources.entry(p_key.clone()).or_default();
        for m in new_merged {
            if !entry.iter().any(|e| e.source == m.source && e.url == m.url) {
                entry.push(m);
            }
        }
        // Migrate per-series sort/scanlator prefs from donor keys when the primary has none.
        for (ds, du) in &merged_donor_keys {
            let dk = LibraryOptions::series_key(ds, du);
            if !self.data.prefs.library_options.series_chapter_sorts.contains_key(&p_key)
                && let Some(&sort) = self.data.prefs.library_options.series_chapter_sorts.get(&dk)
            {
                self.data.prefs.library_options.series_chapter_sorts.insert(p_key.clone(), sort);
            }
            if !self.data.prefs.library_options.series_scan_include.contains_key(&p_key)
                && let Some(inc) = self.data.prefs.library_options.series_scan_include.get(&dk).cloned()
            {
                self.data.prefs.library_options.series_scan_include.insert(p_key.clone(), inc);
            }
        }
        self.invalidate_indices();
        self.bump_library_gen();
        self.bump_progress_gen();
        self.bump_prefs_gen();
        self.meta_dirty = true;
        self.series_dirty_all = true;
        (added_chapters, merged_donor_keys)
    }

    /// Detaches a merged secondary source, stripping its chapters, cleaning orphaned marks,
    /// and restoring its original `in_library` flag.
    pub fn unmerge_source(
        &mut self,
        primary_source: &str,
        primary_url: &str,
        secondary_source: &str,
        secondary_url: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.apply_unmerge_source(primary_source, primary_url, secondary_source, secondary_url) {
            return false;
        }
        self.save_soon(cx);
        cx.notify();
        true
    }

    fn apply_unmerge_source(
        &mut self,
        primary_source: &str,
        primary_url: &str,
        secondary_source: &str,
        secondary_url: &str,
    ) -> bool {
        let p_key = LibraryOptions::series_key(primary_source, primary_url);
        let Some(list) = self.data.prefs.library_options.merged_sources.get_mut(&p_key) else {
            return false;
        };
        let Some(pos) = list.iter().position(|m| m.source == secondary_source && m.url == secondary_url) else {
            return false;
        };
        let removed_meta = list.remove(pos);
        if list.is_empty() {
            self.data.prefs.library_options.merged_sources.remove(&p_key);
        }
        self.ensure_chapters(primary_source, primary_url);
        self.ensure_chapters(secondary_source, secondary_url);
        if let Some(p_ix) = self.index_position(primary_source, primary_url) {
            let p = Arc::make_mut(&mut self.data.series[p_ix]);
            let mut kept: Vec<Value> = Vec::with_capacity(p.chapters.len());
            let mut removed_urls: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut removed_scoped: std::collections::HashSet<String> = std::collections::HashSet::new();
            for c in p.chapters.iter() {
                if c["_sourceId"].as_str() == Some(secondary_source)
                    && c["_mangaUrl"].as_str() == Some(secondary_url)
                {
                    if let Some(u) = c["url"].as_str() {
                        removed_urls.insert(u.to_owned());
                        removed_scoped.insert(scoped_merged_key(secondary_source, u));
                    }
                } else {
                    kept.push(c.clone());
                }
            }
            if !removed_scoped.is_empty() {
                p.marks.retain(|k, _| !removed_scoped.contains(k));
                p.bookmarks.retain(|k| !removed_scoped.contains(k));
                p.chapter_progress.retain(|k, _| !removed_scoped.contains(k));
                if p.progress.as_ref().is_some_and(|pr| removed_scoped.contains(&pr.chapter_url)) {
                    p.progress = None;
                }
            }
            if !removed_urls.is_empty() {
                let kept_urls: std::collections::HashSet<String> = kept
                    .iter()
                    .filter_map(|c| c["url"].as_str().map(str::to_owned))
                    .collect();
                let orphan_urls: std::collections::HashSet<String> =
                    removed_urls.into_iter().filter(|u| !kept_urls.contains(u)).collect();
                if !orphan_urls.is_empty() {
                    p.marks.retain(|u, _| !orphan_urls.contains(u));
                    p.bookmarks.retain(|u| !orphan_urls.contains(u));
                    p.chapter_progress.retain(|u, _| !orphan_urls.contains(u));
                    if p.progress.as_ref().is_some_and(|pr| orphan_urls.contains(&pr.chapter_url)) {
                        p.progress = None;
                    }
                }
            }
            let old_chapters = p.chapters.clone();
            reconcile_collision_keys(p, &old_chapters, &kept);
            p.chapters = Arc::new(kept);
        }
        if let Some(s_ix) = self.index_position(secondary_source, secondary_url) {
            Arc::make_mut(&mut self.data.series[s_ix]).in_library = removed_meta.was_in_library;
        }
        self.invalidate_indices();
        self.bump_library_gen();
        self.bump_progress_gen();
        self.bump_prefs_gen();
        self.meta_dirty = true;
        self.series_dirty_all = true;
        true
    }

    /// Preserves `_sourceId`-tagged merged chapters from `existing` when refreshing the primary series.
    /// Chapters are deduplicated by `(source, url)` so secondary chapters sharing a URL path survive refresh.
    pub fn merge_refreshed_chapters(primary_source: &str, existing: &[Value], mut fresh: Vec<Value>) -> Vec<Value> {
        let mut seen: std::collections::HashSet<(String, String)> = fresh
            .iter()
            .filter_map(|c| {
                let u = c["url"].as_str()?;
                let src = c["_sourceId"].as_str().filter(|s| !s.is_empty()).unwrap_or(primary_source);
                Some((src.to_owned(), u.to_owned()))
            })
            .collect();
        for ch in existing {
            if let Some(src) = ch["_sourceId"].as_str().filter(|s| !s.is_empty())
                && let Some(u) = ch["url"].as_str()
                && seen.insert((src.to_owned(), u.to_owned()))
            {
                fresh.push(ch.clone());
            }
        }
        fresh
    }

    /// Marks visible, unmarked local chapters read up to the highest linked tracker progress.
    pub fn sync_tracks_to_local(&mut self, source: &str, url: &str, cx: &mut Context<Self>) -> usize {
        if !self.data.prefs.track_two_way_sync {
            return 0;
        }
        let Some(ix) = find_series_arc(&self.data.series, source, url) else {
            return 0;
        };
        self.ensure_chapters_at(ix);
        let dups = self.data.prefs.mark_duplicates_read;
        let marked = apply_track_progress_to_local(Arc::make_mut(&mut self.data.series[ix]), dups);
        if marked == 0 {
            return 0;
        }
        self.bump_progress_gen();
        let s = &self.data.series[ix];
        self.dirty_series_keys.insert((s.source.clone(), s.url().to_string()));
        self.save_soon_quiet(cx);
        cx.notify();
        marked
    }
}

fn apply_track_progress_to_local(s: &mut Series, dups: bool) -> usize {
    let max_remote = s
        .tracks
        .iter()
        .map(|t| t.last_read as f64)
        .fold(0.0_f64, f64::max);
    if max_remote <= 0.0 {
        return 0;
    }
    let visible = s.visible();
    let colliding = s.colliding_urls();
    let visible_keys: std::collections::HashSet<String> = visible
        .iter()
        .map(|c| chapter_state_key_with(&s.source, c, colliding.as_ref()).into_owned())
        .collect();
    let mut to_mark: Vec<String> = visible
        .iter()
        .filter_map(|c| {
            let k = chapter_state_key_with(&s.source, c, colliding.as_ref());
            if k.is_empty() || s.marks.contains_key(k.as_ref()) {
                return None;
            }
            let n = crate::migrate::chapter_number(c)?;
            (n <= max_remote).then(|| k.into_owned())
        })
        .collect();
    if to_mark.is_empty() {
        return 0;
    }
    // Expand duplicates only to visible, unmarked chapters so explicit `false` and hidden scanlators survive.
    if dups {
        let mut selected: std::collections::HashSet<String> = to_mark.iter().cloned().collect();
        for group in duplicate_chapters(&s.chapters) {
            let keys: Vec<String> = group
                .iter()
                .map(|i| chapter_state_key_with(&s.source, &s.chapters[*i], colliding.as_ref()).into_owned())
                .collect();
            if keys.iter().any(|k| selected.contains(k.as_str())) {
                for k in keys {
                    if !k.is_empty() && visible_keys.contains(&k) && !s.marks.contains_key(&k) && selected.insert(k.clone()) {
                        to_mark.push(k);
                    }
                }
            }
        }
    }
    drop(colliding);
    s.mark(&to_mark, true);
    to_mark.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_and_markdown_escape_special_chars() {
        assert_eq!(csv_cell("A, B"), "\"A, B\"");
        assert_eq!(csv_cell("Say \"Hi\""), "\"Say \"\"Hi\"\"\"");
        assert_eq!(csv_cell("=SUM(A1:A2)"), "'=SUM(A1:A2)");
        assert_eq!(csv_cell("+Anima"), "'+Anima");
        assert_eq!(csv_cell("-title"), "'-title");
        assert_eq!(csv_cell("@cmd"), "'@cmd");
        assert_eq!(csv_cell(" =1+1"), "' =1+1");
        assert_eq!(csv_cell(" \t=1"), "' \t=1");
        assert_eq!(csv_cell("\u{00a0}=1"), "'\u{00a0}=1");
        assert_eq!(csv_cell("\t=1"), "'\t=1");
        assert_eq!(csv_cell("=1,\"2\""), "\"'=1,\"\"2\"\"\"");
        assert_eq!(md_cell("A | B\nC"), "A \\| B C");
    }

    #[test]
    fn merge_refreshed_chapters_preserves_secondary_merged_entries() {
        let existing = vec![
            serde_json::json!({ "url": "/p/1", "name": "Ch. 1" }),
            serde_json::json!({ "url": "/s/2", "name": "Ch. 2", "_sourceId": "sec", "_mangaUrl": "/s" }),
            serde_json::json!({ "url": "/p/1", "name": "Ch. 1 (sec)", "_sourceId": "sec", "_mangaUrl": "/s" }),
        ];
        let fresh = vec![
            serde_json::json!({ "url": "/p/1", "name": "Ch. 1 (updated)" }),
            serde_json::json!({ "url": "/p/3", "name": "Ch. 3" }),
        ];
        let merged = Store::merge_refreshed_chapters("pri", &existing, fresh);
        assert_eq!(merged.len(), 4);
        assert_eq!(merged[0]["name"], "Ch. 1 (updated)");
        assert_eq!(merged[2]["_sourceId"], "sec");
        assert_eq!(merged[3]["url"], "/p/1");
        assert_eq!(merged[3]["_sourceId"], "sec");
    }

    #[test]
    fn sync_tracks_respects_explicit_unread_and_hidden_scanlators() {
        let mut s = Series::new("1".into(), "S".into(), serde_json::json!({ "url": "/m" }));
        s.chapters = Arc::new(vec![
            serde_json::json!({ "url": "/c1", "name": "Ch. 1", "chapterNumber": 1.0, "scanlator": "GroupA" }),
            serde_json::json!({ "url": "/c2", "name": "Ch. 2", "chapterNumber": 2.0, "scanlator": "HiddenGrp" }),
            serde_json::json!({ "url": "/c3", "name": "Ch. 3", "chapterNumber": 3.0, "scanlator": "GroupA" }),
            serde_json::json!({ "url": "/c4", "name": "Ch. 4", "chapterNumber": 4.0, "scanlator": "GroupA" }),
        ]);
        s.scanlators_chosen = true;
        s.hidden_scanlators = vec!["HiddenGrp".into()];
        s.marks.insert("/c1".into(), false);
        s.tracks.push(Track { tracker: 1, last_read: 3.0, ..Track::default() });
        let marked = apply_track_progress_to_local(&mut s, false);
        assert_eq!(marked, 1);
        assert_eq!(s.marks.get("/c1"), Some(&false), "explicit unread mark must stay false");
        assert!(!s.marks.contains_key("/c2"), "hidden scanlator chapter must not be marked");
        assert_eq!(s.marks.get("/c3"), Some(&true));
        assert!(!s.marks.contains_key("/c4"));

        // With mark_duplicates_read=true, explicit unread (`false`) and hidden scanlators still survive.
        let mut s2 = Series::new("1".into(), "S".into(), serde_json::json!({ "url": "/m2" }));
        s2.chapters = Arc::new(vec![
            serde_json::json!({ "url": "/a1", "name": "Ch. 1", "chapterNumber": 1.0, "scanlator": "GroupA" }),
            serde_json::json!({ "url": "/b1", "name": "Ch. 1", "chapterNumber": 1.0, "scanlator": "GroupB" }),
            serde_json::json!({ "url": "/h1", "name": "Ch. 1", "chapterNumber": 1.0, "scanlator": "HiddenGrp" }),
            serde_json::json!({ "url": "/c1", "name": "Ch. 1", "chapterNumber": 1.0, "scanlator": "GroupC" }),
        ]);
        s2.scanlators_chosen = true;
        s2.hidden_scanlators = vec!["HiddenGrp".into()];
        s2.marks.insert("/b1".into(), false);
        s2.tracks.push(Track { tracker: 1, last_read: 1.0, ..Track::default() });
        let marked2 = apply_track_progress_to_local(&mut s2, true);
        assert_eq!(marked2, 2, "marks visible unmarked duplicates /a1 and /c1 only");
        assert_eq!(s2.marks.get("/a1"), Some(&true));
        assert_eq!(s2.marks.get("/c1"), Some(&true));
        assert_eq!(s2.marks.get("/b1"), Some(&false), "duplicate explicit unread must stay false");
        assert!(!s2.marks.contains_key("/h1"), "hidden duplicate must stay unmarked");
    }

    #[test]
    fn merge_unmerge_and_auto_delete_handle_secondaries_cleanly() {
        let dir = std::env::temp_dir().join(format!("kuro-merge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = Store::load(dir.join("library.json"));
        store.data.prefs.auto_delete_read = true;
        store.data.prefs.auto_delete_keep_bookmarked = true;
        store.data.prefs.auto_delete_excluded_cats = vec![99];

        let mut primary = Series::new("pri".into(), "Primary".into(), serde_json::json!({ "url": "/p", "title": "Title" }));
        primary.in_library = true;
        primary.chapters = Arc::new(vec![
            serde_json::json!({ "url": "/shared", "name": "Ch. 1", "chapterNumber": 1.0 }),
        ]);
        primary.marks.insert("/shared".into(), true);

        let mut sec_in = Series::new("sec1".into(), "Sec1".into(), serde_json::json!({ "url": "/s1", "title": "Title" }));
        sec_in.in_library = true;
        sec_in.categories = vec![5];
        sec_in.tracks.push(Track { tracker: 2, media_id: 77, ..Track::default() });
        sec_in.reader = Some(ReaderPrefs { mode: "vertical".into(), page_gap: Some(12), ..ReaderPrefs::default() });
        sec_in.chapters = Arc::new(vec![
            serde_json::json!({ "url": "/shared", "name": "Ch. 1", "chapterNumber": 1.0 }),
            serde_json::json!({ "url": "/s1-only", "name": "Ch. 2", "chapterNumber": 2.0 }),
        ]);
        sec_in.marks.insert("/s1-only".into(), false);
        sec_in.bookmarks.insert("/s1-only".into());
        sec_in.chapter_progress.insert("/s1-only".into(), ChapterProgress { page: 4, pages: 10 });

        let mut sec_out = Series::new(crate::local::SOURCE_ID.into(), "Local".into(), serde_json::json!({ "url": "/loc", "title": "Title" }));
        sec_out.in_library = false;
        sec_out.chapters = Arc::new(vec![
            serde_json::json!({ "url": "/loc-ch1", "name": "Ch. 1", "chapterNumber": 1.0 }),
        ]);
        sec_out.marks.insert("/loc-ch1".into(), true);

        // Second series from the same source sharing /s1-only tests cross-secondary dedup.
        let mut sec_same_src = Series::new("sec1".into(), "Sec1".into(), serde_json::json!({ "url": "/s1-alt", "title": "Title" }));
        sec_same_src.in_library = false;
        sec_same_src.chapters = Arc::new(vec![
            serde_json::json!({ "url": "/s1-only", "name": "Ch. 2", "chapterNumber": 2.0 }),
            serde_json::json!({ "url": "/s1-alt-only", "name": "Ch. 3", "chapterNumber": 3.0 }),
        ]);

        store.data.series = vec![Arc::new(primary), Arc::new(sec_in), Arc::new(sec_out), Arc::new(sec_same_src)];
        store.overrides.insert(
            ("sec1".into(), "/s1".into()),
            SeriesOverride { author: "DonorAuthor".into(), notes: "note-1".into(), ..SeriesOverride::default() },
        );

        let (added, donors) = store.apply_merge_series(
            "pri",
            "/p",
            &[
                ("sec1".into(), "/s1".into()),
                ("sec1".into(), "/s1-alt".into()),
                (crate::local::SOURCE_ID.into(), "/loc".into()),
            ],
        );
        store.merge_overrides(&("pri".into(), "/p".into()), &donors);
        // /shared (sec1) + /s1-only (sec1) + /s1-alt-only (sec1 alt; /s1-only deduped) + /loc-ch1 (local) = 4.
        assert_eq!(added, 4);
        let p = store.get("pri", "/p").unwrap();
        assert_eq!(p.chapters.len(), 5);
        assert_eq!(p.categories, vec![5]);
        assert_eq!(p.tracks.len(), 1);
        assert_eq!(p.reader.as_ref().unwrap().mode, "vertical");
        assert_eq!(p.marks.get("/s1-only"), Some(&false));
        assert!(p.bookmarks.contains("/s1-only"));
        assert_eq!(p.chapter_progress.get("/s1-only").map(|c| c.page), Some(4));
        assert_eq!(store.override_for("pri", "/p").unwrap().author, "DonorAuthor");
        let loc_ch = serde_json::json!({ "url": "/loc-ch1", "_sourceId": crate::local::SOURCE_ID, "_mangaUrl": "/loc" });
        let s1_ch = serde_json::json!({ "url": "/s1-only", "_sourceId": "sec1", "_mangaUrl": "/s1" });
        assert!(!store.auto_delete_allowed("pri", "/p", &loc_ch, false), "merged local chapter must never auto-delete");
        assert!(!store.auto_delete_allowed("pri", "/p", &s1_ch, false), "bookmarked merged chapter must not auto-delete");

        // Unmerging sec_out must NOT flip its original in_library=false to true.
        assert!(store.apply_unmerge_source("pri", "/p", crate::local::SOURCE_ID, "/loc"));
        assert!(!store.get(crate::local::SOURCE_ID, "/loc").unwrap().in_library);
        assert!(!store.get("pri", "/p").unwrap().marks.contains_key("/loc-ch1"), "orphan mark cleaned on unmerge");

        // Unmerging sec_in restores in_library=true, cleans /s1-only mark/bm/progress, and keeps primary's /shared mark.
        assert!(store.apply_unmerge_source("pri", "/p", "sec1", "/s1"));
        assert!(store.get("sec1", "/s1").unwrap().in_library);
        let p_after = store.get("pri", "/p").unwrap();
        assert_eq!(p_after.marks.get("/shared"), Some(&true), "primary chapter sharing URL keeps its mark");
        assert!(!p_after.marks.contains_key("/s1-only"));
        assert!(!p_after.bookmarks.contains("/s1-only"));
        assert!(!p_after.chapter_progress.contains_key("/s1-only"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_library_list_omits_hidden_and_nsfw_series() {
        let dir = std::env::temp_dir().join(format!("kuro-exp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = Store::load(dir.join("library.json"));
        store.data.categories = vec![
            Category { id: 1, name: "Action".into(), order: 0, flags: 0, uid: 1, version: 1, modified: 1 },
            Category { id: 10, name: "SecretCat".into(), order: 1, flags: 0, uid: 10, version: 1, modified: 1 },
            Category { id: 20, name: "MatureCat".into(), order: 2, flags: 0, uid: 20, version: 1, modified: 1 },
        ];
        store.data.prefs.hidden_categories = vec![10];
        store.data.prefs.nsfw_categories = vec![20];
        store.data.prefs.nsfw_sources = vec!["nsfw-src".into()];
        store.data.prefs.nsfw.library = true;
        let mk = |src: &str, url: &str, title: &str, cats: Vec<i64>| {
            let mut s = Series::new(src.into(), src.into(), serde_json::json!({ "url": url, "title": title }));
            s.in_library = true;
            s.categories = cats;
            s
        };
        store.data.series = vec![
            Arc::new(mk("safe", "/ok", "VisibleTitle", vec![1])),
            Arc::new(mk("safe", "/dual", "DualTitle", vec![1, 10])),
            Arc::new(mk("safe", "/hid", "HiddenTitle", vec![10])),
            Arc::new(mk("safe", "/ncat", "NsfwCatTitle", vec![20])),
            Arc::new(mk("nsfw-src", "/nsrc", "NsfwSrcTitle", vec![1])),
        ];
        for md in [false, true] {
            let path = store.export_library_list(md).unwrap();
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(text.contains("VisibleTitle"));
            assert!(text.contains("DualTitle"));
            assert!(text.contains("Action"));
            assert!(!text.contains("SecretCat"));
            assert!(!text.contains("MatureCat"));
            assert!(!text.contains("HiddenTitle"));
            assert!(!text.contains("NsfwCatTitle"));
            assert!(!text.contains("NsfwSrcTitle"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn merged_colliding_urls_scope_marks_bookmarks_progress_and_unmerge_cleanly() {
        let dir = std::env::temp_dir().join(format!("kuro-merge-col-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = Store::load(dir.join("library.json"));

        let mut primary = Series::new("pri".into(), "Primary".into(), serde_json::json!({ "url": "/p", "title": "Title" }));
        primary.in_library = true;
        primary.chapters = Arc::new(vec![
            serde_json::json!({ "url": "/ch1", "name": "Ch. 1", "chapterNumber": 1.0 }),
        ]);
        primary.marks.insert("/ch1".into(), true);
        primary.bookmarks.insert("/ch1".into());
        primary.set_progress(Progress { chapter_url: "/ch1".into(), chapter_name: "Ch. 1".into(), page: 2, pages: 10, at: 100 });

        let mut sec = Series::new("sec".into(), "Sec".into(), serde_json::json!({ "url": "/s", "title": "Title" }));
        sec.in_library = true;
        sec.chapters = Arc::new(vec![
            serde_json::json!({ "url": "/ch1", "name": "Ch. 1", "chapterNumber": 1.0 }),
            serde_json::json!({ "url": "/sec-only", "name": "Ch. 2", "chapterNumber": 2.0 }),
        ]);
        sec.marks.insert("/ch1".into(), false);
        sec.marks.insert("/sec-only".into(), true);
        sec.chapter_progress.insert("/ch1".into(), ChapterProgress { page: 7, pages: 12 });
        sec.progress = Some(Progress { chapter_url: "/ch1".into(), chapter_name: "Ch. 1".into(), page: 7, pages: 12, at: 500 });

        store.data.series = vec![Arc::new(primary), Arc::new(sec)];
        store.invalidate_indices();

        let (added, _) = store.apply_merge_series("pri", "/p", &[("sec".into(), "/s".into())]);
        assert_eq!(added, 2);
        let p = store.get("pri", "/p").unwrap();
        let scoped = scoped_merged_key("sec", "/ch1");
        assert_eq!(p.marks.get("/ch1"), Some(&true), "primary mark untouched");
        assert!(p.bookmarks.contains("/ch1"), "primary bookmark untouched");
        assert_eq!(p.marks.get(&scoped), Some(&false), "secondary colliding mark scoped");
        assert_eq!(p.chapter_progress.get(&scoped).map(|c| c.page), Some(7));
        assert_eq!(p.progress.as_ref().map(|pr| pr.chapter_url.as_str()), Some(scoped.as_str()));
        assert_eq!(p.read_flags(&p.chapters), vec![true, false, true]);
        assert_eq!(p.resume_at(&p.chapters), Some((1, 7)));

        assert!(store.apply_unmerge_source("pri", "/p", "sec", "/s"));
        let p_after = store.get("pri", "/p").unwrap();
        assert_eq!(p_after.marks.get("/ch1"), Some(&true));
        assert!(p_after.bookmarks.contains("/ch1"));
        assert!(!p_after.marks.contains_key(&scoped));
        assert!(!p_after.chapter_progress.contains_key(&scoped));
        assert!(!p_after.marks.contains_key("/sec-only"));
        assert!(p_after.progress.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_step_merge_collision_migrates_and_unmerges_symmetrically() {
        let dir = std::env::temp_dir().join(format!("kuro-merge-2step-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = Store::load(dir.join("library.json"));

        let mut primary = Series::new("pri".into(), "Primary".into(), serde_json::json!({ "url": "/p", "title": "Title" }));
        primary.in_library = true;
        primary.chapters = Arc::new(vec![
            serde_json::json!({ "url": "/pri-only", "name": "Ch. 0", "chapterNumber": 0.0 }),
        ]);

        let mut sec1 = Series::new("sec1".into(), "Sec1".into(), serde_json::json!({ "url": "/s1", "title": "Title" }));
        sec1.in_library = true;
        sec1.chapters = Arc::new(vec![
            serde_json::json!({ "url": "/chx", "name": "Ch. 1", "chapterNumber": 1.0 }),
        ]);
        sec1.marks.insert("/chx".into(), true);
        sec1.bookmarks.insert("/chx".into());
        sec1.chapter_progress.insert("/chx".into(), ChapterProgress { page: 4, pages: 10 });
        sec1.progress = Some(Progress { chapter_url: "/chx".into(), chapter_name: "Ch. 1".into(), page: 4, pages: 10, at: 200 });

        let mut sec2 = Series::new("sec2".into(), "Sec2".into(), serde_json::json!({ "url": "/s2", "title": "Title" }));
        sec2.in_library = true;
        sec2.chapters = Arc::new(vec![
            serde_json::json!({ "url": "/chx", "name": "Ch. 1", "chapterNumber": 1.0 }),
        ]);
        sec2.marks.insert("/chx".into(), false);
        sec2.chapter_progress.insert("/chx".into(), ChapterProgress { page: 9, pages: 12 });
        sec2.progress = Some(Progress { chapter_url: "/chx".into(), chapter_name: "Ch. 1".into(), page: 9, pages: 12, at: 500 });

        store.data.series = vec![Arc::new(primary), Arc::new(sec1), Arc::new(sec2)];
        store.invalidate_indices();

        // Step 1: sec1 merges with no collision, so /chx is stored bare.
        assert_eq!(store.apply_merge_series("pri", "/p", &[("sec1".into(), "/s1".into())]).0, 1);
        let p1 = store.get("pri", "/p").unwrap();
        assert_eq!(p1.marks.get("/chx"), Some(&true));
        assert!(p1.bookmarks.contains("/chx"));
        assert_eq!(p1.chapter_progress.get("/chx").map(|c| c.page), Some(4));
        assert_eq!(p1.progress.as_ref().map(|pr| pr.chapter_url.as_str()), Some("/chx"));

        // Step 2: sec2 merges bringing /chx — sec1's bare state must migrate to scoped("sec1", "/chx").
        assert_eq!(store.apply_merge_series("pri", "/p", &[("sec2".into(), "/s2".into())]).0, 1);
        let p2 = store.get("pri", "/p").unwrap();
        let k1 = scoped_merged_key("sec1", "/chx");
        let k2 = scoped_merged_key("sec2", "/chx");
        assert!(!p2.marks.contains_key("/chx"));
        assert!(!p2.bookmarks.contains("/chx"));
        assert!(!p2.chapter_progress.contains_key("/chx"));
        assert_eq!(p2.marks.get(&k1), Some(&true));
        assert!(p2.bookmarks.contains(&k1));
        assert_eq!(p2.chapter_progress.get(&k1).map(|c| c.page), Some(4));
        assert_eq!(p2.marks.get(&k2), Some(&false));
        assert_eq!(p2.chapter_progress.get(&k2).map(|c| c.page), Some(9));
        assert_eq!(p2.progress.as_ref().map(|pr| pr.chapter_url.as_str()), Some(k2.as_str()));

        // Unmerging sec1 drops k1 and moves sole remaining sec2 cleanly back to bare /chx.
        assert!(store.apply_unmerge_source("pri", "/p", "sec1", "/s1"));
        let p3 = store.get("pri", "/p").unwrap();
        assert!(!p3.marks.contains_key(&k1));
        assert!(!p3.bookmarks.contains(&k1));
        assert!(!p3.marks.contains_key(&k2));
        assert_eq!(p3.marks.get("/chx"), Some(&false));
        assert_eq!(p3.chapter_progress.get("/chx").map(|c| c.page), Some(9));
        assert_eq!(p3.progress.as_ref().map(|pr| pr.chapter_url.as_str()), Some("/chx"));
        assert_eq!(p3.resume_at(&p3.chapters), Some((1, 9)));
        assert_eq!(p3.read_flags(&p3.chapters), vec![false, false]);

        // Unmerging sec2 cleans up its bare /chx cleanly.
        assert!(store.apply_unmerge_source("pri", "/p", "sec2", "/s2"));
        let p4 = store.get("pri", "/p").unwrap();
        assert!(!p4.marks.contains_key("/chx"));
        assert!(!p4.chapter_progress.contains_key("/chx"));
        assert!(p4.progress.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reconcile_collision_keys_on_chapter_refresh() {
        let mut s = Series::new("pri".into(), "Primary".into(), serde_json::json!({ "url": "/p", "title": "Title" }));
        let old_ch = vec![
            serde_json::json!({ "url": "/ch1", "name": "Ch. 1", "_sourceId": "sec", "_mangaUrl": "/s" }),
        ];
        s.chapters = Arc::new(old_ch.clone());
        s.marks.insert("/ch1".into(), true);
        s.bookmarks.insert("/ch1".into());
        s.chapter_progress.insert("/ch1".into(), ChapterProgress { page: 6, pages: 12 });
        s.progress = Some(Progress { chapter_url: "/ch1".into(), chapter_name: "Ch. 1".into(), page: 6, pages: 12, at: 100 });

        // Primary refresh adds its own /ch1 -> sec's bare state must promote to scoped("sec", "/ch1").
        let with_collision = vec![
            serde_json::json!({ "url": "/ch1", "name": "Ch. 1" }),
            serde_json::json!({ "url": "/ch1", "name": "Ch. 1", "_sourceId": "sec", "_mangaUrl": "/s" }),
        ];
        reconcile_collision_keys(&mut s, &old_ch, &with_collision);
        s.chapters = Arc::new(with_collision.clone());
        let scoped = scoped_merged_key("sec", "/ch1");
        assert!(!s.marks.contains_key("/ch1"));
        assert_eq!(s.marks.get(&scoped), Some(&true));
        assert!(s.bookmarks.contains(&scoped));
        assert_eq!(s.chapter_progress.get(&scoped).map(|c| c.page), Some(6));
        assert_eq!(s.progress.as_ref().map(|p| p.chapter_url.as_str()), Some(scoped.as_str()));

        // Primary drops /ch1 -> sec's scoped state demotes cleanly back to bare /ch1.
        reconcile_collision_keys(&mut s, &with_collision, &old_ch);
        s.chapters = Arc::new(old_ch);
        assert!(!s.marks.contains_key(&scoped));
        assert_eq!(s.marks.get("/ch1"), Some(&true));
        assert!(s.bookmarks.contains("/ch1"));
        assert_eq!(s.chapter_progress.get("/ch1").map(|c| c.page), Some(6));
        assert_eq!(s.progress.as_ref().map(|p| p.chapter_url.as_str()), Some("/ch1"));
    }
}
