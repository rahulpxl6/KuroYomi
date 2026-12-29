//! Library visibility queries, smart update checks, overrides, saved searches, and duplicate merging.

use super::*;

impl Store {
    /// One O(1) lookup per discovery card via the unified secondary index.
    pub fn in_library(&self, source: &str, url: &str) -> bool {
        self.ensure_indices()
            .in_library_urls
            .get(source)
            .is_some_and(|urls| urls.contains(url))
    }

    pub fn get(&self, source: &str, url: &str) -> Option<&Series> {
        let ix = self.index_position_live(source, url)?;
        self.data.series.get(ix).map(Arc::as_ref)
    }

    #[allow(dead_code)] // Public L6.1.1 indexed lookup for L6.1d-q
    pub fn get_arc(&self, source: &str, url: &str) -> Option<Arc<Series>> {
        let ix = self.index_position_live(source, url)?;
        self.data.series.get(ix).cloned()
    }

    pub fn by_category(&self, cat_id: i64) -> Vec<Arc<Series>> {
        let idx = self.ensure_indices();
        idx.by_category
            .get(&cat_id)
            .into_iter()
            .flatten()
            .filter_map(|&i| self.data.series.get(i).cloned())
            .collect()
    }

    #[allow(dead_code)] // Public L6.1.1 indexed lookup for L6.1d-q
    pub fn by_source(&self, source: &str) -> Vec<Arc<Series>> {
        let idx = self.ensure_indices();
        idx.by_source
            .get(source)
            .into_iter()
            .flatten()
            .filter_map(|&i| self.data.series.get(i).cloned())
            .collect()
    }

    #[allow(dead_code)] // Public L6.1.1 indexed lookup for L6.1d-q
    pub fn by_title_key(&self, key: &str) -> Vec<Arc<Series>> {
        if key.is_empty() {
            return vec![];
        }
        let idx = self.ensure_indices();
        idx.by_title_key
            .get(key)
            .into_iter()
            .flatten()
            .filter_map(|&i| self.data.series.get(i).cloned())
            .collect()
    }

    #[allow(dead_code)] // Public L6.1.1 indexed lookup for L6.1d-q
    pub fn by_track(&self, tracker: i64, media_id: i64) -> Vec<Arc<Series>> {
        if tracker <= 0 || media_id <= 0 {
            return vec![];
        }
        let idx = self.ensure_indices();
        idx.by_track
            .get(&(tracker, media_id))
            .into_iter()
            .flatten()
            .filter_map(|&i| self.data.series.get(i).cloned())
            .collect()
    }

    /// O(|matches|) duplicate-add lookup using `by_title_key` and `by_track` indices.
    pub fn matching_add(&self, source: &str, url: &str, title_key: &str, tracks: &[Track]) -> Vec<Arc<Series>> {
        let mut seen = HashSet::new();
        let mut hits = Vec::new();
        let idx = self.ensure_indices();
        if !title_key.is_empty()
            && let Some(list) = idx.by_title_key.get(title_key)
        {
            for &i in list {
                if seen.insert(i)
                    && let Some(s) = self.data.series.get(i)
                    && s.in_library
                    && (s.source != source || s.url() != url)
                {
                    hits.push(s.clone());
                }
            }
        }
        for t in tracks {
            if t.tracker > 0 && t.media_id > 0
                && let Some(list) = idx.by_track.get(&(t.tracker, t.media_id))
            {
                for &i in list {
                    if seen.insert(i)
                        && let Some(s) = self.data.series.get(i)
                        && s.in_library
                        && (s.source != source || s.url() != url)
                    {
                        hits.push(s.clone());
                    }
                }
            }
        }
        hits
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
        self.data.series = series.into_iter().map(Arc::new).collect();
        f(&mut self.data.prefs);
        self.invalidate_indices();
        self.bump_library_gen();
    }

    /// Whether the category's tab is left off the Library page.
    pub fn hides_category(&self, id: i64) -> bool {
        let p = &self.data.prefs;
        p.nsfw.get(Area::Library) && p.nsfw_categories.contains(&id)
    }

    pub fn library(&self) -> Vec<&Series> {
        let mut list: Vec<&Series> = self.data.series.iter().filter(|s| s.in_library).map(Arc::as_ref).collect();
        list.sort_by_key(|s| -s.last_active());
        list
    }

    pub fn history(&self) -> Vec<&Series> {
        let mut list: Vec<&Series> = self
            .data
            .series
            .iter()
            .filter(|s| s.progress.is_some())
            .map(Arc::as_ref)
            .collect();
        list.sort_by_key(|s| -s.progress.as_ref().map_or(0, |p| p.at));
        list
    }


    /// Smart library update rules (Mihon/Komikku), honoring `SeriesOverride.status`
    /// and skipping Completed (2), Publishing finished (4), and Cancelled (5).
    pub fn should_update_series(&self, s: &Series) -> bool {
        let p = &self.data.prefs;
        if p.update_skip_completed
            && matches!(self.effective_status(&s.source, s.url(), s.manga["status"].as_i64()), Some(2 | 4 | 5))
        {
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

    pub fn effective_status(&self, source: &str, url: &str, fallback: Option<i64>) -> Option<i64> {
        self.overrides
            .get(&(source.to_string(), url.to_string()))
            .and_then(|o| o.status)
            .or(fallback)
    }

    /// Returns the validated custom cover path using the cached existence check (no `stat()` in render).
    pub fn override_cover(&self, source: &str, url: &str) -> Option<PathBuf> {
        let key = (source.to_string(), url.to_string());
        if !self.override_cover_exists.get(&key).copied().unwrap_or(false) {
            return None;
        }
        self.overrides
            .get(&key)
            .map(|o| o.cover_path.trim())
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
    }

    pub(super) fn update_override_cover_cache(&mut self, key: &(String, String), cover_path: &str) {
        let trimmed = cover_path.trim();
        if trimmed.is_empty() {
            self.override_cover_exists.remove(key);
        } else {
            self.override_cover_exists.insert(key.clone(), Path::new(trimmed).is_file());
        }
    }

    pub(crate) fn apply_override_cover_exists(&mut self, next: HashMap<(String, String), bool>, cx: &mut Context<Self>) {
        // Keep entries consistent if overrides were added/edited while the background stat ran.
        let mut updated = self.override_cover_exists.clone();
        let mut changed = false;
        for (k, exists) in next {
            let still_has_path = self.overrides.get(&k).is_some_and(|o| !o.cover_path.trim().is_empty());
            if still_has_path && updated.get(&k).copied() != Some(exists) {
                updated.insert(k, exists);
                changed = true;
            }
        }
        if changed {
            self.override_cover_exists = updated;
            self.view_models.borrow_mut().take();
            self.bump_overrides_gen();
            cx.notify();
        }
    }

    #[cfg(test)]
    pub fn refresh_override_covers(&mut self) {
        self.override_cover_exists = self
            .overrides
            .iter()
            .filter_map(|(k, ov)| {
                let p = ov.cover_path.trim();
                (!p.is_empty()).then(|| (k.clone(), Path::new(p).is_file()))
            })
            .collect();
        self.view_models.borrow_mut().take();
        self.bump_overrides_gen();
    }

    pub fn view_models(&self) -> Arc<HashMap<(String, String), Arc<SeriesViewModel>>> {
        if let Some(cached) = self.view_models.borrow().as_ref() {
            return cached.clone();
        }
        let mut map = HashMap::with_capacity(self.data.series.len());
        for s in &self.data.series {
            let key = (s.source.clone(), s.url().to_string());
            let ov = self.overrides.get(&key);
            let exists = self.override_cover_exists.get(&key).copied().unwrap_or(false);
            map.entry(key).or_insert_with(|| Arc::new(SeriesViewModel::from_series(s, ov, exists)));
        }
        let arc = Arc::new(map);
        *self.view_models.borrow_mut() = Some(arc.clone());
        arc
    }

    pub fn view_model(&self, source: &str, url: &str) -> Option<Arc<SeriesViewModel>> {
        self.view_models().get(&(source.to_string(), url.to_string())).cloned()
    }

    pub fn set_override(&mut self, source: &str, url: &str, ov: SeriesOverride, cx: &mut Context<Self>) {
        let key = (source.to_string(), url.to_string());
        let db_key = format!("{source}\u{1}{url}");
        match self.db.set_override(db_key, ov.clone()) {
            Ok(()) => {
                if ov.is_empty() {
                    self.overrides.remove(&key);
                    self.override_cover_exists.remove(&key);
                } else {
                    self.update_override_cover_cache(&key, &ov.cover_path);
                    self.overrides.insert(key, ov);
                }
                self.invalidate_indices();
                self.bump_overrides_gen();
                cx.notify();
            }
            Err(e) => tracing::warn!(target: "store", "set_override({source}, {url}): {e}"),
        }
    }

    pub fn saved_searches(&self, source: &str) -> Vec<SavedSearch> {
        self.saved_searches.iter().filter(|s| s.source == source).cloned().collect()
    }

    pub fn add_saved_search(&mut self, source: &str, name: &str, query: &str, filters_json: &str, cx: &mut Context<Self>) {
        let at = now_ms();
        match self.db.add_saved_search(source.to_string(), name.to_string(), query.to_string(), filters_json.to_string(), at) {
            Ok(id) => {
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
            Err(e) => tracing::warn!(target: "store", "add_saved_search({source}): {e}"),
        }
    }

    pub fn remove_saved_search(&mut self, id: i64, cx: &mut Context<Self>) {
        match self.db.remove_saved_search(id) {
            Ok(()) => {
                self.saved_searches.retain(|s| s.id != id);
                cx.notify();
            }
            Err(e) => tracing::warn!(target: "store", "remove_saved_search({id}): {e}"),
        }
    }


    pub(crate) fn merge_overrides(&mut self, keep: &(String, String), donors: &[(String, String)]) {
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
            match self.db.set_override(db_key, merged.clone()) {
                Ok(()) => {
                    self.update_override_cover_cache(keep, &merged.cover_path);
                    self.overrides.insert(keep.clone(), merged);
                    self.invalidate_indices();
                    self.bump_overrides_gen();
                }
                Err(e) => tracing::warn!(target: "store", "merge_overrides({}, {}): {e}", keep.0, keep.1),
            }
        }
    }

    /// Copies per-series chapter sort from `from_key` to `to_key` when the target lacks one.
    pub(crate) fn migrate_series_sort(&mut self, from_key: &(String, String), to_key: &(String, String)) {
        if from_key == to_key {
            return;
        }
        let fk = LibraryOptions::series_key(&from_key.0, &from_key.1);
        let tk = LibraryOptions::series_key(&to_key.0, &to_key.1);
        if !self.data.prefs.library_options.series_chapter_sorts.contains_key(&tk)
            && let Some(&sort) = self.data.prefs.library_options.series_chapter_sorts.get(&fk)
        {
            self.data.prefs.library_options.series_chapter_sorts.insert(tk, sort);
            self.meta_dirty = true;
            self.bump_prefs_gen();
        }
    }

    /// Removes orphaned override and per-series sort metadata if `key` was purged from `series`.
    pub(crate) fn clear_override_if_missing(&mut self, key: &(String, String)) {
        if self.index_position(&key.0, &key.1).is_some() {
            return;
        }
        if self.overrides.remove(key).is_some() {
            self.override_cover_exists.remove(key);
            let db_key = format!("{}\u{1}{}", key.0, key.1);
            if let Err(e) = self.db.set_override(db_key, SeriesOverride::default()) {
                tracing::warn!(target: "store", "clear_override_if_missing({}, {}): {e}", key.0, key.1);
            }
            self.invalidate_indices();
            self.bump_overrides_gen();
        }
        let sk = LibraryOptions::series_key(&key.0, &key.1);
        if self.data.prefs.library_options.series_chapter_sorts.remove(&sk).is_some() {
            self.meta_dirty = true;
            self.bump_prefs_gen();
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
            let mut pos_by_key: HashMap<(String, String), usize> = HashMap::with_capacity(series.len());
            for (i, s) in series.iter().enumerate() {
                pos_by_key.entry((s.source.clone(), s.url().to_string())).or_insert(i);
            }
            let Some(&keep_idx) = pos_by_key.get(&keep) else {
                return 0;
            };
            let mut merged = 0usize;
            let mut donors: Vec<Series> = Vec::new();
            for (src, url) in &drop_keys {
                if src == &keep.0 && url == &keep.1 {
                    continue;
                }
                if let Some(&d_ix) = pos_by_key.get(&(src.clone(), url.clone()))
                    && series[d_ix].in_library
                {
                    let d = Arc::make_mut(&mut series[d_ix]);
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
            Self::merge_series_into(Arc::make_mut(&mut series[keep_idx]), donors);
            merged
        });
        if merged > 0 {
            self.merge_overrides(&keep, &merged_donor_keys);
            // Delete donor overrides only if the donor row was permanently purged.
            let mut cleared_any = false;
            for d_key in &merged_donor_keys {
                if d_key != &keep && self.index_position(&d_key.0, &d_key.1).is_none()
                    && self.overrides.remove(d_key).is_some()
                {
                    self.override_cover_exists.remove(d_key);
                    let db_key = format!("{}\u{1}{}", d_key.0, d_key.1);
                    if let Err(e) = self.db.set_override(db_key, SeriesOverride::default()) {
                        tracing::warn!(target: "store", "clear merged donor override({}, {}): {e}", d_key.0, d_key.1);
                    }
                    cleared_any = true;
                }
            }
            if cleared_any {
                self.invalidate_indices();
                self.bump_overrides_gen();
            }
        }
        merged
    }

    pub(super) fn merge_series_into(target: &mut Series, donors: Vec<Series>) {
        target.in_library = true;
        target.migrate_read_marks();
        let (by_num, by_name) = {
            let target_col = target.colliding_urls();
            let mut by_num: HashMap<i64, String> = HashMap::with_capacity(target.chapters.len());
            let mut by_name: HashMap<String, String> = HashMap::with_capacity(target.chapters.len());
            for nc in target.chapters.iter() {
                let tkey = chapter_state_key_with(&target.source, nc, target_col.as_ref()).into_owned();
                if let Some(k) = number_key(nc) {
                    by_num.entry(k).or_insert_with(|| tkey.clone());
                }
                if let Some(nm) = nc["name"].as_str().filter(|s| !s.is_empty()) {
                    by_name.entry(nm.to_lowercase()).or_insert(tkey);
                }
            }
            (by_num, by_name)
        };
        let match_key = |ch: &Value| -> Option<&str> {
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
            for c in &d.categories {
                if !target.categories.contains(c) {
                    target.categories.push(*c);
                }
            }
            for track in &d.tracks {
                if !target.tracks.iter().any(|t| t.tracker == track.tracker) {
                    target.tracks.push(track.clone());
                }
            }
            merge_reader_prefs_into(&mut target.reader, &d.reader);
            let d_col = d.colliding_urls();
            let mut read_keys = Vec::new();
            let mut unread_keys = Vec::new();
            let mut bm_keys = Vec::new();
            for old_ch in d.chapters.iter() {
                let Some(_) = old_ch["url"].as_str() else {
                    continue;
                };
                let dkey = chapter_state_key_with(&d.source, old_ch, d_col.as_ref());
                let mark = d.marks.get(dkey.as_ref()).copied();
                let is_bm = d.bookmarks.contains(dkey.as_ref());
                let cp = d.chapter_progress.get(dkey.as_ref()).copied();
                if mark.is_none() && !is_bm && cp.is_none() {
                    continue;
                }
                if let Some(nk) = match_key(old_ch) {
                    match mark {
                        Some(true) => read_keys.push(nk.to_string()),
                        Some(false) => unread_keys.push(nk.to_string()),
                        None => {}
                    }
                    if is_bm {
                        bm_keys.push(nk.to_string());
                    }
                    if let Some(cp) = cp {
                        target.chapter_progress.entry(nk.to_string()).or_insert(cp);
                    }
                }
            }
            for k in unread_keys {
                target.marks.entry(k).or_insert(false);
            }
            if !read_keys.is_empty() {
                for k in read_keys {
                    target.marks.insert(k, true);
                }
            }
            target.bookmarks.extend(bm_keys);
            if let Some(dp) = d.progress.as_ref() {
                let newer = target.progress.as_ref().is_none_or(|kp| dp.at > kp.at);
                if newer
                    && let Some(mut mapped) =
                        crate::migrate::map_progress_scoped(dp, &d.source, &d.chapters, &target.source, &target.chapters)
                {
                    let target_col = target.colliding_urls();
                    if let Some(ch) = target.chapters.iter().find(|c| {
                        chapter_state_key_with(&target.source, c, target_col.as_ref()) == mapped.chapter_url.as_str()
                    }) {
                        mapped.chapter_url = chapter_state_key_with(&target.source, ch, target_col.as_ref()).into_owned();
                    }
                    drop(target_col);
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
                    .filter(|c| s.is_chapter_read(c))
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
}
