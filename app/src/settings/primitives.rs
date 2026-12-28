//! Shared Settings UI primitives (cards, rows, choice groups, toggles, and highlight pulses).

use crate::store::Store;
use crate::ui;
use crate::{fonts, theme, u};
use gpui::{
    Animation, AnimationExt, AnyElement, AppContext, Entity, FontWeight, InteractiveElement,
    IntoElement, ParentElement, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement, Styled, canvas, div, point, px, prelude::FluentBuilder, rgb,
};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

pub(super) fn insecure_http_url(raw: &str) -> bool {
    crate::net::is_insecure_remote_http(raw)
}

/// Wraps a settings row with a schema anchor, deferred exact-depth scroll probe,
/// and a WCAG-safe animated accent rail + outline pulse when jumped to from search.
pub(super) fn tracked_row(
    anchor: &'static str,
    highlight: Option<(&'static str, u64)>,
    pending_scroll: Rc<Cell<Option<(&'static str, u8)>>>,
    scroll: ScrollHandle,
    inner: gpui::Div,
) -> gpui::Div {
    let pulse_seq = highlight.and_then(|(id, seq)| (id == anchor).then_some(seq));
    let is_pending = pending_scroll.get().is_some_and(|(id, _)| id == anchor);
    let outline_r = crate::design::resolved().radii.ctrl;
    let scroll_probe = is_pending.then(|| {
        let pending_for_probe = pending_scroll.clone();
        canvas(
            |_, _, _| (),
            move |row_bounds, _, window, _cx| {
                let Some((id, tries)) = pending_for_probe.get() else { return };
                if id != anchor {
                    return;
                }
                let vp = scroll.bounds();
                if f32::from(vp.size.height) <= 1.0 {
                    if tries < 4 {
                        pending_for_probe.set(Some((id, tries + 1)));
                        window.refresh();
                    } else {
                        pending_for_probe.set(None);
                    }
                    return;
                }
                let cur = scroll.offset();
                let max_y = scroll.max_offset().y.max(px(0.));
                let target_rel = row_bounds.top() - vp.top();
                let pad = (vp.size.height - row_bounds.size.height).max(px(0.)) * 0.25;
                let raw_y = cur.y - target_rel + pad;
                if f32::from(raw_y) < -1.0 && f32::from(max_y) <= 0.0 && tries < 4 {
                    pending_for_probe.set(Some((id, tries + 1)));
                    window.refresh();
                    return;
                }
                pending_for_probe.set(None);
                let desired_y = raw_y.clamp(-max_y, px(0.));
                if (f32::from(desired_y) - f32::from(cur.y)).abs() > 1.0 {
                    scroll.set_offset(point(cur.x, desired_y));
                    window.refresh();
                }
            },
        )
        .absolute()
        .size_full()
    });
    let r_design = crate::design::resolved();
    let show_rail = r_design.settings_jump_bar;
    div()
        .relative()
        .w_full()
        .when_some(pulse_seq, |d, seq| {
            d.child(
                div()
                    .absolute()
                    .left(u(-10.))
                    .right(u(-10.))
                    .top(u(2.))
                    .bottom(u(2.))
                    .rounded(u(outline_r))
                    .bg(theme::wash_rgba(theme::accent()))
                    .when(r_design.allows_colored_outer_ring, |d| {
                        d.border_1().border_color(theme::with_alpha(
                            theme::accent(),
                            (r_design.max_accent_border_alpha * 255.).round() as u8,
                        ))
                    })
                    .with_animation(
                        SharedString::from(format!("set-pulse-outline-{seq}")),
                        Animation::new(Duration::from_millis(1900)).with_easing(gpui::ease_out_quint()),
                        |el, t| el.opacity(0.85 * (1.0 - t)),
                    ),
            )
            .when(show_rail, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(u(-12.))
                        .top(u(8.))
                        .bottom(u(8.))
                        .w(u(2.))
                        .when(outline_r > 0.0, |d| d.rounded_full())
                        .bg(rgb(theme::accent()))
                        .with_animation(
                            SharedString::from(format!("set-pulse-rail-{seq}")),
                            Animation::new(Duration::from_millis(1900)).with_easing(gpui::ease_out_quint()),
                            |el, t| el.opacity(1.0 - t),
                        ),
                )
            })
        })
        .children(scroll_probe)
        .child(inner)
}

pub(super) fn label(title: impl Into<SharedString>, note: impl Into<SharedString>) -> gpui::Div {
    let note: SharedString = note.into();
    div()
        .flex_1()
        .min_w(u(140.))
        .flex()
        .flex_col()
        .gap(u(3.))
        .child(div().text_size(u(14.)).font_weight(FontWeight::SEMIBOLD).child(title.into()))
        .when(!note.is_empty(), |d| d.child(div().text_size(u(12.5)).text_color(rgb(theme::muted())).child(note)))
}

pub(super) fn note_line(text: &str) -> gpui::Div {
    div().text_size(u(12.5)).text_color(rgb(theme::accent_text())).child(text.to_string())
}

pub(super) fn warn_line(text: &str) -> gpui::Div {
    let r = crate::design::resolved();
    div()
        .px(u(10.))
        .py(u(6.))
        .rounded(u(r.radii.ctrl))
        .bg(rgb(theme::warning_wash()))
        .text_size(u(12.))
        .text_color(rgb(theme::warning()))
        .child(text.to_string())
}

pub(super) fn row(title: &'static str, note: impl Into<SharedString>, controls: gpui::Div) -> gpui::Div {
    labelled_row(label(title, note), controls)
}

/// Controls drop below the text, then wrap, when horizontal space is short (upstream PR #110).
pub(super) fn labelled_row(text: gpui::Div, controls: gpui::Div) -> gpui::Div {
    let controls = controls.flex_none().max_w_full().flex().flex_wrap().items_center().gap(u(6.));
    div()
        .w_full()
        .py(u(14.))
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_4()
        .child(text.min_w(u(220.)))
        .child(controls)
}

/// Unified option switcher sharing `ui::segmented_style` (`8px` violet control in `#7 D`).
pub(super) fn choice_group(items: Vec<AnyElement>) -> gpui::Div {
    let d = crate::design::resolved();
    let s = ui::segmented_style(&d);
    ui::apply_surface_rim(
        div()
            .self_start()
            .max_w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(3.))
            .p(u(3.))
            .rounded(u(s.outer_radius))
            .bg(rgb(s.track_bg)),
        &d,
        s.outer_radius,
    )
    .children(items)
}

pub(super) fn choice_item(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, on: bool) -> Stateful<gpui::Div> {
    let s = ui::segmented_style(&crate::design::resolved());
    div()
        .id(id)
        .flex_none()
        .max_w_full()
        .h(u(ui::SEG_INNER_H))
        .px(u(11.))
        .rounded(u(s.inner_radius))
        .flex()
        .items_center()
        .justify_center()
        .font_family(fonts::sans())
        .text_size(u(12.))
        .cursor_pointer()
        .when(on, |d| {
            d.bg(rgb(s.active_bg))
                .text_color(rgb(s.active_fg))
                .font_weight(FontWeight::SEMIBOLD)
        })
        .when(!on, |d| {
            d.text_color(rgb(theme::muted()))
                .hover(|st| st.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
        })
        .child(div().min_w_0().truncate().child(label.into()))
}

/// A bordered rounded card with hairlines between rows.
pub(super) fn card(rows: Vec<AnyElement>) -> gpui::Div {
    let d = crate::design::resolved();
    ui::apply_surface_rim(
        div()
            .w_full()
            .rounded(u(d.radii.card))
            .bg(rgb(theme::panel_bg()))
            .children(rows.into_iter().enumerate().map(|(i, r)| {
                div()
                    .w_full()
                    .px(u(16.))
                    .when(i > 0, |el| el.border_t_1().border_color(rgb(theme::border())))
                    .child(r)
            })),
        &d,
        d.radii.card,
    )
}

pub(super) fn one(r: gpui::Div) -> gpui::Div {
    card(vec![r.into_any_element()])
}

pub(super) fn many(rows: Vec<gpui::Div>) -> gpui::Div {
    card(rows.into_iter().map(IntoElement::into_any_element).collect())
}

/// A card under a standard uppercase monospace section label.
pub(super) fn section(title: &'static str, note: impl Into<SharedString>, body: gpui::Div) -> gpui::Div {
    let note: SharedString = note.into();
    let has_head = !title.is_empty() || !note.is_empty();
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(u(8.))
        .when(has_head, |d| {
            d.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(2.))
                    .when(!title.is_empty(), |h| h.child(ui::section_label(title, None)))
                    .when(!note.is_empty(), |h| h.child(div().text_size(u(12.5)).text_color(rgb(theme::muted())).child(note))),
            )
        })
        .child(body)
}

pub(super) fn tile(icon: &'static str, size: f32) -> gpui::Div {
    let d = crate::design::resolved();
    let icon = gpui::svg().path(icon).size(u(size)).text_color(rgb(theme::muted()));
    div()
        .flex_none()
        .size(u(34.))
        .rounded(u(d.radii.ctrl))
        .bg(rgb(theme::surface()))
        .flex()
        .items_center()
        .justify_center()
        .child(icon)
}

/// A dot and concise label saying where things stand.
pub(super) fn status(id: impl Into<gpui::ElementId>, text: impl Into<SharedString>, dot: u32) -> Stateful<gpui::Div> {
    let d = crate::design::resolved();
    let text: SharedString = text.into();
    let tip = text.clone();
    ui::apply_overlay_rim_stateful(
        div()
            .id(id)
            .min_w_0()
            .max_w(u(320.))
            .h(u(24.))
            .px(u(10.))
            .rounded(u(d.radii.pill))
            .flex()
            .items_center()
            .gap(u(6.))
            .text_size(u(12.))
            .text_color(rgb(theme::muted()))
            .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
            .child(div().flex_none().size(u(6.)).rounded(u(d.radii.pill)).bg(rgb(dot)))
            .child(div().min_w_0().truncate().child(text)),
        &d,
    )
}

/// Saves a download setting and applies it to the queue straight away.
pub(super) fn set_downloads(store: &Entity<Store>, cx: &mut gpui::App, f: impl FnOnce(&mut crate::store::Prefs)) {
    store.update(cx, |s, cx| s.edit_prefs(cx, f));
    let prefs = store.read(cx).prefs();
    crate::downloads::apply(&prefs.download_dir, prefs.download_format);
}

/// Hierarchical checkbox row reserved for nested filter trees (NSFW).
pub(super) fn checkbox(
    id: impl Into<gpui::ElementId>,
    title: impl Into<SharedString>,
    note: &'static str,
    on: bool,
    locked: bool,
    nested: bool,
) -> Stateful<gpui::Div> {
    let line = u(22.);
    let title: SharedString = title.into();
    div()
        .id(id)
        .py(u(if nested { 5. } else { 6. }))
        .flex()
        .items_start()
        .gap(u(12.))
        .when(locked, |d| d.opacity(0.45))
        .when(!locked, |d| d.cursor_pointer())
        .when(nested && !note.is_empty(), |d| {
            d.tooltip(move |_, cx| cx.new(|_| crate::Tip(note.into())).into())
        })
        .child(
            div().flex_none().h(line).flex().items_center().child(
                crate::ui::checkbox(on, crate::ui::ControlState::Normal),
            ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(u(1.))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(u(10.))
                        .line_height(line)
                        .child(div().text_size(u(if nested { 13.5 } else { 14.5 })).font_weight(if nested { FontWeight::MEDIUM } else { FontWeight::SEMIBOLD }).child(title))
                        .when(nested && !note.is_empty(), |d| d.child(div().min_w_0().truncate().text_size(u(12.)).text_color(rgb(theme::faint())).child(note))),
                )
                .when(!nested && !note.is_empty(), |d| d.child(div().text_size(u(12.5)).text_color(rgb(theme::muted())).child(note))),
        )
}

