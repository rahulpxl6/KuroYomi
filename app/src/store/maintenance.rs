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
        self.data.series.retain(|s| {
            s.in_library || merged_keys.contains(&LibraryOptions::series_key(&s.source, s.url()))
        });
        let removed = before.saturating_sub(self.data.series.len());
        if removed > 0 {
            self.library_urls.take();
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
            if s.reader.take().is_some() {
                count += 1;
            }
        }
        if count > 0 {
            self.series_dirty_all = true;
            self.save_soon(cx);
            cx.notify();
        }
        count
    }

    /// Central auto-delete check shared by reader completion and manual mark-as-read actions.
    /// Also respects merged secondary sources (never auto-deletes Local chapters or excluded/bookmarked secondaries).
    pub fn auto_delete_allowed(&self, source: &str, url: &str, ch_url: &str, manual: bool) -> bool {
        if source == crate::local::SOURCE_ID {
            return false;
        }
        let p = &self.data.prefs;
        let enabled = if manual { p.auto_delete_on_manual_mark } else { p.auto_delete_read };
        if !enabled {
            return false;
        }
        let Some(s) = self.get(source, url) else {
            return false;
        };
        if p.auto_delete_keep_bookmarked && s.bookmarks.contains(ch_url) {
            return false;
        }
        if !p.auto_delete_excluded_cats.is_empty()
            && s.categories.iter().any(|c| p.auto_delete_excluded_cats.contains(c))
        {
            return false;
        }
        for ch in s.chapters.iter().filter(|c| c["url"].as_str() == Some(ch_url)) {
            if let Some(sec_src) = ch["_sourceId"].as_str().filter(|id| !id.is_empty()) {
                if sec_src == crate::local::SOURCE_ID {
                    return false;
                }
                if let Some(sec_url) = ch["_mangaUrl"].as_str()
                    && let Some(sec) = self.get(sec_src, sec_url)
                {
                    if p.auto_delete_keep_bookmarked && sec.bookmarks.contains(ch_url) {
                        return false;
                    }
                    if !p.auto_delete_excluded_cats.is_empty()
                        && sec.categories.iter().any(|c| p.auto_delete_excluded_cats.contains(c))
                    {
                        return false;
                    }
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
            .collect();
        items.sort_by_cached_key(|s| s.title().to_lowercase());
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
            let status = status_name(s.manga["status"].as_i64());
            let trackers = s
                .tracks
                .iter()
                .map(|t| format!("{}:{}", t.tracker, t.media_id))
                .collect::<Vec<_>>()
                .join("; ");
            if markdown {
                out.push_str(&format!(
                    "| {} | {} | {} | {} | {} | {} | {} |\n",
                    md_cell(s.title()),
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
                    csv_cell(s.title()),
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
        let Some(p_ix) = self.data.series.iter().position(|s| s.source == primary_source && s.url() == primary_url) else {
            return (0, Vec::new());
        };
        self.ensure_chapters_at(p_ix);
        for (src, url) in secondaries {
            if src == primary_source && url == primary_url {
                continue;
            }
            if let Some(s_ix) = self.data.series.iter().position(|s| s.source == *src && s.url() == *url) {
                self.ensure_chapters_at(s_ix);
            }
        }
        let p_key = LibraryOptions::series_key(primary_source, primary_url);
        let mut existing_keys: std::collections::HashSet<(String, String)> = self.data.series[p_ix]
            .chapters
            .iter()
            .filter_map(|c| {
                let u = c["url"].as_str()?;
                let src = c["_sourceId"].as_str().filter(|s| !s.is_empty()).unwrap_or(primary_source);
                Some((src.to_owned(), u.to_owned()))
            })
            .collect();
        let primary_chapters_snap = self.data.series[p_ix].chapters.clone();
        let mut added_chapters = 0usize;
        let mut new_merged: Vec<MergedSource> = Vec::new();
        let mut merged_donor_keys: Vec<(String, String)> = Vec::new();
        let mut extra_chapters: Vec<Value> = Vec::new();
        let mut donor_added_at: Vec<i64> = Vec::new();
        let mut donor_hidden: Vec<String> = Vec::new();
        let mut donor_cats: Vec<i64> = Vec::new();
        let mut donor_tracks: Vec<Track> = Vec::new();
        let mut donor_readers: Vec<Option<ReaderPrefs>> = Vec::new();
        let mut donor_marks: Vec<(String, bool)> = Vec::new();
        let mut donor_bookmarks: Vec<String> = Vec::new();
        let mut donor_progress: Vec<(String, ChapterProgress)> = Vec::new();
        let mut newest_progress: Option<Progress> = self.data.series[p_ix].progress.clone();
        for (src, url) in secondaries {
            if src == primary_source && url == primary_url {
                continue;
            }
            let Some(s_ix) = self.data.series.iter().position(|s| s.source == *src && s.url() == *url) else {
                continue;
            };
            let sec = &mut self.data.series[s_ix];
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
                && newest_progress.as_ref().is_none_or(|np| sp.at > np.at)
            {
                let mut target_all = (*primary_chapters_snap).clone();
                target_all.extend(extra_chapters.iter().cloned());
                target_all.extend(sec.chapters.iter().cloned());
                if let Some(mapped) = crate::migrate::map_progress(sp, &sec.chapters, &target_all) {
                    newest_progress = Some(mapped);
                } else {
                    newest_progress = Some(sp.clone());
                }
            }
            for ch in sec.chapters.iter() {
                let Some(ch_url) = ch["url"].as_str() else { continue };
                let ch_src = ch["_sourceId"].as_str().filter(|s| !s.is_empty()).unwrap_or(&meta.source);
                if !existing_keys.insert((ch_src.to_owned(), ch_url.to_owned())) {
                    continue;
                }
                if let Some(&m) = sec.marks.get(ch_url) {
                    donor_marks.push((ch_url.to_owned(), m));
                }
                if sec.bookmarks.contains(ch_url) {
                    donor_bookmarks.push(ch_url.to_owned());
                }
                if let Some(&cp) = sec.chapter_progress.get(ch_url) {
                    donor_progress.push((ch_url.to_owned(), cp));
                }
                let mut tagged = ch.clone();
                if let Some(obj) = tagged.as_object_mut()
                    && !obj.get("_sourceId").and_then(Value::as_str).is_some_and(|s| !s.is_empty())
                {
                    obj.insert("_sourceId".into(), Value::String(meta.source.clone()));
                    obj.insert("_sourceName".into(), Value::String(meta.source_name.clone()));
                    obj.insert("_mangaUrl".into(), Value::String(meta.url.clone()));
                    obj.insert("_mangaTitle".into(), Value::String(meta.title.clone()));
                }
                extra_chapters.push(tagged);
                added_chapters += 1;
            }
            sec.in_library = false;
            merged_donor_keys.push((meta.source.clone(), meta.url.clone()));
            new_merged.push(meta);
        }
        if new_merged.is_empty() {
            return (0, Vec::new());
        }
        let primary = &mut self.data.series[p_ix];
        let mut list = (*primary.chapters).clone();
        list.extend(extra_chapters);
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
        for (u, m) in donor_marks {
            primary.marks.entry(u).or_insert(m);
        }
        primary.bookmarks.extend(donor_bookmarks);
        for (u, cp) in donor_progress {
            primary.chapter_progress.entry(u).or_insert(cp);
        }
        if let Some(np) = newest_progress
            && primary.progress.as_ref().is_none_or(|p| np.at > p.at)
        {
            primary.set_progress(np);
        }
        let entry = self.data.prefs.library_options.merged_sources.entry(p_key).or_default();
        for m in new_merged {
            if !entry.iter().any(|e| e.source == m.source && e.url == m.url) {
                entry.push(m);
            }
        }
        self.library_urls.take();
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
        if let Some(p) = self.data.series.iter_mut().find(|s| s.source == primary_source && s.url() == primary_url) {
            let mut kept: Vec<Value> = Vec::with_capacity(p.chapters.len());
            let mut removed_urls: std::collections::HashSet<String> = std::collections::HashSet::new();
            for c in p.chapters.iter() {
                if c["_sourceId"].as_str() == Some(secondary_source)
                    && c["_mangaUrl"].as_str() == Some(secondary_url)
                {
                    if let Some(u) = c["url"].as_str() {
                        removed_urls.insert(u.to_owned());
                    }
                } else {
                    kept.push(c.clone());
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
            p.chapters = Arc::new(kept);
        }
        if let Some(sec) = self.data.series.iter_mut().find(|s| s.source == secondary_source && s.url() == secondary_url) {
            sec.in_library = removed_meta.was_in_library;
        }
        self.library_urls.take();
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
        let Some(ix) = self.data.series.iter().position(|s| s.source == source && s.url() == url) else {
            return 0;
        };
        self.ensure_chapters_at(ix);
        let dups = self.data.prefs.mark_duplicates_read;
        let marked = apply_track_progress_to_local(&mut self.data.series[ix], dups);
        if marked == 0 {
            return 0;
        }
        self.dirty_series_keys.insert((source.to_owned(), url.to_owned()));
        self.save_soon(cx);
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
    let visible_urls: std::collections::HashSet<&str> =
        visible.iter().filter_map(|c| c["url"].as_str()).collect();
    let mut to_mark: Vec<String> = visible
        .iter()
        .filter_map(|c| {
            let u = c["url"].as_str()?;
            // Respect both already-read (`true`) and explicitly marked-unread (`false`) chapters.
            if s.marks.contains_key(u) {
                return None;
            }
            let n = crate::migrate::chapter_number(c)?;
            (n <= max_remote).then(|| u.to_owned())
        })
        .collect();
    if to_mark.is_empty() {
        return 0;
    }
    // Expand duplicates only to visible, unmarked chapters so explicit `false` and hidden scanlators survive.
    if dups {
        let mut selected: std::collections::HashSet<String> = to_mark.iter().cloned().collect();
        for group in duplicate_chapters(&s.chapters) {
            let url_at = |i: &usize| s.chapters[*i]["url"].as_str().unwrap_or_default();
            if group.iter().any(|i| selected.contains(url_at(i))) {
                for i in &group {
                    let u = url_at(i);
                    if !u.is_empty() && visible_urls.contains(u) && !s.marks.contains_key(u) && selected.insert(u.to_owned()) {
                        to_mark.push(u.to_owned());
                    }
                }
            }
        }
    }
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

        store.data.series = vec![primary, sec_in, sec_out, sec_same_src];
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
        assert!(!store.auto_delete_allowed("pri", "/p", "/loc-ch1", false), "merged local chapter must never auto-delete");
        assert!(!store.auto_delete_allowed("pri", "/p", "/s1-only", false), "bookmarked merged chapter must not auto-delete");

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
            mk("safe", "/ok", "VisibleTitle", vec![1]),
            mk("safe", "/dual", "DualTitle", vec![1, 10]),
            mk("safe", "/hid", "HiddenTitle", vec![10]),
            mk("safe", "/ncat", "NsfwCatTitle", vec![20]),
            mk("nsfw-src", "/nsrc", "NsfwSrcTitle", vec![1]),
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
}
