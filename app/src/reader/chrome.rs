//! Reader HUD timers, scrubber, layout/keys panels, chapter list drawer, and spinner helpers.

use super::Reader;
use super::types::*;
use crate::store::now_ms;
use crate::theme;
use gpui::{
    Animation, AnimationExt, AnyElement, AppContext, Context, DispatchPhase, InteractiveElement,
    IntoElement, LineCap, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit,
    ParentElement, PathBuilder, PathStyle, Pixels, Point, ScrollStrategy, SharedString,
    StatefulInteractiveElement, StrokeOptions, Styled, StyledImage, Window, canvas, div, img,
    point, prelude::FluentBuilder, px, relative, rgb, uniform_list,
};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

impl Reader {
    pub(super) fn show_chrome(&mut self, for_: Duration, cx: &mut Context<Self>) {
        self.chrome = true;
        self.chrome_until = Instant::now() + for_;
        self.schedule_hide(cx);
    }


    pub(super) fn start_hud_clock_timer(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(15)).await;
                let keep_going = this.update(cx, |this, cx| {
                    let prefs = this.store.read(cx).prefs();
                    let re_var = crate::design::resolved().families.reader_empty;
                    let show_clock_now = prefs.reader_hud
                        || ((this.chrome || this.menu.is_some())
                            && re_var != crate::design::Variant::Current);
                    if !show_clock_now {
                        return;
                    }
                    let fmt = if prefs.time_format.is_empty() { "24h" } else { prefs.time_format.as_str() };
                    let now_clock = crate::time::format_clock(now_ms(), fmt);
                    if now_clock != this.last_clock {
                        this.last_clock = now_clock;
                        cx.notify();
                    }
                });
                if keep_going.is_err() {
                    break;
                }
            }
        })
        .detach();
    }


    pub(super) fn extend_chrome(&mut self, cx: &mut Context<Self>) {
        if self.chrome {
            self.chrome_until = self.chrome_until.max(Instant::now()) + Duration::from_secs(5);
            self.schedule_hide(cx);
        }
    }

    pub(super) fn toggle_chrome(&mut self, cx: &mut Context<Self>) {
        if let Some(menu) = self.menu {
            self.toggle_menu(menu, cx);
        } else if self.chrome {
            self.chrome = false;
            self.chrome_gen += 1;
            cx.notify();
        } else {
            self.show_chrome(Duration::from_secs(5), cx);
        }
    }

    pub(super) fn schedule_hide(&mut self, cx: &mut Context<Self>) {
        self.chrome_gen += 1;
        let (generation, until) = (self.chrome_gen, self.chrome_until);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(until.saturating_duration_since(Instant::now())).await;
            let _ = this.update(cx, |this, cx| {
                if this.chrome_gen == generation && !this.chrome_hover && !this.scrubbing && this.menu.is_none() {
                    this.chrome = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }


    pub(super) fn bar_h_extra(&self) -> f32 {
        ((self.bar_height.get() / crate::zoom().max(0.5)) - 44.).max(0.)
    }

    pub(super) fn has_horizontal_pill_scrubber(&self, cx: &Context<Self>) -> bool {
        !self.vertical_seekbar(cx)
            && crate::design::resolved().families.reader_empty != crate::design::Variant::B
    }

    pub(super) fn docked_bottom_bar(&self, cx: &Context<Self>) -> bool {
        crate::design::resolved().families.reader_empty == crate::design::Variant::B
            && !self.vertical_seekbar(cx)
    }

    pub(super) fn menu_bottom_offset(&self, cx: &Context<Self>) -> f32 {
        let base = if self.docked_bottom_bar(cx) {
            96.
        } else if self.has_horizontal_pill_scrubber(cx) {
            84.
        } else {
            76.
        };
        base + self.bar_h_extra()
    }

    pub(super) fn vertical_seekbar(&self, cx: &Context<Self>) -> bool {
        let force_h = self.store.read(cx).prefs().reader_force_horizontal_seekbar;
        !force_h
            && (self.mode == Mode::Vertical
                || crate::design::resolved().families.reader_empty == crate::design::Variant::D)
    }

    pub(super) fn scrubber(&self, cx: &mut Context<Self>) -> AnyElement {
        let seg = self.segment(self.page);
        let n = seg.len.max(1);
        let local_page = self.page.saturating_sub(seg.start);
        let r = crate::design::resolved();
        let re_var = r.families.reader_empty;
        let is_var_d = re_var == crate::design::Variant::D;
        let vertical = self.vertical_seekbar(cx);
        let is_v_mode = self.mode == Mode::Vertical;
        let (vw, vh) = (f32::from(self.viewport.width), f32::from(self.viewport.height));
        let length = if vertical {
            let reserve = if is_var_d { 62. + 24. + 84. } else { 72. + 112. };
            (vh - f32::from(crate::u(reserve))).max(f32::from(crate::u(60.)))
        } else {
            (vw - f32::from(crate::u(260.))).min(vw * 0.6).clamp(f32::from(crate::u(80.)), f32::from(crate::u(640.)))
        };
        let step = dot_step(length, n);
        let flip = !vertical && self.rtl && self.mode == Mode::Paged;
        let at_frac = |f: f32| relative(if flip { 1. - f.clamp(0., 1.) } else { f.clamp(0., 1.) });
        let active_frac = if is_v_mode {
            self.vertical_progress()
        } else if n > 1 {
            local_page as f32 / (n - 1) as f32
        } else {
            0.
        };
        let dot_at = |frac: f32, size: f32, color: u32| {
            let d = div().absolute().size(crate::u(size)).rounded(crate::u(crate::design::resolved().radii.pill)).bg(rgb(color));
            let half = crate::u(-size / 2.);
            if vertical { d.top(at_frac(frac)).mt(half).left(relative(0.5)).ml(half) } else { d.left(at_frac(frac)).ml(half).top(relative(0.5)).mt(half) }
        };
        let rail = div().absolute().bg(rgb(theme::line()));
        let rail = if vertical { rail.top_0().bottom_0().left(relative(0.5)).w(px(2.)).ml(px(-1.)) } else { rail.left_0().right_0().top(relative(0.5)).h(px(2.)).mt(px(-1.)) };
        let fill_track = div().absolute().bg(rgb(theme::accent()));
        let fill_track = if vertical {
            fill_track.top_0().h(relative(active_frac)).left(relative(0.5)).w(px(2.)).ml(px(-1.))
        } else if flip {
            fill_track.right_0().w(relative(active_frac)).top(relative(0.5)).h(px(2.)).mt(px(-1.))
        } else {
            fill_track.left_0().w(relative(active_frac)).top(relative(0.5)).h(px(2.)).mt(px(-1.))
        };
        let last_shown = self.last_visible(cx).saturating_sub(seg.start).min(n.saturating_sub(1));
        let dots = (0..n).filter(|i| n > 1 && (i % step == 0 || *i == n - 1)).map(|i| {
            // In Vertical mode `scrub_to` uses `floor(t * n)`, so dot `i` sits at `i / n` (exact top of page `i`).
            let f = if is_v_mode { i as f32 / n as f32 } else { i as f32 / (n - 1) as f32 };
            let done = if is_v_mode { f <= active_frac + 0.001 } else { i <= last_shown };
            dot_at(f, 5., if done { theme::muted() } else { theme::line() })
        });
        let label = self.scrubbing.then(|| {
            let text = if is_v_mode {
                let target_local = ((self.scrub_at * n as f32).floor() as usize).min(n - 1);
                format!("{} / {} • {}%", target_local + 1, n, (self.scrub_at * 100.).round() as usize)
            } else if last_shown > local_page {
                format!("{}–{}", local_page + 1, last_shown + 1)
            } else {
                format!("{}", local_page + 1)
            };
            let label_left = if vertical {
                None
            } else {
                Some(if is_v_mode { active_frac.clamp(0.06, 0.90) } else { (if flip { 1. - active_frac } else { active_frac }).clamp(0.06, 0.90) })
            };
            let show_tip_fs = n > 1 && self.menu.is_none() && self.filmstrip_open && matches!(re_var, crate::design::Variant::C | crate::design::Variant::D);
            let l = div()
                .absolute()
                .font_family(crate::fonts::mono())
                .text_size(crate::u(12.))
                .text_color(rgb(theme::text()))
                .bg(rgb(theme::surface()))
                .border_1()
                .border_color(crate::ui::control_border_color(&crate::design::resolved()))
                .px_1()
                .rounded(crate::u(crate::design::resolved().radii.badge))
                .whitespace_nowrap()
                .shadow_md()
                .child(text);
            if vertical {
                l.right(crate::u(if show_tip_fs { 112. } else { 32. })).top(at_frac(active_frac)).mt(crate::u(-9.))
            } else {
                l.bottom(crate::u(26.)).left(relative(label_left.unwrap_or(0.5))).ml(crate::u(-18.))
            }
        });

        // Listening on the whole window keeps a drag going when the pointer leaves the bar.
        let entity = cx.entity().downgrade();
        let hit = canvas(|_, _, _| (), move |bounds, _, window, _| {
            let e = entity.clone();
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && ev.button == MouseButton::Left && bounds.contains(&ev.position) {
                    crate::note_activity();
                    cx.stop_propagation(); // not a tap on the page underneath
                    let _ = e.update(cx, |r, cx| {
                        r.scrubbing = true;
                        r.scrub_to(ev.position, bounds, window, cx);
                    });
                }
            });
            let e = entity.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    let _ = e.update(cx, |r, cx| {
                        if !r.scrubbing {
                            return;
                        }
                        if ev.pressed_button == Some(MouseButton::Left) {
                            r.scrub_to(ev.position, bounds, window, cx);
                        } else {
                            r.scrubbing = false;
                            r.show_chrome(Duration::from_secs(3), cx);
                        }
                    });
                }
            });
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && ev.button == MouseButton::Left {
                    let _ = entity.update(cx, |r, cx| {
                        if r.scrubbing {
                            r.scrubbing = false;
                            cx.stop_propagation();
                            r.show_chrome(Duration::from_secs(3), cx);
                        }
                    });
                }
            });
        })
        .absolute()
        .size_full();

        let track = div().relative().child(rail).child(fill_track).children(dots).child(dot_at(active_frac, 13., theme::accent())).children(label).child(hit);
        let track = if vertical && is_var_d {
            track.w(crate::u(20.)).flex_1().min_h(crate::u(60.))
        } else if vertical {
            track.w(crate::u(20.)).h_full()
        } else {
            track.h(crate::u(20.)).w(px(length))
        };
        let pad = crate::u(if is_var_d && vertical { 6. } else { 10. });
        let hover_cb = |this: &mut Self, hovered: &bool, _: &mut Window, cx: &mut Context<Self>| {
            this.chrome_hover = *hovered;
            if *hovered {
                this.extend_chrome(cx);
            } else {
                this.auto_scroll_at = Instant::now();
                if this.chrome && !this.scrubbing && this.menu.is_none() {
                    this.chrome_until = Instant::now() + Duration::from_secs(2);
                    this.schedule_hide(cx);
                }
            }
        };
        let scrubber_bounds = self.scrubber_bounds.clone();
        let docked_bar = re_var == crate::design::Variant::B && !vertical;
        let pill_mode = !vertical && matches!(re_var, crate::design::Variant::A | crate::design::Variant::C | crate::design::Variant::D);
        let show_meta = !vertical && re_var != crate::design::Variant::Current;
        let show_strip_toggle = n > 1
            && matches!(re_var, crate::design::Variant::C | crate::design::Variant::D);
        let pill_clock = if show_meta {
            let fmt = self.store.read(cx).prefs().time_format.clone();
            crate::time::format_clock(now_ms(), if fmt.is_empty() { "24h" } else { &fmt })
        } else {
            String::new()
        };
        let filmstrip_bounds = self.filmstrip_bounds.clone();
        let side_rail = matches!(re_var, crate::design::Variant::C | crate::design::Variant::D);
        let show_filmstrip = n > 1
            && self.menu.is_none()
            && self.filmstrip_open
            && matches!(re_var, crate::design::Variant::C | crate::design::Variant::D);
        if !show_filmstrip {
            filmstrip_bounds.set(None);
        }
        let max_strip_w = (self.viewport.width - crate::u(32.)).max(crate::u(120.));
        let max_rail_h = (self.viewport.height - crate::u(140.)).max(crate::u(120.));
        let filmstrip_tile = |li: usize, abs_page: usize, tw: f32, th: f32, cx: &mut Context<Self>| {
            let active = li >= local_page && li <= last_shown;
            let done = li < local_page;
            let thumb = self
                .filmstrip_thumbs
                .get(&self.filmstrip_key(abs_page))
                .and_then(|p| p.first().cloned());
            let has_thumb = thumb.is_some();
            let seg_ch = seg.chapter;
            let tile_tip: SharedString = format!("Page {}", li + 1).into();
            div()
                .id(("filmstrip-tile", li))
                .relative()
                .flex_none()
                .w(crate::u(tw))
                .h(crate::u(th))
                .rounded(crate::u(r.radii.badge))
                .overflow_hidden()
                .cursor_pointer()
                .tooltip(move |_, cx| cx.new(|_| crate::Tip(tile_tip.clone())).into())
                .bg(if active {
                    rgb(theme::wash())
                } else if done {
                    rgb(theme::hover())
                } else {
                    rgb(theme::surface())
                })
                .when_some(thumb, |d, tile| {
                    d.child(img(tile).size_full().object_fit(ObjectFit::Contain))
                })
                .when(r.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                    d.border_1().border_color(if active && r.allows_colored_outer_ring {
                        theme::with_alpha(
                            theme::accent(),
                            (r.max_accent_border_alpha * 255.).round() as u8,
                        )
                    } else {
                        crate::ui::control_border_color(&r)
                    })
                })
                .when(active, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h(px(3.))
                            .bg(rgb(theme::accent())),
                    )
                })
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .px(crate::u(2.))
                        .py(crate::u(1.))
                        .flex()
                        .justify_center()
                        .when(active, |d| d.bg(rgb(theme::accent())))
                        .when(!active && has_thumb, |d| d.bg(theme::with_alpha(0x000000, 0x9E)))
                        .font_family(crate::fonts::mono())
                        .text_size(crate::u(8.5))
                        .text_color(rgb(if active {
                            theme::on(theme::accent())
                        } else if has_thumb {
                            0xFFFFFF
                        } else {
                            theme::faint()
                        }))
                        .child(format!("{}", li + 1)),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    let target_local = if this.effective_double_page() {
                        // Walk `leads_pair` across known sizes so wide spreads never jump back to the wrong page.
                        let mut cur = 0usize;
                        let mut lead = li;
                        while cur <= li && cur < n {
                            let sz_cur = this.page_size(seg.start + cur, cx);
                            let sz_nxt = (cur + 1 < n).then(|| this.page_size(seg.start + cur + 1, cx)).flatten();
                            let pairs = cur + 1 < n && leads_pair(cur, this.shift_pages, sz_cur, sz_nxt);
                            if pairs && (cur == li || cur + 1 == li) {
                                lead = cur;
                                break;
                            }
                            if cur == li {
                                lead = cur;
                                break;
                            }
                            cur += if pairs { 2 } else { 1 };
                        }
                        lead
                    } else {
                        li
                    };
                    if let Some(target) = this.page_index_of(seg_ch, target_local) {
                        this.jump_to_page(target, window, cx);
                    }
                    this.show_chrome(Duration::from_secs(3), cx);
                }))
        };
        let filmstrip = show_filmstrip.then(|| {
            let max_tiles = if side_rail { 12usize } else { 18usize };
            let (start, end) = filmstrip_window(n, local_page, max_tiles);
            let (tw, th) = if side_rail { (34., 48.) } else { (32., 46.) };
            let mut tiles: Vec<AnyElement> = (start..end)
                .map(|li| filmstrip_tile(li, seg.start + li, tw, th, cx).into_any_element())
                .collect();
            if !side_rail && flip {
                tiles.reverse();
            }
            let shell = div()
                .relative()
                .when(!side_rail, |d| d.max_w(max_strip_w))
                .when(side_rail, |d| d.max_h(max_rail_h))
                .rounded(crate::u(r.radii.card))
                .bg(theme::with_alpha(theme::panel_bg(), 0xE6))
                .shadow_lg()
                .map(|d| crate::ui::apply_overlay_rim_stateful(d, &r))
                .child(
                    canvas(
                        move |b, _, _| {
                            filmstrip_bounds.set(Some(b));
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                );
            if side_rail {
                shell.child(
                    div()
                        .relative()
                        .max_h_full()
                        .child(
                            div()
                                .id("scrubber-filmstrip-rail")
                                .track_scroll(&self.filmstrip_scroll)
                                .on_hover(cx.listener(hover_cb))
                                .max_h_full()
                                .overflow_y_scroll()
                                .pl(crate::u(6.))
                                .pr(crate::u(6. + crate::ui::dynamic_scroll_gutter(f32::from(self.filmstrip_scroll.max_offset().y))))
                                .py(crate::u(8.))
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(crate::u(5.))
                                .children(tiles),
                        )
                        .child(crate::scrollbar("reader-filmstrip-bar", self.filmstrip_scroll.clone())),
                )
            } else {
                shell.child(
                    div()
                        .id("scrubber-filmstrip")
                        .on_hover(cx.listener(hover_cb))
                        .max_w_full()
                        .overflow_x_scroll()
                        .flex()
                        .items_center()
                        .gap(crate::u(5.))
                        .px(crate::u(10.))
                        .py(crate::u(6.))
                        .children(tiles),
                )
            }
        });
        let bar_bg = if docked_bar {
            theme::with_alpha(theme::bg(), 0xF5)
        } else if pill_mode || (vertical && is_var_d) {
            theme::with_alpha(theme::panel_bg(), 0xE6)
        } else {
            theme::with_alpha(theme::surface(), 0xD8)
        };
        let strip_icon_btn = |on: bool, r: &crate::design::ResolvedDesign, cx: &mut Context<Self>| {
            div()
                .id("scrubber-strip-toggle")
                .flex_none()
                .size(crate::u(28.))
                .rounded(crate::u(r.radii.btn))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .when(on, |d| d.bg(rgb(theme::accent())))
                .when(!on, |d| d.hover(|s| s.bg(rgb(theme::hover()))))
                .tooltip(|_, cx| cx.new(|_| crate::Tip("Toggle page strip".into())).into())
                .child(
                    gpui::svg()
                        .path("icons/layers.svg")
                        .size(crate::u(15.))
                        .text_color(rgb(if on { theme::on(theme::accent()) } else { theme::body() })),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    if this.menu.is_some() {
                        this.menu = None;
                        this.layout_bounds.set(None);
                        this.filmstrip_open = true;
                    } else {
                        this.filmstrip_open = !this.filmstrip_open;
                    }
                    this.extend_chrome(cx);
                    cx.notify();
                }))
        };
        let bar_inner = div()
            .id("scrubber")
            .relative()
            .child(
                canvas(
                    move |b, _, _| {
                        scrubber_bounds.set(Some(b));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .on_hover(cx.listener(hover_cb))
            .flex()
            .items_center()
            .gap(crate::u(if vertical && is_var_d { 6. } else { 10. }))
            .when(docked_bar, |d| {
                d.w_full()
                    .h(crate::u(36.))
                    .px(crate::u(16.))
                    .justify_center()
                    .border_t_1()
                    .border_color(rgb(theme::line()))
            })
            .when(pill_mode && !docked_bar, |d| {
                let rad = if is_var_d { r.radii.ctrl } else { r.radii.pill };
                d.px(crate::u(14.)).py(crate::u(8.)).rounded(crate::u(rad)).shadow_lg()
            })
            .when(!pill_mode && !docked_bar && !vertical, |d| {
                d.px(crate::u(14.)).py(crate::u(8.)).rounded(crate::u(r.radii.card)).shadow_md()
            })
            .when(vertical && is_var_d, |d| {
                d.w(crate::u(40.))
                    .flex_col()
                    .px(crate::u(6.))
                    .py(crate::u(8.))
                    .rounded(crate::u(r.radii.card))
                    .shadow_lg()
            })
            .when(vertical && !is_var_d, |d| {
                d.p(pad).rounded(crate::u(r.radii.card))
            })
            .bg(bar_bg)
            .when(!docked_bar, |d| crate::ui::apply_overlay_rim_stateful(d, &r))
            .when(!docked_bar && !vertical, |d| d.max_w(max_strip_w))
            .when(!vertical && !docked_bar && !is_var_d, |d| {
                d.child(
                    div()
                        .flex_none()
                        .font_family(crate::fonts::mono())
                        .text_size(crate::u(11.5))
                        .text_color(rgb(theme::muted()))
                        .child(if last_shown > local_page {
                            format!("{}–{}/{n}", local_page + 1, last_shown + 1)
                        } else {
                            format!("{}/{n}", local_page + 1)
                        }),
                )
            })
            .child(track)
            .when(show_meta && !docked_bar, |d| {
                d.when(!is_var_d, |d| {
                    d.child(
                        div()
                            .flex_none()
                            .font_family(crate::fonts::mono())
                            .text_size(crate::u(11.5))
                            .text_color(rgb(theme::accent_text()))
                            .child(format!("{:.0}%", active_frac * 100.)),
                    )
                })
                .when(!pill_clock.is_empty() && !is_var_d, |d| {
                    d.child(
                        div()
                            .flex_none()
                            .font_family(crate::fonts::mono())
                            .text_size(crate::u(11.))
                            .text_color(rgb(theme::faint()))
                            .child(pill_clock),
                    )
                })
            })
            .when(show_strip_toggle && !vertical, |d| {
                if is_var_d {
                    d.child(strip_icon_btn(self.filmstrip_open, &r, cx))
                } else {
                    d.child(
                        crate::ui::filter_chip_compact("scrubber-strip-toggle", "Strip", self.filmstrip_open)
                            .h(crate::u(22.))
                            .px(crate::u(8.))
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.filmstrip_open = !this.filmstrip_open;
                                this.extend_chrome(cx);
                                cx.notify();
                            })),
                    )
                }
            })
            .when(vertical && is_var_d && show_strip_toggle, |d| {
                d.child(strip_icon_btn(self.filmstrip_open && self.menu.is_none(), &r, cx))
            })
            .when(vertical && is_var_d, |d| {
                let keys_on = self.menu == Some(Menu::Keys);
                d.child(
                    div()
                        .id("keys")
                        .flex_none()
                        .size(crate::u(28.))
                        .rounded(crate::u(r.radii.btn))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_size(crate::u(13.))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .when(keys_on, |d| d.bg(rgb(theme::accent())).text_color(rgb(theme::on(theme::accent()))))
                        .when(!keys_on, |d| d.text_color(rgb(theme::body())).hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text()))))
                        .tooltip(|_, cx| cx.new(|_| crate::Tip("Keyboard shortcuts (?)".into())).into())
                        .on_hover(cx.listener(hover_cb))
                        .child("?")
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.toggle_menu(Menu::Keys, cx)
                        })),
                )
            });
        if vertical && is_var_d {
            div()
                .absolute()
                .inset_0()
                .child(bar_inner.absolute().right(crate::u(16.)).top(crate::u(62.)).bottom(crate::u(24.)))
                .when_some(filmstrip, |d, rail| {
                    d.child(
                        div()
                            .absolute()
                            .right(crate::u(68.))
                            .top(crate::u(62.))
                            .bottom(crate::u(24.))
                            .flex()
                            .items_center()
                            .child(rail),
                    )
                })
                .into_any_element()
        } else if vertical {
            div()
                .absolute()
                .inset_0()
                .child(bar_inner.absolute().right(crate::u(16.)).top(crate::u(72.) - pad).bottom(crate::u(112.) - pad))
                .when_some(filmstrip, |d, rail| {
                    d.child(
                        div()
                            .absolute()
                            .right(crate::u(68.))
                            .top(crate::u(72.))
                            .bottom(crate::u(112.))
                            .flex()
                            .items_center()
                            .child(rail),
                    )
                })
                .when(show_strip_toggle && self.menu.is_none(), |d| {
                    d.child(
                        div()
                            .absolute()
                            .right(crate::u(16.))
                            .bottom(crate::u(72.))
                            .child(
                                crate::ui::filter_chip_compact("scrubber-strip-toggle", "Strip", self.filmstrip_open)
                                    .h(crate::u(22.))
                                    .px(crate::u(8.))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.filmstrip_open = !this.filmstrip_open;
                                        this.extend_chrome(cx);
                                        cx.notify();
                                    })),
                            ),
                    )
                })
                .into_any_element()
        } else if docked_bar {
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .child(bar_inner)
                .into_any_element()
        } else if side_rail {
            div()
                .absolute()
                .inset_0()
                .when_some(filmstrip, |d, rail| {
                    d.child(
                        div()
                            .absolute()
                            .right(crate::u(16.))
                            .top(crate::u(24.))
                            .bottom(crate::u(96.))
                            .flex()
                            .items_center()
                            .child(rail),
                    )
                })
                .child(
                    div()
                        .absolute()
                        .bottom(crate::u(84.))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(bar_inner),
                )
                .into_any_element()
        } else {
            div()
                .absolute()
                .bottom(crate::u(84.))
                .left_0()
                .right_0()
                .flex()
                .flex_col()
                .items_center()
                .gap(crate::u(8.))
                .children(filmstrip)
                .child(bar_inner)
                .into_any_element()
        }
    }


    pub(super) fn toggle_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        let closing = self.menu == Some(menu);
        let was_chapters = self.menu == Some(Menu::Chapters);
        self.menu = if closing { None } else { Some(menu) };
        if was_chapters && self.menu != Some(Menu::Chapters) {
            self.chapter_query.clear();
            self.chapter_search.update(cx, |i, cx| i.clear(cx));
        }
        if self.menu != Some(Menu::Layout) {
            self.layout_bounds.set(None);
        }
        match self.menu {
            Some(Menu::Chapters) => {
                if let Some(pos) = self.filtered_chapters().iter().position(|&i| i == self.chapter) {
                    self.chapter_scroll.scroll_to_item(pos, ScrollStrategy::Center);
                }
            }
            Some(_) => {}
            None => self.show_chrome(Duration::from_secs(3), cx),
        }
        cx.notify();
    }

    pub(super) fn layout_panel(&self, show_rail: bool, cx: &mut Context<Self>) -> AnyElement {
        let paged = self.mode == Mode::Paged;
        let prefs = self.store.read(cx).prefs();
        let options = || div().flex().flex_wrap().flex_none().gap(crate::u(2.));
        let reading = options()
            .child(option("ltr", "LTR", paged && !self.rtl).on_click(cx.listener(|this, _, window, cx| this.set_direction(false, window, cx))))
            .child(option("rtl", "RTL", paged && self.rtl).on_click(cx.listener(|this, _, window, cx| this.set_direction(true, window, cx))))
            .child(option("vertical", "Vertical", !paged).on_click(cx.listener(|this, _, window, cx| {
                if this.mode != Mode::Vertical {
                    this.toggle_mode(window, cx)
                }
            })));
        let dbl = self.effective_double_page();
        let auto_layout = self.page_layout == "auto";
        let pages = paged.then(|| {
            options()
                .child(option("single", "Single", !auto_layout && !self.double_page).on_click(cx.listener(|this, _, window, cx| this.set_page_layout("single", window, cx))))
                .child(option("double", "Double", !auto_layout && self.double_page).on_click(cx.listener(|this, _, window, cx| this.set_page_layout("double", window, cx))))
                .child(option("auto", "Auto", auto_layout).on_click(cx.listener(|this, _, window, cx| this.set_page_layout("auto", window, cx))))
        });
        let cm_now = prefs.reader_center_margin;
        let invert_dbl_now = prefs.reader_invert_double;
        let gap_overridden = paged && dbl && cm_now > 0;
        let gaps = (!paged || dbl).then(|| {
            options()
                .when(gap_overridden, |d| d.opacity(0.6))
                .children(PAGE_GAPS.map(|(gap, label)| {
                    option(label, label, !gap_overridden && self.page_gap == gap).on_click(cx.listener(move |this, _, _, cx| this.set_page_gap(gap, cx)))
                }))
        });
        let invert_double_opts = (paged && dbl).then(|| {
            options()
                .child(option("inv-dbl-off", "Off", !invert_dbl_now).on_click(cx.listener(|this, _, _, cx| {
                    this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_invert_double = false));
                    cx.notify();
                })))
                .child(option("inv-dbl-on", "On", invert_dbl_now).on_click(cx.listener(|this, _, _, cx| {
                    this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_invert_double = true));
                    cx.notify();
                })))
        });
        let center_margin_opts = (paged && dbl).then(|| {
            options().children([(0u32, "Auto"), (8, "8"), (16, "16"), (24, "24"), (32, "32")].map(|(v, lbl)| {
                option(SharedString::from(format!("lm-cm-{v}")), lbl, cm_now == v).on_click(cx.listener(move |this, _, _, cx| {
                    this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_center_margin = v));
                    cx.notify();
                }))
            }))
        });
        let shift = (paged && dbl).then(|| {
            let pick = |on: bool| {
                cx.listener(move |this, _: &gpui::ClickEvent, window, cx| {
                    if this.shift_pages != on {
                        this.toggle_shift(window, cx)
                    }
                })
            };
            options()
                .child(option("shift-off", "Off", !self.shift_pages).on_click(pick(false)))
                .child(option("shift-on", "On", self.shift_pages).on_click(pick(true)))
        });
        let scale = paged.then(|| {
            options().children(READER_SCALES.map(|(val, label)| {
                option(SharedString::from(format!("scale-{label}")), label, self.scale_mode == val).on_click(cx.listener(move |this, _, _, cx| this.set_scale_mode(val, cx)))
            }))
        });
        let col_w = (!paged).then(|| {
            options().children(COLUMN_WIDTHS.map(|(val, label)| {
                option(SharedString::from(format!("cw-{label}")), label, self.column_w == val).on_click(cx.listener(move |this, _, window, cx| this.set_column_w(val, window, cx)))
            }))
        });
        let r_bg = crate::design::resolved();
        let bg_opts = div().flex().flex_wrap().w_full().gap(crate::u(4.)).children(READER_BGS.map(|(val, label)| {
            let swatch_hex = match val {
                "black" => 0x000000u32,
                "dark" => 0x1F1F22u32,
                "white" => 0xFFFFFFu32,
                "paper" => 0xF4ECD8u32,
                "auto" => self.auto_bg.unwrap_or_else(theme::accent),
                _ => theme::bg(),
            };
            choice(SharedString::from(format!("rbg-{label}")), self.bg_mode == val)
                .h(crate::u(28.))
                .px(crate::u(8.))
                .gap(crate::u(5.))
                .child(
                    div()
                        .flex_none()
                        .size(crate::u(9.))
                        .when(r_bg.radius_scale > 0.0, |d| d.rounded_full())
                        .bg(rgb(swatch_hex))
                        .border_1()
                        .border_color(theme::with_alpha(theme::text(), 0x44)),
                )
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.set_bg_mode(val, cx)))
        }));
        let bright_now = if prefs.reader_brightness == 0 { 100 } else { prefs.reader_brightness.clamp(45, 100) };
        let store_br = self.store.clone();
        let brightness = div()
            .flex()
            .items_center()
            .gap(crate::u(8.))
            .child(crate::ui::range_slider(
                "reader-menu-bright-slider",
                bright_now as f32,
                45.,
                100.,
                5.,
                156.,
                move |next, _, cx| {
                    let pct = next.round().clamp(45., 100.) as u32;
                    let stored = if pct >= 100 { 0 } else { pct };
                    store_br.update(cx, |s, cx| {
                        if s.prefs().reader_brightness != stored {
                            s.edit_prefs(cx, |p| p.reader_brightness = stored);
                        }
                    });
                },
            ))
            .child(
                div()
                    .w(crate::u(38.))
                    .font_family(crate::fonts::mono())
                    .text_size(crate::u(11.5))
                    .text_color(rgb(theme::body()))
                    .child(format!("{bright_now}%")),
            );
        let tint_now = prefs.reader_tint.clone();
        let tints = options().children(READER_TINTS.map(|(val, label)| {
            option(SharedString::from(format!("rt-{label}")), label, tint_now == val).on_click(cx.listener(move |this, _, window, cx| this.set_tint(val, window, cx)))
        }));
        let hud_on = prefs.reader_hud;
        let hud_opts = options()
            .child(option("hud-off", "Off", !hud_on).on_click(cx.listener(|this, _, _, cx| {
                this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_hud = false));
                cx.notify();
            })))
            .child(option("hud-on", "On", hud_on).on_click(cx.listener(|this, _, _, cx| {
                this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_hud = true));
                cx.notify();
            })));
        let speed_now = prefs.auto_scroll_speed;
        let scroll_speed = (!paged).then(|| {
            options().children(AUTO_SCROLL_SPEEDS.map(|(val, label)| {
                option(SharedString::from(format!("as-{label}")), label, speed_now == val).on_click(cx.listener(move |this, _, _, cx| {
                    this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.auto_scroll_speed = val));
                    cx.notify();
                }))
            }))
        });
        let per_series_opts = options()
            .child(option("ps-off", "Global", !self.per_series).on_click(cx.listener(|this, _, window, cx| {
                if this.per_series {
                    this.toggle_per_series(window, cx);
                }
            })))
            .child(option("ps-on", "This series", self.per_series).on_click(cx.listener(|this, _, window, cx| {
                if !this.per_series {
                    this.toggle_per_series(window, cx);
                }
            })));
        let r_opt = crate::design::resolved();
        let row = move |label: &'static str, key: &'static str, options: gpui::Div| {
            let badge = (!key.is_empty()).then(|| crate::ui::kbd(key));
            div()
                .min_h(crate::u(32.))
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(crate::u(10.))
                .child(div().flex().items_center().gap(crate::u(6.)).child(label).children(badge))
                .child(options)
        };
        let tab = self.layout_tab;
        let tabs = div()
            .flex()
            .gap(crate::u(4.))
            .p(crate::u(3.))
            .rounded(crate::u(r_opt.radii.ctrl))
            .bg(theme::with_alpha(theme::bg(), 0x80))
            .children(["Layout", "Color", "Controls"].into_iter().enumerate().map(|(ti, lbl)| {
                let on = tab == ti;
                div()
                    .id(SharedString::from(format!("ltab-{lbl}")))
                    .flex_1()
                    .py(crate::u(5.))
                    .rounded(crate::u((r_opt.radii.ctrl - 2.).max(0.)))
                    .flex()
                    .justify_center()
                    .text_size(crate::u(12.))
                    .font_weight(if on { gpui::FontWeight::SEMIBOLD } else { gpui::FontWeight::MEDIUM })
                    .cursor_pointer()
                    .when(on, |d| d.bg(rgb(theme::surface())).text_color(rgb(theme::text())))
                    .when(!on, |d| d.text_color(rgb(theme::muted())).hover(|s| s.text_color(rgb(theme::text()))))
                    .child(lbl)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.layout_tab = ti;
                        this.layout_scroll.set_offset(point(px(0.), px(0.)));
                        cx.notify();
                    }))
            }));
        let crop_opts = options()
            .child(option("crop-off", "Off", !self.crop_borders).on_click(cx.listener(|this, _, window, cx| this.set_crop_borders(false, window, cx))))
            .child(option("crop-on", "On", self.crop_borders).on_click(cx.listener(|this, _, window, cx| this.set_crop_borders(true, window, cx))));
        let split_opts = (!paged || !dbl).then(|| {
            options()
                .child(option("sw-off", "Off", !self.split_wide).on_click(cx.listener(|this, _, window, cx| this.set_split_wide(false, window, cx))))
                .child(option("sw-on", "On", self.split_wide).on_click(cx.listener(|this, _, window, cx| this.set_split_wide(true, window, cx))))
        });
        let rotate_opts = (!self.split_wide && (!paged || !dbl)).then(|| {
            options()
                .child(option("rw-off", "Off", !self.rotate_wide).on_click(cx.listener(|this, _, window, cx| this.set_rotate_wide(false, window, cx))))
                .child(option("rw-on", "On", self.rotate_wide).on_click(cx.listener(|this, _, window, cx| this.set_rotate_wide(true, window, cx))))
        });
        let pad_opts = (!paged).then(|| {
            options().children([(0u32, "0%"), (5, "5%"), (10, "10%"), (15, "15%"), (20, "20%")].map(|(p, lbl)| {
                option(SharedString::from(format!("sp-{p}")), lbl, self.side_padding == p).on_click(cx.listener(move |this, _, window, cx| this.set_side_padding(p, window, cx)))
            }))
        });
        let warm_opts = (tint_now == "warm").then(|| {
            let eff = if self.warm_strength == 0 { 28 } else { self.warm_strength.clamp(10, 60) };
            let ent = cx.entity().downgrade();
            div()
                .flex()
                .items_center()
                .gap(crate::u(8.))
                .child(crate::ui::range_slider(
                    "reader-menu-warm-slider",
                    eff as f32,
                    10.,
                    60.,
                    2.,
                    156.,
                    move |next, _, cx| {
                        let v = next.round().clamp(10., 60.) as u32;
                        let _ = ent.update(cx, |this, cx| {
                            if this.warm_strength != v {
                                this.set_warm_strength(v, cx);
                            }
                        });
                    },
                ))
                .child(
                    div()
                        .w(crate::u(38.))
                        .font_family(crate::fonts::mono())
                        .text_size(crate::u(11.5))
                        .text_color(rgb(theme::body()))
                        .child(format!("{eff}%")),
                )
        });
        let zones_now = prefs.reader_tap_zones.clone();
        let v_zones_now = prefs.reader_vertical_tap_zones.clone();
        let tap_invert = prefs.reader_tap_invert;
        let tap_smaller = prefs.reader_tap_smaller;
        let always_trans = prefs.reader_always_transition;
        let force_h_seek = prefs.reader_force_horizontal_seekbar;
        let zone_opts = options().children(TAP_ZONES.map(|(val, lbl)| {
            option(SharedString::from(format!("tz-{lbl}")), lbl, zones_now == val).on_click(cx.listener(move |this, _, _, cx| {
                this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_tap_zones = val.to_string()));
                cx.notify();
            }))
        }));
        let v_zone_opts = options().children([("", "Off"), ("standard", "Standard"), ("kindle", "Kindle")].map(|(val, lbl)| {
            option(SharedString::from(format!("vtz-{lbl}")), lbl, v_zones_now == val).on_click(cx.listener(move |this, _, _, cx| {
                this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_vertical_tap_zones = val.to_string()));
                cx.notify();
            }))
        }));
        let tap_mod_opts = options()
            .child(option("tz-inv", "Invert", tap_invert).on_click(cx.listener(|this, _, _, cx| {
                this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_tap_invert = !p.reader_tap_invert));
                cx.notify();
            })))
            .child(option("tz-sml", "Smaller", tap_smaller).on_click(cx.listener(|this, _, _, cx| {
                this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_tap_smaller = !p.reader_tap_smaller));
                cx.notify();
            })));
        let trans_opts = options()
            .child(option("tr-off", "Off", !always_trans).on_click(cx.listener(|this, _, _, cx| {
                this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_always_transition = false));
                cx.notify();
            })))
            .child(option("tr-on", "On", always_trans).on_click(cx.listener(|this, _, _, cx| {
                this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_always_transition = true));
                cx.notify();
            })));
        let seek_opts = options()
            .child(option("hs-off", "Auto", !force_h_seek).on_click(cx.listener(|this, _, _, cx| {
                this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_force_horizontal_seekbar = false));
                cx.notify();
            })))
            .child(option("hs-on", "Horizontal", force_h_seek).on_click(cx.listener(|this, _, _, cx| {
                this.store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.reader_force_horizontal_seekbar = true));
                cx.notify();
            })));
        let zone_preview = {
            let active_rects = tap_zone_rects(
                self.mode,
                if paged { &zones_now } else { &v_zones_now },
                tap_invert,
                tap_smaller,
                self.rtl,
            );
            div()
                .relative()
                .w_full()
                .h(crate::u(42.))
                .rounded(crate::u(r_opt.radii.badge))
                .overflow_hidden()
                .when(r_opt.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                    d.border_1().border_color(crate::ui::control_border_color(&r_opt))
                })
                .children(active_rects.into_iter().map(|z| {
                    let (lbl, col) = match z.action {
                        TapAction::Prev => ("Prev", theme::info()),
                        TapAction::Menu => ("Menu", theme::warning()),
                        TapAction::Next => ("Next", theme::success()),
                    };
                    div()
                        .absolute()
                        .left(relative(z.x))
                        .top(relative(z.y))
                        .w(relative(z.w))
                        .h(relative(z.h))
                        .border_1()
                        .border_color(theme::with_alpha(col, 0x88))
                        .bg(theme::with_alpha(col, 0x26))
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(crate::fonts::mono())
                        .text_size(crate::u(9.5))
                        .text_color(rgb(theme::text()))
                        .child(lbl)
                }))
        };
        let per_series_on = self.per_series;
        let content: Vec<AnyElement> = match tab {
            1 => vec![
                div()
                    .flex()
                    .flex_col()
                    .gap(crate::u(6.))
                    .child("Background")
                    .child(bg_opts)
                    .into_any_element(),
                row(if per_series_on { "Brightness (Global)" } else { "Brightness" }, "", brightness).into_any_element(),
                row(if per_series_on { "Color filter (Global)" } else { "Color filter" }, "", tints).into_any_element(),
            ]
            .into_iter()
            .chain(warm_opts.map(|o| row(if per_series_on { "Warm strength (This series)" } else { "Warm strength" }, "", o).into_any_element()))
            .collect(),
            2 => {
                let mut rows = vec![
                    row(
                        if paged {
                            if per_series_on { "Tap zones (Global)" } else { "Tap zones" }
                        } else if per_series_on {
                            "Vertical tap zones (Global)"
                        } else {
                            "Vertical tap zones"
                        },
                        "",
                        if paged { zone_opts } else { v_zone_opts },
                    ).into_any_element(),
                    row(if per_series_on { "Zone options (Global)" } else { "Zone options" }, "", tap_mod_opts).into_any_element(),
                    zone_preview.into_any_element(),
                    row(if per_series_on { "Chapter transition (Global)" } else { "Chapter transition" }, "", trans_opts).into_any_element(),
                    row(if per_series_on { "Seekbar (Global)" } else { "Seekbar" }, "", seek_opts).into_any_element(),
                    row(if per_series_on { "Page indicator HUD (Global)" } else { "Page indicator HUD" }, "H", hud_opts).into_any_element(),
                ];
                if let Some(o) = scroll_speed {
                    rows.push(row(if per_series_on { "Auto-scroll speed (Global)" } else { "Auto-scroll speed" }, "A", o).into_any_element());
                }
                rows
            }
            _ => {
                let mut rows = vec![row("Save to", "", per_series_opts).into_any_element(), row("Reading mode", "V", reading).into_any_element()];
                if let Some(o) = pages {
                    rows.push(row("Page layout", "D", o).into_any_element());
                    let pm_on = self.panel_mode;
                    let can_pm = self.can_panel_mode(cx);
                    let pm_opts = options()
                        .when(!can_pm && !pm_on, |d| d.opacity(0.45))
                        .child(option("pm-off", "Off", !pm_on).on_click(cx.listener(|this, _, _, cx| {
                            if this.panel_mode { this.toggle_panel_mode(cx); }
                        })))
                        .child(option("pm-on", "On", pm_on).on_click(cx.listener(|this, _, _, cx| {
                            if !this.panel_mode { this.toggle_panel_mode(cx); }
                        })));
                    rows.push(
                        row("Guided panels", "P", pm_opts)
                            .id("lm-panel-hint")
                            .when(!can_pm && !pm_on, |d| {
                                d.tooltip(|_, cx| {
                                    cx.new(|_| crate::Tip("Guided panels require a single uncropped, unsplit, unrotated page.".into())).into()
                                })
                            })
                            .into_any_element(),
                    );
                }
                if let Some(o) = scale {
                    rows.push(row("Image scaling", "", o).into_any_element());
                }
                if let Some(o) = col_w {
                    rows.push(row("Webtoon width", "", o).into_any_element());
                }
                if let Some(o) = pad_opts {
                    rows.push(row("Webtoon side padding", "", o).into_any_element());
                }
                if let Some(o) = gaps {
                    rows.push(row(if gap_overridden { "Page spacing (margin active)" } else { "Page spacing" }, "G", o).into_any_element());
                }
                if let Some(o) = center_margin_opts {
                    rows.push(row(if per_series_on { "Center margin (Global)" } else { "Center margin" }, "", o).into_any_element());
                }
                if let Some(o) = invert_double_opts {
                    rows.push(row(if per_series_on { "Invert double (Global)" } else { "Invert double" }, "", o).into_any_element());
                }
                if let Some(o) = shift {
                    rows.push(row("Page offset", "O", o).into_any_element());
                }
                if let Some(o) = split_opts {
                    rows.push(row("Split wide", "", o).into_any_element());
                }
                if let Some(o) = rotate_opts {
                    rows.push(row("Rotate wide", "", o).into_any_element());
                }
                rows.push(row("Crop borders", "", crop_opts).into_any_element());
                rows
            }
        };
        let layout_bounds = self.layout_bounds.clone();
        let r_lay = crate::design::resolved();
        let re_var = r_lay.families.reader_empty;
        let is_var_d_rail = re_var == crate::design::Variant::D && show_rail;
        let layout_overflowing = f32::from(self.layout_scroll.max_offset().y) > 0.5;
        let panel = panel("layout-menu")
            .bg(theme::with_alpha(theme::surface(), 0xEE))
            .w(crate::u(426.))
            .max_w((self.viewport.width - crate::u(if show_rail { 88. } else { 44. })).max(crate::u(220.)))
            .max_h(self.viewport.height * 0.65)
            .overflow_y_scroll()
            .track_scroll(&self.layout_scroll)
            .px(crate::u(14.))
            .pr(crate::u(14. + if layout_overflowing { 12. } else { crate::ui::dynamic_scroll_gutter(0.) }))
            .py(crate::u(12.))
            .flex()
            .flex_col()
            .gap(crate::u(8.))
            .text_size(crate::u(13.))
            .child(tabs)
            .child(div().h(px(1.)).bg(rgb(theme::rule())))
            .children(content);
        // Track `layout_bounds` on the outer non-scrolling container so scrolling content never shrinks hit testing.
        let layout_bottom = self.menu_bottom_offset(cx);
        div()
            .absolute()
            .right(crate::u(if is_var_d_rail { 68. } else if show_rail { 72. } else if re_var == crate::design::Variant::D { 16. } else { 28. }))
            .bottom(crate::u(layout_bottom))
            .child(
                div()
                    .relative()
                    .child(panel)
                    .child(crate::scrollbar("reader-layout-bar", self.layout_scroll.clone()))
                    .child(
                        canvas(
                            move |b, _, _| {
                                layout_bounds.set(Some(b));
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn keys_panel(&self, show_rail: bool, cx: &Context<Self>) -> AnyElement {
        let paged = self.mode == Mode::Paged;
        let dbl = paged && self.effective_double_page();
        let mut rows: Vec<(&str, &str)> = match self.mode {
            Mode::Paged => {
                let mut v = vec![
                    ("Turn the page", "Left / Right"),
                    ("Next / Prev page", "J / K"),
                    ("Single page step", "Shift+Left / Right"),
                    ("Page layout", "D"),
                ];
                if dbl {
                    v.push(("Page offset", "O"));
                    v.push(("Page spacing", "G"));
                }
                if self.can_panel_mode(cx) {
                    v.push(("Guided panels", "P"));
                }
                v
            }
            Mode::Vertical => vec![
                ("Scroll", "Up / Down • W S • J K"),
                ("Auto-scroll", "A"),
                ("Page spacing", "G"),
                ("Change chapter", "Left / Right"),
            ],
        };
        rows.extend([
            ("Toggle vertical / paged", "V"),
            ("First / last page", "Home / End"),
            ("Layout / Keys", "L / ?"),
            ("OCR / Dictionary", "T"),
            ("Bookmark chapter", "M"),
            ("Page indicator HUD", "H"),
            ("Zoom", "+ / −"),
            ("Reset zoom", "0"),
            ("Full screen", "F / F11"),
            ("Open in browser", "B"),
            ("Close", "Esc"),
        ]);
        let re_var = crate::design::resolved().families.reader_empty;
        let is_var_d_rail = re_var == crate::design::Variant::D && show_rail;
        let side_by_side_keys = is_var_d_rail && f32::from(self.viewport.width) >= f32::from(crate::u(1220.));
        let keys_bottom = if side_by_side_keys {
            24.
        } else {
            self.menu_bottom_offset(cx)
        };
        let keys_right = if is_var_d_rail { 68. } else if show_rail { 72. } else if re_var == crate::design::Variant::D { 16. } else { 28. };
        let keys_menu = panel("keys-menu")
            .w(crate::u(312.))
            .max_w((self.viewport.width - crate::u(if show_rail { 88. } else { 40. })).max(crate::u(200.)))
            .max_h(self.viewport.height * 0.65)
            .overflow_y_scroll()
            .track_scroll(&self.keys_scroll)
            .px(crate::u(16.))
            .pr(crate::u(16. + crate::ui::dynamic_scroll_gutter(f32::from(self.keys_scroll.max_offset().y))))
            .py(crate::u(14.))
            .flex()
            .flex_col()
            .gap(crate::u(8.))
            .text_size(crate::u(13.))
            .text_color(rgb(theme::body()))
            .children(rows.into_iter().map(|(label, key)| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(crate::u(10.))
                    .child(label)
                    .child(crate::ui::kbd(key))
            }));
        div()
            .absolute()
            .right(crate::u(keys_right))
            .bottom(crate::u(keys_bottom))
            .child(
                div()
                    .relative()
                    .child(keys_menu)
                    .child(crate::scrollbar("reader-keys-bar", self.keys_scroll.clone())),
            )
            .into_any_element()
    }

    pub(super) fn chapter_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.chapter;
        let filtered = self.filtered_chapters();
        let (ch_keys, read_keys, bookmarks): (Arc<Vec<String>>, HashSet<String>, std::collections::BTreeSet<String>) = self
            .store
            .read(cx)
            .get(&self.source.id, self.manga["url"].as_str().unwrap_or_default())
            .map(|s| {
                let flags = s.read_flags(&self.chapters);
                let keys = s.chapter_keys_in(&self.chapters);
                let read = keys
                    .iter()
                    .zip(flags)
                    .filter(|(_, r)| *r)
                    .map(|(k, _)| k.clone())
                    .collect();
                (Arc::new(keys), read, s.bookmarks.clone())
            })
            .unwrap_or_else(|| {
                let colliding = crate::store::colliding_chapter_urls(&self.source.id, &self.chapters);
                let keys = self
                    .chapters
                    .iter()
                    .map(|ch| crate::store::chapter_state_key_with(&self.source.id, ch, colliding.as_ref()).into_owned())
                    .collect();
                (Arc::new(keys), HashSet::new(), Default::default())
            });
        let filtered_arc = Arc::new(filtered);
        let len = filtered_arc.len();
        let list = uniform_list(
            "reader-chapters",
            len,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|pos| {
                        let i = filtered_arc[pos];
                        let ch = &this.chapters[i];
                        let name = ch["name"].as_str().unwrap_or("Chapter").to_string();
                        let ch_key = ch_keys.get(i).map(String::as_str).unwrap_or_default();
                        let on = i == current;
                        let is_read = read_keys.contains(ch_key);
                        let is_bm = bookmarks.contains(ch_key);
                        let is_dl = crate::downloads::contains_chapter(&this.downloaded, this.dl_budget, ch);
                        let can_dl = this.source.installed && this.source.id != crate::local::SOURCE_ID && !is_dl;
                        let is_dup = this.duplicates.get(i).copied().unwrap_or(false);
                        div()
                            .id(("reader-ch", i))
                            .w_full()
                            .h(crate::u(36.))
                            .px(crate::u(12.))
                            .flex()
                            .items_center()
                            .gap(crate::u(8.))
                            .rounded(crate::u(crate::design::resolved().radii.btn))
                            .cursor_pointer()
                            .text_size(crate::u(13.))
                            .when(on, |d| d.bg(rgb(theme::hover())).text_color(rgb(theme::text())).font_weight(gpui::FontWeight::SEMIBOLD))
                            .when(!on, |d| d.text_color(rgb(if is_read { theme::faint() } else { theme::body() })).hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text()))))
                            .when(is_bm, |d| d.child(gpui::svg().path("icons/bookmark.svg").flex_none().size(crate::u(11.)).text_color(rgb(theme::accent()))))
                            .child(div().flex_1().min_w_0().truncate().child(name))
                            .when(is_dup, |d| {
                                d.child(crate::ui::status_pill("Dup", crate::ui::StatusTone::Warn))
                            })
                            .when(is_dl, |d| d.child(gpui::svg().path("icons/downloaded.svg").flex_none().size(crate::u(12.)).text_color(rgb(theme::faint()))))
                            .when(can_dl, |d| {
                                let dl_state = {
                                    let ch = &this.chapters[i];
                                    let ch_src = this.source.for_chapter(ch);
                                    let ch_url = ch["url"].as_str().unwrap_or_default();
                                    crate::downloads::get(cx).read(cx).state(&ch_src.id, ch_url).cloned()
                                };
                                d.child(match dl_state {
                                    Some(crate::downloads::State::Running(dn, tot)) => {
                                        let pct = ((dn as f32 / tot.max(1) as f32) * 100.).round() as usize;
                                        div()
                                            .flex_none()
                                            .px(crate::u(5.))
                                            .text_size(crate::u(10.5))
                                            .font_family(crate::fonts::mono())
                                            .text_color(rgb(theme::accent_text()))
                                            .child(format!("{pct}%"))
                                            .into_any_element()
                                    }
                                    Some(crate::downloads::State::Queued) => div()
                                        .flex_none()
                                        .px(crate::u(5.))
                                        .text_size(crate::u(10.5))
                                        .font_family(crate::fonts::mono())
                                        .text_color(rgb(theme::muted()))
                                        .child("Queued")
                                        .into_any_element(),
                                    Some(crate::downloads::State::Failed(_)) => div()
                                        .id(("reader-ch-dl-retry", i))
                                        .flex_none()
                                        .px(crate::u(5.))
                                        .cursor_pointer()
                                        .text_size(crate::u(10.5))
                                        .font_family(crate::fonts::mono())
                                        .text_color(rgb(theme::danger_text()))
                                        .child("Retry")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            let ch = &this.chapters[i];
                                            let ch_src = this.source.for_chapter(ch);
                                            let ch_url = ch["url"].as_str().unwrap_or_default().to_string();
                                            crate::downloads::get(cx).update(cx, |d, cx| d.retry_key(&ch_src.id, &ch_url, cx));
                                            cx.notify();
                                        }))
                                        .into_any_element(),
                                    None => div()
                                        .id(("reader-ch-dl", i))
                                        .flex_none()
                                        .size(crate::u(24.))
                                        .rounded(crate::u(crate::design::resolved().radii.pill))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .hover(|s| s.bg(rgb(theme::surface())))
                                        .child(gpui::svg().path("icons/downloaded.svg").size(crate::u(12.)).text_color(rgb(theme::muted())))
                                        .tooltip(|_, cx| cx.new(|_| crate::Tip("Download chapter".into())).into())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            let chapter = this.chapters[i].clone();
                                            let job = crate::downloads::Job {
                                                source: this.source.for_chapter(&chapter),
                                                title: this.manga["title"].as_str().unwrap_or_default().into(),
                                                manga: this.manga.clone(),
                                                chapter,
                                            };
                                            crate::downloads::get(cx).update(cx, |d, cx| d.enqueue(vec![job], cx));
                                            cx.notify();
                                        }))
                                        .into_any_element(),
                                })
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.menu = None;
                                let ch = &this.chapters[i];
                                let preserve = this.store.read(cx).prefs().preserve_position_on_read;
                                let page = this
                                    .store
                                    .read(cx)
                                    .get(&this.source.id, this.manga["url"].as_str().unwrap_or_default())
                                    .map_or(0, |s| {
                                        let key = s.chapter_key_for_list(&this.chapters, ch);
                                        s.resume_page_with(key.as_ref(), preserve)
                                    });
                                this.open_chapter(i, page, cx);
                                this.show_chrome(Duration::from_secs(3), cx);
                                window.focus(&this.focus, cx);
                            }))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.chapter_scroll)
        .size_full();
        let panel = panel("chapter-menu")
            .w(crate::u(420.))
            .max_w((self.viewport.width - crate::u(32.)).max(crate::u(240.)))
            .h(crate::u(420.).min(self.viewport.height * 0.65))
            .p(crate::u(8.))
            .flex()
            .flex_col()
            .gap(crate::u(6.))
            .child(self.chapter_search.clone())
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .when(len == 0, |d| d.child(div().p(crate::u(16.)).text_size(crate::u(13.)).text_color(rgb(theme::muted())).child("No chapters match.")))
                    .when(len > 0, |d| d.child(list.pr(crate::u(crate::ui::dynamic_scroll_gutter(f32::from(self.chapter_scroll.0.borrow().base_handle.max_offset().y))))).child(crate::scrollbar("reader-chapters", self.chapter_scroll.clone()))),
            );
        above_bar(panel, self.menu_bottom_offset(cx))
    }


}

/// One choice in the layout panel.
pub(super) fn option(id: impl Into<gpui::ElementId>, label: &'static str, on: bool) -> gpui::Stateful<gpui::Div> {
    choice(id, on).h(crate::u(30.)).px(crate::u(10.)).child(label)
}

pub(super) fn choice(id: impl Into<gpui::ElementId>, on: bool) -> gpui::Stateful<gpui::Div> {
    let r = crate::design::resolved();
    let rad = if r.families.reader_empty == crate::design::Variant::D {
        r.radii.btn
    } else {
        r.radii.pill
    };
    div()
        .id(id)
        .rounded(crate::u(rad))
        .flex()
        .items_center()
        .text_size(crate::u(12.5))
        .whitespace_nowrap()
        .cursor_pointer()
        .when(on, |d| {
            d.bg(rgb(theme::accent()))
                .text_color(rgb(theme::on(theme::accent())))
                .font_weight(gpui::FontWeight::SEMIBOLD)
        })
        .when(!on, |d| d.text_color(rgb(theme::body())).hover(|s| s.bg(rgb(theme::hover()))))
}

pub(super) fn panel(id: &'static str) -> gpui::Stateful<gpui::Div> {
    let r = crate::design::resolved();
    crate::ui::apply_overlay_rim_stateful(
        div()
            .id(id)
            .occlude()
            .rounded(crate::u(r.radii.card))
            .bg(rgb(theme::surface())),
        &r,
    )
}

pub(super) fn above_bar(panel: gpui::Stateful<gpui::Div>, bottom_px: f32) -> AnyElement {
    div().absolute().bottom(crate::u(bottom_px)).left_0().right_0().flex().justify_center().child(panel).into_any_element()
}

pub(super) fn spinner(ix: usize, slot: Option<Arc<AtomicU8>>) -> AnyElement {
    spinner_at(ix, ix, slot)
}

/// A ring that spins, then fills as the page arrives, with its local page number below and a unique animation ID.
pub(super) fn spinner_at(anim_id: usize, display_ix: usize, slot: Option<Arc<AtomicU8>>) -> AnyElement {
    let ring = div()
        .flex_none()
        .size(crate::u(40.))
        .with_animation(("page-spinner", anim_id), Animation::new(Duration::from_millis(900)).repeat(), move |d, t| {
            let pct = slot.as_ref().map_or(NO_PROGRESS, |s| s.load(Ordering::Relaxed));
            d.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let width = f32::from(crate::u(3.));
                        let r = f32::from(bounds.size.width) / 2. - width / 2.;
                        let top = -std::f32::consts::FRAC_PI_2;
                        arc(window, bounds.center(), r, width, top, std::f32::consts::TAU, theme::line());
                        let (from, sweep) = match pct {
                            NO_PROGRESS => (top + std::f32::consts::TAU * t, std::f32::consts::FRAC_PI_2),
                            p => (top, std::f32::consts::TAU * f32::from(p.max(3)) / 100.),
                        };
                        arc(window, bounds.center(), r, width, from, sweep, theme::muted());
                    },
                )
                .size_full(),
            )
        });
    div().flex().flex_col().items_center().gap(crate::u(12.)).child(ring).child(format!("Page {}", display_ix + 1)).into_any_element()
}

/// Strokes `sweep` radians of a circle from angle `from`, clockwise.
pub(super) fn arc(window: &mut Window, center: Point<Pixels>, r: f32, width: f32, from: f32, sweep: f32, color: u32) {
    let at = |a: f32| point(center.x + px(r * a.cos()), center.y + px(r * a.sin()));
    let mut path = PathBuilder::stroke(px(width)).with_style(PathStyle::Stroke(StrokeOptions { line_width: width, line_cap: LineCap::Round, ..Default::default() }));
    path.move_to(at(from));
    // One arc command can't draw a full circle, so go in quarters.
    let steps = (sweep / std::f32::consts::FRAC_PI_2).ceil().max(1.) as usize;
    for k in 1..=steps {
        path.arc_to(point(px(r), px(r)), px(0.), false, true, at(from + sweep * k as f32 / steps as f32));
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, rgb(color));
    }
}

pub(super) fn filmstrip_window(total: usize, current: usize, max_tiles: usize) -> (usize, usize) {
    let start = if total <= max_tiles {
        0
    } else {
        current.saturating_sub(max_tiles / 2).min(total - max_tiles)
    };
    (start, (start + max_tiles).min(total))
}

#[cfg(test)]
mod tests {
    use super::filmstrip_window;

    #[test]
    fn filmstrip_window_centers_and_clamps_to_chapter_bounds() {
        assert_eq!(filmstrip_window(10, 5, 18), (0, 10));
        assert_eq!(filmstrip_window(40, 0, 18), (0, 18));
        assert_eq!(filmstrip_window(40, 20, 18), (11, 29));
        assert_eq!(filmstrip_window(40, 39, 18), (22, 40));
        assert_eq!(filmstrip_window(0, 0, 18), (0, 0));
    }
}

