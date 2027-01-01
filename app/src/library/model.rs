//! Library state transitions, filtering, download index scanning, and overlay coordination.

use super::*;

impl Library {
    pub(super) fn open_random(&mut self, cx: &mut Context<Self>) {
        if self.shown.is_empty() {
            return;
        }
        let mut buf = [0u8; 8];
        let _ = getrandom::fill(&mut buf);
        let pick = self.shown[(u64::from_le_bytes(buf) as usize) % self.shown.len()];
        self.open(pick, cx);
    }

    pub(super) fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        let _ = self.filter.cycle(filter);
        self.held = None;
        self.save_view(cx);
    }

    pub(super) fn set_sort(&mut self, sort: Sort, cx: &mut Context<Self>) {
        self.reversed &= self.sort == sort;
        self.sort = sort;
        self.sort_open = false;
        self.relayout = true;
        if sort == Sort::Random {
            self.shuffle = now_ms();
            self.built_view = None;
        }
        self.save_view(cx);
    }

    pub(super) fn set_display(&mut self, display: Display, cx: &mut Context<Self>) {
        self.display = display;
        self.save_view(cx);
    }

    pub(super) fn set_card_size(&mut self, size: CardSize, cx: &mut Context<Self>) {
        self.card_size = size;
        self.cards.columns = 0;
        self.save_view(cx);
    }

    pub fn set_locked(&mut self, locked: bool, cx: &mut Context<Self>) {
        self.locked = locked;
        if !locked {
            self.maybe_launch_check(cx);
        }
    }

    pub fn set_updates_page(&mut self, on: bool) {
        if self.updates_page && !on {
            self.updates_limit = UPDATES;
        }
        self.preserve_updates_scroll = false;
        self.updates_page = on;
    }


    pub(super) fn resume(&mut self, ix: usize, chapter: Option<usize>, cx: &mut Context<Self>) {
        let s = &self.series[ix];
        let source = self.registry.read(cx).source_or_saved(&s.source, &s.source_name);
        let target = match chapter {
            Some(c) => Some((c, 0)),
            None => self.store.read(cx).get(&s.source, s.url()).and_then(|full| full.resume_at(&s.chapters)),
        };
        let Some((index, page)) = target.filter(|_| !s.chapters.is_empty() && source.installed) else {
            return cx.emit(OpenManga { source, manga: s.manga.clone() });
        };
        cx.emit(Resume { source, manga: s.manga.clone(), chapters: s.chapters.clone(), index, page });
    }

    /// Remembers the top visible row and the opened card before opening the panel or reflowing.
    pub(super) fn hold(&mut self, opened: Option<usize>) {
        if self.items.is_empty() {
            return;
        }
        let top = self.list.logical_scroll_top();
        let bottom = self.list.viewport_bounds().bottom();
        let seen = (top.item_ix..self.items.len())
            .take_while(|&ix| self.list.bounds_for_item(ix).is_some_and(|b| b.top() < bottom));
        let opened_spot = opened.and_then(|s_ix| {
            let key = self.key_of(s_ix);
            let target = Spot::Card(key);
            seen.into_iter().any(|ix| self.items[ix].holds(&target, self)).then_some(target)
        });
        let first = self.items.get(top.item_ix).and_then(|i| i.spot(self));
        self.held = Some(Held { top, first, opened: opened_spot, width: self.width, cols: self.cols, tall: self.tall });
        self.rest = Some(top);
    }

    pub(super) fn open(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.hold(Some(ix));
        let s = &self.series[ix];
        let source = self.registry.read(cx).source_or_saved(&s.source, &s.source_name);
        cx.emit(OpenManga { source, manga: s.manga.clone() });
    }

    pub(super) fn open_chapters(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.hold(Some(ix));
        let s = &self.series[ix];
        let source = self.registry.read(cx).source_or_saved(&s.source, &s.source_name);
        cx.emit(OpenMangaChapters(OpenManga { source, manga: s.manga.clone() }));
    }

    pub(super) fn menu(&self, ix: usize, at: Point<Pixels>, cx: &mut Context<Self>) {
        let s = &self.series[ix];
        let source = self.registry.read(cx).source_or_saved(&s.source, &s.source_name);
        if !self.updates_page && ix < self.library_len {
            crate::menu::show_with_select(source, s.manga.clone(), at, cx);
        } else {
            crate::menu::show(source, s.manga.clone(), None, at, cx);
        }
    }

    pub(super) fn cover_key_of(&self, ix: usize, cx: &App) -> Option<String> {
        let s = &self.series[ix];
        let store = self.store.read(cx);
        if let Some(path) = store.override_cover(&s.source, s.url()) {
            return Some(format!("ovcover:{}:{}", store.overrides_gen(), path.display()));
        }
        s.manga["thumbnailUrl"].as_str().map(str::to_string)
    }

    pub(super) fn cover_of(&mut self, ix: usize, cx: &mut Context<Self>) -> Option<Arc<gpui::RenderImage>> {
        let s = &self.series[ix];
        let custom_cover = self.store.read(cx).override_cover(&s.source, s.url());
        if let Some(path) = custom_cover {
            let key = format!("ovcover:{}:{}", self.store.read(cx).overrides_gen(), path.display());
            return self.covers.get(&self.cache, Some(Fetch::File(path)), Some(&key), |l: &mut Library| &mut l.covers, cx);
        }
        let source = self.registry.read(cx).source(&s.source);
        let url = s.manga["thumbnailUrl"].as_str().map(str::to_string);
        self.covers.get(&self.cache, source.map(Fetch::Cover), url.as_deref(), |l: &mut Library| &mut l.covers, cx)
    }

    pub fn dial_open(&self, cx: &App) -> bool {
        self.dial.read(cx).is_open()
    }

    pub fn close_all_overlays(&mut self, cx: &mut Context<Self>) {
        self.smart_open = false;
        self.smart_edit_id = None;
        self.smart_err.clear();
        self.presets_open = false;
        self.preset_err.clear();
        self.dupes_open = false;
        self.dupes_note.clear();
        self.pin_open = false;
        self.pin_err.clear();
        self.errors.open = false;
        self.panels.close();
        self.sort_open = false;
        self.display_open = false;
        self.filter_open = false;
        self.group_open = false;
        self.update_menu_open = false;
        self.upd_filters_open = false;
        self.skipped_open = false;
        self.bulk_cat_open = false;
        self.bulk_more_open = false;
        self.tools_open = false;
        self.confirm_item = None;
        self.confirm_item_task = None;
        self.ac_matches.clear();
        self.ac_index = 0;
        self.search.update(cx, |i, _| i.clear_on_escape = true);
        self.clear_bulk(cx);
        cx.notify();
    }

    pub fn close_errors(&mut self, cx: &mut Context<Self>) -> bool {
        if self.smart_open {
            self.smart_open = false;
            self.smart_edit_id = None;
            self.smart_err.clear();
            cx.notify();
            return true;
        }
        if self.presets_open {
            self.presets_open = false;
            self.preset_err.clear();
            cx.notify();
            return true;
        }
        if self.dupes_open {
            self.dupes_open = false;
            self.dupes_note.clear();
            cx.notify();
            return true;
        }
        if self.pin_open {
            self.pin_open = false;
            self.pin_err.clear();
            cx.notify();
            return true;
        }
        if self.errors.open {
            self.errors.open = false;
            cx.notify();
            return true;
        }
        if self.panels.close() {
            cx.notify();
            return true;
        }
        if self.sort_open || self.display_open || self.filter_open || self.group_open || self.update_menu_open || self.upd_filters_open || self.skipped_open || self.bulk_cat_open || self.bulk_more_open || self.tools_open {
            self.sort_open = false;
            self.display_open = false;
            self.filter_open = false;
            self.group_open = false;
            self.update_menu_open = false;
            self.upd_filters_open = false;
            self.skipped_open = false;
            self.bulk_cat_open = false;
            self.bulk_more_open = false;
            self.tools_open = false;
            cx.notify();
            return true;
        }
        if !self.ac_matches.is_empty() {
            self.ac_matches.clear();
            self.ac_index = 0;
            self.search.update(cx, |i, _| i.clear_on_escape = true);
            cx.notify();
            return true;
        }
        if self.bulk_mode {
            self.clear_bulk(cx);
            return true;
        }
        false
    }


    pub(super) fn has_effective_filters(&self) -> bool {
        self.filter.active().next().is_some()
            || !self.tracker_statuses.is_empty()
            || !self.query.is_empty()
            || self.dynamic_cat.is_some()
            || self.show_dupes
    }

    pub(super) fn has_active_filters(&self) -> bool {
        self.has_effective_filters() || self.filter_or
    }

    pub(super) fn matches_filters_for(&self, i: usize, dupe_set: Option<&HashSet<usize>>, cx: &App) -> bool {
        if dupe_set.is_some_and(|set| !set.contains(&i)) {
            return false;
        }
        let s = &self.series[i];
        let store = self.store.read(cx);
        let ov = store.override_for(&s.source, s.url());
        if !matches_smart_query_ov(s, ov, &self.query) {
            return false;
        }
        let active: Vec<_> = self.filter.active().collect();
        let tr_active = !self.tracker_statuses.is_empty();
        if active.is_empty() && !tr_active {
            return true;
        }
        let registry = self.registry.read(cx);
        let check = |(f, include): &(Filter, bool)| *include == match f {
            Filter::All => true,
            Filter::New => self.stats[i].unread > 0,
            Filter::Unread => self.stats[i].not_read > 0,
            Filter::Started => s.progress.is_some() || s.marks.values().any(|&read| read),
            Filter::Done => self.stats[i].caught_up,
            Filter::Orphaned => registry.orphaned(&s.source),
            Filter::Downloaded => self.downloads_of(i) > 0,
            Filter::Tracked => !s.tracks.is_empty(),
            Filter::Ongoing => store.effective_status(&s.source, s.url(), s.manga["status"].as_i64()) == Some(1),
            Filter::Bookmarked => !s.bookmarks.is_empty(),
            Filter::Categorized => !s.categories.is_empty(),
            Filter::Mature => {
                let prefs = store.prefs();
                prefs.nsfw_sources.contains(&s.source)
                    || s.categories.iter().any(|id| prefs.nsfw_categories.contains(id))
            }
            Filter::Completed => matches!(store.effective_status(&s.source, s.url(), s.manga["status"].as_i64()), Some(2 | 4)),
        };
        let tr_match = s
            .tracks
            .iter()
            .filter_map(|t| crate::track::status_bucket(t.tracker, t.status))
            .any(|b| self.tracker_statuses.contains(&b));
        if self.filter_or {
            active.iter().any(check) || (tr_active && tr_match)
        } else {
            active.iter().all(check) && (!tr_active || tr_match)
        }
    }


    pub(super) fn count_of(&self, i: usize, cx: &App) -> (usize, &'static str) {
        if self.sort == Sort::Unread || self.store.read(cx).prefs().library_count_mode == "total" {
            (self.stats[i].not_read, "unread")
        } else {
            (self.stats[i].unread, "new")
        }
    }

    pub fn invalidate_downloads(&mut self) {
        self.disk_scan = None;
        self.disk_dirty = true;
        self.disk_refresh_all = false;
        self.on_disk.clear();
        self.built_view = None;
    }

    pub(super) fn refresh_downloads(&mut self) {
        self.disk_scan = None;
        self.disk_dirty = true;
        self.disk_refresh_all = true;
    }

    pub(super) fn scan_downloads(&mut self, cx: &mut Context<Self>) {
        if !self.disk_dirty || self.disk_scan.is_some() { return }
        let needed = if self.updates_page {
            true
        } else {
            self.dupes_open || self.filter.state(Filter::Downloaded) != 0 || self.store.read(cx).prefs().download_badge
        };
        if !needed { return }
        self.disk_dirty = false;
        let full_rescan = std::mem::take(&mut self.disk_refresh_all);
        let registry = self.registry.read(cx);
        let mut seen_keys: HashSet<(String, String)> = HashSet::new();
        let mut pending: Vec<((String, String), Source)> = Vec::new();
        for s in &self.series[..self.library_len] {
            let title = s.title().to_owned();
            let primary_key = (s.source.clone(), title.clone());
            if seen_keys.insert(primary_key.clone()) && (full_rescan || !self.on_disk.contains_key(&primary_key)) {
                pending.push((primary_key, registry.source_or_saved(&s.source, &s.source_name)));
            }
            if self.updates_page {
                for ch in s.chapters.iter() {
                    if let Some(src_id) = ch["_sourceId"].as_str().filter(|id| !id.is_empty() && *id != s.source) {
                        let key = (src_id.to_owned(), title.clone());
                        if seen_keys.insert(key.clone()) && (full_rescan || !self.on_disk.contains_key(&key)) {
                            let src_name = ch["_sourceName"].as_str().unwrap_or(&s.source_name);
                            pending.push((key, registry.source_or_saved(src_id, src_name)));
                        }
                    }
                }
            }
        }
        if pending.is_empty() {
            if full_rescan {
                self.on_disk.clear();
            }
            return;
        }
        self.disk_scan = Some(cx.spawn(async move |this, cx| {
            let entries = cx.background_executor().spawn(async move {
                pending.into_iter().map(|(key, source)| {
                    let files = crate::downloads::downloaded(&source, &key.1);
                    let budget = crate::downloads::chapter_budget_for(&source, &key.1);
                    (key, (files, budget))
                }).collect::<Vec<_>>()
            }).await;
            let _ = this.update(cx, |this, cx| {
                if full_rescan {
                    this.on_disk = entries.into_iter().collect();
                } else {
                    this.on_disk.extend(entries);
                }
                this.disk_scan = None;
                let affects_filter = if this.updates_page {
                    this.updates_filter == UpdatesFilter::Downloaded
                } else {
                    this.filter.state(Filter::Downloaded) != 0
                };
                if affects_filter {
                    this.built_view = None;
                    if this.updates_page {
                        this.preserve_updates_scroll = true;
                    } else {
                        this.relayout = true;
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn downloads_of(&self, i: usize) -> usize {
        let s = &self.series[i];
        self.on_disk.get(&(s.source.clone(), s.title().into())).map_or(0, |(f, _)| f.len())
    }

    pub(super) fn on_disk(&self, s: &Series, ci: usize) -> bool {
        let ch = &s.chapters[ci];
        let src_id = ch["_sourceId"].as_str().filter(|x| !x.is_empty()).unwrap_or(&s.source);
        self.on_disk
            .get(&(src_id.to_owned(), s.title().into()))
            .is_some_and(|(files, budget)| crate::downloads::contains_chapter(files, *budget, ch))
    }


    pub(super) fn mark_update(&self, src: &str, name: &str, manga: &Value, chapters: &[Value], cx: &mut Context<Self>) {
        let url = manga["url"].as_str().unwrap_or_default();
        self.store.update(cx, |store, cx| {
            let duplicates = store.prefs().mark_duplicates_read;
            let keys: Vec<String> = match store.get(src, url) {
                Some(s) => s.chapter_keys_in(chapters),
                None => chapters.iter().filter_map(|c| c["url"].as_str().map(str::to_string)).collect(),
            };
            store.update(src, name, manga, cx, |s| s.mark_chapters(&keys, true, duplicates));
        });
    }

}

/// "SUN 16 NOV" for a date in milliseconds (local timezone).
pub(crate) fn day_label(ms: i64) -> String {
    day_label_from_ymd(&crate::time::ymd(ms), crate::time::local_day(ms))
}

pub(super) fn day_label_from_ymd(ymd: &str, local_day: i64) -> String {
    const DAYS: [&str; 7] = ["THU", "FRI", "SAT", "SUN", "MON", "TUE", "WED"];
    const MONTHS: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];
    let mut parts = ymd.rsplitn(3, '-');
    let day = parts.next().unwrap_or("").trim_start_matches('0');
    let month = parts.next().unwrap_or("1").parse::<usize>().unwrap_or(1).clamp(1, 12);
    let idx = local_day.rem_euclid(7) as usize;
    format!("{} {day} {}", DAYS[idx], MONTHS[month - 1])
}

pub(super) fn has_archive_ext(url: &str) -> bool {
    let base = url.split(['?', '#']).next().unwrap_or(url);
    base.rsplit('.').next().is_some_and(|ext| {
        ext.eq_ignore_ascii_case("cbz") || ext.eq_ignore_ascii_case("zip")
    })
}

