use std::cell::RefCell;
use std::collections::HashMap;

use crate::{design, fonts, theme};
use gpui::{
    AnyElement, AppContext, Bounds, BoxShadow, CursorStyle, Decorations, Div, FontWeight, HitboxBehavior, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Point, ResizeEdge, Size, Stateful, StatefulInteractiveElement, Styled, Tiling, TitlebarOptions, Window,
    WindowControlArea, WindowDecorations, WindowId, canvas, div, point, prelude::FluentBuilder, px, rgb, size, transparent_black,
};

const BUTTON: f32 = 46.;
const SHADOW: f32 = 10.;

thread_local! {
    /// Tracks the last hovered resize edge per window on Linux client-side frames so `on_mouse_move` only repaints on change.
    static LAST_EDGE: RefCell<HashMap<WindowId, Option<ResizeEdge>>> = RefCell::default();
}

fn bar_height_px() -> f32 {
    design::resolved().titlebar_height_px
}

fn bar_h() -> f32 {
    bar_height_px()
}

pub fn options() -> (TitlebarOptions, Option<WindowDecorations>) {
    let title = Some(crate::ui::APP_NAME.into());
    if cfg!(target_os = "macos") {
        (TitlebarOptions { title, ..Default::default() }, None)
    } else if cfg!(windows) {
        (TitlebarOptions { title, appears_transparent: true, ..Default::default() }, None)
    } else {
        (TitlebarOptions { title, ..Default::default() }, Some(WindowDecorations::Client))
    }
}

fn client(window: &Window) -> Option<Tiling> {
    match window.window_decorations() {
        Decorations::Client { tiling } => Some(tiling),
        Decorations::Server => None,
    }
}

fn shown(window: &Window) -> bool {
    !cfg!(target_os = "macos") && !window.is_fullscreen() && (cfg!(windows) || client(window).is_some())
}

pub fn viewport(window: &Window) -> Size<Pixels> {
    let full = window.viewport_size();
    let edges = |a: bool, b: bool| (u8::from(!a) + u8::from(!b)) as f32 * (SHADOW + 1.);
    let (across, down) = client(window).map_or((0., 0.), |t| (edges(t.left, t.right), edges(t.top, t.bottom)));
    size(full.width - px(across), full.height - px(down + if shown(window) { bar_h() } else { 0. }))
}

pub fn origin(window: &Window) -> (f32, f32) {
    let edge = |tiled: bool| if tiled { 0. } else { SHADOW + 1. };
    let (left, top) = client(window).map_or((0., 0.), |t| (edge(t.left), edge(t.top)));
    (left, top + if shown(window) { bar_h() } else { 0. })
}

pub fn wrap(page: Div, window: &mut Window) -> AnyElement {
    wrap_with_title_stealth(page, None, false, window)
}

pub fn wrap_with_title_stealth(page: Div, subtitle: Option<&str>, stealth: bool, window: &mut Window) -> AnyElement {
    if cfg!(target_os = "macos") {
        return page.into_any_element();
    }
    let tiling = client(window);
    let show = shown(window);
    let body = div()
        .size_full()
        .flex()
        .flex_col()
        .bg(rgb(theme::bg()))
        .children(show.then(|| bar(subtitle, stealth, window)))
        .child(div().relative().flex_1().min_h_0().child(page));
    let Some(tiling) = tiling else { return body.into_any_element() };
    window.set_client_inset(px(SHADOW));
    frame(body, tiling)
}

fn bar(subtitle: Option<&str>, stealth: bool, window: &Window) -> Stateful<Div> {
    let linux = !cfg!(windows);
    let maximized = window.is_maximized();
    let r = design::resolved();
    let show_mark = !stealth && r.show_titlebar_logo;
    let flush = r.families.chrome == design::Variant::B;
    let layout = r.titlebar_layout;
    let crumb = (!stealth).then(|| subtitle.filter(|s| !s.is_empty())).flatten();
    let height = bar_height_px();
    let app_label = if flush { crate::ui::APP_NAME_UPPER } else { crate::ui::APP_NAME };
    let mark = || {
        div()
            .flex_none()
            .font_family(fonts::cjk())
            .font_weight(FontWeight::BOLD)
            .text_size(crate::u(12.))
            .text_color(rgb(theme::accent_text()))
            .child("玄")
    };
    let mut drag = div()
        .id("titlebar-drag")
        .flex_1()
        .min_w_0()
        .h_full()
        .px(crate::u(10.))
        .flex()
        .items_center()
        .gap(crate::u(7.))
        .window_control_area(WindowControlArea::Drag)
        .font_family(fonts::sans())
        .map(|mut d| {
            d.text_style().font_fallbacks = Some(fonts::fallbacks());
            d
        })
        .text_size(crate::u(11.5))
        .text_color(rgb(theme::muted()));
    let mut centered_overlay: Option<Div> = None;
    if stealth {
        drag = drag.child(div().flex_none().text_color(rgb(theme::faint())).child("Locked"));
    } else {
        match layout {
            design::TitlebarLayout::LeftOnly => {
                // Option 2 (default): minimal text-only app name left with full empty drag center.
                drag = drag
                    .when(show_mark, |d| d.child(mark()))
                    .child(
                        div()
                            .flex_none()
                            .font_weight(if flush { FontWeight::SEMIBOLD } else { FontWeight::BOLD })
                            .text_color(rgb(if flush { theme::body() } else { theme::text() }))
                            .child(app_label),
                    );
            }
            design::TitlebarLayout::LeftCrumb => {
                // Option 1: app name left + live path/location centered.
                drag = drag
                    .when(show_mark, |d| d.child(mark()))
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::body()))
                            .child(app_label),
                    );
                if let Some(sub) = crumb {
                    centered_overlay = Some(
                        div()
                            .max_w(crate::u(420.))
                            .truncate()
                            .font_family(fonts::sans())
                            .text_size(crate::u(11.5))
                            .text_color(rgb(theme::muted()))
                            .child(sub.to_string()),
                    );
                }
            }
            design::TitlebarLayout::CenterOnly => {
                // Option 3: empty left (or optional logo only) + app name centered.
                if show_mark {
                    drag = drag.child(mark());
                }
                centered_overlay = Some(
                    div()
                        .max_w(crate::u(260.))
                        .truncate()
                        .font_family(fonts::sans())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(crate::u(11.5))
                        .text_color(rgb(theme::text()))
                        .child(app_label),
                );
            }
        }
    }
    if linux {
        drag = drag
            .on_mouse_down(MouseButton::Left, |e, window, _| {
                if e.click_count == 2 {
                    window.zoom_window();
                } else {
                    window.start_window_move();
                }
            })
            .on_mouse_down(MouseButton::Right, |e, window, _| window.show_window_menu(e.position));
    }
    div()
        .id("titlebar")
        .relative()
        .flex_none()
        .w_full()
        .h(px(height))
        .flex()
        .bg(rgb(if flush { theme::panel_bg() } else { theme::bg() }))
        .when(!flush, |d| d.border_b_1().border_color(rgb(theme::rule())))
        .child(drag)
        .when_some(centered_overlay, |d, center| {
            // Centered across the full window width (accounting for the 3 right caption buttons).
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .px(px(3. * BUTTON + 12.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .window_control_area(WindowControlArea::Drag)
                    .when(linux, |d| {
                        d.on_mouse_down(MouseButton::Left, |e, window, _| {
                            if e.click_count == 2 {
                                window.zoom_window();
                            } else {
                                window.start_window_move();
                            }
                        })
                        .on_mouse_down(MouseButton::Right, |e, window, _| window.show_window_menu(e.position))
                    })
                    .child(center),
            )
        })
        .child(button("min", "icons/win-min.svg", "Minimize", WindowControlArea::Min, false).when(linux, |b| b.on_click(|_, window, _| window.minimize_window())))
        .child(
            button(
                "max",
                if maximized { "icons/win-restore.svg" } else { "icons/win-max.svg" },
                if maximized { "Restore" } else { "Maximize" },
                WindowControlArea::Max,
                false,
            )
            .when(linux, |b| b.on_click(|_, window, _| window.zoom_window())),
        )
        .child(button("close", "icons/win-close.svg", "Close", WindowControlArea::Close, true).when(linux, |b| b.on_click(|_, window, _| window.remove_window())))
}

fn button(id: &'static str, icon: &'static str, tip: &'static str, area: WindowControlArea, close: bool) -> Stateful<Div> {
    let icon_el = gpui::svg()
        .path(icon)
        .flex_none()
        .size(px(12.))
        .text_color(rgb(theme::text()))
        .when(close, |s| s.group_hover("tb-close", |st| st.text_color(rgb(0xFFFFFF))));
    div()
        .id(id)
        .when(close, |d| d.group("tb-close"))
        .flex_none()
        .w(px(BUTTON))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .window_control_area(area)
        .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.into())).into())
        .hover(move |s| s.bg(rgb(if close { 0xC42B1C } else { theme::hover() })))
        .child(icon_el)
}

fn frame(body: Div, tiling: Tiling) -> AnyElement {
    let inset = px(SHADOW);
    let shadow = BoxShadow::new(px(0.), px(0.), Hsla { h: 0., s: 0., l: 0., a: 0.4 }).blur_radius(inset / 2.);
    div()
        .id("frame")
        .size_full()
        .bg(transparent_black())
        .child(
            canvas(
                |_, window, _| window.insert_hitbox(Bounds::new(point(px(0.), px(0.)), window.viewport_size()), HitboxBehavior::Normal),
                move |_, hitbox, window, _| {
                    if let Some(edge) = resize_edge(window, window.mouse_position(), inset, tiling) {
                        window.set_cursor_style(cursor(edge), &hitbox);
                    }
                },
            )
            .size_full()
            .absolute(),
        )
        .when(!tiling.top, |d| d.pt(inset))
        .when(!tiling.bottom, |d| d.pb(inset))
        .when(!tiling.left, |d| d.pl(inset))
        .when(!tiling.right, |d| d.pr(inset))
        .on_mouse_move(move |e, window, _| {
            let edge = resize_edge(window, e.position, inset, tiling);
            let wid = window.window_handle().window_id();
            let changed = LAST_EDGE.with_borrow_mut(|m| m.insert(wid, edge).flatten() != edge);
            if changed {
                window.refresh();
            }
        })
        .on_mouse_down(MouseButton::Left, move |e, window, _| {
            if let Some(edge) = resize_edge(window, e.position, inset, tiling) {
                window.start_window_resize(edge);
            }
        })
        .child(
            body.cursor(CursorStyle::Arrow)
                .border_color(rgb(theme::line()))
                .when(!tiling.top, |d| d.border_t_1())
                .when(!tiling.bottom, |d| d.border_b_1())
                .when(!tiling.left, |d| d.border_l_1())
                .when(!tiling.right, |d| d.border_r_1())
                .when(!tiling.is_tiled(), |d| d.shadow(vec![shadow]))
                .on_mouse_move(|_, window, cx| {
                    let wid = window.window_handle().window_id();
                    if LAST_EDGE.with_borrow_mut(|m| m.remove(&wid).flatten().is_some()) {
                        window.refresh();
                    }
                    cx.stop_propagation();
                }),
        )
        .into_any_element()
}

fn cursor(edge: ResizeEdge) -> CursorStyle {
    match edge {
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    }
}

/// `window_bounds()` is the size to restore to while maximized or fullscreen, not the current one, so use the viewport.
/// A maximized or fullscreen window has no edges to drag, and neither does a side that's tiled against something.
fn resize_edge(window: &Window, pos: Point<Pixels>, inset: Pixels, tiling: Tiling) -> Option<ResizeEdge> {
    if window.is_maximized() || window.is_fullscreen() {
        return None;
    }
    let size = window.viewport_size();
    let (top, bottom, left, right) = (
        !tiling.top && pos.y < inset,
        !tiling.bottom && pos.y > size.height - inset,
        !tiling.left && pos.x < inset,
        !tiling.right && pos.x > size.width - inset,
    );
    Some(match (top, bottom, left, right) {
        (true, _, true, _) => ResizeEdge::TopLeft,
        (true, _, _, true) => ResizeEdge::TopRight,
        (_, true, true, _) => ResizeEdge::BottomLeft,
        (_, true, _, true) => ResizeEdge::BottomRight,
        (true, ..) => ResizeEdge::Top,
        (_, true, ..) => ResizeEdge::Bottom,
        (_, _, true, _) => ResizeEdge::Left,
        (_, _, _, true) => ResizeEdge::Right,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::{cursor, options};
    use gpui::{CursorStyle, ResizeEdge, WindowDecorations};

    #[test]
    fn options_matches_platform_decorations_and_title() {
        let (tb, dec) = options();
        assert_eq!(tb.title.as_deref(), Some(crate::ui::APP_NAME));
        if cfg!(windows) {
            assert!(tb.appears_transparent);
            assert!(dec.is_none());
        } else if cfg!(target_os = "macos") {
            assert!(dec.is_none());
        } else {
            assert!(matches!(dec, Some(WindowDecorations::Client)));
        }
    }

    #[test]
    fn cursor_maps_every_resize_edge_symmetrically() {
        assert_eq!(cursor(ResizeEdge::Top), CursorStyle::ResizeUpDown);
        assert_eq!(cursor(ResizeEdge::Bottom), CursorStyle::ResizeUpDown);
        assert_eq!(cursor(ResizeEdge::Left), CursorStyle::ResizeLeftRight);
        assert_eq!(cursor(ResizeEdge::Right), CursorStyle::ResizeLeftRight);
        assert_eq!(cursor(ResizeEdge::TopLeft), CursorStyle::ResizeUpLeftDownRight);
        assert_eq!(cursor(ResizeEdge::BottomRight), CursorStyle::ResizeUpLeftDownRight);
        assert_eq!(cursor(ResizeEdge::TopRight), CursorStyle::ResizeUpRightDownLeft);
        assert_eq!(cursor(ResizeEdge::BottomLeft), CursorStyle::ResizeUpRightDownLeft);
    }
}
