use super::super::primitives::*;
use super::super::schema;
use super::super::*;

impl Settings {
    // -------------------------------------------------------------------------
    // Page 2: Library
    // -------------------------------------------------------------------------
    pub(in crate::settings) fn page_library(&mut self, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let prefs = self.store.read(cx).prefs().clone();
        let (categories, default_cat, hidden_cats, cat_counts) = {
            let store = self.store.read(cx);
            let cats = store.categories();
            let mut counts: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
            for s in store.library() {
                if !store.is_visible(crate::store::Area::Library, s, false) {
                    continue;
                }
                for &cid in &s.categories {
                    *counts.entry(cid).or_default() += 1;
                }
            }
            (cats, prefs.default_category, prefs.hidden_categories.clone(), counts)
        };
        let category_ids: Vec<i64> = categories.iter().map(|c| c.id).collect();
        let slots: Vec<(f32, f32)> = self.cat_drag.as_ref().map(|d| d.slots.clone()).unwrap_or_default();
        let held = self.cat_drag.as_ref().map(|d| d.from);
        let moves = self.cat_moves;
        let preview_w = self.cat_w.clone();

        let data = self.store.read(cx);
        let cat_hidden = |id: i64| data.hides_category(id) || hidden_cats.contains(&id);
        let start_on_hidden = prefs.start_on.parse().is_ok_and(cat_hidden);
        let start_on = if start_on_hidden { String::new() } else { prefs.start_on.clone() };
        let fixed = |value: &str, label: &str| (value.to_string(), label.to_string());
        let start_q = self.start_on_search.read(cx).text.trim().to_lowercase();
        let all_start_opts: Vec<(String, String)> = std::iter::once(fixed("", "Library"))
            .chain(categories.iter().filter(|c| !cat_hidden(c.id)).map(|c| (c.id.to_string(), c.name.clone())))
            .chain([fixed("updates", "Updates"), fixed("history", "History")])
            .collect();
        let cur_start_label = all_start_opts
            .iter()
            .find(|(v, _)| *v == start_on)
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| "Library".into());
        let filtered_start: Vec<(String, String)> = all_start_opts
            .into_iter()
            .filter(|(_, l)| start_q.is_empty() || l.to_lowercase().contains(&start_q))
            .collect();
        let dd_open = self.start_on_open;
        let startup = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(
                row(
                    "Open KuroYomi on",
                    format!("Where {} starts the next time you open it.", ui::APP_NAME),
                    div()
                        .relative()
                        .child(
                            ui::action_button_compact("start-on-dd", "", ButtonTone::Secondary)
                                .gap(u(6.))
                                .max_w(u(220.))
                                .child(div().min_w_0().truncate().child(cur_start_label))
                                .child(ui::chevron_icon(11., theme::muted(), if dd_open { ui::ChevronDir::Up } else { ui::ChevronDir::Down }))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.start_on_open = !this.start_on_open;
                                    if this.start_on_open {
                                        this.start_on_search.update(cx, |i, cx| {
                                            i.clear(cx);
                                            i.focus(window, cx);
                                        });
                                    }
                                    cx.notify();
                                })),
                        )
                        .when(dd_open, |d| {
                            let r_dd = crate::design::resolved();
                            let pop = ui::apply_surface_rim(
                                div()
                                    .id("start-on-popover")
                                    .w(u(320.))
                                    .p(u(8.))
                                    .rounded(u(r_dd.radii.card))
                                    .bg(rgb(theme::panel_bg()))
                                    .shadow_lg()
                                    .occlude()
                                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                                        this.start_on_open = false;
                                        cx.notify();
                                    })),
                                &r_dd,
                                r_dd.radii.card,
                            )
                            .flex()
                            .flex_col()
                            .gap(u(6.))
                            .child(self.start_on_search.clone())
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .child(
                                        div()
                                            .id("start-on-list")
                                            .track_scroll(&self.start_on_scroll)
                                            .max_h(u(210.))
                                            .overflow_y_scroll()
                                            .pr(u(ui::dynamic_scroll_gutter(f32::from(self.start_on_scroll.max_offset().y))))
                                            .flex()
                                            .flex_col()
                                            .gap(u(2.))
                                            .when(filtered_start.is_empty(), |l| {
                                                l.child(div().px(u(8.)).py(u(6.)).text_size(u(12.)).text_color(rgb(theme::faint())).child("No matching page or category."))
                                            })
                                            .children(filtered_start.into_iter().map(|(value, lbl)| {
                                                let on = start_on == value;
                                                let store = self.store.clone();
                                                div()
                                                    .id(SharedString::from(format!("start-on-opt-{value}")))
                                                    .px(u(10.))
                                                    .py(u(6.))
                                                    .rounded(u(r_dd.radii.ctrl))
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .cursor_pointer()
                                                    .text_size(u(13.))
                                                    .when(on, |r| r.bg(rgb(theme::wash())).text_color(rgb(theme::accent_text())).font_weight(FontWeight::MEDIUM))
                                                    .when(!on, |r| r.text_color(rgb(theme::body())).hover(|s| s.bg(rgb(theme::hover()))))
                                                    .child(div().min_w_0().truncate().child(lbl))
                                                    .when(on, |r| r.child(crate::check(11., theme::accent_text())))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let v = value.clone();
                                                        store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.start_on = v));
                                                        this.start_on_open = false;
                                                        cx.notify();
                                                    }))
                                            })),
                                    )
                                    .child(crate::scrollbar("start-on-scroll", self.start_on_scroll.clone())),
                            );
                            d.child(
                                div()
                                    .absolute()
                                    .top(u(38.))
                                    .right_0()
                                    .child(
                                        gpui::deferred(
                                            gpui::anchored()
                                                .anchor(gpui::Anchor::TopRight)
                                                .snap_to_window_with_margin(u(12.))
                                                .child(pop),
                                        )
                                        .with_priority(3),
                                    ),
                            )
                        }),
                ),
            )
            .when(start_on_hidden, |d| {
                d.child(note_line("Your saved startup category is currently hidden — opening on Library instead."))
            });

        let count_mode_row = row(
            "Library badge count",
            "Choose whether covers, list rows, and the Library header show new chapters since last read or total unread chapters.",
            choice_group(
                [("", "New chapters"), ("total", "Total unread")]
                    .into_iter()
                    .map(|(val, lbl)| {
                        let store = self.store.clone();
                        let active = if val.is_empty() {
                            prefs.library_count_mode != "total"
                        } else {
                            prefs.library_count_mode == val
                        };
                        choice_item(SharedString::from(format!("cnt-mode-{lbl}")), lbl, active)
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.library_count_mode = val.to_string())))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let empty_cats_row = self.toggle_row(
            "empty-cats-sw",
            "Show empty categories",
            "Keep category tabs with zero matches visible while searching or filtering.",
            prefs.show_empty_categories,
            |p, v| p.show_empty_categories = v,
        );
        let tag_sort_row = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_4()
            .child(label("Tag priority sorting", "Comma-separated tags boosted first when sorting by 'Tag priority'."))
            .child(div().flex_none().w(u(320.)).max_w_full().child(self.tag_sort_input.clone()));
        let source_badges = self.toggle_row(
            "src-badge-sw",
            "Source badges",
            "Show a circular source icon on Library covers.",
            prefs.show_source_badge,
            |p, v| p.show_source_badge = v,
        );
        let extra_badges = row(
            "Extra cover badges",
            "Toggle unread count, language, and status pills on Library covers.",
            div()
                .flex()
                .flex_wrap()
                .gap(u(6.))
                .child(ui::filter_chip_compact("b-unread", "Unread", !prefs.hide_unread_badge).on_click({
                    let store = self.store.clone();
                    move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.hide_unread_badge = !p.hide_unread_badge))
                }))
                .child(ui::filter_chip_compact("b-lang", "Language", prefs.show_lang_badge).on_click({
                    let store = self.store.clone();
                    move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.show_lang_badge = !p.show_lang_badge))
                }))
                .child(ui::filter_chip_compact("b-status", "Status", prefs.show_status_badge).on_click({
                    let store = self.store.clone();
                    move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.show_status_badge = !p.show_status_badge))
                })),
        );
        let scanlator_row = row(
            "Scanlator display",
            "How scanlation groups appear on chapter rows.",
            choice_group(
                [("", "Full"), ("title", "Group only"), ("compact", "Hidden")]
                    .into_iter()
                    .map(|(val, lbl)| {
                        let store = self.store.clone();
                        choice_item(SharedString::from(format!("scan-{lbl}")), lbl, prefs.scanlator_display == val)
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.scanlator_display = val.to_string())))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let mark_dups = self.toggle_row(
            "mark_duplicates_read",
            "Mark duplicate chapters read",
            "Mark matching releases by other scanlators when you finish a chapter or mark it read.",
            prefs.mark_duplicates_read,
            |p, v| p.mark_duplicates_read = v,
        );

        let category_rows = categories.into_iter().enumerate().map(|(i, c)| {
            let id = c.id;
            let name: SharedString = c.name.clone().into();
            let raw_name = c.name.clone();
            let count = cat_counts.get(&id).copied().unwrap_or(0);
            let is_default = default_cat == Some(id);
            let is_hidden = hidden_cats.contains(&id);
            let editing = self.editing_cat == Some(id);
            let (a, b) = slots.get(i).copied().unwrap_or((0., 0.));
            let (preview_name, preview_w) = (name.clone(), preview_w.clone());

            let cat_name_tip = name.clone();
            let center = if editing {
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .child(div().flex_1().max_w(u(260.)).child(self.rename_cat.clone()))
                    .child(ui::action_button_compact(("rename-save", id as usize), "Save", ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| this.commit_rename_category(cx))))
                    .child(ui::action_button_compact(("rename-cancel", id as usize), "Cancel", ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                        this.editing_cat = None;
                        cx.notify();
                    })))
                    .into_any_element()
            } else {
                div()
                    .id(("cat-name", id as usize))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(cat_name_tip.clone())).into())
                    .child(div().min_w_0().truncate().child(name))
                    .child(div().flex_none().font_family(fonts::mono()).text_size(u(11.)).text_color(rgb(theme::faint())).child(count.to_string()))
                    .into_any_element()
            };

            let cat_row = div()
                .id(("category-row", id as usize))
                .w_full()
                .h(u(ROW_H))
                .flex()
                .items_center()
                .gap(u(6.))
                .border_b_1()
                .border_color(rgb(theme::rule()))
                .text_size(u(14.))
                .when(!editing, |d| d.cursor(gpui::CursorStyle::OpenHand))
                .when(held == Some(i), |d| d.opacity(0.3))
                .child(
                    div()
                        .id(("cat-grip", id as usize))
                        .flex_none()
                        .tooltip(|_, cx| cx.new(|_| crate::Tip("Drag to reorder".into())).into())
                        .child(grip(1.)),
                )
                .child(center)
                .when(!editing, |d| {
                    d.child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .child(
                                ui::action_button_compact(("rename-category", id as usize), "Rename", ButtonTone::Secondary)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.editing_cat = Some(id);
                                        let val = raw_name.clone();
                                        this.rename_cat.update(cx, |i, cx| {
                                            i.set_text(val, cx);
                                            i.focus(window, cx);
                                        });
                                        cx.notify();
                                    })),
                            )
                            .child(
                                ui::filter_chip_compact(("default-category", id as usize), "Default", is_default)
                                    .tooltip(|_, cx| cx.new(|_| crate::Tip("Assign to newly added series".into())).into())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.store.update(cx, |s, cx| {
                                            s.edit_prefs(cx, |p| p.default_category = if p.default_category == Some(id) { None } else { Some(id) })
                                        });
                                    })),
                            )
                            .child(
                                ui::filter_chip_compact(("hide-category", id as usize), if is_hidden { "Hidden" } else { "Hide" }, is_hidden)
                                    .tooltip(|_, cx| cx.new(|_| crate::Tip("Hide from Library tabs without deleting".into())).into())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.store.update(cx, |s, cx| {
                                            s.edit_prefs(cx, |p| match p.hidden_categories.iter().position(|x| *x == id) {
                                                Some(pos) => drop(p.hidden_categories.remove(pos)),
                                                None => p.hidden_categories.push(id),
                                            })
                                        });
                                    })),
                            ),
                    )
                })
                .child({
                    let armed = self.confirm_del_cat == Some(id);
                    ui::action_button_compact(
                        ("delete-category", id as usize),
                        if armed { "Confirm?" } else { "Delete" },
                        if armed { ButtonTone::DangerSolid } else { ButtonTone::Danger },
                    )
                    .flex_none()
                    .tooltip(move |_, cx| {
                        let tip = if armed { "Confirm delete category? (can undo)" } else { "Delete category" };
                        cx.new(|_| crate::Tip(tip.into())).into()
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.confirm_del_cat != Some(id) {
                            this.clear_confirms();
                            this.confirm_del_cat = Some(id);
                            this.arm_confirm_timer(cx);
                            return cx.notify();
                        }
                        this.confirm_del_cat = None;
                        this.confirm_task = None;
                        if this.editing_cat == Some(id) {
                            this.editing_cat = None;
                        }
                        if let Some(undo) = this.store.update(cx, |s, cx| s.remove_category_undoable(id, cx)) {
                            this.cat_undo_seq = this.cat_undo_seq.wrapping_add(1);
                            this.cat_undo = Some(undo);
                            this.cat_undo_task = Some(cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(CAT_UNDO_FOR).await;
                                let _ = this.update(cx, |this, cx| {
                                    this.cat_undo_task = None;
                                    if this.cat_undo.take().is_some() {
                                        crate::sync::run(this.store.clone(), cx);
                                        cx.notify();
                                    }
                                });
                            }));
                        }
                        cx.notify();
                    }))
                })
                .when(!editing, |d| {
                    d.on_drag(DraggedCategory(id), move |_, _, _, cx| {
                        cx.new(|_| CategoryDragPreview(preview_name.clone(), preview_w.clone()))
                    })
                });

            div()
                .relative()
                .w_full()
                .min_h(u(ROW_H))
                .child(cat_row)
                .with_animation(
                    SharedString::from(format!("cat-slide-{i}-{moves}")),
                    Animation::new(Duration::from_millis(SLIDE_MS)).with_easing(gpui::ease_out_quint()),
                    move |d, t| d.top(u((a + (b - a) * t) * ROW_H)),
                )
        });

        let (drag_ids, drop_ids) = (category_ids.clone(), category_ids);
        let categories_card = div()
            .w_full()
            .py(u(10.))
            .child(
                div()
                    .w_full()
                    .relative()
                    .on_drag_move(cx.listener(move |this, ev: &DragMoveEvent<DraggedCategory>, _, cx| {
                        this.cat_w.set(f32::from(ev.bounds.size.width));
                        let n = drag_ids.len();
                        let Some(from) = drag_ids.iter().position(|id| *id == ev.drag(cx).0) else { return };
                        let over = if ev.bounds.contains(&ev.event.position) {
                            let row = f32::from(ev.event.position.y - ev.bounds.origin.y) / f32::from(u(ROW_H));
                            (row.floor().max(0.) as usize).min(n - 1)
                        } else {
                            from
                        };
                        this.drag_category_to(from, over, n, cx);
                    }))
                    .on_drop(cx.listener(move |this, from: &DraggedCategory, _, cx| {
                        let over = this.cat_drag.take().map(|d| d.over);
                        this.cat_moves += 1;
                        if let Some(to) = over.and_then(|i| drop_ids.get(i).copied()).filter(|to| *to != from.0) {
                            this.store.update(cx, |s, cx| s.reorder_category(from.0, to, cx));
                            crate::sync::run(this.store.clone(), cx);
                        }
                        cx.notify();
                    }))
                    .children(category_rows),
            )
            .child(
                div()
                    .pt(u(12.))
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .child(div().flex_1().max_w(u(420.)).child(self.new_category.clone()))
                    .child(ui::action_button("add-category", "Add category", ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.add_category(cx)))),
            )
            .when_some(self.cat_undo.as_ref().map(|u| (self.cat_undo_seq, u.category.name.clone())), |d, (seq, name)| {
                let show_cd = matches!(
                    crate::design::resolved().families.bulk_undo,
                    crate::design::Variant::B | crate::design::Variant::C | crate::design::Variant::D
                );
                d.child(
                    div().pt(u(10.)).child(
                        ui::undo_banner_toned(
                            "settings-cat-undo",
                            format!("Deleted category \"{name}\""),
                            ui::ToastTone::Warn,
                            show_cd.then(|| (SharedString::from(format!("cat-undo-cd-{seq}")), CAT_UNDO_FOR)),
                            ui::action_button_compact("cat-undo-btn", "Undo", ButtonTone::AccentText)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.cat_undo_task = None;
                                    if let Some(undo) = this.cat_undo.take() {
                                        if !this.store.update(cx, |s, cx| s.restore_category(undo, cx)) {
                                            cx.emit(SettingsEvent::Toast {
                                                message: "Could not restore category because that name is now in use.".into(),
                                                is_error: true,
                                            });
                                        } else {
                                            crate::sync::run(this.store.clone(), cx);
                                        }
                                    }
                                    cx.notify();
                                }))
                                .into_any_element(),
                            ui::icon_button_compact(
                                "cat-undo-dismiss",
                                "icons/close.svg",
                                ButtonTone::Ghost,
                                ui::ControlState::Normal,
                            )
                            .tooltip(|_, cx| cx.new(|_| crate::Tip("Dismiss".into())).into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                    this.cat_undo_task = None;
                                    if this.cat_undo.take().is_some() {
                                        crate::sync::run(this.store.clone(), cx);
                                    }
                                    cx.notify();
                                }))
                                .into_any_element(),
                        ),
                    ),
                )
            });

        let fetch_metadata = self.toggle_row(
            "fetch-meta-sw",
            "Fetch metadata on add",
            "Load series details automatically when adding from Browse.",
            !prefs.skip_fetch_metadata,
            |p, v| p.skip_fetch_metadata = !v,
        );
        let fetch_chapters = self.toggle_row(
            "fetch-ch-sw",
            "Fetch chapters on add",
            "Load the chapter list automatically when adding from Browse.",
            !prefs.skip_fetch_chapters,
            |p, v| p.skip_fetch_chapters = !v,
        );
        let auto_update_row = row(
            "Automatic library refresh",
            format!("Check sources on a schedule while {} is open. Startup check is controlled separately below.", ui::APP_NAME),
            choice_group(
                [(0u32, "Off"), (12, "12h"), (24, "Daily"), (72, "3 days")]
                    .into_iter()
                    .map(|(h, lbl)| {
                        let store = self.store.clone();
                        choice_item(("aup", h as usize), lbl, prefs.auto_update_hours == h)
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.auto_update_hours = h)))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let launch_check = self.toggle_row(
            "launch-check-sw",
            "Check for updates on startup",
            format!("Automatically look for new chapters once after extensions load when {} opens.", ui::APP_NAME),
            !prefs.launch_check_off,
            |p, v| p.launch_check_off = !v,
        );
        let paused_checks = {
            let store_r = self.store.read(cx);
            let library = store_r.library();
            let mut sources: Vec<(String, String, usize)> = Vec::new();
            for s in &library {
                if s.source == crate::local::SOURCE_ID || store_r.hides(crate::store::Area::Sources, &s.source) {
                    continue;
                }
                match sources.iter_mut().find(|(id, ..)| *id == s.source) {
                    Some((_, _, n)) => *n += 1,
                    None => sources.push((s.source.clone(), s.source_name.clone(), 1)),
                }
            }
            for sid in &prefs.paused_sources {
                if sid != crate::local::SOURCE_ID
                    && !store_r.hides(crate::store::Area::Sources, sid)
                    && !sources.iter().any(|(id, ..)| id == sid)
                {
                    sources.push((sid.clone(), sid.clone(), 0));
                }
            }
            sources.sort_by(|a, b| crate::chapter_num::natural_cmp(&a.1, &b.1));
            let source_chips: Vec<_> = sources
                .into_iter()
                .map(|(id, name, count)| {
                    let on = prefs.paused_sources.contains(&id);
                    let store = self.store.clone();
                    ui::filter_chip_compact(SharedString::from(format!("pause-src-{id}")), format!("{name} · {count}"), on)
                        .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| crate::store::flip(&mut p.paused_sources, id.clone()))))
                })
                .collect();
            let cat_chips: Vec<_> = store_r
                .categories()
                .into_iter()
                .map(|c| {
                    let id = c.id;
                    let on = prefs.paused_categories.contains(&id);
                    let count = library.iter().filter(|s| s.categories.contains(&id)).count();
                    let store = self.store.clone();
                    ui::filter_chip_compact(SharedString::from(format!("pause-cat-{id}")), format!("{} · {count}", c.name), on)
                        .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| crate::store::flip(&mut p.paused_categories, id))))
                })
                .collect();
            let remote_n = library.iter().filter(|s| s.source != crate::local::SOURCE_ID).count();
            let out_n = library.iter().filter(|s| s.source != crate::local::SOURCE_ID && prefs.pauses(s)).count();
            let checked_n = remote_n.saturating_sub(out_n);
            let note = if remote_n == 0 {
                "Paused sources and categories are skipped during automatic, full-library, category, and bulk checks.".to_string()
            } else if out_n == 0 {
                format!("All {remote_n} series are included in checks. Click a source or category to pause it.")
            } else {
                format!("{checked_n} of {remote_n} series checked, {out_n} paused.")
            };
            div()
                .w_full()
                .py(u(14.))
                .flex()
                .flex_col()
                .gap(u(10.))
                .child(label("Paused sources & categories", note))
                .when(!source_chips.is_empty(), |d| {
                    d.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(u(6.))
                            .child(div().font_family(fonts::mono()).text_size(u(10.5)).text_color(rgb(theme::faint())).child("SOURCES"))
                            .child(div().flex().flex_wrap().gap(u(6.)).children(source_chips)),
                    )
                })
                .when(!cat_chips.is_empty(), |d| {
                    d.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(u(6.))
                            .child(div().font_family(fonts::mono()).text_size(u(10.5)).text_color(rgb(theme::faint())).child("CATEGORIES"))
                            .child(div().flex().flex_wrap().gap(u(6.)).children(cat_chips)),
                    )
                })
        };
        let forecast = self.toggle_row(
            "smart-upd-sw",
            "Smart Update",
            "Skip scheduled checks before a predicted release. Manual refresh always checks.",
            prefs.smart_updates,
            |p, v| p.smart_updates = v,
        );
        let smart_updates = row(
            "Skip during global update",
            "Exclude series matching these rules to keep refreshes fast.",
            div()
                .flex()
                .flex_wrap()
                .gap(u(6.))
                .child(ui::filter_chip_compact("su-comp", "Completed", prefs.update_skip_completed).on_click({
                    let store = self.store.clone();
                    move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.update_skip_completed = !p.update_skip_completed))
                }))
                .child(ui::filter_chip_compact("su-unr", "Has unread", prefs.update_skip_with_unread).on_click({
                    let store = self.store.clone();
                    move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.update_skip_with_unread = !p.update_skip_with_unread))
                }))
                .child(ui::filter_chip_compact("su-ns", "Not started", prefs.update_skip_not_started).on_click({
                    let store = self.store.clone();
                    move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.update_skip_not_started = !p.update_skip_not_started))
                })),
        );

        vec![
            section("Display & startup", "", many(vec![
                self.tracked_row(schema::ids::LIB_START_ON, startup),
                self.tracked_row(schema::ids::LIB_COUNT_MODE, count_mode_row),
                self.tracked_row(schema::ids::LIB_EMPTY_CATS, empty_cats_row),
                self.tracked_row(schema::ids::LIB_TAG_SORT, tag_sort_row),
                self.tracked_row(schema::ids::LIB_SRC_BADGE, source_badges),
                self.tracked_row(schema::ids::LIB_EXTRA_BADGES, extra_badges),
                self.tracked_row(schema::ids::LIB_SCANLATOR, scanlator_row),
                self.tracked_row(schema::ids::LIB_MARK_DUPS, mark_dups),
            ])),
            section(
                "Categories",
                "Drag to reorder shelves, mark a default for new additions, or hide without deleting. Syncs via SyncYomi.",
                one(self.tracked_row(schema::ids::LIB_CATEGORIES, categories_card)),
            ),
            section("Global update", "", many(vec![
                self.tracked_row(schema::ids::LIB_FETCH_META, fetch_metadata),
                self.tracked_row(schema::ids::LIB_FETCH_CH, fetch_chapters),
                self.tracked_row(schema::ids::LIB_AUTO_REFRESH, auto_update_row),
                self.tracked_row(schema::ids::LIB_LAUNCH_CHECK, launch_check),
                self.tracked_row(schema::ids::LIB_PAUSED_CHECKS, paused_checks),
                self.tracked_row(schema::ids::LIB_SMART_UPDATE, forecast),
                self.tracked_row(schema::ids::LIB_UPDATE_FILTERS, smart_updates),
            ])),
        ]
    }

}
