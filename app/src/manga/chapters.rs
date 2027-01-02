//! Chapter list rows, search/filter bar, scanlator & download menus, bulk bar, and chapter helpers.

use super::*;

impl MangaView {
    /// Chapters that aren't on disk or in the queue, oldest first so they finish in reading order
    fn download_rows(&self, kind: DownloadSet, cx: &App) -> Vec<usize> {
        let states = &crate::downloads::get(cx).read(cx).states;
        let colliding = crate::store::colliding_chapter_urls(&self.source.id, &self.chapters);
        let oldest_first = self.visible_is_oldest_first();
        kind.select(self.visible.len(), oldest_first, |i| {
            let ch = &self.visible[i];
            let sid = crate::store::effective_chapter_source(&self.source.id, ch);
            let url = ch["url"].as_str().unwrap_or_default();
            let key = crate::store::chapter_state_key_with(&self.source.id, ch, colliding.as_ref());
            (!dl_has(states, sid, url) && !self.is_downloaded(i)).then(|| (self.read[i], self.bookmarks.contains(key.as_ref())))
        })
    }

    pub(super) fn download_menu(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let accent = self.accent_text_color(cx);
        let r_dm = crate::design::resolved();
        let button = div()
            .id("download-chapters")
            .h(u(36.))
            .px(u(11.))
            .gap(u(5.))
            .rounded(u(crate::ui::button_radius(&r_dm, 36.)))
            .bg(rgb(theme::surface()))
            .when(r_dm.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(crate::ui::control_border_color(&r_dm))
            })
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::hover())))
            .child(gpui::svg().path("icons/download.svg").size(u(13.)).text_color(rgb(accent)))
            .child(div().text_size(u(12.5)).font_weight(FontWeight::MEDIUM).text_color(rgb(theme::text())).child("DL"))
            .when(!self.dl_menu, |d| d.tooltip(|_, cx| cx.new(|_| crate::Tip("Download chapters & auto-download rules".into())).into()))
            .on_click(cx.listener(|this, _, _, cx| {
                let just_closed = this.dl_closed.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(300));
                let next = !this.dl_menu && !just_closed;
                this.close_popovers();
                this.dl_menu = next;
                cx.notify();
            }));
        let panel = self.dl_menu.then(|| {
            let available = self.download_rows(DownloadSet::All, cx);
            let all = available.len();
            let unread = available.iter().filter(|&&i| !self.read[i]).count();
            let bookmarked = available.iter().filter(|&&i| {
                self.bookmarks.contains(&self.state_key_of(i))
            }).count();
            let dl_read: Vec<usize> = (0..self.visible.len())
                .filter(|&i| self.read.get(i).copied().unwrap_or(false) && self.is_downloaded(i))
                .collect();
            let dl_row = |id: &'static str, label: &'static str, count: usize, kind: DownloadSet| {
                div()
                    .id(id)
                    .px(u(12.))
                    .py(u(7.))
                    .flex()
                    .justify_between()
                    .gap(u(12.))
                    .rounded(u(crate::design::resolved().radii.btn))
                    .text_size(u(13.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::hover())))
                    .child(label)
                    .child(mono(div()).text_color(rgb(theme::faint())).child(count.to_string()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.dl_menu = false;
                        let rows = this.download_rows(kind, cx);
                        this.download(rows, cx)
                    }))
                    .into_any_element()
            };
            let mut choices: Vec<AnyElement> = vec![];
            if unread > 0 {
                for (id, label, limit) in [
                    ("dl-next-1", "Next 1", 1), ("dl-next-5", "Next 5", 5),
                    ("dl-next-10", "Next 10", 10), ("dl-next-25", "Next 25", 25),
                ] {
                    choices.push(dl_row(id, label, unread.min(limit), DownloadSet::Next(limit)));
                }
                choices.push(dl_row("download-unread", "Unread", unread, DownloadSet::Unread));
            }
            if bookmarked > 0 {
                choices.push(dl_row("download-bookmarked", "Bookmarked", bookmarked, DownloadSet::Bookmarked));
            }
            if all > 0 {
                choices.push(dl_row("download-all", "Download all", all, DownloadSet::All));
            }
            if all > 0 {
                let expr_in = self.dl_range_expr.clone();
                let range_err = self.dl_range_err.clone();
                choices.push(
                    div()
                        .mt(u(4.))
                        .pt(u(8.))
                        .border_t_1()
                        .border_color(rgb(theme::rule()))
                        .px(u(6.))
                        .flex()
                        .flex_col()
                        .gap(u(6.))
                        .child(mono(div()).text_size(u(10.5)).text_color(rgb(theme::faint())).child("RANGE (E.G. 1-10, 15, 20-)"))
                        .child(expr_in)
                        .when(!range_err.is_empty(), |d| {
                            d.child(div().text_size(u(11.)).text_color(rgb(theme::danger_text())).child(range_err))
                        })
                        .child(
                            crate::ui::action_button_compact("dl-range-go", "Download range", crate::ui::ButtonTone::Primary)
                                .w_full()
                                .justify_center()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.submit_download_range(cx);
                                })),
                        )
                        .into_any_element(),
                );
            }
            if !dl_read.is_empty() {
                let n = dl_read.len();
                let armed = self.confirm_action.as_deref() == Some("dl-delete-read");
                let danger_fill = theme::danger();
                let danger_fg = theme::on(danger_fill);
                choices.push(div().h(px(1.)).my(u(4.)).bg(rgb(theme::rule())).into_any_element());
                choices.push(
                    div()
                        .id("dl-delete-read")
                        .px(u(12.))
                        .py(u(7.))
                        .flex()
                        .justify_between()
                        .gap(u(12.))
                        .rounded(u(crate::design::resolved().radii.btn))
                        .text_size(u(13.))
                        .when(armed, |d| {
                            d.bg(rgb(danger_fill))
                                .text_color(rgb(danger_fg))
                                .hover(move |s| s.bg(rgb(crate::ui::hover_solid(danger_fill, danger_fg))))
                        })
                        .when(!armed, |d| {
                            d.text_color(rgb(theme::danger_text()))
                                .hover(|s| s.bg(theme::wash_rgba(theme::danger())))
                        })
                        .cursor_pointer()
                        .child(if armed { "Confirm delete read?" } else { "Delete read" })
                        .child(mono(div()).text_color(rgb(if armed { danger_fg } else { theme::faint() })).child(n.to_string()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.confirm_action.as_deref() != Some("dl-delete-read") {
                                this.arm_confirm("dl-delete-read".into(), cx);
                                return;
                            }
                            this.confirm_action = None;
                            this.confirm_task = None;
                            this.dl_menu = false;
                            let jobs: Vec<_> = dl_read.iter().map(|&i| this.job(i, cx)).collect();
                            cx.spawn(async move |this, cx| {
                                let (tx, rx) = futures::channel::oneshot::channel();
                                crate::store::spawn_bg("dl-delete", move || {
                                    for job in jobs {
                                        crate::downloads::delete(&job.source, &job.title, &job.chapter);
                                    }
                                    let _ = tx.send(());
                                });
                                let _ = rx.await;
                                let _ = this.update(cx, |this, cx| {
                                    crate::downloads::bump_disk_gen();
                                    this.store.update(cx, |_, cx| cx.notify());
                                    this.refresh_downloaded(cx);
                                });
                            }).detach();
                        }))
                        .into_any_element(),
                );
            }
            let nothing = choices.is_empty();
            let auto_state = {
                let store = self.store.read(cx);
                store.get(&self.source.id, self.url()).filter(|s| s.in_library).map(|s| {
                    (s.auto_download, store.prefs().auto_downloads(&s.categories))
                })
            };
            let auto_section = auto_state.map(|(own, follows)| {
                let r_auto = crate::design::resolved();
                let options = [
                    ("auto-follow", "Follow Settings", None),
                    ("auto-always", "Always download", Some(true)),
                    ("auto-never", "Never download", Some(false)),
                ]
                .map(|(id, label, value)| {
                    let on = own == value;
                    div()
                        .id(id)
                        .px(u(12.))
                        .py(u(7.))
                        .flex()
                        .justify_between()
                        .gap(u(12.))
                        .rounded(u(r_auto.radii.btn))
                        .text_size(u(13.))
                        .cursor_pointer()
                        .when(on, |d| d.bg(theme::wash_rgba(theme::accent())).text_color(rgb(theme::accent_text())))
                        .hover(|s| s.bg(rgb(theme::hover())))
                        .child(label)
                        .when(value.is_none(), |d| {
                            d.child(mono(div()).text_color(rgb(theme::faint())).child(if follows { "on" } else { "off" }))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let (source, url) = (this.source.id.clone(), this.url().to_string());
                            this.store.update(cx, |s, cx| s.set_auto_download(&source, &url, value, cx));
                            cx.notify();
                        }))
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(u(2.))
                    .child(div().h(px(1.)).my(u(5.)).bg(rgb(theme::rule())))
                    .child(div().px(u(12.)).pt(u(3.)).pb(u(2.)).text_size(u(11.5)).text_color(rgb(theme::muted())).child("When a new chapter comes out"))
                    .children(options)
            });
            let r_dc = crate::design::resolved();
            let dl_max_h = (self.vp_h - 100.).clamp(200., 460.);
            let dl_gutter = crate::ui::dynamic_scroll_gutter(f32::from(self.dl_scroll.max_offset().y));
            let panel = crate::ui::apply_overlay_rim_stateful(
                div()
                    .id("download-choices")
                    .occlude()
                    .relative()
                    .w(u(240.))
                    .max_h(u(dl_max_h))
                    .overflow_hidden()
                    .rounded(u(r_dc.radii.ctrl))
                    .bg(rgb(theme::surface()))
                    .shadow_lg(),
                &r_dc,
            )
            .child(
                div()
                    .id("download-choices-scroll")
                    .track_scroll(&self.dl_scroll)
                    .max_h(u(dl_max_h))
                    .overflow_y_scroll()
                    .pl(u(5.))
                    .pr(u(5. + dl_gutter))
                    .py(u(5.))
                    .children(choices)
                    .when(nothing, |d| d.child(div().px(u(12.)).py(u(7.)).text_size(u(13.)).text_color(rgb(theme::muted())).child("Nothing left to download")))
                    .children(auto_section),
            )
            .child(scrollbar("manga-dl", self.dl_scroll.clone()))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.dl_menu = false;
                this.dl_range_err.clear();
                if this.confirm_action.as_deref() == Some("dl-delete-read") {
                    this.confirm_action = None;
                    this.confirm_task = None;
                }
                this.dl_closed = Some(std::time::Instant::now());
                cx.notify();
            }));
            below_button(panel, 40., 1)
        });
        div().flex_none().relative().child(button).children(panel).into_any_element()
    }

    fn download_badge(&self, i: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        use crate::downloads::State;
        let ch = &self.visible[i];
        let sid = crate::store::effective_chapter_source(&self.source.id, ch);
        let state = crate::downloads::get(cx).read(cx).state(sid, &self.url_of(i)).cloned();
        match state {
            Some(State::Running(done, total)) => {
                let lbl = if total > 0 {
                    let pct = ((done as f32 / total as f32) * 100.).round().clamp(0., 100.) as u32;
                    format!("{pct}%")
                } else {
                    format!("{done}")
                };
                let tip = if total > 0 {
                    format!("{done}/{total} pages")
                } else {
                    format!("{done} {}", if done == 1 { "page" } else { "pages" })
                };
                let run_id = SharedString::from(format!("dl-run-{sid}-{}", self.url_of(i)));
                Some(
                    div()
                        .id(run_id)
                        .flex_none()
                        .child(crate::ui::status_pill(lbl, crate::ui::StatusTone::Accent))
                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone().into())).into())
                        .into_any_element(),
                )
            }
            Some(State::Queued) => Some(crate::ui::status_pill("Queued", crate::ui::StatusTone::Neutral).into_any_element()),
            Some(State::Failed(err)) => {
                let msg = if err.trim().is_empty() { "Download failed".to_string() } else { err };
                let retry_sid = sid.to_owned();
                let retry_url = self.url_of(i);
                let retry_id = SharedString::from(format!("dl-retry-{sid}-{}", self.url_of(i)));
                Some(
                    div()
                        .id(retry_id)
                        .flex_none()
                        .cursor_pointer()
                        .child(crate::ui::status_pill("Retry", crate::ui::StatusTone::Danger))
                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(msg.clone().into())).into())
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            crate::downloads::get(cx).update(cx, |d, cx| d.retry_key(&retry_sid, &retry_url, cx));
                        }))
                        .into_any_element(),
                )
            }
            None if self.is_downloaded(i) => Some(
                div()
                    .flex_none()
                    .px(u(7.))
                    .h(u(20.))
                    .rounded(u(crate::design::resolved().radii.badge))
                    .bg(rgb(theme::success_wash()))
                    .flex()
                    .items_center()
                    .gap(u(4.))
                    .font_family(crate::fonts::mono())
                    .text_size(u(10.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(theme::success()))
                    .child(gpui::svg().path("icons/check.svg").size(u(10.)).text_color(rgb(theme::success())))
                    .child("Saved")
                    .into_any_element(),
            ),
            None => None,
        }
    }

    pub(super) fn accent_color(&self, cx: &App) -> u32 {
        if self.store.read(cx).prefs().adaptive_accent
            && let Some((_, c)) = self.adaptive_tint
        {
            return c;
        }
        theme::accent()
    }

    pub(super) fn accent_text_color(&self, cx: &App) -> u32 {
        if self.store.read(cx).prefs().adaptive_accent
            && let Some((_, c)) = self.adaptive_tint
        {
            return theme::accent_text_on_surfaces(c);
        }
        theme::accent_text()
    }

    fn toggle_chapter_selected(&mut self, r: usize, shift: bool, cx: &mut Context<Self>) {
        let Some(&i) = self.rows.get(r) else { return };
        let key = self.state_key_of(i);
        if shift && let Some(prev) = self.last_selected_row {
            let (lo, hi) = (prev.min(r), prev.max(r));
            for k in lo..=hi {
                if let Some(&idx) = self.rows.get(k) {
                    self.selected_urls.insert(self.state_key_of(idx));
                }
            }
        } else if !self.selected_urls.remove(&key) {
            self.selected_urls.insert(key);
        }
        self.last_selected_row = Some(r);
        cx.notify();
    }

    fn selected_indices(&self) -> Vec<usize> {
        (0..self.visible.len())
            .filter(|&i| self.selected_urls.contains(&self.state_key_of(i)))
            .collect()
    }

    pub(super) fn clear_chapter_selection(&mut self, cx: &mut Context<Self>) {
        self.select_mode = false;
        self.selected_urls.clear();
        self.last_selected_row = None;
        if self.confirm_action.as_deref() == Some("ch-sel-del") {
            self.confirm_action = None;
            self.confirm_task = None;
        }
        cx.notify();
    }

    pub(super) fn chapter_undo_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let undo = self.ch_undo.as_ref()?;
        let msg = undo.label.clone();
        let seq = undo.seq;
        let top_strip = crate::ui::is_bulk_dock_top_strip(&crate::design::resolved());
        let bottom = if self.select_mode && !top_strip {
            if self.expanded { 70. } else { 114. }
        } else {
            16.
        };
        let r = crate::design::resolved();
        let undo_btn = crate::ui::action_button_compact("ch-undo-btn", "Undo", crate::ui::ButtonTone::AccentText)
            .on_click(cx.listener(|this, _, _, cx| this.undo_chapter_mark(cx)))
            .into_any_element();
        let dismiss_btn = div()
            .id("ch-undo-dismiss")
            .flex_none()
            .size(u(24.))
            .rounded(u(r.radii.pill))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::hover())))
            .child(gpui::svg().path("icons/close.svg").size(u(12.)).text_color(rgb(theme::muted())))
            .on_click(cx.listener(|this, _, _, cx| {
                this.ch_undo = None;
                this.ch_undo_task = None;
                cx.notify();
            }))
            .into_any_element();
        Some(
            div()
                .absolute()
                .bottom(u(bottom))
                .left(u(14.))
                .right(u(14.))
                .flex()
                .justify_center()
                .child(
                    div()
                        .occlude()
                        .max_w(u(420.))
                        .w_full()
                        .shadow_lg()
                        .rounded(u(r.radii.ctrl))
                        .child(crate::ui::undo_banner(
                            "chapter",
                            msg,
                            Some((SharedString::from(format!("ch-undo-cd-{seq}")), crate::store::UNDO_FOR)),
                            undo_btn,
                            dismiss_btn,
                        )),
                )
                .into_any_element(),
        )
    }

    pub(super) fn chapter_bulk_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.select_mode {
            return None;
        }
        let n = self.selected_urls.len();
        let top_strip = crate::ui::is_bulk_dock_top_strip(&crate::design::resolved());
        let dock = crate::ui::bulk_dock("chapter-bulk-bar")
                .px(u(if self.expanded { 12. } else { 8. }))
                .py(u(if self.expanded { 8. } else { 6. }))
                .gap(u(if self.expanded { 6. } else { 4. }))
                .child(mono(div()).px(u(4.)).text_size(u(11.)).text_color(rgb(theme::accent_text())).child(format!("{n} selected")))
                .child(crate::ui::action_button_compact("ch-sel-all", "All", crate::ui::ButtonTone::Secondary).px(u(8.)).on_click(cx.listener(|this, _, _, cx| {
                    for &i in &this.rows {
                        this.selected_urls.insert(this.state_key_of(i));
                    }
                    cx.notify();
                })))
                .when(n > 0, |d| {
                    d.child(crate::ui::action_button_compact("ch-sel-none", "None", crate::ui::ButtonTone::Secondary).px(u(8.)).on_click(cx.listener(|this, _, _, cx| {
                        this.selected_urls.clear();
                        this.last_selected_row = None;
                        cx.notify();
                    })))
                })
                .when(n > 0, |d| {
                    let bp = if self.expanded { 10. } else { 7. };
                    d.child(crate::ui::action_button_compact("ch-sel-read", "Read", crate::ui::ButtonTone::Secondary).px(u(bp)).on_click(cx.listener(|this, _, _, cx| {
                        let urls: Vec<String> = this.selected_urls.iter().cloned().collect();
                        let count = urls.len();
                        let lbl = format!("Marked {count} {} read.", if count == 1 { "chapter" } else { "chapters" });
                        this.mark_with_undo(&urls, true, lbl, cx);
                        this.clear_chapter_selection(cx);
                    })))
                    .child(crate::ui::action_button_compact("ch-sel-unread", "Unread", crate::ui::ButtonTone::Secondary).px(u(bp)).on_click(cx.listener(|this, _, _, cx| {
                        let urls: Vec<String> = this.selected_urls.iter().cloned().collect();
                        let count = urls.len();
                        let lbl = format!("Marked {count} {} unread.", if count == 1 { "chapter" } else { "chapters" });
                        this.mark_with_undo(&urls, false, lbl, cx);
                        this.clear_chapter_selection(cx);
                    })))
                    .child(crate::ui::action_button_compact("ch-sel-bm", "Bookmark", crate::ui::ButtonTone::Secondary).px(u(bp)).on_click(cx.listener(|this, _, _, cx| {
                        let urls: Vec<String> = this.selected_urls.iter().cloned().collect();
                        this.edit(cx, |s| {
                            for u in &urls {
                                s.toggle_bookmark(u);
                            }
                        });
                        this.clear_chapter_selection(cx);
                    })))
                    .when(self.source.installed && !self.local, |d| {
                        d.child(crate::ui::action_button_compact("ch-sel-dl", "Download", crate::ui::ButtonTone::Primary).px(u(bp)).on_click(cx.listener(|this, _, _, cx| {
                            let states = &crate::downloads::get(cx).read(cx).states;
                            let mut rows: Vec<usize> = this
                                .selected_indices()
                                .into_iter()
                                .filter(|&i| {
                                    let ch = &this.visible[i];
                                    let sid = crate::store::effective_chapter_source(&this.source.id, ch);
                                    let url = ch["url"].as_str().unwrap_or_default();
                                    !dl_has(states, sid, url) && !this.is_downloaded(i)
                                })
                                .collect();
                            if !this.visible_is_oldest_first() {
                                rows.reverse();
                            }
                            if !rows.is_empty() {
                                this.download(rows, cx);
                            }
                            this.clear_chapter_selection(cx);
                        })))
                    })
                    .when(self.selected_indices().iter().any(|&i| self.is_downloaded(i)), |d| {
                        d.child(crate::ui::confirm_button_compact("ch-sel-del", "Delete DLs", "Confirm delete?", self.confirm_action.as_deref() == Some("ch-sel-del")).px(u(bp)).on_click(cx.listener(|this, _, _, cx| {
                        if this.confirm_action.as_deref() != Some("ch-sel-del") {
                            this.arm_confirm("ch-sel-del".into(), cx);
                            return;
                        }
                        this.confirm_action = None;
                        this.confirm_task = None;
                        let jobs: Vec<_> = this.selected_indices().into_iter().filter(|&i| this.is_downloaded(i)).map(|i| this.job(i, cx)).collect();
                        this.clear_chapter_selection(cx);
                        if jobs.is_empty() {
                            return;
                        }
                        cx.spawn(async move |this, cx| {
                            let (tx, rx) = futures::channel::oneshot::channel();
                            crate::store::spawn_bg("dl-delete", move || {
                                for job in jobs {
                                    crate::downloads::delete(&job.source, &job.title, &job.chapter);
                                }
                                let _ = tx.send(());
                            });
                            let _ = rx.await;
                            let _ = this.update(cx, |this, cx| {
                                crate::downloads::bump_disk_gen();
                                this.store.update(cx, |_, cx| cx.notify());
                                this.refresh_downloaded(cx);
                            });
                        }).detach();
                        })))
                    })
                })
                .child(crate::ui::action_button_compact("ch-sel-done", "Done", crate::ui::ButtonTone::Ghost).px(u(if self.expanded { 10. } else { 6. })).on_click(cx.listener(|this, _, _, cx| this.clear_chapter_selection(cx))));
        if top_strip {
            return Some(dock.into_any_element());
        }
        Some(
            div()
                .absolute()
                .bottom(u(14.))
                .left(u(14.))
                .right(u(14.))
                .flex()
                .justify_center()
                .child(dock)
                .into_any_element(),
        )
    }

    pub(super) fn row_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (key, at) = self.row_menu.clone()?;
        let Some(i) = self.visible_index_for_key(&key) else {
            self.row_menu = None;
            self.row_menu_idx = None;
            self.row_menu_pending_focus = false;
            return None;
        };
        let read = self.read.get(i).copied().unwrap_or(false);
        let bookmarked = self.bookmarks.contains(&key);
        let oldest_first = self.visible_is_oldest_first();
        let older = if oldest_first { i } else { self.visible.len().saturating_sub(i + 1) };
        let url = self.url_of(i);
        let sid = crate::store::effective_chapter_source(&self.source.id, &self.visible[i]).to_owned();
        let has_job = crate::downloads::get(cx).read(cx).has_job(&sid, &url);
        let is_dl = !has_job && self.is_downloaded(i);
        let can_dl = !has_job && !is_dl && self.registry.read(cx).source_for_chapter(&self.source, &self.visible[i]).installed;
        #[derive(Clone, Copy)]
        enum RowCmd {
            Mark,
            MarkOlder,
            Bookmark,
            CancelDl,
            DeleteDl,
            Download,
        }
        let mut cmds: Vec<RowCmd> = vec![RowCmd::Mark];
        if older > 0 {
            cmds.push(RowCmd::MarkOlder);
        }
        cmds.push(RowCmd::Bookmark);
        if has_job {
            cmds.push(RowCmd::CancelDl);
        } else if is_dl {
            cmds.push(RowCmd::DeleteDl);
        } else if can_dl {
            cmds.push(RowCmd::Download);
        }
        if self.row_menu_pending_focus {
            self.row_menu_pending_focus = false;
            self.row_menu_focus.focus(window, cx);
        }
        let focused = self.row_menu_idx;
        let cmd_pos = |target: RowCmd| cmds.iter().position(|c| std::mem::discriminant(c) == std::mem::discriminant(&target));
        let item = |id: &'static str, icon: &'static str, label: String, danger: bool, target: RowCmd| {
            let active = focused.is_some() && cmd_pos(target) == focused;
            let base = crate::ui::context_menu_item(id, Some(icon), label, None, danger);
            crate::ui::apply_menu_focus(base, active, danger)
        };
        let (k_mark, k_older, k_bm, k_dl) = (key.clone(), key.clone(), key.clone(), key.clone());
        let (k_mark_kb, k_older_kb, k_bm_kb, k_dl_kb) = (key.clone(), key.clone(), key.clone(), key.clone());
        let (cancel_sid_kb, cancel_url_kb) = (sid.clone(), url.clone());
        let cmds_kb = cmds.clone();
        let armed_del = self.confirm_action.as_deref() == Some("row-dl-del");
        let menu = crate::ui::context_menu_shell("chapter-actions")
            .track_focus(&self.row_menu_focus)
            .w(u(240.))
            .on_key_down(cx.listener(move |this, ev: &gpui::KeyDownEvent, _, cx| {
                let len = cmds_kb.len();
                if len == 0 {
                    return;
                }
                match ev.keystroke.key.as_str() {
                    "down" => {
                        this.row_menu_idx = Some(this.row_menu_idx.map_or(0, |idx| (idx + 1) % len));
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "up" => {
                        this.row_menu_idx = Some(this.row_menu_idx.map_or(len - 1, |idx| (idx + len - 1) % len));
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "home" => {
                        this.row_menu_idx = Some(0);
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "end" => {
                        this.row_menu_idx = Some(len - 1);
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "escape" => {
                        this.row_menu = None;
                        this.row_menu_idx = None;
                        if this.confirm_action.as_deref() == Some("row-dl-del") {
                            this.confirm_action = None;
                            this.confirm_task = None;
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "enter" | "space" => {
                        let Some(idx) = this.row_menu_idx.filter(|&x| x < len) else { return };
                        cx.stop_propagation();
                        match cmds_kb[idx] {
                            RowCmd::Mark => {
                                this.row_menu = None;
                                this.row_menu_idx = None;
                                if this.visible_index_for_key(&k_mark_kb).is_none() {
                                    return cx.notify();
                                }
                                this.mark(std::slice::from_ref(&k_mark_kb), !read, cx);
                            }
                            RowCmd::MarkOlder => {
                                this.row_menu = None;
                                this.row_menu_idx = None;
                                let Some(vix) = this.visible_index_for_key(&k_older_kb) else {
                                    return cx.notify();
                                };
                                let keys: Vec<String> = if oldest_first {
                                    (0..vix).map(|j| this.state_key_of(j)).collect()
                                } else {
                                    (vix + 1..this.visible.len()).map(|j| this.state_key_of(j)).collect()
                                };
                                let count = keys.len();
                                this.mark_with_undo(&keys, true, format!("Marked {count} {} read.", if count == 1 { "chapter" } else { "chapters" }), cx);
                            }
                            RowCmd::Bookmark => {
                                this.row_menu = None;
                                this.row_menu_idx = None;
                                if this.visible_index_for_key(&k_bm_kb).is_none() {
                                    return cx.notify();
                                }
                                this.edit(cx, |s| s.toggle_bookmark(&k_bm_kb));
                            }
                            RowCmd::CancelDl => {
                                crate::downloads::get(cx).update(cx, |d, cx| d.cancel_key(&cancel_sid_kb, &cancel_url_kb, cx));
                                this.row_menu = None;
                                this.row_menu_idx = None;
                            }
                            RowCmd::DeleteDl => {
                                if this.confirm_action.as_deref() != Some("row-dl-del") {
                                    this.arm_confirm("row-dl-del".into(), cx);
                                    return;
                                }
                                this.confirm_action = None;
                                this.confirm_task = None;
                                let Some(vix) = this.visible_index_for_key(&k_dl_kb) else {
                                    this.row_menu = None;
                                    this.row_menu_idx = None;
                                    return cx.notify();
                                };
                                let job = this.job(vix, cx);
                                this.row_menu = None;
                                this.row_menu_idx = None;
                                cx.spawn(async move |this, cx| {
                                    let (tx, rx) = futures::channel::oneshot::channel();
                                    crate::store::spawn_bg("dl-delete", move || {
                                        crate::downloads::delete(&job.source, &job.title, &job.chapter);
                                        let _ = tx.send(());
                                    });
                                    let _ = rx.await;
                                    let _ = this.update(cx, |this, cx| {
                                        crate::downloads::bump_disk_gen();
                                        this.store.update(cx, |_, cx| cx.notify());
                                        this.refresh_downloaded(cx);
                                    });
                                }).detach();
                            }
                            RowCmd::Download => {
                                this.row_menu_idx = None;
                                let Some(vix) = this.visible_index_for_key(&k_dl_kb) else {
                                    this.row_menu = None;
                                    return cx.notify();
                                };
                                this.download(vec![vix], cx);
                            }
                        }
                    }
                    _ => {}
                }
            }))
            .child(item("mark", if read { "icons/circle.svg" } else { "icons/check.svg" }, if read { "Mark as unread".into() } else { "Mark as read".into() }, false, RowCmd::Mark).on_click(cx.listener(move |this, _, _, cx| {
                this.row_menu = None;
                this.row_menu_idx = None;
                if this.visible_index_for_key(&k_mark).is_none() {
                    return cx.notify();
                }
                this.mark(std::slice::from_ref(&k_mark), !read, cx);
            })))
            .when(older > 0, |d| {
                d.child(item("mark-older", "icons/check.svg", format!("Mark the {older} before it as read"), false, RowCmd::MarkOlder).on_click(cx.listener(move |this, _, _, cx| {
                    this.row_menu = None;
                    this.row_menu_idx = None;
                    let Some(idx) = this.visible_index_for_key(&k_older) else {
                        return cx.notify();
                    };
                    let keys: Vec<String> = if oldest_first {
                        (0..idx).map(|j| this.state_key_of(j)).collect()
                    } else {
                        (idx + 1..this.visible.len()).map(|j| this.state_key_of(j)).collect()
                    };
                    let count = keys.len();
                    this.mark_with_undo(&keys, true, format!("Marked {count} {} read.", if count == 1 { "chapter" } else { "chapters" }), cx);
                })))
            })
            .child(item("bookmark", "icons/bookmark.svg", if bookmarked { "Remove bookmark".into() } else { "Bookmark".into() }, false, RowCmd::Bookmark).on_click(cx.listener(move |this, _, _, cx| {
                this.row_menu = None;
                this.row_menu_idx = None;
                if this.visible_index_for_key(&k_bm).is_none() {
                    return cx.notify();
                }
                this.edit(cx, |s| s.toggle_bookmark(&k_bm));
            })))
            .map(|d| {
                if has_job {
                    let (cancel_sid, cancel_url) = (sid.clone(), url.clone());
                    d.child(item("cancel-download", "icons/close.svg", "Cancel download".into(), false, RowCmd::CancelDl).on_click(cx.listener(move |this, _, _, cx| {
                        crate::downloads::get(cx).update(cx, |d, cx| d.cancel_key(&cancel_sid, &cancel_url, cx));
                        this.row_menu = None;
                        this.row_menu_idx = None;
                    })))
                } else if is_dl {
                    let k_del = k_dl.clone();
                    let del_el = if armed_del {
                        crate::ui::context_menu_item_armed("delete-download", Some("icons/trash.svg"), crate::ui::confirm_label("delete"))
                    } else {
                        item("delete-download", "icons/trash.svg", "Delete download".into(), true, RowCmd::DeleteDl)
                    };
                    d.child(div().h(px(1.)).my(u(4.)).bg(rgb(theme::rule())))
                        .child(del_el.on_click(cx.listener(move |this, _, _, cx| {
                            if this.confirm_action.as_deref() != Some("row-dl-del") {
                                this.arm_confirm("row-dl-del".into(), cx);
                                return;
                            }
                            this.confirm_action = None;
                            this.confirm_task = None;
                            let Some(idx) = this.visible_index_for_key(&k_del) else {
                                this.row_menu = None;
                                this.row_menu_idx = None;
                                return cx.notify();
                            };
                            let job = this.job(idx, cx);
                            this.row_menu = None;
                            this.row_menu_idx = None;
                            cx.spawn(async move |this, cx| {
                                let (tx, rx) = futures::channel::oneshot::channel();
                                crate::store::spawn_bg("dl-delete", move || {
                                    crate::downloads::delete(&job.source, &job.title, &job.chapter);
                                    let _ = tx.send(());
                                });
                                let _ = rx.await;
                                let _ = this.update(cx, |this, cx| {
                                    crate::downloads::bump_disk_gen();
                                    this.store.update(cx, |_, cx| cx.notify());
                                    this.refresh_downloaded(cx);
                                });
                            }).detach();
                        })))
                } else if can_dl {
                    d.child(item("download", "icons/download.svg", "Download".into(), false, RowCmd::Download).on_click(cx.listener(move |this, _, _, cx| {
                        this.row_menu_idx = None;
                        let Some(idx) = this.visible_index_for_key(&k_dl) else {
                            this.row_menu = None;
                            return cx.notify();
                        };
                        this.download(vec![idx], cx);
                    })))
                } else {
                    d
                }
            })
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.row_menu = None;
                this.row_menu_idx = None;
                this.row_menu_pending_focus = false;
                if this.confirm_action.as_deref() == Some("row-dl-del") {
                    this.confirm_action = None;
                    this.confirm_task = None;
                }
                cx.notify();
            }));
        Some(gpui::deferred(gpui::anchored().position(at).snap_to_window_with_margin(u(8.)).child(menu)).with_priority(2).into_any_element())
    }

    pub(super) fn read(&mut self, index: usize, page: usize, cx: &mut Context<Self>) {
        let page = if page > 0 {
            page
        } else {
            let preserve = self.store.read(cx).prefs().preserve_position_on_read;
            match self.visible.get(index) {
                Some(ch) => self.store.read(cx).get(&self.source.id, self.url()).map_or(0, |s| {
                    let k = s.chapter_key_for_list(&self.chapters, ch);
                    s.resume_page_with(k.as_ref(), preserve)
                }),
                None => 0,
            }
        };
        cx.emit(MangaEvent::Read { chapters: self.visible.clone(), index, page });
    }

    pub(super) fn url(&self) -> &str {
        self.manga["url"].as_str().unwrap_or_default()
    }

    pub(super) fn text(&self, key: &str) -> Option<SharedString> {
        self.manga[key].as_str().filter(|s| !s.is_empty()).map(|s| s.to_string().into())
    }

    pub(super) fn item(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        match self.items.get(ix).copied() {
            Some(Item::Hero) => self.hero(cx),
            Some(Item::Bar) => self.bar(cx),
            Some(Item::Header) => {
                let r_hdr = crate::design::resolved();
                let card_row = r_hdr.row_card_style;
                let left_pad = if r_hdr.row_status_rail || card_row { 12. } else { 4. };
                let right_pad = if card_row { 10. } else { 4. };
                div()
                    .w_full()
                    .px(u(PAD))
                    .pt(u(14.))
                    .child(
                        div()
                            .w_full()
                            .when(self.expanded, |d| d.max_w(u(1040.)).mx_auto())
                            .child(
                                mono(div())
                                    .w_full()
                                    .text_size(u(11.))
                                    .text_color(rgb(theme::faint()))
                                    .flex()
                                    .items_center()
                                    .py_2()
                                    .pl(u(left_pad))
                                    .pr(u(right_pad))
                                    .gap_3()
                                    .border_b_1()
                                    .border_color(rgb(theme::line()))
                                    .when(self.select_mode, |d| d.child(div().flex_none().w(u(16.))))
                                    .child(div().flex_1().child("CHAPTER"))
                                    .child(div().flex_none().w(u(DATE_W)).text_right().child("DATE")),
                            ),
                    )
                    .into_any_element()
            }
            Some(Item::Row(r)) => {
                let i = self.rows[r];
                let ch = &self.visible[i];
                let ch_url = self.url_of(i);
                let chapter_numbers = self.store.read(cx).prefs().chapter_numbers;
                let name: SharedString = format_chapter_label(ch, chapter_numbers).into();
                let (rel_ts, date_fmt) = {
                    let p = self.store.read(cx).prefs();
                    (p.use_relative_timestamps(), p.date_format.clone())
                };
                let date = ch["dateUpload"]
                    .as_i64()
                    .filter(|ms| *ms > 0)
                    .map(|ms| format_date(ms, rel_ts, &date_fmt))
                    .unwrap_or_default();
                let raw_group = ch["scanlator"].as_str().unwrap_or("").trim();
                let clean_group = if raw_group.eq_ignore_ascii_case("unknown") { "" } else { raw_group };
                let base_group = match self.store.read(cx).prefs().scanlator_display.as_str() {
                    "compact" => String::new(),
                    "title" => clean_group.split_once("] ").map_or(clean_group, |(_, rest)| rest).to_string(),
                    _ => clean_group.to_string(),
                };
                let group = match ch["_sourceName"].as_str() {
                    Some(src) if !src.is_empty() && base_group.is_empty() => src.to_string(),
                    Some(src) if !src.is_empty() => format!("{src} · {base_group}"),
                    _ => base_group,
                };
                let read = self.read.get(i).copied().unwrap_or(false);
                let partial = self.partial.get(i).copied().flatten().filter(|p| !read && p.partial());
                let ch_key = self.state_key_of(i);
                let bookmarked = self.bookmarks.contains(&ch_key);
                let is_current = self
                    .store
                    .read(cx)
                    .get(&self.source.id, self.url())
                    .and_then(|s| s.progress.as_ref())
                    .is_some_and(|p| p.chapter_url == ch_key);
                let ch_sid = crate::store::effective_chapter_source(&self.source.id, ch);
                let can_dl = self.registry.read(cx).source_for_chapter(&self.source, ch).installed && !self.local && !self.is_downloaded(i) && !crate::downloads::get(cx).read(cx).has_job(ch_sid, &ch_url);
                let open = self.row_menu.as_ref().is_some_and(|(m, _)| m == &ch_key);
                let selecting = self.select_mode;
                let picked = selecting && self.selected_urls.contains(&ch_key);
                let accent = self.accent_color(cx);
                let accent_text = self.accent_text_color(cx);
                let selection = theme::mix(theme::panel_bg(), accent, 0.14);
                let quick_icon = |id: SharedString, icon: &'static str, tint: u32, tip: &'static str| {
                    div()
                        .id(id)
                        .size(u(24.))
                        .rounded(u(crate::design::resolved().radii.btn))
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|s| s.bg(rgb(theme::hover())))
                        .child(gpui::svg().path(icon).size(u(13.)).text_color(rgb(tint)))
                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.into())).into())
                };
                let r_design = crate::design::resolved();
                let dl_failed = matches!(
                    crate::downloads::get(cx).read(cx).state(ch_sid, &ch_url),
                    Some(crate::downloads::State::Failed(_))
                );
                // Locked Tab 6 Var B: 2px left accent rail ONLY on current/in-progress row (+ red on Failed). Zero dots.
                let rail = if dl_failed {
                    crate::ui::RowRail::Failed
                } else if is_current || partial.is_some() {
                    crate::ui::RowRail::Active
                } else {
                    crate::ui::RowRail::None
                };
                let card_row = r_design.row_card_style;
                let row_grp: SharedString = SharedString::from(format!("ch-row-{i}"));
                let rest_bg = if dl_failed {
                    Some(theme::danger_wash())
                } else if card_row {
                    Some(theme::surface())
                } else {
                    None
                };
                let hover_bg = if picked {
                    selection
                } else if dl_failed {
                    theme::danger_wash()
                } else if card_row {
                    theme::hover()
                } else {
                    theme::surface()
                };
                let row_el = div()
                    .id(("chapter", i))
                    .relative()
                    .group(row_grp.clone())
                    .when(open, |d| d.bg(rgb(theme::surface())))
                    .when(picked, |d| d.bg(rgb(selection)))
                    .when(card_row, |d| d.mb(u(6.)).rounded(u(r_design.radii.card)))
                    .when(!open && !picked, |d| d.when_some(rest_bg, |d, bg| d.bg(rgb(bg))))
                    .w_full()
                    .flex()
                    .items_start()
                    .py(u(9.))
                    .pl(u(if r_design.row_status_rail || card_row { 12. } else { 4. }))
                    .pr(u(if card_row { 10. } else { 4. }))
                    .when(!card_row, |d| d.border_b_1().border_color(rgb(if r_design.row_hairline_rule { theme::rule() } else { theme::border() })))
                    .hover(move |s| s.bg(rgb(hover_bg)))
                    .cursor_pointer()
                    .gap_3();
                div()
                    .w_full()
                    .px(u(PAD))
                    .child(
                        div()
                            .w_full()
                            .when(self.expanded, |d| d.max_w(u(1040.)).mx_auto())
                            .child(
                        if card_row {
                            crate::ui::apply_row_rail(
                                crate::ui::apply_surface_rim(row_el, &r_design, r_design.radii.card),
                                rail,
                                &r_design,
                            )
                        } else {
                            crate::ui::apply_row_rail(row_el, rail, &r_design)
                        }
                            .when(selecting, |d| {
                                d.child(div().flex_none().pt(u(2.)).child(crate::ui::checkbox(picked, crate::ui::ControlState::Normal)))
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(u(6.))
                                            .when(bookmarked, |d| d.child(gpui::svg().path("icons/bookmark.svg").flex_none().size(u(12.)).text_color(rgb(accent))))
                                            .child(div().min_w_0().truncate().font_family(crate::fonts::sans()).text_size(u(13.5)).font_weight(FontWeight::MEDIUM).text_color(rgb(if dl_failed { theme::danger_text() } else if read { theme::faint() } else { theme::text() })).child(name)),
                                    )
                                    .when(!group.is_empty(), |d| d.child(div().truncate().text_size(u(12.)).text_color(rgb(theme::faint())).child(group)))
                                    .when_some(partial, |d, p| {
                                        let pct = ((p.fraction() * 100.).round() as usize).clamp(1, 99);
                                        d.child(
                                            div()
                                                .mt(u(4.))
                                                .flex()
                                                .items_center()
                                                .gap(u(8.))
                                                .child(div().w(u(84.)).child(crate::ui::progress_bar(p.fraction(), accent)))
                                                .child(
                                                    div()
                                                        .font_family(crate::fonts::sans())
                                                        .text_size(u(12.))
                                                        .text_color(rgb(theme::faint()))
                                                        .flex()
                                                        .items_center()
                                                        .gap(u(4.))
                                                        .child(format!("Page {} of {} •", p.page + 1, p.pages))
                                                        .child(div().text_color(rgb(accent_text)).child(format!("{pct}%"))),
                                                ),
                                        )
                                    }),
                            )
                            .map(|d| {
                                let dl_badge = self.download_badge(i, cx);
                                let has_dl_badge = dl_badge.is_some();
                                let q_bg = if picked { selection } else if dl_failed { theme::danger_wash() } else if card_row { theme::hover() } else { theme::surface() };
                                let fade_bg = gpui::linear_gradient(
                                    90.,
                                    gpui::linear_color_stop(theme::with_alpha(q_bg, 0), 0.),
                                    gpui::linear_color_stop(rgb(q_bg), 0.34),
                                );
                                let q_actions = (!selecting).then(|| {
                                    div()
                                        .absolute()
                                        .right(u(0.))
                                        .top_0()
                                        .bottom_0()
                                        .flex()
                                        .items_center()
                                        .when(!has_dl_badge, |q| q.pl(u(28.)).pr(u(2.)).bg(fade_bg))
                                        .when(has_dl_badge, |q| q.bg(rgb(q_bg)))
                                        .invisible()
                                        .when(open, |q| q.visible())
                                        .group_hover(row_grp, |s| s.visible())
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(u(2.))
                                                .py(u(2.))
                                                .child(
                                                    quick_icon(
                                                        format!("q-read-{i}").into(),
                                                        "icons/check.svg",
                                                        if read { accent } else { theme::muted() },
                                                        if read { "Mark as unread" } else { "Mark as read" },
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        let key = this.state_key_of(i);
                                                        this.mark(&[key], !read, cx);
                                                    })),
                                                )
                                                .child(
                                                    quick_icon(
                                                        format!("q-bm-{i}").into(),
                                                        "icons/bookmark.svg",
                                                        if bookmarked { accent } else { theme::muted() },
                                                        if bookmarked { "Remove bookmark" } else { "Bookmark" },
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        let key = this.state_key_of(i);
                                                        this.edit(cx, |s| s.toggle_bookmark(&key));
                                                    })),
                                                )
                                                .when(can_dl && !has_dl_badge, |q| {
                                                    q.child(
                                                        quick_icon(format!("q-dl-{i}").into(), "icons/download.svg", accent_text, "Download").on_click(
                                                            cx.listener(move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                this.download(vec![i], cx);
                                                            }),
                                                        ),
                                                    )
                                                })
                                                .child(
                                                    div()
                                                        .id(("more", i))
                                                        .flex_none()
                                                        .w(u(24.))
                                                        .h(u(24.))
                                                        .rounded(u(r_design.radii.btn))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .text_color(rgb(theme::muted()))
                                                        .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
                                                        .child(
                                                            gpui::svg()
                                                                .path("icons/more.svg")
                                                                .flex_none()
                                                                .size(u(14.))
                                                                .text_color(rgb(theme::muted())),
                                                        )
                                                        .on_click(cx.listener({
                                                            let row_key_more = ch_key.clone();
                                                            move |this, ev: &gpui::ClickEvent, _, cx| {
                                                                if this.select_mode {
                                                                    return;
                                                                }
                                                                cx.stop_propagation();
                                                                if this.visible_index_for_key(&row_key_more).is_none() {
                                                                    this.row_menu = None;
                                                                    this.row_menu_scroll = None;
                                                                    this.row_menu_idx = None;
                                                                    return cx.notify();
                                                                }
                                                                if this.row_menu.as_ref().is_some_and(|(m, _)| m == &row_key_more) {
                                                                    this.row_menu = None;
                                                                    this.row_menu_scroll = None;
                                                                    this.row_menu_idx = None;
                                                                    this.row_menu_pending_focus = false;
                                                                } else {
                                                                    this.row_menu = Some((row_key_more.clone(), ev.position()));
                                                                    this.row_menu_scroll = Some(this.list.logical_scroll_top());
                                                                    this.row_menu_idx = None;
                                                                    this.row_menu_pending_focus = true;
                                                                }
                                                                cx.notify();
                                                            }
                                                        })),
                                                ),
                                        )
                                });
                                d.children(dl_badge.map(|b| div().flex_none().pt(u(0.)).child(b))).child(
                                    div()
                                        .relative()
                                        .flex_none()
                                        .w(u(DATE_W))
                                        .flex()
                                        .items_start()
                                        .justify_end()
                                        .child(mono(div()).pt(u(2.)).text_right().text_color(rgb(if read { theme::faint() } else { theme::muted() })).child(date))
                                        .children(q_actions),
                                )
                            })
                            .on_mouse_down(gpui::MouseButton::Right, cx.listener({
                                let row_key_ctx = ch_key.clone();
                                move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                    if !this.select_mode && this.visible_index_for_key(&row_key_ctx).is_some() {
                                        this.row_menu = Some((row_key_ctx.clone(), ev.position));
                                        this.row_menu_scroll = Some(this.list.logical_scroll_top());
                                        this.row_menu_idx = None;
                                        this.row_menu_pending_focus = true;
                                        cx.notify();
                                    }
                                }
                            }))
                            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                                if this.select_mode || ev.modifiers().shift {
                                    this.select_mode = true;
                                    this.toggle_chapter_selected(r, ev.modifiers().shift, cx);
                                } else {
                                    this.read(i, 0, cx);
                                }
                            })),
                            ),
                    )
                    .into_any_element()
            }
            Some(Item::Empty) => div()
                .w_full()
                .px(u(PAD))
                .child(
                    div()
                        .w_full()
                        .when(self.expanded, |d| d.max_w(u(1040.)).mx_auto())
                        .py_6()
                        .text_color(rgb(theme::muted()))
                        .child(if self.status.is_empty() { "No chapters match." } else { "" }),
                )
                .into_any_element(),
            None => div().into_any_element(),
        }
    }

    pub(super) fn bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let note = if self.visible.len() == self.chapters.len() {
            String::new()
        } else {
            format!("{} of {}", self.visible.len(), self.chapters.len())
        };
        let picker = (self.groups.len() > 1).then(|| self.scanlator_menu(&self.groups.clone(), cx));
        let (sort_mode, oldest_first, has_sort_override, global_mode, global_oldest) = {
            let p = self.store.read(cx).prefs();
            let (gm, ga) = (p.library_options.chapter_sort, p.chapters_oldest_first);
            if let Some((lm, la)) = self.local_sort {
                (lm, la, true, gm, ga)
            } else {
                let (m, a, o) = p.library_options.effective_chapter_sort(gm, ga, &self.source.id, self.url());
                (m, a, o, gm, ga)
            }
        };
        let sort_lbl = match sort_mode {
            1 => "Number",
            2 => "Date",
            3 => "Name",
            _ => "Source",
        };
        let r_ch = crate::design::resolved();
        let skey_sort = crate::store::LibraryOptions::series_key(&self.source.id, self.url());
        let sort_dropdown = self.ch_sort_menu.then(|| {
            let row = |id: &'static str, lbl: &'static str, mode: u8| {
                let on = sort_mode == mode;
                let sk = skey_sort.clone();
                div()
                    .id(id)
                    .px(u(12.))
                    .py(u(7.))
                    .rounded(u(r_ch.radii.btn))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(u(10.))
                    .text_size(u(12.5))
                    .cursor_pointer()
                    .when(on, |d| d.bg(theme::wash_rgba(theme::accent())).text_color(rgb(theme::accent_text())))
                    .hover(|s| s.bg(rgb(theme::hover())))
                    .child(lbl)
                    .when(on, |d| d.child(crate::check(12., theme::accent_text())))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.local {
                            this.local_sort = Some((mode, oldest_first));
                        } else {
                            let sk = sk.clone();
                            this.store.update(cx, |s, cx| {
                                s.edit_prefs(cx, |p| {
                                    if (mode, oldest_first) == (global_mode, global_oldest) {
                                        p.library_options.series_chapter_sorts.remove(&sk);
                                    } else {
                                        p.library_options.series_chapter_sorts.insert(sk, (mode, oldest_first));
                                    }
                                });
                            });
                        }
                        this.ch_sort_menu = false;
                        this.changed(cx);
                        this.list.remeasure();
                    }))
            };
            let sk_reset = skey_sort.clone();
            let panel = crate::ui::apply_overlay_rim_stateful(
                div()
                    .id("ch-sort-menu")
                    .occlude()
                    .w(u(200.))
                    .p(u(5.))
                    .rounded(u(r_ch.radii.ctrl))
                    .bg(rgb(theme::surface()))
                    .shadow_lg(),
                &r_ch,
            )
            .child(row("ch-sort-src", "Source order", 0))
            .child(row("ch-sort-num", "Number", 1))
            .child(row("ch-sort-date", "Upload date", 2))
            .child(row("ch-sort-name", "Name", 3))
            .when(!self.local, |d| {
                d.child(div().h(px(1.)).my(u(4.)).bg(rgb(theme::rule())))
                    .when(has_sort_override, |d| {
                        d.child(
                            div()
                                .id("ch-sort-global-reset")
                                .px(u(12.))
                                .py(u(7.))
                                .rounded(u(r_ch.radii.btn))
                                .text_size(u(12.))
                                .text_color(rgb(theme::muted()))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
                                .child("Use global default")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let sk = sk_reset.clone();
                                    this.store.update(cx, |s, cx| {
                                        s.edit_prefs(cx, |p| {
                                            p.library_options.series_chapter_sorts.remove(&sk);
                                        });
                                    });
                                    this.ch_sort_menu = false;
                                    this.changed(cx);
                                    this.list.remeasure();
                                })),
                        )
                    })
                    .child({
                        let ov_count = self.store.read(cx).prefs().library_options.series_chapter_sorts.len();
                        let apply_armed = self.confirm_action.as_deref() == Some("ch-sort-apply-all");
                        let lbl = if apply_armed {
                            if ov_count > 0 {
                                format!("Confirm? (clears {ov_count} overrides)")
                            } else {
                                "Confirm apply to all?".into()
                            }
                        } else {
                            "Apply to all series".into()
                        };
                        div()
                            .id("ch-sort-apply-all")
                            .px(u(12.))
                            .py(u(7.))
                            .rounded(u(r_ch.radii.btn))
                            .text_size(u(12.))
                            .text_color(rgb(if apply_armed { theme::danger_text() } else { theme::muted() }))
                            .when(apply_armed, |d| d.bg(theme::wash_rgba(theme::danger())))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
                            .child(lbl)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.confirm_action.as_deref() != Some("ch-sort-apply-all") {
                                    this.arm_confirm("ch-sort-apply-all".into(), cx);
                                    return;
                                }
                                this.confirm_action = None;
                                this.confirm_task = None;
                                this.store.update(cx, |s, cx| {
                                    s.edit_prefs(cx, |p| {
                                        p.library_options.chapter_sort = sort_mode;
                                        p.chapters_oldest_first = oldest_first;
                                        p.library_options.series_chapter_sorts.clear();
                                    });
                                });
                                this.ch_sort_menu = false;
                                this.changed(cx);
                                this.list.remeasure();
                            }))
                    })
            })
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.ch_sort_menu = false;
                if this.confirm_action.as_deref() == Some("ch-sort-apply-all") {
                    this.confirm_action = None;
                    this.confirm_task = None;
                }
                this.ch_sort_closed = Some(std::time::Instant::now());
                cx.notify();
            }));
            below_button(panel, 32., 2)
        });
        let sort_key_btn = div()
            .relative()
            .child(
                div()
                    .id("sort-chapters-key")
                    .h(u(crate::ui::COMPACT_H))
                    .px(u(8.))
                    .gap(u(4.))
                    .rounded(u(crate::ui::button_radius(&r_ch, crate::ui::COMPACT_H)))
                    .when(r_ch.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                        d.border_1().border_color(crate::ui::control_border_color(&r_ch))
                    })
                    .bg(if has_sort_override { theme::wash_rgba(theme::accent()) } else { rgb(theme::surface()) })
                    .flex()
                    .items_center()
                    .text_size(u(12.))
                    .text_color(rgb(if has_sort_override { theme::accent_text() } else { theme::body() }))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::hover())))
                    .child(sort_lbl)
                    .child(gpui::svg().path("icons/chevron.svg").flex_none().size(u(10.)).text_color(rgb(theme::muted())))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let just_closed = this.ch_sort_closed.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(300));
                        let next = !this.ch_sort_menu && !just_closed;
                        this.close_popovers();
                        this.ch_sort_menu = next;
                        cx.notify();
                    })),
            )
            .children(sort_dropdown);
        let skey_dir = skey_sort.clone();
        let sort_dir_btn = div()
            .id("sort-chapters")
            .h(u(crate::ui::COMPACT_H))
            .px(u(8.))
            .rounded(u(crate::ui::button_radius(&r_ch, crate::ui::COMPACT_H)))
            .when(r_ch.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(crate::ui::control_border_color(&r_ch))
            })
            .bg(rgb(theme::surface()))
            .flex()
            .items_center()
            .text_size(u(12.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::hover())))
            .gap(u(4.))
            .child(if sort_mode == 3 {
                if oldest_first { "A-Z" } else { "Z-A" }
            } else if oldest_first {
                "Asc"
            } else {
                "Desc"
            })
            .when(sort_mode != 3, |d| {
                d.child(crate::ui::chevron_icon(
                    10.,
                    theme::body(),
                    if oldest_first { crate::ui::ChevronDir::Up } else { crate::ui::ChevronDir::Down },
                ))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                let next_asc = !oldest_first;
                if this.local {
                    this.local_sort = Some((sort_mode, next_asc));
                } else {
                    let sk = skey_dir.clone();
                    this.store.update(cx, |s, cx| {
                        s.edit_prefs(cx, |p| {
                            if (sort_mode, next_asc) == (global_mode, global_oldest) {
                                p.library_options.series_chapter_sorts.remove(&sk);
                            } else {
                                p.library_options.series_chapter_sorts.insert(sk, (sort_mode, next_asc));
                            }
                        });
                    });
                }
                this.changed(cx);
                this.list.remeasure();
            }));
        let sort = div().flex().items_center().gap(u(4.)).child(sort_key_btn).child(sort_dir_btn);
        let show_hidden_pill = (!self.hidden.is_empty() && self.scan_include.is_empty()).then(|| {
            let n = self.hidden.len();
            crate::ui::action_button_compact(
                "ch-show-all-scans",
                format!("Show all ({n} hidden)"),
                crate::ui::ButtonTone::AccentText,
            )
            .on_click(cx.listener(|this, _, _, cx| this.toggle_scanlator(None, cx)))
        });
        let select_btn = (!self.visible.is_empty()).then(|| {
            crate::ui::action_button_compact(
                "ch-select-toggle",
                if self.select_mode { "Done" } else { "Select" },
                if self.select_mode { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary },
            )
            .px(u(8.))
            .on_click(cx.listener(|this, _, _, cx| {
                    if this.select_mode {
                        this.clear_chapter_selection(cx);
                    } else {
                        this.select_mode = true;
                        cx.notify();
                    }
                }))
        });
        let accent = self.accent_color(cx);
        let accent_text = self.accent_text_color(cx);
        let prefs = self.store.read(cx).prefs();
        let numbers = prefs.chapter_numbers;
        let saved_default = (self.ch_filter == ChapterFilter::All && (prefs.chapter_filter.is_empty() || prefs.chapter_filter == "All"))
            || self.ch_filter.label() == prefs.chapter_filter;
        let filter_dirty = self.ch_filter != ChapterFilter::All || (!prefs.chapter_filter.is_empty() && prefs.chapter_filter != "All");
        let opts_open = self.ch_opts_open;
        let opts_dropdown = opts_open.then(|| {
            let panel = crate::ui::apply_overlay_rim_stateful(
                div()
                    .id("ch-options-menu")
                    .occlude()
                    .w(u(220.))
                    .p(u(6.))
                    .flex()
                    .flex_col()
                    .gap(u(4.))
                    .rounded(u(r_ch.radii.ctrl))
                    .bg(rgb(theme::surface()))
                    .shadow_lg(),
                &r_ch,
            )
            .child(mono(div()).px(u(6.)).pt(u(2.)).text_size(u(10.)).text_color(rgb(theme::faint())).child("CHAPTER LABEL"))
            .child(
                div().px(u(4.)).flex().flex_wrap().gap(u(4.)).children([(false, "Source title"), (true, "Ch. number")].map(|(value, label)| {
                    crate::ui::filter_chip_compact(label, label, value == numbers)
                        .px(u(8.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.chapter_numbers = value));
                            this.changed(cx);
                        }))
                })),
            )
            .child(div().h(px(1.)).my(u(4.)).bg(rgb(theme::rule())))
            .child(
                crate::ui::action_button_compact("ch-default", "Set default filter (all series)", if saved_default { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary })
                    .w_full()
                    .justify_center()
                    .on_click(cx.listener(|this, _, _, cx| {
                        let stored = if this.ch_filter == ChapterFilter::All { "" } else { this.ch_filter.label() };
                        this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.chapter_filter = stored.into()));
                        this.ch_opts_open = false;
                        this.changed(cx);
                    })),
            )
            .when(filter_dirty, |d| {
                d.child(
                    crate::ui::action_button_compact("ch-opts-reset", "Reset filter & default", crate::ui::ButtonTone::Ghost)
                        .w_full()
                        .justify_center()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ch_filter = ChapterFilter::All;
                            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.chapter_filter.clear()));
                            this.ch_opts_open = false;
                            this.changed(cx);
                        })),
                )
            })
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.ch_opts_open = false;
                this.ch_opts_closed = Some(std::time::Instant::now());
                cx.notify();
            }));
            below_button(panel, 32., 2)
        });
        let opts_btn = div()
            .relative()
            .flex_none()
            .child(
                crate::ui::action_button_compact("ch-options-btn", "Options", if opts_open { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary })
                    .px(u(8.))
                    .child(gpui::svg().path("icons/chevron.svg").size(u(11.)).text_color(rgb(if opts_open { theme::accent_text() } else { theme::body() })))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let just_closed = this.ch_opts_closed.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(300));
                        let next = !this.ch_opts_open && !just_closed;
                        this.close_popovers();
                        this.ch_opts_open = next;
                        cx.notify();
                    })),
            )
            .children(opts_dropdown);
        let filter_chips = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(6.))
            .children(ChapterFilter::ALL.into_iter().filter(|f| !self.local || *f != ChapterFilter::Downloaded).map(|f| {
                let on = self.ch_filter == f;
                crate::ui::filter_chip_compact(SharedString::from(format!("chf-{}", f.label())), f.label(), on)
                    .when(on, |d| d.bg(theme::wash_rgba(accent)).text_color(rgb(accent_text)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.ch_filter = f;
                        this.changed(cx);
                    }))
            }))
            .when(filter_dirty, |d| {
                d.child(
                    crate::ui::action_button_compact("ch-reset", "Reset", crate::ui::ButtonTone::Ghost)
                        .px(u(8.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ch_filter = ChapterFilter::All;
                            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.chapter_filter.clear()));
                            this.changed(cx);
                        })),
                )
            })
            .children(show_hidden_pill)
            .when(!note.is_empty(), |d| {
                d.child(
                    div()
                        .ml_auto()
                        .flex_none()
                        .font_family(crate::fonts::sans())
                        .text_size(u(12.))
                        .text_color(rgb(theme::faint()))
                        .child(note.clone()),
                )
            });
        let mut header_actions = Vec::new();
        if let Some(el) = select_btn {
            header_actions.push(el.into_any_element());
        }
        header_actions.push(sort.into_any_element());
        header_actions.push(opts_btn.into_any_element());
        // Locked C18: ONE aligned `items_center().justify_between()` row across both 440px side panel and expanded 1040px sheet.
        let ch_header = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(u(6.))
            .pb(u(4.))
            .when(crate::design::resolved().families.headers == crate::design::Variant::D, |d| {
                d.border_b_1().border_color(rgb(theme::rule())).pb(u(8.))
            })
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_baseline()
                    .gap(u(6.))
                    .child(
                        div()
                            .font_family(crate::fonts::display())
                            .font_weight(FontWeight::EXTRA_BOLD)
                            .text_size(u(if self.expanded { 28. } else { 22. }))
                            .line_height(u(if self.expanded { 30. } else { 24. }))
                            .text_color(rgb(theme::text()))
                            .child("CHAPTERS"),
                    )
                    .child(
                        div()
                            .font_family(crate::fonts::sans())
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(u(13.))
                            .text_color(rgb(theme::muted()))
                            .child(if self.rows.len() != self.chapters.len() {
                                format!("{} / {}", crate::stats::fmt_num(self.rows.len() as u64), crate::stats::fmt_num(self.chapters.len() as u64))
                            } else {
                                crate::stats::fmt_num(self.chapters.len() as u64)
                            }),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(u(4.))
                    .children(header_actions),
            );
        div()
            .w_full()
            .px(u(PAD))
            .pt(u(14.))
            .border_t_1()
            .border_color(rgb(theme::rule()))
            .child(
                div()
                    .w_full()
                    .when(self.expanded, |d| d.max_w(u(1040.)).mx_auto())
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .child(ch_header)
                    .child(div().w_full().flex().items_center().gap(u(8.)).child(div().flex_1().min_w_0().child(self.search.clone())).children(picker))
                    .child(filter_chips),
            )
            .into_any_element()
    }

    fn scanlator_menu(&mut self, groups: &[(String, usize)], cx: &mut Context<Self>) -> AnyElement {
        let inc_n = self.scan_include.len();
        let exc_n = self.hidden.len();
        let label = match (inc_n, exc_n) {
            (0, 0) => "All scanlators".to_string(),
            (i, 0) => format!("{i} included"),
            (0, e) => format!("{e} excluded"),
            (i, e) => format!("+{i} / -{e}"),
        };
        let scan_active = inc_n > 0 || exc_n > 0;
        let r_scan = crate::design::resolved();
        let button = div()
            .id("scanlators")
            .h(u(crate::ui::CTRL_H))
            .max_w(u(280.))
            .px(u(14.))
            .rounded(u(crate::ui::button_radius(&r_scan, crate::ui::CTRL_H)))
            .when(scan_active, |d| {
                d.bg(theme::wash_rgba(self.accent_color(cx)))
                    .when(r_scan.allows_colored_outer_ring, |d| {
                        d.border_1().border_color(theme::with_alpha(
                            self.accent_color(cx),
                            (r_scan.max_accent_border_alpha * 255.).round() as u8,
                        ))
                    })
            })
            .when(!scan_active && r_scan.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(crate::ui::control_border_color(&r_scan))
            })
            .flex()
            .items_center()
            .gap(u(8.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::hover())))
            .child(div().min_w_0().truncate().text_size(u(13.)).child(label))
            .child(
                gpui::svg()
                    .path("icons/chevron.svg")
                    .flex_none()
                    .size(u(12.))
                    .text_color(rgb(theme::faint())),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                let just_closed = this.menu_closed.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(300));
                let next = !this.menu && !just_closed;
                this.close_popovers();
                this.menu = next;
                cx.notify();
            }));
        let fill_color = self.accent_color(cx);
        let fill_fg = theme::on(fill_color);
        let sq = self.scan_search.read(cx).text.trim().to_lowercase();
        let r_sc = crate::design::resolved();
        let row = |id: SharedString, state: i8, name: String, count: Option<usize>| {
            div()
                .id(id)
                .px(u(14.))
                .py(u(8.))
                .flex()
                .items_center()
                .gap(u(10.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::hover())))
                .child(
                    div()
                        .flex_none()
                        .size(u(16.))
                        .rounded(u(r_sc.radii.badge))
                        .when(r_sc.edge_style != crate::design::EdgeStyle::SolidFill, |d| d.border_1())
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(u(11.))
                        .font_weight(FontWeight::BOLD)
                        .when(state > 0, |d| d.bg(rgb(fill_color)).when(r_sc.edge_style != crate::design::EdgeStyle::SolidFill, |d| d.border_color(theme::rim())).child(crate::ui::plus_icon(9., fill_fg)))
                        .when(state < 0, |d| d.bg(theme::wash_rgba(theme::danger())).when(r_sc.edge_style != crate::design::EdgeStyle::SolidFill, |d| d.border_color(theme::rim())).child(crate::ui::minus_icon(9., theme::danger_text())))
                        .when(state == 0, |d| d.when(r_sc.edge_style != crate::design::EdgeStyle::SolidFill, |d| d.border_color(rgb(theme::line())))),
                )
                .child(div().flex_1().min_w_0().truncate().text_size(u(13.)).child(name))
                .children(count.map(|n| mono(div()).text_color(rgb(theme::faint())).child(n.to_string())))
        };
        let header_row = div()
            .flex_none()
            .px(u(12.))
            .py(u(6.))
            .flex()
            .items_center()
            .justify_between()
            .gap(u(8.))
            .border_b_1()
            .border_color(rgb(theme::rule()))
            .child(div().text_size(u(11.)).text_color(rgb(theme::muted())).child("Click: Include, then Exclude, then Off"))
            .child(
                div()
                    .id("sc-clear")
                    .px(u(6.))
                    .py(u(2.))
                    .rounded(u(crate::design::resolved().radii.btn))
                    .text_size(u(11.))
                    .text_color(rgb(theme::accent_text()))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::hover())))
                    .child("Show all")
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_scanlator(None, cx))),
            );
        let search_row = (groups.len() > 5).then(|| div().flex_none().px(u(10.)).py(u(6.)).child(self.scan_search.clone()));
        let mut items: Vec<AnyElement> = Vec::new();
        for (i, (g, n)) in groups.iter().enumerate() {
            if !sq.is_empty() && !g.to_lowercase().contains(&sq) {
                continue;
            }
            let name = g.clone();
            let state = if self.scan_include.contains(g) {
                1
            } else if self.hidden.contains(g) {
                -1
            } else {
                0
            };
            items.push(
                row(format!("sc-{i}").into(), state, g.clone(), Some(*n))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_scanlator(Some(name.clone()), cx)))
                    .into_any_element(),
            );
        }
        let r_sl = crate::design::resolved();
        let sc_gutter = crate::ui::dynamic_scroll_gutter(f32::from(self.scan_scroll.max_offset().y));
        let panel = crate::ui::apply_overlay_rim_stateful(
            div()
                .id("scanlator-list")
                .w(u(280.))
                .max_h(u(360.))
                .flex()
                .flex_col()
                .overflow_hidden()
                .py(u(6.))
                .rounded(u(r_sl.radii.ctrl))
                .bg(rgb(theme::surface()))
                .shadow_lg()
                .occlude(),
            &r_sl,
        )
            .child(header_row)
            .children(search_row)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("scanlator-list-scroll")
                            .track_scroll(&self.scan_scroll)
                            .max_h(u(280.))
                            .overflow_y_scroll()
                            .pr(u(sc_gutter))
                            .children(items),
                    )
                    .child(scrollbar("manga-scans", self.scan_scroll.clone())),
            )
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.menu = false;
                this.menu_closed = Some(std::time::Instant::now());
                cx.notify();
            }));
        div().flex_none().relative().child(button).when(self.menu, |d| d.child(below_button(panel, 38., 2))).into_any_element()
    }

}

/// Formats a chapter row title, preserving subtitles when `chapter_numbers` is enabled (`keepSub=on`).
pub(super) fn format_chapter_label(ch: &Value, chapter_numbers: bool) -> String {
    let raw = ch["name"].as_str().unwrap_or("Chapter").trim();
    if !chapter_numbers {
        return if raw.is_empty() { "Chapter".into() } else { raw.to_string() };
    }
    let Some(num) = crate::chapter_num::chapter_number(ch) else {
        return if raw.is_empty() { "Chapter".into() } else { raw.to_string() };
    };
    let head = format!("Ch. {num}");
    let sub = raw
        .split_once(" - ")
        .or_else(|| raw.split_once(": "))
        .or_else(|| raw.split_once(" — "))
        .or_else(|| raw.split_once(" – "))
        .or_else(|| raw.split_once(" · "))
        .map(|(_, rest)| rest.trim())
        .filter(|s| !s.is_empty());
    match sub {
        Some(rest) if !rest.eq_ignore_ascii_case(&num.to_string()) => format!("{head} · {rest}"),
        _ => head,
    }
}

/// Shortens chapter names for compact pill buttons while tooltips keep the full title.
pub(crate) fn short_chapter_label(name: &str) -> String {
    let trimmed = name.trim();
    let rest = trimmed
        .strip_prefix("Chapter ")
        .or_else(|| trimmed.strip_prefix("chapter "))
        .or_else(|| trimmed.strip_prefix("Ch. "))
        .or_else(|| trimmed.strip_prefix("ch. "));
    let Some(rest) = rest else {
        return trimmed.to_string();
    };
    let head = rest
        .split_once(" - ")
        .or_else(|| rest.split_once(": "))
        .or_else(|| rest.split_once(" — "))
        .map_or(rest, |(n, _)| n)
        .trim();
    if head.is_empty() {
        trimmed.to_string()
    } else {
        format!("Ch. {head}")
    }
}

pub(super) fn dl_has(states: &std::collections::HashMap<crate::downloads::JobKey, crate::downloads::State>, source_id: &str, url: &str) -> bool {
    states.contains_key(&(source_id.to_owned(), url.to_owned()))
}

pub(super) fn scan_downloaded_chapters(
    base: &Source,
    registry: &crate::registry::Registry,
    title: &str,
    chapters: &[Value],
) -> std::collections::HashSet<(String, String)> {
    let mut cache: std::collections::HashMap<String, (std::collections::HashSet<String>, usize)> =
        std::collections::HashMap::new();
    let mut out = std::collections::HashSet::new();
    if base.id == crate::local::SOURCE_ID {
        return out;
    }
    cache.insert(
        base.id.clone(),
        (crate::downloads::downloaded(base, title), crate::downloads::chapter_budget_for(base, title)),
    );
    for ch in chapters {
        let src = registry.source_for_chapter(base, ch);
        let (files, budget) = cache
            .entry(src.id.clone())
            .or_insert_with(|| (crate::downloads::downloaded(&src, title), crate::downloads::chapter_budget_for(&src, title)));
        if crate::downloads::contains_chapter(files, *budget, ch) {
            out.insert((src.id, crate::downloads::chapter_name(ch)));
        }
    }
    out
}

/// Parses smart chapter range expressions such as `"1-10, 15, 20-, -3"`.
pub(super) fn parse_chapter_ranges(input: &str) -> Result<Vec<(f64, f64)>, String> {
    let mut out = Vec::new();
    let parse_num = |s: &str| -> Result<f64, String> {
        let t = s.trim();
        let valid_decimal = !t.is_empty()
            && t.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            && t.bytes().filter(|&b| b == b'.').count() <= 1
            && t.bytes().any(|b| b.is_ascii_digit());
        if !valid_decimal {
            return Err(format!("Invalid chapter number \"{t}\". Try e.g. 1-10, 15, 20-."));
        }
        let v = t
            .parse::<f64>()
            .map_err(|_| format!("Invalid chapter number \"{t}\". Try e.g. 1-10, 15, 20-."))?;
        if !v.is_finite() {
            return Err("Chapter numbers must be finite.".into());
        }
        Ok(v)
    };
    for raw in input.split(',') {
        let tok = raw.trim().replace(['–', '—'], "-");
        if tok.is_empty() {
            continue;
        }
        if let Some((lhs, rhs)) = tok.split_once('-') {
            let (l, r) = (lhs.trim(), rhs.trim());
            match (l.is_empty(), r.is_empty()) {
                (true, true) => return Err("Use numbers like 1-10, 15, 20-.".into()),
                (true, false) => out.push((f64::NEG_INFINITY, parse_num(r)?)),
                (false, true) => out.push((parse_num(l)?, f64::INFINITY)),
                (false, false) => {
                    let a = parse_num(l)?;
                    let b = parse_num(r)?;
                    out.push((a.min(b), a.max(b)));
                }
            }
        } else if let Some(start) = tok.strip_suffix('+') {
            out.push((parse_num(start)?, f64::INFINITY));
        } else {
            let n = parse_num(&tok)?;
            out.push((n, n));
        }
    }
    Ok(out)
}

