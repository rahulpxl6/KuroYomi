//! Chapter navigation, preference persistence, progress tracking, bookmarks, and downloads.

use super::Reader;
use super::types::*;
use crate::images;
use crate::store::{Progress, ReaderPrefs, now_ms};
use gpui::{App, Context, ListOffset, Window, point, px};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::{Duration, Instant};

impl Reader {
    pub(super) fn persist_series_zoom(&self, zoom: Option<f32>, cx: &mut Context<Self>) {
        if self.store.read(cx).prefs().incognito {
            return;
        }
        let (source, manga, chapters) = (self.source.clone(), self.manga.clone(), self.chapters.clone());
        let url = manga["url"].as_str().unwrap_or_default();
        // Never turn a transient browse/non-library series into a permanent DB entry just from zooming.
        let in_library = self.store.read(cx).get(&source.id, url).is_some_and(|s| s.in_library);
        if !in_library {
            return;
        }
        self.store.update(cx, |store, cx| {
            store.update(&source.id, &source.name, &manga, cx, |s| {
                if s.chapters.is_empty() {
                    s.chapters = chapters;
                }
                if let Some(z) = zoom {
                    s.reader.get_or_insert_with(ReaderPrefs::default).zoom = Some(z);
                } else if let Some(r) = s.reader.as_mut() {
                    r.zoom = None;
                    if r.is_empty() {
                        s.reader = None;
                    }
                }
            });
        });
    }

    pub(super) fn schedule_persist_series_zoom(&mut self, zoom: Option<f32>, cx: &mut Context<Self>) {
        self.zoom_save_gen += 1;
        let zgen = self.zoom_save_gen;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(300)).await;
            let _ = this.update(cx, |this, cx| {
                if this.zoom_save_gen == zgen {
                    this.persist_series_zoom(zoom, cx);
                }
            });
        })
        .detach();
    }


    pub(super) fn save_layout_pref(&self, cx: &mut Context<Self>, global: impl FnOnce(&mut crate::store::Prefs), local: impl FnOnce(&mut ReaderPrefs)) {
        if self.store.read(cx).prefs().incognito {
            return;
        }
        if self.per_series {
            let url = self.manga["url"].as_str().unwrap_or_default();
            if self.store.read(cx).get(&self.source.id, url).is_none_or(|s| !s.in_library) {
                return;
            }
            let (source, manga, chapters) = (self.source.clone(), self.manga.clone(), self.chapters.clone());
            self.store.update(cx, |store, cx| {
                store.update(&source.id, &source.name, &manga, cx, |s| {
                    if s.chapters.is_empty() {
                        s.chapters = chapters;
                    }
                    let rp = s.reader.get_or_insert_with(ReaderPrefs::default);
                    local(rp);
                });
            });
        } else {
            self.store.update(cx, |s, cx| s.edit_prefs(cx, global));
        }
    }

    pub(super) fn reload_global_layout_prefs(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let p = self.store.read(cx).prefs().clone();
        self.rtl = p.right_to_left;
        self.double_page = p.double_page;
        self.page_layout = p.reader_page_layout;
        self.rotate_wide = p.reader_rotate_wide;
        self.shift_pages = p.shift_pages;
        self.page_gap = p.page_gap;
        self.bg_mode = p.reader_bg;
        self.scale_mode = p.reader_scale;
        self.column_w = p.reader_column_w;
        self.crop_borders = p.reader_crop_borders;
        self.split_wide = p.reader_split_wide;
        self.side_padding = p.reader_side_padding;
        self.warm_strength = p.reader_warm_strength;
        self.auto_bg_page = usize::MAX;
        self.split_step = false;
        self.panel_boxes.clear();
        self.panel_idx = 0;
        let next_mode = if p.vertical_reader { Mode::Vertical } else { Mode::Paged };
        if self.mode != next_mode {
            self.mode = next_mode;
            self.sizes.clear();
            self.pan = point(0., 0.);
            if self.mode == Mode::Vertical {
                self.strip.reset(strip_len(&self.segments));
            }
        }
        self.trigger_refit(window, cx);
    }

    pub(super) fn toggle_per_series(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on = !self.per_series;
        self.per_series = on;
        if self.store.read(cx).prefs().incognito {
            self.notice = Some(
                if on {
                    "Per-series layout applies to this session in Incognito."
                } else {
                    "Switched back to global layout for this session."
                }
                .into(),
            );
            if !on {
                self.reload_global_layout_prefs(Some(window), cx);
            }
            self.show_chrome(Duration::from_secs(2), cx);
            cx.notify();
            return;
        }
        let series_url = self.manga["url"].as_str().unwrap_or_default();
        let in_library = self.store.read(cx).get(&self.source.id, series_url).is_some_and(|s| s.in_library);
        if on && !in_library {
            self.notice = Some("Per-series layout applies to this session (add to Library to save).".into());
            self.show_chrome(Duration::from_secs(3), cx);
            cx.notify();
            return;
        }
        let (source, manga, chapters) = (self.source.clone(), self.manga.clone(), self.chapters.clone());
        let zoom = self.own_zoom;
        let snapshot = if on {
            Some(ReaderPrefs {
                mode: match (self.mode, self.rtl) {
                    (Mode::Vertical, _) => "vertical".into(),
                    (Mode::Paged, true) => "rtl".into(),
                    (Mode::Paged, false) => "ltr".into(),
                },
                double_page: Some(self.double_page),
                shift_pages: Some(self.shift_pages),
                page_gap: Some(self.page_gap),
                bg: self.bg_mode.clone(),
                scale: self.scale_mode.clone(),
                column_w: Some(self.column_w),
                crop_borders: Some(self.crop_borders),
                split_wide: Some(self.split_wide),
                side_padding: Some(self.side_padding),
                warm_strength: Some(self.warm_strength),
                page_layout: self.page_layout.clone(),
                rotate_wide: Some(self.rotate_wide),
                zoom,
            })
        } else {
            zoom.map(|z| ReaderPrefs { zoom: Some(z), ..ReaderPrefs::default() })
        };
        if in_library {
            self.store.update(cx, |store, cx| {
                store.update(&source.id, &source.name, &manga, cx, |s| {
                    if s.chapters.is_empty() {
                        s.chapters = chapters;
                    }
                    s.reader = snapshot;
                });
            });
        }
        if !on {
            self.reload_global_layout_prefs(Some(window), cx);
        }
        cx.notify();
    }

    pub(super) fn set_bg_mode(&mut self, bg: &str, cx: &mut Context<Self>) {
        self.bg_mode = bg.to_string();
        self.auto_bg_page = usize::MAX;
        let (p_val, r_val) = (self.bg_mode.clone(), self.bg_mode.clone());
        self.save_layout_pref(cx, move |p| p.reader_bg = p_val, move |r| r.bg = r_val);
        cx.notify();
    }

    pub(super) fn set_scale_mode(&mut self, scale: &str, cx: &mut Context<Self>) {
        self.scale_mode = scale.to_string();
        let (p_val, r_val) = (self.scale_mode.clone(), self.scale_mode.clone());
        self.save_layout_pref(cx, move |p| p.reader_scale = p_val, move |r| r.scale = r_val);
        cx.notify();
    }

    pub(super) fn set_column_w(&mut self, w: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.column_w = w;
        self.save_layout_pref(cx, |p| p.reader_column_w = w, |r| r.column_w = Some(w));
        if self.mode == Mode::Vertical {
            self.release_all(Some(window), cx);
            self.inflight.clear();
            self.bump_generation();
            self.strip.remeasure();
            self.sync(Some(window), cx);
        }
        cx.notify();
    }

    pub(super) fn set_tint(&mut self, tint: &str, window: &mut Window, cx: &mut Context<Self>) {
        let old = self.store.read(cx).prefs().reader_tint.clone();
        if !self.store.read(cx).prefs().incognito {
            let val = tint.to_string();
            self.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_tint = val));
        } else {
            self.notice = Some("Color filter changes aren't saved in Incognito.".into());
            self.show_chrome(Duration::from_secs(2), cx);
        }
        if images::Filter::from_pref(&old) != images::Filter::from_pref(tint) && !self.pages.is_empty() {
            self.release_all(Some(window), cx);
            self.inflight.clear();
            self.bump_generation();
            self.sync(Some(window), cx);
        }
        cx.notify();
    }

    pub(crate) fn pause_auto_scroll(&mut self) {
        self.auto_scrolling = false;
        self.auto_scroll_acc = 0.;
    }

    pub(super) fn toggle_auto_scroll(&mut self, cx: &mut Context<Self>) {
        if self.mode != Mode::Vertical {
            return;
        }
        self.auto_scrolling = !self.auto_scrolling;
        self.auto_scroll_at = Instant::now();
        self.auto_scroll_acc = 0.;
        cx.notify();
    }

    pub(super) fn toggle_bookmark_chapter(&mut self, cx: &mut Context<Self>) {
        if self.store.read(cx).prefs().incognito {
            self.notice = Some("Bookmarks aren't saved in Incognito mode.".into());
            self.show_chrome(Duration::from_secs(2), cx);
            return;
        }
        let Some(ch) = self.chapters.get(self.chapter).cloned() else { return };
        if ch["url"].as_str().is_none_or(str::is_empty) {
            return;
        }
        let (source, manga, chapters) = (self.source.clone(), self.manga.clone(), self.chapters.clone());
        let added = self.store.update(cx, |store, cx| {
            store.update(&source.id, &source.name, &manga, cx, |s| {
                if s.chapters.is_empty() {
                    s.chapters = chapters;
                }
                let k = s.chapter_key(&ch).into_owned();
                s.toggle_bookmark(&k);
                s.bookmarks.contains(&k)
            })
        });
        self.notice = Some(if added { "Bookmarked chapter" } else { "Bookmark removed" }.into());
        self.show_chrome(Duration::from_secs(2), cx);
    }

    pub(super) fn current_bookmarked(&self, cx: &App) -> bool {
        let Some(ch) = self.chapters.get(self.chapter) else { return false };
        self.store
            .read(cx)
            .get(&self.source.id, self.manga["url"].as_str().unwrap_or_default())
            .is_some_and(|s| s.is_chapter_bookmarked(ch))
    }

    pub fn flush_session(&mut self, cx: &mut Context<Self>) {
        let secs = self.session_start.elapsed().as_secs();
        self.session_start = Instant::now();
        let pages = std::mem::take(&mut self.session_pages);
        let chs = std::mem::take(&mut self.session_chapters);
        let (src, url) = (self.source.id.clone(), self.manga["url"].as_str().unwrap_or_default().to_string());
        self.store.update(cx, |store, cx| {
            store.flush_read_event();
            store.record_session(&src, &url, secs, pages, chs);
            if secs > 0 || pages > 0 || chs > 0 {
                cx.notify();
            }
        });
    }

    pub(super) fn set_crop_borders(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.crop_borders = on;
        self.sizes.clear();
        self.panel_boxes.clear();
        self.panel_idx = 0;
        self.ocr_selecting = false;
        self.ocr_drag = None;
        self.ocr_crop = None;
        self.save_layout_pref(cx, |p| p.reader_crop_borders = on, |r| r.crop_borders = Some(on));
        if !self.pages.is_empty() {
            self.release_all(Some(window), cx);
            self.inflight.clear();
            self.bump_generation();
            if self.mode == Mode::Vertical {
                self.strip.remeasure();
            }
            self.sync(Some(window), cx);
        }
        cx.notify();
    }

    pub(super) fn set_split_wide(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.split_wide = on;
        self.split_step = false;
        self.panel_boxes.clear();
        self.panel_idx = 0;
        self.ocr_selecting = false;
        self.ocr_drag = None;
        self.ocr_crop = None;
        self.save_layout_pref(cx, |p| p.reader_split_wide = on, |r| r.split_wide = Some(on));
        if !self.pages.is_empty() {
            self.release_all(Some(window), cx);
            self.inflight.clear();
            self.bump_generation();
            if self.mode == Mode::Vertical {
                self.strip.remeasure();
            }
            self.sync(Some(window), cx);
        }
        cx.notify();
    }

    pub(super) fn set_rotate_wide(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.rotate_wide = on;
        self.panel_boxes.clear();
        self.panel_idx = 0;
        self.ocr_selecting = false;
        self.ocr_drag = None;
        self.ocr_crop = None;
        self.save_layout_pref(cx, |p| p.reader_rotate_wide = on, |r| r.rotate_wide = Some(on));
        if !self.pages.is_empty() {
            self.release_all(Some(window), cx);
            self.inflight.clear();
            self.bump_generation();
            if self.mode == Mode::Vertical {
                self.strip.remeasure();
            }
            self.sync(Some(window), cx);
        }
        cx.notify();
    }

    pub(super) fn set_page_layout(&mut self, layout: &str, window: &mut Window, cx: &mut Context<Self>) {
        match layout {
            "auto" => {
                self.page_layout = "auto".into();
                self.save_layout_pref(cx, |p| p.reader_page_layout = "auto".into(), |r| r.page_layout = "auto".into());
            }
            "double" => {
                self.page_layout = String::new();
                self.double_page = true;
                self.save_layout_pref(
                    cx,
                    |p| {
                        p.reader_page_layout.clear();
                        p.double_page = true;
                    },
                    |r| {
                        r.page_layout = "double".into();
                        r.double_page = Some(true);
                    },
                );
            }
            _ => {
                self.page_layout = String::new();
                self.double_page = false;
                self.save_layout_pref(
                    cx,
                    |p| {
                        p.reader_page_layout.clear();
                        p.double_page = false;
                    },
                    |r| {
                        r.page_layout = "single".into();
                        r.double_page = Some(false);
                    },
                );
            }
        }
        self.split_step = false;
        self.ocr_selecting = false;
        self.ocr_drag = None;
        self.ocr_crop = None;
        self.panel_boxes.clear();
        self.panel_idx = 0;
        self.trigger_refit(Some(window), cx);
    }

    pub(super) fn set_side_padding(&mut self, pad: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.side_padding = pad;
        self.save_layout_pref(cx, |p| p.reader_side_padding = pad, |r| r.side_padding = Some(pad));
        if self.mode == Mode::Vertical {
            self.release_all(Some(window), cx);
            self.inflight.clear();
            self.bump_generation();
            self.strip.remeasure();
            self.sync(Some(window), cx);
        }
        cx.notify();
    }

    pub(super) fn set_warm_strength(&mut self, val: u32, cx: &mut Context<Self>) {
        self.warm_strength = val;
        self.save_layout_pref(cx, |p| p.reader_warm_strength = val, |r| r.warm_strength = Some(val));
        cx.notify();
    }

    /// `usize::MAX` opens the chapter at its last page.
    pub(super) fn open_chapter(&mut self, index: usize, start: usize, cx: &mut Context<Self>) {
        if self.store.read(cx).prefs().incognito {
            crate::discord::clear();
        }
        if self.chapter != index {
            self.flush_session(cx);
        }
        self.notice = None;
        self.reset_ocr(cx);
        // Only preserve pending password verification when reopening the exact chapter just submitted.
        if self.pw_pending_save.as_ref().is_none_or(|(ch, _, _)| *ch != index) {
            self.pw_archive = None;
            self.pw_pending_save = None;
            self.pw_for_next = false;
            self.pw_error.clear();
        }
        self.release_all(None, cx);
        self.release_previews(None, cx);
        self.chapter = index;
        self.duplicates = skipped_releases(&self.chapters, index, self.store.read(cx).prefs().reader_skip_duplicates);
        if self.source.id != crate::local::SOURCE_ID {
            let (dl_source, dl_title) = (self.source.clone(), self.manga["title"].as_str().unwrap_or_default().to_string());
            cx.spawn(async move |this, cx| {
                let (dl, budget) = cx
                    .background_executor()
                    .spawn(async move {
                        (
                            crate::downloads::downloaded(&dl_source, &dl_title),
                            crate::downloads::chapter_budget_for(&dl_source, &dl_title),
                        )
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.downloaded = dl;
                    this.dl_budget = budget;
                    cx.notify();
                });
            })
            .detach();
        }
        self.split_step = false;
        if !self.store.read(cx).prefs().reader_keep_zoom {
            let next_zoom = self.own_zoom.unwrap_or(1.);
            self.zoom = next_zoom;
            self.decoded_zoom = next_zoom.max(1.);
        }
        self.auto_bg_page = usize::MAX;
        self.warmed.clear();
        self.warming.clear();
        self.pages.clear();
        self.page = 0;
        self.segments.clear();
        self.marked_urls.clear();
        self.strip_gen += 1;
        self.next_loading = false;
        self.next_failed = None;
        self.next_empty = false;
        self.raw_sizes.clear();
        self.sizes.clear();
        self.track = Track::default();
        self.scrub_at = 0.;
        self.panel_idx = 0;
        self.panel_boxes.clear();
        self.reading_up = false;
        self.stale.clear();
        self.inflight.clear();
        self.loading.clear();
        self.release_filmstrip_thumbs(None, cx);
        self.bump_generation();
        self.glide = 0.;
        self.strip.reset(0);
        self.status = "Loading chapter…".into();
        self.chapter_loading = true;
        self.chapter_error = false;
        cx.notify();
        let generation = self.generation;
        let source = self.source.clone();
        let Some(chapter) = self.chapters.get(index).cloned() else {
            self.status = "No chapters".into();
            self.chapter_loading = false;
            self.chapter_error = true;
            cx.notify();
            return;
        };
        let title = self.manga["title"].as_str().unwrap_or_default().to_string();
        let series_url = self.manga["url"].as_str().unwrap_or_default();
        let ch_key = {
            let store = self.store.read(cx);
            match store.get(&self.source.id, series_url) {
                Some(s) => s.chapter_key_for_list(&self.chapters, &chapter).into_owned(),
                None => {
                    let colliding = crate::store::colliding_chapter_urls(&self.source.id, &self.chapters);
                    crate::store::chapter_state_key_with(&self.source.id, &chapter, colliding.as_ref()).into_owned()
                }
            }
        };
        let start = start_page(
            self.store.read(cx).get(&self.source.id, series_url),
            &ch_key,
            start,
        );
        cx.spawn(async move |this, cx| {
            // Local source reads archives/folders directly; downloaded chapters read from disk.
            let (result, pw_arc): (Result<Value, String>, Option<PathBuf>) = if source.id == crate::local::SOURCE_ID {
                let path = PathBuf::from(chapter["url"].as_str().unwrap_or_default());
                let path_err = path.clone();
                let res = cx
                    .background_executor()
                    .spawn(async move {
                        crate::local::page_files_checked(&path).map(|list| {
                            Value::Array(
                                list.into_iter()
                                    .map(|entry| json!({ "local_archive": path.to_string_lossy().to_string(), "entry": entry }))
                                    .collect(),
                            )
                        })
                    })
                    .await;
                let arc = res.as_ref().err().and_then(|e| crate::downloads::is_password_error(e).then_some(path_err));
                (res, arc)
            } else {
                let local = {
                    let (src, chapter) = (source.for_chapter(&chapter), chapter.clone());
                    cx.background_executor()
                        .spawn(async move {
                            let res = crate::downloads::local_pages_checked(&src, &title, &chapter);
                            let arc = res.as_ref().err().and_then(|e| {
                                crate::downloads::is_password_error(e)
                                    .then(|| crate::downloads::chapter_archive_path(&src, &title, &chapter))
                                    .flatten()
                            });
                            (res, arc)
                        })
                        .await
                };
                match local {
                    (Ok(Some(files)), _) => (Ok(Value::Array(files.into_iter().map(|f| json!({ "local": f })).collect())), None),
                    (Err(e), arc) => (Err(e), arc),
                    (Ok(None), _) => (source.for_chapter(&chapter).call(cx, "pages", json!({ "chapter": chapter })).await, None),
                }
            };
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                if let Err(ref e) = result
                    && crate::downloads::is_password_error(e)
                    && let Some(arc) = pw_arc
                {
                    if e.contains("wrong password") {
                        this.forget_archive_password(&arc, cx);
                    }
                    this.pw_pending_save = None;
                    this.pw_for_next = false;
                    this.pw_target_chapter = index;
                    this.pw_target_page = start.min(this.pages.len().saturating_sub(1));
                    this.pw_needs_focus = true;
                    this.pw_archive = Some(arc);
                    this.pw_error = e.clone();
                } else if result.is_ok() {
                    this.commit_pending_archive_password(cx, index, pw_arc.as_deref());
                }
                match result {
                    Ok(v) => {
                        this.pages = v.as_array().cloned().unwrap_or_default();
                        this.segments = vec![Segment {
                            chapter: index,
                            start: 0,
                            len: this.pages.len(),
                        }];
                        if this.pages.is_empty() {
                            this.status = "This chapter has no pages".into();
                            this.chapter_loading = false;
                            this.chapter_error = false;
                        } else {
                            // Turning back into a chapter lands on the same pair as reading forward
                            this.page = if start == usize::MAX && this.mode == Mode::Paged && this.effective_double_page() {
                                last_lead(this.pages.len(), this.shift_pages)
                            } else {
                                start.min(this.pages.len() - 1)
                            };
                            this.strip.reset(strip_len(&this.segments));
                            if this.page > 0 {
                                this.strip.scroll_to(ListOffset { item_ix: this.strip_pos(this.page), offset_in_item: px(0.) });
                            }
                            this.status = "Loading page…".into();
                            this.chapter_loading = false;
                            this.chapter_error = false;
                            this.sync(None, cx);
                            this.download_ahead(cx);
                        }
                    }
                    Err(e) => {
                        this.chapter_loading = false;
                        this.chapter_error = true;
                        this.status = e.into();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn adjacent(&self, from: usize, newer: bool, cx: &App) -> Option<usize> {
        let store = self.store.read(cx);
        let prefs = store.prefs();
        let saved = if prefs.reader_skip_read || prefs.reader_skip_filtered {
            store.get(&self.source.id, self.manga["url"].as_str().unwrap_or_default())
        } else {
            None
        };
        let hidden_scanlators = saved
            .filter(|s| prefs.reader_skip_filtered && s.scanlators_chosen)
            .map(|s| s.hidden_scanlators.as_slice());
        let eligible = |&i: &usize| {
            let Some(ch) = self.chapters.get(i) else { return false };
            let skip_read = prefs.reader_skip_read && saved.is_some_and(|s| s.is_chapter_read(ch));
            let skip_filtered = hidden_scanlators.is_some_and(|hidden| {
                ch["scanlator"].as_str().is_some_and(|sc| !sc.is_empty() && hidden.iter().any(|h| h == sc))
            });
            !self.duplicates.get(i).copied().unwrap_or(false) && !skip_read && !skip_filtered
        };
        if newer {
            (0..from.min(self.chapters.len())).rev().find(eligible)
        } else {
            (from.saturating_add(1)..self.chapters.len()).find(eligible)
        }
    }

    pub(super) fn download_ahead(&mut self, cx: &mut Context<Self>) {
        let prefs = self.store.read(cx).prefs();
        if prefs.incognito || prefs.download_ahead == 0 || !self.source.installed || self.source.id == crate::local::SOURCE_ID {
            return;
        }
        let mut jobs = Vec::new();
        let mut from = self.chapter;
        for _ in 0..prefs.download_ahead.min(5) {
            let Some(i) = self.adjacent(from, true, cx) else { break };
            from = i;
            let Some(chapter) = self.chapters.get(i) else { break };
            if !self.queued_ahead.insert(i) || crate::downloads::contains_chapter(&self.downloaded, self.dl_budget, chapter) {
                continue;
            }
            jobs.push(crate::downloads::Job {
                source: self.source.for_chapter(chapter),
                title: self.manga["title"].as_str().unwrap_or_default().into(),
                manga: self.manga.clone(),
                chapter: chapter.clone(),
            });
        }
        if !jobs.is_empty() {
            crate::downloads::get(cx).update(cx, |d, cx| d.enqueue(jobs, cx));
        }
    }

    pub(super) fn prev_chapter(&mut self, cx: &mut Context<Self>) {
        if let Some(i) = self.adjacent(self.chapter, false, cx) {
            self.open_chapter(i, 0, cx);
        } else {
            self.notice = Some("You're on the first chapter".into());
            self.show_chrome(Duration::from_secs(2), cx);
        }
    }

    pub(super) fn forget_archive_password(&mut self, arc: &std::path::Path, cx: &mut Context<Self>) {
        crate::downloads::set_archive_password(arc, "");
        if self.store.read(cx).prefs().incognito {
            return;
        }
        let key = crate::downloads::archive_key(arc);
        if self.store.read(cx).prefs().cbz_archive_passwords.contains_key(&key) {
            self.store.update(cx, |s, cx| {
                s.edit_prefs(cx, |p| {
                    p.cbz_archive_passwords.remove(&key);
                });
            });
        }
    }

    pub(super) fn commit_pending_archive_password(&mut self, cx: &mut Context<Self>, ch_idx: usize, arc: Option<&std::path::Path>) {
        let matches = self.pw_pending_save.as_ref().is_some_and(|(pending_ch, pending_arc, _)| {
            *pending_ch == ch_idx
                && arc.is_none_or(|a| crate::downloads::archive_key(a) == crate::downloads::archive_key(pending_arc))
        });
        if matches
            && let Some((_, pending_arc, pw)) = self.pw_pending_save.take()
            && !pw.is_empty()
        {
            self.pw_for_next = false;
            if self.store.read(cx).prefs().incognito {
                return;
            }
            let key = crate::downloads::archive_key(&pending_arc);
            self.store.update(cx, |s, cx| {
                s.edit_prefs(cx, |p| {
                    p.cbz_archive_passwords.insert(key, pw);
                });
            });
        }
    }

    pub(super) fn submit_archive_password(&mut self, cx: &mut Context<Self>) {
        let Some(arc) = self.pw_archive.clone() else { return };
        let pw = self.pw_input.read(cx).text.clone();
        if pw.trim().is_empty() {
            self.pw_error = "Enter a password to unlock this archive.".into();
            self.pw_needs_focus = true;
            cx.notify();
            return;
        }
        self.pw_archive = None;
        let remember = self.pw_remember;
        let for_next = self.pw_for_next;
        let target_page = self.pw_target_page;
        let target_chapter = self.pw_target_chapter;
        self.pw_for_next = false;
        self.pw_error.clear();
        self.pw_input.update(cx, |t, cx| t.clear(cx));
        crate::downloads::set_archive_password(&arc, &pw);
        let save_ch = if for_next {
            self.segments
                .last()
                .and_then(|last| self.adjacent(last.chapter, true, cx))
                .unwrap_or(target_chapter)
        } else {
            target_chapter
        };
        // Only persist the password after decryption actually succeeds so typos are never saved (and never in Incognito).
        if remember && !self.store.read(cx).prefs().incognito {
            self.pw_pending_save = Some((save_ch, arc, pw));
        } else {
            self.pw_pending_save = None;
        }
        if for_next {
            self.next_failed = None;
            self.next_empty = false;
            self.append_next_chapter(cx);
        } else if self.pages.is_empty() || target_chapter != self.chapter {
            self.open_chapter(target_chapter, target_page, cx);
        } else {
            let p = target_page.min(self.pages.len() - 1);
            self.failed.clear();
            self.retried.clear();
            self.retry_page(p, cx);
        }
    }

    /// Opens this chapter's page on the source's site, for its comments. The extension builds the link.
    pub(super) fn open_in_browser(&mut self, cx: &mut Context<Self>) {
        // A removed extension can't build the link, and a downloaded-only chapter may have no url to build it from.
        let chapter = self.chapters.get(self.chapter).filter(|c| c["url"].as_str().is_some_and(|u| !u.is_empty())).cloned();
        let Some(chapter) = chapter.filter(|_| self.source.installed) else {
            self.notice = Some("No link for this chapter".into());
            self.show_chrome(Duration::from_secs(5), cx);
            cx.notify();
            return;
        };
        let source = self.source.for_chapter(&chapter);
        cx.spawn(async move |this, cx| {
            let result = source.call(cx, "chapterUrl", json!({ "chapter": chapter })).await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(v) if v.as_str().is_some_and(|u| u.starts_with("https://") || u.starts_with("http://")) => {
                        this.notice = None;
                        return cx.open_url(v.as_str().unwrap_or_default());
                    }
                    Ok(_) => this.notice = Some("No link for this chapter".into()),
                    Err(e) => this.notice = Some(format!("Couldn't open in browser: {e}").into()),
                }
                this.show_chrome(Duration::from_secs(5), cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn next_chapter(&mut self, cx: &mut Context<Self>) {
        if let Some(i) = self.adjacent(self.chapter, true, cx) {
            return self.open_chapter(i, 0, cx);
        }
        self.status = "You're on the latest chapter".into();
        self.notice = Some("You're on the latest chapter".into());
        self.show_chrome(Duration::from_secs(2), cx);
        cx.notify();
    }

    pub(super) fn append_next_chapter(&mut self, cx: &mut Context<Self>) {
        let Some(last) = self.segments.last().copied() else { return };
        if self.mode != Mode::Vertical || last.chapter == 0 || self.next_loading || self.next_failed.is_some() {
            return;
        }
        let Some(next_idx) = self.adjacent(last.chapter, true, cx) else { return };
        self.next_loading = true;
        cx.notify();
        let strip_gen = self.strip_gen;
        let source = self.source.clone();
        let Some(chapter) = self.chapters.get(next_idx).cloned() else {
            self.next_loading = false;
            return;
        };
        let title = self.manga["title"].as_str().unwrap_or_default().to_string();
        cx.spawn(async move |this, cx| {
            let (result, pw_arc): (Result<Value, String>, Option<PathBuf>) = if source.id == crate::local::SOURCE_ID {
                let path = PathBuf::from(chapter["url"].as_str().unwrap_or_default());
                let path_err = path.clone();
                let res = cx
                    .background_executor()
                    .spawn(async move {
                        crate::local::page_files_checked(&path).map(|list| {
                            Value::Array(
                                list.into_iter()
                                    .map(|entry| json!({ "local_archive": path.to_string_lossy().to_string(), "entry": entry }))
                                    .collect(),
                            )
                        })
                    })
                    .await;
                let arc = res.as_ref().err().and_then(|e| crate::downloads::is_password_error(e).then_some(path_err));
                (res, arc)
            } else {
                let local = {
                    let (src, chapter) = (source.for_chapter(&chapter), chapter.clone());
                    cx.background_executor()
                        .spawn(async move {
                            let res = crate::downloads::local_pages_checked(&src, &title, &chapter);
                            let arc = res.as_ref().err().and_then(|e| {
                                crate::downloads::is_password_error(e)
                                    .then(|| crate::downloads::chapter_archive_path(&src, &title, &chapter))
                                    .flatten()
                            });
                            (res, arc)
                        })
                        .await
                };
                match local {
                    (Ok(Some(files)), _) => (Ok(Value::Array(files.into_iter().map(|f| json!({ "local": f })).collect())), None),
                    (Err(e), arc) => (Err(e), arc),
                    (Ok(None), _) => (source.for_chapter(&chapter).call(cx, "pages", json!({ "chapter": chapter })).await, None),
                }
            };
            let _ = this.update(cx, |this, cx| {
                if this.strip_gen != strip_gen {
                    return;
                }
                this.next_loading = false;
                match result {
                    Ok(v) => {
                        this.commit_pending_archive_password(cx, next_idx, pw_arc.as_deref());
                        let new_pages = v.as_array().cloned().unwrap_or_default();
                        if new_pages.is_empty() {
                            this.next_failed = Some("This chapter has no pages".into());
                            this.next_empty = true;
                        } else {
                            this.next_empty = false;
                            let start = this.pages.len();
                            let added = new_pages.len();
                            let insert_at = start + this.segments.len().saturating_sub(1);
                            this.segments.push(Segment { chapter: next_idx, start, len: added });
                            this.pages.extend(new_pages);
                            this.strip.splice(insert_at..insert_at, added + 1);
                            this.load_next(cx);
                        }
                    }
                    Err(e) => {
                        if crate::downloads::is_password_error(&e)
                            && let Some(arc) = pw_arc
                        {
                            if e.contains("wrong password") {
                                this.forget_archive_password(&arc, cx);
                            }
                            this.pw_pending_save = None;
                            this.pw_for_next = true;
                            this.pw_target_chapter = next_idx;
                            this.pw_target_page = 0;
                            this.pw_needs_focus = true;
                            this.pw_archive = Some(arc);
                            this.pw_error = e.clone();
                        }
                        this.next_empty = false;
                        this.next_failed = Some(e.into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }


    /// Moves the pairing by one page, or moves it back.
    pub(super) fn toggle_shift(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on = !self.shift_pages;
        let paired = self.showing_pair(cx);
        self.shift_pages = on;
        self.save_layout_pref(cx, |p| p.shift_pages = on, |r| r.shift_pages = Some(on));
        // A wide spread is always alone and a loading page may be one, so both stay put
        if self.page_size(self.page, cx).is_some_and(|s| !is_wide(s)) {
            self.page = shifted_page(self.page, on, paired, self.pages.len());
        }
        self.sync(Some(window), cx);
        cx.notify();
    }

    pub(super) fn set_page_gap(&mut self, gap: u32, cx: &mut Context<Self>) {
        let cm_reset = self.mode == Mode::Paged
            && self.effective_double_page()
            && self.store.read(cx).prefs().reader_center_margin > 0;
        if self.page_gap == gap && !cm_reset {
            return;
        }
        self.page_gap = gap;
        self.save_layout_pref(
            cx,
            |p| {
                p.page_gap = gap;
                if cm_reset {
                    p.reader_center_margin = 0;
                }
            },
            |r| r.page_gap = Some(gap),
        );
        if cm_reset {
            self.notice = Some("Center margin cleared — using Page spacing.".into());
        }
        if self.mode == Mode::Vertical {
            self.strip.remeasure();
        }
        self.chrome = true;
        self.chrome_until = self.chrome_until.max(Instant::now() + Duration::from_secs(2));
        self.schedule_hide(cx);
    }

    pub(super) fn cycle_page_gap(&mut self, cx: &mut Context<Self>) {
        self.set_page_gap(next_page_gap(self.page_gap), cx);
    }

    /// Paged, left to right or right to left.
    pub(super) fn set_direction(&mut self, rtl: bool, window: &mut Window, cx: &mut Context<Self>) {
        let switched_mode = self.mode == Mode::Vertical;
        if switched_mode {
            // Set `rtl` first so `toggle_mode` saves, bumps generation, and fetches once with the new direction.
            self.rtl = rtl;
            self.panel_idx = 0;
            self.panel_boxes.clear();
            self.toggle_mode(window, cx);
            let mode_str = if rtl { "rtl" } else { "ltr" };
            self.save_layout_pref(cx, |p| p.right_to_left = rtl, |r| r.mode = mode_str.into());
            if self.panel_mode && !self.pages.is_empty() {
                self.ensure_panels_for(self.page, cx);
            }
        } else if self.rtl != rtl {
            self.rtl = rtl;
            self.split_step = false;
            self.panel_idx = 0;
            self.panel_boxes.clear();
            let mode_str = if rtl { "rtl" } else { "ltr" };
            self.save_layout_pref(cx, |p| p.right_to_left = rtl, |r| r.mode = mode_str.into());
            self.trigger_refit(Some(window), cx);
            if self.panel_mode && !self.pages.is_empty() {
                self.ensure_panels_for(self.page, cx);
            }
        } else {
            let mode_str = if rtl { "rtl" } else { "ltr" };
            self.save_layout_pref(cx, |p| p.right_to_left = rtl, |r| r.mode = mode_str.into());
            cx.notify();
        }
    }

    pub(super) fn toggle_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.release_all(Some(window), cx);
        self.auto_scrolling = false;
        self.mode = if self.mode == Mode::Paged { Mode::Vertical } else { Mode::Paged };
        self.strip_gen += 1;
        self.next_loading = false;
        self.next_failed = None;
        self.next_empty = false;
        self.split_step = false;
        self.panel_idx = 0;
        self.panel_boxes.clear();
        self.sizes.clear();
        self.auto_bg_page = usize::MAX;
        self.pan = point(0., 0.);
        if self.panel_mode && self.mode == Mode::Vertical {
            self.zoom = self.own_zoom.unwrap_or(1.);
        }
        self.ocr_selecting = false;
        self.ocr_drag = None;
        self.ocr_crop = None;
        let skip_dups = self.store.read(cx).prefs().reader_skip_duplicates;
        if self.mode == Mode::Paged && !self.pages.is_empty() {
            let seg = self.segment(self.page);
            let local_page = self.page.saturating_sub(seg.start);
            self.warmed.clear();
            self.warming.clear();
            self.failed.clear();
            self.fetched.clear();
            self.retried.clear();
            self.loading.clear();
            self.stale.clear();
            self.pages = self.pages.drain(seg.start..seg.start + seg.len).collect();
            self.segments = vec![Segment { chapter: seg.chapter, start: 0, len: self.pages.len() }];
            if seg.chapter != self.chapter {
                self.reset_ocr(cx);
                self.chapter = seg.chapter;
                self.duplicates = skipped_releases(&self.chapters, self.chapter, skip_dups);
            }
            self.page = local_page;
        }
        let vertical = self.mode == Mode::Vertical;
        let mode_str = if vertical { "vertical" } else if self.rtl { "rtl" } else { "ltr" };
        self.save_layout_pref(cx, |p| p.vertical_reader = vertical, |r| r.mode = mode_str.into());
        self.last_effective_dbl = self.effective_dbl();
        self.stale.clear();
        self.inflight.clear();
        self.warming.clear();
        self.loading.clear();
        self.bump_generation();
        self.glide = 0.;
        self.track = Track::default();
        self.scrub_at = 0.;
        if !self.pages.is_empty() {
            self.strip.reset(strip_len(&self.segments));
            self.strip.scroll_to(ListOffset { item_ix: self.strip_pos(self.page), offset_in_item: px(0.) });
        }
        self.sync(Some(window), cx);
        if self.panel_mode && !self.pages.is_empty() && self.mode == Mode::Paged {
            self.ensure_panels_for(self.page, cx);
        }
        cx.notify();
    }


    /// Saving the position also puts the series in History.
    pub(super) fn save_progress(&mut self, cx: &mut Context<Self>) {
        if self.store.read(cx).prefs().incognito {
            crate::discord::clear();
            return;
        }
        let seg = self.segment(self.page);
        let Some(ch) = self.chapters.get(seg.chapter).cloned() else { return };
        let local_page = self.page.saturating_sub(seg.start);
        if self.last_page_tracked != (seg.chapter, local_page) {
            self.last_page_tracked = (seg.chapter, local_page);
            self.session_pages += 1;
        }
        let last_local = self.last_visible(cx).saturating_sub(seg.start).min(seg.len.saturating_sub(1));
        let (mark_pct, preserve_pos, discord_on, discord_id, incognito) = {
            let p = self.store.read(cx).prefs();
            (effective_mark_read_pct(p.reader_mark_read_pct), p.preserve_position_on_read, p.discord_rpc, p.discord_client_id.clone(), p.incognito)
        };
        let finished = seg.len > 0 && (last_local + 1) * 100 >= seg.len * mark_pct;
        if !incognito {
            let raw_title = self.manga["title"].as_str().unwrap_or(crate::ui::APP_NAME);
            let s_url = self.manga["url"].as_str().unwrap_or_default();
            let title = self.store.read(cx).display_title(&self.source.id, s_url, raw_title).to_string();
            let ch_name = ch["name"].as_str().unwrap_or("Chapter").to_string();
            crate::discord::update(discord_on, &discord_id, &title, &ch_name);
        }
        let series_url = self.manga["url"].as_str().unwrap_or_default();
        let ch_url = {
            let store = self.store.read(cx);
            match store.get(&self.source.id, series_url) {
                Some(s) => s.chapter_key_for_list(&self.chapters, &ch).into_owned(),
                None => {
                    let colliding = crate::store::colliding_chapter_urls(&self.source.id, &self.chapters);
                    crate::store::chapter_state_key_with(&self.source.id, &ch, colliding.as_ref()).into_owned()
                }
            }
        };
        let progress = Progress {
            chapter_url: ch_url.clone(),
            chapter_name: ch["name"].as_str().unwrap_or("Chapter").to_string(),
            page: local_page,
            pages: seg.len,
            at: now_ms(),
        };
        let (source, manga, chapters) = (self.source.clone(), self.manga.clone(), self.chapters.clone());
        let (newly_finished, allow_delete) = self.store.update(cx, |store, cx| {
            let duplicates = store.prefs().mark_duplicates_read;
            let url = manga["url"].as_str().unwrap_or_default();
            let was_read = store
                .get(&source.id, url)
                .is_some_and(|s| s.marks.get(&ch_url) == Some(&true));
            let can_del = store.auto_delete_allowed(&source.id, url, &ch, false);
            store.update(&source.id, &source.name, &manga, cx, |s| {
                if s.chapters.is_empty() {
                    s.chapters = chapters;
                }
                if finished && !was_read && !progress.chapter_url.is_empty() {
                    s.mark_chapters(std::slice::from_ref(&progress.chapter_url), true, duplicates);
                }
                if preserve_pos && (was_read || finished) {
                    s.chapter_progress.insert(
                        progress.chapter_url.clone(),
                        crate::store::ChapterProgress { page: local_page, pages: seg.len },
                    );
                }
                s.progress = Some(progress);
            });
            (finished && !was_read, can_del)
        });
        if newly_finished {
            if !ch_url.is_empty() {
                self.marked_urls.insert(ch_url);
            }
            self.session_chapters += 1;
            if allow_delete {
                let title = manga["title"].as_str().unwrap_or_default().to_string();
                let src = source.for_chapter(&ch);
                let store = self.store.clone();
                cx.spawn(async move |_, cx| {
                    cx.background_executor().spawn(async move { crate::downloads::delete(&src, &title, &ch) }).await;
                    store.update(cx, |s, cx| {
                        s.bump_downloads_gen();
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    pub(super) fn mark_finished(&mut self, last_on_screen: usize, cx: &mut Context<Self>) {
        let (incognito, mark_pct) = {
            let p = self.store.read(cx).prefs();
            (p.incognito, effective_mark_read_pct(p.reader_mark_read_pct))
        };
        if incognito {
            return;
        }
        let mut done = finished_chapters(&self.segments, self.page, last_on_screen);
        // Also count the active vertical segment once the user has scrolled past `mark_pct`.
        if mark_pct < 100
            && let Some(seg) = self.segments.iter().rev().find(|s| last_on_screen >= s.start)
            && seg.len > 0
            && !done.contains(&seg.chapter)
        {
            let seen = (last_on_screen - seg.start + 1).min(seg.len);
            if seen * 100 >= seg.len * mark_pct {
                done.push(seg.chapter);
            }
        }
        if done.is_empty() {
            return;
        }
        let series_url = self.manga["url"].as_str().unwrap_or_default().to_string();
        let mut seen_keys = std::collections::HashSet::new();
        let pending_entries: Vec<(String, Value)> = {
            let store = self.store.read(cx);
            let saved = store.get(&self.source.id, &series_url);
            let fallback_col = saved.is_none().then(|| crate::store::colliding_chapter_urls(&self.source.id, &self.chapters)).flatten();
            done.into_iter()
                .filter_map(|i| self.chapters.get(i))
                .filter(|c| c["url"].as_str().is_some_and(|u| !u.is_empty()))
                .filter_map(|c| {
                    let key = match saved {
                        Some(s) => s.chapter_key_for_list(&self.chapters, c).into_owned(),
                        None => crate::store::chapter_state_key_with(&self.source.id, c, fallback_col.as_ref()).into_owned(),
                    };
                    if self.marked_urls.contains(&key) || !seen_keys.insert(key.clone()) {
                        return None;
                    }
                    Some((key, c.clone()))
                })
                .collect()
        };
        if pending_entries.is_empty() {
            return;
        }
        let unmarked: Vec<(String, Value)> = {
            let store = self.store.read(cx);
            match store.get(&self.source.id, &series_url) {
                Some(s) => pending_entries.into_iter().filter(|(k, _)| s.marks.get(k) != Some(&true)).collect(),
                None => pending_entries,
            }
        };
        self.marked_urls.extend(seen_keys);
        if unmarked.is_empty() {
            return;
        }
        let unmarked_keys: Vec<String> = unmarked.iter().map(|(k, _)| k.clone()).collect();
        self.session_chapters += unmarked_keys.len() as u64;
        let (source, manga, chapters) = (self.source.clone(), self.manga.clone(), self.chapters.clone());
        let to_delete: Vec<(crate::Source, Value)> = self.store.update(cx, |store, cx| {
            let duplicates = store.prefs().mark_duplicates_read;
            let preserve_pos = store.prefs().preserve_position_on_read;
            let url = manga["url"].as_str().unwrap_or_default();
            let del_list: Vec<(crate::Source, Value)> = unmarked
                .iter()
                .filter(|(_, ch)| store.auto_delete_allowed(&source.id, url, ch, false))
                .map(|(_, ch)| (source.for_chapter(ch), ch.clone()))
                .collect();
            store.update(&source.id, &source.name, &manga, cx, |s| {
                if s.chapters.is_empty() {
                    s.chapters = chapters;
                }
                let saved_prog: Vec<(String, crate::store::ChapterProgress)> = if preserve_pos {
                    s.chapter_progress
                        .iter()
                        .map(|(k, p)| (k.clone(), *p))
                        .collect()
                } else {
                    Vec::new()
                };
                s.mark_chapters(&unmarked_keys, true, duplicates);
                for (k, p) in saved_prog {
                    s.chapter_progress.insert(k, p);
                }
            });
            del_list
        });
        if !to_delete.is_empty() {
            let title = manga["title"].as_str().unwrap_or_default().to_string();
            let store = self.store.clone();
            cx.spawn(async move |_, cx| {
                cx.background_executor().spawn(async move {
                    for (src, ch) in to_delete {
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


    pub(super) fn filtered_chapters(&self) -> Vec<usize> {
        filter_chapter_indices(&self.chapters, &self.chapter_query)
    }
}

fn filter_chapter_indices(chapters: &[Value], query: &str) -> Vec<usize> {
    chapters
        .iter()
        .enumerate()
        .filter(|(_, ch)| {
            if query.is_empty() {
                return true;
            }
            let name = ch["name"].as_str().unwrap_or("");
            let scan = ch["scanlator"].as_str().unwrap_or("");
            let num = ch["chapter_number"]
                .as_f64()
                .map(|n| format!("{n}"))
                .unwrap_or_default();
            name.to_lowercase().contains(query)
                || scan.to_lowercase().contains(query)
                || num.contains(query)
        })
        .map(|(i, _)| i)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::filter_chapter_indices;
    use serde_json::json;

    #[test]
    fn filter_chapter_indices_matches_case_insensitively_and_handles_missing_names() {
        let chapters = vec![
            json!({ "name": "Prologue", "scanlator": "AlphaTeam", "chapter_number": 0.0 }),
            json!({ "name": "Chapter 12: Café", "scanlator": "BetaScans", "chapter_number": 12.5 }),
            json!({}),
            json!({ "name": "Chapter 13", "scanlator": "Gamma", "chapter_number": 13.0 }),
        ];
        assert_eq!(filter_chapter_indices(&chapters, ""), vec![0, 1, 2, 3]);
        assert_eq!(filter_chapter_indices(&chapters, "café"), vec![1]);
        assert_eq!(filter_chapter_indices(&chapters, "chapter"), vec![1, 3]);
        assert_eq!(filter_chapter_indices(&chapters, "betascans"), vec![1]);
        assert_eq!(filter_chapter_indices(&chapters, "12.5"), vec![1]);
        assert!(filter_chapter_indices(&chapters, "epilogue").is_empty());
    }

    #[test]
    fn mark_chapters_preserve_snapshot_restores_progress_for_marked_and_duplicate_keys() {
        let mut s = crate::store::Series::new("src".into(), "Src".into(), json!({ "url": "/m" }));
        s.chapters = std::sync::Arc::new(vec![
            json!({ "url": "/c1-a", "name": "Ch 1", "chapter_number": 1.0, "scanlator": "Group A" }),
            json!({ "url": "/c1-b", "name": "Ch 1", "chapter_number": 1.0, "scanlator": "Group B" }),
        ]);
        s.set_progress(crate::store::Progress {
            chapter_url: "/c1-a".into(),
            chapter_name: "Ch 1".into(),
            page: 7,
            pages: 10,
            at: 1,
        });
        s.chapter_progress.insert(
            "/c1-b".into(),
            crate::store::ChapterProgress { page: 4, pages: 10 },
        );
        let saved: Vec<_> = s.chapter_progress.iter().map(|(k, p)| (k.clone(), *p)).collect();
        s.mark_chapters(&["/c1-a".to_string()], true, true);
        assert!(s.chapter_progress.is_empty());
        for (k, p) in saved {
            s.chapter_progress.insert(k, p);
        }
        assert_eq!(s.resume_page_with("/c1-a", true), 7);
        assert_eq!(s.resume_page_with("/c1-b", true), 4);
        assert_eq!(s.resume_page_with("/c1-a", false), 0);
    }
}
