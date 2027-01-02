//! Shared design tokens, brand constants, and core UI primitives driven by `crate::design::resolved()`.
//!
//! Default §4D grammar (`KuroYomi Default`, `V1` Pure Tinted Wash):
//! - Unified 5-tier radii: `R_BADGE = 4`, `R_BTN = 6`, `R_CTRL = 8`, `R_CARD = 12`, `R_PILL = 999`.
//! - `Segmented`: unified `8px` violet sliding control (shared with `settings.rs::choice_group`).
//! - `scope_tab`: category/source/language navigation (`30px`, `8px` surface box + `2px` bottom bar).
//! - `filter_chip`: toggleable filters (`30px` / `26px`, borderless `V1` pill wash).
//! - `action_button` / `confirm_button` / `icon_button`: crisp `6px` command buttons + `V1` danger.
//! - `toggle_switch` / `checkbox` / `radio`: quiet `36×20` switch + `16px` rounded checkbox/radio.
//! - Overlays & feedback: `modal_shell`, `drawer_shell`, `context_menu_*`, `toast`, `undo_banner`, `bulk_dock`.

use crate::design::{self, EdgeStyle, ResolvedDesign, Variant};
use crate::{fonts, theme, u};
use gpui::{
    Animation, AnimationExt, AnyElement, AppContext, Div, ElementId, FontWeight, InteractiveElement,
    IntoElement, ParentElement, SharedString, Stateful, StatefulInteractiveElement, Styled, div,
    prelude::FluentBuilder, rgb,
};
use std::time::Duration;

/// In-app and repository display name.
pub const APP_NAME: &str = "KuroYomi";
pub const APP_NAME_UPPER: &str = "KUROYOMI";

/// Shared layout rhythm (logical pixels before `u()` zoom scaling).
pub const PAGE_PAD: f32 = 40.;
pub const PANEL_PAD: f32 = 24.;
pub const TOP_PAD: f32 = 26.;

/// Base 5-tier corner radii (§4D Rule 1; scaled at runtime by `design::resolved().radii`).
#[allow(dead_code)] // Runtime primitives read `design::resolved().radii.*` so `radius_scale` applies live.
pub const R_BADGE: f32 = 4.;
#[allow(dead_code)]
pub const R_BTN: f32 = 6.;
#[allow(dead_code)]
pub const R_CTRL: f32 = 8.;
#[allow(dead_code)]
pub const R_CARD: f32 = 12.;
#[allow(dead_code)]
pub const R_PILL: f32 = 999.;

/// Shared control heights and confirm timer.
pub const CTRL_H: f32 = 34.;
pub const SEG_INNER_H: f32 = 26.;
pub const CHIP_H: f32 = 30.;
pub const COMPACT_H: f32 = 26.;
pub const BTN_H: f32 = 28.;
pub const ICON_BTN_SZ: f32 = 32.;
pub const ICON_BTN_COMPACT_SZ: f32 = 28.;
pub const CONTEXT_ITEM_H: f32 = 28.;
pub const PILL_H: f32 = 44.;
pub const SWITCH_W: f32 = 36.;
pub const SWITCH_H: f32 = 20.;
pub const CONFIRM_FOR: Duration = Duration::from_secs(4);
pub const CONFIRM_COMPACT: &str = "Confirm?";

/// Formats canonical 2-step confirmation copy (`"Confirm {verb}?"`, `Lab v2` Tab 15 `mod-cf-A`).
/// Use `CONFIRM_COMPACT` (`"Confirm?"`) only inside tight `≤76px` inline buttons.
pub fn confirm_label(verb: &str) -> String {
    let v = verb.trim();
    if v.is_empty() {
        CONFIRM_COMPACT.to_string()
    } else {
        format!("Confirm {v}?")
    }
}

/// Computes the subtle 125° inner card glow diffusion (`Lab v2` Tab 21 `Var B`: ON by default,
/// cover dominant RGB, `hybrid` = always on Continue Reading / hover on grids, `16%` -> `0%` at `62%`,
/// softened to ~65% on light themes, zero outer halo).
pub fn card_glow_bg(
    cover_rgb: Option<u32>,
    is_cr: bool,
    hovered: bool,
    prefs: &crate::store::Prefs,
) -> Option<gpui::Background> {
    if prefs.card_glow_off {
        return None;
    }
    let active = match prefs.card_glow_mode.as_str() {
        "always" => true,
        "hover" => hovered,
        _ => is_cr || hovered, // "" or "hybrid"
    };
    if !active {
        return None;
    }
    let color = if prefs.card_glow_source == "accent" {
        theme::accent()
    } else {
        cover_rgb.unwrap_or_else(theme::accent)
    };
    let raw_pct = if prefs.card_glow_intensity == 0 {
        16.0_f32
    } else {
        (prefs.card_glow_intensity.clamp(5, 45)) as f32
    };
    let eff_pct = if theme::is_light() { raw_pct * 0.65 } else { raw_pct };
    let alpha = ((eff_pct / 100.0) * 255.0).round().clamp(0.0, 255.0) as u8;
    Some(gpui::linear_gradient(
        125.,
        gpui::linear_color_stop(theme::with_alpha(color, alpha), 0.),
        gpui::linear_color_stop(theme::with_alpha(color, 0), 0.62),
    ))
}

fn snap_slider_value(t: f32, min: f32, max: f32, step: f32) -> f32 {
    if !max.is_finite() || !min.is_finite() || max <= min {
        return min;
    }
    let raw = min + (max - min) * t.clamp(0., 1.);
    if step > 0.0 && step.is_finite() {
        (((raw - min) / step).round() * step + min).clamp(min, max)
    } else {
        raw.clamp(min, max)
    }
}

/// Reusable continuous drag-and-click slider (`Lab v2` Tab 13 `Var C`).
/// Tracks active drag globally via `DispatchPhase::Capture` so releasing outside the track never sticks.
pub fn range_slider(
    id: impl Into<ElementId>,
    value: f32,
    min: f32,
    max: f32,
    step: f32,
    width_px: f32,
    on_change: impl Fn(f32, &mut gpui::Window, &mut gpui::App) + 'static,
) -> Stateful<Div> {
    use std::cell::RefCell;
    use std::rc::Rc;
    thread_local! {
        static ACTIVE_SLIDER: RefCell<Option<u64>> = const { RefCell::new(None) };
    }
    let el_id: ElementId = id.into();
    let token = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        el_id.hash(&mut h);
        h.finish()
    };
    let frac = if max > min { ((value - min) / (max - min)).clamp(0., 1.) } else { 0. };
    type SliderCb = Rc<dyn Fn(f32, &mut gpui::Window, &mut gpui::App)>;
    let cb: SliderCb = Rc::new(on_change);
    let r = design::resolved();
    let knob_border = control_border_color(&r);
    let hit = gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let update_from = move |pos: gpui::Point<gpui::Pixels>, w: &mut gpui::Window, cx: &mut gpui::App, cb: &SliderCb| {
                let bw = f32::from(bounds.size.width).max(1.);
                let t = ((f32::from(pos.x) - f32::from(bounds.origin.x)) / bw).clamp(0., 1.);
                let next = snap_slider_value(t, min, max, step);
                cb(next, w, cx);
            };
            let cb_down = cb.clone();
            window.on_mouse_event(move |ev: &gpui::MouseDownEvent, phase, w, cx| {
                if phase == gpui::DispatchPhase::Capture && ev.button == gpui::MouseButton::Left && bounds.contains(&ev.position) {
                    ACTIVE_SLIDER.with(|s| *s.borrow_mut() = Some(token));
                    cx.stop_propagation();
                    update_from(ev.position, w, cx, &cb_down);
                }
            });
            let cb_move = cb.clone();
            window.on_mouse_event(move |ev: &gpui::MouseMoveEvent, phase, w, cx| {
                if phase == gpui::DispatchPhase::Capture {
                    let active = ACTIVE_SLIDER.with(|s| *s.borrow() == Some(token));
                    if !active {
                        return;
                    }
                    if ev.pressed_button == Some(gpui::MouseButton::Left) {
                        cx.stop_propagation();
                        update_from(ev.position, w, cx, &cb_move);
                    } else {
                        ACTIVE_SLIDER.with(|s| *s.borrow_mut() = None);
                    }
                }
            });
            window.on_mouse_event(move |ev: &gpui::MouseUpEvent, phase, _, cx| {
                if phase == gpui::DispatchPhase::Capture && ev.button == gpui::MouseButton::Left {
                    let was_active = ACTIVE_SLIDER.with(|s| {
                        let mut b = s.borrow_mut();
                        if *b == Some(token) { *b = None; true } else { false }
                    });
                    if was_active {
                        cx.stop_propagation();
                    }
                }
            });
        },
    )
    .absolute()
    .inset_0();
    div()
        .id(el_id)
        .relative()
        .w(u(width_px))
        .h(u(24.))
        .flex()
        .items_center()
        .cursor_pointer()
        .child(
            div()
                .w_full()
                .h(u(4.))
                .rounded_full()
                .bg(theme::with_alpha(theme::text(), 0x24))
                .child(
                    div()
                        .h_full()
                        .w(gpui::relative(frac))
                        .rounded_full()
                        .bg(rgb(theme::accent())),
                ),
        )
        .child(
            div()
                .absolute()
                .left(gpui::relative(frac))
                .ml(u(-7.))
                .size(u(14.))
                .rounded_full()
                .bg(rgb(theme::surface()))
                .border_1()
                .border_color(knob_border)
                .shadow_sm()
                .flex()
                .items_center()
                .justify_center()
                .child(div().size(u(6.)).rounded_full().bg(rgb(theme::accent()))),
        )
        .child(hit)
}

/// Explicit interactive state supported by core primitives.
#[allow(dead_code)] // Full state matrix consumed in L5.1.3b and L7.1.6 focus rings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ControlState {
    #[default]
    Normal,
    Hover,
    Active,
    Disabled,
    FocusVisible,
}

/// Visual intent for `action_button`, `confirm_button`, and `icon_button`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonTone {
    Secondary,
    AccentText,
    Primary,
    Ghost,
    Danger,
    DangerSolid,
}

/// Semantic tone for `status_pill` (`#1 D`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusTone {
    Neutral,
    Accent,
    Ok,
    Warn,
    Danger,
    Info,
}

/// Left 2px status indicator rail for dense list rows (`#13 D`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowRail {
    None,
    Unread,
    Active,
    Saved,
    Failed,
}

/// Semantic tone for `toast` / `undo_banner` (`#15 D`).
#[allow(dead_code)] // All variants consumed as L5.1.3b/L5.1.5a migrate banners and toasts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastTone {
    Neutral,
    Ok,
    Warn,
    Error,
    Info,
}

/// Platform-aware modifier keys for `shortcut_label`.
#[allow(dead_code)] // `Alt` consumed as L5.1.3b/L6 migrate menus and reader hints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutMod {
    CmdOrCtrl,
    Shift,
    Alt,
}

/// Formats a keyboard shortcut using ASCII labels in place of missing `⇧` / `⏎` font glyphs.
pub fn shortcut_label(mods: &[ShortcutMod], key: &str) -> String {
    shortcut_label_for(mods, key, cfg!(target_os = "macos"))
}

pub(crate) fn shortcut_label_for(mods: &[ShortcutMod], key: &str, is_macos: bool) -> String {
    let mut parts: Vec<&str> = Vec::with_capacity(mods.len() + 1);
    for m in mods {
        parts.push(match (m, is_macos) {
            (ShortcutMod::CmdOrCtrl, true) => "⌘",
            (ShortcutMod::CmdOrCtrl, false) => "Ctrl",
            (ShortcutMod::Shift, _) => "Shift",
            (ShortcutMod::Alt, true) => "Option",
            (ShortcutMod::Alt, false) => "Alt",
        });
    }
    if !key.is_empty() {
        parts.push(key);
    }
    parts.join(" ")
}

/// Platform Enter key label without relying on the missing `⏎` glyph.
pub fn shortcut_enter() -> &'static str {
    if cfg!(target_os = "macos") { "Return" } else { "Enter" }
}

/// Resolved geometry and colors shared by `segmented.rs` and `settings.rs::choice_group`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SegmentedStyle {
    pub outer_radius: f32,
    pub inner_radius: f32,
    pub active_bg: u32,
    pub active_fg: u32,
    pub track_bg: u32,
}

pub fn segmented_style(d: &ResolvedDesign) -> SegmentedStyle {
    let pill_outer = if d.radius_scale == 0.0 { 0. } else { CTRL_H / 2. };
    let pill_inner = if d.radius_scale == 0.0 { 0. } else { SEG_INNER_H / 2. };
    let (outer_radius, inner_radius, use_violet) = match d.families.navcontrols {
        Variant::Current => (pill_outer, pill_inner, false),
        Variant::A => (pill_outer, pill_inner, true),
        Variant::C => (d.radii.ctrl, (d.radii.ctrl - 4.).max(0.), false),
        Variant::B | Variant::D => (d.radii.ctrl, (d.radii.ctrl - 4.).max(0.), true),
    };
    let (active_bg, active_fg) = if use_violet {
        (theme::accent(), theme::on(theme::accent()))
    } else {
        (theme::text(), theme::bg())
    };
    SegmentedStyle {
        outer_radius,
        inner_radius,
        active_bg,
        active_fg,
        track_bg: theme::surface(),
    }
}

/// Returns the `1px` inset top specular catchlight sized to stay inside `corner_radius` at `1.25x`/`1.5x`.
pub fn top_specular_bar_inset(r: &ResolvedDesign, is_light: bool, corner_radius: f32) -> Div {
    let inset = if r.radius_scale == 0.0 {
        0.
    } else {
        corner_radius.clamp(8., 18.)
    };
    let color = if is_light {
        theme::with_alpha(0x000000, 0x1A)
    } else {
        theme::with_alpha(0xFFFFFF, 0x32)
    };
    div()
        .absolute()
        .top_0()
        .left(u(inset))
        .right(u(inset))
        .h(gpui::px(1.))
        .bg(color)
}

/// Applies the edge-style hairline for neutral structural containers (never opaque colored curves in `V1`–`V4`).
/// Applies `.shadow_sm()` under `V4 ElevatedDot`; floating overlays already carrying `.shadow_lg()`/`.shadow_md()`
/// should call `apply_overlay_rim_stateful` so their stronger shadow is preserved.
pub fn apply_surface_rim<E: Styled + ParentElement>(d: E, r: &ResolvedDesign, corner_radius: f32) -> E {
    let d = apply_overlay_rim_stateful(d, r);
    match r.edge_style {
        EdgeStyle::ElevatedDot => d.shadow_sm(),
        EdgeStyle::TopSpecular => d
            .relative()
            .child(top_specular_bar_inset(r, theme::is_light(), corner_radius)),
        _ => d,
    }
}

/// Applies the edge-style hairline for stateful overlays (`modal_shell`, `drawer_shell`, `toast`, `tooltip_box`).
/// Intentionally border-only under `V4 ElevatedDot` so callers' `.shadow_lg()`/`.shadow_md()` are not downgraded.
pub fn apply_overlay_rim_stateful<E: Styled>(el: E, r: &ResolvedDesign) -> E {
    match r.edge_style {
        EdgeStyle::PureWash => el.border_1().border_color(theme::rim()),
        EdgeStyle::NeutralHairline => el.border_1().border_color(rgb(theme::line())),
        EdgeStyle::SolidFill => el,
        EdgeStyle::ElevatedDot => el.border_1().border_color(theme::rim()),
        EdgeStyle::SoftGlowRim => el.border_1().border_color(theme::with_alpha(
            theme::accent(),
            (r.max_accent_border_alpha * 255.).round() as u8,
        )),
        // Neutral `rim_strong()` outer rim without shifting height by 1px; `apply_surface_rim` adds the inner top catchlight.
        EdgeStyle::TopSpecular => el.border_1().border_color(theme::rim_strong()),
    }
}

/// Returns the structural control border color honoring `V2` neutral hairlines and `V5` capped accent rims.
pub(crate) fn control_border_color(r: &ResolvedDesign) -> gpui::Rgba {
    match r.edge_style {
        EdgeStyle::NeutralHairline => rgb(theme::line()),
        EdgeStyle::SoftGlowRim => theme::with_alpha(
            theme::accent(),
            (r.max_accent_border_alpha * 255.).round() as u8,
        ),
        EdgeStyle::TopSpecular => theme::rim_strong(),
        _ => theme::rim(),
    }
}

/// Height of context menu rows (`#16`: `Current` 34px, `A/B` 30px, `C/D` 28px).
pub fn context_item_height(r: &ResolvedDesign) -> f32 {
    match r.families.modals {
        Variant::Current => 34.,
        Variant::A | Variant::B => 30.,
        Variant::C | Variant::D => CONTEXT_ITEM_H,
    }
}

/// Whether modal headers show the clickable `Esc` keycap (`#16 A/D`, matching PDF p.9).
pub fn modal_uses_esc_cap(r: &ResolvedDesign) -> bool {
    matches!(r.families.modals, Variant::A | Variant::D)
}

/// Applies `ControlState` modifiers for neutral row containers (sets hover/active wash fills).
fn apply_state<E: Styled>(el: E, state: ControlState, r: &ResolvedDesign) -> E {
    match state {
        ControlState::Normal => el.cursor_pointer(),
        ControlState::Hover => el.cursor_pointer().bg(rgb(theme::hover())),
        ControlState::Active => el.cursor_pointer().bg(theme::wash_rgba(theme::accent())),
        ControlState::Disabled => el.opacity(0.45).cursor_default(),
        ControlState::FocusVisible => apply_focus_rim(el, r),
    }
}

/// Applies `ControlState` without overwriting semantic fills (`Primary`, `Danger`, checked `checkbox`/`radio`).
fn apply_state_preserving_fill<E: Styled>(el: E, state: ControlState, r: &ResolvedDesign) -> E {
    match state {
        ControlState::Normal | ControlState::Hover | ControlState::Active => el.cursor_pointer(),
        ControlState::Disabled => el.opacity(0.45).cursor_default(),
        ControlState::FocusVisible => apply_focus_rim(el, r),
    }
}

fn apply_focus_rim<E: Styled>(el: E, r: &ResolvedDesign) -> E {
    el.cursor_pointer()
        .border_1()
        .border_color(if r.allows_colored_outer_ring {
            theme::with_alpha(theme::accent(), (r.max_accent_border_alpha * 255.).round() as u8)
        } else {
            theme::rim_strong()
        })
}

pub(crate) fn button_radius(r: &ResolvedDesign, h: f32) -> f32 {
    match r.families.buttons {
        Variant::Current | Variant::A => {
            if r.radius_scale == 0.0 { 0.0 } else { h / 2. }
        }
        Variant::C => r.radii.ctrl,
        Variant::B | Variant::D => r.radii.btn,
    }
}

pub fn hover_solid(fill: u32, fg: u32) -> u32 {
    // Prefer brightening dark fills and darkening light fills (12%, or gentler 8% to keep WCAG >= 4.5:1).
    if theme::luminance(fill) < 0.2 {
        for step in [0.12, 0.08] {
            let up = theme::lighten(fill, step);
            if theme::contrast_ratio(fg, up) >= 4.5 {
                return up;
            }
        }
        theme::darken(fill, 0.12)
    } else {
        for step in [0.12, 0.08] {
            let down = theme::darken(fill, step);
            if theme::contrast_ratio(fg, down) >= 4.5 {
                return down;
            }
        }
        theme::lighten(fill, 0.12)
    }
}

/// Subtle tonal step for borderless `V3 SolidFill` controls so they read cleanly on both `bg()` and `panel_bg()`.
pub(crate) fn solid_fill_control_bg() -> gpui::Rgba {
    if theme::is_light() {
        theme::with_alpha(theme::text(), 0x10)
    } else {
        theme::with_alpha(theme::text(), 0x13)
    }
}

/// Shared `#10 C` cover bottom gradient scrim (overlapping bottom-anchored layers, zero seam).
pub fn cover_scrim_overlay() -> Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(gpui::relative(0.58))
        .bg(gpui::linear_gradient(
            180.,
            gpui::linear_color_stop(gpui::rgba(0x00000000), 0.),
            gpui::linear_color_stop(gpui::rgba(0x000000B0), 1.),
        ))
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(gpui::relative(0.72))
                .bg(gpui::linear_gradient(
                    180.,
                    gpui::linear_color_stop(gpui::rgba(0x00000000), 0.),
                    gpui::linear_color_stop(gpui::rgba(0x000000E8), 1.),
                )),
        )
}

/// High-contrast warm-white text token over dark cover scrims.
pub const COVER_SCRIM_TEXT: u32 = 0xFAF7F2;

fn button_colors(tone: ButtonTone, r: &ResolvedDesign) -> (gpui::Rgba, gpui::Rgba, u32, FontWeight) {
    match tone {
        ButtonTone::Primary => {
            let fill = theme::accent();
            let fg = theme::on(fill);
            (rgb(fill), rgb(hover_solid(fill, fg)), fg, FontWeight::SEMIBOLD)
        }
        ButtonTone::AccentText => {
            // Opaque wash avoids double-alpha stacking inside active tinted rows/cards.
            let fill = theme::wash();
            let fg = theme::accent_text();
            (rgb(fill), rgb(hover_solid(fill, fg)), fg, FontWeight::MEDIUM)
        }
        ButtonTone::Secondary => (
            if r.edge_style == EdgeStyle::SolidFill {
                solid_fill_control_bg()
            } else {
                rgb(theme::surface())
            },
            rgb(theme::hover()),
            theme::body(),
            FontWeight::NORMAL,
        ),
        ButtonTone::Ghost => (
            theme::with_alpha(theme::surface(), 0x00),
            rgb(theme::hover()),
            theme::muted(),
            FontWeight::NORMAL,
        ),
        ButtonTone::Danger if r.families.buttons == Variant::Current => (
            // Legacy `#05 Current`: idle Danger stays neutral grey and hovers accent-tinted.
            rgb(theme::surface()),
            rgb(theme::wash()),
            theme::body(),
            FontWeight::NORMAL,
        ),
        ButtonTone::Danger if r.families.buttons == Variant::B => {
            // `#05 B`: crisp 6px solid red Danger button (distinct from `D` wash Danger).
            let fill = theme::danger();
            let fg = theme::on(fill);
            (rgb(fill), rgb(hover_solid(fill, fg)), fg, FontWeight::MEDIUM)
        }
        ButtonTone::Danger => {
            let fill = theme::danger_wash();
            let fg = theme::danger_text();
            (rgb(fill), rgb(hover_solid(fill, fg)), fg, FontWeight::MEDIUM)
        }
        ButtonTone::DangerSolid if r.families.buttons == Variant::B => {
            // `#05 B`: keep 2nd-step `Confirm?` visually distinct from solid red idle `Danger`.
            let fill = theme::danger();
            let fg = theme::on(fill);
            let armed = hover_solid(fill, fg);
            (rgb(armed), rgb(hover_solid(armed, fg)), fg, FontWeight::SEMIBOLD)
        }
        ButtonTone::DangerSolid => {
            let fill = theme::danger();
            let fg = theme::on(fill);
            (rgb(fill), rgb(hover_solid(fill, fg)), fg, FontWeight::SEMIBOLD)
        }
    }
}

/// Full-width `#4` header bar honoring all 5 `Headers` variants:
/// - `Current`: 28px ALL-CAPS + inline mono note (no bottom rule)
/// - `A`: 28px + bottom rule + inline note & count pill
/// - `B`: 28px + stacked subtitle (no bottom rule)
/// - `C`: 22px compact inline header (no bottom rule)
/// - `D`: 28px + stacked subtitle + inline right actions + count pill + bottom rule
pub fn page_header_bar(
    title: &str,
    pill_badge: Option<(SharedString, StatusTone)>,
    subtitle: Option<SharedString>,
    actions: Vec<AnyElement>,
) -> Div {
    page_header_bar_with(&design::resolved(), title, pill_badge, subtitle, actions)
}

/// Page header bar with an optional leading control (e.g. back chevron button) aligned to the header row.
pub fn page_header_bar_leading(
    leading: Option<AnyElement>,
    title: &str,
    pill_badge: Option<(SharedString, StatusTone)>,
    subtitle: Option<SharedString>,
    actions: Vec<AnyElement>,
) -> Div {
    page_header_bar_with_leading(&design::resolved(), leading, title, pill_badge, subtitle, actions)
}

pub fn page_header_bar_with(
    r: &ResolvedDesign,
    title: &str,
    pill_badge: Option<(SharedString, StatusTone)>,
    subtitle: Option<SharedString>,
    actions: Vec<AnyElement>,
) -> Div {
    page_header_bar_with_leading(r, None, title, pill_badge, subtitle, actions)
}

fn page_header_bar_with_leading(
    r: &ResolvedDesign,
    leading: Option<AnyElement>,
    title: &str,
    pill_badge: Option<(SharedString, StatusTone)>,
    subtitle: Option<SharedString>,
    actions: Vec<AnyElement>,
) -> Div {
    let v = r.families.headers;
    let inline_b2 = v == Variant::D;
    let show_rule = matches!(v, Variant::A | Variant::D);
    let stacked = v == Variant::B;
    let compact = v == Variant::C;
    let sub = subtitle.filter(|s| !s.is_empty());
    let title_el = div()
        .flex_none()
        .font_family(fonts::display())
        .font_weight(FontWeight::EXTRA_BOLD)
        .text_size(u(if compact { 22. } else { 28. }))
        .line_height(u(if compact { 24. } else { 30. }))
        .child(title.to_uppercase());
    let left = if inline_b2 {
        // Locked D5 #1 Var B2: inline baseline, bundled IBM Plex Sans 13px Medium, zero pill boxes, `•` separator.
        // Keep `pill_badge • sub` together in one `meta_row` so wrapping never orphans a leading `•`.
        let mut row = div()
            .flex_1()
            .min_w(u(120.))
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap_x(u(12.))
            .gap_y(u(2.))
            .child(title_el);
        let has_pill = pill_badge.is_some();
        let has_sub = sub.is_some();
        if has_pill || has_sub {
            let mut meta_row = div()
                .min_w_0()
                .max_w_full()
                .flex()
                .items_baseline()
                .gap(u(6.))
                .font_family(fonts::sans())
                .font_weight(FontWeight::MEDIUM)
                .text_size(u(13.));
            if let Some((label, tone)) = pill_badge {
                let color = match tone {
                    StatusTone::Warn => theme::warning(),
                    StatusTone::Danger => theme::danger_text(),
                    StatusTone::Ok => theme::success(),
                    StatusTone::Info => theme::info(),
                    StatusTone::Accent => theme::accent_text(),
                    StatusTone::Neutral => theme::muted(),
                };
                meta_row = meta_row.child(div().flex_none().text_color(rgb(color)).child(label));
            }
            if let Some(s) = sub {
                if has_pill {
                    meta_row = meta_row.child(div().flex_none().text_color(rgb(theme::faint())).child("•"));
                }
                meta_row = meta_row.child(div().min_w_0().truncate().text_color(rgb(theme::muted())).child(s));
            }
            row = row.child(meta_row);
        }
        row
    } else if stacked {
        div()
            .flex_1()
            .min_w(u(120.))
            .flex()
            .flex_col()
            .gap(u(3.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(10.))
                    .child(title_el)
                    .when_some(pill_badge, |d, (label, tone)| d.child(status_pill(label, tone))),
            )
            .when_some(sub, |d, s| {
                d.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(fonts::mono())
                        .text_size(u(12.))
                        .text_color(rgb(theme::muted()))
                        .child(s),
                )
            })
    } else {
        div()
            .flex_1()
            .min_w(u(120.))
            .flex()
            .flex_wrap()
            .items_end()
            .gap(u(if compact { 8. } else { 12. }))
            .child(title_el)
            .when_some(pill_badge, |d, (label, tone)| {
                d.child(div().pb(u(if compact { 1. } else { 4. })).child(status_pill(label, tone)))
            })
            .when_some(sub, |d, s| {
                d.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .pb(u(if compact { 1. } else { 5. }))
                        .font_family(fonts::mono())
                        .text_size(u(if compact { 11.5 } else { 12.5 }))
                        .text_color(rgb(if v == Variant::A { theme::muted() } else { theme::faint() }))
                        .child(s),
                )
            })
    };
    div()
        .w_full()
        .min_w_0()
        .pb(u(if show_rule { 12. } else if compact { 2. } else { 4. }))
        .when(show_rule, |d| d.border_b_1().border_color(rgb(theme::rule())))
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(u(if compact { 8. } else { 12. }))
        .child(match leading {
            Some(el) => div().flex_1().min_w(u(120.)).flex().items_center().gap(u(10.)).child(el).child(left).into_any_element(),
            None => left.into_any_element(),
        })
        .when(!actions.is_empty(), |d| {
            d.child(
                div()
                    .flex_none()
                    .max_w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(6.))
                    .children(actions),
            )
        })
}

/// Uppercase monospace section heading with an optional trailing count pill (`#4 D`).
pub fn section_label(title: impl Into<SharedString>, count: Option<usize>) -> Div {
    let r = design::resolved();
    let label = title.into().to_uppercase();
    div()
        .flex()
        .items_center()
        .gap(u(8.))
        .min_w_0()
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_family(fonts::mono())
                .text_size(u(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(theme::muted()))
                .child(label),
        )
        .when_some(count, |d, n| {
            d.child(if matches!(r.families.headers, Variant::A | Variant::D) {
                div()
                    .flex_none()
                    .px(u(6.))
                    .py(u(1.))
                    .rounded(u(r.inline_count_pill_radius))
                    .bg(rgb(theme::surface()))
                    .font_family(fonts::mono())
                    .text_size(u(10.5))
                    .text_color(rgb(theme::accent_text()))
                    .child(n.to_string())
            } else {
                div()
                    .flex_none()
                    .font_family(fonts::mono())
                    .text_size(u(11.))
                    .text_color(rgb(theme::faint()))
                    .child(n.to_string())
            })
        })
}

/// Rounded numeric counter pill (`#1 D`: inline numeric counts stay `R_PILL` unless `radius_scale == 0`).
pub fn badge_count(text: impl Into<SharedString>, accent: bool) -> Div {
    let r = design::resolved();
    let (bg, fg) = if accent {
        (theme::accent(), theme::on(theme::accent()))
    } else {
        (theme::hover(), theme::text())
    };
    div()
        .flex_none()
        .max_w_full()
        .px(u(8.))
        .py(u(2.))
        .rounded(u(r.inline_count_pill_radius))
        .bg(rgb(bg))
        .font_family(fonts::mono())
        .text_size(u(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(fg))
        .child(div().min_w_0().truncate().child(text.into()))
}

/// Semantic `4px`-rounded status pill (`#1 D`: `Saved`, `Retry`, `Error`, `Info`, `18+`, `Trusted`).
pub fn status_pill(label: impl Into<SharedString>, tone: StatusTone) -> Div {
    let r = design::resolved();
    let (bg, fg) = match tone {
        StatusTone::Neutral => (rgb(theme::hover()), theme::body()),
        StatusTone::Accent => (rgb(theme::wash()), theme::accent_text()),
        StatusTone::Ok => (rgb(theme::success_wash()), theme::success()),
        StatusTone::Warn => (rgb(theme::warning_wash()), theme::warning()),
        StatusTone::Danger => (rgb(theme::danger_wash()), theme::danger_text()),
        StatusTone::Info => (rgb(theme::info_wash()), theme::info()),
    };
    div()
        .flex_none()
        .max_w_full()
        .px(u(6.))
        .py(u(2.))
        .rounded(u(r.status_badge_radius))
        .bg(bg)
        .font_family(fonts::mono())
        .text_size(u(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(fg))
        .child(div().min_w_0().truncate().child(label.into()))
}

/// Thin `3px` progress bar (`frac` clamped safely to `0.0..=1.0`; `NaN`/`Inf` render empty).
pub fn progress_bar(frac: f32, color: u32) -> Div {
    let r = design::resolved();
    let pct = if frac.is_finite() { frac.clamp(0., 1.) } else { 0. };
    let radius = if r.radius_scale == 0.0 { 0.0 } else { 2.0 };
    div()
        .w_full()
        .h(u(r.row_progress_px))
        .rounded(u(radius))
        .bg(rgb(theme::hover()))
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(gpui::relative(pct))
                .when(pct > 0., |d| d.min_w(u(3.)))
                .bg(rgb(color)),
        )
}

/// Applies the `#13 D` `2px` left status rail (and subtle red wash tint for `Failed` rows)
/// using an absolute overlay bar so the row's bottom divider `border_color` is never overwritten.
pub fn apply_row_rail(el: Stateful<Div>, rail: RowRail, r: &ResolvedDesign) -> Stateful<Div> {
    if !r.row_status_rail {
        return el.when(rail == RowRail::Failed, |d| d.bg(rgb(theme::danger_wash())));
    }
    let color = match rail {
        RowRail::None => return el,
        RowRail::Unread | RowRail::Active => rgb(theme::accent()),
        RowRail::Saved => rgb(theme::success()),
        RowRail::Failed => rgb(theme::danger()),
    };
    el.relative()
        .when(rail == RowRail::Failed, |d| d.bg(rgb(theme::danger_wash())))
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .w(u(2.))
                .bg(color),
        )
}

/// Cover art width inside `series_card_frame`, matching its density-scaled padding and `Variant::D` border.
pub fn series_card_cover_w(card_w: f32, r: &ResolvedDesign) -> f32 {
    let framed = matches!(r.families.cards, Variant::B | Variant::D);
    let pad = if framed { (6. * r.density_pad_scale).round() } else { 0. };
    let border = if r.families.cards == Variant::D && r.edge_style != EdgeStyle::SolidFill { 2. } else { 0. };
    (card_w - 2. * pad - border).max(40.)
}

/// Framed `#10 D` series cover card container (`B` borderless tonal frame, `D` rimmed frame, unframed for `Current`/`A`/`C`).
pub fn series_card_frame(id: impl Into<ElementId>, r: &ResolvedDesign) -> Stateful<Div> {
    let pad = (6. * r.density_pad_scale).round();
    let gap = (6. * r.density_pad_scale).round();
    let base = div().id(id).flex().flex_col();
    match r.families.cards {
        Variant::D => apply_surface_rim(
            base.p(u(pad))
                .rounded(u(r.radii.card))
                .bg(rgb(theme::surface()))
                .gap(u(gap)),
            r,
            r.radii.card,
        ),
        Variant::B => base
            .p(u(pad))
            .rounded(u(r.radii.card))
            .bg(rgb(theme::surface()))
            .gap(u(gap)),
        _ => base.gap(u((8. * r.density_pad_scale).round())),
    }
}

/// Horizontal Continue Reading card container matching `#10 D`.
pub fn continue_card_frame(id: impl Into<ElementId>, r: &ResolvedDesign) -> Stateful<Div> {
    let pad = (10. * r.density_pad_scale).round();
    let gap = (12. * r.density_pad_scale).round();
    apply_surface_rim(
        div()
            .id(id)
            .flex_none()
            .flex()
            .gap(u(gap))
            .p(u(pad))
            .overflow_hidden()
            .rounded(u(r.radii.card))
            .bg(rgb(theme::surface())),
        r,
        r.radii.card,
    )
}

/// Single `#17 D` editorial KPI cell inside a hairline-divided metrics strip.
pub fn kpi_cell(
    label: &'static str,
    value: impl Into<SharedString>,
    sub: impl Into<SharedString>,
    delta: Option<(SharedString, StatusTone)>,
    accent_value: bool,
) -> Div {
    let r = design::resolved();
    kpi_cell_with(&r, label, value, sub, delta, accent_value)
}

fn kpi_cell_with(
    r: &ResolvedDesign,
    label: &'static str,
    value: impl Into<SharedString>,
    sub: impl Into<SharedString>,
    delta: Option<(SharedString, StatusTone)>,
    accent_value: bool,
) -> Div {
    let val_text: SharedString = value.into();
    let sub_text: SharedString = sub.into();
    if r.families.stats == Variant::C {
        let tip_full = if sub_text.is_empty() {
            val_text.clone()
        } else {
            SharedString::from(format!("{val_text} · {sub_text}"))
        };
        let cell = div()
            .flex_none()
            .max_w_full()
            .px(u(12.))
            .py(u(6.))
            .rounded(u(r.inline_count_pill_radius))
            .bg(rgb(theme::bg()))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(6.))
            .child(
                div()
                    .id(SharedString::from(format!("kpi-val-{label}")))
                    .min_w_0()
                    .max_w_full()
                    .truncate()
                    .font_family(fonts::mono())
                    .text_size(u(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(if accent_value { theme::accent_text() } else { theme::text() }))
                    .tooltip({
                        let t = tip_full.clone();
                        move |_, cx| cx.new(|_| crate::Tip(t.clone())).into()
                    })
                    .child(val_text),
            )
            .child(
                div()
                    .id(SharedString::from(format!("kpi-lbl-{label}")))
                    .min_w_0()
                    .max_w_full()
                    .truncate()
                    .font_family(fonts::mono())
                    .text_size(u(10.5))
                    .text_color(rgb(theme::muted()))
                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip_full.clone())).into())
                    .child(label.to_lowercase()),
            )
            .when_some(delta, |d, (tag, tone)| d.child(status_pill(tag, tone)));
        return apply_surface_rim(cell, r, r.radii.pill);
    }
    let editorial = matches!(r.families.stats, Variant::B | Variant::D);
    let label_above = r.families.stats == Variant::A;
    let show_delta_pill = matches!(r.families.stats, Variant::A | Variant::D);
    let val_sz = if r.families.stats == Variant::D { 24. } else { 28. };
    let val_lh = if r.families.stats == Variant::D { 26. } else { 30. };
    let lbl_el = div()
        .id(SharedString::from(format!("kpi-lbl-{label}")))
        .min_w_0()
        .max_w_full()
        .truncate()
        .font_family(fonts::mono())
        .text_size(u(10.5))
        .text_color(rgb(theme::muted()))
        .tooltip(move |_, cx| cx.new(|_| crate::Tip(label.into())).into())
        .child(label);
    let val_row = div()
        .min_w_0()
        .max_w_full()
        .min_h(u(val_lh))
        .flex()
        .flex_wrap()
        .items_baseline()
        .gap(u(6.))
        .overflow_hidden()
        .child(
            div()
                .id(SharedString::from(format!("kpi-val-{label}")))
                .flex_none()
                .font_family(fonts::display())
                .text_size(u(val_sz))
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(u(val_lh))
                .text_color(rgb(if accent_value { theme::accent_text() } else { theme::text() }))
                .tooltip({
                    let t = val_text.clone();
                    move |_, cx| cx.new(|_| crate::Tip(t.clone())).into()
                })
                .child(val_text),
        )
        .when_some(delta.filter(|_| show_delta_pill), |d, (tag, tone)| {
            let full_tip = SharedString::from(format!("{tag}"));
            d.child(
                div()
                    .id(SharedString::from(format!("kpi-delta-{label}")))
                    .min_w_0()
                    .truncate()
                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(full_tip.clone())).into())
                    .child(status_pill(tag, tone)),
            )
        });
    let base = div()
        .flex_1()
        .min_w(u(124.))
        .max_w_full()
        .flex()
        .flex_col()
        .gap(u(3.));
    let inner = if label_above {
        base.child(lbl_el).child(val_row)
    } else {
        base.child(val_row).child(lbl_el)
    }
    .child(
        div()
            .id(SharedString::from(format!("kpi-sub-{label}")))
            .min_w_0()
            .max_w_full()
            .truncate()
            .text_size(u(11.5))
            .text_color(rgb(theme::faint()))
            .tooltip({
                let t = sub_text.clone();
                move |_, cx| cx.new(|_| crate::Tip(t.clone())).into()
            })
            .child(sub_text),
    );
    if editorial {
        inner.px(u(12.)).py(u(if r.families.stats == Variant::D { 4. } else { 8. }))
    } else {
        apply_surface_rim(
            inner.p(u(14.)).rounded(u(r.radii.card)).bg(rgb(theme::surface())),
            r,
            r.radii.card,
        )
    }
}

/// Hairline-divided container wrapping a row of `#17 D` editorial KPI cells (or compact pills for `C`).
#[cfg(test)]
pub fn kpi_strip(cells: Vec<Div>) -> Div {
    let r = design::resolved();
    kpi_strip_with(&r, cells, 0)
}

/// Column-aware KPI strip that renders balanced rows (e.g. `6`, `3×2`, `2×3`) with dividers only between siblings.
pub fn kpi_strip_cols(cells: Vec<Div>, cols: usize) -> Div {
    let r = design::resolved();
    kpi_strip_with(&r, cells, cols)
}

fn kpi_strip_with(r: &ResolvedDesign, cells: Vec<Div>, cols: usize) -> Div {
    if r.families.stats == Variant::C {
        return apply_surface_rim(
            div()
                .w_full()
                .px(u(10.))
                .py(u(8.))
                .rounded(u(r.radii.card))
                .bg(rgb(theme::surface()))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(u(8.))
                .children(cells),
            r,
            r.radii.card,
        );
    }
    if matches!(r.families.stats, Variant::B | Variant::D) {
        let content = if cols > 0 && cols < cells.len() {
            let mut outer = div().w_full().flex().flex_col().gap(u(8.));
            let mut iter = cells.into_iter().peekable();
            let mut row_ix = 0usize;
            while iter.peek().is_some() {
                let mut row_cells = Vec::with_capacity(cols);
                for _ in 0..cols {
                    if let Some(c) = iter.next() {
                        row_cells.push(c);
                    }
                }
                let last_idx = row_cells.len().saturating_sub(1);
                let row = div()
                    .w_full()
                    .when(row_ix > 0, |d| d.pt(u(8.)).border_t_1().border_color(rgb(theme::rule())))
                    .flex()
                    .items_stretch()
                    .gap(u(4.))
                    .children(row_cells.into_iter().enumerate().map(|(ci, cell)| {
                        cell.when(ci < last_idx, |d| d.border_r_1().border_color(rgb(theme::rule())))
                    }));
                outer = outer.child(row);
                row_ix += 1;
            }
            outer
        } else {
            let last_idx = cells.len().saturating_sub(1);
            div()
                .w_full()
                .flex()
                .items_stretch()
                .gap(u(4.))
                .children(cells.into_iter().enumerate().map(|(ci, cell)| {
                    cell.when(ci < last_idx, |d| d.border_r_1().border_color(rgb(theme::rule())))
                }))
        };
        let card = div()
            .w_full()
            .p(u(if r.families.stats == Variant::D { 8. } else { 10. }))
            .rounded(u(r.radii.card))
            .bg(rgb(theme::surface()))
            .child(div().w_full().overflow_hidden().child(content));
        return if r.families.stats == Variant::D {
            apply_surface_rim(card, r, r.radii.card)
        } else {
            card
        };
    }
    if cols > 0 && cols < cells.len() {
        let mut outer = div().w_full().flex().flex_col().gap(u(12.));
        let mut iter = cells.into_iter().peekable();
        while iter.peek().is_some() {
            let mut row_cells = Vec::with_capacity(cols);
            for _ in 0..cols {
                if let Some(c) = iter.next() {
                    row_cells.push(c);
                }
            }
            outer = outer.child(div().w_full().flex().items_stretch().gap(u(12.)).children(row_cells));
        }
        return outer;
    }
    div().w_full().flex().flex_wrap().gap(u(12.)).children(cells)
}

/// `#20` extension / source card or row frame honoring `families.extensions` (`Current`/`A`/`B`/`C`/`D`) and `V1`–`V6` rim grammar.
pub fn extension_row_shell(has_update: bool, r: &ResolvedDesign) -> Div {
    let variant = r.families.extensions;
    let bg = if has_update {
        theme::wash_rgba(theme::accent())
    } else if variant == Variant::C {
        theme::with_alpha(theme::bg(), 0x00)
    } else {
        rgb(theme::surface())
    };
    match variant {
        Variant::C => div()
            .px(u(10.))
            .py(u(5.))
            .bg(bg)
            .border_b_1()
            .border_color(rgb(theme::rule())),
        Variant::D => apply_surface_rim(
            div()
                .px(u(10.))
                .py(u(6.))
                .rounded(u(r.radii.btn))
                .bg(bg),
            r,
            r.radii.btn,
        ),
        Variant::A => apply_surface_rim(
            div()
                .px(u(12.))
                .py(u(10.))
                .rounded(u(r.radii.card))
                .bg(bg),
            r,
            r.radii.card,
        ),
        Variant::Current | Variant::B => apply_surface_rim(
            div()
                .p(u(12.))
                .rounded(u(r.radii.card))
                .bg(bg),
            r,
            r.radii.card,
        ),
    }
}

/// Tiny `6px` health/latency indicator dot supporting `Unknown`, `Ok`, `Warn`, and `Fail` states.
pub fn health_dot_state(health: &crate::registry::SourceHealth) -> Div {
    let r = design::resolved();
    let color = match health {
        crate::registry::SourceHealth::Unknown => theme::faint(),
        crate::registry::SourceHealth::Ok { .. } => theme::success(),
        crate::registry::SourceHealth::Warn { .. } => theme::warning(),
        crate::registry::SourceHealth::Fail { .. } => theme::danger(),
    };
    div()
        .flex_none()
        .size(u(6.))
        .rounded(u(r.radii.pill))
        .bg(rgb(color))
}

/// Human-readable tooltip explaining a source/extension health dot state.
pub fn health_tooltip(health: &crate::registry::SourceHealth) -> String {
    match health {
        crate::registry::SourceHealth::Unknown => "Health not checked yet".into(),
        crate::registry::SourceHealth::Ok { ms } => format!("OK · {ms} ms"),
        crate::registry::SourceHealth::Warn { ms, kind, detail } => {
            if detail.is_empty() {
                format!("{} · {ms} ms", kind.pill_label())
            } else {
                format!("{} · {ms} ms — {detail}", kind.pill_label())
            }
        }
        crate::registry::SourceHealth::Fail { kind, detail } => {
            if detail.is_empty() {
                kind.pill_label().into()
            } else {
                format!("{} — {detail}", kind.pill_label())
            }
        }
    }
}

/// Structured `#21 D` tracker metric pill (`Status`, `48 / 120`, `8.5 / 10`).
pub fn tracker_metric_cell(label: impl Into<SharedString>, tone: StatusTone) -> Div {
    let r = design::resolved();
    let (bg, fg) = match tone {
        StatusTone::Neutral => (theme::surface(), theme::body()),
        StatusTone::Accent => (theme::wash(), theme::accent_text()),
        StatusTone::Ok => (theme::success_wash(), theme::success()),
        StatusTone::Warn => (theme::warning_wash(), theme::warning()),
        StatusTone::Danger => (theme::danger_wash(), theme::danger_text()),
        StatusTone::Info => (theme::info_wash(), theme::info()),
    };
    div()
        .flex_none()
        .max_w_full()
        .px(u(8.))
        .py(u(3.))
        .rounded(u(r.radii.ctrl))
        .bg(rgb(bg))
        .font_family(fonts::mono())
        .text_size(u(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(fg))
        .child(div().min_w_0().truncate().child(label.into()))
}

/// Calm `#22 D` App Lock card container (`12px`, `panel_bg()`, neutral `V1` rim).
pub fn app_lock_card(r: &ResolvedDesign) -> Div {
    apply_overlay_rim_stateful(
        div()
            .relative()
            .w(u(420.))
            .max_w_full()
            .p(u(28.))
            .rounded(u(r.radii.card))
            .bg(rgb(theme::panel_bg()))
            .shadow_lg()
            .overflow_hidden()
            .flex()
            .flex_col()
            .items_center()
            .gap(u(16.)),
        r,
    )
    .when(r.edge_style == EdgeStyle::TopSpecular, |d| {
        d.child(top_specular_bar_inset(r, theme::is_light(), r.radii.card))
    })
}

/// One-shot command button (`34px` header/toolbar height, crisp `6px` in default `#5 D`).
pub fn action_button(id: impl Into<ElementId>, label: impl Into<SharedString>, tone: ButtonTone) -> Stateful<Div> {
    button_sized(id, label, tone, CTRL_H, 14., 13., ControlState::Normal)
}

/// Compact one-shot button (`28px`, used inside dense cards and the 440px Series panel).
pub fn action_button_compact(id: impl Into<ElementId>, label: impl Into<SharedString>, tone: ButtonTone) -> Stateful<Div> {
    button_sized(id, label, tone, BTN_H, 11., 12., ControlState::Normal)
}

/// Two-step destructive confirm button (neutral `Secondary` when idle, solid red `DangerSolid` when armed).
pub fn confirm_button(
    id: impl Into<ElementId>,
    idle_label: impl Into<SharedString>,
    confirm_label: impl Into<SharedString>,
    armed: bool,
) -> Stateful<Div> {
    let label = if armed { confirm_label.into() } else { idle_label.into() };
    let tone = if armed { ButtonTone::DangerSolid } else { ButtonTone::Secondary };
    button_sized(id, label, tone, CTRL_H, 14., 13., ControlState::Normal)
}

/// Compact two-step destructive confirm button (`28px`).
pub fn confirm_button_compact(
    id: impl Into<ElementId>,
    idle_label: impl Into<SharedString>,
    confirm_label: impl Into<SharedString>,
    armed: bool,
) -> Stateful<Div> {
    let label = if armed { confirm_label.into() } else { idle_label.into() };
    let tone = if armed { ButtonTone::DangerSolid } else { ButtonTone::Secondary };
    button_sized(id, label, tone, BTN_H, 11., 12., ControlState::Normal)
}

/// Shared disabled-state helper matching primitive opacity/cursor affordance.
pub fn disabled<E: Styled + FluentBuilder>(el: E, is_disabled: bool) -> E {
    el.when(is_disabled, |e| e.opacity(0.45).cursor_default())
}

fn button_sized(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    tone: ButtonTone,
    h: f32,
    px_pad: f32,
    font_sz: f32,
    state: ControlState,
) -> Stateful<Div> {
    let r = design::resolved();
    let rad = button_radius(&r, h);
    let legacy_danger = tone == ButtonTone::Danger && r.families.buttons == Variant::Current;
    let (bg, hover_bg, fg, weight) = button_colors(tone, &r);
    let label_str = label.into();
    let base = div()
        .id(id)
        .flex_none()
        .max_w_full()
        .h(u(h))
        .px(u(px_pad))
        .rounded(u(rad))
        .bg(bg)
        .text_color(rgb(fg))
        .font_family(fonts::sans())
        .text_size(u(font_sz))
        .font_weight(weight)
        .flex()
        .items_center()
        .justify_center()
        .gap(u(6.))
        .when((tone == ButtonTone::Secondary || legacy_danger) && r.edge_style != EdgeStyle::SolidFill, |d| {
            d.border_1().border_color(control_border_color(&r))
        })
        .when(state != ControlState::Disabled, |d| {
            d.hover(move |s| {
                let s = s.bg(hover_bg);
                if legacy_danger {
                    s.text_color(rgb(theme::accent_text()))
                } else if matches!(tone, ButtonTone::Secondary | ButtonTone::Ghost) {
                    s.text_color(rgb(theme::text()))
                } else {
                    s
                }
            })
        })
        .when(!label_str.is_empty(), |d| {
            d.child(div().min_w_0().truncate().child(label_str))
        });
    apply_state_preserving_fill(base, state, &r)
}

/// Square icon-only button (`32×32px`, `6px` radius in default `#5 D`).
pub fn icon_button(
    id: impl Into<ElementId>,
    icon_path: &'static str,
    tone: ButtonTone,
    state: ControlState,
) -> Stateful<Div> {
    icon_button_sized(id, icon_path, tone, ICON_BTN_SZ, 15., state)
}

/// Compact square icon-only button (`28×28px`).
pub fn icon_button_compact(
    id: impl Into<ElementId>,
    icon_path: &'static str,
    tone: ButtonTone,
    state: ControlState,
) -> Stateful<Div> {
    icon_button_sized(id, icon_path, tone, ICON_BTN_COMPACT_SZ, 13., state)
}

fn icon_button_sized(
    id: impl Into<ElementId>,
    icon_path: &'static str,
    tone: ButtonTone,
    size_px: f32,
    icon_px: f32,
    state: ControlState,
) -> Stateful<Div> {
    let r = design::resolved();
    let rad = button_radius(&r, size_px);
    let legacy_danger = tone == ButtonTone::Danger && r.families.buttons == Variant::Current;
    let (bg, hover_bg, fg, _) = button_colors(tone, &r);
    let btn_id: ElementId = id.into();
    let hover_grp = legacy_danger.then(|| SharedString::from(format!("ib-{btn_id:?}")));
    let base = div()
        .id(btn_id)
        .when_some(hover_grp.clone(), |d, g| d.group(g))
        .flex_none()
        .size(u(size_px))
        .rounded(u(rad))
        .bg(bg)
        .flex()
        .items_center()
        .justify_center()
        .when((tone == ButtonTone::Secondary || legacy_danger) && r.edge_style != EdgeStyle::SolidFill, |d| {
            d.border_1().border_color(control_border_color(&r))
        })
        .when(state != ControlState::Disabled, |d| d.hover(move |s| s.bg(hover_bg)))
        .child(
            gpui::svg()
                .path(icon_path)
                .flex_none()
                .size(u(icon_px))
                .text_color(rgb(fg))
                .when(state != ControlState::Disabled, |s| {
                    s.when_some(hover_grp, |s, g| s.group_hover(g, |st| st.text_color(rgb(theme::accent_text()))))
                }),
        );
    apply_state_preserving_fill(base, state, &r)
}

/// Toggleable filter chip (`30px`, borderless `V1` pill wash).
pub fn filter_chip(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    chip_sized(id, label, on, CHIP_H, 12., 12.5)
}

/// Compact filter chip (`26px`, used inside the 440px Series panel and popovers).
pub fn filter_chip_compact(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    chip_sized(id, label, on, COMPACT_H, 10., 12.)
}

/// Tri-state quick filter chip (`#7 D`: `0` off, `1` wash + check, `-1` danger wash + close, NO strikethrough).
pub fn filter_chip_tristate(id: impl Into<ElementId>, label: impl Into<SharedString>, state: i8) -> Stateful<Div> {
    let r = design::resolved();
    let rad = if r.radius_scale == 0.0 { 0.0 } else { CHIP_H / 2. };
    let (icon, fg, bg) = if state > 0 {
        (Some("icons/check.svg"), theme::accent_text(), theme::wash())
    } else if state < 0 {
        (Some("icons/close.svg"), theme::danger_text(), theme::danger_wash())
    } else {
        (None, theme::muted(), 0)
    };
    let ring_color = if state > 0 { theme::accent() } else { theme::danger() };
    div()
        .id(id)
        .flex_none()
        .max_w_full()
        .h(u(CHIP_H))
        .px(u(12.))
        .rounded(u(rad))
        .flex()
        .items_center()
        .gap(u(5.))
        .font_family(fonts::sans())
        .text_size(u(12.5))
        .cursor_pointer()
        .when(state != 0, |d| {
            d.bg(rgb(bg))
                .text_color(rgb(fg))
                .font_weight(FontWeight::MEDIUM)
                .hover(move |s| s.bg(rgb(hover_solid(bg, fg))))
                .when(r.allows_colored_outer_ring, |d| {
                    d.border_1().border_color(theme::with_alpha(
                        ring_color,
                        (r.max_accent_border_alpha * 255.).round() as u8,
                    ))
                })
        })
        .when(state == 0, |d| {
            let solid = r.edge_style == EdgeStyle::SolidFill;
            d.text_color(rgb(fg))
                .when(solid, |d| d.bg(solid_fill_control_bg()))
                .when(!solid, |d| {
                    d.border_1().border_color(control_border_color(&r))
                })
                .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
        })
        .when_some(icon, |d, path| {
            d.child(gpui::svg().path(path).flex_none().size(u(11.)).text_color(rgb(fg)))
        })
        .child(div().min_w_0().truncate().child(label.into()))
}

fn chip_sized(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    h: f32,
    px_pad: f32,
    font_sz: f32,
) -> Stateful<Div> {
    let r = design::resolved();
    let rad = if r.radius_scale == 0.0 { 0.0 } else { h / 2. };
    div()
        .id(id)
        .flex_none()
        .max_w_full()
        .h(u(h))
        .px(u(px_pad))
        .rounded(u(rad))
        .flex()
        .items_center()
        .gap(u(5.))
        .font_family(fonts::sans())
        .text_size(u(font_sz))
        .cursor_pointer()
        .when(on, |d| {
            d.bg(rgb(theme::wash()))
                .text_color(rgb(theme::accent_text()))
                .font_weight(FontWeight::MEDIUM)
                .when(r.allows_colored_outer_ring, |d| {
                    d.border_1().border_color(theme::with_alpha(
                        theme::accent(),
                        (r.max_accent_border_alpha * 255.).round() as u8,
                    ))
                })
        })
        .when(!on, |d| {
            d.text_color(rgb(theme::muted()))
                .when(r.edge_style == EdgeStyle::SolidFill, |d| {
                    d.bg(solid_fill_control_bg())
                })
                .when(r.edge_style != EdgeStyle::SolidFill, |d| {
                    d.border_1().border_color(control_border_color(&r))
                })
                .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
        })
        .child(div().min_w_0().truncate().child(label.into()))
}

/// Scope / navigation tab (`30px`, `#7 D` soft `8px` surface box + count + `2px` bottom bar).
pub fn scope_tab(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    count: Option<usize>,
    on: bool,
) -> Stateful<Div> {
    scope_tab_inner(id, None, label.into(), count, on)
}

fn scope_tab_inner(
    id: impl Into<ElementId>,
    icon_path: Option<&'static str>,
    label: SharedString,
    count: Option<usize>,
    on: bool,
) -> Stateful<Div> {
    let r = design::resolved();
    let rad = match r.families.navcontrols {
        Variant::A => r.radii.pill,
        Variant::C => 0.,
        Variant::Current | Variant::B | Variant::D => r.radii.ctrl,
    };
    let use_box = matches!(r.families.navcontrols, Variant::Current | Variant::A | Variant::D);
    let bottom_bar = r.scope_tab_bottom_bar || r.families.navcontrols == Variant::C;
    div()
        .id(id)
        .relative()
        .flex_none()
        .max_w_full()
        .h(u(CHIP_H))
        .px(u(12.))
        .rounded(u(rad))
        .flex()
        .items_center()
        .gap(u(6.))
        .font_family(fonts::sans())
        .text_size(u(12.5))
        .cursor_pointer()
        .when(on, |d| {
            d.text_color(rgb(theme::text()))
                .font_weight(FontWeight::SEMIBOLD)
                .when(use_box, |d| {
                    d.bg(rgb(if r.families.navcontrols == Variant::A {
                        theme::wash()
                    } else {
                        theme::surface()
                    }))
                })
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
        .child(div().min_w_0().truncate().child(label))
        .when_some(count, |d, n| {
            d.child(
                div()
                    .flex_none()
                    .font_family(fonts::mono())
                    .text_size(u(11.))
                    .text_color(rgb(if on { theme::accent_text() } else { theme::faint() }))
                    .child(n.to_string()),
            )
        })
        .when(on && bottom_bar, |d| {
            d.child(
                div()
                    .absolute()
                    .bottom(u(0.))
                    .left(u(10.))
                    .right(u(10.))
                    .h(u(2.))
                    .when(r.radius_scale > 0.0, |d| d.rounded_full())
                    .bg(rgb(theme::accent())),
            )
        })
}

/// Clean bottom-underline category tab for `Lab v2` Library Toolbar `A+3-R`.
/// Sits flush on the row's bottom hairline with zero box background.
pub fn scope_tab_underline(
    id: impl Into<ElementId>,
    icon_path: Option<&'static str>,
    label: impl Into<SharedString>,
    count: Option<usize>,
    on: bool,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    div()
        .id(id)
        .relative()
        .flex_none()
        .max_w_full()
        .h(u(34.))
        .px(u(9.))
        .pb(u(2.))
        .flex()
        .items_center()
        .gap(u(6.))
        .font_family(fonts::sans())
        .text_size(u(12.5))
        .cursor_pointer()
        .when(on, |d| {
            d.text_color(rgb(theme::text())).font_weight(FontWeight::SEMIBOLD)
        })
        .when(!on, |d| {
            d.text_color(rgb(theme::muted()))
                .hover(|s| s.text_color(rgb(theme::text())))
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
        .child(div().min_w_0().truncate().child(label))
        .when_some(count, |d, n| {
            d.child(
                div()
                    .flex_none()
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
                    .left(u(6.))
                    .right(u(6.))
                    .h(u(2.))
                    .bg(rgb(theme::accent())),
            )
        })
}

/// Toggle switch (`#6 A` default `36×20px` flat pill; adapts to `B` `42×24` check / `C` ON/OFF / `D` `38×22`).
pub fn toggle_switch(id: impl Into<ElementId>, on: bool, label: Option<SharedString>) -> Stateful<Div> {
    let r = design::resolved();
    let (tw, th, knob, show_check, show_state_text) = match r.families.toggles {
        Variant::B => (42., 24., 18., true, false),
        Variant::C => (SWITCH_W, SWITCH_H, 14., false, true),
        Variant::D => (38., 22., 16., true, false),
        Variant::Current | Variant::A => (SWITCH_W, SWITCH_H, 14., false, false),
    };
    let track = div()
        .flex_none()
        .w(u(tw))
        .h(u(th))
        .rounded(u(r.radii.pill))
        .flex()
        .items_center()
        .when(on, |d| d.p(u(3.)).justify_end().bg(rgb(theme::accent())))
        .when(!on, |d| {
            // 2px padding + 1px border matches the 3px inset of the borderless `on` track.
            let solid = r.edge_style == EdgeStyle::SolidFill;
            d.p(u(if solid { 3. } else { 2. }))
                .justify_start()
                .bg(if solid {
                    solid_fill_control_bg()
                } else {
                    rgb(theme::surface())
                })
                .when(!solid, |d| {
                    d.border_1().border_color(if r.edge_style == EdgeStyle::NeutralHairline {
                        rgb(theme::line())
                    } else if r.allows_colored_outer_ring {
                        control_border_color(&r)
                    } else {
                        theme::rim_strong()
                    })
                })
        })
        .child(
            div()
                .size(u(knob))
                .rounded(u(r.radii.pill))
                .bg(rgb(if on { theme::on(theme::accent()) } else { theme::muted() }))
                .flex()
                .items_center()
                .justify_center()
                .when(on && show_check, |d| {
                    d.child(
                        gpui::svg()
                            .path("icons/check.svg")
                            .size(u((knob - 5.).max(8.)))
                            .text_color(rgb(theme::accent())),
                    )
                }),
        );
    div()
        .id(id)
        .flex_none()
        .max_w_full()
        .h(u(CTRL_H))
        .px(u(8.))
        .rounded(u(r.radii.ctrl))
        .flex()
        .items_center()
        .gap(u(8.))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(theme::hover())))
        .when_some(label, |d, text| {
            d.child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(fonts::sans())
                    .text_size(u(12.5))
                    .text_color(rgb(if on { theme::text() } else { theme::muted() }))
                    .child(text),
            )
        })
        .when(show_state_text, |d| {
            d.child(
                div()
                    .flex_none()
                    .font_family(fonts::mono())
                    .text_size(u(10.5))
                    .text_color(rgb(if on { theme::accent_text() } else { theme::faint() }))
                    .child(if on { "ON" } else { "OFF" }),
            )
        })
        .child(track)
}

/// Unified `16×16` rounded checkbox (`#6 A`).
pub fn checkbox(on: bool, state: ControlState) -> Div {
    let r = design::resolved();
    let base = div()
        .flex_none()
        .size(u(16.))
        .rounded(u(r.radii.badge))
        .flex()
        .items_center()
        .justify_center()
        .when(on, |d| {
            d.bg(rgb(theme::accent())).child(
                gpui::svg()
                    .path("icons/check.svg")
                    .size(u(11.))
                    .text_color(rgb(theme::on(theme::accent()))),
            )
        })
        .when(!on, |d| {
            d.bg(if r.edge_style == EdgeStyle::SolidFill {
                theme::with_alpha(theme::text(), 0x22)
            } else {
                rgb(theme::surface())
            })
            .when(r.edge_style != EdgeStyle::SolidFill, |d| {
                    d.border_1().border_color(if r.edge_style == EdgeStyle::NeutralHairline {
                        rgb(theme::line())
                    } else if r.allows_colored_outer_ring {
                        control_border_color(&r)
                    } else {
                        theme::rim_strong()
                    })
                })
        });
    apply_state_preserving_fill(base, state, &r)
}

/// Unified `16×16` circular radio button (`#6 A`).
#[allow(dead_code)] // Consumed in L5.1.3b settings and modal pickers.
pub fn radio(on: bool, state: ControlState) -> Div {
    let r = design::resolved();
    let base = div()
        .flex_none()
        .size(u(16.))
        .rounded(u(r.radii.pill))
        .flex()
        .items_center()
        .justify_center()
        .when(on, |d| {
            d.bg(theme::wash_rgba(theme::accent()))
                .when(r.allows_colored_outer_ring, |d| {
                    d.border_1().border_color(theme::with_alpha(
                        theme::accent(),
                        (r.max_accent_border_alpha * 255.).round() as u8,
                    ))
                })
                .child(div().size(u(8.)).rounded(u(r.radii.pill)).bg(rgb(theme::accent())))
        })
        .when(!on, |d| {
            d.bg(if r.edge_style == EdgeStyle::SolidFill {
                theme::with_alpha(theme::text(), 0x22)
            } else {
                rgb(theme::surface())
            })
            .when(r.edge_style != EdgeStyle::SolidFill, |d| {
                    d.border_1().border_color(if r.edge_style == EdgeStyle::NeutralHairline {
                        rgb(theme::line())
                    } else if r.allows_colored_outer_ring {
                        control_border_color(&r)
                    } else {
                        theme::rim_strong()
                    })
                })
        });
    apply_state_preserving_fill(base, state, &r)
}

/// Clickable row pairing a unified `16×16` checkbox with a truncated label and optional sublabel.
#[allow(dead_code)] // Consumed in L5.1.3b dialogs and filter views.
pub fn checkbox_row(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    sublabel: Option<SharedString>,
    on: bool,
    state: ControlState,
) -> Stateful<Div> {
    let r = design::resolved();
    let base = div()
        .id(id)
        .w_full()
        .min_w_0()
        .px(u(8.))
        .py(u(6.))
        .rounded(u(r.radii.btn))
        .flex()
        .items_center()
        .gap(u(10.))
        .when(state != ControlState::Disabled, |d| d.hover(|s| s.bg(rgb(theme::hover()))))
        // Pass `Normal` so Disabled opacity (0.45) and Hover/Active fills aren't double-applied.
        .child(checkbox(on, ControlState::Normal))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(u(1.))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(fonts::sans())
                        .text_size(u(13.))
                        .text_color(rgb(if on { theme::text() } else { theme::body() }))
                        .child(label.into()),
                )
                .when_some(sublabel, |d, sub| {
                    d.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(u(11.5))
                            .text_color(rgb(theme::muted()))
                            .child(sub),
                    )
                }),
        );
    apply_state(base, state, &r)
}

/// Primary or outlined hero action button (honors §4D Rule 3 `hero_cta_shape`: `Crisp6px` default vs `FullPill`).
pub fn pill(id: &'static str, label: impl Into<SharedString>, primary: bool) -> Stateful<Div> {
    let r = design::resolved();
    let d = div()
        .id(id)
        .max_w_full()
        .h(u(PILL_H))
        .px(u(20.))
        .rounded(u(r.hero_cta_radius))
        .flex()
        .items_center()
        .gap_3()
        .cursor_pointer()
        .child(div().min_w_0().truncate().child(label.into()));
    if primary {
        let fill = theme::accent();
        let fg = theme::on(fill);
        let hov = hover_solid(fill, fg);
        d.bg(rgb(fill))
            .text_color(rgb(fg))
            .font_weight(FontWeight::SEMIBOLD)
            .hover(move |s| s.bg(rgb(hov)))
    } else {
        d.bg(rgb(theme::surface()))
            .when(r.edge_style != EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(control_border_color(&r))
            })
            .hover(|s| s.bg(rgb(theme::hover())))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ChevronDir {
    Down,
    Up,
    Left,
    Right,
}

/// Bundled `icons/chevron.svg` rotated cleanly (`Down` = native orientation).
pub fn chevron_icon(sz: f32, color: u32, dir: ChevronDir) -> gpui::Svg {
    let rad = match dir {
        ChevronDir::Down => 0.,
        ChevronDir::Up => std::f32::consts::PI,
        ChevronDir::Left => std::f32::consts::FRAC_PI_2,
        ChevronDir::Right => -std::f32::consts::FRAC_PI_2,
    };
    let s = gpui::svg()
        .path("icons/chevron.svg")
        .flex_none()
        .size(u(sz))
        .text_color(rgb(color));
    if rad == 0. {
        s
    } else {
        s.with_transformation(gpui::Transformation::rotate(gpui::radians(rad)))
    }
}

/// Crisp geometric minus bar (avoids Unicode fallback font mismatches).
pub fn minus_icon(sz: f32, color: u32) -> Div {
    let stroke = (sz * 0.16).max(1.25);
    div()
        .flex_none()
        .size(u(sz))
        .flex()
        .items_center()
        .justify_center()
        .child(div().w(u(sz * 0.78)).h(u(stroke)).rounded(u(stroke * 0.5)).bg(rgb(color)))
}

/// Crisp geometric plus cross (avoids Unicode fallback font mismatches).
pub fn plus_icon(sz: f32, color: u32) -> Div {
    let stroke = (sz * 0.16).max(1.25);
    let len = sz * 0.78;
    div()
        .relative()
        .flex_none()
        .size(u(sz))
        .flex()
        .items_center()
        .justify_center()
        .child(div().w(u(len)).h(u(stroke)).rounded(u(stroke * 0.5)).bg(rgb(color)))
        .child(
            div()
                .absolute()
                .w(u(stroke))
                .h(u(len))
                .rounded(u(stroke * 0.5))
                .bg(rgb(color)),
        )
}

/// Standard monospace keyboard shortcut cap (`Ctrl K`, `Esc`, etc.).
pub fn kbd(label: impl Into<SharedString>) -> Div {
    let r = design::resolved();
    let rad = if r.radius_scale == 0.0 { 0.0 } else { (5.0 * r.radius_scale).clamp(2.0, 8.0) };
    div()
        .flex_none()
        .max_w_full()
        .font_family(fonts::mono())
        .text_size(u(11.5))
        .px(u(7.))
        .py(u(2.))
        .rounded(u(rad))
        .bg(rgb(theme::hover()))
        .when(r.edge_style != EdgeStyle::SolidFill, |d| {
            d.border_1().border_color(control_border_color(&r))
        })
        .text_color(rgb(theme::text()))
        .child(div().min_w_0().truncate().child(label.into()))
}

/// Shared tooltip surface capped at `320px` with wrapping (`Lab v2` Tab 20 `prm-tip-A`).
pub fn tooltip_box(label: impl Into<SharedString>) -> Div {
    tooltip_box_opt_kbd(label, None)
}

/// Shared tooltip surface with optional trailing shortcut keycap (`Lab v2` Tab 20 `prm-tip-A`).
#[allow(dead_code)] // Consumed progressively across V2-B..V2-H shortcut tooltips.
pub fn tooltip_box_kbd(label: impl Into<SharedString>, key: &'static str) -> Div {
    tooltip_box_opt_kbd(label, Some(key))
}

fn tooltip_box_opt_kbd(label: impl Into<SharedString>, key: Option<&'static str>) -> Div {
    let r = design::resolved();
    apply_overlay_rim_stateful(
        div()
            .max_w(u(320.))
            .px(u(8.))
            .py(u(5.))
            .rounded(u(r.radii.btn))
            .bg(rgb(theme::surface()))
            .shadow_md()
            .flex()
            .items_center()
            .gap(u(8.))
            .text_size(u(12.))
            .text_color(rgb(theme::text()))
            .child(div().min_w_0().child(label.into()))
            .when_some(key.filter(|k| !k.is_empty()), |d, k| d.child(kbd(k))),
        &r,
    )
    .when(r.edge_style == EdgeStyle::TopSpecular, |d| {
        d.relative()
            .child(top_specular_bar_inset(&r, theme::is_light(), r.radii.btn))
    })
}

/// Dimmed full-window backdrop for modal dialogs (`#16`: lighter scrim in `B` so the grid stays bright).
pub fn modal_backdrop(id: impl Into<ElementId>) -> Stateful<Div> {
    let r = design::resolved();
    let alpha = if r.families.modals == Variant::B { 0x40 } else { 0x8C };
    div()
        .id(id)
        .absolute()
        .inset_0()
        .bg(theme::scrim(alpha))
        .flex()
        .items_center()
        .justify_center()
        .p(u(20.))
        .occlude()
}

/// Returns the right-edge scroll gutter (`14px`) only when content actually overflows (`D5 #14 Var B`).
pub(crate) fn dynamic_scroll_gutter(max_y: f32) -> f32 {
    if max_y > 0.5 { 14. } else { 0. }
}

/// Non-scrolling modal frame (`Lab v2` Tab 15 `Var A`) so modals with inner scrolled lists keep
/// pinned headers and footers without nested `overflow_y_scroll()`.
pub fn modal_shell_frame(id: impl Into<ElementId>, width_px: f32) -> Stateful<Div> {
    let r = design::resolved();
    let (rad, pad, gap) = match r.families.modals {
        Variant::Current => (if r.radius_scale == 0.0 { 0.0 } else { 14. * r.radius_scale }, 22., 12.),
        Variant::C => (r.radii.ctrl, 16., 10.),
        Variant::A | Variant::B | Variant::D => (r.radii.card, 20., 12.),
    };
    apply_overlay_rim_stateful(
        div()
            .id(id)
            .w(u(width_px))
            .max_w_full()
            .max_h_full()
            .overflow_hidden()
            .p(u(pad))
            .rounded(u(rad))
            .bg(rgb(theme::surface()))
            .shadow_lg()
            .occlude()
            .flex()
            .flex_col()
            .gap(u(gap)),
        &r,
    )
}

/// Cohesive modal container adapting cleanly across `#16 Current/A/B/C/D`.
pub fn modal_shell(id: impl Into<ElementId>, width_px: f32) -> Stateful<Div> {
    modal_shell_scrolled(id, width_px, None)
}

/// `modal_shell` variant that attaches a `ScrollHandle` so callers can mount `crate::scrollbar(...)`.
pub fn modal_shell_scrolled(
    id: impl Into<ElementId>,
    width_px: f32,
    scroll: Option<&gpui::ScrollHandle>,
) -> Stateful<Div> {
    let r = design::resolved();
    let (rad, pad, gap) = match r.families.modals {
        Variant::Current => (if r.radius_scale == 0.0 { 0.0 } else { 14. * r.radius_scale }, 22., 12.),
        Variant::C => (r.radii.ctrl, 16., 10.),
        Variant::A | Variant::B | Variant::D => (r.radii.card, 20., 12.),
    };
    apply_overlay_rim_stateful(
        div()
            .id(id)
            .w(u(width_px))
            .max_w_full()
            .max_h_full()
            .overflow_y_scroll()
            .when_some(scroll, |d, h| d.track_scroll(h))
            .p(u(pad))
            .rounded(u(rad))
            .bg(rgb(theme::surface()))
            .shadow_lg()
            .occlude()
            .flex()
            .flex_col()
            .gap(u(gap)),
        &r,
    )
}

/// Non-blocking right-anchored sheet drawer (`#16`: narrower in `C`, full `V1`–`V6` rim grammar).
pub fn drawer_shell(id: impl Into<ElementId>, width_px: f32) -> Stateful<Div> {
    drawer_shell_min(id, width_px, None)
}

/// Right-anchored sheet drawer with an optional minimum width floor so wide split-pane drawers
/// (like `Upcoming` calendar) do not crush under `#16 Modals = C`.
pub fn drawer_shell_min(id: impl Into<ElementId>, width_px: f32, min_w_px: Option<f32>) -> Stateful<Div> {
    let r = design::resolved();
    let w = if r.families.modals == Variant::C {
        let clamped = width_px.min(360.);
        min_w_px.map_or(clamped, |m| clamped.max(m.min(width_px)))
    } else {
        width_px
    };
    div()
        .id(id)
        .relative()
        .h_full()
        .w(u(w))
        .max_w_full()
        .bg(rgb(theme::panel_bg()))
        .when(r.edge_style != EdgeStyle::SolidFill, |d| {
            d.border_l_1().border_color(control_border_color(&r))
        })
        .shadow_lg()
        .occlude()
        .flex()
        .flex_col()
        .when(r.edge_style == EdgeStyle::TopSpecular, |d| {
            d.child(top_specular_bar_inset(&r, theme::is_light(), 0.))
        })
}

/// Unified modal header row with sentence-case title and `#16` `Esc` keycap or `×` close button.
pub fn modal_header(
    title: impl Into<SharedString>,
    close_id: impl Into<ElementId>,
    on_close: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> Div {
    let r = design::resolved();
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(u(10.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(u(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::text()))
                .child(title.into()),
        )
        .child(if modal_uses_esc_cap(&r) {
            div()
                .id(close_id)
                .flex_none()
                .cursor_pointer()
                .tooltip(|_, cx| cx.new(|_| crate::Tip("Close (Esc)".into())).into())
                .on_click(on_close)
                .child(kbd("Esc"))
                .into_any_element()
        } else {
            icon_button_compact(close_id, "icons/close.svg", ButtonTone::Ghost, ControlState::Normal)
                .tooltip(|_, cx| cx.new(|_| crate::Tip("Close".into())).into())
                .on_click(on_close)
                .into_any_element()
        })
}

/// Compact context menu container adapting across `#16 Current/A/B/C/D`.
pub fn context_menu_shell(id: impl Into<ElementId>) -> Stateful<Div> {
    let r = design::resolved();
    let (rad, pad) = match r.families.modals {
        Variant::Current => (r.radii.card, 6.),
        Variant::A | Variant::B => (r.radii.ctrl, 5.),
        Variant::C | Variant::D => (r.radii.ctrl, 4.),
    };
    apply_overlay_rim_stateful(
        div()
            .id(id)
            .relative()
            .p(u(pad))
            .rounded(u(rad))
            .bg(rgb(theme::surface()))
            .shadow_lg()
            .occlude()
            .flex()
            .flex_col()
            .gap(u(1.))
            .when(r.edge_style == EdgeStyle::TopSpecular, |d| {
                d.child(top_specular_bar_inset(&r, theme::is_light(), rad))
            }),
        &r,
    )
}

/// Context menu item (`#16`: `34px` in `Current`, `30px` in `A/B`, `28px` in `C/D`; hints shown outside `Current`).
pub fn context_menu_item(
    id: impl Into<ElementId>,
    icon_path: Option<&'static str>,
    label: impl Into<SharedString>,
    hint: Option<SharedString>,
    danger: bool,
) -> Stateful<Div> {
    let r = design::resolved();
    let item_h = context_item_height(&r);
    let show_hint = r.families.modals != Variant::Current;
    let fg = if danger { theme::danger_text() } else { theme::body() };
    let hover_bg = if danger { rgb(theme::danger_wash()) } else { rgb(theme::hover()) };
    let hover_fg = if danger { theme::danger_text() } else { theme::text() };
    div()
        .id(id)
        .w_full()
        .min_w_0()
        .h(u(item_h))
        .px(u(8.))
        .rounded(u(r.radii.btn))
        .flex()
        .items_center()
        .gap(u(8.))
        .cursor_pointer()
        .font_family(fonts::sans())
        .text_size(u(12.5))
        .text_color(rgb(fg))
        .hover(move |s| s.bg(hover_bg).text_color(rgb(hover_fg)))
        .when_some(icon_path, |d, path| {
            d.child(gpui::svg().path(path).flex_none().size(u(14.)).text_color(rgb(fg)))
        })
        .child(div().flex_1().min_w_0().truncate().child(label.into()))
        .when_some(hint.filter(|_| show_hint), |d, h| {
            d.child(
                div()
                    .flex_none()
                    .font_family(fonts::mono())
                    .text_size(u(11.))
                    .text_color(rgb(theme::faint()))
                    .child(h),
            )
        })
}

/// Armed destructive context-menu row (`#11 Var A`): white label AND white child icon over solid `theme::danger()`.
pub fn context_menu_item_armed(
    id: impl Into<ElementId>,
    icon_path: Option<&'static str>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    let r = design::resolved();
    let item_h = context_item_height(&r);
    let fill = theme::danger();
    let fg = theme::on(fill);
    let h_fill = hover_solid(fill, fg);
    div()
        .id(id)
        .w_full()
        .min_w_0()
        .h(u(item_h))
        .px(u(8.))
        .rounded(u(r.radii.btn))
        .flex()
        .items_center()
        .gap(u(8.))
        .cursor_pointer()
        .bg(rgb(fill))
        .font_family(fonts::sans())
        .font_weight(FontWeight::MEDIUM)
        .text_size(u(12.5))
        .text_color(rgb(fg))
        .hover(move |s| s.bg(rgb(h_fill)).text_color(rgb(fg)))
        .when_some(icon_path, |d, path| {
            d.child(gpui::svg().path(path).flex_none().size(u(14.)).text_color(rgb(fg)))
        })
        .child(div().flex_1().min_w_0().truncate().child(label.into()))
}

/// Applies the distinct keyboard-focus indicator (2px left accent rail + tinted wash)
/// on a context menu row so keyboard navigation reads separately from plain mouse hover.
pub fn apply_menu_focus(el: Stateful<Div>, active: bool, danger: bool) -> Stateful<Div> {
    if !active {
        return el;
    }
    let rail = if danger { theme::danger() } else { theme::accent() };
    let wash = if danger { theme::danger_wash() } else { theme::accent() };
    let fg = if danger { theme::danger_text() } else { theme::text() };
    el.relative()
        .bg(if danger { rgb(wash) } else { theme::wash_rgba(wash) })
        .text_color(rgb(fg))
        .child(
            div()
                .absolute()
                .left_0()
                .top(u(4.))
                .bottom(u(4.))
                .w(u(2.))
                .rounded(u(1.))
                .bg(rgb(rail)),
        )
}

/// Semantic inline notice banner reusing `ToastTone` wash/border/text colors (`>= 4.5:1` contrast).
pub fn notice_banner(
    message: impl Into<SharedString>,
    tone: ToastTone,
    dismiss_id: impl Into<ElementId>,
    on_dismiss: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> Div {
    let r = design::resolved();
    let (bg, border_base, msg_color) = match tone {
        ToastTone::Neutral => (theme::surface(), theme::border(), theme::body()),
        ToastTone::Ok => (theme::success_wash(), theme::success(), theme::success()),
        ToastTone::Warn => (theme::warning_wash(), theme::warning(), theme::warning()),
        ToastTone::Error => (theme::danger_wash(), theme::danger(), theme::danger_text()),
        ToastTone::Info => (theme::info_wash(), theme::info(), theme::info()),
    };
    div()
        .px(u(12.))
        .py(u(8.))
        .rounded(u(r.radii.ctrl))
        .bg(rgb(bg))
        .when(r.edge_style != design::EdgeStyle::SolidFill, |d| {
            d.border_1().border_color(if r.allows_colored_outer_ring {
                theme::with_alpha(border_base, 0x55)
            } else {
                control_border_color(&r)
            })
        })
        .flex()
        .items_center()
        .gap(u(10.))
        .child(div().flex_1().min_w_0().text_size(u(12.5)).text_color(rgb(msg_color)).child(message.into()))
        .child(action_button_compact(dismiss_id, "Dismiss", ButtonTone::Ghost).on_click(on_dismiss))
}

/// Status-coded toast banner with optional animated countdown bar (`#15 D`).
pub fn toast(
    id: impl Into<ElementId>,
    message: impl Into<SharedString>,
    tone: ToastTone,
    countdown: Option<(SharedString, Duration)>,
    action: Option<AnyElement>,
    dismiss: Option<AnyElement>,
) -> Stateful<Div> {
    let r = design::resolved();
    let (bg, bar_color, msg_color) = match tone {
        ToastTone::Neutral => (theme::surface(), theme::accent(), theme::body()),
        ToastTone::Ok => (theme::success_wash(), theme::success(), theme::body()),
        ToastTone::Warn => (theme::warning_wash(), theme::warning(), theme::body()),
        ToastTone::Error => (theme::danger_wash(), theme::danger(), theme::danger_text()),
        ToastTone::Info => (theme::info_wash(), theme::info(), theme::body()),
    };
    let bar_radius = if r.radius_scale == 0.0 { 0.0 } else { 2.0 };
    apply_overlay_rim_stateful(
        div()
            .id(id)
            .max_w(u(440.))
            .rounded(u(r.radii.ctrl))
            .bg(rgb(bg))
            .shadow_lg()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(u(14.))
                    .py(u(10.))
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(u(12.5))
                            .text_color(rgb(msg_color))
                            .child(message.into()),
                    )
                    .children(action)
                    .children(dismiss),
            )
            .when_some(countdown, |d, (anim_id, dur)| {
                d.child(
                    div()
                        .w_full()
                        .h(u(3.))
                        .bg(theme::with_alpha(theme::text(), 0x10))
                        .child(
                            div()
                                .h_full()
                                .rounded(u(bar_radius))
                                .bg(rgb(bar_color))
                                .with_animation(anim_id, Animation::new(dur), |bar, t| {
                                    bar.w(gpui::relative((1. - t).clamp(0., 1.)))
                                }),
                        ),
                )
            }),
        &r,
    )
}

/// Status-coded Undo banner matching `#15 D` (`Current`/`A` plain surface, `B`/`D` subtle status tint, optional countdown bar).
pub fn undo_banner_toned(
    id_prefix: &'static str,
    message: impl Into<SharedString>,
    tone: ToastTone,
    countdown: Option<(SharedString, Duration)>,
    undo_btn: AnyElement,
    dismiss_btn: AnyElement,
) -> Stateful<Div> {
    let r = design::resolved();
    let rad = r.radii.ctrl;
    let (bg, bar_color, msg_color) = match tone {
        ToastTone::Neutral => (theme::surface(), theme::accent(), theme::body()),
        ToastTone::Ok => (theme::success_wash(), theme::success(), theme::body()),
        ToastTone::Warn => (theme::warning_wash(), theme::warning(), theme::body()),
        ToastTone::Error => (theme::danger_wash(), theme::danger(), theme::danger_text()),
        ToastTone::Info => (theme::info_wash(), theme::info(), theme::body()),
    };
    let bar_radius = if r.radius_scale == 0.0 { 0.0 } else { 2.0 };
    apply_overlay_rim_stateful(
        div()
            .id(SharedString::from(format!("{id_prefix}-undo-banner")))
            .w_full()
            .rounded(u(rad))
            .bg(rgb(bg))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(u(14.))
                    .py(u(9.))
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(u(13.))
                            .text_color(rgb(msg_color))
                            .child(message.into()),
                    )
                    .child(undo_btn)
                    .child(dismiss_btn),
            )
            .when_some(countdown, |d, (anim_id, dur)| {
                d.child(
                    div()
                        .w_full()
                        .h(u(3.))
                        .bg(theme::with_alpha(theme::text(), 0x10))
                        .child(
                            div()
                                .h_full()
                                .rounded(u(bar_radius))
                                .bg(rgb(bar_color))
                                .with_animation(anim_id, Animation::new(dur), |bar, t| {
                                    bar.w(gpui::relative((1. - t).clamp(0., 1.)))
                                }),
                        ),
                )
            }),
        &r,
    )
}

/// Undo banner matching `#15 D` (calm dark surface + accent countdown bar, matching PDF p.8).
pub fn undo_banner(
    id_prefix: &'static str,
    message: impl Into<SharedString>,
    countdown: Option<(SharedString, Duration)>,
    undo_btn: AnyElement,
    dismiss_btn: AnyElement,
) -> Stateful<Div> {
    undo_banner_toned(id_prefix, message, ToastTone::Neutral, countdown, undo_btn, dismiss_btn)
}

/// Whether `bulk_undo` uses the pinned top inline full-width strip (`#15 C`).
pub fn is_bulk_dock_top_strip(r: &ResolvedDesign) -> bool {
    r.families.bulk_undo == Variant::C
}

/// Corner radius shared by the floating bulk action dock and undo pill (`#15 D`).
pub fn bulk_dock_radius(r: &ResolvedDesign) -> f32 {
    match r.families.bulk_undo {
        Variant::A => r.radii.pill,
        Variant::C => 0.,
        _ => r.radii.card,
    }
}

/// Floating `12px` neutral-shadow bulk action dock (or pinned top inline strip in `#15 C`).
pub fn bulk_dock(id: impl Into<ElementId>) -> Stateful<Div> {
    let r = design::resolved();
    if is_bulk_dock_top_strip(&r) {
        return div()
            .id(id)
            .relative()
            .occlude()
            .w_full()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(8.))
            .px(u(14.))
            .py(u(8.))
            .bg(rgb(theme::panel_bg()))
            .border_b_1()
            .border_color(rgb(theme::rule()));
    }
    let rad = bulk_dock_radius(&r);
    apply_overlay_rim_stateful(
        div()
            .id(id)
            .relative()
            .occlude()
            .max_w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(8.))
            .px(u(12.))
            .py(u(8.))
            .rounded(u(rad))
            .bg(rgb(theme::surface()))
            .shadow_lg(),
        &r,
    )
}

/// Computes `(dashed_border, pad_px, fill_alpha)` for `empty_state` from `families.reader_empty` and `edge_style`.
pub fn empty_state_spec(variant: Variant, edge: EdgeStyle) -> (bool, f32, u8) {
    let allow_border = edge != EdgeStyle::SolidFill;
    match variant {
        Variant::Current => (false, 28., 0xFF),
        Variant::A => (allow_border, 28., 0x55),
        Variant::B => (false, 20., 0xFF),
        Variant::C => (false, 24., 0xFF),
        Variant::D => (allow_border, 28., 0x66),
    }
}

/// Standard centered empty-state card used across Browse, Search, Queue, Library, and Downloaded views.
pub fn empty_state(
    icon_path: &'static str,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
    action: Option<AnyElement>,
) -> Div {
    let r = design::resolved();
    let (dashed, pad_px, fill_alpha) = empty_state_spec(r.families.reader_empty, r.edge_style);
    let card_bg = if fill_alpha == 0xFF {
        rgb(theme::surface())
    } else {
        theme::with_alpha(theme::surface(), fill_alpha)
    };
    let card = div()
        .w(u(460.))
        .max_w_full()
        .p(u(pad_px))
        .rounded(u(r.radii.card))
        .bg(card_bg)
        .flex()
        .flex_col()
        .items_center()
        .gap(u(12.))
        .child(apply_surface_rim(
            div()
                .size(u(44.))
                .rounded(u(r.radii.card))
                .bg(rgb(theme::bg()))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    gpui::svg()
                        .path(icon_path)
                        .size(u(20.))
                        .text_color(rgb(theme::accent_text())),
                ),
            &r,
            r.radii.card,
        ))
        .child(
            div()
                .text_size(u(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::text()))
                .text_center()
                .child(title.into()),
        )
        .child(
            div()
                .text_size(u(13.))
                .text_color(rgb(theme::muted()))
                .text_center()
                .child(body.into()),
        )
        .when_some(action, |d, el| d.child(div().pt(u(4.)).child(el)));
    let framed = if dashed && r.edge_style != EdgeStyle::SolidFill {
        card.border_1().border_dashed().border_color(control_border_color(&r))
    } else {
        apply_surface_rim(card, &r, r.radii.card)
    };
    div().w_full().pt(u(48.)).flex().justify_center().child(framed)
}

/// Empty-state card without the default `48px` top offset (for vertically centered containers).
pub fn empty_state_centered(
    icon_path: &'static str,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
    action: Option<AnyElement>,
) -> Div {
    let r = design::resolved();
    let card = empty_state_card_inner(&r, icon_path, title, body, action);
    div().w_full().flex().justify_center().child(card)
}

fn empty_state_card_inner(
    r: &ResolvedDesign,
    icon_path: &'static str,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
    action: Option<AnyElement>,
) -> Div {
    let (dashed, pad_px, fill_alpha) = empty_state_spec(r.families.reader_empty, r.edge_style);
    let card_bg = if fill_alpha == 0xFF {
        rgb(theme::surface())
    } else {
        theme::with_alpha(theme::surface(), fill_alpha)
    };
    let card = div()
        .w(u(460.))
        .max_w_full()
        .p(u(pad_px))
        .rounded(u(r.radii.card))
        .bg(card_bg)
        .flex()
        .flex_col()
        .items_center()
        .gap(u(12.))
        .child(
            div()
                .size(u(40.))
                .rounded(u(r.radii.btn))
                .bg(rgb(theme::hover()))
                .flex()
                .items_center()
                .justify_center()
                .child(gpui::svg().path(icon_path).size(u(18.)).text_color(rgb(theme::muted()))),
        )
        .child(
            div()
                .text_size(u(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::text()))
                .text_center()
                .child(title.into()),
        )
        .child(
            div()
                .text_size(u(13.))
                .text_color(rgb(theme::muted()))
                .text_center()
                .child(body.into()),
        )
        .when_some(action, |d, el| d.child(div().pt(u(4.)).child(el)));
    if dashed && r.edge_style != EdgeStyle::SolidFill {
        card.border_1().border_dashed().border_color(control_border_color(r))
    } else {
        apply_surface_rim(card, r, r.radii.card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::{BadgeShape, DesignOverrides, DesignSpec, FamilyVariants, HeroCtaShape};

    #[test]
    #[allow(clippy::assertions_on_constants, reason = "guards layout token invariants")]
    fn brand_and_layout_tokens_are_sane() {
        assert_eq!(APP_NAME, "KuroYomi");
        assert_eq!(APP_NAME_UPPER, "KUROYOMI");
        assert_eq!((R_BADGE, R_BTN, R_CTRL, R_CARD, R_PILL), (4., 6., 8., 12., 999.));
        assert!(PAGE_PAD > PANEL_PAD);
        assert!(PILL_H > CTRL_H && CTRL_H > CHIP_H && CHIP_H >= BTN_H && BTN_H >= COMPACT_H);
        assert_eq!(SEG_INNER_H + 8., CTRL_H);
        assert!(SWITCH_W > SWITCH_H);
        assert_eq!(CONFIRM_FOR, Duration::from_secs(4));
        assert_eq!(CONTEXT_ITEM_H, 28.);
    }

    #[test]
    fn shortcut_labels_avoid_missing_shift_and_return_glyphs() {
        assert_eq!(
            shortcut_label_for(&[ShortcutMod::CmdOrCtrl, ShortcutMod::Shift], "F", false),
            "Ctrl Shift F"
        );
        assert_eq!(
            shortcut_label_for(&[ShortcutMod::CmdOrCtrl, ShortcutMod::Shift], "F", true),
            "⌘ Shift F"
        );
        assert_eq!(
            shortcut_label_for(&[ShortcutMod::Alt], "Left", false),
            "Alt Left"
        );
        assert_eq!(
            shortcut_label_for(&[ShortcutMod::Alt], "Left", true),
            "Option Left"
        );
        assert!(!shortcut_enter().contains('⏎'));
    }

    #[test]
    fn segmented_and_button_styles_follow_design_spec() {
        let _g = theme::tests::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let def = DesignSpec::default().resolve();
        let seg_def = segmented_style(&def);
        assert_eq!(seg_def.outer_radius, 8.);
        assert_eq!(seg_def.inner_radius, 4.);
        assert_eq!(seg_def.active_bg, theme::accent());
        assert_eq!(seg_def.active_fg, theme::on(theme::accent()));
        assert_eq!(button_radius(&def, CTRL_H), 6.);
        assert_eq!(def.hero_cta_radius, 6.);
        assert_eq!(def.status_badge_radius, 4.);

        let cur = DesignSpec {
            families: FamilyVariants {
                navcontrols: Variant::Current,
                buttons: Variant::Current,
                ..Default::default()
            },
            overrides: DesignOverrides {
                hero_cta_shape: HeroCtaShape::FullPill,
                badge_shape: BadgeShape::FullPill,
                ..Default::default()
            },
            ..Default::default()
        }
        .resolve();
        let seg_cur = segmented_style(&cur);
        assert_eq!(seg_cur.outer_radius, CTRL_H / 2.);
        assert_eq!(seg_cur.active_bg, theme::text());
        assert_eq!(seg_cur.active_fg, theme::bg());
        assert_eq!(button_radius(&cur, CTRL_H), CTRL_H / 2.);
        assert_eq!(cur.hero_cta_radius, 999.);
        assert_eq!(cur.status_badge_radius, 999.);

        let sq = DesignSpec {
            families: FamilyVariants {
                navcontrols: Variant::Current,
                ..Default::default()
            },
            overrides: DesignOverrides {
                radius_scale: 0.0,
                ..Default::default()
            },
            ..Default::default()
        }
        .resolve();
        let seg_sq = segmented_style(&sq);
        assert_eq!((seg_sq.outer_radius, seg_sq.inner_radius), (0., 0.));

        // V1 Danger fill vs DangerText contrast stays >= 4.5:1, and legacy `Current` Danger stays grey -> accent wash.
        let cur_btn_spec = DesignSpec {
            families: FamilyVariants {
                buttons: Variant::Current,
                ..Default::default()
            },
            ..Default::default()
        }
        .resolve();
        let (_, _, cur_danger_fg, _) = button_colors(ButtonTone::Danger, &cur_btn_spec);
        assert!(theme::contrast_ratio(cur_danger_fg, theme::surface()) >= 4.5);
        assert!(theme::contrast_ratio(theme::accent_text(), theme::wash()) >= 4.5);
        let b_btn_spec = DesignSpec {
            families: FamilyVariants {
                buttons: Variant::B,
                ..Default::default()
            },
            ..Default::default()
        }
        .resolve();
        let (b_danger_bg, _, b_danger_fg, _) = button_colors(ButtonTone::Danger, &b_btn_spec);
        let (b_solid_bg, _, b_solid_fg, _) = button_colors(ButtonTone::DangerSolid, &b_btn_spec);
        assert_ne!(b_danger_bg, b_solid_bg);
        assert!(theme::contrast_ratio(b_danger_fg, theme::danger()) >= 4.5);
        assert!(theme::contrast_ratio(b_solid_fg, hover_solid(theme::danger(), b_solid_fg)) >= 4.5);
        assert_eq!(context_item_height(&def), 28.);
        assert_eq!(context_item_height(&cur_btn_spec), 28.); // modals is still D
        let cur_modal_spec = DesignSpec {
            families: FamilyVariants {
                modals: Variant::Current,
                ..Default::default()
            },
            ..Default::default()
        }
        .resolve();
        assert_eq!(context_item_height(&cur_modal_spec), 34.);
        assert!(!modal_uses_esc_cap(&cur_modal_spec));
        assert!(modal_uses_esc_cap(&def));
        let b_modal_spec = DesignSpec {
            families: FamilyVariants {
                modals: Variant::B,
                ..Default::default()
            },
            ..Default::default()
        }
        .resolve();
        assert_eq!(context_item_height(&b_modal_spec), 30.);
        assert!(!modal_uses_esc_cap(&b_modal_spec));
        let (_, _, danger_fg, _) = button_colors(ButtonTone::Danger, &def);
        assert!(theme::contrast_ratio(danger_fg, theme::danger_wash()) >= 4.5);
        let (_, _, solid_fg, _) = button_colors(ButtonTone::DangerSolid, &def);
        assert!(theme::contrast_ratio(solid_fg, theme::danger()) >= 4.5);
        for t in theme::THEMES {
            let p_fg = theme::on(t.accent);
            let p_hover = hover_solid(t.accent, p_fg);
            assert!(
                theme::contrast_ratio(p_fg, p_hover) >= 4.5,
                "Primary hover failed WCAG 4.5:1 on theme {} ({:.2})",
                t.id,
                theme::contrast_ratio(p_fg, p_hover)
            );
        }
        let red_fg = theme::on(0xDC2626);
        assert!(theme::contrast_ratio(red_fg, hover_solid(0xDC2626, red_fg)) >= 4.5);
        for t in theme::THEMES {
            for pure_black in [false, true] {
                for &(acc_id, _, _) in theme::ACCENTS {
                    let pal = theme::preview_snapshot(t.id, acc_id, pure_black);
                    let on_acc = theme::on(pal.accent);
                    assert!(
                        theme::contrast_ratio(on_acc, pal.accent) >= 4.5,
                        "Primary idle failed on {}+{acc_id} (pb={pure_black})",
                        t.id
                    );
                    assert!(
                        theme::contrast_ratio(on_acc, hover_solid(pal.accent, on_acc)) >= 4.5,
                        "Primary hover failed on {}+{acc_id} (pb={pure_black})",
                        t.id
                    );
                    for (lbl, fill, fg) in [
                        ("AccentText", pal.wash, pal.accent_text),
                        ("Danger", pal.danger_wash, pal.danger_text),
                    ] {
                        let idle = theme::contrast_ratio(fg, fill);
                        let hov = theme::contrast_ratio(fg, hover_solid(fill, fg));
                        assert!(idle >= 4.5, "{lbl} idle failed on {}+{acc_id} (pb={pure_black}): {idle:.2}", t.id);
                        assert!(hov >= 4.5, "{lbl} hover failed on {}+{acc_id} (pb={pure_black}): {hov:.2}", t.id);
                    }
                    // Opaque StatusTone::Neutral (`hover()` + `body()`) and danger menu hover stay >= 4.5:1 everywhere.
                    assert!(
                        theme::contrast_ratio(pal.body, pal.hover) >= 4.5,
                        "StatusTone::Neutral failed on {}+{acc_id} (pb={pure_black})",
                        t.id
                    );
                    assert!(
                        theme::contrast_ratio(pal.body, pal.surface) >= 4.5,
                        "body/surface failed on {}+{acc_id} (pb={pure_black})",
                        t.id
                    );
                    assert!(
                        theme::contrast_ratio(pal.danger_text, pal.danger_wash) >= 4.5,
                        "danger hover failed on {}+{acc_id} (pb={pure_black})",
                        t.id
                    );
                    let wash_alpha = if pal.is_light { 0x24 as f32 / 255.0 } else { 0x29 as f32 / 255.0 };
                    let mix_ch = |fg: u32, bg: u32, s: u32| {
                        let a = ((fg >> s) & 0xFF) as f32 * wash_alpha + ((bg >> s) & 0xFF) as f32 * (1.0 - wash_alpha);
                        a.round().clamp(0.0, 255.0) as u32
                    };
                    let pal_active_bg = (mix_ch(pal.accent, pal.surface, 16) << 16)
                        | (mix_ch(pal.accent, pal.surface, 8) << 8)
                        | mix_ch(pal.accent, pal.surface, 0);
                    assert!(
                        theme::contrast_ratio(pal.text, pal_active_bg) >= 4.5,
                        "palette active text on accent wash failed on {}+{acc_id} (pb={pure_black})",
                        t.id
                    );
                    for (lbl, bg) in [
                        ("success_wash", pal.success_wash),
                        ("warning_wash", pal.warning_wash),
                        ("info_wash", pal.info_wash),
                    ] {
                        assert!(
                            theme::contrast_ratio(pal.body, bg) >= 4.5,
                            "body on {lbl} failed on {}+{acc_id} (pb={pure_black})",
                            t.id
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn composite_primitives_respect_design_variants_and_contrast() {
        let def = DesignSpec::default().resolve();
        assert!(def.row_status_rail);
        assert!(def.series_panel_supports_resize && def.series_panel_supports_expand);
        assert_eq!(def.titlebar_height_px, 28.);
        assert_eq!(def.scrollbar_idle_px, 4.);
        assert_eq!(def.scrollbar_hover_px, 8.);
        assert_eq!(def.sidebar_row_height_px, 32.);
        assert_eq!(def.sidebar_active_border, crate::design::SidebarActiveBorder::NeutralLine);
        assert!(def.lock_show_brand && def.lock_show_counts);

        let cur = DesignSpec {
            families: FamilyVariants {
                rows: Variant::A,
                chrome: Variant::Current,
                sidebar: Variant::C,
                applock: Variant::C,
                series_panel: Variant::Current,
                ..Default::default()
            },
            ..Default::default()
        }
        .resolve();
        assert!(!cur.row_status_rail);
        assert!(!cur.series_panel_supports_resize && !cur.series_panel_supports_expand);
        assert_eq!(cur.titlebar_height_px, 32.);
        assert_eq!(cur.scrollbar_idle_px, 5.);
        assert_eq!(cur.sidebar_row_height_px, 28.);
        assert!(!cur.lock_show_brand && !cur.lock_show_counts);

        // Smoke-build every composite helper (also verifies `NaN` safety on `progress_bar` & all KPI variants).
        let _ = page_header_bar("Library", Some(("12 unread".into(), StatusTone::Accent)), Some("213 series".into()), vec![]);
        for v in Variant::ALL {
            let mut sp = DesignSpec::default();
            sp.families.headers = v;
            let res = sp.resolve();
            let _ = page_header_bar_with(&res, "Updates", Some(("Today 3".into(), StatusTone::Accent)), Some("3 new".into()), vec![]);
        }
        let _ = section_label("Section", Some(4));
        let _ = progress_bar(f32::NAN, theme::accent());
        let _ = progress_bar(f32::INFINITY, theme::accent());
        let _ = apply_row_rail(div().id("t-rail"), RowRail::Failed, &def);
        let _ = series_card_frame("t-card", &def);
        let _ = continue_card_frame("t-cont", &def);
        let _ = kpi_strip(vec![
            kpi_cell("SERIES", "213", "tracked", Some(("+4".into(), StatusTone::Ok)), false),
            kpi_cell("TIME", "42h", "active", None, true),
        ]);
        let _ = pill("t-pill", "Continue", true);
        let _ = extension_row_shell(true, &def);
        let _ = health_dot_state(&crate::registry::SourceHealth::Ok { ms: 42 });
        let _ = tracker_metric_cell("48 / 120", StatusTone::Accent);
        let _ = app_lock_card(&def);

        // Verify `kpi_strip_with` handles `Variant::C` without mutating global design state.
        let c_spec = DesignSpec {
            families: FamilyVariants {
                stats: Variant::C,
                ..Default::default()
            },
            ..Default::default()
        }
        .resolve();
        let _ = kpi_strip_with(&c_spec, vec![kpi_cell_with(&c_spec, "SERIES", "213", "tracked", None, false)], 0);

        // Semantic wash pairings stay >= 4.5:1 across light and dark snapshots.
        assert!(theme::contrast_ratio(theme::danger_text(), theme::danger_wash()) >= 4.5);
        assert!(theme::contrast_ratio(theme::success(), theme::success_wash()) >= 4.5);
        assert!(theme::contrast_ratio(theme::warning(), theme::warning_wash()) >= 4.5);
        assert!(theme::contrast_ratio(theme::info(), theme::info_wash()) >= 4.5);
        assert!(theme::contrast_ratio(0xFFFFFF, 0xC42B1C) >= 4.5);
    }

    #[test]
    fn empty_state_spec_covers_all_variants_and_solid_fill() {
        assert_eq!(empty_state_spec(Variant::Current, EdgeStyle::PureWash), (false, 28., 0xFF));
        assert_eq!(empty_state_spec(Variant::A, EdgeStyle::PureWash), (true, 28., 0x55));
        assert_eq!(empty_state_spec(Variant::A, EdgeStyle::SolidFill), (false, 28., 0x55));
        assert_eq!(empty_state_spec(Variant::B, EdgeStyle::PureWash), (false, 20., 0xFF));
        assert_eq!(empty_state_spec(Variant::C, EdgeStyle::PureWash), (false, 24., 0xFF));
        assert_eq!(empty_state_spec(Variant::D, EdgeStyle::PureWash), (true, 28., 0x66));
        assert_eq!(empty_state_spec(Variant::D, EdgeStyle::SolidFill), (false, 28., 0x66));
    }

    #[test]
    fn hover_solid_and_dynamic_scroll_gutter_follow_fill_luminance_and_overflow() {
        assert_eq!(dynamic_scroll_gutter(0.), 0.);
        assert_eq!(dynamic_scroll_gutter(0.4), 0.);
        assert_eq!(dynamic_scroll_gutter(12.), 14.);
        // Dark wash button with light foreground must brighten on hover (not darken).
        assert!(theme::luminance(hover_solid(0x24163A, 0xB983FF)) > theme::luminance(0x24163A));
        assert!(theme::luminance(hover_solid(0xF7DFD9, 0x9B230F)) < theme::luminance(0xF7DFD9));
    }

    #[test]
    fn confirm_label_and_slider_snap_and_card_glow_modes() {
        assert_eq!(confirm_label("delete"), "Confirm delete?");
        assert_eq!(confirm_label("  remove "), "Confirm remove?");
        assert_eq!(confirm_label(""), CONFIRM_COMPACT);

        assert_eq!(snap_slider_value(0.0, 5., 45., 1.), 5.);
        assert_eq!(snap_slider_value(1.0, 5., 45., 1.), 45.);
        assert_eq!(snap_slider_value(0.275, 5., 45., 1.), 16.);
        assert_eq!(snap_slider_value(2.0, 5., 45., 1.), 45.);

        let mut p = crate::store::Prefs::default();
        assert!(card_glow_bg(Some(0x8B5CF6), true, false, &p).is_some(), "hybrid ON for CR at rest");
        assert!(card_glow_bg(Some(0x8B5CF6), false, false, &p).is_none(), "hybrid OFF for grid at rest");
        assert!(card_glow_bg(Some(0x8B5CF6), false, true, &p).is_some(), "hybrid ON for grid on hover");

        p.card_glow_mode = "always".into();
        assert!(card_glow_bg(Some(0x8B5CF6), false, false, &p).is_some());

        p.card_glow_mode = "hover".into();
        assert!(card_glow_bg(Some(0x8B5CF6), true, false, &p).is_none());
        assert!(card_glow_bg(Some(0x8B5CF6), true, true, &p).is_some());

        p.card_glow_off = true;
        assert!(card_glow_bg(Some(0x8B5CF6), true, true, &p).is_none());

        let _ = tooltip_box_kbd("Toggle panel", "Ctrl K");
        let _ = modal_shell_frame("t-frame", 480.);
    }
}
