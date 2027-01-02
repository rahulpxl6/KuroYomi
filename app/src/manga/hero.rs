//! Series hero header, cover backdrop, tracker links, and category picker for `MangaView`.

use super::*;

impl MangaView {
    /// An icon per tracker, opening the linked entry, or else a search for the title
    fn tracker_links(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tracks = self.store.read(cx).get(&self.source.id, self.url()).map(|s| s.tracks.clone()).unwrap_or_default();
        let title = self.display_title(cx);
        div().w_full().flex().flex_wrap().justify_start().gap(u(10.)).children(crate::track::TRACKERS.map(|tracker| {
            // Synced entries can come from elsewhere, so only web addresses are opened
            let entry = tracks
                .iter()
                .find(|t| t.tracker == tracker && (t.url.starts_with("https://") || t.url.starts_with("http://")))
                .map(|t| t.url.clone());
            let linked = entry.is_some();
            let url = entry.unwrap_or_else(|| crate::track::search_url(tracker, &title));
            let tip = format!("{} {}", if linked { "Open on" } else { "Search" }, crate::track::name(tracker));
            let (plain, colour) = crate::track::icons(tracker);
            let fill = self.link_fills.get(&tracker).copied();
            let layer = div().absolute().inset_0().flex().items_center().justify_center();
            let colour = match fill {
                None => layer.into_any_element(),
                Some(f) if f.since.elapsed() >= FILL => layer.when(f.over, |d| d.child(div().relative().size(u(20.)).child(ink(colour, 1.)))).into_any_element(),
                Some(f) => layer
                    .with_animation(("tracker-fill", tracker as usize * 100_000 + f.moves), gpui::Animation::new(FILL).with_easing(gpui::ease_in_out), move |d, t| d.child(div().relative().size(u(20.)).child(ink(colour, f.from + (f.target() - f.from) * t))))
                    .into_any_element(),
            };
            let r_tr = crate::design::resolved();
            div()
                .id(("tracker-link", tracker as usize))
                .relative()
                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                    let last = this.link_fills.get(&tracker).copied();
                    let next = Fill { over: *over, moves: last.map_or(0, |f| f.moves + 1), from: last.map_or(0., |f| f.now()), since: std::time::Instant::now() };
                    this.link_fills.insert(tracker, next);
                    cx.notify();
                }))
                .flex_none()
                .size(u(28.))
                .rounded(u(r_tr.radii.ctrl))
                .bg(rgb(theme::surface()))
                .when(r_tr.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                    d.border_1().border_color(crate::ui::control_border_color(&r_tr))
                })
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(if plain.ends_with(".svg") {
                    gpui::svg().path(plain).size(u(20.)).text_color(rgb(theme::body())).into_any_element()
                } else {
                    img(plain).size(u(20.)).rounded(u(r_tr.radii.ctrl)).into_any_element()
                })
                .child(colour)
                .when(linked, |d| d.child(div().absolute().bottom(u(-3.)).right(u(-3.)).size(u(10.)).rounded(u(r_tr.radii.pill)).border_2().border_color(rgb(theme::panel_bg())).bg(rgb(self.accent_color(cx)))))
                .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone().into())).into())
                .on_click(move |_, _, cx| cx.open_url(&url))
        }))
    }

    fn categories_button(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let all = self.store.read(cx).categories();
        let mine = self.store.read(cx).get(&self.source.id, self.url()).map(|s| s.categories.clone()).unwrap_or_default();
        let names: Vec<String> = all.iter().filter(|c| mine.contains(&c.id)).map(|c| c.name.clone()).collect();
        let label = match names.len() {
            0 => "No category".to_string(),
            1 => names[0].clone(),
            n => format!("{} + {}", names[0], n - 1),
        };
        let r_cat = crate::design::resolved();
        let button = pill("categories", label, false)
            .when(r_cat.allows_colored_outer_ring, |d| {
                d.border_color(theme::with_alpha(
                    self.accent_color(cx),
                    (r_cat.max_accent_border_alpha * 255.).round() as u8,
                ))
            })
            .h(u(34.))
            .px(u(10.))
            .text_size(u(12.))
            .min_w_0()
            .max_w(u(170.))
            .truncate()
            .on_click(cx.listener(|this, _, window, cx| {
            let just_closed = this.cat_closed.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(300));
            if !this.cat_menu && !just_closed {
                this.open_cats(window, cx);
            } else {
                this.close_cats(window, cx);
            }
        }));
        let rows = all.into_iter().map(|c| {
            let on = mine.contains(&c.id);
            let id = c.id;
            div()
                .id(("category", id as usize))
                .px(u(12.))
                .py(u(8.))
                .flex()
                .items_center()
                .gap(u(10.))
                .rounded(u(r_cat.radii.btn))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::hover())))
                .child(crate::ui::checkbox(on, crate::ui::ControlState::Normal))
                .child(div().flex_1().min_w_0().truncate().text_size(u(13.)).child(c.name))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.edit(cx, |s| {
                        if let Some(i) = s.categories.iter().position(|o| *o == id) {
                            s.categories.remove(i);
                        } else {
                            s.categories.push(id);
                        }
                    })
                }))
        });
        let empty = self.store.read(cx).categories().is_empty();
        let bar = scrollbar("manga-cats", self.cat_scroll.clone());
        let typed = self.cat_typed.read(cx);
        let preview = typed
            .is_composing()
            .then(|| typed.composed().px(u(10.)).py(u(6.)).border_b_1().border_color(rgb(theme::rule())).text_size(u(12.5)).text_color(rgb(theme::text())));
        let r_cm = crate::design::resolved();
        let panel = crate::ui::apply_overlay_rim_stateful(
            div()
                .id("categories-menu")
                .relative()
                .track_focus(&self.cat_focus)
                .on_key_down(cx.listener(Self::on_cat_key))
                .occlude()
                .w(u(240.))
                .rounded(u(r_cm.radii.ctrl))
                .bg(rgb(theme::surface()))
                .shadow_lg(),
            &r_cm,
        )
            .child(div().absolute().top_0().left(u(10.)).right_0().h(u(28.)).child(ime_hook(self.cat_typed.clone())))
            .children(preview)
            .child(
                div()
                    .id("categories-scroll")
                    .track_scroll(&self.cat_scroll)
                    .max_h(u(360.))
                    .overflow_y_scroll()
                    .p(u(5.))
                    .pr(u(14.))
                    .children(rows)
                    .when(empty, |d| d.child(div().p(u(10.)).text_size(u(13.)).text_color(rgb(theme::muted())).child("No categories yet. Add them in Settings."))),
            )
            .child(bar)
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                this.cat_closed = Some(std::time::Instant::now());
                this.close_cats(window, cx);
            }));
        div()
            .relative()
            .flex_none()
            .max_w_full()
            .child(button)
            .when(self.cat_menu, |d| d.child(below_button_left(panel, 38., 2)))
            .into_any_element()
    }

    pub(super) fn hero(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let ov = self.store.read(cx).override_for(&self.source.id, self.url()).cloned().unwrap_or_default();
        let custom_cover = self.store.read(cx).override_cover(&self.source.id, self.url());
        let r_panel = crate::design::resolved();
        let text_first = r_panel.series_panel_text_first;
        let cover = if text_first && self.zoom.is_none() {
            None
        } else if let Some(path) = custom_cover {
            let key = format!("ovcover:{}:{}", path.display(), self.cover_rev);
            self.covers.get(&self.cache, Some(Fetch::File(path)), Some(&key), |m: &mut MangaView| &mut m.covers, cx)
        } else {
            let url = self.manga["thumbnailUrl"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
            let fetch = self.source.installed.then(|| Fetch::Cover(self.source.clone()));
            self.covers.get_or_borrow(&self.cache, fetch, url.as_deref(), self.folder.as_ref(), |m: &mut MangaView| &mut m.covers, cx)
        };
        if let Some(c) = &cover {
            self.last_cover = Some(c.clone());
        }
        let cover = if text_first && self.zoom.is_none() {
            None
        } else {
            cover.or_else(|| self.last_cover.clone())
        };
        let (has_saved, in_library, tracked, resume) = {
            let store = self.store.read(cx);
            match store.get(&self.source.id, self.url()) {
                Some(s) => {
                    let resume = s.progress.as_ref().and_then(|p| {
                        let ix = self.visible.iter().position(|c| {
                            s.chapter_key_for_list(&self.chapters, c) == p.chapter_url.as_str()
                        })?;
                        Some((ix, p.page, p.chapter_name.clone()))
                    });
                    (true, s.in_library, !s.tracks.is_empty(), resume)
                }
                None => (false, false, false, None),
            }
        };
        let installed = self.source.installed || self.local;
        let status_info = match ov.status.or_else(|| self.manga["status"].as_i64()) {
            Some(1) => Some(("Ongoing", crate::ui::StatusTone::Ok)),
            Some(2) => Some(("Completed", crate::ui::StatusTone::Info)),
            Some(3) => Some(("Licensed", crate::ui::StatusTone::Neutral)),
            Some(4) => Some(("Finished", crate::ui::StatusTone::Info)),
            Some(5) => Some(("Canceled", crate::ui::StatusTone::Danger)),
            Some(6) => Some(("Hiatus", crate::ui::StatusTone::Warn)),
            _ => None,
        };
        let updating = self.updating;
        let kicker = self.source.name.to_uppercase();
        let ov_author = (!ov.author.trim().is_empty()).then(|| ov.author.trim().to_string());
        let ov_artist = (!ov.artist.trim().is_empty()).then(|| ov.artist.trim().to_string());
        let people_author = ov_author.or_else(|| self.text("author").map(|s| s.to_string())).filter(|s| !s.is_empty());
        let people_artist = ov_artist.or_else(|| self.text("artist").map(|s| s.to_string())).filter(|s| !s.is_empty());
        let same_person = people_author.is_some() && people_author == people_artist;
        let desc_override_blocks = (!ov.description.trim().is_empty()).then(|| crate::rich::parse(&ov.description));
        let genre_str = if !ov.genre.trim().is_empty() { Some(ov.genre.trim().to_string().into()) } else { self.text("genre") };
        let tags: Vec<SharedString> = genre_str
            .map(|g| g.split(',').map(|t| t.trim().to_string().into()).filter(|t: &SharedString| !t.is_empty()).collect())
            .unwrap_or_default();
        let shown = if self.tags_open { tags.len() } else { tags.len().min(TAGS_SHOWN) };
        let more = tags.len() - shown;
        let tags_open = self.tags_open;
        let title: SharedString = if !ov.title.trim().is_empty() { ov.title.trim().to_string().into() } else { self.text("title").unwrap_or_default() };
        let notes_text = ov.notes.clone();
        let has_chapters = !self.visible.is_empty();
        let backdrop = (!text_first)
            .then_some(cover.clone())
            .flatten()
            .filter(|_| !self.store.read(cx).prefs().hide_cover_hero)
            .and_then(|c| self.blurred_cover(c, cx));
        if self.store.read(cx).prefs().adaptive_accent
            && let Some(c) = cover.as_ref()
            && !self.adaptive_tint.as_ref().is_some_and(|(from, _)| Arc::ptr_eq(from, c))
            && let Some(extracted) = crate::theme::cover_accent(c, theme::is_light())
        {
            self.adaptive_tint = Some((c.clone(), extracted));
            cx.notify();
        }
        let accent = self.accent_color(cx);
        let accent_text = self.accent_text_color(cx);
        let adaptive = self.store.read(cx).prefs().adaptive_accent && self.adaptive_tint.is_some();
        let outline = if adaptive && r_panel.allows_colored_outer_ring {
            theme::with_alpha(accent, (r_panel.max_accent_border_alpha * 255.).round() as u8)
        } else {
            theme::rim_strong()
        };
        let copy_title_val = title.to_string();
        let copied = self.copied_title;
        let latest_jump = (installed && has_chapters).then(|| {
            let latest_ix = (0..self.visible.len())
                .max_by(|&a, &b| {
                    let da = self.visible[a]["dateUpload"].as_i64().unwrap_or(0);
                    let db = self.visible[b]["dateUpload"].as_i64().unwrap_or(0);
                    let na = crate::chapter_num::chapter_number(&self.visible[a]).unwrap_or(-1.);
                    let nb = crate::chapter_num::chapter_number(&self.visible[b]).unwrap_or(-1.);
                    da.cmp(&db).then_with(|| na.total_cmp(&nb)).then_with(|| b.cmp(&a))
                })?;
            let ch = &self.visible[latest_ix];
            let p = self.store.read(cx).prefs();
            let raw_name = ch["name"].as_str().unwrap_or("Chapter").to_string();
            let name = if p.chapter_numbers
                && let Some(n) = crate::chapter_num::chapter_number(ch)
                && !raw_name.to_ascii_lowercase().contains(&format!("{n}"))
            {
                format!("Ch. {n} · {raw_name}")
            } else {
                raw_name
            };
            let when = ch["dateUpload"]
                .as_i64()
                .filter(|d| *d > 0)
                .map(|d| format_date(d, p.use_relative_timestamps(), &p.date_format))
                .unwrap_or_default();
            Some((latest_ix, name, when))
        }).flatten();
        let hero_dl_btn = (installed && !self.local && has_chapters).then(|| self.download_menu(cx));
        let merged_sources = self.store.read(cx).merged_sources_for(&self.source.id, self.url());
        let more_open = self.hero_more_open;
        let hero_more_menu = more_open.then(|| {
            let menu_item = |id: SharedString, icon: &'static str, lbl: String, danger: bool| {
                crate::ui::context_menu_item(id, Some(icon), lbl, None, danger)
            };
            let mut panel = crate::ui::context_menu_shell("hero-more-menu").w(u(220.));
            panel = panel
                .child(menu_item("edit-ov".into(), "icons/rows.svg", "Edit info & notes".into(), false).on_click(cx.listener(|this, _, _, cx| {
                    this.hero_more_open = false;
                    this.open_edit_override(cx);
                })))
                .when(!self.local && self.source.id != crate::local::SOURCE_ID, |p| {
                    p.child(menu_item("share-link".into(), "icons/copy.svg", if self.copied_share { "Copied link".into() } else { "Share link".into() }, false).on_click(cx.listener(|this, _, _, cx| {
                        this.hero_more_open = false;
                        this.share_link(cx);
                    })))
                })
                .child(menu_item("recs-btn".into(), "icons/sparkle.svg", if self.recs_open { "Hide similar series".into() } else { "Similar series".into() }, false).on_click(cx.listener(|this, _, _, cx| {
                    this.hero_more_open = false;
                    this.toggle_recs(cx);
                })));
            if installed && has_saved {
                panel = panel.child(menu_item("migrate".into(), "icons/refresh.svg", "Migrate source".into(), false).on_click(cx.listener(|this, _, _, cx| {
                    this.hero_more_open = false;
                    cx.emit(MangaEvent::Migrate);
                })));
            }
            if in_library {
                panel = panel.child(menu_item("merge-btn".into(), "icons/grid.svg", "Merge series".into(), false).on_click(cx.listener(|this, _, _, cx| {
                    this.hero_more_open = false;
                    this.merge_open = true;
                    this.merge_confirm = None;
                    this.merge_search.update(cx, |i, cx| i.clear(cx));
                    cx.notify();
                })));
            }
            if self.source.installed && !self.local && self.source.id != crate::local::SOURCE_ID {
                let sid = self.source.id.clone();
                panel = panel.child(menu_item("src-settings".into(), "icons/layout.svg", "Source settings".into(), false).on_click(cx.listener(move |this, _, _, cx| {
                    this.hero_more_open = false;
                    cx.emit(MangaEvent::SourceSettings(sid.clone()));
                })));
            }
            if self.failed && !self.source.base_url.is_empty() {
                panel = panel.child(menu_item("open-site".into(), "icons/external-link.svg", "Open source site".into(), false).on_click(cx.listener(|this, _, _, cx| {
                    this.hero_more_open = false;
                    this.open_site(cx);
                })));
            }
            if self.source.installed && !self.local && self.source.id != crate::local::SOURCE_ID {
                panel = panel.child(menu_item("browser".into(), "icons/eye.svg", "Open in browser".into(), false).on_click(cx.listener(|this, _, _, cx| {
                    this.hero_more_open = false;
                    this.open_in_browser(cx);
                })));
            }
            if self.local || self.source.id == crate::local::SOURCE_ID || !self.downloaded.is_empty() {
                let (src, ttl, is_local_dir, local_path) = (self.source.clone(), self.title(), self.source.id == crate::local::SOURCE_ID, self.url().to_string());
                panel = panel.child(menu_item("open-dir".into(), "icons/icon-folder.svg", "Open folder".into(), false).on_click(cx.listener(move |this, _, _, _| {
                    this.hero_more_open = false;
                    let target = if is_local_dir {
                        let p = std::path::PathBuf::from(&local_path);
                        if p.is_dir() { Some(p) } else { p.parent().map(|d| d.to_path_buf()) }
                    } else {
                        crate::downloads::series_dir(&src, &ttl)
                    };
                    if let Some(dir) = target {
                        crate::open_folder(&dir);
                    }
                })));
            }
            if !merged_sources.is_empty() {
                panel = panel.child(div().my(u(4.)).h(px(1.)).bg(rgb(theme::rule())));
                for (mi, m) in merged_sources.iter().enumerate() {
                    let (ps, pu) = (self.source.id.clone(), self.url().to_string());
                    let (ss, su) = (m.source.clone(), m.url.clone());
                    let confirm_key = format!("unmerge:{ss}:{su}");
                    let armed = self.confirm_action.as_deref() == Some(confirm_key.as_str());
                    let ck_click = confirm_key.clone();
                    panel = panel.child(
                        menu_item(
                            SharedString::from(format!("unmerge-{mi}")),
                            "icons/close.svg",
                            if armed { format!("Confirm unmerge {}?", m.source_name) } else { format!("Unmerge {}", m.source_name) },
                            armed,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.confirm_action.as_deref() != Some(ck_click.as_str()) {
                                this.arm_confirm(ck_click.clone(), cx);
                                return;
                            }
                            this.confirm_action = None;
                            this.confirm_task = None;
                            this.hero_more_open = false;
                            this.store.update(cx, |s, cx| {
                                s.unmerge_source(&ps, &pu, &ss, &su, cx);
                            });
                            this.sync_chapters_from_store(cx);
                            this.changed(cx);
                        })),
                    );
                }
            }
            if in_library {
                panel = panel
                    .child(div().my(u(4.)).h(px(1.)).bg(rgb(theme::rule())))
                    .child(menu_item("hero-remove-lib".into(), "icons/trash.svg", "Remove from library".into(), true).on_click(cx.listener(|this, _, _, cx| {
                        this.hero_more_open = false;
                        this.toggle_library(cx);
                    })));
            }
            panel.on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.hero_more_open = false;
                this.hero_more_closed = Some(std::time::Instant::now());
                cx.notify();
            }))
        });

        let hero_inner = div()
            .relative()
            .w_full()
            .when(self.expanded, |d| d.max_w(u(1040.)).mx_auto())
            .flex()
            .flex_col()
            .gap(u(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(mono(div()).flex_1().min_w_0().truncate().text_size(u(11.)).text_color(rgb(accent_text)).child(kicker))
                    .when_some(status_info, |d, (label, tone)| d.child(crate::ui::status_pill(label, tone)))
                    .child(
                        crate::ui::action_button_compact("copy-title", if copied { "Copied" } else { "Copy" }, if copied { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary })
                            .gap(u(5.))
                            .child(
                                gpui::svg()
                                    .path(if copied { "icons/check.svg" } else { "icons/copy.svg" })
                                    .flex_none()
                                    .size(u(11.))
                                    .text_color(rgb(if copied { theme::accent_text() } else { theme::body() })),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                            cx.write_clipboard(gpui::ClipboardKind::Standard, gpui::ClipboardItem::new_string(copy_title_val.clone()));
                            this.copied_title = true;
                            this.copied_title_gen = this.copied_title_gen.wrapping_add(1);
                            let seq = this.copied_title_gen;
                            cx.notify();
                            cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
                                let _ = this.update(cx, |this, cx| {
                                    if this.copied_title_gen == seq && this.copied_title {
                                        this.copied_title = false;
                                        cx.notify();
                                    }
                                });
                            })
                            .detach();
                        })))
                    .when(crate::design::resolved().series_panel_supports_expand, |d| {
                        let expanded = self.expanded;
                        d.child(
                            crate::ui::action_button_compact(
                                "expand-panel",
                                if expanded { "Restore" } else { "Expand" },
                                if expanded { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary },
                            )
                            .tooltip(move |_, cx| {
                                cx.new(|_| crate::Tip(if expanded { "Return to side panel" } else { "Expand to full width" }.into())).into()
                            })
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(MangaEvent::ToggleExpand))),
                        )
                    })
                    .when(self.source.installed && !self.local, |d| {
                        let r_rf = crate::design::resolved();
                        let icon = gpui::svg().path("icons/refresh.svg").size(u(13.)).text_color(rgb(theme::muted())).group_hover("refresh", |s| s.text_color(rgb(theme::text())));
                        let icon = if updating {
                            icon.with_animation("refresh-spin", Animation::new(std::time::Duration::from_millis(900)).repeat(), |s, t| {
                                s.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::TAU * t)))
                            })
                            .into_any_element()
                        } else {
                            icon.into_any_element()
                        };
                        d.child(
                            div()
                                .id("refresh")
                                .group("refresh")
                                .flex_none()
                                .size(u(crate::ui::ICON_BTN_COMPACT_SZ))
                                .rounded(u(crate::ui::button_radius(&r_rf, crate::ui::ICON_BTN_COMPACT_SZ)))
                                .bg(rgb(theme::surface()))
                                .when(r_rf.edge_style != crate::design::EdgeStyle::SolidFill, |b| {
                                    b.border_1().border_color(crate::ui::control_border_color(&r_rf))
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(!updating, |d| d.cursor_pointer().hover(|s| s.bg(rgb(theme::hover()))))
                                .child(icon)
                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(if updating { "Refreshing…" } else { "Refresh" }.into())).into())
                                .on_click(cx.listener(|this, _, _, cx| this.update(cx))),
                        )
                    })
                    .child(
                        crate::ui::icon_button_compact("close", "icons/close.svg", crate::ui::ButtonTone::Secondary, crate::ui::ControlState::Normal)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(MangaEvent::Back))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(u(16.))
                    .when(!text_first, |d| {
                        d.child(
                            div()
                                .id("cover")
                                .relative()
                                .flex_none()
                                .w(u(120.))
                                .h(u(180.))
                                .rounded(u(r_panel.radii.badge))
                                .overflow_hidden()
                                .bg(rgb(theme::surface()))
                                .when(r_panel.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                                    d.border_1().border_color(crate::ui::control_border_color(&r_panel))
                                })
                                .map(|d| match cover {
                                    Some(image) => {
                                        let (big, at) = (image.clone(), self.thumb_at.clone());
                                        d.cursor_pointer()
                                            .child(canvas(move |bounds, _, _| at.set(bounds), |_, _, _, _| {}).absolute().size_full())
                                            .on_click(cx.listener(move |this, _, _, cx| this.open_cover(big.clone(), cx)))
                                            .child(img(image).size_full().object_fit(ObjectFit::Cover))
                                    }
                                    None => {
                                        let fallback: String = title.chars().take(2).collect::<String>().to_uppercase();
                                        d.flex().items_center().justify_center().font_family(crate::fonts::display()).font_weight(FontWeight::BOLD).text_size(u(32.)).text_color(rgb(theme::faint())).child(fallback)
                                    }
                                }),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(u(8.))
                            .child(
                                div()
                                    .font_family(crate::fonts::display())
                                    .font_weight(FontWeight::EXTRA_BOLD)
                                    .text_size(u(if text_first { 24. } else { 28. }))
                                    .line_height(relative(1.))
                                    .line_clamp(4)
                                    .text_ellipsis()
                                    .child(title),
                            )
                            .when(people_author.is_some() || people_artist.is_some(), |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(u(4.))
                                        .text_size(u(13.))
                                        .text_color(rgb(theme::muted()))
                                        .when_some(people_author.clone(), |row, author| {
                                            let q = author.clone();
                                            row.child(
                                                div()
                                                    .id("series-author")
                                                    .cursor_pointer()
                                                    .hover(|s| s.text_color(rgb(accent_text)))
                                                    .child(author)
                                                    .on_click(cx.listener(move |_, _, _, cx| {
                                                        cx.emit(MangaEvent::SearchQuery(q.clone()));
                                                    })),
                                            )
                                        })
                                        .when(!same_person && people_author.is_some() && people_artist.is_some(), |row| row.child("·"))
                                        .when(!same_person, |row| {
                                            row.when_some(people_artist.clone(), |row, artist| {
                                                let q = artist.clone();
                                                row.child(
                                                    div()
                                                        .id("series-artist")
                                                        .cursor_pointer()
                                                        .hover(|s| s.text_color(rgb(accent_text)))
                                                        .child(artist)
                                                        .on_click(cx.listener(move |_, _, _, cx| {
                                                            cx.emit(MangaEvent::SearchQuery(q.clone()));
                                                        })),
                                                )
                                            })
                                        }),
                                )
                            })
                            .when(!tags.is_empty(), |d| {
                                let toggle = (more > 0 || tags_open).then(|| {
                                    let label = if tags_open { "Show less".to_string() } else { format!("+{more} more") };
                                    div()
                                        .id("tags-toggle")
                                        .px(u(9.))
                                        .py(u(2.))
                                        .rounded(u(r_panel.radii.pill))
                                        .when(r_panel.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                                            d.border_1().border_color(outline)
                                        })
                                        .text_size(u(12.))
                                        .text_color(rgb(theme::muted()))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(theme::hover())))
                                        .child(label)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.tags_open = !this.tags_open;
                                            cx.notify();
                                        }))
                                });
                                d.child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap(u(6.))
                                        .mt_1()
                                        .children(tags.into_iter().take(shown).enumerate().map(|(ti, t)| {
                                            let q = t.to_string();
                                            div()
                                                .id(("tag", ti))
                                                .px(u(9.))
                                                .py(u(2.))
                                                .rounded(u(r_panel.radii.pill))
                                                .when(r_panel.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                                                    d.border_1().border_color(outline)
                                                })
                                                .text_size(u(12.))
                                                .text_color(rgb(if adaptive { accent_text } else { theme::body() }))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
                                                .child(t)
                                                .on_click(cx.listener(move |_, _, _, cx| {
                                                    cx.emit(MangaEvent::SearchQuery(q.clone()));
                                                }))
                                        }))
                                        .children(toggle),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .child(
                        // `#12 D` Split CTA row: Resume | DL | Track | ⋮
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .when(!installed, |d| {
                                d.child(
                                    pill("migrate", "Migrate source", true)
                                        .flex_1()
                                        .min_w_0()
                                        .max_w(u(210.))
                                        .justify_center()
                                        .h(u(36.))
                                        .bg(rgb(accent))
                                        .text_color(rgb(theme::on(accent)))
                                        .on_click(cx.listener(|_, _, _, cx| cx.emit(MangaEvent::Migrate))),
                                )
                            })
                            .when(installed, |d| d.map(|d| match resume {
                                Some((index, page, name)) => {
                                    let short = short_chapter_label(&name);
                                    let fg = theme::on(accent);
                                    let hover_bg = if theme::luminance(fg) < 0.2 {
                                        theme::lighten(accent, 0.12)
                                    } else {
                                        theme::darken(accent, 0.12)
                                    };
                                    d.child(
                                        div()
                                            .id("continue")
                                            .flex_1()
                                            .min_w_0()
                                            .max_w(u(280.))
                                            .h(u(36.))
                                            .px(u(12.))
                                            .rounded(u(crate::design::resolved().hero_cta_radius))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .text_size(u(12.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .bg(rgb(accent))
                                            .text_color(rgb(fg))
                                            .hover(move |d| d.bg(rgb(hover_bg)))
                                            .child(div().min_w_0().truncate().child(format!("Resume {short}")))
                                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(name.clone().into())).into())
                                            .on_click(cx.listener(move |this, _, _, cx| this.read(index, page, cx))),
                                    )
                                }
                                None if has_chapters => {
                                    let all_read = !self.read.is_empty() && self.read.iter().all(|&r| r);
                                    let oldest_first = self.visible_is_oldest_first();
                                    d.child(
                                        pill("first", if all_read { "Read again" } else { "Start reading" }, true)
                                            .flex_1()
                                            .min_w_0()
                                            .max_w(u(280.))
                                            .justify_center()
                                            .h(u(36.))
                                            .px(u(12.))
                                            .text_size(u(12.5))
                                            .bg(rgb(accent))
                                            .text_color(rgb(theme::on(accent)))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let first_ix = if oldest_first { 0 } else { this.visible.len() - 1 };
                                                this.read(first_ix, 0, cx)
                                            })),
                                    )
                                }
                                None => d,
                            }))
                            .when_some(hero_dl_btn, |d, btn| d.child(btn))
                            .when(in_library, |d| {
                                d.child(
                                    crate::ui::action_button_compact("tracking", if tracked { "Tracked" } else { "Track" }, if tracked { crate::ui::ButtonTone::AccentText } else { crate::ui::ButtonTone::Secondary })
                                        .h(u(36.))
                                        .px(u(11.))
                                        .on_click(cx.listener(|this, _, _, cx| this.open_tracking(cx))),
                                )
                            })
                            .when(!in_library, |d| {
                                let r_lib = crate::design::resolved();
                                d.child(
                                    pill("library", "+ Library", false)
                                        .h(u(36.))
                                        .px(u(12.))
                                        .text_size(u(12.5))
                                        .flex_none()
                                        .when(r_lib.edge_style != crate::design::EdgeStyle::SolidFill && r_lib.allows_colored_outer_ring, |d| {
                                            d.border_color(outline)
                                        })
                                        .text_color(rgb(accent_text))
                                        .on_click(cx.listener(|this, _, _, cx| this.toggle_library(cx))),
                                )
                            })
                            .child(
                                div()
                                    .relative()
                                    .flex_none()
                                    .child(
                                        div()
                                            .id("hero-more-btn")
                                            .size(u(36.))
                                            .rounded(u(crate::ui::button_radius(&r_panel, 36.)))
                                            .bg(rgb(if more_open { theme::hover() } else { theme::surface() }))
                                            .when(r_panel.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                                                d.border_1().border_color(crate::ui::control_border_color(&r_panel))
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(theme::hover())))
                                            .child(gpui::svg().path("icons/more.svg").size(u(15.)).text_color(rgb(theme::text())))
                                            .when(!more_open, |d| d.tooltip(|_, cx| cx.new(|_| crate::Tip("More actions".into())).into()))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let just_closed = this.hero_more_closed.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(300));
                                                let next = !this.hero_more_open && !just_closed;
                                                this.close_popovers();
                                                this.hero_more_open = next;
                                                cx.notify();
                                            })),
                                    )
                                    .when_some(hero_more_menu, |d, m| d.child(below_button(m, 40., 3))),
                            ),
                    )
                    .when(!self.status.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(u(12.))
                                .text_color(rgb(if self.failed { theme::danger_text() } else { theme::muted() }))
                                .child(self.status.clone()),
                        )
                    })
                    .when(in_library || self.interval.is_some() || self.copied_share, |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(u(6.))
                                .when(in_library, |row| row.child(self.categories_button(cx)))
                                .when_some(self.interval, |row, n| {
                                    row.child(
                                        div()
                                            .id("hero-interval")
                                            .child(mono(div()).text_size(u(11.5)).text_color(rgb(accent_text)).child(format!("≈ {n} {}", if n == 1 { "day" } else { "days" })))
                                            .tooltip(|_, cx| cx.new(|_| crate::Tip("Estimated days between new chapters".into())).into()),
                                    )
                                })
                                .when(self.copied_share, |row| {
                                    row.child(crate::ui::status_pill("Copied link", crate::ui::StatusTone::Ok))
                                }),
                        )
                    })
                    .when_some(latest_jump, |d, (latest_ix, name, when)| {
                        let label = if when.is_empty() {
                            name.clone()
                        } else {
                            format!("{name} · {when}")
                        };
                        d.child(
                            crate::ui::apply_surface_rim(
                                div()
                                    .w_full()
                                    .px(u(10.))
                                    .py(u(7.))
                                    .rounded(u(r_panel.radii.btn))
                                    .bg(rgb(theme::surface()))
                                    .flex()
                                    .items_center()
                                    .gap(u(8.)),
                                &r_panel,
                                r_panel.radii.btn,
                            )
                            .id("latest-jump")
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(theme::hover())))
                            .child(crate::ui::status_pill("Latest", crate::ui::StatusTone::Accent))
                            .child(div().flex_1().min_w_0().truncate().text_size(u(12.5)).text_color(rgb(theme::body())).child(label))
                            .child(
                                gpui::svg()
                                    .path("icons/chevron.svg")
                                    .flex_none()
                                    .size(u(12.))
                                    .text_color(rgb(theme::muted()))
                                    .with_transformation(gpui::Transformation::rotate(gpui::radians(-std::f32::consts::FRAC_PI_2))),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| this.read(latest_ix, 0, cx))),
                        )
                    }),
            )
            .when(!notes_text.is_empty(), |d| {
                d.child(
                    crate::ui::apply_surface_rim(
                        div()
                            .w_full()
                            .p(u(10.))
                            .rounded(u(r_panel.radii.ctrl))
                            .bg(rgb(theme::surface()))
                            .flex()
                            .flex_col()
                            .gap(u(4.))
                            .child(mono(div()).text_size(u(10.5)).text_color(rgb(theme::faint())).child("NOTES"))
                            .child(div().text_size(u(13.)).text_color(rgb(theme::body())).child(notes_text)),
                        &r_panel,
                        r_panel.radii.ctrl,
                    ),
                )
            })
            .when(self.recs_open, |d| {
                let rec_items: Option<Vec<crate::recs::Rec>> = match &self.recs {
                    Some(Ok(list)) if !list.is_empty() => Some(list.iter().take(12).cloned().collect()),
                    _ => None,
                };
                let body: AnyElement = if self.recs_loading {
                    div().text_size(u(12.5)).text_color(rgb(theme::muted())).child("Fetching similar series from AniList…").into_any_element()
                } else if let Some(list) = rec_items {
                    div()
                        .relative()
                        .child(
                            div()
                                .id("recs-scroll")
                                .max_h(u(320.))
                                .overflow_y_scroll()
                                .pr(u(14.))
                                .track_scroll(&self.recs_scroll)
                                .flex()
                                .flex_col()
                                .gap(u(6.))
                                .children(list.into_iter().enumerate().map(|(ri, r)| {
                            let img_data = (!r.cover_url.is_empty()).then(|| {
                                self.covers.get(&self.cache, Some(Fetch::Thumb), Some(&r.cover_url), |m: &mut MangaView| &mut m.covers, cx)
                            }).flatten();
                            let fmt_lbl = match r.format.as_str() {
                                "MANGA" => "Manga",
                                "ONE_SHOT" => "One-shot",
                                "NOVEL" => "Novel",
                                other => other,
                            };
                            let st_lbl = match r.status.as_str() {
                                "FINISHED" => "Finished",
                                "RELEASING" => "Ongoing",
                                "HIATUS" => "Hiatus",
                                "CANCELLED" => "Canceled",
                                other => other,
                            };
                            let mut meta_parts: Vec<String> = Vec::new();
                            if !fmt_lbl.is_empty() {
                                meta_parts.push(fmt_lbl.to_string());
                            }
                            if !st_lbl.is_empty() {
                                meta_parts.push(st_lbl.to_string());
                            }
                            if let Some(sc) = r.score {
                                meta_parts.push(format!("{sc}%"));
                            }
                            if r.rating > 0 {
                                meta_parts.push(format!("+{}", r.rating));
                            }
                            let meta = meta_parts.join(" · ");
                            let q = r.title.clone();
                            let site_url = r.site_url.starts_with("https://").then_some(r.site_url);
                            div()
                                .id(("rec", ri))
                                .p(u(6.))
                                .rounded(u(r_panel.radii.btn))
                                .bg(rgb(theme::bg()))
                                .flex()
                                .items_center()
                                .gap(u(10.))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(theme::hover())))
                                .child(
                                    div()
                                        .flex_none()
                                        .w(u(34.))
                                        .h(u(48.))
                                        .rounded(u(r_panel.radii.badge))
                                        .overflow_hidden()
                                        .bg(rgb(theme::surface()))
                                        .when_some(img_data, |d, pic| d.child(img(pic).size_full().object_fit(ObjectFit::Cover))),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(div().truncate().text_size(u(12.5)).font_weight(FontWeight::MEDIUM).text_color(rgb(theme::text())).child(r.title))
                                        .when(!meta.is_empty(), |d| {
                                            d.child(mono(div()).truncate().text_size(u(10.5)).text_color(rgb(theme::faint())).child(meta))
                                        }),
                                )
                                .when_some(site_url, |d, url| {
                                    d.child(
                                        div()
                                            .id(("rec-link", ri))
                                            .flex_none()
                                            .size(u(24.))
                                            .rounded(u(r_panel.radii.btn))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .hover(|s| s.bg(rgb(theme::surface())))
                                            .child(gpui::svg().path("icons/external-link.svg").size(u(12.5)).text_color(rgb(theme::muted())))
                                            .tooltip(|_, cx| cx.new(|_| crate::Tip("Open on AniList".into())).into())
                                            .on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                cx.open_url(&url);
                                            }),
                                    )
                                })
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(MangaEvent::SearchQuery(q.clone()));
                                }))
                        })),
                        )
                        .child(crate::scrollbar("manga-recs", self.recs_scroll.clone()))
                        .into_any_element()
                } else {
                    match &self.recs {
                        Some(Ok(_)) => div().text_size(u(12.5)).text_color(rgb(theme::faint())).child("No recommendations found on AniList.").into_any_element(),
                        Some(Err(e)) => {
                            let is_privacy = e.contains("Incognito") || e.contains("hidden series");
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(u(8.))
                                .child(div().flex_1().min_w_0().text_size(u(12.5)).text_color(rgb(if is_privacy { theme::muted() } else { theme::danger_text() })).child(e.clone()))
                                .when(!is_privacy, |d| {
                                    d.child(
                                        crate::ui::action_button_compact("rec-retry", "Retry", crate::ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                                            this.recs = None;
                                            this.recs_open = false;
                                            this.toggle_recs(cx);
                                        })),
                                    )
                                })
                                .into_any_element()
                        }
                        None => div().into_any_element(),
                    }
                };
                d.child(
                    crate::ui::apply_surface_rim(
                        div()
                            .w_full()
                            .p(u(12.))
                            .rounded(u(r_panel.radii.ctrl))
                            .bg(rgb(theme::surface()))
                            .flex()
                            .flex_col()
                            .gap(u(8.))
                            .child(mono(div()).text_size(u(10.5)).text_color(rgb(theme::faint())).child("SIMILAR SERIES · ANILIST"))
                            .child(body),
                        &r_panel,
                        r_panel.radii.ctrl,
                    ),
                )
            })
            .child(self.tracker_links(cx))
            .when(!desc_override_blocks.as_ref().is_some_and(Vec::is_empty) || !self.desc_blocks.is_empty(), |d| {
                let using_override = desc_override_blocks.as_ref().is_some_and(|b| !b.is_empty());
                let effective_blocks = if using_override {
                    desc_override_blocks.as_deref().unwrap_or(&[])
                } else {
                    &self.desc_blocks
                };
                if effective_blocks.is_empty() {
                    return d;
                }
                let raw_desc = if using_override {
                    Some(ov.description.as_str())
                } else {
                    self.manga["description"].as_str()
                };
                let (open, moves, full) = (self.desc_open, self.desc_moves, self.desc_full.get());
                // Prefer measured height once available so expanded panels don't show a useless toggle.
                let long = if full > 0. {
                    full > DESC_FOLD_H + 2.
                } else {
                    raw_desc.is_some_and(|t| t.chars().count() > DESC_FOLD_CHARS || t.lines().count() > 4)
                };
                let text = div()
                    .relative()
                    .flex_none()
                    .w_full()
                    .max_w(u(760.))
                    .text_size(u(14.))
                    .line_height(relative(1.55))
                    .text_color(rgb(theme::body()))
                    .child(crate::rich::render_blocks(cx.entity_id().as_u64(), effective_blocks))
                    .child(measure(self.desc_full.clone()));
                if !long {
                    return d.child(text);
                }
                let fold = DESC_FOLD_H.min(if full > 0. { full } else { DESC_FOLD_H });
                let fade = || {
                    div().absolute().bottom_0().left_0().right_0().h(u(28.)).bg(gpui::linear_gradient(
                        180.,
                        gpui::linear_color_stop(theme::with_alpha(theme::panel_bg(), 0), 0.),
                        gpui::linear_color_stop(theme::with_alpha(theme::panel_bg(), 0xCC), 1.),
                    ))
                };
                let ease = || Animation::new(std::time::Duration::from_millis(260)).with_easing(gpui::ease_out_quint());
                // Moves only once the full height is known, which it is by the first click
                let moving = moves > 0 && full > fold;
                let (from, to) = if open { (fold, full) } else { (full, fold) };
                let body = div().relative().w_full().overflow_hidden().child(text);
                let body = match (moving, open) {
                    (true, _) => body
                        .child(fade().with_animation(("desc-fade", moves), ease(), move |d, t| d.opacity(if open { 1. - t } else { t })))
                        .with_animation(("desc-fold", moves), ease(), move |d, t| d.h(u(from + (to - from) * t)))
                        .into_any_element(),
                    (false, true) => body.into_any_element(),
                    (false, false) => body.h(u(fold)).child(fade()).into_any_element(),
                };
                let arrow = gpui::svg().path("icons/chevron.svg").flex_none().size(u(14.)).text_color(rgb(theme::faint()));
                let arrow = if moving {
                    arrow
                        .with_animation(("desc-arrow", moves), ease(), move |s, t| {
                            let turn = if open { t } else { 1. - t };
                            s.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI * turn)))
                        })
                        .into_any_element()
                } else if open {
                    arrow.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI))).into_any_element()
                } else {
                    arrow.into_any_element()
                };
                let toggle = div()
                    .id("desc-more")
                    .pt(u(4.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(u(4.))
                    .cursor_pointer()
                    .text_color(rgb(theme::muted()))
                    .hover(|s| s.text_color(rgb(theme::text())))
                    .child(div().text_size(u(12.)).child(if open { "Show less" } else { "Show more" }))
                    .child(arrow)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.desc_open = !this.desc_open;
                        this.desc_moves += 1;
                        cx.notify();
                    }));
                d.child(
                    div()
                        .w_full()
                        .max_w(u(760.))
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(u(2.))
                        .child(body)
                        .child(toggle),
                )
            });
        div()
            .relative()
            .w_full()
            .px(u(PAD))
            .pt(u(22.))
            .pb(u(28.))
            // The cover, fading into the panel.
            .children(backdrop.map(|image| {
                let fade = gpui::linear_gradient(
                    180.,
                    gpui::linear_color_stop(theme::with_alpha(theme::panel_bg(), 0xB8), 0.),
                    gpui::linear_color_stop(rgb(theme::panel_bg()), 1.),
                );
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(u(420.))
                    .overflow_hidden()
                    .child(img(image).size_full().object_fit(ObjectFit::Cover))
                    .child(div().absolute().top_0().left_0().size_full().bg(fade))
                    .when(adaptive, |d| d.child(div().absolute().inset_0().bg(gpui::linear_gradient(
                        165.,
                        gpui::linear_color_stop(theme::with_alpha(accent, 0x34), 0.),
                        gpui::linear_color_stop(theme::with_alpha(accent, 0), 0.85),
                    ))))
            }))
            .when(updating, |d| {
                let bar = div().absolute().top_0().h_full().w(relative(0.3)).bg(rgb(accent)).with_animation(
                    "update-sweep",
                    Animation::new(std::time::Duration::from_millis(1100)).repeat(),
                    |d, t| d.left(relative(t * 1.3 - 0.3)),
                );
                d.child(div().absolute().top_0().left_0().w_full().h(u(2.)).overflow_hidden().child(bar))
            })
            .child(hero_inner)
            .into_any_element()
    }
}
