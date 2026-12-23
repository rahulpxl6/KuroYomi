//! Shared design tokens, brand constants, and core UI primitives matching Nano+'s visual identity.
//!
//! New screens and Komikku/Mihon additions should use these constants and builders so spacing,
//! pill radii, typography, and empty states stay consistent across the whole app.

use crate::{fonts, theme, u};
use gpui::{
    AnyElement, Div, FontWeight, InteractiveElement, ParentElement, SharedString,
    Stateful, Styled, div, prelude::FluentBuilder, rgb,
};

/// In-app display name. GitHub repository branding remains `NanoYomi+`.
pub const APP_NAME: &str = "Nano+";
pub const APP_NAME_UPPER: &str = "NANO+";

/// Shared layout rhythm (logical pixels before `u()` zoom scaling).
pub const PAGE_PAD: f32 = 40.;
pub const PANEL_PAD: f32 = 24.;
pub const TOP_PAD: f32 = 28.;

/// Shared corner radii and control heights.
pub const CARD_RADIUS: f32 = 12.;
pub const ROW_RADIUS: f32 = 10.;
pub const POPOVER_RADIUS: f32 = 14.;
pub const CHIP_H: f32 = 28.;
pub const BTN_H: f32 = 30.;
pub const PILL_H: f32 = 44.;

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
    fn brand_and_layout_tokens_are_sane() {
        assert_eq!(APP_NAME, "Nano+");
        assert_eq!(APP_NAME_UPPER, "NANO+");
        assert!(PAGE_PAD > PANEL_PAD);
        assert!(PILL_H > BTN_H && BTN_H >= CHIP_H);
    }
}
