//! Shared design tokens, brand constants, and core UI primitives matching KuroYomi's visual identity.
//!
//! Five distinct control types keep every screen readable at a glance:
//! - `Segmented`: view/mode switchers (`34px` outer, sliding white pill).
//! - `scope_tab`: category/source/language navigation (`30px`, soft wash + bottom accent bar).
//! - `filter_chip`: toggleable filters (`30px` default / `26px` compact, `sans`, accent-wash active).
//! - `action_button`: one-shot commands (`34px` default / `28px` compact, `Secondary`/`Primary`/`AccentText`/`Danger`).
//! - `toggle_switch`: true boolean On/Off settings (`36×20px` sliding circular thumb).

use crate::{fonts, theme, u};
use gpui::{
    AnyElement, Div, ElementId, FontWeight, InteractiveElement, ParentElement, SharedString,
    Stateful, Styled, div, prelude::FluentBuilder, rgb,
};

/// In-app and repository display name.
pub const APP_NAME: &str = "KuroYomi";
pub const APP_NAME_UPPER: &str = "KUROYOMI";

/// Shared layout rhythm (logical pixels before `u()` zoom scaling).
pub const PAGE_PAD: f32 = 40.;
pub const PANEL_PAD: f32 = 24.;
pub const TOP_PAD: f32 = 26.;

/// Shared corner radii and control heights.
pub const CARD_RADIUS: f32 = 12.;
pub const ROW_RADIUS: f32 = 10.;
pub const POPOVER_RADIUS: f32 = 14.;
pub const CTRL_H: f32 = 34.;
pub const SEG_INNER_H: f32 = 26.;
pub const CHIP_H: f32 = 30.;
pub const COMPACT_H: f32 = 26.;
pub const BTN_H: f32 = 28.;
pub const PILL_H: f32 = 44.;
pub const SWITCH_W: f32 = 36.;
pub const SWITCH_H: f32 = 20.;

/// Visual intent for `action_button`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonTone {
    Secondary,
    AccentText,
    Primary,
    Danger,
}

/// Standard screen header: `BigShouldersDisplay` ALL-CAPS title with baseline-aligned mono note.
pub fn page_header(title: &str, note: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_end()
        .gap_4()
        .min_w_0()
        .child(
            div()
                .flex_none()
                .font_family(fonts::display())
                .font_weight(FontWeight::EXTRA_BOLD)
                .text_size(u(28.))
                .child(title.to_uppercase()),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .pb(u(5.))
                .font_family(fonts::mono())
                .text_size(u(13.))
                .text_color(rgb(theme::faint()))
                .child(note.into()),
        )
}

/// Uppercase monospace section heading with an optional trailing count.
pub fn section_label(title: impl Into<SharedString>, count: Option<usize>) -> Div {
    let label = title.into().to_uppercase();
    div()
        .flex()
        .items_center()
        .gap(u(8.))
        .child(
            div()
                .font_family(fonts::mono())
                .text_size(u(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(theme::muted()))
                .child(label),
        )
        .when_some(count, |d, n| {
            d.child(
                div()
                    .font_family(fonts::mono())
                    .text_size(u(11.))
                    .text_color(rgb(theme::faint()))
                    .child(n.to_string()),
            )
        })
}

/// Rounded counter pill used in nav badges and list summaries.
pub fn badge_count(text: impl Into<SharedString>, accent: bool) -> Div {
    let (bg, fg) = if accent {
        (theme::accent(), theme::on(theme::accent()))
    } else {
        (theme::hover(), theme::text())
    };
    div()
        .flex_none()
        .px(u(8.))
        .py(u(2.))
        .rounded_full()
        .bg(rgb(bg))
        .font_family(fonts::mono())
        .text_size(u(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(fg))
        .child(text.into())
}

/// One-shot command button (`34px` header/toolbar height).
pub fn action_button(id: impl Into<ElementId>, label: impl Into<SharedString>, tone: ButtonTone) -> Stateful<Div> {
    button_sized(id, label, tone, CTRL_H, 14., 13.)
}

/// Compact one-shot button (`28px`, used inside dense cards and the 440px Series panel).
pub fn action_button_compact(id: impl Into<ElementId>, label: impl Into<SharedString>, tone: ButtonTone) -> Stateful<Div> {
    button_sized(id, label, tone, BTN_H, 11., 12.)
}

fn button_sized(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    tone: ButtonTone,
    h: f32,
    px_pad: f32,
    font_sz: f32,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .flex_none()
        .h(u(h))
        .px(u(px_pad))
        .rounded(u(h / 2.))
        .flex()
        .items_center()
        .justify_center()
        .gap(u(6.))
        .font_family(fonts::sans())
        .text_size(u(font_sz))
        .cursor_pointer()
        .child(label.into());
    match tone {
        ButtonTone::Primary => base
            .bg(rgb(theme::accent()))
            .text_color(rgb(theme::on(theme::accent())))
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|s| s.bg(rgb(theme::accent_text()))),
        ButtonTone::AccentText => base
            .bg(rgb(theme::surface()))
            .border_1()
            .border_color(rgb(theme::accent()))
            .text_color(rgb(theme::accent_text()))
            .font_weight(FontWeight::MEDIUM)
            .hover(|s| s.bg(rgb(theme::wash()))),
        ButtonTone::Danger => base
            .bg(rgb(theme::surface()))
            .border_1()
            .border_color(rgb(theme::line()))
            .text_color(rgb(theme::muted()))
            .hover(|s| {
                s.bg(rgb(theme::wash()))
                    .border_color(rgb(theme::accent()))
                    .text_color(rgb(theme::accent_text()))
            }),
        ButtonTone::Secondary => base
            .bg(rgb(theme::surface()))
            .border_1()
            .border_color(rgb(theme::line()))
            .text_color(rgb(theme::body()))
            .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text()))),
    }
}

/// Toggleable filter chip (`30px`, `IBM Plex Sans`, accent-wash active state).
pub fn filter_chip(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    chip_sized(id, label, on, CHIP_H, 12., 12.5)
}

/// Compact filter chip (`26px`, used inside the 440px Series panel and popovers).
pub fn filter_chip_compact(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    chip_sized(id, label, on, COMPACT_H, 10., 12.)
}

fn chip_sized(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    h: f32,
    px_pad: f32,
    font_sz: f32,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .h(u(h))
        .px(u(px_pad))
        .rounded(u(h / 2.))
        .flex()
        .items_center()
        .gap(u(5.))
        .border_1()
        .font_family(fonts::sans())
        .text_size(u(font_sz))
        .cursor_pointer()
        .when(on, |d| {
            d.bg(rgb(theme::wash()))
                .border_color(rgb(theme::accent()))
                .text_color(rgb(theme::accent_text()))
                .font_weight(FontWeight::MEDIUM)
        })
        .when(!on, |d| {
            d.border_color(rgb(theme::line()))
                .text_color(rgb(theme::muted()))
                .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
        })
        .child(label.into())
}

/// Scope / navigation tab (`30px`, distinct from `Segmented` white pills and `Filter Chip`s).
pub fn scope_tab(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    count: Option<usize>,
    on: bool,
) -> Stateful<Div> {
    scope_tab_inner(id, None, label.into(), count, on)
}

/// Scope / navigation tab with a leading bundled SVG icon (replaces missing symbol glyphs).
pub fn scope_tab_icon(
    id: impl Into<ElementId>,
    icon_path: &'static str,
    label: impl Into<SharedString>,
    count: Option<usize>,
    on: bool,
) -> Stateful<Div> {
    scope_tab_inner(id, Some(icon_path), label.into(), count, on)
}

fn scope_tab_inner(
    id: impl Into<ElementId>,
    icon_path: Option<&'static str>,
    label: SharedString,
    count: Option<usize>,
    on: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .flex_none()
        .h(u(CHIP_H))
        .px(u(12.))
        .rounded(u(10.))
        .flex()
        .items_center()
        .gap(u(6.))
        .font_family(fonts::sans())
        .text_size(u(12.5))
        .cursor_pointer()
        .when(on, |d| {
            d.bg(rgb(theme::surface()))
                .text_color(rgb(theme::text()))
                .font_weight(FontWeight::SEMIBOLD)
        })
        .when(!on, |d| {
            d.text_color(rgb(theme::muted()))
                .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
        })
        .when_some(icon_path, |d, path| {
            d.child(
                gpui::svg()
                    .path(path)
                    .flex_none()
                    .size(u(11.))
                    .text_color(rgb(if on { theme::accent_text() } else { theme::faint() })),
            )
        })
        .child(label)
        .when_some(count, |d, n| {
            d.child(
                div()
                    .font_family(fonts::mono())
                    .text_size(u(11.))
                    .text_color(rgb(if on { theme::accent_text() } else { theme::faint() }))
                    .child(n.to_string()),
            )
        })
        .when(on, |d| {
            d.child(
                div()
                    .absolute()
                    .bottom(u(0.))
                    .left(u(10.))
                    .right(u(10.))
                    .h(u(2.))
                    .rounded_full()
                    .bg(rgb(theme::accent())),
            )
        })
}

/// Standard pill toggle switch (`36×20px` track + `14px` thumb) for true On/Off booleans.
pub fn toggle_switch(id: impl Into<ElementId>, on: bool, label: Option<SharedString>) -> Stateful<Div> {
    let track = div()
        .flex_none()
        .w(u(SWITCH_W))
        .h(u(SWITCH_H))
        .p(u(3.))
        .rounded_full()
        .flex()
        .items_center()
        .when(on, |d| d.justify_end().bg(rgb(theme::accent())))
        .when(!on, |d| {
            d.justify_start()
                .bg(rgb(theme::surface()))
                .border_1()
                .border_color(rgb(theme::line()))
        })
        .child(
            div()
                .size(u(14.))
                .rounded_full()
                .bg(rgb(if on { theme::on(theme::accent()) } else { theme::muted() })),
        );
    div()
        .id(id)
        .flex_none()
        .h(u(CTRL_H))
        .px(u(8.))
        .rounded(u(10.))
        .flex()
        .items_center()
        .gap(u(8.))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(theme::hover())))
        .when_some(label, |d, text| {
            d.child(
                div()
                    .font_family(fonts::sans())
                    .text_size(u(12.5))
                    .text_color(rgb(if on { theme::text() } else { theme::muted() }))
                    .child(text),
            )
        })
        .child(track)
}

/// Primary or outlined rounded action pill (`44px` hero height).
pub fn pill(id: &'static str, label: impl Into<SharedString>, primary: bool) -> Stateful<Div> {
    let d = div()
        .id(id)
        .h(u(PILL_H))
        .px(u(20.))
        .rounded(u(PILL_H / 2.))
        .flex()
        .items_center()
        .gap_3()
        .cursor_pointer()
        .child(label.into());
    if primary {
        d.bg(rgb(theme::accent()))
            .text_color(rgb(theme::on(theme::accent())))
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|s| s.bg(rgb(theme::accent_text())))
    } else {
        d.border_1()
            .border_color(rgb(theme::line()))
            .hover(|s| s.bg(rgb(theme::hover())))
    }
}

/// Standard monospace keyboard shortcut cap (`Ctrl K`, `Esc`, etc.).
pub fn kbd(label: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .font_family(fonts::mono())
        .text_size(u(11.5))
        .px(u(7.))
        .py(u(2.))
        .rounded(u(5.))
        .bg(rgb(theme::hover()))
        .border_1()
        .border_color(rgb(theme::line()))
        .text_color(rgb(theme::text()))
        .child(label.into())
}

/// Standard centered empty-state card used across Browse, Search, Queue, and Downloaded views.
pub fn empty_state(
    icon_path: &'static str,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
    action: Option<AnyElement>,
) -> Div {
    div()
        .w_full()
        .pt(u(48.))
        .flex()
        .justify_center()
        .child(
            div()
                .w(u(460.))
                .max_w_full()
                .p(u(28.))
                .rounded(u(POPOVER_RADIUS))
                .bg(rgb(theme::surface()))
                .border_1()
                .border_color(rgb(theme::border()))
                .flex()
                .flex_col()
                .items_center()
                .gap(u(12.))
                .child(
                    div()
                        .size(u(44.))
                        .rounded(u(CARD_RADIUS))
                        .bg(rgb(theme::bg()))
                        .border_1()
                        .border_color(rgb(theme::line()))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            gpui::svg()
                                .path(icon_path)
                                .size(u(20.))
                                .text_color(rgb(theme::accent_text())),
                        ),
                )
                .child(
                    div()
                        .text_size(u(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::text()))
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_size(u(13.))
                        .text_color(rgb(theme::muted()))
                        .text_center()
                        .child(body.into()),
                )
                .when_some(action, |d, el| d.child(div().pt(u(4.)).child(el))),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::assertions_on_constants, reason = "guards layout token invariants")]
    fn brand_and_layout_tokens_are_sane() {
        assert_eq!(APP_NAME, "KuroYomi");
        assert_eq!(APP_NAME_UPPER, "KUROYOMI");
        assert!(PAGE_PAD > PANEL_PAD);
        assert!(PILL_H > CTRL_H && CTRL_H > CHIP_H && CHIP_H >= BTN_H && BTN_H >= COMPACT_H);
        assert_eq!(SEG_INNER_H + 8., CTRL_H);
        assert!(SWITCH_W > SWITCH_H);
    }
}
