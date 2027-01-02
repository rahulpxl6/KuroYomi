//! Hidden-category PIN/Hello unlock, smart categories, view presets, and duplicate merger modal.

use super::*;

impl Library {
    pub(super) fn submit_pin(&mut self, cx: &mut Context<Self>) {
        if self.pin_err == "Verifying…" || self.pin_err == "Waiting for Windows Hello…" {
            return;
        }
        let entered = self.pin_input.read(cx).text.clone();
        let expected = self.store.read(cx).prefs().privacy_pin_hash.clone();
        self.pin_err = "Verifying…".into();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (ok, upgraded) = cx
                .background_executor()
                .spawn(async move {
                    let (ok, needs_rehash) = crate::store::verify_pin(&entered, &expected);
                    let upgraded = (ok && needs_rehash).then(|| crate::security::try_pin_hash(&entered).ok()).flatten();
                    (ok, upgraded)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.pin_open {
                    return;
                }
                if ok {
                    if let Some(hash) = upgraded {
                        this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.privacy_pin_hash = hash));
                    }
                    this.pin_open = false;
                    this.pin_err.clear();
                    this.pin_input.update(cx, |i, cx| i.clear(cx));
                    this.show_hidden_cats = true;
                    this.data_gen += 1;
                    this.relayout = true;
                } else {
                    this.pin_err = "Incorrect PIN.".into();
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn unlock_hidden_with_hello(&mut self, hwnd: Option<isize>, cx: &mut Context<Self>) {
        if self.pin_err == "Waiting for Windows Hello…" || self.pin_err == "Verifying…" {
            return;
        }
        self.pin_err = "Waiting for Windows Hello…".into();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::security::verify_windows_hello("Unlock hidden categories in KuroYomi", hwnd)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.pin_open {
                    return;
                }
                match res {
                    crate::security::HelloResult::Verified => {
                        this.pin_open = false;
                        this.pin_err.clear();
                        this.pin_input.update(cx, |i, cx| i.clear(cx));
                        this.show_hidden_cats = true;
                        this.data_gen += 1;
                        this.relayout = true;
                    }
                    crate::security::HelloResult::Cancelled => this.pin_err.clear(),
                    crate::security::HelloResult::Failed(msg) => this.pin_err = msg,
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn toggle_hidden_cats(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if self.show_hidden_cats {
            self.show_hidden_cats = false;
            self.clear_bulk(cx);
            self.data_gen += 1;
            self.relayout = true;
            return cx.notify();
        }
        if !self.store.read(cx).prefs().privacy_pin_hash.is_empty() {
            self.pin_open = true;
            self.pin_err.clear();
            if let Some(w) = window {
                self.pin_input.update(cx, |i, cx| i.focus(w, cx));
            }
            cx.notify();
        } else {
            self.show_hidden_cats = true;
            self.data_gen += 1;
            self.relayout = true;
            cx.notify();
        }
    }


    pub(super) fn save_smart_category(&mut self, cx: &mut Context<Self>) {
        let name = self.smart_name.read(cx).text.trim().to_string();
        let query = self.smart_query.read(cx).text.trim().to_string();
        if name.is_empty() || query.is_empty() {
            self.smart_err = "Enter both a name and a query.".into();
            return cx.notify();
        }
        if let Err(err) = options::validate_smart_query(&query) {
            self.smart_err = err;
            return cx.notify();
        }
        let lower = name.to_lowercase();
        let editing = self.smart_edit_id;
        if self
            .store
            .read(cx)
            .prefs()
            .library_options
            .dynamic_categories
            .iter()
            .any(|x| Some(x.id) != editing && x.name.to_lowercase() == lower)
        {
            self.smart_err = format!("A smart category named \"{name}\" already exists.");
            return cx.notify();
        }
        self.smart_err.clear();
        let mut target_id = editing.unwrap_or(0);
        self.store.update(cx, |s, cx| {
            s.edit_prefs(cx, |p| {
                if let Some(eid) = editing
                    && let Some(dc) = p.library_options.dynamic_categories.iter_mut().find(|x| x.id == eid)
                {
                    dc.name = name;
                    dc.query = query;
                    target_id = eid;
                } else {
                    let next_id = p.library_options.dynamic_categories.iter().map(|x| x.id).max().unwrap_or(0) + 1;
                    target_id = next_id;
                    p.library_options.dynamic_categories.push(crate::store::DynamicCategory { id: next_id, name, query });
                }
            });
        });
        self.smart_name.update(cx, |i, cx| i.clear(cx));
        self.smart_query.update(cx, |i, cx| i.clear(cx));
        self.smart_edit_id = None;
        self.category = None;
        self.dynamic_cat = Some(target_id);
        self.smart_open = false;
        self.held = None;
        self.relayout = true;
        cx.notify();
    }

    pub(super) fn save_view_preset(&mut self, cx: &mut Context<Self>) {
        let name = self.preset_name.read(cx).text.trim().to_string();
        if name.is_empty() {
            self.preset_err = "Enter a preset name.".into();
            return cx.notify();
        }
        let lower = name.to_lowercase();
        if self.store.read(cx).prefs().library_options.presets.iter().any(|x| x.name.to_lowercase() == lower) {
            self.preset_err = format!("A preset named \"{name}\" already exists.");
            return cx.notify();
        }
        let smart_q = self.dynamic_cat.and_then(|id| {
            self.store.read(cx).prefs().library_options.dynamic_categories.iter().find(|d| d.id == id).map(|d| d.query.clone())
        });
        let combined_query = match (smart_q.as_deref(), self.query.trim()) {
            (Some(sq), "") => sq.to_string(),
            (Some(sq), q) => format!("({sq}) && ({q})"),
            (None, q) => q.to_string(),
        };
        if !combined_query.is_empty()
            && let Err(err) = options::validate_smart_query(&combined_query)
        {
            self.preset_err = err;
            return cx.notify();
        }
        let preset = crate::store::LibraryPreset {
            id: 0,
            name,
            sort: self.sort.key().into(),
            reversed: self.reversed,
            display: self.display.key().into(),
            size: self.card_size.key().into(),
            filter: self.filter_key(),
            filter_or: self.filter_or,
            tracker_statuses: self.tracker_statuses.clone(),
            query: combined_query,
            cards: self.cards.clone(),
        };
        self.preset_err.clear();
        self.store.update(cx, |s, cx| {
            s.edit_prefs(cx, |p| {
                let next_id = p.library_options.presets.iter().map(|x| x.id).max().unwrap_or(0) + 1;
                let mut pr = preset;
                pr.id = next_id;
                p.library_options.presets.push(pr);
            });
        });
        self.preset_name.update(cx, |i, cx| i.clear(cx));
        cx.notify();
    }

    /// Groups duplicates using union-find over normalized title keys (raw + override) AND shared tracker IDs.
    pub(super) fn duplicate_groups(&self, cx: &App) -> Vec<(String, String, Vec<usize>)> {
        let n = self.library_len;
        let store = self.store.read(cx);
        let ov_titles: Vec<Option<String>> = self.series[..n]
            .iter()
            .map(|s| {
                store
                    .override_for(&s.source, s.url())
                    .map(|o| o.title.trim())
                    .filter(|t| !t.is_empty())
                    .map(str::to_string)
            })
            .collect();
        let groups = duplicate_indices_union(&self.series[..n], &ov_titles);
        let mut out: Vec<(String, String, Vec<usize>)> = groups
            .into_iter()
            .map(|indices| {
                let reason = duplicate_reason(&self.series[..n], &ov_titles, &indices);
                let first = &self.series[indices[0]];
                let disp = store.display_title(&first.source, first.url(), first.title());
                let key = Series::title_key(disp);
                let key = if key.is_empty() {
                    format!("id:{}:{}", first.source, first.url())
                } else {
                    format!("{key}:{}:{}", first.source, first.url())
                };
                (key, reason, indices)
            })
            .collect();
        out.sort_by(|a, b| {
            let sa = &self.series[a.2[0]];
            let sb = &self.series[b.2[0]];
            let ta = store.display_title(&sa.source, sa.url(), sa.title());
            let tb = store.display_title(&sb.source, sb.url(), sb.title());
            b.2.len().cmp(&a.2.len()).then_with(|| crate::chapter_num::natural_cmp(ta, tb))
        });
        out
    }

    pub(super) fn dupes_modal(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.dupes_open {
            return None;
        }
        let all_groups = self.duplicate_groups(cx);
        let scope_label: SharedString = "All library".into();
        let is_same_tracker = |reason: &str| reason.to_ascii_lowercase().contains("track");
        let group_has_uninstalled = |indices: &[usize]| -> bool {
            let reg = self.registry.read(cx);
            indices.iter().any(|&i| {
                let s = &self.series[i];
                !reg.source_or_saved(&s.source, &s.source_name).installed
            })
        };
        let n_all = all_groups.len();
        let n_track = all_groups.iter().filter(|(_, r, _)| is_same_tracker(r)).count();
        let n_uninst = all_groups.iter().filter(|(_, _, idxs)| group_has_uninstalled(idxs)).count();
        let filtered_groups: Vec<(String, String, Vec<usize>)> = all_groups
            .into_iter()
            .filter(|(_, reason, indices)| match self.dupes_filter {
                1 => is_same_tracker(reason),
                2 => group_has_uninstalled(indices),
                _ => true,
            })
            .collect();
        let total_groups = filtered_groups.len();
        let total_entries: usize = filtered_groups.iter().map(|(_, _, v)| v.len()).sum();
        let groups_shown = total_groups.min(self.dupes_limit.max(30));
        let remaining_groups = total_groups.saturating_sub(groups_shown);
        let groups = &filtered_groups[..groups_shown];
        type SeriesKey = (String, String);
        type MergePlan = (SeriesKey, Vec<SeriesKey>);
        let merge_all_batch: Vec<MergePlan> = filtered_groups
            .iter()
            .map(|(norm_key, _, indices)| {
                let entries: Vec<Series> = indices.iter().map(|&i| self.series[i].clone()).collect();
                let dl_counts: Vec<usize> = indices.iter().map(|&i| self.downloads_of(i)).collect();
                let installed_flags: Vec<bool> = {
                    let reg = self.registry.read(cx);
                    entries.iter().map(|s| reg.source_or_saved(&s.source, &s.source_name).installed).collect()
                };
                let best_idx = Store::best_duplicate_index(
                    &entries,
                    &|src_id| entries.iter().position(|e| e.source == src_id).is_some_and(|p| installed_flags[p]),
                    &dl_counts,
                );
                let default_keep = (entries[best_idx].source.clone(), entries[best_idx].url().to_string());
                let keep = self
                    .dupes_keep
                    .get(norm_key)
                    .filter(|k| entries.iter().any(|e| e.source == k.0 && e.url() == k.1))
                    .cloned()
                    .unwrap_or(default_keep);
                let keys = entries.iter().map(|e| (e.source.clone(), e.url().to_string())).collect();
                (keep, keys)
            })
            .collect();
        let cat_names: HashMap<i64, String> = {
            let store = self.store.read(cx);
            let hidden = &store.prefs().hidden_categories;
            store
                .categories()
                .into_iter()
                .filter(|c| !store.hides_category(c.id) && (self.show_hidden_cats || !hidden.contains(&c.id)))
                .map(|c| (c.id, c.name))
                .collect()
        };
        let mut cards: Vec<AnyElement> = Vec::with_capacity(groups.len());
        for (gi, (norm_key, reason, indices)) in groups.iter().enumerate() {
            let entries: Vec<Series> = indices.iter().map(|&i| self.series[i].clone()).collect();
            let dl_counts: Vec<usize> = indices.iter().map(|&i| self.downloads_of(i)).collect();
            let installed_flags: Vec<bool> = {
                let reg = self.registry.read(cx);
                entries.iter().map(|s| reg.source_or_saved(&s.source, &s.source_name).installed).collect()
            };
            let best_idx = Store::best_duplicate_index(&entries, &|src_id| {
                entries.iter().position(|e| e.source == src_id).is_some_and(|p| installed_flags[p])
            }, &dl_counts);
            let default_keep = (entries[best_idx].source.clone(), entries[best_idx].url().to_string());
            let chosen_keep = self
                .dupes_keep
                .get(norm_key)
                .filter(|k| entries.iter().any(|e| e.source == k.0 && e.url() == k.1))
                .cloned()
                .unwrap_or(default_keep);
            let group_title = self
                .store
                .read(cx)
                .display_title(&entries[best_idx].source, entries[best_idx].url(), entries[best_idx].title())
                .to_string();
            let all_keys: Vec<(String, String)> = entries.iter().map(|e| (e.source.clone(), e.url().to_string())).collect();
            let keep_for_merge = chosen_keep.clone();
            let title_for_merge = group_title.clone();
            let kept_idx = entries
                .iter()
                .position(|e| e.source == chosen_keep.0 && e.url() == chosen_keep.1)
                .unwrap_or(best_idx);
            let kept_ch = entries[kept_idx].chapters.len();
            let max_other_ch = entries
                .iter()
                .enumerate()
                .filter(|&(idx, _)| idx != kept_idx)
                .map(|(_, e)| e.chapters.len())
                .max()
                .unwrap_or(0);
            let delta_ch = max_other_ch.saturating_sub(kept_ch);
            let kept_has_cover = entries[kept_idx]
                .manga["thumbnailUrl"]
                .as_str()
                .is_some_and(|u| !u.is_empty());
            let other_has_cover = entries
                .iter()
                .enumerate()
                .filter(|&(idx, _)| idx != kept_idx)
                .any(|(_, e)| e.manga["thumbnailUrl"].as_str().is_some_and(|u| !u.is_empty()));
            let merge_delta = match (delta_ch > 0, !kept_has_cover && other_has_cover) {
                (true, true) => format!("+{delta_ch} ch · cover"),
                (true, false) => format!("+{delta_ch} ch"),
                (false, true) => "fills cover".to_string(),
                (false, false) => "same max ch".to_string(),
            };
            let mut rows = Vec::with_capacity(entries.len());
            for (ei, &si) in indices.iter().enumerate() {
                let s = &entries[ei];
                let entry_title = self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string();
                let key = (s.source.clone(), s.url().to_string());
                let is_kept = key == chosen_keep;
                let is_best = ei == best_idx;
                let is_installed = installed_flags[ei];
                let dl = dl_counts[ei];
                let read_n = s.read_flags(&s.chapters).into_iter().filter(|&r| r).count();
                let ch_n = s.chapters.len();
                let track_n = s.tracks.len();
                let cats_txt = if s.categories.is_empty() {
                    "No category".to_string()
                } else {
                    s.categories.iter().filter_map(|id| cat_names.get(id).cloned()).collect::<Vec<_>>().join(", ")
                };
                let thumb = self.cover_of(si, cx);
                let norm_pick = norm_key.clone();
                let pick_key = key.clone();
                let stats_line = format!(
                    "{ch_n} ch · {read_n} read · {dl} dl · {track_n} tracked · {cats_txt}"
                );
                let r_d = crate::design::resolved();
                rows.push(
                    div()
                        .id(SharedString::from(format!("dupe-row-{gi}-{ei}")))
                        .p(u(8.))
                        .rounded(u(r_d.radii.ctrl))
                        .bg(if is_kept { theme::wash_rgba(theme::accent()) } else { rgb(theme::bg()) })
                        .when(r_d.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                            d.border_1().border_color(if is_kept && r_d.allows_colored_outer_ring {
                                theme::with_alpha(
                                    theme::accent(),
                                    (r_d.max_accent_border_alpha * 255.).round() as u8,
                                )
                            } else if is_kept {
                                theme::rim_strong()
                            } else {
                                rgb(theme::rule())
                            })
                        })
                        .flex()
                        .items_center()
                        .gap(u(10.))
                        .cursor_pointer()
                        .when(r_d.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                            d.hover(|st| st.border_color(theme::rim_strong()))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.dupes_keep.insert(norm_pick.clone(), pick_key.clone());
                            cx.notify();
                        }))
                        .child(crate::ui::radio(is_kept, crate::ui::ControlState::Normal))
                        .child(crate::covers::cover(thumb, &entry_title, 32., 44., 0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(u(2.))
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(u(6.))
                                        .child(div().text_size(u(13.)).font_weight(FontWeight::MEDIUM).text_color(rgb(theme::text())).truncate().child(s.source_name.clone()))
                                        .when(is_best, |d| {
                                            d.child(
                                                div()
                                                    .id(SharedString::from(format!("dupe-best-{gi}-{ei}")))
                                                    .tooltip(|_, cx| cx.new(|_| crate::Tip("Recommended: prefers installed source, downloads, and more chapters".into())).into())
                                                    .child(crate::ui::status_pill("Best", crate::ui::StatusTone::Accent)),
                                            )
                                        })
                                        .when(!is_installed, |d| d.child(crate::ui::status_pill("Uninstalled", crate::ui::StatusTone::Warn))),
                                )
                                .child(div().text_size(u(12.)).text_color(rgb(theme::muted())).truncate().child(entry_title))
                                .child(div().font_family(crate::fonts::mono()).text_size(u(11.)).text_color(rgb(theme::faint())).truncate().child(stats_line)),
                        )
                        .child(
                            crate::ui::action_button_compact(SharedString::from(format!("dupe-open-{gi}-{ei}")), "Open", crate::ui::ButtonTone::Secondary)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.dupes_open = false;
                                    this.dupes_note.clear();
                                    this.open(si, cx);
                                })),
                        ),
                );
            }
            let r_dp = crate::design::resolved();
            cards.push(
                crate::ui::apply_surface_rim(
                    div()
                        .p(u(12.))
                        .rounded(u(r_dp.radii.ctrl))
                        .bg(rgb(theme::panel_bg())),
                    &r_dp,
                    r_dp.radii.ctrl,
                )
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(8.))
                            .child(div().flex_1().min_w_0().text_size(u(14.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::text())).truncate().child(group_title))
                            .child(crate::ui::status_pill(reason.clone(), crate::ui::StatusTone::Neutral))
                            .child(crate::ui::badge_count(format!("{} entries", entries.len()), false))
                            .child(
                                div()
                                    .font_family(crate::fonts::mono())
                                    .text_size(u(11.))
                                    .text_color(rgb(if delta_ch > 0 { theme::accent_text() } else { theme::faint() }))
                                    .child(merge_delta),
                            )
                            .child({
                                let key = format!("dupe:{norm_key}");
                                let norm_arm = key.clone();
                                let armed = self.confirm_item.as_deref() == Some(key.as_str());
                                crate::ui::confirm_button_compact(SharedString::from(format!("dupe-merge-{gi}")), "Merge & keep", "Confirm merge?", armed)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.confirm_item.as_deref() != Some(norm_arm.as_str()) {
                                            this.confirm_item = Some(norm_arm.clone());
                                            let k_timer = norm_arm.clone();
                                            this.confirm_item_task = Some(cx.spawn(async move |this, cx| {
                                                cx.background_executor().timer(crate::ui::CONFIRM_FOR).await;
                                                let _ = this.update(cx, |this, cx| {
                                                    if this.confirm_item.as_deref() == Some(k_timer.as_str()) {
                                                        this.confirm_item = None;
                                                        this.confirm_item_task = None;
                                                        cx.notify();
                                                    }
                                                });
                                            }));
                                            cx.notify();
                                            return;
                                        }
                                        this.confirm_item = None;
                                        this.confirm_item_task = None;
                                        let count = this.store.update(cx, |s, cx| s.merge_duplicate_group(&keep_for_merge, &all_keys, cx));
                                        this.dupes_note = format!("Merged {count} {} into kept entry for \"{title_for_merge}\". Downloads were untouched.", if count == 1 { "duplicate" } else { "duplicates" });
                                        if this.duplicate_groups(cx).is_empty() {
                                            this.show_dupes = false;
                                        }
                                        this.relayout = true;
                                        cx.notify();
                                    }))
                            }),
                    )
                    .children(rows)
                    .into_any_element(),
            );
        }

        Some(
            crate::ui::modal_backdrop("dupes-modal")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.dupes_open = false;
                    this.dupes_note.clear();
                    cx.notify();
                }))
                .child(
                    crate::ui::modal_shell_frame("dupes-panel", 780.)
                        .max_h(u(680.))
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(u(10.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(crate::ui::modal_header(
                                            format!(
                                                "Duplicates · {total_groups} {} · {total_entries} {}",
                                                if total_groups == 1 { "group" } else { "groups" },
                                                if total_entries == 1 { "entry" } else { "entries" },
                                            ),
                                            "dupes-close",
                                            cx.listener(|this, _, _, cx| {
                                                this.dupes_open = false;
                                                this.dupes_note.clear();
                                                cx.notify();
                                            }),
                                        )),
                                )
                                .child(crate::ui::status_pill(scope_label, crate::ui::StatusTone::Neutral)),
                        )
                        .child(
                            div()
                                .text_size(u(12.5))
                                .text_color(rgb(theme::muted()))
                                .child("Pick the entry to keep in each group. Read marks, bookmarks, categories, trackers, and newer progress merge by chapter number. Downloads on disk are never deleted."),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap(u(8.))
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(u(6.))
                                        .child(crate::ui::filter_chip_compact("dupe-f-all", format!("All ({n_all})"), self.dupes_filter == 0).on_click(cx.listener(|this, _, _, cx| {
                                            this.dupes_filter = 0;
                                            this.dupes_limit = 30;
                                            cx.notify();
                                        })))
                                        .child(crate::ui::filter_chip_compact("dupe-f-track", format!("Same tracker ({n_track})"), self.dupes_filter == 1).on_click(cx.listener(|this, _, _, cx| {
                                            this.dupes_filter = 1;
                                            this.dupes_limit = 30;
                                            cx.notify();
                                        })))
                                        .child(crate::ui::filter_chip_compact("dupe-f-uninst", format!("Uninstalled ({n_uninst})"), self.dupes_filter == 2).on_click(cx.listener(|this, _, _, cx| {
                                            this.dupes_filter = 2;
                                            this.dupes_limit = 30;
                                            cx.notify();
                                        }))),
                                )
                                .when(!merge_all_batch.is_empty(), |d| {
                                    let armed_all = self.confirm_item.as_deref() == Some("dupe-merge-all");
                                    d.child(
                                        crate::ui::confirm_button_compact(
                                            "dupe-merge-all",
                                            if self.dupes_filter == 0 {
                                                format!("Merge all ({})", merge_all_batch.len())
                                            } else {
                                                format!("Merge filtered ({})", merge_all_batch.len())
                                            },
                                            "Confirm merge all?",
                                            armed_all,
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if this.confirm_item.as_deref() != Some("dupe-merge-all") {
                                                this.confirm_item = Some("dupe-merge-all".into());
                                                this.confirm_item_task = Some(cx.spawn(async move |this, cx| {
                                                    cx.background_executor().timer(crate::ui::CONFIRM_FOR).await;
                                                    let _ = this.update(cx, |this, cx| {
                                                        if this.confirm_item.as_deref() == Some("dupe-merge-all") {
                                                            this.confirm_item = None;
                                                            this.confirm_item_task = None;
                                                            cx.notify();
                                                        }
                                                    });
                                                }));
                                                cx.notify();
                                                return;
                                            }
                                            this.confirm_item = None;
                                            this.confirm_item_task = None;
                                            let mut merged_total = 0usize;
                                            let groups_n = merge_all_batch.len();
                                            this.store.update(cx, |s, cx| {
                                                for (keep, keys) in &merge_all_batch {
                                                    merged_total += s.merge_duplicate_group(keep, keys, cx);
                                                }
                                            });
                                            this.dupes_note = format!(
                                                "Merged {merged_total} {} across {groups_n} {}. Downloads were untouched.",
                                                if merged_total == 1 { "duplicate" } else { "duplicates" },
                                                if groups_n == 1 { "group" } else { "groups" },
                                            );
                                            if this.duplicate_groups(cx).is_empty() {
                                                this.show_dupes = false;
                                            }
                                            this.relayout = true;
                                            cx.notify();
                                        })),
                                    )
                                }),
                        )
                        .when(self.disk_scan.is_some(), |d| {
                            d.child(
                                div()
                                    .font_family(crate::fonts::mono())
                                    .text_size(u(11.5))
                                    .text_color(rgb(theme::accent_text()))
                                    .child("Scanning downloads… Best picks update when complete."),
                            )
                        })
                        .when(!self.dupes_note.is_empty(), |d| {
                            let r_dn = crate::design::resolved();
                            d.child(
                                crate::ui::apply_surface_rim(
                                    div()
                                        .px(u(10.))
                                        .py(u(7.))
                                        .rounded(u(r_dn.radii.ctrl))
                                        .bg(theme::wash_rgba(theme::accent()))
                                        .text_size(u(12.))
                                        .text_color(rgb(theme::accent_text()))
                                        .child(self.dupes_note.clone()),
                                    &r_dn,
                                    r_dn.radii.ctrl,
                                ),
                            )
                        })
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .id("dupes-scroll")
                                        .flex_1()
                                        .min_h_0()
                                        .overflow_y_scroll()
                                        .pr(u(14.))
                                        .track_scroll(&self.dupes_scroll)
                                        .flex()
                                        .flex_col()
                                        .gap(u(10.))
                                        .when(cards.is_empty(), |d| {
                                    if self.dupes_filter != 0 && n_all > 0 {
                                        let reset_btn = crate::ui::action_button("dupes-empty-all", "Show all", crate::ui::ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| {
                                            this.dupes_filter = 0;
                                            this.dupes_limit = 30;
                                            cx.notify();
                                        }));
                                        d.child(crate::ui::empty_state(
                                            "icons/icon-folder.svg",
                                            "No duplicates in this filter",
                                            "Try switching back to All to view the other duplicate groups.",
                                            Some(reset_btn.into_any_element()),
                                        ))
                                    } else {
                                        let close_btn = crate::ui::action_button("dupes-empty-close", "Close", crate::ui::ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| {
                                            this.dupes_open = false;
                                            this.dupes_note.clear();
                                            cx.notify();
                                        }));
                                        d.child(crate::ui::empty_state(
                                            "icons/icon-folder.svg",
                                            "No duplicate titles left",
                                            "Every library series has a unique title and tracker match.",
                                            Some(close_btn.into_any_element()),
                                        ))
                                    }
                                })
                                .children(cards)
                                .when(remaining_groups > 0, |d| {
                                    d.child(
                                        div()
                                            .pt(u(4.))
                                            .flex()
                                            .justify_center()
                                            .child(
                                                crate::ui::action_button_compact(
                                                    "dupes-show-more",
                                                    format!("Show more ({remaining_groups} remaining)"),
                                                    crate::ui::ButtonTone::Secondary,
                                                )
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.dupes_limit = this.dupes_limit.saturating_add(30);
                                                    cx.notify();
                                                })),
                                            ),
                                    )
                                }),
                                )
                                .child(crate::scrollbar("library-dupes", self.dupes_scroll.clone())),
                        )
                )
                .into_any_element(),
        )
    }

}

/// Union-find grouping library series by normalized title key (raw + override) OR shared `(tracker > 0, media_id > 0)`.
pub(super) fn duplicate_indices_union(series: &[Series], ov_titles: &[Option<String>]) -> Vec<Vec<usize>> {
    let n = series.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    let union = |p: &mut [usize], a: usize, b: usize| {
        let (ra, rb) = (find(p, a), find(p, b));
        if ra != rb {
            let (lo, hi) = (ra.min(rb), ra.max(rb));
            p[hi] = lo;
        }
    };
    let mut by_title: HashMap<String, usize> = HashMap::new();
    let mut by_track: HashMap<(i64, i64), usize> = HashMap::new();
    for (i, s) in series.iter().enumerate() {
        let raw_key = Series::title_key(s.title());
        if !raw_key.is_empty() {
            if let Some(&prev) = by_title.get(&raw_key) {
                union(&mut parent, prev, i);
            } else {
                by_title.insert(raw_key.clone(), i);
            }
        }
        if let Some(ov_t) = ov_titles.get(i).and_then(|o| o.as_deref()) {
            let ov_key = Series::title_key(ov_t);
            if !ov_key.is_empty() && ov_key != raw_key {
                if let Some(&prev) = by_title.get(&ov_key) {
                    union(&mut parent, prev, i);
                } else {
                    by_title.insert(ov_key, i);
                }
            }
        }
        for t in &s.tracks {
            if t.tracker > 0 && t.media_id > 0 {
                let tk = (t.tracker, t.media_id);
                if let Some(&prev) = by_track.get(&tk) {
                    union(&mut parent, prev, i);
                } else {
                    by_track.insert(tk, i);
                }
            }
        }
    }
    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..n {
        groups.entry(find(&mut parent, i)).or_default().push(i);
    }
    groups.into_values().filter(|v| v.len() > 1).collect()
}

pub(super) fn duplicate_reason(series: &[Series], ov_titles: &[Option<String>], indices: &[usize]) -> String {
    let mut same_title = false;
    let mut same_track = false;
    let mut titles = HashSet::new();
    let mut tracks = HashSet::new();
    for &i in indices {
        let raw_key = Series::title_key(series[i].title());
        if !raw_key.is_empty() && !titles.insert(raw_key.clone()) {
            same_title = true;
        }
        if let Some(ov_t) = ov_titles.get(i).and_then(|o| o.as_deref()) {
            let ov_key = Series::title_key(ov_t);
            if !ov_key.is_empty() && ov_key != raw_key && !titles.insert(ov_key) {
                same_title = true;
            }
        }
        for t in &series[i].tracks {
            if t.tracker > 0 && t.media_id > 0 && !tracks.insert((t.tracker, t.media_id)) {
                same_track = true;
            }
        }
    }
    match (same_title, same_track) {
        (true, true) => "title + tracker".into(),
        (false, true) => "same tracker".into(),
        _ => "same title".into(),
    }
}

