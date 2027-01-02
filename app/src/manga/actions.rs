//! Store mutations, refresh, downloads, tracking, sharing, and popover state actions for `MangaView`.

use super::*;

impl MangaView {
    pub(super) fn update(&mut self, cx: &mut Context<Self>) {
        if self.updating || self.local || !self.source.installed {
            return; // extension's gone, so show what was saved
        }
        if self.source.id == crate::local::SOURCE_ID {
            let dir = std::path::PathBuf::from(self.url());
            self.updating = true;
            cx.spawn(async move |this, cx| {
                let chs = cx.background_executor().spawn(async move { crate::local::chapters(&dir) }).await;
                let _ = this.update(cx, |this, cx| {
                    this.updating = false;
                    this.chapters = Arc::new(chs);
                    if let Some(f) = &mut this.folder
                        && f.chapter.is_none()
                    {
                        f.chapter = earliest_chapter(&this.chapters);
                    }
                    this.groups = scanlator_counts(&this.chapters);
                    this.status = "".into();
                    this.changed(cx);
                    this.save_if_known(cx);
                });
            })
            .detach();
            return;
        }
        let saved = self.store.read(cx).get(&self.source.id, self.url()).map(|s| s.manga.clone());
        let request = match saved.as_ref().and_then(|s| crate::store::with_found_id(s, &self.manga)) {
            Some(manga) => json!({ "manga": manga, "chapters": [] }),
            None => json!({ "manga": saved.as_ref().unwrap_or(&self.manga), "chapters": &*self.chapters }),
        };
        let source = self.source.clone();
        self.updating = true;
        self.failed = false;
        self.status = if self.chapters.is_empty() { "loading chapters…".into() } else { "".into() };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = source.call(cx, "update", request).await;
            let _ = this.update(cx, |this, cx| {
                this.updating = false;
                match result {
                    Ok(v) => {
                        this.manga = v["manga"].clone();
                        this.desc_blocks = this.manga["description"].as_str().filter(|t| !t.trim().is_empty()).map(crate::rich::parse).unwrap_or_default();
                        let fresh = v["chapters"].as_array().cloned().unwrap_or_default();
                        let (src_id, cur_url) = (this.source.id.clone(), this.url().to_string());
                        let saved_site = this.store.update(cx, |s, cx| {
                            s.follow_rename(&src_id, &cur_url, v["siteUrl"].as_str(), &fresh, cx);
                            s.get(&src_id, &cur_url).and_then(|entry| entry.site_url().map(str::to_string))
                        });
                        if let Some(obj) = this.manga.as_object_mut() {
                            match saved_site {
                                Some(site) => {
                                    obj.insert("siteUrl".into(), site.into());
                                }
                                None => {
                                    obj.remove("siteUrl");
                                }
                            }
                        }
                        this.chapters = Arc::new(crate::store::Store::merge_refreshed_chapters(&this.source.id, &this.chapters, fresh));
                        this.groups = scanlator_counts(&this.chapters);
                        this.changed(cx);
                        this.status = "".into();
                        this.save_if_known(cx);
                        if crate::demo().is_some() && !this.chapters.is_empty() && !crate::demo_mode().starts_with("series") {
                            let last = this.chapters.len() - 1;
                            let preserve = this.store.read(cx).prefs().preserve_position_on_read;
                            let page = this.store.read(cx).get(&this.source.id, this.url()).map_or(0, |s| {
                                let k = s.chapter_key_for_list(&this.chapters, &this.chapters[last]);
                                s.resume_page_with(k.as_ref(), preserve)
                            });
                            cx.emit(MangaEvent::Read { chapters: this.chapters.clone(), index: last, page });
                        }
                    }
                    Err(e) => {
                        this.status = e.into();
                        this.failed = true;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens the source's site in the app to sign in, then loads the series again.
    pub(super) fn open_site(&mut self, cx: &mut Context<Self>) {
        let closed = crate::challenge::browse(cx, &self.source);
        cx.spawn(async move |this, cx| {
            if closed.await.is_ok() {
                let _ = this.update(cx, |this, cx| this.update(cx));
            }
        })
        .detach();
    }

    // Fetching details alone should never create a library record.
    fn save_if_known(&self, cx: &mut Context<Self>) {
        if self.store.read(cx).get(&self.source.id, self.url()).is_some() {
            self.save(cx, |_| {});
        }
    }

    pub(super) fn save(&self, cx: &mut Context<Self>, f: impl FnOnce(&mut crate::store::Series)) {
        let (source, manga, chapters, hidden, chosen, local) =
            (self.source.clone(), self.manga.clone(), self.chapters.clone(), self.hidden.clone(), self.chosen, self.local);
        self.store.update(cx, |store, cx| {
            store.update(&source.id, &source.name, &manga, cx, |s| {
                s.manga = manga.clone();
                if !local || s.chapters.is_empty() {
                    s.chapters = chapters;
                    s.hidden_scanlators = hidden;
                    s.scanlators_chosen = chosen;
                }
                f(s);
            });
        });
    }

    pub(super) fn toggle_library(&mut self, cx: &mut Context<Self>) {
        let (source, manga) = (self.source.clone(), self.manga.clone());
        if self.store.read(cx).get(&self.source.id, self.url()).is_some_and(|s| s.in_library) {
            self.save(cx, |_| {});
            let url = self.url().to_string();
            return self.store.update(cx, |store, cx| store.remove_from_library(&source.id, &url, cx));
        }
        crate::menu::request_add(source, manga, Some(cx.weak_entity()), cx);
    }

    pub(crate) fn add_confirmed(&mut self, cx: &mut Context<Self>) {
        let defaults = self.store.read(cx).default_category_ids();
        self.save(cx, |s| {
            s.in_library = true;
            s.added_at = now_ms();
            if s.categories.is_empty() && !defaults.is_empty() {
                s.categories = defaults;
            }
        });
        let auto_link = self.store.read(cx).prefs().auto_link_tracker;
        let has_track = self.store.read(cx).get(&self.source.id, self.url()).is_some_and(|s| !s.tracks.is_empty());
        if auto_link && !has_track {
            self.open_tracking(cx);
        }
    }


    pub(super) fn display_title(&self, cx: &App) -> String {
        let raw = self.title();
        self.store.read(cx).display_title(&self.source.id, self.url(), &raw).to_string()
    }

    pub(super) fn visible_is_oldest_first(&self) -> bool {
        if self.visible.len() < 2 {
            return false;
        }
        let first = crate::chapter_num::chapter_number(&self.visible[0]);
        let last = crate::chapter_num::chapter_number(&self.visible[self.visible.len() - 1]);
        if let (Some(a), Some(b)) = (first, last)
            && (a - b).abs() > 1e-4
        {
            return a < b;
        }
        let da = self.visible[0]["dateUpload"].as_i64().unwrap_or(0);
        let db = self.visible[self.visible.len() - 1]["dateUpload"].as_i64().unwrap_or(0);
        da > 0 && db > 0 && da < db
    }

    pub(super) fn state_key_of(&self, i: usize) -> String {
        let ch = &self.visible[i];
        let url = ch["url"].as_str().unwrap_or_default();
        if let Some(ref set) = self.colliding_urls {
            if set.contains(url) {
                let sid = crate::store::effective_chapter_source(&self.source.id, ch);
                return format!("{sid}\u{1}{url}");
            }
            return url.to_owned();
        }
        url.to_owned()
    }

    pub(super) fn visible_index_for_key(&self, key: &str) -> Option<usize> {
        self.visible.iter().enumerate().find_map(|(i, _)| (self.state_key_of(i) == key).then_some(i))
    }

    pub(super) fn share_link(&mut self, cx: &mut Context<Self>) {
        let (source, manga) = (self.source.clone(), self.manga.clone());
        let fallback_url = {
            let base = source.base_url.trim_end_matches('/');
            let rel = manga["url"].as_str().unwrap_or_default();
            if rel.starts_with("http") {
                rel.to_owned()
            } else if !base.is_empty() && !rel.is_empty() {
                format!("{base}/{}", rel.trim_start_matches('/'))
            } else {
                String::new()
            }
        };
        if source.installed && !self.local && source.id != crate::local::SOURCE_ID {
            cx.spawn(async move |this, cx| {
                let link = source
                    .call(cx, "mangaUrl", json!({ "manga": manga }))
                    .await
                    .ok()
                    .and_then(|v| v.as_str().filter(|u| u.starts_with("http")).map(str::to_owned))
                    .unwrap_or(fallback_url);
                let _ = this.update(cx, |this, cx| {
                    if link.is_empty() {
                        this.status = "No shareable link for this series".into();
                        this.failed = false;
                        return cx.notify();
                    }
                    cx.write_clipboard(gpui::ClipboardKind::Standard, gpui::ClipboardItem::new_string(link));
                    this.copied_share = true;
                    this.copied_share_gen = this.copied_share_gen.wrapping_add(1);
                    let seq = this.copied_share_gen;
                    cx.notify();
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
                        let _ = this.update(cx, |this, cx| {
                            if this.copied_share_gen == seq && this.copied_share {
                                this.copied_share = false;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                });
            })
            .detach();
        } else if fallback_url.is_empty() {
            self.status = "No shareable link for this series".into();
            self.failed = false;
            cx.notify();
        } else {
            cx.write_clipboard(gpui::ClipboardKind::Standard, gpui::ClipboardItem::new_string(fallback_url));
            self.copied_share = true;
            self.copied_share_gen = self.copied_share_gen.wrapping_add(1);
            let seq = self.copied_share_gen;
            cx.notify();
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
                let _ = this.update(cx, |this, cx| {
                    if this.copied_share_gen == seq && this.copied_share {
                        this.copied_share = false;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    pub(super) fn toggle_recs(&mut self, cx: &mut Context<Self>) {
        self.recs_open = !self.recs_open;
        if self.recs_open && self.recs.is_none() && !self.recs_loading {
            let (incognito, hidden) = {
                let store = self.store.read(cx);
                let url = self.manga["url"].as_str().unwrap_or_default();
                let hidden = match store.get(&self.source.id, url) {
                    Some(s) => {
                        store.hides_series(crate::store::Area::Library, s)
                            || s.categories.iter().any(|c| store.prefs().hidden_categories.contains(c))
                    }
                    None => store.hides(crate::store::Area::Library, &self.source.id),
                };
                (store.prefs().incognito, hidden)
            };
            if let Err(msg) = crate::recs::check_privacy(incognito, hidden) {
                self.recs = Some(Err(msg));
                return cx.notify();
            }
            self.recs_loading = true;
            let title = self.display_title(cx);
            cx.spawn(async move |this, cx| {
                let res = cx.background_executor().spawn(async move { crate::recs::fetch_checked(&title, incognito, hidden) }).await;
                let _ = this.update(cx, |this, cx| {
                    this.recs_loading = false;
                    this.recs = Some(res);
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// `None` clears both include and exclude filters; `Some(name)` cycles Off → Include (+) → Exclude (−) → Off.
    pub(super) fn toggle_scanlator(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        match name {
            None => {
                self.hidden.clear();
                self.scan_include.clear();
            }
            Some(name) => {
                let inc = self.scan_include.contains(&name);
                let exc = self.hidden.contains(&name);
                if !inc && !exc {
                    self.scan_include.insert(name);
                } else if inc {
                    self.scan_include.remove(&name);
                    self.hidden.push(name);
                } else {
                    self.hidden.retain(|h| *h != name);
                }
            }
        }
        self.chosen = true;
        if !self.local {
            let skey = crate::store::LibraryOptions::series_key(&self.source.id, self.url());
            let mut inc_sorted: Vec<String> = self.scan_include.iter().cloned().collect();
            inc_sorted.sort();
            self.store.update(cx, |s, cx| {
                s.edit_prefs(cx, |p| {
                    if inc_sorted.is_empty() {
                        p.library_options.series_scan_include.remove(&skey);
                    } else {
                        p.library_options.series_scan_include.insert(skey, inc_sorted);
                    }
                });
            });
        }
        self.save_if_known(cx);
        self.changed(cx);
    }

    pub(super) fn title(&self) -> String {
        self.manga["title"].as_str().unwrap_or_default().to_string()
    }

    /// Opens the series' page on the source's site in the default browser. The extension builds the link.
    pub(super) fn open_in_browser(&mut self, cx: &mut Context<Self>) {
        let (source, manga) = (self.source.clone(), self.manga.clone());
        cx.spawn(async move |this, cx| {
            let result = source.call(cx, "mangaUrl", json!({ "manga": manga })).await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(v) if v.as_str().is_some_and(|u| u.starts_with("http")) => cx.open_url(v.as_str().unwrap_or_default()),
                Ok(_) => {
                    this.status = "The source didn't give a link for this series".into();
                    cx.notify();
                }
                Err(e) => {
                    this.status = e.into();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn dl_key(&self, ch: &Value) -> (String, String) {
        let sid = crate::store::effective_chapter_source(&self.source.id, ch).to_owned();
        (sid, crate::downloads::chapter_name(ch))
    }

    pub(super) fn is_ch_downloaded(&self, ch: &Value) -> bool {
        let key = self.dl_key(ch);
        if self.downloaded.contains(&key) {
            return true;
        }
        let low = (key.0, key.1.to_lowercase());
        self.downloaded.iter().any(|(s, n)| s == &low.0 && n.to_lowercase() == low.1)
    }

    pub(super) fn scan_downloaded(&self, cx: &App) -> std::collections::HashSet<(String, String)> {
        scan_downloaded_chapters(&self.source, self.registry.read(cx), &self.title(), &self.chapters)
    }

    pub(super) fn sync_chapters_from_store(&mut self, cx: &App) {
        if self.local {
            return;
        }
        if let Some(s) = self.store.read(cx).get(&self.source.id, self.url()) {
            self.chapters = s.chapters.clone();
            self.groups = scanlator_counts(&self.chapters);
            self.downloaded = self.scan_downloaded(cx);
        }
    }

    pub(super) fn refresh_downloaded(&mut self, cx: &mut Context<Self>) {
        self.downloaded = self.scan_downloaded(cx);
        self.downloads_gen_seen = self.store.read(cx).downloads_gen();
        self.changed(cx);
    }

    pub(super) fn on_downloads(&mut self, downloads: Entity<crate::downloads::Downloads>, cx: &mut Context<Self>) {
        let title = self.title();
        let store_dl_gen = self.store.read(cx).downloads_gen();
        let source_ids: std::collections::HashSet<String> = std::iter::once(self.source.id.clone())
            .chain(self.chapters.iter().map(|c| crate::store::effective_chapter_source(&self.source.id, c).to_owned()))
            .collect();
        let (completed_gen, last_completed, touches) = {
            let dl = downloads.read(cx);
            let touches = source_ids.iter().any(|sid| dl.touches_series(sid, &title));
            (dl.completed_gen, dl.last_completed.clone(), touches)
        };
        let mut notify = false;
        if store_dl_gen != self.downloads_gen_seen {
            self.downloads_gen_seen = store_dl_gen;
            self.downloaded = self.scan_downloaded(cx);
            if self.local {
                self.data_gen += 1;
            }
            notify = true;
        }
        if completed_gen != self.dl_completed_gen {
            self.dl_completed_gen = completed_gen;
            if let Some((sid, t, ch_name)) = last_completed
                && t == title
                && source_ids.contains(&sid)
            {
                self.downloaded.insert((sid, ch_name));
                if self.local {
                    self.data_gen += 1;
                }
                notify = true;
            }
        }
        if touches || self.had_active_downloads {
            self.had_active_downloads = touches;
            notify = true;
        }
        if notify {
            cx.notify();
        }
    }

    /// Something the chapter rows are built from changed.
    pub(super) fn compute_series_sig(&self, cx: &App) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        let store = self.store.read(cx);
        let url = self.url();
        if let Some(s) = store.get(&self.source.id, url) {
            Arc::as_ptr(&s.chapters).hash(&mut h);
            s.chapters.len().hash(&mut h);
            s.marks.hash(&mut h);
            s.bookmarks.hash(&mut h);
            s.chapter_progress.hash(&mut h);
            s.categories.hash(&mut h);
            for t in &s.tracks {
                (t.tracker, t.media_id, t.last_read.to_bits(), t.status).hash(&mut h);
            }
            s.hidden_scanlators.hash(&mut h);
            s.scanlators_chosen.hash(&mut h);
            s.auto_download.hash(&mut h);
            s.independent_chapters.hash(&mut h);
            s.progress.as_ref().map(|p| (&p.chapter_url, p.page, p.at)).hash(&mut h);
        }
        store.overrides_gen().hash(&mut h);
        store.downloads_gen().hash(&mut h);
        if let Some(ov) = store.override_for(&self.source.id, url) {
            (&ov.title, &ov.author, &ov.artist, &ov.description, &ov.genre, ov.status, &ov.cover_path, &ov.notes).hash(&mut h);
        }
        let p = store.prefs();
        let skey = crate::store::LibraryOptions::series_key(&self.source.id, url);
        p.chapters_oldest_first.hash(&mut h);
        p.library_options.chapter_sort.hash(&mut h);
        p.library_options.series_chapter_sorts.get(&skey).hash(&mut h);
        p.library_options.series_scan_include.get(&skey).hash(&mut h);
        p.chapter_numbers.hash(&mut h);
        p.use_relative_timestamps().hash(&mut h);
        p.date_format.hash(&mut h);
        p.scanlator_display.hash(&mut h);
        p.adaptive_accent.hash(&mut h);
        p.hide_cover_hero.hash(&mut h);
        p.preserve_position_on_read.hash(&mut h);
        h.finish()
    }

    pub(super) fn changed(&mut self, cx: &mut Context<Self>) {
        self.data_gen += 1;
        cx.notify();
    }

    pub(super) fn job(&self, i: usize, cx: &App) -> crate::downloads::Job {
        let ch = self.visible[i].clone();
        let src = self.registry.read(cx).source_for_chapter(&self.source, &ch);
        crate::downloads::Job { source: src, title: self.title(), manga: self.manga.clone(), chapter: ch }
    }

    pub(super) fn is_downloaded(&self, i: usize) -> bool {
        self.is_ch_downloaded(&self.visible[i])
    }

    pub(super) fn download(&mut self, rows: Vec<usize>, cx: &mut Context<Self>) {
        let jobs: Vec<_> = rows
            .into_iter()
            .map(|i| self.job(i, cx))
            .filter(|j| j.source.installed)
            .collect();
        if !jobs.is_empty() {
            crate::downloads::get(cx).update(cx, |d, cx| d.enqueue(jobs, cx));
        }
        self.row_menu = None;
        cx.notify();
    }

    pub(super) fn submit_download_range(&mut self, cx: &mut Context<Self>) {
        let expr = self.dl_range_expr.read(cx).text.clone();
        let ranges = match parse_chapter_ranges(&expr) {
            Ok(r) if !r.is_empty() => r,
            Ok(_) => {
                self.dl_range_err = "Enter a range like 1-10, 15, 20-.".into();
                return cx.notify();
            }
            Err(e) => {
                self.dl_range_err = e;
                return cx.notify();
            }
        };
        let states = &crate::downloads::get(cx).read(cx).states;
        let len = self.visible.len();
        let mut rows: Vec<usize> = (0..len)
            .filter(|&i| {
                let ch = &self.visible[i];
                let sid = crate::store::effective_chapter_source(&self.source.id, ch);
                let url = ch["url"].as_str().unwrap_or_default();
                if dl_has(states, sid, url) || self.is_downloaded(i) {
                    return false;
                }
                let num = crate::chapter_num::chapter_number(&self.visible[i]).unwrap_or((len - i) as f64);
                ranges.iter().any(|&(lo, hi)| num >= lo && num <= hi)
            })
            .collect();
        if !self.visible_is_oldest_first() {
            rows.reverse();
        }
        self.dl_range_err.clear();
        self.dl_menu = false;
        if !rows.is_empty() {
            self.download(rows, cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn mark_with_undo(&mut self, urls: &[String], read: bool, label: String, cx: &mut Context<Self>) {
        if urls.is_empty() {
            return;
        }
        let snapshot = self
            .store
            .read(cx)
            .get(&self.source.id, self.url())
            .map(|s| (s.marks.clone(), s.chapter_progress.clone(), s.progress.clone()))
            .unwrap_or_default();
        self.mark(urls, read, cx);
        self.ch_undo_seq = self.ch_undo_seq.wrapping_add(1);
        let seq = self.ch_undo_seq;
        self.ch_undo = Some(ChapterUndo {
            label,
            marks: snapshot.0,
            chapter_progress: snapshot.1,
            progress: snapshot.2,
            seq,
        });
        self.ch_undo_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(crate::store::UNDO_FOR).await;
            let _ = this.update(cx, |this, cx| {
                if this.ch_undo.as_ref().is_some_and(|u| u.seq == seq) {
                    this.ch_undo = None;
                    this.ch_undo_task = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    pub(super) fn undo_chapter_mark(&mut self, cx: &mut Context<Self>) {
        let Some(snap) = self.ch_undo.take() else { return };
        self.ch_undo_task = None;
        self.edit(cx, |s| {
            s.marks = snap.marks;
            s.chapter_progress = snap.chapter_progress;
            s.progress = snap.progress;
        });
        self.changed(cx);
    }

    pub(super) fn mark(&mut self, urls: &[String], read: bool, cx: &mut Context<Self>) {
        let (duplicates, del_manual) = {
            let p = self.store.read(cx).prefs();
            (p.mark_duplicates_read, p.auto_delete_on_manual_mark)
        };
        // Store::update owns track_on_mark_read pushing via track::advance + Store::push_track (token refresh + error surfacing).
        self.edit(cx, |s| s.mark_chapters(urls, read, duplicates));
        if read && del_manual {
            let src_id = self.source.id.clone();
            let manga_url = self.url().to_string();
            let title = self.title();
            let colliding = crate::store::colliding_chapter_urls(&src_id, &self.chapters);
            let jobs: Vec<_> = self
                .visible
                .iter()
                .filter(|c| {
                    let k = crate::store::chapter_state_key_with(&src_id, c, colliding.as_ref());
                    urls.iter().any(|u| u == k.as_ref())
                })
                .filter(|c| {
                    self.store.read(cx).auto_delete_allowed(&src_id, &manga_url, c, true)
                })
                .map(|c| (self.registry.read(cx).source_for_chapter(&self.source, c), c.clone()))
                .collect();
            if !jobs.is_empty() {
                let store = self.store.clone();
                cx.spawn(async move |_, cx| {
                    cx.background_executor().spawn(async move {
                        for (src, ch) in jobs {
                            crate::downloads::delete(&src, &title, &ch);
                        }
                    }).await;
                    store.update(cx, |s, cx| {
                        s.bump_downloads_gen();
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    /// Changes the saved record, creating it if needed.
    pub(super) fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut crate::store::Series)) {
        self.save(cx, f);
        self.row_menu = None;
        crate::sync::run(self.store.clone(), cx);
        cx.notify();
    }

    pub(super) fn close_tracking(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self.tracking.take() {
            view.update(cx, |t, cx| t.commit_all_inputs(cx));
        }
        self.tracking_sub = None;
        let (src, url) = (self.source.id.clone(), self.url().to_string());
        self.store.update(cx, |s, cx| {
            s.sync_tracks_from_remote(&src, &url, cx);
            let synced = s.sync_tracks_to_local(&src, &url, cx);
            if synced > 0 {
                cx.notify();
            }
        });
        self.changed(cx);
    }

    pub(super) fn open_tracking(&mut self, cx: &mut Context<Self>) {
        let key = (self.source.id.clone(), self.url().to_string());
        let (store, cache, title) = (self.store.clone(), self.cache.clone(), self.display_title(cx));
        let view = cx.new(|cx| crate::tracking::Tracking::new(store, cache, key, title, cx));
        self.tracking_sub = Some(cx.subscribe(&view, |this, _, ev: &crate::tracking::TrackingEvent, cx| match ev {
            crate::tracking::TrackingEvent::Close => this.close_tracking(cx),
            crate::tracking::TrackingEvent::OpenSettings => {
                this.close_tracking(cx);
                cx.emit(MangaEvent::OpenTrackingSettings);
            }
        }));
        self.tracking = Some(view);
        cx.notify();
    }

    pub fn close_overlay(&mut self, cx: &mut Context<Self>) -> bool {
        if self.zoom.is_some() {
            self.close_cover(cx);
            return true;
        }
        if self.edit_open {
            self.edit_open = false;
            self.ov_pending_cover = None;
            self.confirm_action = None;
            self.confirm_task = None;
            cx.notify();
            return true;
        }
        if self.merge_open {
            self.merge_open = false;
            self.merge_confirm = None;
            self.merge_confirm_task = None;
            cx.notify();
            return true;
        }
        if self.recs_open {
            self.recs_open = false;
            cx.notify();
            return true;
        }
        if self.cat_menu {
            self.cat_menu = false;
            self.cat_prev = None;
            cx.notify();
            return true;
        }
        if self.tracking.is_some() {
            self.close_tracking(cx);
            return true;
        }
        if self.hero_more_open {
            self.hero_more_open = false;
            cx.notify();
            return true;
        }
        if self.ch_opts_open {
            self.ch_opts_open = false;
            cx.notify();
            return true;
        }
        if self.ch_sort_menu {
            self.ch_sort_menu = false;
            cx.notify();
            return true;
        }
        if self.dl_menu {
            self.dl_menu = false;
            self.dl_range_err.clear();
            if self.confirm_action.as_deref() == Some("dl-delete-read") {
                self.confirm_action = None;
                self.confirm_task = None;
            }
            cx.notify();
            return true;
        }
        if self.menu {
            self.menu = false;
            cx.notify();
            return true;
        }
        if self.row_menu.take().is_some() {
            self.row_menu_scroll = None;
            self.row_menu_idx = None;
            self.row_menu_pending_focus = false;
            cx.notify();
            return true;
        }
        if self.select_mode {
            self.clear_chapter_selection(cx);
            return true;
        }
        false
    }

    pub(super) fn url_of(&self, i: usize) -> String {
        self.visible[i]["url"].as_str().unwrap_or_default().to_string()
    }

    pub(super) fn close_popovers(&mut self) {
        self.cat_menu = false;
        self.cat_prev = None;
        self.menu = false;
        self.dl_menu = false;
        self.dl_range_err.clear();
        if self.confirm_action.as_deref() == Some("dl-delete-read")
            || self.confirm_action.as_deref() == Some("ch-sort-apply-all")
        {
            self.confirm_action = None;
            self.confirm_task = None;
        }
        self.hero_more_open = false;
        self.ch_sort_menu = false;
        self.ch_opts_open = false;
        self.row_menu = None;
        self.row_menu_scroll = None;
        self.row_menu_idx = None;
        self.row_menu_pending_focus = false;
    }

    pub(super) fn open_cats(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popovers();
        self.cat_menu = true;
        self.cat_prev = window.focused(cx);
        self.cat_typed.update(cx, |t, cx| t.clear(cx));
        self.cat_scroll.set_offset(Point::default());
        window.focus(&self.cat_focus, cx);
        cx.notify();
    }

    pub(super) fn close_cats(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.cat_menu {
            return;
        }
        self.cat_menu = false;
        match self.cat_prev.take() {
            Some(prev) => window.focus(&prev, cx),
            None => window.blur(cx),
        }
        cx.notify();
    }

    pub(super) fn on_cat_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let erase = k.key == "backspace" && !(k.modifiers.platform || k.modifiers.control || k.modifiers.alt);
        if erase || self.cat_typed.read(cx).is_composing() {
            self.cat_typed.update(cx, |t, cx| t.on_key(ev, window, cx));
        } else if k.key == "escape" {
            self.close_cats(window, cx);
            cx.stop_propagation();
        }
    }

    /// Scrolls to the category being typed
    pub(super) fn on_cat_typed(&mut self, typed: Entity<TextInput>, cx: &mut Context<Self>) {
        let needle = typed.read(cx).text.to_lowercase();
        self.cat_forget = None;
        cx.notify();
        if needle.is_empty() {
            return;
        }
        if let Some(i) = self.store.read(cx).categories().iter().position(|c| c.name.to_lowercase().starts_with(&needle)) {
            self.cat_scroll.scroll_to_top_of_item(i);
        }
        self.cat_forget = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
            typed.update(cx, |t, cx| {
                if !t.is_composing() {
                    t.clear(cx);
                }
            });
        }));
    }
}
