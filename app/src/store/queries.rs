//! Library visibility queries, smart update checks, overrides, saved searches, and duplicate merging.

use super::*;

impl Store {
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
        match self.db.set_override(db_key, ov.clone()) {
            Ok(()) => {
                if ov.is_empty() {
                    self.overrides.remove(&key);
                } else {
                    self.overrides.insert(key, ov);
                }
                self.library_gen = self.library_gen.wrapping_add(1);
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


    pub(super) fn merge_overrides(&mut self, keep: &(String, String), donors: &[(String, String)]) {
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
                    self.overrides.insert(keep.clone(), merged);
                }
                Err(e) => tracing::warn!(target: "store", "merge_overrides({}, {}): {e}", keep.0, keep.1),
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

    pub(super) fn merge_series_into(target: &mut Series, donors: Vec<Series>) {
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
}
