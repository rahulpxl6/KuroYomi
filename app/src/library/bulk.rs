//! Multi-select bulk actions and floating bulk action dock for the library screen.

use super::*;

impl Library {
    pub(super) fn key_of(&self, i: usize) -> (String, String) {
        let s = &self.series[i];
        (s.source.clone(), s.url().to_string())
    }

    pub(super) fn is_selected(&self, i: usize) -> bool {
        let s = &self.series[i];
        self.selected.contains(&(s.source.clone(), s.url().to_string()))
    }

    /// Starts multi-select in Library from the right-click menu or `Ctrl`-click.
    pub fn pick_first(&mut self, key: SeriesKey, cx: &mut Context<Self>) {
        self.bulk_mode = true;
        self.selected.clear();
        self.selected.insert(key.clone());
        self.last_selected = Some(key);
        self.bulk_cat_open = false;
        self.bulk_confirm = None;
        self.bulk_confirm_task = None;
        cx.notify();
    }

    pub(super) fn toggle_selected(&mut self, i: usize, shift: bool, cx: &mut Context<Self>) {
        let key = self.key_of(i);
        if shift
            && let Some(anchor) = &self.last_selected
            && let Some(a_pos) = self.shown.iter().position(|&idx| self.key_of(idx) == *anchor)
            && let Some(b_pos) = self.shown.iter().position(|&idx| idx == i)
        {
            let (lo, hi) = (a_pos.min(b_pos), a_pos.max(b_pos));
            for &idx in &self.shown[lo..=hi] {
                self.selected.insert(self.key_of(idx));
            }
            self.last_selected = Some(key);
            self.bulk_confirm = None;
            self.bulk_confirm_task = None;
            cx.notify();
            return;
        }
        if !self.selected.remove(&key) {
            self.selected.insert(key.clone());
        }
        self.last_selected = Some(key);
        self.bulk_confirm = None;
        self.bulk_confirm_task = None;
        cx.notify();
    }

    pub(super) fn clear_bulk(&mut self, cx: &mut Context<Self>) {
        self.bulk_mode = false;
        self.selected.clear();
        self.last_selected = None;
        self.bulk_cat_open = false;
        self.bulk_more_open = false;
        self.bulk_confirm = None;
        self.bulk_confirm_task = None;
        cx.notify();
    }

    fn arm_bulk_confirm(&mut self, action: &'static str, cx: &mut Context<Self>) {
        self.bulk_confirm = Some(action);
        self.bulk_confirm_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(crate::ui::CONFIRM_FOR).await;
            let _ = this.update(cx, |this, cx| {
                if this.bulk_confirm == Some(action) {
                    this.bulk_confirm = None;
                    this.bulk_confirm_task = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn bulk_delete_downloads(&mut self, cx: &mut Context<Self>) {
        let keys = self.selected.clone();
        let jobs: Vec<(Source, String, Value)> = {
            let store = self.store.read(cx);
            let reg = self.registry.read(cx);
            let mut out = Vec::new();
            for (src_id, url) in &keys {
                let Some(s) = store.get(src_id, url) else { continue };
                let src = reg.source_or_saved(&s.source, &s.source_name);
                let title = s.title().to_string();
                for ch in s.chapters.iter() {
                    out.push((reg.source_for_chapter(&src, ch), title.clone(), ch.clone()));
                }
            }
            out
        };
        self.clear_bulk(cx);
        if jobs.is_empty() {
            return;
        }
        let store = self.store.clone();
        cx.spawn(async move |_, cx| {
            cx.background_executor().spawn(async move {
                for (src, title, ch) in jobs {
                    crate::downloads::delete(&src, &title, &ch);
                }
                crate::downloads::bump_disk_gen();
            }).await;
            store.update(cx, |s, cx| {
                s.bump_downloads_gen();
                cx.notify();
            });
        }).detach();
    }

    fn bulk_reset_info(&mut self, cx: &mut Context<Self>) {
        let keys: Vec<(String, String)> = self.selected.iter().cloned().collect();
        self.store.update(cx, |store, cx| {
            for (src, url) in keys {
                store.set_override(&src, &url, crate::store::SeriesOverride::default(), cx);
            }
        });
        self.clear_bulk(cx);
    }

    fn bulk_mark(&mut self, read: bool, cx: &mut Context<Self>) {
        let keys = self.selected.clone();
        let mut to_delete: Vec<(Source, String, Value)> = Vec::new();
        if read && self.store.read(cx).prefs().auto_delete_on_manual_mark {
            let store = self.store.read(cx);
            let reg = self.registry.read(cx);
            for (src_id, url) in &keys {
                let Some(s) = store.get(src_id, url) else { continue };
                let title = s.title().to_string();
                for ch in s.visible().iter() {
                    if store.auto_delete_allowed(&s.source, s.url(), ch, true) {
                        let base = reg.source_or_saved(&s.source, &s.source_name);
                        let src = reg.source_for_chapter(&base, ch);
                        to_delete.push((src, title.clone(), ch.clone()));
                    }
                }
            }
        }
        self.store.update(cx, |store, cx| {
            let duplicates = store.prefs().mark_duplicates_read;
            for (src_id, url) in &keys {
                let Some(s) = store.get(src_id, url) else { continue };
                let (src, sname, manga) = (s.source.clone(), s.source_name.clone(), s.manga.clone());
                let urls: Vec<String> = s.chapter_keys_in(&s.visible());
                store.update(&src, &sname, &manga, cx, |s| {
                    s.mark_chapters(&urls, read, duplicates);
                });
            }
        });
        if !to_delete.is_empty() {
            let store = self.store.clone();
            cx.spawn(async move |_, cx| {
                cx.background_executor().spawn(async move {
                    for (src, title, ch) in to_delete {
                        crate::downloads::delete(&src, &title, &ch);
                    }
                    crate::downloads::bump_disk_gen();
                }).await;
                store.update(cx, |s, cx| {
                    s.bump_downloads_gen();
                    cx.notify();
                });
            }).detach();
        }
        crate::sync::run(self.store.clone(), cx);
        self.clear_bulk(cx);
    }

    fn bulk_merge(&mut self, cx: &mut Context<Self>) {
        let ordered: Vec<(String, String)> = self
            .shown
            .iter()
            .map(|&i| self.key_of(i))
            .filter(|k| self.selected.contains(k))
            .collect();
        if ordered.len() < 2 {
            return;
        }
        let primary = ordered[0].clone();
        let secondaries = ordered[1..].to_vec();
        self.store.update(cx, |store, cx| {
            store.merge_series(&primary.0, &primary.1, &secondaries, cx);
        });
        self.clear_bulk(cx);
    }

    fn bulk_toggle_category(&mut self, cat_id: i64, cx: &mut Context<Self>) {
        let keys = self.selected.clone();
        self.store.update(cx, |store, cx| {
            let all_have = keys
                .iter()
                .filter_map(|(src, url)| store.get(src, url))
                .all(|s| s.categories.contains(&cat_id));
            for (src_id, url) in &keys {
                let Some(s) = store.get(src_id, url) else { continue };
                let (src, sname, manga) = (s.source.clone(), s.source_name.clone(), s.manga.clone());
                store.update(&src, &sname, &manga, cx, |s| {
                    if all_have {
                        s.categories.retain(|c| *c != cat_id);
                    } else if !s.categories.contains(&cat_id) {
                        s.categories.push(cat_id);
                    }
                });
            }
        });
        crate::sync::run(self.store.clone(), cx);
        cx.notify();
    }


    fn bulk_download(&mut self, cx: &mut Context<Self>) {
        let keys = self.selected.clone();
        let jobs: Vec<crate::downloads::Job> = {
            let registry = self.registry.read(cx);
            let store = self.store.read(cx);
            keys.iter()
                .filter_map(|(src, url)| store.get(src, url))
                .filter(|s| s.in_library && store.is_visible(crate::store::Area::Library, s, self.show_hidden_cats))
                .flat_map(|s| {
                    let base = registry.source_or_saved(&s.source, &s.source_name);
                    let list = s.visible();
                    let flags = s.read_flags(&list);
                    let title = s.title().to_string();
                    list.into_iter()
                        .zip(flags)
                        .filter(|(_, read)| !*read)
                        .rev()
                        .filter_map(move |(chapter, _)| {
                            let source = registry.source_for_chapter(&base, &chapter);
                            if !source.installed {
                                return None;
                            }
                            Some(crate::downloads::Job {
                                source,
                                title: title.clone(),
                                manga: s.manga.clone(),
                                chapter,
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .collect()
        };
        if !jobs.is_empty() {
            crate::downloads::get(cx).update(cx, |d, cx| d.enqueue(jobs, cx));
        }
        self.clear_bulk(cx);
    }

    fn bulk_update(&mut self, cx: &mut Context<Self>) {
        let keys = self.selected.clone();
        self.clear_bulk(cx);
        self.run_check_inner(Some(keys), false, None, true, cx);
    }

    pub(super) fn bulk_migrate(&mut self, cx: &mut Context<Self>) {
        let keys = self.selected.clone();
        let show_hidden = self.show_hidden_cats;
        let list: Vec<Series> = {
            let store = self.store.read(cx);
            keys.iter()
                .filter_map(|(src, url)| store.get(src, url))
                .filter(|s| s.in_library && store.is_visible(crate::store::Area::Library, s, show_hidden))
                .cloned()
                .collect()
        };
        self.clear_bulk(cx);
        if !list.is_empty() {
            cx.emit(BulkMigrate(list));
        }
    }

    fn bulk_remove(&mut self, cx: &mut Context<Self>) {
        let keys: Vec<(String, String)> = self.selected.iter().cloned().collect();
        self.store.update(cx, |store, cx| {
            store.remove_many_from_library(&keys, cx);
        });
        crate::sync::run(self.store.clone(), cx);
        self.clear_bulk(cx);
    }


    pub(super) fn bulk_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.bulk_mode {
            return None;
        }
        let n = self.selected.len();
        let top_strip = crate::ui::is_bulk_dock_top_strip(&crate::design::resolved());
        let all_cats: Vec<_> = {
            let store = self.store.read(cx);
            let hidden = &store.prefs().hidden_categories;
            store
                .categories()
                .into_iter()
                .filter(|c| !store.hides_category(c.id) && (self.show_hidden_cats || !hidden.contains(&c.id)))
                .collect()
        };
        let has_cats = !all_cats.is_empty();
        let cat_menu = self.bulk_cat_open.then(|| {
            let sel_count = self.selected.len();
            let store_r = self.store.read(cx);
            let rows = all_cats.into_iter().map(|c| {
                let id = c.id;
                let has_n = self.selected.iter().filter(|(s, u)| store_r.get(s, u).is_some_and(|ser| ser.categories.contains(&id))).count();
                let indicator: AnyElement = if sel_count > 0 && has_n == sel_count {
                    gpui::svg().path("icons/check.svg").flex_none().size(u(12.)).text_color(rgb(theme::accent_text())).into_any_element()
                } else if has_n > 0 {
                    div().flex_none().w(u(12.)).flex().justify_center().text_size(u(12.)).text_color(rgb(theme::accent_text())).child("–").into_any_element()
                } else {
                    div().flex_none().w(u(12.)).into_any_element()
                };
                div()
                    .id(("bulk-cat", id as usize))
                    .px(u(10.))
                    .py(u(7.))
                    .rounded(u(crate::design::resolved().radii.btn))
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .text_size(u(13.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::hover())))
                    .child(indicator)
                    .child(div().min_w_0().truncate().child(c.name))
                    .on_click(cx.listener(move |this, _, _, cx| this.bulk_toggle_category(id, cx)))
            });
            let r_bc = crate::design::resolved();
            crate::ui::apply_overlay_rim_stateful(
                div()
                    .id("bulk-cat-panel")
                    .occlude()
                    .absolute()
                    .when(top_strip, |d| d.top(relative(1.0)).mt(u(4.)))
                    .when(!top_strip, |d| d.bottom(relative(1.0)).mb(u(6.)))
                    .left(u(12.))
                    .w(u(228.))
                    .max_w_full()
                    .max_h(u(280.))
                    .rounded(u(r_bc.radii.ctrl))
                    .bg(rgb(theme::surface()))
                    .shadow_lg(),
                &r_bc,
            )
                .child(
                    div()
                        .id("bulk-cat-scroll")
                        .max_h(u(280.))
                        .overflow_y_scroll()
                        .track_scroll(&self.bulk_cat_scroll)
                        .p(u(5.))
                        .pr(u(5. + crate::ui::dynamic_scroll_gutter(f32::from(self.bulk_cat_scroll.max_offset().y))))
                        .children(rows),
                )
                .child(crate::scrollbar("library-bulk-cat", self.bulk_cat_scroll.clone()))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.bulk_cat_open = false;
                    cx.notify();
                }))
        })
        .map(|menu| {
            let anchored = gpui::anchored()
                .anchor(if top_strip { gpui::Anchor::TopLeft } else { gpui::Anchor::BottomLeft })
                .snap_to_window_with_margin(u(8.))
                .child(menu);
            gpui::deferred(anchored).with_priority(2)
        });
        let merge_primary_title = (n >= 2)
            .then(|| {
                self.shown.iter().copied().find(|&i| self.selected.contains(&self.key_of(i))).map(|i| {
                    let s = &self.series[i];
                    self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string()
                })
            })
            .flatten();
        let more_menu = self.bulk_more_open.then(|| {
            let r_bm = crate::design::resolved();
            let menu_btn = |id: &'static str, lbl: SharedString, armed: bool, danger: bool| {
                div()
                    .id(id)
                    .w_full()
                    .px(u(10.))
                    .py(u(7.))
                    .rounded(u(r_bm.radii.btn))
                    .text_size(u(12.5))
                    .cursor_pointer()
                    .when(armed, |d| d.bg(rgb(theme::danger())).text_color(rgb(theme::on(theme::danger()))).font_weight(FontWeight::MEDIUM))
                    .when(!armed && danger, |d| d.text_color(rgb(theme::danger_text())).hover(|s| s.bg(rgb(theme::danger_wash()))))
                    .when(!armed && !danger, |d| d.text_color(rgb(theme::body())).hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text()))))
                    .child(lbl)
            };
            let armed_del_dl = self.bulk_confirm == Some("del-dl");
            let armed_reset = self.bulk_confirm == Some("reset-info");
            let armed_merge = self.bulk_confirm == Some("merge");
            let merge_lbl: SharedString = match &merge_primary_title {
                Some(t) if armed_merge => format!("Confirm merge into \"{t}\"?").into(),
                Some(t) => format!("Merge into \"{t}\"…").into(),
                None => "Merge…".into(),
            };
            crate::ui::apply_overlay_rim_stateful(
                div()
                    .id("bulk-more-panel")
                    .occlude()
                    .absolute()
                    .when(top_strip, |d| d.top(relative(1.0)).mt(u(4.)))
                    .when(!top_strip, |d| d.bottom(relative(1.0)).mb(u(6.)))
                    .right(u(12.))
                    .w(u(240.))
                    .max_w_full()
                    .p(u(5.))
                    .flex()
                    .flex_col()
                    .gap(u(2.))
                    .rounded(u(r_bm.radii.ctrl))
                    .bg(rgb(theme::surface()))
                    .shadow_lg(),
                &r_bm,
            )
            .child(menu_btn("bulk-all", "Select all".into(), false, false).on_click(cx.listener(|this, _, _, cx| {
                for i in this.shown.clone() {
                    this.selected.insert(this.key_of(i));
                }
                this.bulk_more_open = false;
                this.bulk_confirm = None;
                this.bulk_confirm_task = None;
                cx.notify();
            })))
            .child(menu_btn("bulk-invert", "Invert selection".into(), false, false).on_click(cx.listener(|this, _, _, cx| {
                for i in this.shown.clone() {
                    let k = this.key_of(i);
                    if !this.selected.remove(&k) {
                        this.selected.insert(k);
                    }
                }
                this.bulk_more_open = false;
                this.bulk_confirm = None;
                this.bulk_confirm_task = None;
                cx.notify();
            })))
            .when(n > 0, |d| {
                let armed_rm = self.bulk_confirm == Some("remove");
                d.child(div().my(u(3.)).h(px(1.)).bg(rgb(theme::rule())))
                    .child(menu_btn("bulk-upd", "Update".into(), false, false).on_click(cx.listener(|this, _, _, cx| {
                        this.bulk_more_open = false;
                        this.bulk_update(cx);
                    })))
                    .child(menu_btn("bulk-mig", "Migrate".into(), false, false).on_click(cx.listener(|this, _, _, cx| {
                        this.bulk_more_open = false;
                        this.bulk_migrate(cx);
                    })))
                    .when(n >= 2, |d| {
                        d.child(menu_btn("bulk-merge", merge_lbl, armed_merge, false).on_click(cx.listener(|this, _, _, cx| {
                            if this.bulk_confirm != Some("merge") {
                                this.arm_bulk_confirm("merge", cx);
                                return;
                            }
                            this.bulk_more_open = false;
                            this.bulk_confirm = None;
                            this.bulk_confirm_task = None;
                            this.bulk_merge(cx);
                        })))
                    })
                    .child(menu_btn("bulk-reset-info", if armed_reset { "Confirm reset info?" } else { "Reset info" }.into(), armed_reset, false).on_click(cx.listener(|this, _, _, cx| {
                        if this.bulk_confirm != Some("reset-info") {
                            this.arm_bulk_confirm("reset-info", cx);
                            return;
                        }
                        this.bulk_more_open = false;
                        this.bulk_confirm = None;
                        this.bulk_confirm_task = None;
                        this.bulk_reset_info(cx);
                    })))
                    .child(menu_btn("bulk-del-dl", if armed_del_dl { "Confirm delete downloads?" } else { "Delete downloads" }.into(), armed_del_dl, true).on_click(cx.listener(|this, _, _, cx| {
                        if this.bulk_confirm != Some("del-dl") {
                            this.arm_bulk_confirm("del-dl", cx);
                            return;
                        }
                        this.bulk_more_open = false;
                        this.bulk_confirm = None;
                        this.bulk_confirm_task = None;
                        this.bulk_delete_downloads(cx);
                    })))
                    .child(menu_btn("bulk-rm", if armed_rm { "Confirm remove?" } else { "Remove" }.into(), armed_rm, true).on_click(cx.listener(|this, _, _, cx| {
                        if this.bulk_confirm != Some("remove") {
                            this.arm_bulk_confirm("remove", cx);
                            return;
                        }
                        this.bulk_more_open = false;
                        this.bulk_confirm = None;
                        this.bulk_confirm_task = None;
                        this.bulk_remove(cx);
                    })))
            })
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.bulk_more_open = false;
                cx.notify();
            }))
        })
        .map(|menu| {
            let anchored = gpui::anchored()
                .anchor(if top_strip { gpui::Anchor::TopRight } else { gpui::Anchor::BottomRight })
                .snap_to_window_with_margin(u(8.))
                .child(menu);
            gpui::deferred(anchored).with_priority(2)
        });
        let has_sel = n > 0;
        let dock = crate::ui::bulk_dock("bulk-bar")
            .child(div().px(u(6.)).font_family(crate::fonts::mono()).text_size(u(12.)).text_color(rgb(theme::accent_text())).child(format!("{n} selected")))
            .when(!has_sel, |d| {
                d.child(crate::ui::action_button_compact("bulk-all-top", "Select all", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                    for i in this.shown.clone() {
                        this.selected.insert(this.key_of(i));
                    }
                    cx.notify();
                })))
            })
            .when(has_sel, |d| {
                d.child(crate::ui::action_button_compact("bulk-read", "Read", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.bulk_mark(true, cx))))
                    .child(crate::ui::action_button_compact("bulk-unread", "Unread", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.bulk_mark(false, cx))))
                    .when(has_cats, |d| {
                        d.child(crate::ui::action_button_compact("bulk-cats", "Categories", if self.bulk_cat_open { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary }).on_click(cx.listener(|this, _, _, cx| {
                            this.bulk_cat_open = !this.bulk_cat_open;
                            this.bulk_more_open = false;
                            cx.notify();
                        })))
                    })
                    .child(crate::ui::action_button_compact("bulk-dl", "Download", crate::ui::ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| this.bulk_download(cx))))
            })
            .child(crate::ui::action_button_compact("bulk-more", "More", if self.bulk_more_open { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary })
                .child(gpui::svg().path("icons/chevron.svg").size(u(11.)).text_color(rgb(if self.bulk_more_open { theme::accent_text() } else { theme::body() })))
                .on_click(cx.listener(|this, _, _, cx| {
                this.bulk_more_open = !this.bulk_more_open;
                this.bulk_cat_open = false;
                cx.notify();
            })))
            .child(crate::ui::action_button_compact("bulk-cancel", "Done", crate::ui::ButtonTone::Ghost).on_click(cx.listener(|this, _, _, cx| this.clear_bulk(cx))))
            .children(cat_menu)
            .children(more_menu);
        if top_strip {
            return Some(dock.into_any_element());
        }
        Some(
            div()
                .absolute()
                .bottom(u(22.))
                .left(u(16.))
                .right(u(16.))
                .flex()
                .justify_center()
                .child(dock)
                .into_any_element(),
        )
    }

}
