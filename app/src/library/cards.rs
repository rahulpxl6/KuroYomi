//! Shelf helpers, library grid/list cards, Updates rows/drop cards, and card layout metrics.

use super::*;

/// Slides a sideways row of cards by one card. Dropping the task stops the slide.
pub(crate) fn page_shelf<V: 'static>(handle: ScrollHandle, dir: i32, cx: &mut Context<V>) -> Option<Task<()>> {
    const EPS: f32 = 1.0;
    const ANIMATION_DURATION: u64 = 16;

    let from = handle.offset().x;
    let max_x = handle.max_offset().x;
    let viewport_left = handle.bounds().left();
    let scrolled = -f32::from(from);
    let lefts = (0..handle.children_count())
        .filter_map(|ix| handle.bounds_for_item(ix))
        .map(|b| f32::from(b.left() - viewport_left));

    let target = if dir > 0 {
        lefts.clone().find(|l| *l > scrolled + EPS)
    } else {
        lefts.filter(|l| *l < scrolled - EPS).max_by(f32::total_cmp)
    };

    let target = target?;
    let to = px(-target).clamp(-max_x, px(0.));
    if f32::from(to - from).abs() < 0.5 {
        return None;
    }

    let y = handle.offset().y;
    let start = Instant::now();
    let duration = Duration::from_millis(280);

    Some(cx.spawn(async move |this, cx| {
        loop {
            let t = (start.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.);
            let eased = 1. - (1. - t).powi(3);
            let x = from + (to - from) * eased;
            let alive = this
                .update(cx, |_, cx| {
                    handle.set_offset(point(x, y));
                    cx.notify();
                })
                .is_ok();
            if !alive || t >= 1. {
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(ANIMATION_DURATION))
                .await;
        }
    }))
}

/// The arrow at one end of a sideways row, shown while the pointer is over the row's group.
pub(crate) fn shelf_arrow(
    id: impl Into<gpui::ElementId>,
    _glyph: &'static str,
    left: bool,
    group: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let r = crate::design::resolved();
    div()
        .absolute()
        .when(left, |d| d.left(u(7.)))
        .when(!left, |d| d.right(u(7.)))
        .top_0()
        .bottom(u(6.))
        .flex()
        .flex_col()
        .justify_center()
        .child(
            div()
                .id(id)
                .size(u(28.))
                .rounded(u(r.radii.pill))
                .bg(theme::with_alpha(theme::surface(), 0xE6))
                .when(r.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                    d.border_1().border_color(crate::ui::control_border_color(&r))
                })
                .shadow_md()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .invisible()
                .group_hover(group, |s| s.visible())
                .hover(|s| s.bg(rgb(theme::hover())))
                .child(
                    gpui::svg()
                        .path("icons/chevron.svg")
                        .size(u(14.))
                        .text_color(rgb(theme::text()))
                        .with_transformation(gpui::Transformation::rotate(gpui::radians(if left { std::f32::consts::FRAC_PI_2 } else { -std::f32::consts::FRAC_PI_2 }))),
                )
                .on_click(on_click),
        )
}


impl Library {
    pub(super) fn section_title(text: &'static str) -> impl IntoElement {
        crate::ui::section_label(text, None)
    }

    fn page_continue_read(&mut self, dir: i32, cx: &mut Context<Self>) {
        if let Some(slide) = page_shelf(self.shelf_scroll.clone(), dir, cx) {
            self.shelf_anim = Some(slide);
        }
    }

    pub(super) fn shelf(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let avail = (self.width / crate::zoom() - 2. * PAD).max(1.);
        // Lab v2 Var G3 + F4.1: 3 cols @1920, 2 cols @1280, 1 col @760 or when 440px panel is open at 1280px.
        let n = if avail >= 1220. {
            3
        } else if avail >= 740. {
            2
        } else {
            1
        };
        let w = if n == 1 {
            avail.max(180.)
        } else {
            ((avail - 14. * (n - 1) as f32) / n as f32).max(260.)
        };
        let cards: Vec<AnyElement> = self
            .shelf
            .clone()
            .into_iter()
            .take(CONTINUE_READING_SIZE)
            .map(|ix| {
                let image = self.cover_of(ix, cx);
                let cover_rgb = self.cover_key_of(ix, cx).as_deref().and_then(crate::covers::dominant_rgb);
                let prefs_glow = self.store.read(cx).prefs();
                let glow_rest = crate::ui::card_glow_bg(cover_rgb, true, false, prefs_glow);
                let glow_hover = (glow_rest.is_none())
                    .then(|| crate::ui::card_glow_bg(cover_rgb, true, true, prefs_glow))
                    .flatten();
                let s = &self.series[ix];
                let disp_title = self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string();
                let p = s.progress.clone().unwrap_or_else(|| unreachable!());
                let st_s = if ix < self.stats.len() { self.stats[ix] } else { s.stats() };
                let total_ch = if s.chapters_loaded { st_s.total_chapters } else { s.chapter_count };
                let read_ch = total_ch.saturating_sub(st_s.not_read);
                let page = if p.pages == 0 { 0. } else { ((p.page + 1) as f32 / p.pages as f32).min(1.) };
                let ch_label = if w >= 360. {
                    p.chapter_name.clone()
                } else {
                    crate::manga::short_chapter_label(&p.chapter_name)
                };
                let page_label = if p.pages > 0 {
                    format!("page {} of {}", p.page + 1, p.pages)
                } else {
                    format!("page {}", p.page + 1)
                };
                let read_label = (s.chapters_loaded && total_ch > 0).then(|| format!("{read_ch}/{total_ch} read"));
                let when_label = {
                    let prefs = self.store.read(cx).prefs();
                    crate::time::format_date(p.at, prefs.use_relative_timestamps(), &prefs.date_format)
                };
                let r = crate::design::resolved();
                let card_grp: SharedString = SharedString::from(format!("shelf-card-{ix}"));
                let glow_layer = glow_rest.map(|bg| div().absolute().inset_0().bg(bg)).or_else(|| {
                    glow_hover.map(|bg| {
                        div()
                            .absolute()
                            .inset_0()
                            .opacity(0.)
                            .group_hover(card_grp.clone(), |s| s.opacity(1.))
                            .bg(bg)
                    })
                });
                crate::ui::continue_card_frame(("shelf", ix), &r)
                    .relative()
                    .px(u(16.))
                    .py(u(14.))
                    .gap(u(16.))
                    .items_center()
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        let s = &this.series[ix];
                        let source = this.registry.read(cx).source_or_saved(&s.source, &s.source_name);
                        crate::menu::show(source, s.manga.clone(), None, ev.position, cx);
                    }))
                    .group(card_grp.clone())
                    .w(u(w))
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(theme::hover())))
                    .children(glow_layer)
                    .child(
                        div()
                            .id(("shelf-cover", ix))
                            .flex_none()
                            .rounded(u(r.radii.ctrl))
                            .overflow_hidden()
                            .child(cover(image, &disp_title, 80., 114., 0))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open(ix, cx);
                                cx.stop_propagation();
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .py(u(2.))
                            .flex()
                            .flex_col()
                            .justify_center()
                            .gap(u(11.))
                            .child(
                                div()
                                    .id(("shelf-title", ix))
                                    .self_start()
                                    .max_w_full()
                                    .pr(u(22.))
                                    .font_family(crate::fonts::sans())
                                    .text_size(u(15.5))
                                    .line_height(u(19.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .hover(|s| s.underline())
                                    .child(disp_title)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open(ix, cx);
                                        cx.stop_propagation();
                                    })),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(u(9.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(u(10.))
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .truncate()
                                                    .flex()
                                                    .items_baseline()
                                                    .gap(u(5.))
                                                    .font_family(crate::fonts::sans())
                                                    .text_size(u(12.5))
                                                    .child(div().text_color(rgb(theme::body())).child(ch_label))
                                                    .when(w >= 360., |d| {
                                                        d.child(div().text_color(rgb(theme::faint())).child("•"))
                                                            .child(div().text_color(rgb(theme::muted())).child(page_label))
                                                    }),
                                            )
                                            .when_some(read_label, |d, rl| {
                                                d.child(
                                                    div()
                                                        .flex_none()
                                                        .px(u(6.))
                                                        .py(u(1.))
                                                        .rounded(u(r.status_badge_radius))
                                                        .when(r.edge_style != crate::design::EdgeStyle::SolidFill, |b| {
                                                            b.border_1().border_color(rgb(theme::line()))
                                                        })
                                                        .when(r.edge_style == crate::design::EdgeStyle::SolidFill, |b| {
                                                            b.bg(crate::ui::solid_fill_control_bg())
                                                        })
                                                        .font_family(crate::fonts::mono())
                                                        .text_size(u(10.5))
                                                        .text_color(rgb(theme::muted()))
                                                        .child(rl),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .h(u(4.))
                                            .rounded(u(r.radii.pill))
                                            .bg(theme::with_alpha(theme::text(), 0x18))
                                            .overflow_hidden()
                                            .when(page > 0., |d| {
                                                d.child(
                                                    div()
                                                        .h_full()
                                                        .min_w(u(5.))
                                                        .w(relative(page))
                                                        .rounded(u(r.radii.pill))
                                                        .bg(rgb(theme::accent())),
                                                )
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .mt(u(2.))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(u(8.))
                                    .font_family(crate::fonts::mono())
                                    .text_size(u(11.5))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_color(rgb(theme::accent_text()))
                                            .child(s.source_name.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .text_color(rgb(theme::muted()))
                                            .child(when_label),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(u(8.))
                            .right(u(9.))
                            .child(
                                crate::remove_history_button(("shelf-rm", ix), card_grp, false).on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    let (source, url) = {
                                        let s = &this.series[ix];
                                        (s.source.clone(), s.url().to_string())
                                    };
                                    this.store.update(cx, |store, cx| {
                                        store.remove_from_history(&source, &url, cx);
                                    });
                                })),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.resume(ix, None, cx)))
                    .into_any_element()
            })
            .collect();

        let overflows = cards.len() > n;
        div()
            .w_full()
            .px(u(PAD))
            .pt(u(18.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .when(!cards.is_empty(), |d| {
                d.child(Self::section_title("CONTINUE READING")).child(
                    div()
                        .w_full()
                        .relative()
                        .flex()
                        .flex_row()
                        .group("continue-reading")
                        .child(
                            div()
                                .id("continue-reading-scroll")
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .gap(u(14.))
                                .pb(u(6.))
                                .overflow_x_scroll()
                                .restrict_scroll_to_axis()
                                .track_scroll(&self.shelf_scroll)
                                .children(cards),
                        )
                        .when(overflows, |d| {
                            d.child(
                                shelf_arrow(
                                    "continue-reading-prev",
                                    "prev",
                                    true,
                                    "continue-reading",
                                    cx.listener(move |this, _, _, cx| {
                                        this.page_continue_read(-1, cx);
                                        cx.notify();
                                        cx.stop_propagation();
                                    }),
                                )
                                .left(u(-16.)),
                            )
                            .child(
                                shelf_arrow(
                                    "continue-reading-next",
                                    "next",
                                    false,
                                    "continue-reading",
                                    cx.listener(move |this, _, _, cx| {
                                        this.page_continue_read(1, cx);
                                        cx.notify();
                                        cx.stop_propagation();
                                    }),
                                )
                                .right(u(-16.)),
                            )
                        }),
                )
            })
            .into_any_element()
    }


    pub(super) fn line(&mut self, row: usize, cx: &mut Context<Self>) -> AnyElement {
        let above = 0.;
        let i = self.shown[row];
        let image = self.cover_of(i, cx);
        let badge_on = self.store.read(cx).prefs().download_badge;
        let on_disk = if badge_on { self.downloads_of(i) } else { 0 };
        let selected = self.is_selected(i);
        let bulk = self.bulk_mode;
        let (count, word) = self.count_of(i, cx);
        let s = &self.series[i];
        let st = self.stats[i];
        let (disp_title, status_code) = match self.store.read(cx).view_model(&s.source, s.url()) {
            Some(vm) => (vm.display_title.clone(), vm.status),
            None => (
                self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string(),
                self.store.read(cx).effective_status(&s.source, s.url(), s.manga["status"].as_i64()),
            ),
        };
        let finished = st.caught_up && matches!(status_code, Some(2 | 4));
        let total_ch = if s.chapters_loaded { st.total_chapters } else { s.chapter_count };
        let chapter = s.progress.as_ref().map_or_else(|| format!("{total_ch} chapters"), |p| p.chapter_name.clone());
        let when = {
            let prefs = self.store.read(cx).prefs();
            s.progress.as_ref().map_or(String::new(), |p| crate::time::format_date(p.at, prefs.use_relative_timestamps(), &prefs.date_format))
        };
        let r = crate::design::resolved();
        let cov_h = list_cover_h(&r);
        let cov_w = (cov_h * 40. / 56.).round();
        let pad_x = (10. * r.density_pad_scale).round();
        let pad_y = (8. * r.density_pad_scale).round();
        let rail = if count > 0 {
            crate::ui::RowRail::Unread
        } else if on_disk > 0 {
            crate::ui::RowRail::Saved
        } else {
            crate::ui::RowRail::None
        };
        let card_row = r.row_card_style;
        let row_border = if r.row_hairline_rule { theme::rule() } else { theme::border() };
        let row_base = crate::ui::apply_row_rail(
            div()
                .id(("line", i))
                .min_h(u((cov_h + 2. * pad_y).max(r.row_height_px)))
                .px(u(if card_row { pad_x.max(12.) } else { pad_x }))
                .py(u(pad_y))
                .flex()
                .items_center()
                .gap(u(14.))
                .when(card_row, |d| {
                    d.mb(u(6.))
                        .rounded(u(r.radii.card))
                        .bg(rgb(if selected { theme::wash() } else { theme::surface() }))
                })
                .when(!card_row, |d| {
                    d.border_b_1()
                        .border_color(rgb(row_border))
                        .when(selected, |d| d.bg(rgb(theme::wash())))
                })
                .cursor_pointer()
                .hover(|d| d.bg(rgb(if selected { theme::wash() } else if card_row { theme::hover() } else { theme::surface() }))),
            rail,
            &r,
        );
        let row = if card_row {
            crate::ui::apply_surface_rim(row_base, &r, r.radii.card)
        } else {
            row_base
        }
            .when(bulk, |d| d.child(select_box(selected)))
            .child(div().flex_none().child(cover(image, "", cov_w, cov_h, 0)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::MEDIUM).truncate().child(disp_title))
                    .when(!self.cards.hide_subtitle, |d| d.child(div().text_size(u(13.)).text_color(rgb(theme::muted())).truncate().child(chapter))),
            )
            .child(div().w(u(150.)).flex_none().truncate().text_size(u(13.)).text_color(rgb(theme::muted())).child(s.source_name.clone()))
            .child(div().w(u(105.)).flex_none().text_size(u(13.)).text_color(rgb(theme::muted())).child(when))
            .children(badge_on.then(|| {
                let column = div().w(u(56.)).flex_none().flex().items_center().justify_end().gap(u(4.)).font_family(crate::fonts::mono()).text_size(u(12.)).text_color(rgb(theme::muted()));
                column.when(on_disk > 0, |d| d.child(download_icon(theme::muted())).child(on_disk.to_string()))
            }))
            .child(
                div()
                    .w(u(86.))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .font_family(crate::fonts::mono())
                    .text_size(u(12.))
                    .text_color(rgb(theme::accent_text()))
                    .map(|d| {
                        if count > 0 {
                            d.child(format!("{count} {word}"))
                        } else if finished {
                            d.child(crate::ui::status_pill("Finished", crate::ui::StatusTone::Ok))
                        } else if total_ch > 0 && st.caught_up {
                            d.child(crate::check(16., theme::accent_text()))
                        } else {
                            d.text_color(rgb(theme::faint())).child("0 ch")
                        }
                    }),
            )
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                if !this.bulk_mode {
                    this.menu(i, ev.position, cx);
                }
            }))
            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                if this.bulk_mode {
                    this.toggle_selected(i, ev.modifiers().shift, cx);
                } else if ev.modifiers().control || ev.modifiers().platform {
                    let key = this.key_of(i);
                    this.pick_first(key, cx);
                } else {
                    this.open(i, cx);
                }
            }));
        div().w_full().px(u(PAD)).pt(u(above)).child(row).into_any_element()
    }


    fn source_badge(&mut self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.series[i];
        let registry = self.registry.read(cx);
        let url = registry.sources.iter().find(|src| src.id == s.source).and_then(|src| registry.icon_url(&src.pkg)).map(str::to_string);
        let name = s.source_name.clone();
        let icon = self.covers.get(&self.cache, Some(Fetch::Icon), url.as_deref(), |l: &mut Library| &mut l.covers, cx);
        let r_sb = crate::design::resolved();
        div().id(("source-icon", i)).absolute().top(u(8.)).right(u(8.)).size(u(26.))
            .rounded(u(r_sb.radii.pill)).overflow_hidden().bg(rgb(theme::surface()))
            .when(r_sb.edge_style == crate::design::EdgeStyle::ElevatedDot, |d| d.shadow_sm())
            .when(r_sb.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(crate::ui::control_border_color(&r_sb))
            })
            .flex().items_center().justify_center()
            .map(|d| match icon {
                Some(image) => d.child(gpui::img(image).size(u(20.)).object_fit(gpui::ObjectFit::Contain)),
                None => d.text_size(u(12.)).font_weight(FontWeight::BOLD).text_color(rgb(theme::accent_text()))
                    .child(name.chars().next().unwrap_or('?').to_uppercase().to_string()),
            })
            .tooltip(move |_, cx| cx.new(|_| crate::Tip(name.clone().into())).into())
            .into_any_element()
    }

    pub(super) fn card(&mut self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let image = self.cover_of(i, cx);
        let cover_rgb = self.cover_key_of(i, cx).as_deref().and_then(crate::covers::dominant_rgb);
        let (badge_on, show_source, hide_unread, show_lang, show_status, glow_rest, glow_hover) = {
            let p = self.store.read(cx).prefs();
            let rest = crate::ui::card_glow_bg(cover_rgb, false, false, p);
            let hover = rest.is_none().then(|| crate::ui::card_glow_bg(cover_rgb, false, true, p)).flatten();
            (p.download_badge, p.show_source_badge, p.hide_unread_badge, p.show_lang_badge, p.show_status_badge, rest, hover)
        };
        let on_disk = if badge_on { self.downloads_of(i) } else { 0 };
        let (count, word) = self.count_of(i, cx);
        let icon = show_source.then(|| self.source_badge(i, cx));
        let cover_badge = if hide_unread { 0 } else { count };
        let selected = self.is_selected(i);
        let bulk = self.bulk_mode;
        let display = self.display;
        let s = &self.series[i];
        let st = self.stats[i];
        let (title, status_code) = match self.store.read(cx).view_model(&s.source, s.url()) {
            Some(vm) => (vm.display_title.clone(), vm.status),
            None => (
                self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string(),
                self.store.read(cx).effective_status(&s.source, s.url(), s.manga["status"].as_i64()),
            ),
        };
        let finished = st.caught_up && matches!(status_code, Some(2 | 4));
        let total_ch = if s.chapters_loaded { st.total_chapters } else { s.chapter_count };
        let read_ch = total_ch.saturating_sub(st.not_read);
        let meta_left = if s.chapters_loaded && total_ch > 0 {
            format!("{read_ch}/{total_ch}")
        } else if count > 0 {
            format!("{count} {word}")
        } else if total_ch > 0 {
            format!("{total_ch} ch")
        } else if finished {
            "Finished".to_string()
        } else if st.caught_up {
            "Caught up".to_string()
        } else {
            "0 ch".to_string()
        };
        let is_local = s.source == crate::local::SOURCE_ID;
        let local_tag = (is_local && self.cards.show_local_badge).then(|| {
            if self.local_cbz_indices.contains(&i) { "CBZ" } else { "LOCAL" }
        });
        let tracked_tag: Option<&'static str> = self
            .cards
            .show_tracked_badge
            .then(|| s.tracks.first().map(|t| tracker_short_tag(t.tracker)))
            .flatten();
        let split_badges = self.cards.badge_pos == "split";
        let source_name = s.source_name.clone();
        let lang_code = self.registry.read(cx).source_lang(&s.source).filter(|l| !l.is_empty() && *l != "all" && *l != "local").map(str::to_string);
        let status_lbl = match status_code {
            Some(1) => Some("ONGOING"),
            Some(2 | 4) => Some("DONE"),
            Some(5) => Some("CANCEL"),
            Some(6) => Some("HIATUS"),
            _ => None,
        };
        let r = crate::design::resolved();
        let card_var = r.families.cards;
        let (framed, rimmed, scrim) = effective_card_style(&self.cards, &r);
        let (_, _, cover_w, card_h, _) = card_layout_metrics(self.card_w, display, &self.cards, &r);
        let (title_clamp, title_h) = self.cards.title_metrics();
        let base_cover = cover_with_downloads(image, &title, cover_w, card_h, cover_badge, on_disk, show_source);
        let top_right_busy = show_source || cover_badge > 0 || on_disk > 0;
        let art_rad = if framed || card_var == crate::design::Variant::A { r.radii.ctrl } else { r.radii.card };
        let min_resume_h = if scrim && !self.cards.hide_subtitle { 145. } else { 130. };
        let show_resume = self.cards.resume_button
            && !bulk
            && !s.chapters.is_empty()
            && card_h >= min_resume_h
            && (display != Display::Panorama || card_h >= 150.);
        let status_pill_label = (!self.cards.hide_caught_up_pill && display != Display::Cover && total_ch > 0 && (st.read_fraction.is_some() || st.caught_up)).then_some(
            if finished { "FINISHED" } else if st.caught_up { "CAUGHT UP" } else { "READING" }
        );
        let has_inline_chips = display == Display::Compact && !scrim && ((show_lang && lang_code.is_some()) || (show_status && status_lbl.is_some()) || (split_badges && tracked_tag.is_some()));
        let top_left_below_counts = show_source && (cover_badge > 0 || on_disk > 0);
        let counts_wrap = cover_badge > 0 && on_disk > 0 && ((show_source && cover_w < 175.) || cover_w < 140.);
        let suppress_top_left = display == Display::Panorama && scrim && card_h < 118.;
        let status_pill_label = status_pill_label.filter(|_| !suppress_top_left);
        let show_local_left = local_tag.is_some() && !suppress_top_left && (top_right_busy || (cover_w < 140. && status_pill_label.is_some()));
        let tracked_top_left = tracked_tag.filter(|_| !split_badges && !suppress_top_left && display != Display::Cover);
        let scrim_accent = if theme::is_light() {
            theme::mix(theme::accent(), 0xFFFFFF, 0.55)
        } else {
            theme::accent_text()
        };
        let art = div()
            .relative()
            .rounded(u(art_rad))
            .overflow_hidden()
            .child(card_cover(base_cover, st.read_fraction, st.caught_up, art_rad, self.cards.show_progress_bar))
            .when(selected, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(u(art_rad))
                        .bg(theme::with_alpha(theme::accent(), 0x22))
                        .when(r.allows_colored_outer_ring, |b| {
                            b.border_2().border_color(theme::with_alpha(
                                theme::accent(),
                                (r.max_accent_border_alpha * 255.).round() as u8,
                            ))
                        })
                        .when(!r.allows_colored_outer_ring && r.edge_style != crate::design::EdgeStyle::SolidFill, |b| {
                            b.border_1().border_color(theme::rim_strong())
                        }),
                )
            })
            .children(icon)
            .when(status_pill_label.is_some() || (show_local_left && display != Display::Cover) || tracked_top_left.is_some(), |d| {
                let top_y = if top_left_below_counts {
                    if counts_wrap { 62. } else { 38. }
                } else {
                    8.
                };
                d.child(
                    div()
                        .absolute()
                        .top(u(top_y))
                        .left(u(8.))
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(u(4.))
                        .when_some(status_pill_label, |col, lbl| {
                            let (pill_bg, pill_fg) = if st.caught_up {
                                (rgb(0x09090B), 0xF5F2EC)
                            } else {
                                (rgb(theme::accent()), theme::on(theme::accent()))
                            };
                            col.child(
                                div()
                                    .h(u(22.))
                                    .px(u(6.))
                                    .rounded(u(r.status_badge_radius))
                                    .flex()
                                    .items_center()
                                    .bg(pill_bg)
                                    .when(st.caught_up, |b| b.border_1().border_color(gpui::rgba(0xFFFFFF24)))
                                    .font_family(crate::fonts::mono())
                                    .text_size(u(10.))
                                    .text_color(rgb(pill_fg))
                                    .child(lbl),
                            )
                        })
                        .when_some(tracked_top_left, |col, tag| {
                            col.child(
                                div()
                                    .px(u(5.))
                                    .py(u(2.))
                                    .rounded(u(r.status_badge_radius))
                                    .bg(rgb(0x09090B))
                                    .border_1()
                                    .border_color(gpui::rgba(0xFFFFFF24))
                                    .font_family(crate::fonts::mono())
                                    .text_size(u(9.5))
                                    .text_color(rgb(0x4ADE80))
                                    .child(tag),
                            )
                        })
                        .when_some(local_tag.filter(|_| show_local_left && display != Display::Cover), |col, tag| {
                            col.child(
                                div()
                                    .px(u(5.))
                                    .py(u(2.))
                                    .rounded(u(r.status_badge_radius))
                                    .bg(theme::with_alpha(theme::surface(), 0xE6))
                                    .when(r.edge_style != crate::design::EdgeStyle::SolidFill, |b| b.border_1().border_color(crate::ui::control_border_color(&r)))
                                    .font_family(crate::fonts::mono())
                                    .text_size(u(9.5))
                                    .text_color(rgb(theme::accent_text()))
                                    .child(tag),
                            )
                        }),
                )
            })
            .when_some(local_tag.filter(|_| !show_local_left && !suppress_top_left && display != Display::Cover), |d, tag| {
                d.child(
                    div()
                        .absolute()
                        .top(u(8.))
                        .right(u(8.))
                        .px(u(5.))
                        .py(u(2.))
                        .rounded(u(r.status_badge_radius))
                        .bg(theme::with_alpha(theme::surface(), 0xE6))
                        .when(r.edge_style != crate::design::EdgeStyle::SolidFill, |b| b.border_1().border_color(crate::ui::control_border_color(&r)))
                        .font_family(crate::fonts::mono())
                        .text_size(u(9.5))
                        .text_color(rgb(theme::accent_text()))
                        .child(tag),
                )
            })
            .when(((show_lang && lang_code.is_some()) || (show_status && status_lbl.is_some()) || (split_badges && tracked_tag.is_some())) && display != Display::Cover && display != Display::Compact && !scrim, |d| {
                d.child(
                    div()
                        .absolute()
                        .bottom(u(if self.cards.show_progress_bar { 10. } else { 8. }))
                        .left(u(8.))
                        .right(u(if show_resume { 42. } else { 8. }))
                        .flex()
                        .flex_wrap()
                        .gap(u(4.))
                        .when_some(show_lang.then_some(lang_code.clone()).flatten(), |d, l| {
                            d.child(div().px(u(5.)).py(u(2.)).rounded(u(r.status_badge_radius)).bg(theme::with_alpha(theme::surface(), 0xDD)).font_family(crate::fonts::mono()).text_size(u(9.5)).text_color(rgb(theme::accent_text())).child(l.to_uppercase()))
                        })
                        .when_some(show_status.then_some(status_lbl).flatten(), |d, st_l| {
                            d.child(div().px(u(5.)).py(u(2.)).rounded(u(r.status_badge_radius)).bg(theme::with_alpha(theme::surface(), 0xDD)).font_family(crate::fonts::mono()).text_size(u(9.)).text_color(rgb(theme::muted())).child(st_l))
                        })
                        .when_some(tracked_tag.filter(|_| split_badges), |d, tag| {
                            d.child(div().px(u(5.)).py(u(2.)).rounded(u(r.status_badge_radius)).bg(rgb(0x09090B)).border_1().border_color(gpui::rgba(0xFFFFFF24)).font_family(crate::fonts::mono()).text_size(u(9.5)).text_color(rgb(0x4ADE80)).child(tag))
                        }),
                )
            })
            .when((display == Display::Compact) || (scrim && display != Display::Cover), |d| {
                let show_inline_chips = has_inline_chips;
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .child(crate::ui::cover_scrim_overlay())
                        .flex()
                        .flex_col()
                        .justify_end()
                        .gap(u(2.))
                        .p(u(8.))
                        .when(show_inline_chips, |b| {
                            b.child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(u(4.))
                                    .pb(u(2.))
                                    .when_some(show_lang.then_some(lang_code).flatten(), |d, l| {
                                        d.child(div().px(u(4.)).py(u(1.)).rounded(u(r.status_badge_radius)).bg(theme::with_alpha(theme::surface(), 0xDD)).font_family(crate::fonts::mono()).text_size(u(9.)).text_color(rgb(theme::accent_text())).child(l.to_uppercase()))
                                    })
                                    .when_some(show_status.then_some(status_lbl).flatten(), |d, st_l| {
                                        d.child(div().px(u(4.)).py(u(1.)).rounded(u(r.status_badge_radius)).bg(theme::with_alpha(theme::surface(), 0xDD)).font_family(crate::fonts::mono()).text_size(u(9.)).text_color(rgb(theme::muted())).child(st_l))
                                    })
                                    .when_some(tracked_tag.filter(|_| split_badges), |d, tag| {
                                        d.child(div().px(u(4.)).py(u(1.)).rounded(u(r.status_badge_radius)).bg(rgb(0x09090B)).border_1().border_color(gpui::rgba(0xFFFFFF24)).font_family(crate::fonts::mono()).text_size(u(9.)).text_color(rgb(0x4ADE80)).child(tag))
                                    }),
                            )
                        })
                        .child(div().w_full().pr(u(if show_resume && (display == Display::Compact || scrim) { 36. } else { 0. })).line_height(u(16.)).text_size(u(12.5)).font_weight(FontWeight::SEMIBOLD).line_clamp(title_clamp).text_ellipsis().text_color(rgb(crate::ui::COVER_SCRIM_TEXT)).child(title.clone()))
                        .when(scrim && !self.cards.hide_subtitle, |d| {
                            d.child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(u(6.))
                                    .font_family(crate::fonts::mono())
                                    .text_size(u(11.5))
                                    .child(div().flex_none().text_color(theme::with_alpha(crate::ui::COVER_SCRIM_TEXT, 0xCC)).child(meta_left.clone()))
                                    .child(div().min_w_0().truncate().text_color(rgb(scrim_accent)).child(source_name.clone())),
                            )
                        }),
                )
            })
            .when(show_resume, |d| {
                let title_h_est = title_clamp as f32 * 16.;
                let extra_h = if scrim && !self.cards.hide_subtitle {
                    18.
                } else if has_inline_chips {
                    if cover_w < 140. { 38. } else { 20. }
                } else {
                    0.
                };
                let resume_bottom = if display == Display::Compact || scrim {
                    8. + title_h_est + 2. + extra_h
                } else {
                    8.
                };
                d.child(div().absolute().right(u(6.)).bottom(u(resume_bottom))
                    .child(div().id(("resume-cover", i)).size(u(30.)).rounded(u(r.radii.pill)).flex().items_center().justify_center()
                        .bg(rgb(theme::accent())).child(
                            gpui::svg()
                                .path("icons/play.svg")
                                .flex_none()
                                .size(u(12.))
                                .text_color(rgb(theme::on(theme::accent()))),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.resume(i, None, cx);
                        }))))
            })
            .when(bulk, |d| {
                d.child(div().absolute().bottom(u(8.)).right(u(8.)).child(select_box(selected)))
            });
        let show_footer = matches!(display, Display::Comfortable | Display::Panorama) && !scrim;
        let card_grp: SharedString = SharedString::from(format!("lib-card-{i}"));
        let pad = (6. * r.density_pad_scale).round();
        let gap = (6. * r.density_pad_scale).round();
        let base_frame = div().id(("lib", i)).flex().flex_col();
        let frame = if rimmed {
            crate::ui::apply_surface_rim(
                base_frame
                    .p(u(pad))
                    .rounded(u(r.radii.card))
                    .bg(rgb(theme::surface()))
                    .gap(u(gap)),
                &r,
                r.radii.card,
            )
        } else if framed {
            base_frame
                .p(u(pad))
                .rounded(u(r.radii.card))
                .bg(rgb(theme::surface()))
                .gap(u(gap))
        } else {
            base_frame.gap(u((8. * r.density_pad_scale).round()))
        };
        let glow_layer = glow_rest.map(|bg| div().absolute().inset_0().bg(bg)).or_else(|| {
            glow_hover.map(|bg| {
                div()
                    .absolute()
                    .inset_0()
                    .opacity(0.)
                    .group_hover(card_grp.clone(), |s| s.opacity(1.))
                    .bg(bg)
            })
        });
        frame
            .relative()
            .overflow_hidden()
            .group(card_grp)
            .w(u(self.card_w))
            .cursor_pointer()
            .when(self.cards.dim_done && st.caught_up, |d| d.opacity(0.55))
            .when(framed, |d| d.hover(|s| s.bg(rgb(theme::hover()))))
            .children(glow_layer)
            .child(art)
            .when(show_footer, |d| {
                d.child(div().px(u(if framed { 2. } else { 0. })).h(u(title_h)).text_size(u(13.5)).line_height(u(18.)).font_weight(FontWeight::MEDIUM).line_clamp(title_clamp).text_ellipsis().child(title))
                    .when(!self.cards.hide_subtitle, |d| {
                        d.child(
                            div()
                                .px(u(if framed { 2. } else { 0. }))
                                .when(card_var == crate::design::Variant::A && self.cards.card_style.is_empty(), |b| {
                                    b.h(u(22.)).pt(u(4.)).when(r.edge_style != crate::design::EdgeStyle::SolidFill, |b| {
                                        b.border_t_1().border_color(rgb(theme::rule()))
                                    })
                                })
                                .when(!(card_var == crate::design::Variant::A && self.cards.card_style.is_empty()), |b| b.h(u(16.)).line_height(u(16.)).mt(u(-2.)))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(u(6.))
                                .font_family(crate::fonts::mono())
                                .text_size(u(12.))
                                .child(div().flex_none().text_color(rgb(theme::muted())).child(meta_left))
                                .child(div().min_w_0().truncate().text_color(rgb(theme::accent_text())).child(source_name)),
                        )
                    })
            })
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                if !this.bulk_mode {
                    this.menu(i, ev.position, cx);
                }
            }))
            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                if this.bulk_mode {
                    this.toggle_selected(i, ev.modifiers().shift, cx);
                } else if ev.modifiers().control || ev.modifiers().platform {
                    let key = this.key_of(i);
                    this.pick_first(key, cx);
                } else {
                    this.open(i, cx);
                }
            }))
            .into_any_element()
    }


    pub(super) fn updates_day_header(&self, at: i64, series_n: usize, total_n: usize, unread_n: usize, sticky: bool) -> AnyElement {
        let day = crate::time::local_day(at);
        let today = crate::time::local_day(now_ms());
        let label = if day == today {
            "TODAY".to_string()
        } else if day == today - 1 {
            "YESTERDAY".to_string()
        } else {
            day_label(at)
        };
        let count_txt = if unread_n > 0 {
            format!("{unread_n} new {}", if unread_n == 1 { "chapter" } else { "chapters" })
        } else {
            format!("{total_n} {}", if total_n == 1 { "chapter" } else { "chapters" })
        };
        div()
            .w_full()
            .px(u(PAD))
            .when(!sticky, |d| d.pt(u(22.)).pb(u(8.)))
            .when(sticky, |d| {
                d.h(u(34.))
                    .bg(rgb(theme::bg()))
                    .border_b_1()
                    .border_color(rgb(theme::rule()))
                    .occlude()
            })
            .flex()
            .items_center()
            .justify_between()
            .gap(u(10.))
            .font_family(crate::fonts::mono())
            .text_size(u(11.))
            .child(div().min_w_0().truncate().text_color(rgb(theme::muted())).child(format!("{label} • {series_n} SERIES")))
            .child(div().flex_none().text_color(rgb(theme::faint())).child(count_txt))
            .into_any_element()
    }

    pub(super) fn update_row(&mut self, u_ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let (si, ci) = self.updates[u_ix];
        let r = crate::design::resolved();
        let dense = r.families.updates == crate::design::Variant::C && self.updates_view == UpdatesView::Compact;
        let narrow = self.width / crate::zoom().max(0.5) < 860.;
        let image = (!dense).then(|| self.cover_of(si, cx)).flatten();
        let (rel_ts, date_fmt, scan_mode) = {
            let p = self.store.read(cx).prefs();
            (p.use_relative_timestamps(), p.date_format.clone(), p.scanlator_display.clone())
        };
        let s = &self.series[si];
        let saved = self.on_disk(s, ci);
        let read = self.read_flags[&si][ci];
        let ch = &s.chapters[ci];
        let ch_name = ch["name"].as_str().unwrap_or("Chapter").to_string();
        let scan_lbl = format_scanlator(ch["scanlator"].as_str().unwrap_or(""), &scan_mode);
        let ch_display = if scan_lbl.is_empty() { ch_name.clone() } else { format!("{ch_name} • {scan_lbl}") };
        let ch_val = ch.clone();
        let when = ch["dateUpload"]
            .as_i64()
            .filter(|d| *d > 0)
            .map(|d| crate::time::format_date(d, rel_ts, &date_fmt))
            .unwrap_or_default();
        let title = self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string();
        let title_tip = title.clone();
        let ch_tip = ch_display.clone();
        let excluded = {
            let store = self.store.read(cx);
            store.prefs().show_excluded_updates
                && store.get(&s.source, s.url()).is_some_and(|full| {
                    let scan = crate::store::scanlator(ch);
                    !scan.is_empty() && full.hidden_scanlators.iter().any(|h| h == scan)
                })
        };
        let source_name = s.source_name.clone();
        let ch_src_info = {
            let reg = self.registry.read(cx);
            let base = reg.source_or_saved(&s.source, &s.source_name);
            reg.source_for_chapter(&base, ch)
        };
        let ch_installed = ch_src_info.installed;
        let dl_state = (!saved)
            .then(|| {
                let ch_url = ch["url"].as_str().unwrap_or_default();
                crate::downloads::get(cx).read(cx).state(&ch_src_info.id, ch_url).cloned()
            })
            .flatten();
        let rail = if read {
            crate::ui::RowRail::None
        } else if saved {
            crate::ui::RowRail::Saved
        } else {
            crate::ui::RowRail::Unread
        };
        let dl_or_saved = dl_or_saved_slot(
            SharedString::from(format!("upd-dl-{u_ix}")),
            SharedString::from(format!("upd-retry-{u_ix}")),
            saved,
            dl_state,
            ch_installed,
            "DL",
            Some((ch_src_info.id.clone(), ch["url"].as_str().unwrap_or_default().to_string())),
            cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                let s = &this.series[si];
                let ch = s.chapters[ci].clone();
                let source = {
                    let reg = this.registry.read(cx);
                    let base = reg.source_or_saved(&s.source, &s.source_name);
                    reg.source_for_chapter(&base, &ch)
                };
                if !source.installed {
                    return;
                }
                let job = crate::downloads::Job { source, title: s.title().to_string(), manga: s.manga.clone(), chapter: ch };
                crate::downloads::get(cx).update(cx, |d, cx| d.enqueue(vec![job], cx));
            }),
        );
        let row_h = if narrow { 58. } else if dense { r.row_height_px.max(34.) } else { 48. };
        let read_slot = if read {
            div()
                .w(u(52.))
                .h(u(26.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .text_size(u(10.5))
                .text_color(rgb(theme::faint()))
                .child("Read")
                .into_any_element()
        } else {
            let ch_val = ch_val.clone();
            crate::ui::action_button_compact(SharedString::from(format!("upd-mk-{u_ix}")), "Read", crate::ui::ButtonTone::Secondary)
                .w(u(52.))
                .h(u(26.))
                .flex_none()
                .justify_center()
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    let s = &this.series[si];
                    let (src, sname, manga) = (s.source.clone(), s.source_name.clone(), s.manga.clone());
                    this.mark_update(&src, &sname, &manga, std::slice::from_ref(&ch_val), cx);
                }))
                .into_any_element()
        };
        let dim_read = self.cards.dim_done && read;
        let row_inner = crate::ui::apply_row_rail(
            div()
                .id(("upd-row", u_ix))
                .h(u(row_h))
                .px(u(12.))
                .flex()
                .items_center()
                .gap(u(if dense { 10. } else { 12. }))
                .when(r.row_card_style, |d| {
                    d.mb(u(6.)).rounded(u(r.radii.card)).bg(rgb(theme::surface()))
                })
                .when(!r.row_card_style, |d| {
                    d.bg(rgb(theme::surface())).when(r.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                        d.border_b_1().border_color(rgb(if r.row_hairline_rule { theme::rule() } else { theme::border() }))
                    })
                })
                .cursor_pointer()
                .hover(|d| d.bg(rgb(theme::hover()))),
            rail,
            &r,
        );
        let row_el = if r.row_card_style { crate::ui::apply_surface_rim(row_inner, &r, r.radii.card) } else { row_inner };
        let row_el = row_el
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| this.menu(si, ev.position, cx)))
            .when(!dense, |d| d.child(div().flex_none().when(dim_read, |c| c.opacity(0.55)).child(cover(image, "", 26., 36., 0))));
        let row_el = if narrow {
            let meta_line = if when.is_empty() {
                format!("{ch_display} • {source_name}")
            } else {
                format!("{ch_display} • {source_name} • {when}")
            };
            let meta_tip = meta_line.clone();
            row_el.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(u(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .min_w_0()
                            .child(
                                div()
                                    .id(SharedString::from(format!("upd-title-n-{u_ix}")))
                                    .min_w_0()
                                    .truncate()
                                    .text_size(u(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .when(dim_read, |t| t.text_color(rgb(theme::muted())))
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(title_tip.clone().into())).into())
                                    .child(title),
                            )
                            .when(excluded, |d| d.child(crate::ui::status_pill("Excluded", crate::ui::StatusTone::Warn).flex_none())),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("upd-meta-n-{u_ix}")))
                            .min_w_0()
                            .truncate()
                            .text_size(u(11.5))
                            .text_color(rgb(theme::muted()))
                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(meta_tip.clone().into())).into())
                            .child(meta_line),
                    ),
            )
        } else {
            row_el
                .child(
                    div()
                        .flex_1()
                        .min_w(u(140.))
                        .flex()
                        .items_center()
                        .gap(u(10.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(u(6.))
                                .child(
                                    div()
                                        .id(SharedString::from(format!("upd-title-{u_ix}")))
                                        .min_w_0()
                                        .truncate()
                                        .text_size(u(if dense { 12.5 } else { 13. }))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .when(dim_read, |t| t.text_color(rgb(theme::muted())))
                                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(title_tip.clone().into())).into())
                                        .child(title),
                                )
                                .when(excluded, |d| d.child(crate::ui::status_pill("Excluded", crate::ui::StatusTone::Warn).flex_none())),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("upd-ch-{u_ix}")))
                                .flex_1()
                                .min_w(u(120.))
                                .max_w(u(420.))
                                .truncate()
                                .text_size(u(if dense { 12. } else { 12.5 }))
                                .text_color(rgb(if dim_read { theme::faint() } else { theme::muted() }))
                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(ch_tip.clone().into())).into())
                                .child(ch_display),
                        ),
                )
                .child(div().w(u(112.)).flex_none().truncate().font_family(crate::fonts::mono()).text_size(u(11.)).text_color(rgb(theme::faint())).child(source_name))
                .child(div().w(u(76.)).flex_none().text_right().font_family(crate::fonts::mono()).text_size(u(11.)).text_color(rgb(theme::faint())).child(when))
        };
        div()
            .w_full()
            .px(u(PAD))
            .child(
                row_el
                    .child(read_slot)
                    .child(dl_or_saved)
                    .on_click(cx.listener(move |this, _, _, cx| this.resume(si, Some(ci), cx))),
            )
            .into_any_element()
    }

    pub(super) fn grouped_drop_row(&mut self, gi: usize, cx: &mut Context<Self>) -> AnyElement {
        let (si, chapters, latest_at, day_key) = self.grouped_drops[gi].clone();
        let r = crate::design::resolved();
        let dense = r.families.updates == crate::design::Variant::C && self.updates_view == UpdatesView::Grouped;
        let image = (!dense).then(|| self.cover_of(si, cx)).flatten();
        let (rel_ts, date_fmt) = {
            let p = self.store.read(cx).prefs();
            (p.use_relative_timestamps(), p.date_format.clone())
        };
        let s = &self.series[si];
        let read = &self.read_flags[&si];
        let fresh: Vec<usize> = chapters.iter().copied().filter(|&ci| !read[ci]).collect();
        let open_ci = drop_open_target(s, &chapters, read);
        let disp_ci = drop_display_chapter(s, &chapters, read).or(open_ci);
        let subtitle_ch = disp_ci
            .and_then(|ci| s.chapters[ci]["name"].as_str())
            .unwrap_or("Chapter")
            .to_string();
        let title = self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string();
        let source_name = s.source_name.clone();
        let when = if latest_at > 0 { crate::time::format_date(latest_at, rel_ts, &date_fmt) } else { String::new() };
        let sub = if when.is_empty() {
            format!("{subtitle_ch} • {source_name}")
        } else {
            format!("{subtitle_ch} • {source_name} • {when}")
        };
        let total = chapters.len();
        let fresh_n = fresh.len();
        let dl_chapters: Vec<usize> = chapters.iter().copied().filter(|&ci| !self.on_disk(s, ci)).collect();
        let all_saved = !chapters.is_empty() && dl_chapters.is_empty();
        let any_installable = {
            let reg = self.registry.read(cx);
            let base_src = reg.source_or_saved(&s.source, &s.source_name);
            dl_chapters.iter().any(|&ci| reg.source_for_chapter(&base_src, &s.chapters[ci]).installed)
        };
        let any_excluded = {
            let store = self.store.read(cx);
            store.prefs().show_excluded_updates
                && store.get(&s.source, s.url()).is_some_and(|full| {
                    !full.hidden_scanlators.is_empty()
                        && chapters.iter().any(|&ci| {
                            let scan = crate::store::scanlator(&s.chapters[ci]);
                            !scan.is_empty() && full.hidden_scanlators.iter().any(|h| h == scan)
                        })
                })
        };
        let exp_key = if day_key.is_empty() {
            format!("{}\u{1}{}", s.source, s.url())
        } else {
            format!("{}\u{1}{}\u{1}{day_key}", s.source, s.url())
        };
        let expanded = self.expanded_drops.contains(&exp_key);
        let mark_chapters = fresh.clone();
        let rail = if fresh_n > 0 {
            crate::ui::RowRail::Unread
        } else if all_saved {
            crate::ui::RowRail::Saved
        } else {
            crate::ui::RowRail::None
        };
        let dl_label = if dl_chapters.len() > 1 { "DL all" } else { "DL" };
        let grouped_card = r.row_card_style || r.families.updates == crate::design::Variant::B;
        let row_h = if dense { r.row_height_px.max(36.) } else { 62. };
        let dim_grp = self.cards.dim_done && fresh_n == 0;
        let dl_state_grp = (!all_saved && !dl_chapters.is_empty()).then(|| {
            let dl_store = crate::downloads::get(cx).read(cx);
            let reg = self.registry.read(cx);
            let base = reg.source_or_saved(&s.source, &s.source_name);
            group_dl_state(&dl_chapters, s, &base, reg, dl_store)
        }).flatten();
        let row_inner = crate::ui::apply_row_rail(
            div()
                .id(("gdrop", gi))
                .h(u(row_h))
                .px(u(14.))
                .flex()
                .items_center()
                .gap(u(if dense { 10. } else { 12. }))
                .when(grouped_card, |d| {
                    d.mb(u(6.)).rounded(u(r.radii.card)).bg(rgb(theme::surface()))
                })
                .when(!grouped_card, |d| {
                    d.bg(rgb(theme::surface())).when(r.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                        d.border_b_1().border_color(rgb(if r.row_hairline_rule { theme::rule() } else { theme::border() }))
                    })
                })
                .cursor_pointer()
                .hover(|d| d.bg(rgb(theme::hover()))),
            rail,
            &r,
        );
        let row_el = if grouped_card { crate::ui::apply_surface_rim(row_inner, &r, r.radii.card) } else { row_inner };
        let read_slot = if mark_chapters.is_empty() {
            div().w(u(52.)).h(u(26.)).flex_none().into_any_element()
        } else {
            crate::ui::action_button_compact(SharedString::from(format!("gd-mk-{gi}")), "Read", crate::ui::ButtonTone::Secondary)
                .w(u(52.))
                .h(u(26.))
                .flex_none()
                .justify_center()
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    let s = &this.series[si];
                    let chs: Vec<Value> = mark_chapters.iter().map(|&ci| s.chapters[ci].clone()).collect();
                    let (src, sname, manga) = (s.source.clone(), s.source_name.clone(), s.manga.clone());
                    this.mark_update(&src, &sname, &manga, &chs, cx);
                }))
                .into_any_element()
        };
        let dl_retry_key = dl_state_grp.as_ref().and_then(|(k, _)| k.clone());
        let dl_slot = dl_or_saved_slot(
            SharedString::from(format!("gd-dl-{gi}")),
            SharedString::from(format!("gd-retry-{gi}")),
            all_saved,
            dl_state_grp.and_then(|(_, st)| st),
            any_installable,
            dl_label,
            dl_retry_key,
            cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                let s = &this.series[si];
                let reg = this.registry.read(cx);
                let base = reg.source_or_saved(&s.source, &s.source_name);
                let jobs: Vec<_> = dl_chapters
                    .iter()
                    .rev()
                    .filter_map(|&ci| {
                        let ch = s.chapters[ci].clone();
                        let source = reg.source_for_chapter(&base, &ch);
                        source.installed.then(|| crate::downloads::Job {
                            source,
                            title: s.title().to_string(),
                            manga: s.manga.clone(),
                            chapter: ch,
                        })
                    })
                    .collect();
                if !jobs.is_empty() {
                    crate::downloads::get(cx).update(cx, |d, cx| d.enqueue(jobs, cx));
                }
            }),
        );
        let sub_tip = sub.clone();
        div()
            .w_full()
            .px(u(PAD))
            .child(
                row_el
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| this.menu(si, ev.position, cx)))
                    .when(!dense, |d| d.child(div().flex_none().when(dim_grp, |c| c.opacity(0.55)).child(cover(image, "", 36., 50., 0))))
                    .when(dense, |d| {
                        let t_tip = title.clone();
                        let s_tip = sub_tip.clone();
                        d.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .max_w(u(360.))
                                .flex()
                                .items_center()
                                .gap(u(6.))
                                .child(
                                    div()
                                        .id(("gdrop-t", gi))
                                        .min_w_0()
                                        .truncate()
                                        .text_size(u(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .when(dim_grp, |t| t.text_color(rgb(theme::muted())))
                                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(t_tip.clone().into())).into())
                                        .child(title.clone()),
                                )
                                .when(any_excluded, |d| d.child(crate::ui::status_pill("Excluded", crate::ui::StatusTone::Warn).flex_none())),
                        )
                        .child(
                            div()
                                .id(("gdrop-sub", gi))
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(crate::fonts::mono())
                                .text_size(u(11.5))
                                .text_color(rgb(theme::muted()))
                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(s_tip.clone().into())).into())
                                .child(sub.clone()),
                        )
                    })
                    .when(!dense, |d| {
                        let t_tip = title.clone();
                        let s_tip = sub_tip.clone();
                        d.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(u(2.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(u(6.))
                                        .min_w_0()
                                        .child(
                                            div()
                                                .id(("gdrop-t2", gi))
                                                .min_w_0()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_size(u(14.))
                                                .truncate()
                                                .when(dim_grp, |t| t.text_color(rgb(theme::muted())))
                                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(t_tip.clone().into())).into())
                                                .child(title),
                                        )
                                        .when(any_excluded, |d| d.child(crate::ui::status_pill("Excluded", crate::ui::StatusTone::Warn).flex_none())),
                                )
                                .child(
                                    div()
                                        .id(("gdrop-sub2", gi))
                                        .font_family(crate::fonts::mono())
                                        .text_size(u(11.5))
                                        .text_color(rgb(theme::muted()))
                                        .truncate()
                                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(s_tip.clone().into())).into())
                                        .child(sub),
                                ),
                        )
                    })
                    .when(total > 1, |d| {
                        let pill_txt = if expanded {
                            "Hide".to_string()
                        } else if fresh_n > 0 {
                            format!("{fresh_n} new")
                        } else {
                            format!("{total} ch")
                        };
                        let key_toggle = exp_key.clone();
                        d.child(
                            div()
                                .id(("gd-exp", gi))
                                .flex_none()
                                .h(u(26.))
                                .px(u(10.))
                                .rounded(u(r.radii.pill))
                                .bg(if expanded { rgb(theme::hover()) } else { theme::wash_rgba(theme::accent()) })
                                .hover(|st| st.bg(rgb(theme::hover())))
                                .flex()
                                .items_center()
                                .gap(u(5.))
                                .font_family(crate::fonts::mono())
                                .text_size(u(11.5))
                                .text_color(rgb(if fresh_n > 0 && !expanded { theme::accent_text() } else { theme::muted() }))
                                .cursor_pointer()
                                .child(pill_txt)
                                .child(
                                    gpui::svg()
                                        .path("icons/chevron.svg")
                                        .size(u(10.))
                                        .text_color(rgb(if fresh_n > 0 && !expanded { theme::accent_text() } else { theme::muted() }))
                                        .when(expanded, |s| s.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI)))),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    if !this.expanded_drops.remove(&key_toggle) {
                                        this.expanded_drops.insert(key_toggle.clone());
                                    }
                                    this.preserve_updates_scroll = true;
                                    this.relayout = true;
                                    cx.notify();
                                })),
                        )
                    })
                    .child(read_slot)
                    .child(dl_slot)
                    .on_click(cx.listener(move |this, _, _, cx| match open_ci {
                        Some(ci) => this.resume(si, Some(ci), cx),
                        None => this.open(si, cx),
                    })),
            )
            .into_any_element()
    }

    pub(super) fn grouped_sub_row(&mut self, gi: usize, ci: usize, cx: &mut Context<Self>) -> AnyElement {
        let si = self.grouped_drops[gi].0;
        let (rel_ts, date_fmt, scan_mode) = {
            let p = self.store.read(cx).prefs();
            (p.use_relative_timestamps(), p.date_format.clone(), p.scanlator_display.clone())
        };
        let s = &self.series[si];
        let ch = &s.chapters[ci];
        let ch_name = ch["name"].as_str().unwrap_or("Chapter").to_string();
        let scan_lbl = format_scanlator(ch["scanlator"].as_str().unwrap_or(""), &scan_mode);
        let ch_display = if scan_lbl.is_empty() { ch_name } else { format!("{ch_name} • {scan_lbl}") };
        let ch_tip = ch_display.clone();
        let ch_val = ch.clone();
        let when = ch["dateUpload"]
            .as_i64()
            .filter(|d| *d > 0)
            .map(|d| crate::time::format_date(d, rel_ts, &date_fmt))
            .unwrap_or_default();
        let read = self.read_flags[&si][ci];
        let saved = self.on_disk(s, ci);
        let excluded = {
            let store = self.store.read(cx);
            store.prefs().show_excluded_updates
                && store.get(&s.source, s.url()).is_some_and(|full| {
                    let scan = crate::store::scanlator(ch);
                    !scan.is_empty() && full.hidden_scanlators.iter().any(|h| h == scan)
                })
        };
        let ch_src_info = {
            let reg = self.registry.read(cx);
            let base = reg.source_or_saved(&s.source, &s.source_name);
            reg.source_for_chapter(&base, ch)
        };
        let ch_installed = ch_src_info.installed;
        let dl_state = (!saved)
            .then(|| {
                let ch_url = ch["url"].as_str().unwrap_or_default();
                crate::downloads::get(cx).read(cx).state(&ch_src_info.id, ch_url).cloned()
            })
            .flatten();
        let dim_read = self.cards.dim_done && read;
        let r = crate::design::resolved();
        let dense = r.families.updates == crate::design::Variant::C && self.updates_view == UpdatesView::Grouped;
        let row_inner = div()
            .id(SharedString::from(format!("gsub-{gi}-{ci}")))
            .h(u(if dense { 34. } else { 38. }))
            .pl(u(if dense { 28. } else { 62. }))
            .pr(u(14.))
            .flex()
            .items_center()
            .gap(u(10.))
            .when(r.row_card_style, |d| {
                d.mb(u(4.)).rounded(u(r.radii.ctrl)).bg(rgb(theme::panel_bg()))
            })
            .when(!r.row_card_style, |d| {
                d.bg(rgb(theme::panel_bg())).when(r.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                    d.border_b_1().border_color(rgb(if r.row_hairline_rule { theme::rule() } else { theme::border() }))
                })
            })
            .cursor_pointer()
            .hover(|d| d.bg(rgb(theme::hover())));
        let row = (if r.row_card_style { crate::ui::apply_surface_rim(row_inner, &r, r.radii.ctrl) } else { row_inner })
            .child(div().flex_none().size(u(5.)).rounded(u(r.radii.pill)).bg(rgb(if read { theme::line() } else if saved { theme::success() } else { theme::accent() })))
            .child(
                div()
                    .id(SharedString::from(format!("gsub-ch-{gi}-{ci}")))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(u(12.5))
                    .text_color(rgb(if dim_read { theme::faint() } else { theme::body() }))
                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(ch_tip.clone().into())).into())
                    .child(ch_display),
            )
            .when(excluded, |d| d.child(crate::ui::status_pill("Excluded", crate::ui::StatusTone::Warn).flex_none()))
            .child(div().w(u(76.)).flex_none().text_right().font_family(crate::fonts::mono()).text_size(u(11.)).text_color(rgb(theme::faint())).child(when))
            .child(if read {
                div().w(u(52.)).h(u(26.)).flex_none().into_any_element()
            } else {
                crate::ui::action_button_compact(SharedString::from(format!("gsub-mk-{gi}-{ci}")), "Read", crate::ui::ButtonTone::Secondary)
                    .w(u(52.))
                    .h(u(26.))
                    .flex_none()
                    .justify_center()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        let s = &this.series[si];
                        let (src, sname, manga) = (s.source.clone(), s.source_name.clone(), s.manga.clone());
                        this.mark_update(&src, &sname, &manga, std::slice::from_ref(&ch_val), cx);
                    }))
                    .into_any_element()
            })
            .child(dl_or_saved_slot(
                SharedString::from(format!("gsub-dl-{gi}-{ci}")),
                SharedString::from(format!("gsub-retry-{gi}-{ci}")),
                saved,
                dl_state,
                ch_installed,
                "DL",
                Some((ch_src_info.id.clone(), ch["url"].as_str().unwrap_or_default().to_string())),
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    let s = &this.series[si];
                    let ch = s.chapters[ci].clone();
                    let source = {
                        let reg = this.registry.read(cx);
                        let base = reg.source_or_saved(&s.source, &s.source_name);
                        reg.source_for_chapter(&base, &ch)
                    };
                    if !source.installed {
                        return;
                    }
                    let job = crate::downloads::Job { source, title: s.title().to_string(), manga: s.manga.clone(), chapter: ch };
                    crate::downloads::get(cx).update(cx, |d, cx| d.enqueue(vec![job], cx));
                }),
            ))
            .on_click(cx.listener(move |this, _, _, cx| this.resume(si, Some(ci), cx)));
        div().w_full().px(u(PAD)).child(row).into_any_element()
    }

    pub(super) fn panorama_drop_card(&mut self, i: usize, _w: f32, cx: &mut Context<Self>) -> AnyElement {
        let si = self.drops[i].series;
        let chapters = self.filtered_drop_chapters.get(&i).unwrap_or(&self.drops[i].chapters).clone();
        let image = self.cover_of(si, cx);
        let cover_rgb = self.cover_key_of(si, cx).as_deref().and_then(crate::covers::dominant_rgb);
        let (rel_ts, date_fmt, scan_mode, glow_rest, glow_hover) = {
            let p = self.store.read(cx).prefs();
            let rest = crate::ui::card_glow_bg(cover_rgb, false, false, p);
            let hov = rest.is_none().then(|| crate::ui::card_glow_bg(cover_rgb, false, true, p)).flatten();
            (p.use_relative_timestamps(), p.date_format.clone(), p.scanlator_display.clone(), rest, hov)
        };
        let s = &self.series[si];
        let read = &self.read_flags[&si];
        let fresh: Vec<usize> = chapters.iter().copied().filter(|&ci| !read[ci]).collect();
        let open = drop_open_target(s, &chapters, read);
        let disp_ci = drop_display_chapter(s, &chapters, read).or(open);
        let latest_ch = disp_ci.map(|ci| s.chapters[ci]["name"].as_str().unwrap_or("Chapter").to_string()).unwrap_or_default();
        let scan_lbl = disp_ci
            .and_then(|ci| s.chapters[ci]["scanlator"].as_str())
            .map(|raw| format_scanlator(raw, &scan_mode))
            .unwrap_or_default();
        let latest_display = if scan_lbl.is_empty() { latest_ch } else { format!("{latest_ch} • {scan_lbl}") };
        let extra = chapters.len().saturating_sub(1);
        let dl_chapters: Vec<usize> = chapters.iter().copied().filter(|&ci| !self.on_disk(s, ci)).collect();
        let mark_chapters = fresh.clone();
        let all_saved = !chapters.is_empty() && dl_chapters.is_empty();
        let any_installable = {
            let reg = self.registry.read(cx);
            let base_src = reg.source_or_saved(&s.source, &s.source_name);
            dl_chapters.iter().any(|&ci| reg.source_for_chapter(&base_src, &s.chapters[ci]).installed)
        };
        let title = self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string();
        let title_tip = title.clone();
        let src_name = s.source_name.clone();
        let latest_ts = chapters
            .iter()
            .filter_map(|&ci| s.chapters[ci]["dateUpload"].as_i64().filter(|&d| d > 0))
            .max()
            .unwrap_or(self.drops[i].at);
        let when_txt = if latest_ts > 0 { crate::time::format_date(latest_ts, rel_ts, &date_fmt) } else { String::new() };
        let meta_txt = if when_txt.is_empty() { src_name } else { format!("{src_name} • {when_txt}") };
        let any_excluded = {
            let store = self.store.read(cx);
            store.prefs().show_excluded_updates
                && store.get(&s.source, s.url()).is_some_and(|full| {
                    !full.hidden_scanlators.is_empty()
                        && chapters.iter().any(|&ci| {
                            let scan = crate::store::scanlator(&s.chapters[ci]);
                            !scan.is_empty() && full.hidden_scanlators.iter().any(|h| h == scan)
                        })
                })
        };
        let r_pd = crate::design::resolved();
        let dim_pd = self.cards.dim_done && fresh.is_empty();
        let pd_grp: SharedString = SharedString::from(format!("pdrop-card-{i}"));
        let pd_glow = glow_rest.map(|bg| div().absolute().inset_0().bg(bg)).or_else(|| {
            glow_hover.map(|bg| {
                div()
                    .absolute()
                    .inset_0()
                    .opacity(0.)
                    .group_hover(pd_grp.clone(), |st| st.opacity(1.))
                    .bg(bg)
            })
        });
        let dl_state_pd = (!all_saved && !dl_chapters.is_empty()).then(|| {
            let dl_store = crate::downloads::get(cx).read(cx);
            let reg = self.registry.read(cx);
            let base = reg.source_or_saved(&s.source, &s.source_name);
            group_dl_state(&dl_chapters, s, &base, reg, dl_store)
        }).flatten();
        let meta_tip = meta_txt.clone();
        crate::ui::apply_overlay_rim_stateful(
            div()
                .id(("pdrop", i))
                .group(pd_grp)
                .h_full()
                .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| this.menu(si, ev.position, cx)))
                .flex()
                .flex_col()
                .rounded(u(r_pd.radii.card))
                .overflow_hidden()
                .bg(rgb(theme::surface())),
            &r_pd,
        )
            .cursor_pointer()
            .when(r_pd.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.hover(|st| st.border_color(theme::rim_strong()))
            })
            .child(
                div()
                    .relative()
                    .h(u(104.))
                    .p(u(12.))
                    .bg(rgb(theme::panel_bg()))
                    .children(pd_glow)
                    .flex()
                    .items_center()
                    .gap(u(12.))
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .rounded(u(r_pd.radii.ctrl))
                            .overflow_hidden()
                            .when(dim_pd, |d| d.opacity(0.55))
                            .child(cover(image, &title, 54., 80., 0)),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(u(4.))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(u(5.))
                                    .child(if fresh.is_empty() {
                                        crate::ui::status_pill("Read", crate::ui::StatusTone::Neutral)
                                    } else {
                                        crate::ui::status_pill(format!("{} new", fresh.len()), crate::ui::StatusTone::Accent)
                                    })
                                    .when(any_excluded, |d| d.child(crate::ui::status_pill("Excluded", crate::ui::StatusTone::Warn))),
                            )
                            .child(
                                div()
                                    .id(("pdrop-t", i))
                                    .text_size(u(14.))
                                    .line_height(u(17.5))
                                    .font_weight(FontWeight::BOLD)
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(title_tip.clone().into())).into())
                                    .child(title),
                            )
                            .child(
                                div()
                                    .id(("pdrop-meta", i))
                                    .truncate()
                                    .font_family(crate::fonts::mono())
                                    .text_size(u(11.))
                                    .text_color(rgb(theme::muted()))
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(meta_tip.clone().into())).into())
                                    .child(meta_txt),
                            ),
                    ),
            )
            .child(
                div()
                    .h(u(50.))
                    .px(u(12.))
                    .border_t_1()
                    .border_color(rgb(theme::rule()))
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(u(12.))
                                    .text_color(rgb(if dim_pd { theme::faint() } else { theme::body() }))
                                    .child(latest_display),
                            )
                            .when(extra > 0, |d| {
                                d.child(
                                    div()
                                        .id(("pdrop-more", i))
                                        .flex_none()
                                        .h(u(20.))
                                        .px(u(7.))
                                        .rounded(u(r_pd.radii.pill))
                                        .bg(rgb(theme::panel_bg()))
                                        .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
                                        .flex()
                                        .items_center()
                                        .font_family(crate::fonts::mono())
                                        .text_size(u(10.))
                                        .text_color(rgb(theme::muted()))
                                        .cursor_pointer()
                                        .child(format!("+{extra} more"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.open_chapters(si, cx);
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(u(5.))
                            .when(!mark_chapters.is_empty(), |d| {
                                d.child(
                                    crate::ui::action_button_compact(SharedString::from(format!("pdrop-mk-{i}")), "Read", crate::ui::ButtonTone::Secondary)
                                        .w(u(52.))
                                        .h(u(26.))
                                        .justify_center()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            let s = &this.series[si];
                                            let chs: Vec<Value> = mark_chapters.iter().map(|&ci| s.chapters[ci].clone()).collect();
                                            let (src, sn, manga) = (s.source.clone(), s.source_name.clone(), s.manga.clone());
                                            this.mark_update(&src, &sn, &manga, &chs, cx);
                                        })),
                                )
                            })
                            .child({
                                let retry_k = dl_state_pd.as_ref().and_then(|(k, _)| k.clone());
                                dl_or_saved_slot(
                                    SharedString::from(format!("pdrop-dl-{i}")),
                                    SharedString::from(format!("pdrop-retry-{i}")),
                                    all_saved,
                                    dl_state_pd.and_then(|(_, st)| st),
                                    any_installable,
                                    if dl_chapters.len() > 1 { "DL all" } else { "DL" },
                                    retry_k,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        let s = &this.series[si];
                                        let reg = this.registry.read(cx);
                                        let base = reg.source_or_saved(&s.source, &s.source_name);
                                        let jobs: Vec<_> = dl_chapters
                                            .iter()
                                            .rev()
                                            .filter_map(|&ci| {
                                                let ch = s.chapters[ci].clone();
                                                let source = reg.source_for_chapter(&base, &ch);
                                                source.installed.then(|| crate::downloads::Job {
                                                    source,
                                                    title: s.title().to_string(),
                                                    manga: s.manga.clone(),
                                                    chapter: ch,
                                                })
                                            })
                                            .collect();
                                        if !jobs.is_empty() {
                                            crate::downloads::get(cx).update(cx, |d, cx| d.enqueue(jobs, cx));
                                        }
                                    }),
                                )
                            }),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| match open {
                Some(ci) => this.resume(si, Some(ci), cx),
                None => this.open(si, cx),
            }))
            .into_any_element()
    }

    pub(super) fn drop_card(&mut self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let si = self.drops[i].series;
        let chapters = self.filtered_drop_chapters.get(&i).unwrap_or(&self.drops[i].chapters).clone();
        let image = self.cover_of(si, cx);
        let cover_rgb = self.cover_key_of(si, cx).as_deref().and_then(crate::covers::dominant_rgb);
        let (rel_ts, date_fmt, scan_mode, glow_rest, glow_hover) = {
            let p = self.store.read(cx).prefs();
            let rest = crate::ui::card_glow_bg(cover_rgb, false, false, p);
            let hov = rest.is_none().then(|| crate::ui::card_glow_bg(cover_rgb, false, true, p)).flatten();
            (p.use_relative_timestamps(), p.date_format.clone(), p.scanlator_display.clone(), rest, hov)
        };
        let s = &self.series[si];
        let read = &self.read_flags[&si];
        let fresh: Vec<usize> = chapters.iter().copied().filter(|&ci| !read[ci]).collect();
        let open = drop_open_target(s, &chapters, read);
        let disp_ci = drop_display_chapter(s, &chapters, read).or(open);
        let ch_line = disp_ci
            .map(|ci| {
                let ch = &s.chapters[ci];
                let ch_name = ch["name"].as_str().unwrap_or("Chapter");
                let scan = format_scanlator(ch["scanlator"].as_str().unwrap_or(""), &scan_mode);
                if scan.is_empty() {
                    ch_name.to_string()
                } else {
                    format!("{ch_name} • {scan}")
                }
            })
            .unwrap_or_default();
        let more = chapters.len().saturating_sub(1);
        let latest_ts = chapters
            .iter()
            .filter_map(|&ci| s.chapters[ci]["dateUpload"].as_i64().filter(|&d| d > 0))
            .max()
            .unwrap_or(self.drops[i].at);
        let when_txt = if latest_ts > 0 { crate::time::format_date(latest_ts, rel_ts, &date_fmt) } else { String::new() };
        let meta_txt = if when_txt.is_empty() {
            s.source_name.clone()
        } else {
            format!("{} • {when_txt}", s.source_name)
        };
        let any_excluded = {
            let store = self.store.read(cx);
            store.prefs().show_excluded_updates
                && store.get(&s.source, s.url()).is_some_and(|full| {
                    !full.hidden_scanlators.is_empty()
                        && chapters.iter().any(|&ci| {
                            let scan = crate::store::scanlator(&s.chapters[ci]);
                            !scan.is_empty() && full.hidden_scanlators.iter().any(|h| h == scan)
                        })
                })
        };
        let dl_chapters: Vec<usize> = chapters.iter().copied().filter(|&ci| !self.on_disk(s, ci)).collect();
        let mark_chapters = fresh.clone();
        let all_saved = !chapters.is_empty() && dl_chapters.is_empty();
        let any_installable = {
            let reg = self.registry.read(cx);
            let base_src = reg.source_or_saved(&s.source, &s.source_name);
            dl_chapters.iter().any(|&ci| reg.source_for_chapter(&base_src, &s.chapters[ci]).installed)
        };
        let dt = self.store.read(cx).display_title(&s.source, s.url(), s.title()).to_string();
        let t_tip = dt.clone();
        let r_dr = crate::design::resolved();
        let card_grp: SharedString = SharedString::from(format!("upd-card-{i}"));
        let glow_layer = glow_rest.map(|bg| div().absolute().inset_0().bg(bg)).or_else(|| {
            glow_hover.map(|bg| {
                div()
                    .absolute()
                    .inset_0()
                    .opacity(0.)
                    .group_hover(card_grp.clone(), |st| st.opacity(1.))
                    .bg(bg)
            })
        });
        let dim_dr = self.cards.dim_done && fresh.is_empty();
        let meta_tip = meta_txt.clone();
        let dl_state_dr = (!all_saved && !dl_chapters.is_empty()).then(|| {
            let dl_store = crate::downloads::get(cx).read(cx);
            let reg = self.registry.read(cx);
            let base = reg.source_or_saved(&s.source, &s.source_name);
            group_dl_state(&dl_chapters, s, &base, reg, dl_store)
        }).flatten();
        let card = crate::ui::apply_surface_rim(
            div()
                .id(("drop", i))
                .group(card_grp)
                .relative()
                .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| this.menu(si, ev.position, cx)))
                .flex()
                .items_stretch()
                .gap(u(12.))
                .p(u(10.))
                .rounded(u(r_dr.radii.card))
                .overflow_hidden()
                .bg(rgb(theme::surface()))
                .cursor_pointer(),
            &r_dr,
            r_dr.radii.card,
        )
            .children(glow_layer)
            .child(
                div()
                    .relative()
                    .flex_none()
                    .rounded(u(r_dr.radii.ctrl))
                    .overflow_hidden()
                    .when(dim_dr, |d| d.opacity(0.55))
                    .child(cover(image, &dt, 64., 94., 0)),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(u(3.))
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .justify_between()
                            .gap(u(6.))
                            .child(
                                div()
                                    .id(("drop-t", i))
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(u(13.5))
                                    .line_height(u(17.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(t_tip.clone().into())).into())
                                    .child(dt),
                            )
                            .child(if fresh.is_empty() {
                                crate::ui::status_pill("Read", crate::ui::StatusTone::Neutral)
                            } else {
                                crate::ui::status_pill(format!("{} new", fresh.len()), crate::ui::StatusTone::Accent)
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(5.))
                            .min_w_0()
                            .child(
                                div()
                                    .id(("drop-meta", i))
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(crate::fonts::mono())
                                    .text_size(u(10.5))
                                    .text_color(rgb(theme::faint()))
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(meta_tip.clone().into())).into())
                                    .child(meta_txt),
                            )
                            .when(any_excluded, |d| d.child(crate::ui::status_pill("Excluded", crate::ui::StatusTone::Warn).flex_none())),
                    )
                    .child(
                        div()
                            .mt_auto()
                            .min_w_0()
                            .truncate()
                            .text_size(u(12.))
                            .text_color(rgb(theme::body()))
                            .child(ch_line),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(u(6.))
                            .pt(u(2.))
                            .child(if more > 0 {
                                div()
                                    .id(("drop-more", i))
                                    .flex_none()
                                    .h(u(20.))
                                    .px(u(7.))
                                    .rounded(u(r_dr.radii.pill))
                                    .bg(rgb(theme::panel_bg()))
                                    .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
                                    .flex()
                                    .items_center()
                                    .font_family(crate::fonts::mono())
                                    .text_size(u(10.))
                                    .text_color(rgb(theme::muted()))
                                    .cursor_pointer()
                                    .child(format!("+{more} more"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.open_chapters(si, cx);
                                    }))
                                    .into_any_element()
                            } else {
                                div().into_any_element()
                            })
                            .child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(u(5.))
                                    .when(!mark_chapters.is_empty(), |d| {
                                        d.child(
                                            crate::ui::action_button_compact(format!("drop-mark-{i}"), "Read", crate::ui::ButtonTone::Secondary)
                                                .w(u(52.))
                                                .h(u(26.))
                                                .justify_center()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    let s = &this.series[si];
                                                    let chs: Vec<Value> = mark_chapters.iter().map(|&ci| s.chapters[ci].clone()).collect();
                                                    let (src, url, manga) = (s.source.clone(), s.source_name.clone(), s.manga.clone());
                                                    this.mark_update(&src, &url, &manga, &chs, cx);
                                                })),
                                        )
                                    })
                                    .child({
                                        let retry_k = dl_state_dr.as_ref().and_then(|(k, _)| k.clone());
                                        dl_or_saved_slot(
                                            SharedString::from(format!("drop-dl-{i}")),
                                            SharedString::from(format!("drop-retry-{i}")),
                                            all_saved,
                                            dl_state_dr.and_then(|(_, st)| st),
                                            any_installable,
                                            if dl_chapters.len() > 1 { "DL all" } else { "DL" },
                                            retry_k,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                let s = &this.series[si];
                                                let reg = this.registry.read(cx);
                                                let base = reg.source_or_saved(&s.source, &s.source_name);
                                                let title = s.title().to_string();
                                                let jobs: Vec<_> = dl_chapters
                                                    .iter()
                                                    .rev()
                                                    .filter_map(|&ci| {
                                                        let ch = s.chapters[ci].clone();
                                                        let source = reg.source_for_chapter(&base, &ch);
                                                        source.installed.then(|| crate::downloads::Job {
                                                            source,
                                                            title: title.clone(),
                                                            manga: s.manga.clone(),
                                                            chapter: ch,
                                                        })
                                                    })
                                                    .collect();
                                                if !jobs.is_empty() {
                                                    crate::downloads::get(cx).update(cx, |d, cx| d.enqueue(jobs, cx));
                                                }
                                            }),
                                        )
                                    }),
                            ),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| match open {
                Some(ci) => this.resume(si, Some(ci), cx),
                None => this.open(si, cx),
            }));
        card.h_full().into_any_element()
    }
}

fn select_box(on: bool) -> impl IntoElement {
    crate::ui::checkbox(on, crate::ui::ControlState::Normal)
}

pub(super) fn list_cover_h(r: &crate::design::ResolvedDesign) -> f32 {
    if r.density_pad_scale < 0.95 {
        48.
    } else if r.density_pad_scale > 1.05 {
        64.
    } else {
        56.
    }
}

fn tracker_short_tag(tracker: i64) -> &'static str {
    match tracker {
        1 => "MAL",
        2 => "AL",
        3 => "KT",
        4 => "SH",
        5 => "BG",
        6 => "MU",
        7 => "HK",
        8 => "MB",
        9 => "CM",
        _ => "TR",
    }
}

pub(super) fn effective_card_style(cards: &crate::store::CardOptions, r: &crate::design::ResolvedDesign) -> (bool, bool, bool) {
    match cards.card_style.as_str() {
        "flat" => (false, false, false),
        "framed" => (true, r.edge_style != crate::design::EdgeStyle::SolidFill, false),
        "scrim" => (false, false, true),
        _ => {
            let cv = r.families.cards;
            (
                matches!(cv, crate::design::Variant::B | crate::design::Variant::D),
                cv == crate::design::Variant::D && r.edge_style != crate::design::EdgeStyle::SolidFill,
                cv == crate::design::Variant::C,
            )
        }
    }
}

pub(super) fn card_layout_metrics(card_w: f32, display: Display, cards: &crate::store::CardOptions, r: &crate::design::ResolvedDesign) -> (f32, f32, f32, f32, f32) {
    let card_var = r.families.cards;
    let (framed, rimmed, scrim) = effective_card_style(cards, r);
    let pad_px = if framed { (6. * r.density_pad_scale).round() } else { 0. };
    let border_px = if rimmed { 2. } else { 0. };
    let cover_w = (card_w - 2. * pad_px - border_px).max(40.);
    let aspect = if display == Display::Panorama { 0.65 } else { cards.cover_aspect() };
    let card_h = cover_w * aspect;
    let row_pt = (22. * r.density_pad_scale).round();
    let (_, title_h) = cards.title_metrics();
    let footer_h = if !matches!(display, Display::Comfortable | Display::Panorama) || scrim {
        0.
    } else {
        let gap_px = if framed { (6. * r.density_pad_scale).round() } else { (8. * r.density_pad_scale).round() };
        if cards.hide_subtitle {
            title_h + gap_px
        } else if card_var == crate::design::Variant::A && cards.card_style.is_empty() {
            title_h + 22. + 2. * gap_px
        } else {
            title_h + 16. + 2. * gap_px
        }
    };
    let row_tall = card_h + 2. * pad_px + border_px + footer_h + row_pt;
    (pad_px, border_px, cover_w, card_h, row_tall)
}

/// Cover dimmed when caught up with an optional thin progress bar along the bottom (badges are stacked by `card()`).
fn card_cover(cover: AnyElement, read: Option<f32>, caught_up: bool, rad: f32, show_bar: bool) -> impl IntoElement {
    div()
        .relative()
        .child(cover)
        .when(caught_up, |d| d.child(div().absolute().inset_0().rounded(u(rad)).bg(theme::scrim(0x44))))
        .when(show_bar, |d| {
            d.when_some(read.or(caught_up.then_some(1.)), |d, f| {
                d.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .child(crate::ui::progress_bar(f, theme::accent())),
                )
            })
        })
}

pub(crate) fn format_scanlator(raw: &str, mode: &str) -> String {
    let s = raw.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("unknown") || mode == "compact" {
        return String::new();
    }
    if mode == "title"
        && let Some(rest) = s.strip_prefix('[')
        && let Some((_, after)) = rest.split_once(']')
    {
        let trimmed = after.trim();
        return if trimmed.is_empty() { s.to_string() } else { trimmed.to_string() };
    }
    s.to_string()
}

type GroupDlState = Option<(Option<(String, String)>, Option<crate::downloads::State>)>;

fn group_dl_state(
    dl_chapters: &[usize],
    s: &Series,
    base: &Source,
    reg: &crate::registry::Registry,
    dl_store: &crate::downloads::Downloads,
) -> GroupDlState {
    let mut queued = false;
    let mut failed: Option<(String, String)> = None;
    for &ci in dl_chapters {
        let ch = &s.chapters[ci];
        let src = reg.source_for_chapter(base, ch);
        let url = ch["url"].as_str().unwrap_or_default();
        if let Some(st) = dl_store.state(&src.id, url) {
            match st {
                crate::downloads::State::Running(d, n) => {
                    return Some((None, Some(crate::downloads::State::Running(*d, *n))));
                }
                crate::downloads::State::Queued => queued = true,
                crate::downloads::State::Failed(_) if failed.is_none() => {
                    failed = Some((src.id.clone(), url.to_string()));
                }
                _ => {}
            }
        }
    }
    if queued {
        Some((None, Some(crate::downloads::State::Queued)))
    } else {
        failed.map(|k| (Some(k), Some(crate::downloads::State::Failed(String::new()))))
    }
}

#[allow(clippy::too_many_arguments)]
fn dl_or_saved_slot(
    dl_id: SharedString,
    retry_id: SharedString,
    saved: bool,
    dl_state: Option<crate::downloads::State>,
    can_dl: bool,
    dl_label: &'static str,
    retry_key: Option<(String, String)>,
    on_dl: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    if saved {
        div()
            .w(u(58.))
            .flex_none()
            .flex()
            .justify_center()
            .child(crate::ui::status_pill("Saved", crate::ui::StatusTone::Ok).w_full().h(u(26.)).justify_center())
            .into_any_element()
    } else if let Some(crate::downloads::State::Running(d, n)) = dl_state {
        let pct = ((d as f32 / n.max(1) as f32) * 100.).round() as usize;
        div()
            .w(u(58.))
            .flex_none()
            .flex()
            .justify_center()
            .child(crate::ui::status_pill(format!("{pct}%"), crate::ui::StatusTone::Accent).w_full().h(u(26.)).justify_center())
            .into_any_element()
    } else if matches!(dl_state, Some(crate::downloads::State::Queued)) {
        div()
            .w(u(58.))
            .flex_none()
            .flex()
            .justify_center()
            .child(crate::ui::status_pill("Queued", crate::ui::StatusTone::Neutral).w_full().h(u(26.)).justify_center())
            .into_any_element()
    } else if matches!(dl_state, Some(crate::downloads::State::Failed(_)))
        && let Some((retry_sid, retry_url)) = retry_key
    {
        crate::ui::action_button_compact(retry_id, "Retry", crate::ui::ButtonTone::Danger)
            .w(u(58.))
            .h(u(26.))
            .flex_none()
            .justify_center()
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                crate::downloads::get(cx).update(cx, |d, cx| d.retry_key(&retry_sid, &retry_url, cx));
            })
            .into_any_element()
    } else if can_dl {
        crate::ui::action_button_compact(dl_id, dl_label, crate::ui::ButtonTone::Secondary)
            .w(u(58.))
            .h(u(26.))
            .flex_none()
            .justify_center()
            .on_click(on_dl)
            .into_any_element()
    } else {
        div().w(u(58.)).h(u(26.)).flex_none().into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::format_scanlator;

    #[test]
    fn format_scanlator_respects_mode_and_hides_unknown() {
        assert_eq!(format_scanlator("", "full"), "");
        assert_eq!(format_scanlator("unknown", "full"), "");
        assert_eq!(format_scanlator("UNKNOWN", "title"), "");
        assert_eq!(format_scanlator("[EN] Asura Scans", "full"), "[EN] Asura Scans");
        assert_eq!(format_scanlator("[EN] Asura Scans", "title"), "Asura Scans");
        assert_eq!(format_scanlator("[EN]", "title"), "[EN]");
        assert_eq!(format_scanlator("[EN] Asura Scans", "compact"), "");
    }
}

