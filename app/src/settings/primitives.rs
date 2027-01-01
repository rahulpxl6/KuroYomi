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

/// Bundled SVG icon shown in the `32px` leading tile for each Settings row (`#14 C/D`).
/// Returns `None` for hero banners, studio container blocks, card wrappers, and rows
/// that already render their own inline icon tile.
pub(super) fn anchor_icon(anchor: &str) -> Option<&'static str> {
    use super::schema::ids;
    match anchor {
        // Appearance (14 tiled, 0 dup)
        ids::APP_THEME => Some("icons/palette.svg"),
        ids::APP_PURE_BLACK => Some("icons/moon.svg"),
        ids::APP_ACCENT => Some("icons/sparkle.svg"),
        ids::APP_CUSTOM_THEME => Some("icons/sliders-horizontal.svg"),
        ids::APP_DESIGN_STUDIO => Some("icons/layout.svg"),
        ids::APP_LOGO_MODE => Some("icons/layers.svg"),
        ids::APP_LOGO_COLOR => Some("icons/star.svg"),
        ids::APP_COVER_BACKDROP => Some("icons/panorama.svg"),
        ids::APP_CARD_GLOW => Some("icons/zap.svg"),
        ids::APP_ADAPTIVE_ACCENT => Some("icons/sun.svg"),
        ids::APP_SIDEBAR_ITEMS => Some("icons/sidebar.svg"),
        ids::APP_REL_TS => Some("icons/refresh.svg"),
        ids::APP_DATE_FMT => Some("icons/calendar.svg"),
        ids::APP_TIME_FMT => Some("icons/clock.svg"),
        ids::APP_FONTS => Some("icons/type.svg"),

        // Library (16 tiled, 0 dup)
        ids::LIB_START_ON => Some("icons/home.svg"),
        ids::LIB_COUNT_MODE => Some("icons/hash.svg"),
        ids::LIB_EMPTY_CATS => Some("icons/grid.svg"),
        ids::LIB_TAG_SORT => Some("icons/tag.svg"),
        ids::LIB_SRC_BADGE => Some("icons/globe.svg"),
        ids::LIB_EXTRA_BADGES => Some("icons/star.svg"),
        ids::LIB_SCANLATOR => Some("icons/layers.svg"),
        ids::LIB_MARK_DUPS => Some("icons/check.svg"),
        ids::LIB_CATEGORIES => Some("icons/bookmark.svg"),
        ids::LIB_FETCH_META => Some("icons/file-text.svg"),
        ids::LIB_FETCH_CH => Some("icons/download.svg"),
        ids::LIB_AUTO_REFRESH => Some("icons/clock.svg"),
        ids::LIB_LAUNCH_CHECK => Some("icons/zap.svg"),
        ids::LIB_PAUSED_CHECKS => Some("icons/pause.svg"),
        ids::LIB_SMART_UPDATE => Some("icons/sparkle.svg"),
        ids::LIB_UPDATE_FILTERS => Some("icons/filter.svg"),

        // Reader (42 tiled, 0 dup across all conditional states)
        ids::RDR_MODE => Some("icons/book-open.svg"),
        ids::RDR_AUTO_WEBTOON => Some("icons/sparkle.svg"),
        ids::RDR_PAGE_LAYOUT => Some("icons/grid.svg"),
        ids::RDR_PAGE_OFFSET => Some("icons/hash.svg"),
        ids::RDR_INVERT_DOUBLE => Some("icons/swap.svg"),
        ids::RDR_CENTER_MARGIN => Some("icons/columns.svg"),
        ids::RDR_PAGE_SPACING => Some("icons/rows.svg"),
        ids::RDR_SPLIT_WIDE => Some("icons/layout.svg"),
        ids::RDR_ROTATE_WIDE => Some("icons/rotate-cw.svg"),
        ids::RDR_CROP_BORDERS => Some("icons/crop.svg"),
        ids::RDR_BG => Some("icons/palette.svg"),
        ids::RDR_SCALE => Some("icons/gauge.svg"),
        ids::RDR_WEBTOON_WIDTH => Some("icons/panorama.svg"),
        ids::RDR_SMART_SCALE => Some("icons/star.svg"),
        ids::RDR_SIDE_PAD => Some("icons/sidebar.svg"),
        ids::RDR_SPLIT_TALL => Some("icons/layers.svg"),
        ids::RDR_BRIGHTNESS => Some("icons/sun.svg"),
        ids::RDR_TINT => Some("icons/filter.svg"),
        ids::RDR_WARM_STRENGTH => Some("icons/moon.svg"),
        ids::RDR_TAP_ZONES => Some("icons/grip.svg"),
        ids::RDR_VTAP_ZONES => Some("icons/move-vertical.svg"),
        ids::RDR_TAP_INVERT => Some("icons/refresh.svg"),
        ids::RDR_TAP_SMALLER => Some("icons/minimize.svg"),
        ids::RDR_TAP_OVERLAY => Some("icons/eye.svg"),
        ids::RDR_ZOOM_START => Some("icons/search.svg"),
        ids::RDR_KEEP_ZOOM => Some("icons/pin.svg"),
        ids::RDR_DIS_ZOOM_IN => Some("icons/zoom-in.svg"),
        ids::RDR_DIS_ZOOM_OUT => Some("icons/zoom-out.svg"),
        ids::RDR_AUTO_SCROLL => Some("icons/play.svg"),
        ids::RDR_DIS_VZOOM => Some("icons/lock.svg"),
        ids::RDR_PRELOAD => Some("icons/download.svg"),
        ids::RDR_AGGRESSIVE => Some("icons/zap.svg"),
        ids::RDR_MARK_READ_PCT => Some("icons/check.svg"),
        ids::RDR_SKIP_CHAPTERS => Some("icons/chevron.svg"),
        ids::RDR_SKIP_DUPS => Some("icons/copy.svg"),
        ids::RDR_PRESERVE_POS => Some("icons/bookmark.svg"),
        ids::RDR_ALWAYS_TRANS => Some("icons/file-text.svg"),
        ids::RDR_FORCE_HSEEK => Some("icons/sliders-horizontal.svg"),
        ids::RDR_BOTTOM_BTNS => Some("icons/more.svg"),
        ids::RDR_HUD => Some("icons/circle.svg"),
        ids::RDR_FULLSCREEN => Some("icons/maximize.svg"),
        ids::RDR_OCR_LANG => Some("icons/languages.svg"),

        // Downloads (18 tiled, 0 dup)
        ids::DL_AUTO_NEW => Some("icons/download.svg"),
        ids::DL_AUTO_CATS => Some("icons/tag.svg"),
        ids::DL_AUTO_READING => Some("icons/book-open.svg"),
        ids::DL_FOLDER => Some("icons/icon-folder.svg"),
        ids::DL_FORMAT => Some("icons/archive.svg"),
        ids::DL_CBZ_PW => Some("icons/lock.svg"),
        ids::DL_CONC_CH => Some("icons/layers.svg"),
        ids::DL_CONC_SRC => Some("icons/server.svg"),
        ids::DL_CONC_PG => Some("icons/gauge.svg"),
        ids::DL_PAGE_DELAY => Some("icons/clock.svg"),
        ids::DL_SKIP_QUEUE => Some("icons/zap.svg"),
        ids::DL_GROUP_SOURCE => Some("icons/rows.svg"),
        ids::DL_ADEL_READ => Some("icons/trash.svg"),
        ids::DL_ADEL_MANUAL => Some("icons/check.svg"),
        ids::DL_ADEL_BOOKMARK => Some("icons/bookmark.svg"),
        ids::DL_ADEL_EXCL_CATS => Some("icons/shield.svg"),
        ids::DL_ADEL_REMOVE => Some("icons/close.svg"),
        ids::DL_BADGE => Some("icons/downloaded.svg"),

        // Tracking (5 tiled + inline brand SVGs card, 0 dup)
        ids::TRK_AUTO_LINK => Some("icons/link.svg"),
        ids::TRK_MARK_READ => Some("icons/check.svg"),
        ids::TRK_TWO_WAY => Some("icons/swap.svg"),
        ids::TRK_SELF_HOSTED => Some("icons/server.svg"),
        ids::TRK_MANGADEX_RT => Some("icons/key.svg"),

        // Connections (2 anchor_icon + inline refresh.svg for SyncYomi, 0 dup)
        ids::CON_DISCORD_RPC => Some("icons/play.svg"),
        ids::CON_DISCORD_ID => Some("icons/hash.svg"),

        // Browse (6 tiled, 0 dup)
        ids::BRW_LOCAL_DIR => Some("icons/icon-folder.svg"),
        ids::BRW_EXT_MEM => Some("icons/gauge.svg"),
        ids::BRW_EXT_UPDATES => Some("icons/refresh.svg"),
        ids::BRW_TRUSTED => Some("icons/shield.svg"),
        ids::BRW_NSFW => Some("icons/eye-off.svg"),
        ids::BRW_NSFW_CATS => Some("icons/tag.svg"),

        // Data & storage (7 anchor_icon + inline archive.svg for Manual backup, 0 dup)
        ids::DATA_STORAGE_DIAG => Some("icons/layers.svg"),
        ids::DATA_COVERS => Some("icons/panorama.svg"),
        ids::DATA_PAGES => Some("icons/book-open.svg"),
        ids::DATA_AUTO_BACKUP => Some("icons/clock.svg"),
        ids::DATA_WEBDAV => Some("icons/server.svg"),
        ids::DATA_GDRIVE => Some("icons/upload.svg"),
        ids::DATA_EXPORT_LIST => Some("icons/file-text.svg"),

        // Security & privacy (5 tiled, 0 dup)
        ids::SEC_LOCK => Some("icons/lock.svg"),
        ids::SEC_INCOGNITO => Some("icons/eye-off.svg"),
        ids::SEC_CBZ_ENC => Some("icons/key.svg"),
        ids::SEC_REDACT_LOGS => Some("icons/shield.svg"),
        ids::SEC_COOKIES => Some("icons/trash.svg"),

        // Advanced (10 tiled, 0 dup)
        ids::ADV_SOLVER => Some("icons/shield.svg"),
        ids::ADV_UA => Some("icons/type.svg"),
        ids::ADV_DOH => Some("icons/globe.svg"),
        ids::ADV_PROXY => Some("icons/server.svg"),
        ids::ADV_NATIVE_CERTS => Some("icons/key.svg"),
        ids::ADV_ALLOW_HTTP => Some("icons/warning.svg"),
        ids::ADV_DATA_SAVER => Some("icons/gauge.svg"),
        ids::ADV_LOG_DIAG => Some("icons/file-text.svg"),
        ids::ADV_MAINT => Some("icons/wrench.svg"),
        ids::ADV_FOLDERS => Some("icons/icon-folder.svg"),

        // About (1 anchor_icon + inline refresh.svg/download.svg, 0 dup)
        ids::ABOUT_SHORTCUTS => Some("icons/keyboard.svg"),

        // Hero / container / card-wrapper / already-tiled rows
        _ => None,
    }
}

pub(super) fn show_settings_row_tiles(r: &crate::design::ResolvedDesign) -> bool {
    matches!(r.families.settings_card, crate::design::Variant::C | crate::design::Variant::D)
}

/// Wraps a settings row with a schema anchor, optional `32px` leading icon tile (`#14 C/D`),
/// deferred exact-depth scroll probe, and a WCAG-safe animated accent rail + outline pulse when jumped to from search.
pub(super) fn tracked_row(
    anchor: &'static str,
    highlight: Option<(&'static str, u64)>,
    pending_scroll: Rc<Cell<Option<(&'static str, u8)>>>,
    scroll: ScrollHandle,
    inner: gpui::Div,
) -> gpui::Div {
    let pulse_seq = highlight.and_then(|(id, seq)| (id == anchor).then_some(seq));
    let is_pending = pending_scroll.get().is_some_and(|(id, _)| id == anchor);
    let r_design = crate::design::resolved();
    let outline_r = r_design.radii.ctrl;
    let body = if show_settings_row_tiles(&r_design) {
        if let Some(icon_path) = anchor_icon(anchor) {
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(u(12.))
                .child(tile(icon_path, 16.).mt(u(14.)))
                .child(div().flex_1().min_w_0().child(inner))
        } else {
            inner
        }
    } else {
        inner
    };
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
    let show_rail = r_design.settings_jump_bar;
    div()
        .relative()
        .w_full()
        .when_some(pulse_seq, |d, seq| {
            d.child(
                div()
                    .absolute()
                    .left(u(-6.))
                    .right(u(-6.))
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
                        .left(u(-8.))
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
        .child(body)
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoteTone {
    Info,
    Warn,
    Error,
}

pub(crate) fn classify_note_tone(text: &str) -> NoteTone {
    let low = text.replace('\u{2019}', "'").to_ascii_lowercase();
    let is_err = [
        "error",
        "couldn't",
        "could not",
        "failed",
        "invalid",
        "incorrect",
        "too many wrong",
        "too large",
        "http 4",
        "http 5",
        "http error",
        "cannot ",
        "unauthorized",
        "forbidden",
        "rejected",
        "didn't accept",
        "did not accept",
        "denied",
        "at least 4",
        "wrong pin",
        "not found",
        "clipboard is empty",
        "missing ",
        "expired",
        "timed out",
        "must be",
        "must include",
        "already exists",
        "enter a ",
        "enter a valid",
        "use yyyy-mm-dd",
        "requires https",
        "in use by",
    ]
    .iter()
    .any(|n| low.contains(n));
    if is_err {
        return NoteTone::Error;
    }
    let is_warn = [
        "click again",
        "confirm ",
        "warning",
        "unsaved",
        "turned off",
        "will also turn off",
        "paused",
        "insecure",
        "plain http",
        "queued for retry",
        "unsent offline",
    ]
    .iter()
    .any(|n| low.contains(n));
    if is_warn {
        NoteTone::Warn
    } else {
        NoteTone::Info
    }
}

pub(super) fn note_line(text: &str) -> gpui::Div {
    let color = match classify_note_tone(text) {
        NoteTone::Error => theme::danger_text(),
        NoteTone::Warn => theme::warning(),
        NoteTone::Info => theme::muted(),
    };
    div()
        .min_w_0()
        .max_w_full()
        .text_size(u(12.5))
        .text_color(rgb(color))
        .child(text.to_string())
}

pub(super) fn error_line(text: &str) -> gpui::Div {
    let r = crate::design::resolved();
    div()
        .px(u(10.))
        .py(u(6.))
        .rounded(u(r.radii.ctrl))
        .bg(rgb(theme::danger_wash()))
        .text_size(u(12.))
        .text_color(rgb(theme::danger_text()))
        .child(text.to_string())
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
        .child(text.min_w(u(140.)).max_w_full())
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
            .p(u(4.))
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

/// A bordered rounded card (or open-canvas divider list in `#14 B`) with hairlines between rows.
pub(super) fn card(rows: Vec<AnyElement>) -> gpui::Div {
    let d = crate::design::resolved();
    let open_canvas = d.families.settings_card == crate::design::Variant::B;
    let body = div().w_full().children(rows.into_iter().enumerate().map(|(i, r)| {
        div()
            .w_full()
            .when(!open_canvas, |el| el.px(u(16.)))
            .when(i > 0, |el| el.border_t_1().border_color(rgb(theme::border())))
            .child(r)
    }));
    if open_canvas {
        body
    } else {
        ui::apply_surface_rim(body.rounded(u(d.radii.card)).bg(rgb(theme::panel_bg())), &d, d.radii.card)
    }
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
        .size(u(32.))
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
            .rounded(u(d.status_badge_radius))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_note_tone_separates_error_warn_and_info() {
        assert_eq!(classify_note_tone("Request failed: HTTP 401 unauthorized"), NoteTone::Error);
        assert_eq!(classify_note_tone("Wrong PIN entered"), NoteTone::Error);
        assert_eq!(classify_note_tone("Couldn\u{2019}t download Inter"), NoteTone::Error);
        assert_eq!(classify_note_tone("Custom DoH requires https://"), NoteTone::Error);
        assert_eq!(classify_note_tone("Enter a valid chapter number"), NoteTone::Error);
        assert_eq!(classify_note_tone("Click again to confirm reset"), NoteTone::Warn);
        assert_eq!(classify_note_tone("Plain HTTP repos are insecure"), NoteTone::Warn);
        assert_eq!(classify_note_tone("2 unsent offline updates"), NoteTone::Warn);
        assert_eq!(classify_note_tone("Saved changes to disk."), NoteTone::Info);
    }

    #[test]
    fn settings_anchor_icons_have_no_same_page_duplicates_and_exist() {
        use std::collections::{HashMap, HashSet};
        use super::super::SettingsPage;
        use super::super::schema::SETTINGS_SCHEMA;

        let mut seen: HashMap<usize, HashSet<&'static str>> = HashMap::new();
        let inline_tiles: &[(SettingsPage, &str)] = &[
            (SettingsPage::Connections, "icons/refresh.svg"),
            (SettingsPage::DataStorage, "icons/archive.svg"),
            (SettingsPage::About, "icons/refresh.svg"),
            (SettingsPage::About, "icons/download.svg"),
        ];
        let assets_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        for &(page, icon) in inline_tiles {
            assert!(assets_root.join(icon).is_file(), "missing inline icon {icon}");
            assert!(seen.entry(page as usize).or_default().insert(icon), "duplicate inline icon {icon} on {page:?}");
        }
        let mut checked_anchors = HashSet::new();
        for entry in SETTINGS_SCHEMA {
            if !checked_anchors.insert(entry.anchor) {
                continue;
            }
            if let Some(icon) = anchor_icon(entry.anchor) {
                assert!(assets_root.join(icon).is_file(), "missing icon {icon} for {}", entry.anchor);
                assert!(
                    seen.entry(entry.page as usize).or_default().insert(icon),
                    "duplicate icon {icon} on {:?} (anchor {})",
                    entry.page,
                    entry.anchor
                );
            }
        }
    }
}

