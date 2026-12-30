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
            let rows = all_cats.into_iter().map(|c| {
                let id = c.id;
                div()
                    .id(("bulk-cat", id as usize))
                    .px(u(12.))
                    .py(u(7.))
                    .rounded(u(crate::design::resolved().radii.btn))
                    .text_size(u(13.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::hover())))
                    .child(c.name)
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
                    .w(u(220.))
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
                        .pr(u(14.))
                        .children(rows),
                )
                .child(crate::scrollbar("library-bulk-cat", self.bulk_cat_scroll.clone()))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.bulk_cat_open = false;
                    cx.notify();
                }))
        })
        .map(|menu| gpui::deferred(menu).with_priority(2));
        let has_sel = n > 0;
        let dock = crate::ui::bulk_dock("bulk-bar")
                        .child(div().px(u(6.)).font_family(crate::fonts::mono()).text_size(u(12.)).text_color(rgb(theme::accent_text())).child(format!("{n} selected")))
                        .child(crate::ui::action_button_compact("bulk-all", "Select all", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                            for i in this.shown.clone() {
                                this.selected.insert(this.key_of(i));
                            }
                            this.bulk_confirm = None;
                            this.bulk_confirm_task = None;
                            cx.notify();
                        })))
                        .child(crate::ui::action_button_compact("bulk-invert", "Invert", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                            for i in this.shown.clone() {
                                let k = this.key_of(i);
                                if !this.selected.remove(&k) {
                                    this.selected.insert(k);
                                }
                            }
                            this.bulk_confirm = None;
                            this.bulk_confirm_task = None;
                            cx.notify();
                        })))
                        .when(has_sel, |d| {
                            d.child(crate::ui::action_button_compact("bulk-read", "Mark read", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.bulk_mark(true, cx))))
                                .child(crate::ui::action_button_compact("bulk-unread", "Mark unread", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.bulk_mark(false, cx))))
                                .child(crate::ui::action_button_compact("bulk-dl", "Download", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.bulk_download(cx))))
                                .child({
                                    let armed = self.bulk_confirm == Some("del-dl");
                                    crate::ui::confirm_button_compact("bulk-del-dl", "Delete dl", "Confirm del dl?", armed).on_click(cx.listener(|this, _, _, cx| {
                                        if this.bulk_confirm != Some("del-dl") {
                                            this.arm_bulk_confirm("del-dl", cx);
                                            return;
                                        }
                                        this.bulk_confirm = None;
                                        this.bulk_confirm_task = None;
                                        this.bulk_delete_downloads(cx);
                                    }))
                                })
                                .child({
                                    let armed = self.bulk_confirm == Some("reset-info");
                                    crate::ui::confirm_button_compact("bulk-reset-info", "Reset info", "Confirm reset?", armed).on_click(cx.listener(|this, _, _, cx| {
                                        if this.bulk_confirm != Some("reset-info") {
                                            this.arm_bulk_confirm("reset-info", cx);
                                            return;
                                        }
                                        this.bulk_confirm = None;
                                        this.bulk_confirm_task = None;
                                        this.bulk_reset_info(cx);
                                    }))
                                })
                                .child(crate::ui::action_button_compact("bulk-upd", "Update", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.bulk_update(cx))))
                                .child(crate::ui::action_button_compact("bulk-mig", "Migrate", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.bulk_migrate(cx))))
                                .when(n >= 2, |d| {
                                    let armed = self.bulk_confirm == Some("merge");
                                    d.child(crate::ui::confirm_button_compact("bulk-merge", "Merge", "Confirm merge?", armed).on_click(cx.listener(|this, _, _, cx| {
                                        if this.bulk_confirm != Some("merge") {
                                            this.arm_bulk_confirm("merge", cx);
                                            return;
                                        }
                                        this.bulk_confirm = None;
                                        this.bulk_confirm_task = None;
                                        this.bulk_merge(cx);
                                    })))
                                })
                                .when(has_cats, |d| {
                                    d.child(crate::ui::action_button_compact("bulk-cats", "Categories", if self.bulk_cat_open { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary }).on_click(cx.listener(|this, _, _, cx| {
                                        this.bulk_cat_open = !this.bulk_cat_open;
                                        cx.notify();
                                    })))
                                })
                                .child({
                                    let armed = self.bulk_confirm == Some("remove");
                                    crate::ui::confirm_button_compact("bulk-rm", "Remove", "Confirm remove?", armed).on_click(cx.listener(|this, _, _, cx| {
                                        if this.bulk_confirm != Some("remove") {
                                            this.arm_bulk_confirm("remove", cx);
                                            return;
                                        }
                                        this.bulk_confirm = None;
                                        this.bulk_confirm_task = None;
                                        this.bulk_remove(cx);
                                    }))
                                })
                        })
                        .child(crate::ui::action_button_compact("bulk-cancel", "Done", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.clear_bulk(cx))))
                        .children(cat_menu);
        if top_strip {
            return Some(dock.into_any_element());
        }
        Some(
            div()
                .absolute()
                .bottom(u(22.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(dock)
                .into_any_element(),
        )
    }

}
