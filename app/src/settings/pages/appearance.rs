use crate::design;
use super::super::primitives::*;
use super::super::schema;
use super::super::*;

impl Settings {
    // -------------------------------------------------------------------------
    // Page 1: Appearance
    // -------------------------------------------------------------------------
    pub(in crate::settings) fn page_appearance(&mut self, window: &Window, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let prefs = self.store.read(cx).prefs().clone();
        let (theme_id, accent_id) = (prefs.theme.clone(), prefs.accent.clone());
        let filter = self.theme_filter;

        let mode_bar = choice_group(vec![
            choice_item("tf-all", "All themes", filter == ThemeFilter::All)
                .on_click(cx.listener(|this, _, _, cx| { this.theme_filter = ThemeFilter::All; cx.notify(); }))
                .into_any_element(),
            choice_item("tf-dark", "Dark", filter == ThemeFilter::Dark)
                .on_click(cx.listener(|this, _, _, cx| { this.theme_filter = ThemeFilter::Dark; cx.notify(); }))
                .into_any_element(),
            choice_item("tf-light", "Light", filter == ThemeFilter::Light)
                .on_click(cx.listener(|this, _, _, cx| { this.theme_filter = ThemeFilter::Light; cx.notify(); }))
                .into_any_element(),
        ]);

        let filtered_themes: Vec<_> = theme::THEMES
            .iter()
            .filter(|t| match filter {
                ThemeFilter::All => true,
                ThemeFilter::Dark => !t.is_light,
                ThemeFilter::Light => t.is_light,
            })
            .collect();

        let r_design = design::resolved();
        let narrow = crate::content_width(window) / crate::zoom().max(0.5) < 780.;
        let theme_cols = if narrow { 2 } else { 3 };
        let show_add_custom_tile = filter != ThemeFilter::Light;
        let theme_items: Vec<Option<&theme::Theme>> = filtered_themes
            .iter()
            .copied()
            .map(Some)
            .chain(show_add_custom_tile.then_some(None))
            .collect();
        let theme_rows = theme_items.chunks(theme_cols).map(|chunk| {
            let pad = theme_cols.saturating_sub(chunk.len());
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .gap(u(12.))
                .children(chunk.iter().map(|entry| {
                    let Some(t) = entry else {
                        return div()
                            .id("theme-card-add-custom")
                            .flex_1()
                            .min_w(u(120.))
                            .max_w_full()
                            .overflow_hidden()
                            .p(u(12.))
                            .rounded(u(r_design.radii.card))
                            .border_1()
                            .border_dashed()
                            .border_color(ui::control_border_color(&r_design))
                            .bg(rgb(theme::panel_bg()))
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(u(6.))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(theme::hover())))
                            .child(
                                div()
                                    .relative()
                                    .size(u(18.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(div().w(u(14.)).h(gpui::px(2.)).rounded(gpui::px(1.)).bg(rgb(theme::accent_text())))
                                    .child(div().absolute().w(gpui::px(2.)).h(u(14.)).rounded(gpui::px(1.)).bg(rgb(theme::accent_text()))),
                            )
                            .child(
                                div()
                                    .text_size(u(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(theme::body()))
                                    .child("Custom"),
                            )
                            .child(
                                div()
                                    .text_size(u(11.))
                                    .text_color(rgb(theme::faint()))
                                    .child("Create or import theme"),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.custom_open = true;
                                this.pending_scroll.set(Some((schema::ids::APP_CUSTOM_THEME, 0)));
                                cx.notify();
                            }))
                            .into_any_element();
                    };
                    let on = theme_id == t.id || ((theme_id.is_empty() || theme_id == "nano") && t.id == "kuro");
                    let (id, cur_accent) = (t.id, accent_id.clone());
                    let theme_tip: SharedString = t.name.into();
                    div()
                        .id(SharedString::from(format!("theme-card-{id}")))
                        .flex_1()
                        .min_w(u(120.))
                        .max_w_full()
                        .overflow_hidden()
                        .p(u(12.))
                        .rounded(u(r_design.radii.card))
                        .when(r_design.edge_style != design::EdgeStyle::SolidFill, |d| {
                            d.border_1().border_color(if on && r_design.allows_colored_outer_ring {
                                theme::with_alpha(theme::accent(), (r_design.max_accent_border_alpha * 255.).round() as u8)
                            } else if on {
                                theme::rim_strong()
                            } else {
                                ui::control_border_color(&r_design)
                            })
                        })
                        .bg(rgb(t.bg))
                        .flex()
                        .flex_col()
                        .gap(u(10.))
                        .cursor_pointer()
                        .when(r_design.edge_style != design::EdgeStyle::SolidFill, |d| {
                            d.hover(|s| s.border_color(theme::rim_strong()))
                        })
                        .when(r_design.edge_style == design::EdgeStyle::SolidFill, |d| {
                            d.hover(|s| s.bg(rgb(theme::hover())))
                        })
                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(theme_tip.clone())).into())
                        .on_click(cx.listener(move |this, _, _, cx| this.apply_theme(id, &cur_accent, cx)))
                        .child(
                            div()
                                .w_full()
                                .h(u(68.))
                                .rounded(u(r_design.radii.ctrl))
                                .border_1()
                                .border_color(rgb(t.border))
                                .bg(rgb(t.panel_bg))
                                .overflow_hidden()
                                .flex()
                                .child(
                                    div()
                                        .w(u(28.))
                                        .h_full()
                                        .p(u(6.))
                                        .bg(rgb(t.surface))
                                        .border_r_1()
                                        .border_color(rgb(t.rule))
                                        .flex()
                                        .flex_col()
                                        .gap(u(6.))
                                        .child(div().h(u(5.)).w(u(12.)).rounded(u(r_design.radii.badge.min(2.5))).bg(rgb(t.accent)))
                                        .child(div().h(u(4.)).w_full().rounded(u(r_design.radii.badge.min(2.))).bg(rgb(t.line)))
                                        .child(div().h(u(4.)).w(u(13.)).rounded(u(r_design.radii.badge.min(2.))).bg(rgb(t.border)))
                                        .child(div().h(u(4.)).w(u(11.)).rounded(u(r_design.radii.badge.min(2.))).bg(rgb(t.border))),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .p(u(8.))
                                        .flex()
                                        .flex_col()
                                        .justify_between()
                                        .gap(u(6.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(u(6.))
                                                .child(div().h(u(6.)).w(u(48.)).rounded(u(r_design.radii.badge.min(3.))).bg(rgb(t.accent)))
                                                .child(div().h(u(5.)).w(u(22.)).rounded(u(r_design.radii.badge.min(2.5))).bg(rgb(t.line))),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .flex()
                                                .gap(u(5.))
                                                .child(div().h_full().flex_1().rounded(u(r_design.radii.badge)).bg(rgb(t.surface)).border_1().border_color(rgb(t.border)))
                                                .child(div().h_full().flex_1().rounded(u(r_design.radii.badge)).bg(rgb(t.surface)).border_1().border_color(rgb(t.border)))
                                                .child(div().h_full().flex_1().rounded(u(r_design.radii.badge)).bg(rgb(t.surface)).border_1().border_color(rgb(t.border))),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(u(6.))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(u(13.))
                                        .font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                        .text_color(rgb(t.text))
                                        .child(t.name),
                                )
                                .when(on, |d| d.child(crate::check(12., theme::accent()))),
                        )
                        .into_any_element()
                }))
                .children((0..pad).map(|_| div().flex_1().min_w_0()))
        });

        let custom_list: Vec<_> = theme::custom_themes()
            .into_iter()
            .filter(|t| match filter {
                ThemeFilter::All => true,
                ThemeFilter::Dark => !t.is_light,
                ThemeFilter::Light => t.is_light,
            })
            .collect();
        let custom_cards = (!custom_list.is_empty()).then(|| {
            div().flex().flex_wrap().gap(u(8.)).children(custom_list.into_iter().map(|t| {
                let on = theme_id == t.id;
                let armed = self.confirm_del_theme.as_deref() == Some(t.id.as_str());
                let (id, arm_id, del_id, cur_accent) = (t.id.clone(), t.id.clone(), t.id.clone(), accent_id.clone());
                let del_grp = SharedString::from(format!("ctheme-del-g-{del_id}"));
                let name_tip: SharedString = t.name.clone().into();
                div()
                    .id(SharedString::from(format!("ctheme-{id}")))
                    .max_w_full()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .px(u(10.))
                    .py(u(6.))
                    .rounded(u(r_design.radii.ctrl))
                    .when(r_design.edge_style != design::EdgeStyle::SolidFill, |d| {
                        d.border_1().border_color(if on && r_design.allows_colored_outer_ring {
                            theme::with_alpha(theme::accent(), (r_design.max_accent_border_alpha * 255.).round() as u8)
                        } else if on {
                            theme::rim_strong()
                        } else {
                            ui::control_border_color(&r_design)
                        })
                    })
                    .bg(rgb(t.bg))
                    .cursor_pointer()
                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(name_tip.clone())).into())
                    .on_click(cx.listener(move |this, _, _, cx| this.apply_theme(&id, &cur_accent, cx)))
                    .child(div().size(u(10.)).rounded(u(r_design.radii.pill)).bg(rgb(t.accent)))
                    .child(div().min_w_0().max_w(u(180.)).truncate().text_size(u(12.5)).text_color(rgb(t.text)).child(t.name))
                    .child(
                        div()
                            .id(SharedString::from(format!("ctheme-del-{del_id}")))
                            .group(del_grp.clone())
                            .ml(u(2.))
                            .h(u(20.))
                            .when(!armed, |d| d.w(u(20.)).text_color(rgb(t.muted)))
                            .when(armed, |d| {
                                let fill = theme::danger();
                                let fg = theme::on(fill);
                                d.px(u(6.))
                                    .bg(rgb(fill))
                                    .text_size(u(10.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(fg))
                                    .hover(move |s| s.bg(rgb(ui::hover_solid(fill, fg))).text_color(rgb(fg)))
                            })
                            .rounded(u(r_design.radii.badge))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .when(!armed, |d| {
                                d.hover(|s| s.bg(rgb(theme::danger_wash())).text_color(rgb(theme::danger_text())))
                            })
                            .tooltip(move |_, cx| {
                                let tip = if armed { ui::confirm_label("delete") } else { "Delete custom theme".to_string() };
                                cx.new(|_| crate::Tip(tip.into())).into()
                            })
                            .map(|d| {
                                if armed {
                                    d.child(ui::CONFIRM_COMPACT)
                                } else {
                                    d.child(
                                        gpui::svg()
                                            .path("icons/close.svg")
                                            .flex_none()
                                            .size(u(11.))
                                            .text_color(rgb(t.muted))
                                            .group_hover(del_grp, |s| s.text_color(rgb(theme::danger_text()))),
                                    )
                                }
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                if this.confirm_del_theme.as_deref() != Some(arm_id.as_str()) {
                                    this.clear_confirms();
                                    this.confirm_del_theme = Some(arm_id.clone());
                                    this.arm_confirm_timer(cx);
                                    return cx.notify();
                                }
                                this.confirm_del_theme = None;
                                this.confirm_task = None;
                                this.delete_custom_theme(del_id.clone(), cx);
                            })),
                    )
            }))
        });

        let theme_picker = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(12.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(u(10.))
                    .child(label("Theme", "Choose from 13 built-in palettes or your custom themes."))
                    .child(mode_bar),
            )
            .children(theme_rows)
            .children(custom_cards)
            .when_some(theme::custom_themes_error(), |d, msg| d.child(warn_line(&msg)));

        let pure_black_on = prefs.pure_black;
        let is_light = theme::is_light();
        let pure_black_row = div()
            .when(is_light, |d| d.opacity(0.55))
            .child(row(
                "Pure black dark mode",
                if is_light {
                    "Applies to dark themes — your saved setting stays preserved when switching back to dark."
                } else {
                    "Use true black (#000000) backgrounds with any dark theme while keeping its accent and text colors."
                },
                div().child(ui::toggle_switch("pure-black-sw", pure_black_on, None).when(!is_light, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        let next = !pure_black_on;
                        let (t, a) = this.store.update(cx, |s, cx| {
                            s.edit_prefs(cx, |p| p.pure_black = next);
                            (s.prefs().theme.clone(), s.prefs().accent.clone())
                        });
                        theme::set_pure_black(next);
                        theme::apply(&t, &a);
                        cx.emit(SettingsEvent::ApplyAppIcon);
                        cx.refresh_windows();
                    }))
                })),
            ));

        let accent_rows = theme::ACCENTS.chunks(4).map(|chunk| {
            div().flex().flex_wrap().gap(u(8.)).children(chunk.iter().map(|&(id, name, color)| {
                let on = accent_id == id;
                let (cur_theme, swatch) = (theme_id.clone(), if color == 0 { theme::find(&theme_id).accent } else { color });
                ui::filter_chip_compact(
                    SharedString::from(format!("accent-swatch-{}", if id.is_empty() { "theme" } else { id })),
                    "",
                    on,
                )
                .min_w(u(96.))
                .h(u(30.))
                .px(u(11.))
                .gap(u(7.))
                .child(div().size(u(10.)).rounded(u(r_design.radii.pill)).bg(rgb(swatch)))
                .child(name)
                .when(on, |d| {
                    d.child(gpui::svg().path("icons/check.svg").flex_none().size(u(11.)).text_color(rgb(theme::accent_text())))
                })
                .on_click(cx.listener(move |this, _, _, cx| this.apply_theme(&cur_theme, id, cx)))
            }))
        });
        let accent_picker = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(label("Accent color", "Override the active theme's highlight color."))
            .children(accent_rows);

        let custom_editor = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(u(10.))
                    .child(label("Custom theme creator", "Build, export, or import your own color palette."))
                    .child(
                        div()
                            .flex()
                            .gap(u(6.))
                            .child(ui::action_button_compact("ct-export", "Copy JSON", ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                                let name = this.custom_name.read(cx).text.trim().to_string();
                                let json = theme::export_current_json(if name.is_empty() { "Custom" } else { &name });
                                cx.write_clipboard(gpui::ClipboardKind::Standard, gpui::ClipboardItem::new_string(json));
                                this.custom_note = "Copied current theme JSON to clipboard.".into();
                                cx.emit(SettingsEvent::Toast {
                                    message: "Copied current theme JSON to clipboard.".into(),
                                    is_error: false,
                                });
                                cx.notify();
                            })))
                            .child(
                                ui::action_button_compact(
                                    "ct-toggle",
                                    if self.custom_open { "Hide editor" } else { "New theme" },
                                    if self.custom_open { ButtonTone::AccentText } else { ButtonTone::Secondary },
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.custom_open = !this.custom_open;
                                    cx.notify();
                                })),
                            ),
                    ),
            )
            .when(self.custom_open, |d| {
                let bg_hex = theme::parse_hex_color(&self.custom_bg.read(cx).text);
                let surf_hex = theme::parse_hex_color(&self.custom_surface.read(cx).text);
                let acc_hex = theme::parse_hex_color(&self.custom_accent.read(cx).text);
                let labeled_hex = |lbl: &'static str, swatch: Option<u32>, input: Entity<TextInput>| {
                    div()
                        .w(u(122.))
                        .flex()
                        .flex_col()
                        .gap(u(4.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(u(5.))
                                .font_family(fonts::mono())
                                .text_size(u(10.5))
                                .text_color(rgb(theme::muted()))
                                .when_some(swatch, |d, c| {
                                    d.child(
                                        div()
                                            .size(u(9.))
                                            .rounded(u(r_design.radii.badge.min(2.5)))
                                            .bg(rgb(c))
                                            .when(r_design.edge_style != design::EdgeStyle::SolidFill, |d| {
                                                d.border_1().border_color(ui::control_border_color(&r_design))
                                            }),
                                    )
                                })
                                .child(lbl),
                        )
                        .child(input)
                };
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_end()
                        .gap(u(8.))
                        .child(
                            div()
                                .w(u(160.))
                                .flex()
                                .flex_col()
                                .gap(u(4.))
                                .child(div().font_family(fonts::mono()).text_size(u(10.5)).text_color(rgb(theme::muted())).child("Name"))
                                .child(self.custom_name.clone()),
                        )
                        .child(labeled_hex("Background", bg_hex, self.custom_bg.clone()))
                        .child(labeled_hex("Surface", surf_hex, self.custom_surface.clone()))
                        .child(labeled_hex("Accent", acc_hex, self.custom_accent.clone()))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(u(4.))
                                .child(div().font_family(fonts::mono()).text_size(u(10.5)).text_color(rgb(theme::muted())).child("Base"))
                                .child(choice_group(vec![
                                    choice_item("ct-dark", "Dark", !self.custom_light)
                                        .on_click(cx.listener(|this, _, _, cx| { this.custom_light = false; cx.notify(); }))
                                        .into_any_element(),
                                    choice_item("ct-light", "Light", self.custom_light)
                                        .on_click(cx.listener(|this, _, _, cx| { this.custom_light = true; cx.notify(); }))
                                        .into_any_element(),
                                ])),
                        )
                        .child(ui::action_button_compact("ct-create", "Create", ButtonTone::Primary).on_click(cx.listener(|this, _, _, cx| this.create_custom_theme(cx)))),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .child(div().flex_1().child(self.custom_import.clone()))
                        .child(ui::action_button_compact("ct-import", "Import JSON", ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| this.import_custom_theme(cx)))),
                )
            })
            .when(!self.custom_note.is_empty(), |d| d.child(note_line(&self.custom_note)));

        let series_page = self.toggle_row(
            "hero-sw",
            "Cover backdrop",
            "Show the cover, blurred and faded, behind the top of a series page.",
            !prefs.hide_cover_hero,
            |p, v| p.hide_cover_hero = !v,
        );
        let adaptive_row = self.toggle_row(
            "adaptive-sw",
            "Cover-adaptive accent",
            "Tint each series page’s buttons and links with a color sampled from its cover.",
            prefs.adaptive_accent,
            |p, v| p.adaptive_accent = v,
        );
        let sidebar_row = row(
            "Sidebar navigation items",
            "Show or hide optional tabs from the left navigation rail.",
            div()
                .flex()
                .flex_wrap()
                .gap(u(6.))
                .child(ui::filter_chip_compact("nav-upd", "Updates", !prefs.hide_updates_nav).on_click(cx.listener(|this, _, _, cx| this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.hide_updates_nav = !p.hide_updates_nav)))))
                .child(ui::filter_chip_compact("nav-feed", "Feed", !prefs.hide_feed_nav).on_click(cx.listener(|this, _, _, cx| this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.hide_feed_nav = !p.hide_feed_nav)))))
                .child(ui::filter_chip_compact("nav-hist", "History", !prefs.hide_history_nav).on_click(cx.listener(|this, _, _, cx| this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.hide_history_nav = !p.hide_history_nav))))),
        );

        let rel_ts_row = self.toggle_row(
            "rel-ts-sw",
            "Relative timestamps",
            "Show dates like '3 days ago' for recent chapters and history.",
            prefs.use_relative_timestamps(),
            |p, v| {
                p.relative_timestamps = v;
                p.absolute_timestamps = !v;
            },
        );
        let cur_dfmt = prefs.date_format.clone();
        let date_fmt_row = row(
            "Date format",
            "Format used for older dates or when relative timestamps are off.",
            choice_group(
                [("", "YYYY-MM-DD"), ("dmy", "DD/MM/YYYY"), ("mdy", "MM/DD/YYYY"), ("short", "DD MMM YYYY")]
                    .into_iter()
                    .map(|(k, lbl)| {
                        let store = self.store.clone();
                        choice_item(SharedString::from(format!("dfmt-{k}")), lbl, cur_dfmt == k)
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.date_format = k.into())))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let time_fmt_row = row(
            "Time format",
            "Show clock times in History using 12-hour or 24-hour format.",
            choice_group(
                [("", "Off"), ("12h", "12-hour"), ("24h", "24-hour")]
                    .into_iter()
                    .map(|(k, lbl)| {
                        let store = self.store.clone();
                        choice_item(SharedString::from(format!("tfmt-{k}")), lbl, prefs.time_format == k)
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.time_format = k.into())))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );

        let font_rows: Vec<AnyElement> = fonts::SLOTS
            .into_iter()
            .enumerate()
            .map(|(slot, (key, name, default))| {
                let current = prefs.fonts.get(key).cloned();
                let open = self.font_open == Some(slot);
                let font_btn_r = r_design.radii.btn;
                let font_pill_r = r_design.radii.pill;
                let list = open.then(|| {
                    let lead = usize::from(self.font_search.read(cx).text.trim().is_empty());
                    let rows = uniform_list(
                        ("font-list", slot),
                        self.font_matches.len() + lead,
                        cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                            let current = this.store.read(cx).prefs().fonts.get(key).cloned();
                            range
                                .map(|ix| {
                                    let row = div().id(("font", ix)).w_full().h(u(34.)).px(u(12.)).rounded(u(font_btn_r)).flex().items_center().gap_3();
                                    let pick = |row: Stateful<gpui::Div>, on: bool| {
                                        row.cursor_pointer()
                                            .when(on, |d| d.bg(rgb(theme::hover())).font_weight(FontWeight::SEMIBOLD))
                                            .when(!on, |d| d.text_color(rgb(theme::muted())).hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text()))))
                                    };
                                    if ix < lead {
                                        return pick(row, current.is_none())
                                            .child(format!("{default} (default)"))
                                            .on_click(cx.listener(move |this, _, _, cx| this.choose_font(slot, None, cx)))
                                            .into_any_element();
                                    }
                                    let name = this.font_matches[ix - lead];
                                    let row = row
                                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(name.into())).into())
                                        .child(div().flex_1().min_w_0().truncate().child(name));
                                    if fonts::installed(&this.font_files, name) {
                                        pick(row, current.as_deref() == Some(name))
                                            .on_click(cx.listener(move |this, _, _, cx| this.choose_font(slot, Some(name), cx)))
                                            .into_any_element()
                                    } else if this.downloading.contains(&name) {
                                        row.text_color(rgb(theme::faint())).child(div().text_size(u(12.)).child("Downloading…")).into_any_element()
                                    } else {
                                        row.text_color(rgb(theme::faint()))
                                            .child(
                                                div()
                                                    .id(("font-download", ix))
                                                    .flex_none()
                                                    .size(u(26.))
                                                    .rounded(u(font_pill_r))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(rgb(theme::hover())))
                                                    .tooltip(move |_, cx| {
                                                        cx.new(|_| crate::Tip(format!("Download {name}").into())).into()
                                                    })
                                                    .child(gpui::svg().path("icons/download.svg").size(u(16.)).text_color(rgb(theme::muted())))
                                                    .on_click(cx.listener(move |this, _, _, cx| this.download_font(slot, name, cx))),
                                            )
                                            .into_any_element()
                                    }
                                })
                                .collect::<Vec<_>>()
                        }),
                    )
                    .track_scroll(&self.font_scroll)
                    .size_full();
                    div()
                        .flex()
                        .flex_col()
                        .gap(u(8.))
                        .child(self.font_search.clone())
                        .child(
                            div()
                                .relative()
                                .w_full()
                                .h(u(280.))
                                .p(u(6.))
                                .pr(u(6. + ui::dynamic_scroll_gutter(f32::from(self.font_scroll.0.borrow().base_handle.max_offset().y))))
                                .rounded(u(r_design.radii.ctrl))
                                .when(r_design.edge_style != design::EdgeStyle::SolidFill, |d| {
                                    d.border_1().border_color(ui::control_border_color(&r_design))
                                })
                                .child(rows)
                                .child(crate::scrollbar("settings-fonts", self.font_scroll.clone())),
                        )
                });
                let note = open
                    .then(|| self.font_failed.clone())
                    .flatten()
                    .filter(|(failed_slot, _, _)| *failed_slot == slot)
                    .map(|(_, name, why)| {
                    let page = format!("https://fonts.google.com/specimen/{}", name.replace(' ', "+"));
                    div()
                        .flex()
                        .flex_col()
                        .gap(u(8.))
                        .child(note_line(&format!(
                            "Couldn't download {name} ({why}). Put its .ttf files in {}, then reopen this list.",
                            fonts::folder()
                        )))
                        .child(
                            div()
                                .flex()
                                .gap(u(6.))
                                .child(ui::action_button_compact(("font-page", slot), "Open Google Fonts", ButtonTone::Primary).on_click(cx.listener(move |_, _, _, cx| cx.open_url(&page))))
                                .child(ui::action_button_compact(("font-folder", slot), "Open fonts folder", ButtonTone::Secondary).on_click(cx.listener(|_, _, _, cx| {
                                    let _ = std::fs::create_dir_all(fonts::dir());
                                    cx.reveal_path(&fonts::dir());
                                }))),
                        )
                });
                div()
                    .w_full()
                    .py(u(14.))
                    .flex()
                    .flex_col()
                    .gap(u(10.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_4()
                            .child(label(format!("{name} font"), ""))
                            .child(
                                ui::action_button_compact(
                                    ("font-slot", slot),
                                    current.clone().unwrap_or_else(|| default.to_string()),
                                    if open { ButtonTone::AccentText } else { ButtonTone::Secondary },
                                )
                                .tooltip({
                                    let tip: SharedString = format!("Choose {name} font ({})", current.as_deref().unwrap_or(default)).into();
                                    move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into()
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let closing = this.font_open == Some(slot);
                                    this.font_open = if closing { None } else { Some(slot) };
                                    if closing && this.font_failed.as_ref().is_some_and(|(s, _, _)| *s == slot) {
                                        this.font_failed = None;
                                    }
                                    if this.font_open.is_some() {
                                        this.font_scroll = Default::default();
                                        this.font_search.update(cx, |i, cx| i.clear(cx));
                                        this.scan_fonts(cx);
                                    }
                                    cx.notify();
                                })),
                            ),
                    )
                    .children(note)
                    .children(list)
                    .into_any_element()
            })
            .collect();

        // KuroYomi Logo Studio: 4 modes × 12 HD designs × 24 curated kanji marks.
        let icon_mode = crate::app_icon::IconMode::from_pref(&prefs.app_icon_mode);
        let icon_style = crate::app_icon::IconStyle::from_pref(&prefs.app_icon_shape);
        let icon_glyph_idx = crate::app_icon::glyph_index_from_pref(&prefs.app_icon_glyph);
        let icon_glyph = crate::app_icon::glyph_info(icon_glyph_idx);
        let icon_fixed = prefs.app_icon_fixed_accent;
        let icon_accent = crate::app_icon::active_accent_override();
        let resolved_mode = crate::app_icon::resolved_mode();
        let ui_light = theme::is_light();
        let active_is_violet = is_violet_accent(&theme_id, &accent_id);
        let mode_meta = if icon_mode == crate::app_icon::IconMode::Auto {
            format!("Auto ({})", resolved_mode.label())
        } else {
            icon_mode.label().to_string()
        };

        let hero_img = crate::app_icon::preview_image(
            crate::app_icon::phys_px(88., window),
            resolved_mode,
            icon_style,
            icon_glyph_idx,
            icon_accent,
        );
        let task32_img = crate::app_icon::preview_image(
            crate::app_icon::phys_px(28., window),
            resolved_mode,
            icon_style,
            icon_glyph_idx,
            icon_accent,
        );
        let task16_img = crate::app_icon::preview_image(
            crate::app_icon::phys_px(20., window),
            resolved_mode,
            icon_style,
            icon_glyph_idx,
            icon_accent,
        );
        let hero_side_img = crate::app_icon::preview_image_ex(
            crate::app_icon::phys_px(22., window),
            if ui_light { crate::app_icon::IconMode::Light } else { crate::app_icon::IconMode::Obsidian },
            crate::app_icon::IconStyle::GlyphOnly,
            icon_glyph_idx,
            icon_accent,
            false,
        );

        let studio_hero = div()
            .w_full()
            .p(u(16.))
            .rounded(u(r_design.radii.card))
            .bg(rgb(theme::bg()))
            .when(r_design.edge_style != design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(ui::control_border_color(&r_design))
            })
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(u(16.))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(16.))
                    .child(
                        div()
                            .size(u(96.))
                            .rounded(u(r_design.radii.card))
                            .bg(rgb(theme::surface()))
                            .when(r_design.edge_style != design::EdgeStyle::SolidFill, |d| {
                                d.border_1().border_color(ui::control_border_color(&r_design))
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(gpui::img(hero_img).size(u(88.)).flex_none()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(u(5.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(u(8.))
                                    .child(
                                        div()
                                            .font_family(fonts::display())
                                            .font_weight(FontWeight::EXTRA_BOLD)
                                            .text_size(u(20.))
                                            .text_color(rgb(theme::text()))
                                            .child(format!("{} · {}", icon_glyph.kanji, icon_style.title()).to_uppercase()),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family(fonts::mono())
                                    .text_size(u(11.5))
                                    .text_color(rgb(theme::accent_text()))
                                    .child(format!(
                                        "{} ({}) · {} · {}",
                                        icon_glyph.romaji,
                                        icon_glyph.meaning,
                                        mode_meta,
                                        if icon_fixed { "Signature Violet" } else { "App accent" }
                                    )),
                            )
                            .child(
                                div()
                                    .pt(u(2.))
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(u(10.))
                                    .child(
                                        div()
                                            .px(u(8.))
                                            .py(u(4.))
                                            .rounded(u(r_design.radii.ctrl))
                                            .bg(rgb(theme::surface()))
                                            .when(r_design.edge_style != design::EdgeStyle::SolidFill, |d| {
                                                d.border_1().border_color(ui::control_border_color(&r_design))
                                            })
                                            .flex()
                                            .items_center()
                                            .gap(u(6.))
                                            .child(gpui::img(task32_img).size(u(28.)).flex_none())
                                            .child(gpui::img(task16_img).size(u(20.)).flex_none())
                                            .child(div().font_family(fonts::mono()).text_size(u(10.)).text_color(rgb(theme::faint())).child("TASKBAR")),
                                    )
                                    .child(
                                        div()
                                            .px(u(8.))
                                            .py(u(4.))
                                            .rounded(u(r_design.radii.ctrl))
                                            .bg(rgb(theme::surface()))
                                            .when(r_design.edge_style != design::EdgeStyle::SolidFill, |d| {
                                                d.border_1().border_color(ui::control_border_color(&r_design))
                                            })
                                            .flex()
                                            .items_center()
                                            .gap(u(5.))
                                            .child(gpui::img(hero_side_img).size(u(22.)).flex_none())
                                            .child(div().font_family(fonts::display()).font_weight(FontWeight::EXTRA_BOLD).text_size(u(13.)).text_color(rgb(theme::text())).child(ui::APP_NAME_UPPER)),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap(u(8.))
                    .when(!active_is_violet, |d| {
                        let cur_theme = theme_id.clone();
                        d.child(
                            ui::action_button_compact("icon-use-violet", "Use Violet", ButtonTone::Secondary)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.apply_theme(&cur_theme, crate::app_icon::VIOLET_ACCENT_ID, cx);
                                })),
                        )
                    })
                    .child(
                        ui::action_button_compact("icon-random", "Surprise me", ButtonTone::AccentText).on_click(cx.listener(|this, _, _, cx| {
                            let cur_style = crate::app_icon::IconStyle::ALL
                                .iter()
                                .position(|&s| s == crate::app_icon::IconStyle::from_pref(&this.store.read(cx).prefs().app_icon_shape))
                                .unwrap_or(0);
                            let cur_glyph = crate::app_icon::glyph_index_from_pref(&this.store.read(cx).prefs().app_icon_glyph);
                            let mut rnd = [0u8; 4];
                            let seed = match getrandom::fill(&mut rnd) {
                                Ok(()) => u32::from_le_bytes(rnd),
                                Err(e) => {
                                    tracing::warn!(target: "app_icon", "getrandom failed ({e}); using fallback seed");
                                    fallback_random_seed(cur_style, cur_glyph)
                                }
                            };
                            let (st_idx, gl_idx) = pick_different_combo(
                                cur_style,
                                cur_glyph,
                                crate::app_icon::IconStyle::ALL.len(),
                                crate::app_icon::GLYPHS.len(),
                                seed,
                            );
                            let st = crate::app_icon::IconStyle::ALL[st_idx];
                            let gl = &crate::app_icon::GLYPHS[gl_idx];
                            this.store.update(cx, |s, cx| {
                                s.edit_prefs(cx, |p| {
                                    p.app_icon_shape = st.pref_key().into();
                                    p.app_icon_glyph = if gl_idx == 0 { String::new() } else { gl.slug.into() };
                                });
                            });
                            cx.emit(SettingsEvent::ApplyAppIcon);
                            cx.refresh_windows();
                        })),
                    )
                    .child(
                        ui::action_button_compact("icon-reset", "Reset 玄", ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                            this.store.update(cx, |s, cx| {
                                s.edit_prefs(cx, |p| {
                                    p.app_icon_mode.clear();
                                    p.app_icon_shape.clear();
                                    p.app_icon_glyph.clear();
                                    p.app_icon_fixed_accent = true;
                                });
                            });
                            cx.emit(SettingsEvent::ApplyAppIcon);
                            cx.refresh_windows();
                        })),
                    ),
            );

        let mode_note = if icon_style == crate::app_icon::IconStyle::GlyphOnly {
            format!("Glyph Only has a transparent background — Obsidian and True Black look identical (currently {mode_meta}).")
        } else if icon_mode == crate::app_icon::IconMode::Auto {
            format!("Following active UI theme ({mode_meta}). Pick Obsidian, True Black, or Crisp Pearl to override.")
        } else {
            "Pick Auto (follows UI theme), Obsidian dark void, pure AMOLED True Black, or Crisp Pearl light.".into()
        };
        let mode_row = row(
            "Icon surface",
            mode_note,
            choice_group(
                [
                    crate::app_icon::IconMode::Auto,
                    crate::app_icon::IconMode::Obsidian,
                    crate::app_icon::IconMode::TrueBlack,
                    crate::app_icon::IconMode::Light,
                ]
                .into_iter()
                .enumerate()
                .map(|(i, m)| {
                    choice_item(("icon-mode", i), m.label(), icon_mode == m)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.app_icon_mode = m.pref_key().into()));
                            cx.emit(SettingsEvent::ApplyAppIcon);
                            cx.refresh_windows();
                        }))
                        .into_any_element()
                })
                .collect(),
            ),
        );

        let style_cards: Vec<_> = crate::app_icon::IconStyle::ALL
            .iter()
            .enumerate()
            .map(|(i, &pstyle)| {
                let selected = icon_style == pstyle;
                let preview_logical = if pstyle == crate::app_icon::IconStyle::GlyphOnly { 66. } else { 76. };
                let preview = crate::app_icon::preview_image(
                    crate::app_icon::phys_px(preview_logical, window),
                    resolved_mode,
                    pstyle,
                    icon_glyph_idx,
                    icon_accent,
                );
                let preview_el = if pstyle == crate::app_icon::IconStyle::GlyphOnly {
                    let glyph_bg = if resolved_mode == crate::app_icon::IconMode::Light {
                        0xF4F2F7
                    } else {
                        0x141219
                    };
                    div()
                        .size(u(76.))
                        .rounded(u(r_design.radii.card))
                        .when(r_design.edge_style != design::EdgeStyle::SolidFill, |d| {
                            d.border_1().border_color(ui::control_border_color(&r_design))
                        })
                        .bg(rgb(glyph_bg))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(gpui::img(preview).size(u(66.)).flex_none())
                        .into_any_element()
                } else {
                    div()
                        .size(u(76.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(gpui::img(preview).size(u(76.)).flex_none())
                        .into_any_element()
                };
                let style_tip: SharedString = format!("{} — {}", pstyle.title(), pstyle.subtitle()).into();
                div()
                    .id(("app-icon-style", i))
                    .w(u(132.))
                    .max_w_full()
                    .p(u(10.))
                    .rounded(u(r_design.radii.card))
                    .when(r_design.edge_style != design::EdgeStyle::SolidFill, |d| {
                        d.border_1().border_color(if selected && r_design.allows_colored_outer_ring {
                            theme::with_alpha(theme::accent(), (r_design.max_accent_border_alpha * 255.).round() as u8)
                        } else if selected {
                            theme::rim_strong()
                        } else {
                            ui::control_border_color(&r_design)
                        })
                    })
                    .bg(if selected { theme::wash_rgba(theme::accent()) } else { rgb(theme::bg()) })
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(u(8.))
                    .cursor_pointer()
                    .when(r_design.edge_style != design::EdgeStyle::SolidFill, |d| {
                        d.hover(|s| s.border_color(theme::rim_strong()))
                    })
                    .when(r_design.edge_style == design::EdgeStyle::SolidFill, |d| {
                        d.hover(|s| s.bg(rgb(theme::hover())))
                    })
                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(style_tip.clone())).into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.app_icon_shape = pstyle.pref_key().into()));
                        cx.emit(SettingsEvent::ApplyAppIcon);
                        cx.refresh_windows();
                    }))
                    .child(preview_el)
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(u(1.))
                            .child(
                                div()
                                    .max_w_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(u(4.))
                                    .text_size(u(12.))
                                    .font_weight(if selected { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                    .text_color(rgb(theme::text()))
                                    .child(div().min_w_0().truncate().child(pstyle.title()))
                                    .when(selected, |d| d.child(crate::check(10., theme::accent()))),
                            )
                            .child(
                                div()
                                    .max_w_full()
                                    .truncate()
                                    .font_family(fonts::mono())
                                    .text_size(u(10.))
                                    .text_color(rgb(if selected { theme::accent_text() } else { theme::faint() }))
                                    .child(pstyle.subtitle()),
                            ),
                    )
            })
            .collect();

        let glyph_cards: Vec<_> = crate::app_icon::GLYPHS
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let selected = icon_glyph_idx == i;
                let preview = crate::app_icon::preview_image(
                    crate::app_icon::phys_px(52., window),
                    resolved_mode,
                    icon_style,
                    i,
                    icon_accent,
                );
                let glyph_tip: SharedString = format!("{} {} ({})", g.kanji, g.romaji, g.meaning).into();
                div()
                    .id(("app-icon-glyph", i))
                    .w(u(82.))
                    .max_w_full()
                    .p(u(7.))
                    .rounded(u(r_design.radii.ctrl))
                    .when(r_design.edge_style != design::EdgeStyle::SolidFill, |d| {
                        d.border_1().border_color(if selected && r_design.allows_colored_outer_ring {
                            theme::with_alpha(theme::accent(), (r_design.max_accent_border_alpha * 255.).round() as u8)
                        } else if selected {
                            theme::rim_strong()
                        } else {
                            ui::control_border_color(&r_design)
                        })
                    })
                    .bg(if selected { theme::wash_rgba(theme::accent()) } else { rgb(theme::bg()) })
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(u(4.))
                    .cursor_pointer()
                    .when(r_design.edge_style != design::EdgeStyle::SolidFill, |d| {
                        d.hover(|s| s.border_color(theme::rim_strong()))
                    })
                    .when(r_design.edge_style == design::EdgeStyle::SolidFill, |d| {
                        d.hover(|s| s.bg(rgb(theme::hover())))
                    })
                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(glyph_tip.clone())).into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.store.update(cx, |s, cx| {
                            s.edit_prefs(cx, |p| p.app_icon_glyph = if i == 0 { String::new() } else { g.slug.into() });
                        });
                        cx.emit(SettingsEvent::ApplyAppIcon);
                        cx.refresh_windows();
                    }))
                    .child(
                        div()
                            .relative()
                            .when(icon_style == crate::app_icon::IconStyle::GlyphOnly, |d| {
                                d.size(u(56.)).rounded(u(r_design.radii.ctrl)).bg(rgb(if resolved_mode == crate::app_icon::IconMode::Light { 0xF4F2F7 } else { 0x141219 })).flex().items_center().justify_center()
                            })
                            .child(gpui::img(preview).size(u(52.)).flex_none())
                            .when(selected, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top(u(-3.))
                                        .right(u(-3.))
                                        .size(u(16.))
                                        .rounded(u(r_design.radii.pill))
                                        .bg(rgb(theme::accent()))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(gpui::svg().path("icons/check.svg").size(u(10.)).text_color(rgb(theme::on(theme::accent())))),
                                )
                            }),
                    )
                    .child(
                        div()
                            .max_w_full()
                            .truncate()
                            .font_family(fonts::mono())
                            .text_size(u(10.))
                            .text_color(rgb(if selected { theme::accent_text() } else { theme::muted() }))
                            .child(format!("{} {}", g.kanji, g.meaning)),
                    )
            })
            .collect();

        let icon_cards = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(16.))
            .child(studio_hero)
            .child(
                self.tracked_row(
                    schema::ids::APP_LOGO_STYLE,
                    div()
                        .flex()
                        .flex_col()
                        .gap(u(8.))
                        .child(ui::section_label("Design style", Some(style_cards.len())))
                        .child(div().w_full().flex().flex_wrap().gap(u(10.)).children(style_cards)),
                ),
            )
            .child(
                self.tracked_row(
                    schema::ids::APP_LOGO_GLYPH,
                    div()
                        .flex()
                        .flex_col()
                        .gap(u(8.))
                        .child(ui::section_label("Kanji mark", Some(glyph_cards.len())))
                        .child(div().w_full().flex().flex_wrap().gap(u(8.)).children(glyph_cards)),
                ),
            );

        let icon_color_note = if active_is_violet {
            "Active theme already uses Violet — both options match until you switch theme or accent."
        } else {
            "Keep the signature KuroYomi Electric Violet palette, or tint the logo to match your active app accent."
        };
        let icon_color_row = row(
            "Icon accent color",
            icon_color_note,
            div()
                .child(choice_group(vec![
                    choice_item("icon-col-violet", "Signature Violet", icon_fixed)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.app_icon_fixed_accent = true));
                            cx.emit(SettingsEvent::ApplyAppIcon);
                            cx.refresh_windows();
                        }))
                        .into_any_element(),
                    choice_item("icon-col-app", "Follow app accent", !icon_fixed)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.app_icon_fixed_accent = false));
                            cx.emit(SettingsEvent::ApplyAppIcon);
                            cx.refresh_windows();
                        }))
                        .into_any_element(),
                ])),
        );

        let design_spec = design::current();
        let custom_presets = design::custom_presets();
        let (active_preset, preset_modified) = design::active_preset_summary(&design_spec, &custom_presets);
        let preset_pill_text = match (active_preset, preset_modified) {
            (Some(p), false) => p.name,
            (Some(p), true) => format!("{} · Modified", p.name),
            (None, _) => "Custom".to_string(),
        };
        let design_custom = design_spec.customized_count();
        let design_pill_text = if design_custom == 0 {
            "Default style".to_string()
        } else {
            format!("{design_custom} customized")
        };
        let design_card = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(u(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(u(220.))
                            .flex()
                            .flex_col()
                            .gap(u(4.))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(u(8.))
                                    .child(
                                        div()
                                            .text_size(u(14.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("Design Studio"),
                                    )
                                    .child(ui::status_pill(
                                        preset_pill_text,
                                        if design_custom == 0 { ui::StatusTone::Neutral } else { ui::StatusTone::Accent },
                                    ))
                                    .child(ui::status_pill(
                                        design_pill_text,
                                        if design_custom == 0 { ui::StatusTone::Neutral } else { ui::StatusTone::Accent },
                                    ))
                                    .child(ui::status_pill(
                                        design_spec.edge_style.label(),
                                        ui::StatusTone::Info,
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(u(12.5))
                                    .text_color(rgb(theme::muted()))
                                    .child("Pick from 6 ready-made presets, save your own looks, or customize surfaces and controls."),
                            ),
                    )
                    .child(
                        ui::action_button_compact("open-design-studio", "Open Design Studio", ButtonTone::Primary)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.clear_confirms();
                                this.highlight_row = None;
                                this.highlight_task = None;
                                this.pending_scroll.set(None);
                                this.reset_design_studio_transient(cx);
                                this.design_studio_open = true;
                                this.scroll = Default::default();
                                cx.notify();
                            })),
                    ),
            )
            .when_some(design::last_error(), |d, msg| d.child(warn_line(&msg)));

        let glow_on = !prefs.card_glow_off;
        let glow_src = if prefs.card_glow_source == "accent" { "accent" } else { "cover" };
        let glow_mode = match prefs.card_glow_mode.as_str() {
            "always" => "always",
            "hover" => "hover",
            _ => "hybrid",
        };
        let glow_pct = if prefs.card_glow_intensity == 0 { 16 } else { prefs.card_glow_intensity.clamp(5, 45) };
        let glow_toggle = self.toggle_row(
            "glow-on",
            "Card glow (125° inner wash)",
            "Soft diagonal color wash drawn over card surfaces using each cover’s dominant color or your app accent.",
            glow_on,
            |p, on| p.card_glow_off = !on,
        );
        let glow_source_row = row(
            "Color source",
            "Tint cards with each series cover’s dominant color or your active accent.",
            choice_group(
                [("cover", "Cover dominant"), ("accent", "App accent")]
                    .into_iter()
                    .map(|(val, lbl)| {
                        let v_str = val.to_string();
                        choice_item(SharedString::from(format!("glow-src-{val}")), lbl, glow_src == val)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let v = v_str.clone();
                                this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.card_glow_source = if v == "cover" { String::new() } else { v }));
                                cx.notify();
                            }))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let glow_mode_row = row(
            "Trigger",
            "Default keeps Continue Reading softly glowing while Library & Updates stay calm until hover.",
            choice_group(
                [("hybrid", "CR on · grid hover"), ("always", "Always on"), ("hover", "Hover only")]
                    .into_iter()
                    .map(|(val, lbl)| {
                        let v_str = val.to_string();
                        choice_item(SharedString::from(format!("glow-mode-{val}")), lbl, glow_mode == val)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let v = v_str.clone();
                                this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.card_glow_mode = if v == "hybrid" { String::new() } else { v }));
                                cx.notify();
                            }))
                            .into_any_element()
                    })
                    .collect(),
            ),
        );
        let store_sl = self.store.clone();
        let glow_intensity_row = row(
            "Intensity",
            "Automatically softened to ~65% on light themes so shadows stay clean.",
            div()
                .flex()
                .items_center()
                .gap(u(10.))
                .child(ui::range_slider(
                    "glow-intensity-slider",
                    glow_pct as f32,
                    5.,
                    45.,
                    1.,
                    180.,
                    move |next, _, cx| {
                        let pct = next.round().clamp(5., 45.) as u8;
                        let stored = if pct == 16 { 0 } else { pct };
                        store_sl.update(cx, |s, cx| {
                            if s.prefs().card_glow_intensity != stored {
                                s.edit_prefs(cx, |p| p.card_glow_intensity = stored);
                            }
                        });
                    },
                ))
                .child(
                    div()
                        .w(u(34.))
                        .font_family(fonts::mono())
                        .text_size(u(12.))
                        .text_color(rgb(theme::body()))
                        .child(format!("{glow_pct}%")),
                ),
        );
        let mut glow_rows = vec![self.tracked_row(schema::ids::APP_CARD_GLOW, glow_toggle)];
        if glow_on {
            glow_rows.push(glow_source_row);
            glow_rows.push(glow_mode_row);
            glow_rows.push(glow_intensity_row);
        }

        let zoom_pct = (crate::zoom() * 100.).round().clamp(70., 200.);
        let zoom_not_default = (zoom_pct - 100.).abs() > 0.5;
        let store_zm = self.store.clone();
        let store_zr = self.store.clone();
        let ui_zoom_row = row(
            "UI zoom",
            "Scale interface text, spacing, and icons globally (same as Ctrl + / Ctrl −).",
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(u(10.))
                .child(ui::range_slider(
                    "app-ui-zoom-slider",
                    zoom_pct,
                    70.,
                    200.,
                    10.,
                    180.,
                    move |next, _, cx| {
                        let z = ((next / 10.).round() / 10.).clamp(0.7, 2.0);
                        if (crate::zoom() - z).abs() > 0.001 {
                            crate::app::set_zoom(z);
                            store_zm.update(cx, |s, cx| s.set_zoom(z, cx));
                            cx.refresh_windows();
                        }
                    },
                ))
                .child(
                    div()
                        .w(u(42.))
                        .font_family(fonts::mono())
                        .text_size(u(12.))
                        .text_color(rgb(theme::body()))
                        .child(format!("{}%", zoom_pct.round() as u32)),
                )
                .when(zoom_not_default, |d| {
                    d.child(
                        ui::action_button_compact("app-ui-zoom-reset", "Reset 100%", ButtonTone::Ghost)
                            .on_click(move |_, _, cx| {
                                crate::app::set_zoom(1.0);
                                store_zr.update(cx, |s, cx| s.set_zoom(1.0, cx));
                                cx.refresh_windows();
                            }),
                    )
                }),
        );

        vec![
            section("Theme & colors", "", many(vec![
                self.tracked_row(schema::ids::APP_THEME, theme_picker),
                self.tracked_row(schema::ids::APP_PURE_BLACK, pure_black_row),
                self.tracked_row(schema::ids::APP_ACCENT, accent_picker),
                self.tracked_row(schema::ids::APP_CUSTOM_THEME, custom_editor),
            ])),
            section("Layout & styling", "Customize presets, surfaces, and live UI styles without restarting.", many(vec![
                self.tracked_row(schema::ids::APP_DESIGN_STUDIO, design_card),
                self.tracked_row(schema::ids::APP_UI_ZOOM, ui_zoom_row),
            ])),
            section("Card glow", "Ambient 125° inner wash on Continue Reading and card grids (mirrored in Library Display Menu).", many(glow_rows)),
            section("KuroYomi Logo Studio", "Mix 12 HD icon designs with 24 Japanese kanji marks — updates sidebar, About, App Lock, and taskbar live.", many(vec![
                icon_cards,
                self.tracked_row(schema::ids::APP_LOGO_MODE, mode_row),
                self.tracked_row(schema::ids::APP_LOGO_COLOR, icon_color_row),
            ])),
            section("Series page & navigation", "", many(vec![
                self.tracked_row(schema::ids::APP_COVER_BACKDROP, series_page),
                self.tracked_row(schema::ids::APP_ADAPTIVE_ACCENT, adaptive_row),
                self.tracked_row(schema::ids::APP_SIDEBAR_ITEMS, sidebar_row),
            ])),
            section("Dates & timestamps", "", many(vec![
                self.tracked_row(schema::ids::APP_REL_TS, rel_ts_row),
                self.tracked_row(schema::ids::APP_DATE_FMT, date_fmt_row),
                self.tracked_row(schema::ids::APP_TIME_FMT, time_fmt_row),
            ])),
            section(
                "Fonts",
                format!("Search Google Fonts and download any family into the {} fonts folder.", ui::APP_NAME),
                self.tracked_row(schema::ids::APP_FONTS, card(font_rows)),
            ),
        ]
    }

}
