//! Native `Settings -> Appearance -> Design Studio` live customizer (`L5.2.2`).
//!
//! Mirrors `kuroyomi_design_system_lab.html` inside KuroYomi using `crate::design` as the single
//! source of truth: V1–V6 edge styles, 5 category tabs across all 22 families (each with live
//! interactive mini-previews rendered against a non-destructive palette preview switcher),
//! 11 fine overrides, JSON copy/paste import, per-item & full resets, and live conflict hints.

use crate::design::{
    self, BadgeShape, Density, DesignSpec, EdgeStyle, Family, FamilyGroup, HeroCtaShape,
    ResolvedDesign, SidebarCounterStyle, Variant,
};
use crate::theme::ThemeSnapshot;
use super::super::primitives::*;
use super::super::schema;
use super::super::*;

const PREVIEW_PALETTES: &[(&str, &str)] = &[
    ("", "Active"),
    ("kuro", "Kuro"),
    ("yomi", "Yomi"),
    ("amoled", "AMOLED"),
    ("paper", "Paper"),
];

const RADIUS_STOPS: &[(f32, &str)] = &[
    (0.0, "Square 0x"),
    (0.5, "Tight 0.5x"),
    (0.75, "Subtle 0.75x"),
    (1.0, "Default 1x"),
    (1.25, "Soft 1.25x"),
    (1.5, "Round 1.5x"),
];

fn edge_desc(style: EdgeStyle) -> &'static str {
    match style {
        EdgeStyle::PureWash => "Translucent tinted wash fills with subtle neutral hairlines. Zero opaque colored curves.",
        EdgeStyle::NeutralHairline => "Neutral 1px line() borders for structure, without colored outer rings.",
        EdgeStyle::SolidFill => "Clean tonal surface steps with no outer borders anywhere.",
        EdgeStyle::ElevatedDot => "Elevated neutral surfaces paired with tiny semantic indicator dots.",
        EdgeStyle::SoftGlowRim => "Soft translucent accent glow rims with alpha strictly capped.",
        EdgeStyle::TopSpecular => "Crisp emphasized neutral specular hairline rim.",
    }
}

fn variant_meta(family: Family, variant: Variant) -> (&'static str, &'static str) {
    match (family, variant) {
        // 01 Design Tokens
        (Family::Tokens, Variant::Current) => ("Soft Pill + Ad-hoc", "Legacy radii and ad-hoc status colors."),
        (Family::Tokens, Variant::A) => ("Rounded Soft", "Full-pill geometry with WCAG semantic washes."),
        (Family::Tokens, Variant::B) => ("Crisp Editorial", "Tight 8/6px radii and 4px status badges."),
        (Family::Tokens, Variant::C) => ("Hybrid Tokens", "12px cards, 8px controls, pill badges."),
        (Family::Tokens, Variant::D) => ("Merged V1 Tokens", "5-tier radii with 4px badges and WCAG washes."),

        // 02 Chrome
        (Family::Chrome, Variant::Current) => ("Text 32px Bar", "32px text-only bar with 5px scrollbar."),
        (Family::Chrome, Variant::A) => ("Glyph + Breadcrumb", "32px bar with mini mark and 4-to-8px rail."),
        (Family::Chrome, Variant::B) => ("Flush Integrated", "36px seamless bar blending into the rail."),
        (Family::Chrome, Variant::C) => ("Ultra-Slim 28px", "Compact 28px height maximizing reading area."),
        (Family::Chrome, Variant::D) => ("Slim + Breadcrumb", "28px height, mini mark, live breadcrumb."),

        // 03 Sidebar
        (Family::Sidebar, Variant::Current) => ("Borderless Kanji", "32px rows with surface active fill."),
        (Family::Sidebar, Variant::A) => ("Wash + Left Tick", "3px accent tick paired with soft wash fill."),
        (Family::Sidebar, Variant::B) => ("Outlined Active Pill", "Surface fill with neutral 1px border (V1 safe)."),
        (Family::Sidebar, Variant::C) => ("Compact 28px", "Tighter rows fitting more pinned sources."),
        (Family::Sidebar, Variant::D) => ("30px Tick + Soft", "30px rows, wash tick, soft counter pills."),

        // 04 Headers
        (Family::Headers, Variant::Current) => ("28px Caps + Inline", "Extra-bold caps with baseline mono note."),
        (Family::Headers, Variant::A) => ("Hairline + Badges", "Bottom rule with accent count pill."),
        (Family::Headers, Variant::B) => ("Stacked Subtitle", "Quiet muted subtitle underneath the title."),
        (Family::Headers, Variant::C) => ("Sticky Compact", "22px inline title saving vertical height."),
        (Family::Headers, Variant::D) => ("Merged Header Bar", "Stacked sub, inline actions, bottom rule."),

        // 05 Buttons
        (Family::Buttons, Variant::Current) => ("All Full-Pill", "Full-pill buttons with muted danger state."),
        (Family::Buttons, Variant::A) => ("Pill + Red Danger", "Full-pill geometry with true red danger."),
        (Family::Buttons, Variant::B) => ("Crisp 6px Desktop", "Tight 6px radius across toolbars and modals."),
        (Family::Buttons, Variant::C) => ("Soft-Rect 8px", "8px command buttons with pill hero CTA."),
        (Family::Buttons, Variant::D) => ("6px + V1 Danger", "6px everywhere with solid-red Confirm? step."),

        // 06 Toggles
        (Family::Toggles, Variant::Current) => ("Flat 36x20", "Quiet 36x20 pill with plain 14px thumb."),
        (Family::Toggles, Variant::A) => ("36x20 + Crisp Box", "Quiet switch plus 16px checkbox and radio."),
        (Family::Toggles, Variant::B) => ("Material 42x24", "Larger switch with check mark inside thumb."),
        (Family::Toggles, Variant::C) => ("Labelled ON/OFF", "Inline mono ON/OFF text beside the track."),
        (Family::Toggles, Variant::D) => ("38x22 Check Thumb", "Compact check thumb with unified controls."),

        // 07 Nav Controls
        (Family::NavControls, Variant::Current) => ("Mixed Pills", "White Segmented with violet Settings pills."),
        (Family::NavControls, Variant::A) => ("All-Violet Pill", "Unified violet pill across switchers."),
        (Family::NavControls, Variant::B) => ("3 Distinct Shapes", "Line tabs, 8px violet Segmented, wash chips."),
        (Family::NavControls, Variant::C) => ("Quiet Monochrome", "White 8px Segmented and hairline tabs."),
        (Family::NavControls, Variant::D) => ("3-Shape Grammar", "Box+bar tabs, 8px violet Segmented, V1 chips."),

        // 08 Inputs
        (Family::Inputs, Variant::Current) => ("Pill + Dial", "Rounded pill field with Ctrl K hint."),
        (Family::Inputs, Variant::A) => ("Pill + Select", "Pill search with clean dropdown menu."),
        (Family::Inputs, Variant::B) => ("Soft-Rect Focus", "8px field with border focus highlight."),
        (Family::Inputs, Variant::C) => ("Bottom Accent Line", "Minimal fill with 2px line (suppressed in V1)."),
        (Family::Inputs, Variant::D) => ("8px Wash Input", "Borderless 8px wash focus with clear button."),

        // 09 Palette
        (Family::Palette, Variant::Current) => ("Plain Launcher", "Flat list without grouped section headings."),
        (Family::Palette, Variant::A) => ("Grouped + Caps", "Headings and native Ctrl/Shift/Enter caps."),
        (Family::Palette, Variant::B) => ("Icon-Rich Rows", "Mini cover thumbnails with source subtitles."),
        (Family::Palette, Variant::C) => ("Compact Strip", "Tighter spotlight width with single hint."),
        (Family::Palette, Variant::D) => ("Merged Launcher", "Grouped headings, mini covers, native caps."),

        // 10 Cards
        (Family::Cards, Variant::Current) => ("Clean Poster", "Unframed 2:3 cover with pill badges."),
        (Family::Cards, Variant::A) => ("Poster + Progress", "Corner badges, 3px progress bar, hover play."),
        (Family::Cards, Variant::B) => ("Framed Meta Card", "Surface frame wrapping cover and Ch. meta."),
        (Family::Cards, Variant::C) => ("Scrim Overlay", "Title and source laid over bottom scrim."),
        (Family::Cards, Variant::D) => ("Framed + Progress", "V1 framed card, corner pills, progress bar."),

        // 11 Updates
        (Family::Updates, Variant::Current) => ("Mixed Rows", "Standard chapter rows without day grouping."),
        (Family::Updates, Variant::A) => ("Day Headers + Actions", "Sticky day labels with Read and DL buttons."),
        (Family::Updates, Variant::B) => ("Series Accordion", "Collapsed '+N new' grouped series card."),
        (Family::Updates, Variant::C) => ("Dense Strip", "Compact single-line rows for huge lists."),
        (Family::Updates, Variant::D) => ("Day + Group + Quick", "Day labels, '+N new' pills, inline actions."),

        // 12 Series Panel
        (Family::SeriesPanel, Variant::Current) => ("440px Side Hero", "Core 440px side rail without resize toggle."),
        (Family::SeriesPanel, Variant::A) => ("Split CTA + Resize", "Blurred hero, split icons, draggable edge."),
        (Family::SeriesPanel, Variant::B) => ("Full-Width Sheet", "Expands cleanly across the content pane."),
        (Family::SeriesPanel, Variant::C) => ("Text-First Rail", "Compact header showing chapters right away."),
        (Family::SeriesPanel, Variant::D) => ("440px + Expand", "Core 440px rail + resize + Expand toggle."),

        // 13 Rows
        (Family::Rows, Variant::Current) => ("Mixed Dividers", "Mix of flat hairlines and boxed rows."),
        (Family::Rows, Variant::A) => ("Unified Hairlines", "Clean dividers with 3px progress bar."),
        (Family::Rows, Variant::B) => ("Individual Cards", "Separated rounded cards with 6px gaps."),
        (Family::Rows, Variant::C) => ("2px Status Rail", "Left rail colors unread, saved, and failed."),
        (Family::Rows, Variant::D) => ("Hairline + Rail", "Hairlines, 2px left rail, V1 status pills."),

        // 14 Settings Card
        (Family::SettingsCard, Variant::Current) => ("Plain Panel Card", "12px bordered panel card with hairline rows."),
        (Family::SettingsCard, Variant::A) => ("Card + Jump Pulse", "Adds left accent rail pulse on search jump."),
        (Family::SettingsCard, Variant::B) => ("Open Canvas", "Borderless rows sitting directly on bg."),
        (Family::SettingsCard, Variant::C) => ("Icon Tiles", "32px rounded leading icon tile per row."),
        (Family::SettingsCard, Variant::D) => ("Card + Tile + Pulse", "Grouped card, icon tile, V1 jump pulse."),

        // 15 Bulk & Undo
        (Family::BulkUndo, Variant::Current) => ("Plain Bar + Undo", "Surface bar paired with plain Undo strip."),
        (Family::BulkUndo, Variant::A) => ("Pill Dock", "Floating pill dock with shadow and actions."),
        (Family::BulkUndo, Variant::B) => ("Countdown Toast", "Status-coded toast with shrinking timer bar."),
        (Family::BulkUndo, Variant::C) => ("Top Inline Strip", "Pinned full-width top bar during selection."),
        (Family::BulkUndo, Variant::D) => ("12px Dock + Toast", "Floating 12px dock with timer undo toast."),

        // 16 Modals
        (Family::Modals, Variant::Current) => ("Ad-hoc Shells", "Mixed border radii and close buttons."),
        (Family::Modals, Variant::A) => ("Unified Modal", "12px shell, dimmed backdrop, Esc cap."),
        (Family::Modals, Variant::B) => ("Drawer First", "Non-blocking right-edge sheets for tools."),
        (Family::Modals, Variant::C) => ("Compact Menu", "Tight 8px context menus with 28px items."),
        (Family::Modals, Variant::D) => ("Modal+Drawer+Menu", "One cohesive neutral-rimmed overlay family."),

        // 17 Stats
        (Family::Stats, Variant::Current) => ("Flat KPI Boxes", "Surface boxes with mono labels and bars."),
        (Family::Stats, Variant::A) => ("Tick + Legend", "12px cards, delta pills, 5-step legend."),
        (Family::Stats, Variant::B) => ("Editorial Hairlines", "Large display numbers split by hairlines."),
        (Family::Stats, Variant::C) => ("Compact Pill Strip", "Inline pills keeping charts above the fold."),
        (Family::Stats, Variant::D) => ("Editorial + Delta", "Hairline KPIs, V1 delta pills, 5-step heat."),

        // 18 Reader & Empty
        (Family::ReaderEmpty, Variant::Current) => ("Solid Bar + Card", "Solid bottom bar and bordered empty card."),
        (Family::ReaderEmpty, Variant::A) => ("Pill Scrubber", "Translucent pill scrubber with live clock."),
        (Family::ReaderEmpty, Variant::B) => ("Slim Edge Bars", "Full-width 36px docked top/bottom chrome."),
        (Family::ReaderEmpty, Variant::C) => ("Side Filmstrip", "Toggleable mini thumbnail rail beside HUD."),
        (Family::ReaderEmpty, Variant::D) => ("Pill + Filmstrip", "Pill scrubber, slim header, filmstrip, empty."),

        // 19 Filters
        (Family::Filters, Variant::Current) => ("Low-Contrast Tri", "Plain tri-state boxes without clear colors."),
        (Family::Filters, Variant::A) => ("High-Contrast Tri", "Solid accent include with red wash exclude."),
        (Family::Filters, Variant::B) => ("Genre Pill Chips", "Wrap-friendly pills for fast multi-pick."),
        (Family::Filters, Variant::C) => ("Any / In / Out", "Dense 3-way segmented flag switch."),
        (Family::Filters, Variant::D) => ("V1 Pills + Summary", "Pill chips, Any/In/Out, Active Summary bar."),

        // 20 Extensions
        (Family::Extensions, Variant::Current) => ("Flat Legacy Row", "Plain row using legacy small buttons."),
        (Family::Extensions, Variant::A) => ("Semantic Pills", "Unified button with 18+ and Trusted pills."),
        (Family::Extensions, Variant::B) => ("2-Col Store Grid", "Rich card with health dot and full button."),
        (Family::Extensions, Variant::C) => ("Dense List", "Compact hairline list fitting 15+ sources."),
        (Family::Extensions, Variant::D) => ("Compact V1 Row", "Compact row, health dot, 18+/Trusted pills."),

        // 21 Trackers
        (Family::Trackers, Variant::Current) => ("Fallback Glyphs", "Legacy rows relying on OS star fallbacks."),
        (Family::Trackers, Variant::A) => ("Metric Strip", "4 clean cells with sync status and Unlink."),
        (Family::Trackers, Variant::B) => ("Inline Stepper", "Pill bar with -/+ decimal chapter stepper."),
        (Family::Trackers, Variant::C) => ("Expanded Card", "Shows dates, reread, private, and notes."),
        (Family::Trackers, Variant::D) => ("Strip + Stepper", "Metric strip, -/+ stepper, collapsible notes."),

        // 22 App Lock
        (Family::AppLock, Variant::Current) => ("Centered Emblem", "Solid backdrop with emblem and PIN field."),
        (Family::AppLock, Variant::A) => ("Card + Hello CTA", "Centered card, Hello primary, backoff pill."),
        (Family::AppLock, Variant::B) => ("Minimal Dot Pad", "Calm emblem with tactile PIN dot row."),
        (Family::AppLock, Variant::C) => ("Stealth Mode", "Hides branding and library counts entirely."),
        (Family::AppLock, Variant::D) => ("V1 Card + Stealth", "Card, Hello CTA, PIN dots, optional stealth."),
    }
}

fn family_matches_query(family: Family, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    let num_s = format!("{:02}", family.num());
    if num_s.contains(q)
        || family.key().to_lowercase().contains(q)
        || family.title().to_lowercase().contains(q)
        || family.group().label().to_lowercase().contains(q)
    {
        return true;
    }
    Variant::ALL.iter().any(|&v| {
        let (name, desc) = variant_meta(family, v);
        v.short_code().to_lowercase().contains(q)
            || name.to_lowercase().contains(q)
            || desc.to_lowercase().contains(q)
    })
}

fn edge_matches_query(style: EdgeStyle, q: &str) -> bool {
    q.is_empty()
        || style.code().to_lowercase().contains(q)
        || style.label().to_lowercase().contains(q)
        || edge_desc(style).to_lowercase().contains(q)
        || "edge surface border ring wash".contains(q)
}

fn override_matches_query(key: &str, title: &str, desc: &str, q: &str) -> bool {
    q.is_empty()
        || key.to_lowercase().contains(q)
        || title.to_lowercase().contains(q)
        || desc.to_lowercase().contains(q)
}

fn preview_box_rim(d: gpui::Div, r: &ResolvedDesign, pal: &ThemeSnapshot) -> gpui::Div {
    match r.edge_style {
        EdgeStyle::PureWash | EdgeStyle::ElevatedDot => d.border_1().border_color(pal.rim()),
        EdgeStyle::NeutralHairline => d.border_1().border_color(rgb(pal.line)),
        EdgeStyle::SolidFill => d,
        EdgeStyle::SoftGlowRim => d.border_1().border_color(theme::with_alpha(
            pal.accent,
            (r.max_accent_border_alpha * 255.).round() as u8,
        )),
        EdgeStyle::TopSpecular => d.border_1().border_color(pal.rim_strong()),
    }
}

fn pal_wash_rgba(pal: &ThemeSnapshot, color: u32) -> gpui::Rgba {
    theme::with_alpha(color, if pal.is_light { 0x24 } else { 0x29 })
}

fn mini_pill(label: &'static str, bg: u32, fg: u32, rad: f32) -> gpui::Div {
    div()
        .flex_none()
        .px(u(5.))
        .py(u(1.5))
        .rounded(u(rad))
        .bg(rgb(bg))
        .font_family(fonts::mono())
        .text_size(u(8.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(fg))
        .child(label)
}

fn mini_svg(path: &'static str, sz: f32, color: u32) -> gpui::Svg {
    gpui::svg().path(path).flex_none().size(u(sz)).text_color(rgb(color))
}

fn render_edge_swatch(style: EdgeStyle, pal: &ThemeSnapshot) -> gpui::Div {
    let inner = div()
        .h(u(26.))
        .w_full()
        .px(u(8.))
        .rounded(u(6.))
        .flex()
        .items_center()
        .justify_between()
        .gap(u(6.));
    let bar = div()
        .h(u(5.))
        .w(u(34.))
        .rounded_full()
        .bg(rgb(pal.accent_text));
    match style {
        EdgeStyle::PureWash => inner
            .bg(pal_wash_rgba(pal, pal.accent))
            .border_1()
            .border_color(pal.rim())
            .child(bar)
            .child(mini_svg("icons/check.svg", 9., pal.accent_text)),
        EdgeStyle::NeutralHairline => inner
            .bg(rgb(pal.surface))
            .border_1()
            .border_color(rgb(pal.line))
            .child(bar)
            .child(div().size(u(6.)).rounded_full().bg(rgb(pal.muted))),
        EdgeStyle::SolidFill => inner
            .bg(rgb(pal.hover))
            .child(bar)
            .child(div().size(u(6.)).rounded_full().bg(rgb(pal.accent))),
        EdgeStyle::ElevatedDot => inner
            .bg(rgb(pal.surface))
            .border_1()
            .border_color(pal.rim())
            .shadow_sm()
            .child(bar)
            .child(div().size(u(6.)).rounded_full().bg(rgb(pal.success))),
        EdgeStyle::SoftGlowRim => inner
            .bg(pal_wash_rgba(pal, pal.accent))
            .border_1()
            .border_color(theme::with_alpha(pal.accent, 0x5C))
            .child(bar)
            .child(mini_svg("icons/sparkle.svg", 9., pal.accent_text)),
        EdgeStyle::TopSpecular => inner
            .bg(rgb(pal.surface))
            .border_1()
            .border_color(pal.rim_strong())
            .border_t_2()
            .child(bar)
            .child(div().size(u(6.)).rounded_full().bg(rgb(pal.info))),
    }
}

/// Renders a miniature live component preview for any `(Family, Variant)` using the preview palette.
fn render_family_preview(
    family: Family,
    variant: Variant,
    spec: &DesignSpec,
    pal: &ThemeSnapshot,
) -> gpui::Div {
    let mut temp = spec.clone();
    temp.families.set(family, variant);
    let r = temp.resolve();
    let frame = div()
        .w_full()
        .h(u(54.))
        .px(u(8.))
        .py(u(6.))
        .rounded(u(r.radii.ctrl.min(10.)))
        .bg(rgb(pal.bg))
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center();

    let body = match family {
        Family::Tokens => {
            let b_rad = match variant {
                Variant::Current | Variant::A => r.radii.pill,
                Variant::B | Variant::D => r.radii.badge,
                Variant::C => r.radii.ctrl,
            };
            let btn_rad = match variant {
                Variant::Current | Variant::A => r.radii.pill,
                Variant::B => r.radii.btn,
                Variant::C | Variant::D => r.radii.ctrl,
            };
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(u(6.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(4.))
                        .child(mini_pill("OK", pal.success_wash, pal.success, b_rad))
                        .child(mini_pill("Warn", pal.warning_wash, pal.warning, b_rad))
                        .child(mini_pill("Err", pal.danger_wash, pal.danger_text, b_rad)),
                )
                .child(
                    div()
                        .h(u(16.))
                        .w(u(84.))
                        .rounded(u(btn_rad))
                        .bg(rgb(pal.accent))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(u(8.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::on(pal.accent)))
                        .child(format!("{:.0}/{:.0}/{:.0}px", r.radii.badge, r.radii.btn, r.radii.card)),
                )
        }
        Family::Chrome => {
            let h = r.titlebar_height_px.min(34.) * 0.72;
            let bar = div()
                .w_full()
                .h(u(h))
                .px(u(6.))
                .bg(rgb(if variant == Variant::B { pal.panel_bg } else { pal.surface }))
                .when(variant != Variant::B, |d| d.border_b_1().border_color(rgb(pal.rule)))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(4.))
                        .when(matches!(variant, Variant::A | Variant::C | Variant::D), |d| {
                            d.child(div().text_size(u(9.)).font_weight(FontWeight::BOLD).text_color(rgb(pal.accent_text)).child("玄"))
                        })
                        .child(
                            div()
                                .font_family(fonts::mono())
                                .text_size(u(8.))
                                .text_color(rgb(pal.muted))
                                .child(if matches!(variant, Variant::A | Variant::D) { "Updates / Ch.42" } else { "KuroYomi" }),
                        ),
                )
                .child(div().w(u(18.)).h(u(3.)).rounded_full().bg(rgb(pal.line)));
            div()
                .w_full()
                .h_full()
                .flex()
                .flex_col()
                .justify_between()
                .child(bar)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .justify_end()
                        .child(div().w(u(r.scrollbar_idle_px)).h(u(14.)).rounded_full().bg(rgb(pal.accent_text))),
                )
        }
        Family::Sidebar => {
            let row_h = (r.sidebar_row_height_px * 0.56).clamp(14., 20.);
            let active = div()
                .w_full()
                .h(u(row_h))
                .px(u(6.))
                .rounded(u(r.radii.btn))
                .flex()
                .items_center()
                .justify_between()
                .when(matches!(variant, Variant::A | Variant::D), |d| {
                    d.bg(pal_wash_rgba(pal, pal.accent)).border_l_2().border_color(rgb(pal.accent))
                })
                .when(variant == Variant::B, |d| {
                    d.bg(rgb(pal.surface)).border_1().border_color(if r.allows_colored_outer_ring {
                        theme::with_alpha(pal.accent, (r.max_accent_border_alpha * 255.).round() as u8)
                    } else {
                        rgb(pal.line)
                    })
                })
                .when(matches!(variant, Variant::Current | Variant::C), |d| d.bg(rgb(pal.surface)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(4.))
                        .child(div().text_size(u(8.5)).text_color(rgb(pal.accent_text)).child("書"))
                        .child(div().text_size(u(8.5)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal.text)).child("Library")),
                )
                .child(match r.overrides.sidebar_counter_style {
                    SidebarCounterStyle::Dot => div().flex_none().size(u(6.)).rounded_full().bg(rgb(pal.accent)),
                    SidebarCounterStyle::QuietWash => mini_pill("99+", pal.wash, pal.accent_text, r.inline_count_pill_radius),
                    SidebarCounterStyle::SolidPill => {
                        if variant == Variant::D {
                            mini_pill("99+", pal.wash, pal.accent_text, r.inline_count_pill_radius)
                        } else {
                            mini_pill("99+", pal.accent, theme::on(pal.accent), r.inline_count_pill_radius)
                        }
                    }
                });
            let idle = div()
                .w_full()
                .h(u(row_h))
                .px(u(6.))
                .flex()
                .items_center()
                .gap(u(4.))
                .child(div().text_size(u(8.5)).text_color(rgb(pal.faint)).child("更"))
                .child(div().text_size(u(8.5)).text_color(rgb(pal.muted)).child("Updates"));
            div().w_full().flex().flex_col().gap(u(2.)).child(active).child(idle)
        }
        Family::Headers => {
            let title_sz = if variant == Variant::C { 12. } else { 15. };
            div()
                .w_full()
                .pb(u(4.))
                .when(matches!(variant, Variant::A | Variant::D), |d| {
                    d.border_b_1().border_color(rgb(pal.rule))
                })
                .flex()
                .items_center()
                .justify_between()
                .gap(u(6.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(u(1.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(u(4.))
                                .child(div().font_family(fonts::display()).font_weight(FontWeight::EXTRA_BOLD).text_size(u(title_sz)).text_color(rgb(pal.text)).child("LIBRARY"))
                                .when(matches!(variant, Variant::A | Variant::D), |d| {
                                    d.child(mini_pill("14", pal.wash, pal.accent_text, r.inline_count_pill_radius))
                                }),
                        )
                        .when(matches!(variant, Variant::B | Variant::D), |d| {
                            d.child(div().font_family(fonts::mono()).text_size(u(7.5)).text_color(rgb(pal.muted)).child("213 series"))
                        }),
                )
                .when(matches!(variant, Variant::C | Variant::D), |d| {
                    d.child(mini_pill("Update", pal.accent, theme::on(pal.accent), r.radii.btn))
                })
        }
        Family::Buttons => {
            let b_rad = match variant {
                Variant::Current | Variant::A => r.radii.pill,
                Variant::C => r.radii.ctrl,
                Variant::B | Variant::D => r.radii.btn,
            };
            let d_bg = if variant == Variant::Current { pal.surface } else { pal.danger_wash };
            let d_fg = if variant == Variant::Current { pal.muted } else { pal.danger_text };
            div()
                .flex()
                .items_center()
                .gap(u(4.))
                .child(mini_pill("Update", pal.accent, theme::on(pal.accent), b_rad))
                .child(mini_pill("Delete", d_bg, d_fg, b_rad))
                .when(matches!(variant, Variant::B | Variant::D), |d| {
                    d.child(mini_pill("Confirm?", pal.danger, theme::on(pal.danger), b_rad))
                })
        }
        Family::Toggles => {
            let (tw, th, knob, chk, txt) = match variant {
                Variant::B => (28., 16., 11., true, false),
                Variant::C => (24., 13., 9., false, true),
                Variant::D => (26., 14., 10., true, false),
                Variant::Current | Variant::A => (24., 13., 9., false, false),
            };
            div()
                .flex()
                .items_center()
                .gap(u(6.))
                .when(txt, |d| d.child(div().font_family(fonts::mono()).text_size(u(8.)).text_color(rgb(pal.accent_text)).child("ON")))
                .child(
                    div()
                        .w(u(tw))
                        .h(u(th))
                        .p(u(2.))
                        .rounded_full()
                        .bg(rgb(pal.accent))
                        .flex()
                        .items_center()
                        .justify_end()
                        .child(
                            div()
                                .size(u(knob))
                                .rounded_full()
                                .bg(rgb(theme::on(pal.accent)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(chk, |d| d.child(mini_svg("icons/check.svg", 7., pal.accent))),
                        ),
                )
                .when(matches!(variant, Variant::A | Variant::D), |d| {
                    d.child(
                        div()
                            .size(u(12.))
                            .rounded(u(r.radii.badge.min(4.)))
                            .bg(rgb(pal.accent))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(mini_svg("icons/check.svg", 8., theme::on(pal.accent))),
                    )
                    .child(
                        div()
                            .size(u(12.))
                            .rounded_full()
                            .bg(pal_wash_rgba(pal, pal.accent))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(div().size(u(5.)).rounded_full().bg(rgb(pal.accent))),
                    )
                })
        }
        Family::NavControls => {
            let (seg_r, seg_bg, seg_fg) = match variant {
                Variant::Current => (r.radii.pill, pal.text, pal.bg),
                Variant::A => (r.radii.pill, pal.accent, theme::on(pal.accent)),
                Variant::C => (r.radii.ctrl, pal.text, pal.bg),
                Variant::B | Variant::D => (r.radii.ctrl, pal.accent, theme::on(pal.accent)),
            };
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(u(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(6.))
                        .child(
                            div()
                                .relative()
                                .px(u(6.))
                                .py(u(2.))
                                .rounded(u(if variant == Variant::C { 0. } else { r.radii.btn }))
                                .when(matches!(variant, Variant::Current | Variant::D), |d| d.bg(rgb(pal.surface)))
                                .when(variant == Variant::A, |d| d.bg(rgb(pal.wash)))
                                .text_size(u(8.5))
                                .text_color(rgb(pal.text))
                                .child("All")
                                .when(r.scope_tab_bottom_bar || variant == Variant::C, |d| {
                                    d.child(div().absolute().bottom(u(0.)).left(u(3.)).right(u(3.)).h(u(2.)).bg(rgb(pal.accent)))
                                }),
                        )
                        .child(
                            div()
                                .p(u(2.))
                                .rounded(u(seg_r))
                                .bg(rgb(pal.surface))
                                .flex()
                                .gap(u(2.))
                                .child(mini_pill("Grid", seg_bg, seg_fg, (seg_r - 1.).max(0.)))
                                .child(mini_pill("List", pal.surface, pal.muted, (seg_r - 1.).max(0.))),
                        ),
                )
        }
        Family::Inputs => {
            let i_rad = match variant {
                Variant::Current | Variant::A => r.radii.pill,
                Variant::C => 2.,
                Variant::B | Variant::D => r.radii.ctrl,
            };
            div()
                .w_full()
                .h(u(22.))
                .px(u(7.))
                .rounded(u(i_rad))
                .bg(rgb(pal.surface))
                .when(variant == Variant::B, |d| {
                    d.border_1().border_color(if r.allows_colored_outer_ring {
                        theme::with_alpha(pal.accent, (r.max_accent_border_alpha * 255.).round() as u8)
                    } else {
                        pal.rim_strong()
                    })
                })
                .when(r.input_bottom_accent_line, |d| d.border_b_2().border_color(rgb(pal.accent)))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(u(4.))
                        .child(mini_svg("icons/search.svg", 9., pal.faint))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(u(8.5))
                                .text_color(rgb(pal.faint))
                                .child(if r.overrides.use_dial_picker { "Search / Dial..." } else { "Search library..." }),
                        ),
                )
                .child(mini_pill("Ctrl K", pal.hover, pal.muted, 3.))
        }
        Family::Palette => div()
            .w_full()
            .p(u(4.))
            .rounded(u(r.radii.ctrl))
            .bg(rgb(pal.surface))
            .flex()
            .flex_col()
            .gap(u(2.))
            .when(matches!(variant, Variant::A | Variant::D), |d| {
                d.child(div().font_family(fonts::mono()).text_size(u(7.)).text_color(rgb(pal.faint)).child("SERIES"))
            })
            .child(
                div()
                    .w_full()
                    .px(u(5.))
                    .py(u(3.))
                    .rounded(u(r.radii.btn))
                    .bg(pal_wash_rgba(pal, pal.accent))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(u(4.))
                            .when(matches!(variant, Variant::B | Variant::D), |d| {
                                d.child(div().flex_none().w(u(8.)).h(u(11.)).rounded(u(2.)).bg(rgb(pal.accent)))
                            })
                            .child(div().min_w_0().truncate().text_size(u(8.5)).text_color(rgb(pal.text)).child("Solo Leveling")),
                    )
                    .child(div().font_family(fonts::mono()).text_size(u(7.5)).text_color(rgb(pal.muted)).child(if variant == Variant::Current { "Open" } else { "Enter" })),
            ),
        Family::Cards => {
            let framed = matches!(variant, Variant::B | Variant::D);
            let card = div()
                .h(u(42.))
                .w(u(92.))
                .flex()
                .items_center()
                .gap(u(6.))
                .when(framed, |d| {
                    preview_box_rim(d.p(u(4.)).rounded(u(r.radii.btn)).bg(rgb(pal.surface)), &r, pal)
                });
            card.child(
                div()
                    .relative()
                    .w(u(24.))
                    .h_full()
                    .rounded(u(4.))
                    .bg(rgb(pal.hover))
                    .overflow_hidden()
                    .child(div().absolute().top(u(2.)).left(u(2.)).px(u(2.5)).rounded(u(r.corner_unread_radius.min(4.))).bg(rgb(pal.accent)).font_family(fonts::mono()).text_size(u(6.5)).text_color(rgb(theme::on(pal.accent))).child("3"))
                    .when(matches!(variant, Variant::A | Variant::D), |d| {
                        d.child(div().absolute().bottom(u(0.)).left(u(0.)).right(u(0.)).h(u(2.)).bg(rgb(pal.bg)).child(div().h_full().w(gpui::relative(0.7)).bg(rgb(pal.accent))))
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(u(2.))
                    .child(div().truncate().text_size(u(8.5)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal.text)).child("Title"))
                    .child(div().font_family(fonts::mono()).text_size(u(7.5)).text_color(rgb(pal.muted)).child(if variant == Variant::C { "Scrim" } else { "48 / 60" })),
            )
        }
        Family::Updates => div()
            .w_full()
            .flex()
            .flex_col()
            .gap(u(3.))
            .when(matches!(variant, Variant::A | Variant::D), |d| {
                d.child(div().font_family(fonts::mono()).text_size(u(7.)).text_color(rgb(pal.muted)).child("TODAY - 2 SERIES"))
            })
            .child(
                div()
                    .w_full()
                    .px(u(5.))
                    .py(u(3.))
                    .rounded(u(r.radii.btn))
                    .bg(rgb(pal.surface))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(u(4.))
                    .child(div().truncate().text_size(u(8.5)).text_color(rgb(pal.text)).child(if variant == Variant::C { "Ch. 142 - 2h" } else { "Ch. 142" }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(3.))
                            .when(matches!(variant, Variant::B | Variant::D), |d| {
                                d.child(mini_pill("+3 new", pal.wash, pal.accent_text, r.radii.badge))
                            })
                            .when(matches!(variant, Variant::A | Variant::D), |d| {
                                d.child(mini_pill("DL", pal.surface, pal.body, r.radii.btn))
                            }),
                    ),
            ),
        Family::SeriesPanel => div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(u(6.))
            .px(u(5.))
            .py(u(4.))
            .rounded(u(r.radii.btn))
            .bg(rgb(pal.panel_bg))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(5.))
                    .child(div().w(u(16.)).h(u(24.)).rounded(u(3.)).bg(rgb(pal.accent)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(u(2.))
                            .child(div().font_family(fonts::mono()).text_size(u(7.5)).text_color(rgb(pal.text)).child(if variant == Variant::B { "Full width" } else { "440px rail" }))
                            .child(mini_pill("Resume", pal.accent, theme::on(pal.accent), r.hero_cta_radius)),
                    ),
            )
            .when(r.series_panel_supports_expand, |d| {
                d.child(mini_pill("Expand", pal.surface, pal.muted, r.radii.btn))
            }),
        Family::Rows => div()
            .w_full()
            .flex()
            .flex_col()
            .gap(u(if variant == Variant::B { 4. } else { 0. }))
            .child(
                div()
                    .w_full()
                    .h(u(17.))
                    .px(u(6.))
                    .when(variant == Variant::B, |d| d.rounded(u(4.)).bg(rgb(pal.surface)))
                    .when(r.row_status_rail, |d| d.border_l_2().border_color(rgb(pal.accent)))
                    .when(variant != Variant::B, |d| d.border_b_1().border_color(rgb(pal.rule)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_size(u(8.5)).text_color(rgb(pal.text)).child("Ch. 48"))
                    .child(mini_pill("Saved", pal.success_wash, pal.success, r.status_badge_radius)),
            )
            .child(
                div()
                    .w_full()
                    .h(u(17.))
                    .px(u(6.))
                    .rounded(u(if variant == Variant::B { 4. } else { 0. }))
                    .bg(rgb(pal.danger_wash))
                    .when(r.row_status_rail, |d| d.border_l_2().border_color(rgb(pal.danger)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_size(u(8.5)).text_color(rgb(pal.body)).child("Ch. 47"))
                    .child(mini_pill("Retry", pal.danger_wash, pal.danger_text, r.status_badge_radius)),
            ),
        Family::SettingsCard => {
            let box_el = div()
                .w_full()
                .px(u(6.))
                .py(u(5.))
                .when(variant != Variant::B, |d| {
                    preview_box_rim(d.rounded(u(r.radii.btn)).bg(rgb(pal.panel_bg)), &r, pal)
                })
                .when(r.settings_jump_bar, |d| d.border_l_2().border_color(rgb(pal.accent)))
                .flex()
                .items_center()
                .gap(u(6.));
            box_el
                .when(matches!(variant, Variant::C | Variant::D), |d| {
                    d.child(
                        div()
                            .size(u(18.))
                            .rounded(u(4.))
                            .bg(rgb(pal.surface))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(mini_svg("icons/layout.svg", 9., pal.muted)),
                    )
                })
                .child(div().flex_1().min_w_0().truncate().text_size(u(8.5)).text_color(rgb(pal.text)).child("Appearance"))
                .child(div().w(u(16.)).h(u(9.)).rounded_full().bg(rgb(pal.accent)))
        }
        Family::BulkUndo => {
            let dock_r = if variant == Variant::A { r.radii.pill } else { r.radii.btn };
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(u(4.))
                .child(
                    div()
                        .w_full()
                        .px(u(6.))
                        .py(u(3.))
                        .rounded(u(dock_r))
                        .bg(rgb(pal.surface))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().font_family(fonts::mono()).text_size(u(8.)).text_color(rgb(pal.accent_text)).child("3 selected"))
                        .child(mini_pill("Remove", pal.danger_wash, pal.danger_text, r.radii.btn)),
                )
                .when(matches!(variant, Variant::B | Variant::D), |d| {
                    d.child(div().w_full().h(u(3.)).rounded_full().bg(rgb(pal.hover)).child(div().h_full().w(gpui::relative(0.6)).rounded_full().bg(rgb(pal.accent))))
                })
        }
        Family::Modals => preview_box_rim(
            div()
                .w_full()
                .p(u(6.))
                .rounded(u(if variant == Variant::C { r.radii.btn } else { r.radii.ctrl }))
                .bg(rgb(pal.surface))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(4.))
                        .child(div().text_size(u(8.5)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal.text)).child(if variant == Variant::B { "Drawer" } else if variant == Variant::C { "Menu" } else { "Confirm" })),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(3.))
                        .child(mini_pill("Esc", pal.hover, pal.muted, 3.))
                        .child(mini_pill("OK", pal.accent, theme::on(pal.accent), r.radii.btn)),
                ),
            &r,
            pal,
        ),
        Family::Stats => {
            if variant == Variant::C {
                div()
                    .flex()
                    .items_center()
                    .gap(u(4.))
                    .child(mini_pill("213 series", pal.surface, pal.text, r.radii.pill))
                    .child(mini_pill("42h read", pal.wash, pal.accent_text, r.radii.pill))
            } else {
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(u(6.))
                    .child(
                        div()
                            .flex_1()
                            .when(matches!(variant, Variant::B | Variant::D), |d| d.border_r_1().border_color(rgb(pal.rule)))
                            .flex()
                            .flex_col()
                            .child(div().font_family(fonts::display()).text_size(u(14.)).font_weight(FontWeight::BOLD).text_color(rgb(pal.text)).child("213"))
                            .child(div().font_family(fonts::mono()).text_size(u(7.)).text_color(rgb(pal.muted)).child("SERIES")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(2.))
                            .when(matches!(variant, Variant::A | Variant::D), |d| {
                                d.child(mini_pill("+18", pal.success_wash, pal.success, r.status_badge_radius))
                            })
                            .children([0.2f32, 0.45, 0.7, 1.0].into_iter().map(|a| {
                                div().size(u(7.)).rounded(u(2.)).bg(theme::with_alpha(pal.accent, (a * 255.) as u8))
                            })),
                    )
            }
        }
        Family::ReaderEmpty => div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(u(5.))
            .child(
                div()
                    .flex_1()
                    .h(u(22.))
                    .px(u(8.))
                    .rounded(u(if variant == Variant::B { 3. } else { r.radii.pill }))
                    .bg(rgb(pal.surface))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().font_family(fonts::mono()).text_size(u(8.)).text_color(rgb(pal.text)).child("12 / 24"))
                    .child(div().w(u(28.)).h(u(3.)).rounded_full().bg(rgb(pal.accent))),
            )
            .when(matches!(variant, Variant::C | Variant::D) || r.overrides.reader_filmstrip_default, |d| {
                d.child(
                    div()
                        .flex()
                        .gap(u(2.))
                        .child(div().w(u(6.)).h(u(14.)).rounded(u(2.)).bg(rgb(pal.accent)))
                        .child(div().w(u(6.)).h(u(14.)).rounded(u(2.)).bg(rgb(pal.hover))),
                )
            }),
        Family::Filters => div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(4.))
            .child(mini_pill("Action", pal.accent, theme::on(pal.accent), r.radii.pill))
            .child(
                mini_pill("Gore", pal.danger_wash, pal.danger_text, r.radii.pill)
                    .when(r.drawer_genre_exclude_strikethrough, |d| d.line_through()),
            )
            .when(matches!(variant, Variant::C | Variant::D), |d| {
                d.child(mini_pill("Any/In/Out", pal.surface, pal.muted, r.radii.btn))
            }),
        Family::Extensions => preview_box_rim(
            div()
                .w_full()
                .px(u(6.))
                .py(u(5.))
                .rounded(u(r.radii.btn))
                .bg(rgb(pal.surface))
                .flex()
                .items_center()
                .justify_between()
                .gap(u(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(4.))
                        .when(matches!(variant, Variant::B | Variant::D), |d| {
                            d.child(div().size(u(6.)).rounded_full().bg(rgb(pal.success)))
                        })
                        .child(div().text_size(u(8.5)).text_color(rgb(pal.text)).child("MangaDex"))
                        .when(variant != Variant::Current, |d| {
                            d.child(mini_pill("18+", pal.danger_wash, pal.danger_text, r.status_badge_radius))
                        }),
                )
                .child(mini_pill("Open", pal.wash, pal.accent_text, r.radii.btn)),
            &r,
            pal,
        ),
        Family::Trackers => div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(3.))
            .child(mini_pill("- 48.5/120 +", pal.wash, pal.accent_text, r.radii.btn))
            .child(mini_pill("8.5/10", pal.warning_wash, pal.warning, r.radii.btn))
            .when(matches!(variant, Variant::A | Variant::C | Variant::D), |d| {
                d.child(mini_pill("Unlink", pal.danger_wash, pal.danger_text, r.radii.btn))
            }),
        Family::AppLock => preview_box_rim(
            div()
                .w_full()
                .px(u(8.))
                .py(u(5.))
                .rounded(u(r.radii.btn))
                .bg(rgb(pal.panel_bg))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(5.))
                        .when(r.lock_show_brand, |d| {
                            d.child(div().text_size(u(10.)).font_weight(FontWeight::BOLD).text_color(rgb(pal.accent_text)).child("玄"))
                        })
                        .when(!r.lock_show_brand, |d| {
                            d.child(mini_svg("icons/eye-off.svg", 10., pal.muted))
                        })
                        .child(
                            div()
                                .flex()
                                .gap(u(3.))
                                .children((0..4).map(|i| {
                                    div().size(u(5.)).rounded_full().bg(rgb(if i < 2 { pal.accent } else { pal.line }))
                                })),
                        ),
                )
                .child(mini_pill("Hello", pal.accent, theme::on(pal.accent), r.radii.btn)),
            &r,
            pal,
        ),
    };

    frame.child(body)
}

impl Settings {
    fn preview_palette_snapshot(&self, cx: &gpui::App) -> ThemeSnapshot {
        let p = self.store.read(cx).prefs();
        if self.design_preview_palette.is_empty() {
            theme::preview_snapshot(&p.theme, &p.accent, p.pure_black)
        } else {
            theme::preview_snapshot(self.design_preview_palette, "", false)
        }
    }

    fn apply_design_spec(&mut self, mut spec: DesignSpec, preserve_preset_id: bool, cx: &mut Context<Self>) {
        if !preserve_preset_id {
            self.design_note.clear();
            self.design_note_is_err = false;
            spec.preset_id = if spec.customized_count() == 0 {
                design::DEFAULT_PRESET_ID.to_string()
            } else {
                "custom".to_string()
            };
        }
        let raw = if spec == DesignSpec::default() {
            String::new()
        } else {
            design::to_json(&spec)
        };
        design::set_spec(spec);
        self.store.update(cx, |s, cx| {
            s.edit_prefs(cx, |p| p.design_spec_json = raw);
        });
        cx.refresh_windows();
    }

    fn reset_design_to_default(&mut self, cx: &mut Context<Self>) {
        self.confirm_design_reset = false;
        self.confirm_task = None;
        self.design_note_is_err = false;
        self.design_note = "Reset all settings to KuroYomi Default (V1 Pure Tinted Wash).".into();
        self.apply_design_spec(DesignSpec::default(), true, cx);
        cx.emit(SettingsEvent::Toast {
            message: "Design reset to KuroYomi Default.".into(),
            is_error: false,
        });
    }

    fn copy_design_json(&mut self, cx: &mut Context<Self>) {
        let json = design::export_current_json();
        cx.write_clipboard(gpui::ClipboardKind::Standard, gpui::ClipboardItem::new_string(json));
        self.design_note_is_err = false;
        self.design_note = "Copied Design Studio JSON to clipboard.".into();
        cx.emit(SettingsEvent::Toast {
            message: "Copied Design Studio JSON to clipboard.".into(),
            is_error: false,
        });
        cx.notify();
    }

    pub(in crate::settings) fn import_design_json(&mut self, raw: &str, cx: &mut Context<Self>) {
        match design::validate_import_json(raw) {
            Ok((spec, warnings)) => {
                self.design_import.update(cx, |i, cx| i.clear(cx));
                self.design_import_open = false;
                self.design_note_is_err = false;
                self.design_note = if warnings.is_empty() {
                    "Applied Design Studio JSON.".into()
                } else {
                    format!("Applied with warnings: {}", warnings.join(" "))
                };
                self.apply_design_spec(spec, true, cx);
                cx.emit(SettingsEvent::Toast {
                    message: "Design Studio JSON applied.".into(),
                    is_error: false,
                });
            }
            Err(e) => {
                self.design_note_is_err = true;
                self.design_note = e;
                cx.notify();
            }
        }
    }

    /// Compact floating palette preview switcher + status pill pinned above the bottom-right corner.
    pub(in crate::settings) fn design_studio_floating_bar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let r = design::resolved();
        let custom_n = r.customized_count;
        let status_text = if custom_n == 0 {
            "22/22 · Default".to_string()
        } else {
            format!("22/22 · {custom_n} custom")
        };
        let switcher = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(2.))
            .children(PREVIEW_PALETTES.iter().enumerate().map(|(i, &(id, lbl))| {
                let on = self.design_preview_palette == id;
                choice_item(("ds-float-pal", i), lbl, on)
                    .h(u(24.))
                    .px(u(9.))
                    .tooltip(move |_, cx| {
                        let tip = if id.is_empty() {
                            "Preview using your active app theme"
                        } else {
                            "Preview mini-cards with this palette only (app theme unchanged)"
                        };
                        cx.new(|_| crate::Tip(tip.into())).into()
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.design_preview_palette = id;
                        cx.notify();
                    }))
            }));
        let preview_only = !self.design_preview_palette.is_empty();
        div()
            .absolute()
            .bottom(u(14.))
            .right(u(PAD + 8.))
            .left(u(28.))
            .flex()
            .justify_end()
            .child(ui::apply_overlay_rim_stateful(
                div()
                    .max_w_full()
                    .px(u(10.))
                    .py(u(6.))
                    .rounded(u(r.radii.card))
                    .bg(rgb(theme::panel_bg()))
                    .shadow_lg()
                    .occlude()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .child(ui::status_pill(
                        status_text,
                        if custom_n == 0 { ui::StatusTone::Neutral } else { ui::StatusTone::Accent },
                    ))
                    .when(preview_only, |d| {
                        d.child(ui::status_pill("Preview only", ui::StatusTone::Warn))
                    })
                    .child(div().w(gpui::px(1.)).h(u(16.)).bg(rgb(theme::rule())))
                    .child(div().font_family(fonts::mono()).text_size(u(10.)).text_color(rgb(theme::muted())).child("PREVIEW"))
                    .child(switcher),
                &r,
            ))
    }

    pub(in crate::settings) fn page_design_studio(&mut self, _window: &Window, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let spec = (*design::current()).clone();
        let resolved = design::resolved();
        let pal = self.preview_palette_snapshot(cx);
        let q = self.design_search_query.clone();
        let custom_n = spec.customized_count();
        let status_label = if custom_n == 0 {
            "22/22 set · Default".to_string()
        } else {
            format!("22/22 set · {custom_n} customized")
        };

        let reset_all_armed = self.confirm_design_reset;
        let toolbar_card = div()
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
                    .gap(u(8.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(6.))
                            .child(ui::status_pill(
                                status_label,
                                if custom_n == 0 { ui::StatusTone::Neutral } else { ui::StatusTone::Accent },
                            ))
                            .child(ui::status_pill(
                                format!("{} {}", spec.edge_style.code(), spec.edge_style.label()),
                                ui::StatusTone::Info,
                            ))
                            .when(!self.design_preview_palette.is_empty(), |d| {
                                d.child(ui::status_pill("Preview only", ui::StatusTone::Warn))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(6.))
                            .child(
                                ui::action_button_compact("ds-copy-json", "Copy JSON", ButtonTone::Secondary)
                                    .on_click(cx.listener(|this, _, _, cx| this.copy_design_json(cx))),
                            )
                            .child(
                                ui::action_button_compact(
                                    "ds-paste-toggle",
                                    if self.design_import_open { "Hide paste" } else { "Paste JSON" },
                                    if self.design_import_open { ButtonTone::AccentText } else { ButtonTone::Secondary },
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.design_import_open = !this.design_import_open;
                                    cx.notify();
                                })),
                            )
                            .child(
                                ui::confirm_button_compact(
                                    "ds-reset-all",
                                    "Reset all to KuroYomi Default",
                                    "Confirm reset?",
                                    reset_all_armed,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if !this.confirm_design_reset {
                                        this.clear_confirms();
                                        this.confirm_design_reset = true;
                                        this.arm_confirm_timer(cx);
                                        return cx.notify();
                                    }
                                    this.reset_design_to_default(cx);
                                })),
                            ),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .child(div().flex_1().min_w_0().child(self.design_search.clone()))
                    .when(!q.is_empty(), |d| {
                        d.child(
                            ui::action_button_compact("ds-search-clear", "Clear", ButtonTone::Secondary)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.design_search_query.clear();
                                    this.design_search.update(cx, |i, cx| i.clear(cx));
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .when(self.design_import_open, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(8.))
                        .child(div().flex_1().min_w(u(220.)).max_w_full().child(self.design_import.clone()))
                        .child(
                            ui::action_button_compact("ds-import-apply", "Apply JSON", ButtonTone::Primary)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let raw = this.design_import.read(cx).text.clone();
                                    this.import_design_json(&raw, cx);
                                })),
                        )
                        .child(
                            ui::action_button_compact("ds-import-clip", "From clipboard", ButtonTone::Secondary)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let raw = cx.read_clipboard(gpui::ClipboardKind::Standard).and_then(|c| c.text()).unwrap_or_default();
                                    if raw.trim().is_empty() {
                                        this.design_note_is_err = true;
                                        this.design_note = "Clipboard is empty.".into();
                                        cx.notify();
                                    } else {
                                        this.import_design_json(&raw, cx);
                                    }
                                })),
                        ),
                )
            })
            .when(!self.design_note.is_empty(), |d| {
                d.child(if self.design_note_is_err {
                    warn_line(&self.design_note)
                } else {
                    note_line(&self.design_note)
                })
            })
            .when_some(design::last_error(), |d, msg| d.child(warn_line(&msg)));

        let mut out = vec![section("Studio controls", "", one(toolbar_card))];

        // Automatic conflict harmonization hints.
        let conflict_card = div()
            .w_full()
            .py(u(10.))
            .flex()
            .flex_col()
            .gap(u(6.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .child(ui::status_pill(
                        if resolved.allows_colored_outer_ring {
                            format!("{} alpha cap {:.0}%", resolved.edge_style.code(), resolved.max_accent_border_alpha * 100.)
                        } else {
                            format!("{} neutral rings only", resolved.edge_style.code())
                        },
                        if resolved.notes.is_empty() { ui::StatusTone::Ok } else { ui::StatusTone::Warn },
                    ))
                    .child(
                        div()
                            .font_family(fonts::mono())
                            .text_size(u(11.))
                            .text_color(rgb(theme::muted()))
                            .child(format!(
                                "Radii {:.1} / {:.1} / {:.1} / {:.1} px",
                                resolved.radii.badge, resolved.radii.btn, resolved.radii.ctrl, resolved.radii.card
                            )),
                    ),
            )
            .when(resolved.notes.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(u(12.))
                        .text_color(rgb(theme::muted()))
                        .child("No active conflicts — all §4D rules are harmonized cleanly."),
                )
            })
            .children(resolved.notes.iter().map(|note| warn_line(note)));
        out.push(section("Conflict resolution", "", one(conflict_card)));

        // V1–V6 Edge & Surface Picker.
        let visible_edges: Vec<EdgeStyle> = EdgeStyle::ALL
            .into_iter()
            .filter(|&st| edge_matches_query(st, &q))
            .collect();
        if !visible_edges.is_empty() {
            let edge_customized = spec.edge_style != EdgeStyle::PureWash;
            let spec_for_edge = spec.clone();
            let edge_body = div()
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
                        .gap(u(8.))
                        .child(label(
                            "Edge & surface treatment",
                            "V1 Pure Tinted Wash is default and avoids opaque colored curved outer borders.",
                        ))
                        .when(edge_customized, |d| {
                            let base_spec = spec_for_edge.clone();
                            d.child(
                                ui::action_button_compact("ds-edge-reset", "Reset item", ButtonTone::Secondary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let mut next = base_spec.clone();
                                        next.edge_style = EdgeStyle::PureWash;
                                        this.apply_design_spec(next, false, cx);
                                    })),
                            )
                        }),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_wrap()
                        .gap(u(10.))
                        .children(visible_edges.into_iter().map(|style| {
                            let on = spec.edge_style == style;
                            let is_def = style == EdgeStyle::PureWash;
                            let next_spec = {
                                let mut s = spec.clone();
                                s.edge_style = style;
                                s
                            };
                            let tip: SharedString = format!("{} {} — {}", style.code(), style.label(), edge_desc(style)).into();
                            div()
                                .id(SharedString::from(format!("ds-edge-{}", style.code())))
                                .flex_1()
                                .min_w(u(220.))
                                .max_w_full()
                                .p(u(10.))
                                .rounded(u(resolved.radii.card))
                                .bg(if on { theme::wash_rgba(theme::accent()) } else { rgb(theme::bg()) })
                                .border_1()
                                .border_color(if on && resolved.allows_colored_outer_ring {
                                    theme::with_alpha(theme::accent(), (resolved.max_accent_border_alpha * 255.).round() as u8)
                                } else if on {
                                    theme::rim_strong()
                                } else {
                                    rgb(theme::line())
                                })
                                .flex()
                                .flex_col()
                                .gap(u(8.))
                                .cursor_pointer()
                                .hover(|s| s.border_color(theme::rim_strong()))
                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.apply_design_spec(next_spec.clone(), false, cx);
                                }))
                                .child(render_edge_swatch(style, &pal))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(u(6.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(u(6.))
                                                .min_w_0()
                                                .child(ui::status_pill(style.code(), if on { ui::StatusTone::Accent } else { ui::StatusTone::Neutral }))
                                                .child(div().min_w_0().truncate().text_size(u(12.5)).font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM }).child(style.label())),
                                        )
                                        .when(is_def && !on, |d| d.child(div().font_family(fonts::mono()).text_size(u(9.5)).text_color(rgb(theme::faint())).child("Default")))
                                        .when(on, |d| d.child(mini_svg("icons/check.svg", 11., theme::accent_text()))),
                                )
                                .child(
                                    div()
                                        .text_size(u(11.5))
                                        .text_color(rgb(theme::muted()))
                                        .child(edge_desc(style)),
                                )
                        })),
                );
            out.push(section(
                "Edge & surface style",
                "",
                one(self.tracked_row(schema::ids::APP_DESIGN_EDGE, edge_body)),
            ));
        }

        // 5 category tabs + All (22) toggle, filtering all 22 families.
        let mut group_tabs: Vec<AnyElement> = FamilyGroup::ALL
            .into_iter()
            .enumerate()
            .map(|(i, grp)| {
                let on = !self.design_show_all && self.design_group == grp;
                let short = match grp {
                    FamilyGroup::Foundation => "Foundations (4)",
                    FamilyGroup::Controls => "Controls (5)",
                    FamilyGroup::Surfaces => "Surfaces (5)",
                    FamilyGroup::Overlays => "Overlays (4)",
                    FamilyGroup::Domain => "Domain (4)",
                };
                choice_item(("ds-grp", i), short, on)
                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(grp.label().into())).into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.design_show_all = false;
                        this.design_group = grp;
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        group_tabs.push(
            choice_item("ds-grp-all", "All (22)", self.design_show_all)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.design_show_all = true;
                    cx.notify();
                }))
                .into_any_element(),
        );

        let visible_families: Vec<Family> = Family::ALL
            .into_iter()
            .filter(|&f| {
                if !q.is_empty() {
                    family_matches_query(f, &q)
                } else if self.design_show_all {
                    true
                } else {
                    f.group() == self.design_group
                }
            })
            .collect();

        if !visible_families.is_empty() || q.is_empty() {
            let family_rows: Vec<gpui::Div> = visible_families
                .into_iter()
                .map(|family| {
                    let cur_var = spec.families.get(family);
                    let def_var = family.default_variant();
                    let is_custom = cur_var != def_var;
                    let fam_reset = {
                        let mut s = spec.clone();
                        s.families.set(family, def_var);
                        s
                    };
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
                                .justify_between()
                                .gap(u(8.))
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(u(8.))
                                        .child(ui::status_pill(format!("{:02}", family.num()), ui::StatusTone::Neutral))
                                        .child(div().text_size(u(14.)).font_weight(FontWeight::SEMIBOLD).child(family.title()))
                                        .child(div().font_family(fonts::mono()).text_size(u(10.5)).text_color(rgb(theme::faint())).child(family.key()))
                                        .when(is_custom, |d| d.child(ui::status_pill("Customized", ui::StatusTone::Accent)))
                                        .when(!is_custom, |d| d.child(ui::status_pill(format!("Default: {}", def_var.short_code()), ui::StatusTone::Neutral))),
                                )
                                .when(is_custom, |d| {
                                    d.child(
                                        ui::action_button_compact(
                                            SharedString::from(format!("ds-reset-{}", family.key())),
                                            "Reset item",
                                            ButtonTone::Secondary,
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.apply_design_spec(fam_reset.clone(), false, cx);
                                        })),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_wrap()
                                .gap(u(8.))
                                .children(Variant::ALL.into_iter().map(|var| {
                                    let on = cur_var == var;
                                    let is_def = var == def_var;
                                    let (v_name, v_desc) = variant_meta(family, var);
                                    let next_spec = {
                                        let mut s = spec.clone();
                                        s.families.set(family, var);
                                        s
                                    };
                                    let tip: SharedString = format!("{} — {}", v_name, v_desc).into();
                                    div()
                                        .id(SharedString::from(format!("ds-{}-{}", family.key(), var.short_code())))
                                        .flex_1()
                                        .min_w(u(170.))
                                        .max_w_full()
                                        .p(u(8.))
                                        .rounded(u(resolved.radii.ctrl))
                                        .bg(if on { theme::wash_rgba(theme::accent()) } else { rgb(theme::surface()) })
                                        .border_1()
                                        .border_color(if on && resolved.allows_colored_outer_ring {
                                            theme::with_alpha(theme::accent(), (resolved.max_accent_border_alpha * 255.).round() as u8)
                                        } else if on {
                                            theme::rim_strong()
                                        } else {
                                            rgb(theme::border())
                                        })
                                        .flex()
                                        .flex_col()
                                        .gap(u(6.))
                                        .cursor_pointer()
                                        .hover(|s| s.border_color(theme::rim_strong()))
                                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.apply_design_spec(next_spec.clone(), false, cx);
                                        }))
                                        .child(render_family_preview(family, var, &spec, &pal))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(u(4.))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(u(4.))
                                                        .min_w_0()
                                                        .child(
                                                            div()
                                                                .flex_none()
                                                                .font_family(fonts::mono())
                                                                .text_size(u(10.))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(rgb(if on { theme::accent_text() } else { theme::muted() }))
                                                                .child(var.short_code()),
                                                        )
                                                        .child(
                                                            div()
                                                                .min_w_0()
                                                                .truncate()
                                                                .text_size(u(11.5))
                                                                .font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                                                .text_color(rgb(theme::text()))
                                                                .child(v_name),
                                                        ),
                                                )
                                                .when(is_def && !on, |d| {
                                                    d.child(div().flex_none().font_family(fonts::mono()).text_size(u(8.5)).text_color(rgb(theme::faint())).child("DEF"))
                                                })
                                                .when(on, |d| d.child(mini_svg("icons/check.svg", 10., theme::accent_text()))),
                                        )
                                        .child(
                                            div()
                                                .text_size(u(10.5))
                                                .text_color(rgb(theme::muted()))
                                                .child(v_desc),
                                        )
                                })),
                        )
                })
                .collect();

            out.push(section(
                "Component families (22)",
                "Changes apply live across every open window without restart.",
                self.tracked_row(
                    schema::ids::APP_DESIGN_FAMILIES,
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(u(10.))
                        .child(choice_group(group_tabs))
                        .child(many(family_rows)),
                ),
            ));
        }

        // 11 Fine Overrides.
        let mut ov_rows: Vec<gpui::Div> = Vec::new();
        let def_ov = design::DesignOverrides::default();

        if override_matches_query("radius_scale", "Corner radius scale", "square tight subtle default soft round badge btn ctrl card", &q) {
            let is_c = (spec.overrides.radius_scale - def_ov.radius_scale).abs() > 1e-4;
            let reset_s = {
                let mut s = spec.clone();
                s.overrides.radius_scale = def_ov.radius_scale;
                s
            };
            ov_rows.push(labelled_row(
                label(
                    "Corner radius scale",
                    format!(
                        "Scales 5-tier radii together (badge {:.1} / btn {:.1} / ctrl {:.1} / card {:.1} px).",
                        resolved.radii.badge, resolved.radii.btn, resolved.radii.ctrl, resolved.radii.card
                    ),
                ),
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(6.))
                    .child(choice_group(
                        RADIUS_STOPS
                            .iter()
                            .enumerate()
                            .map(|(i, &(val, lbl))| {
                                let on = (spec.overrides.radius_scale - val).abs() < 0.01;
                                let next = {
                                    let mut s = spec.clone();
                                    s.overrides.radius_scale = val;
                                    s
                                };
                                choice_item(("ds-rad", i), lbl, on)
                                    .on_click(cx.listener(move |this, _, _, cx| this.apply_design_spec(next.clone(), false, cx)))
                                    .into_any_element()
                            })
                            .collect(),
                    ))
                    .when(is_c, |d| {
                        d.child(
                            ui::action_button_compact("ds-rst-rad", "Reset item", ButtonTone::Secondary)
                                .on_click(cx.listener(move |this, _, _, cx| this.apply_design_spec(reset_s.clone(), false, cx))),
                        )
                    }),
            ));
        }

        if override_matches_query("hero_cta_shape", "Hero CTA shape", "crisp 6px full pill resume button series", &q) {
            let is_c = spec.overrides.hero_cta_shape != def_ov.hero_cta_shape;
            let reset_s = { let mut s = spec.clone(); s.overrides.hero_cta_shape = def_ov.hero_cta_shape; s };
            ov_rows.push(labelled_row(
                label("Hero CTA shape", "Choose Crisp 6px to match buttons or Full Pill for the primary Resume CTA."),
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(6.))
                    .child(choice_group(
                        [HeroCtaShape::Crisp6px, HeroCtaShape::FullPill]
                            .into_iter()
                            .enumerate()
                            .map(|(i, v)| {
                                let next = { let mut s = spec.clone(); s.overrides.hero_cta_shape = v; s };
                                choice_item(("ds-hero-cta", i), v.label(), spec.overrides.hero_cta_shape == v)
                                    .on_click(cx.listener(move |this, _, _, cx| this.apply_design_spec(next.clone(), false, cx)))
                                    .into_any_element()
                            })
                            .collect(),
                    ))
                    .when(is_c, |d| {
                        d.child(ui::action_button_compact("ds-rst-hero-cta", "Reset item", ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| this.apply_design_spec(reset_s.clone(), false, cx))))
                    }),
            ));
        }

        if override_matches_query("badge_shape", "Status & corner badge shape", "crisp 4px full pill saved retry unread", &q) {
            let is_c = spec.overrides.badge_shape != def_ov.badge_shape;
            let reset_s = { let mut s = spec.clone(); s.overrides.badge_shape = def_ov.badge_shape; s };
            ov_rows.push(labelled_row(
                label("Status & corner badge shape", "Applies to Saved/Retry/18+ and cover unread badges (inline count pills stay rounded)."),
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(6.))
                    .child(choice_group(
                        [BadgeShape::Crisp4px, BadgeShape::FullPill]
                            .into_iter()
                            .enumerate()
                            .map(|(i, v)| {
                                let next = { let mut s = spec.clone(); s.overrides.badge_shape = v; s };
                                choice_item(("ds-badge-sh", i), v.label(), spec.overrides.badge_shape == v)
                                    .on_click(cx.listener(move |this, _, _, cx| this.apply_design_spec(next.clone(), false, cx)))
                                    .into_any_element()
                            })
                            .collect(),
                    ))
                    .when(is_c, |d| {
                        d.child(ui::action_button_compact("ds-rst-badge-sh", "Reset item", ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| this.apply_design_spec(reset_s.clone(), false, cx))))
                    }),
            ));
        }

        if override_matches_query("sidebar_counter_style", "Sidebar counter style", "solid pill quiet wash dot only updates badge", &q) {
            let is_c = spec.overrides.sidebar_counter_style != def_ov.sidebar_counter_style;
            let reset_s = { let mut s = spec.clone(); s.overrides.sidebar_counter_style = def_ov.sidebar_counter_style; s };
            ov_rows.push(labelled_row(
                label("Sidebar counter style", "Expanded rail counter style for Updates and unread counts."),
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(6.))
                    .child(choice_group(
                        [SidebarCounterStyle::SolidPill, SidebarCounterStyle::QuietWash, SidebarCounterStyle::Dot]
                            .into_iter()
                            .enumerate()
                            .map(|(i, v)| {
                                let next = { let mut s = spec.clone(); s.overrides.sidebar_counter_style = v; s };
                                choice_item(("ds-sb-cnt", i), v.label(), spec.overrides.sidebar_counter_style == v)
                                    .on_click(cx.listener(move |this, _, _, cx| this.apply_design_spec(next.clone(), false, cx)))
                                    .into_any_element()
                            })
                            .collect(),
                    ))
                    .when(is_c, |d| {
                        d.child(ui::action_button_compact("ds-rst-sb-cnt", "Reset item", ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| this.apply_design_spec(reset_s.clone(), false, cx))))
                    }),
            ));
        }

        if override_matches_query("density", "Layout density", "compact comfortable spacious row height sidebar width", &q) {
            let is_c = spec.overrides.density != def_ov.density;
            let reset_s = { let mut s = spec.clone(); s.overrides.density = def_ov.density; s };
            ov_rows.push(labelled_row(
                label("Layout density", format!("Controls row height ({:.0}px) and wide sidebar width ({:.0}px).", resolved.row_height_px, resolved.sidebar_width_wide)),
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(6.))
                    .child(choice_group(
                        [Density::Compact, Density::Comfortable, Density::Spacious]
                            .into_iter()
                            .enumerate()
                            .map(|(i, v)| {
                                let next = { let mut s = spec.clone(); s.overrides.density = v; s };
                                choice_item(("ds-density", i), v.label(), spec.overrides.density == v)
                                    .on_click(cx.listener(move |this, _, _, cx| this.apply_design_spec(next.clone(), false, cx)))
                                    .into_any_element()
                            })
                            .collect(),
                    ))
                    .when(is_c, |d| {
                        d.child(ui::action_button_compact("ds-rst-density", "Reset item", ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| this.apply_design_spec(reset_s.clone(), false, cx))))
                    }),
            ));
        }

        let mut add_toggle = |key: &str, id: &'static str, title: &'static str, note: &'static str, val: bool, def_val: bool, apply_fn: fn(&mut DesignSpec, bool)| {
            if !override_matches_query(key, title, note, &q) {
                return;
            }
            let is_c = val != def_val;
            let next_s = { let mut s = spec.clone(); apply_fn(&mut s, !val); s };
            let reset_s = { let mut s = spec.clone(); apply_fn(&mut s, def_val); s };
            let show_gt_warn = key == "grayscale_text" && val;
            let inner = div()
                .w_full()
                .flex()
                .flex_col()
                .gap(u(6.))
                .child(labelled_row(
                    label(title, note),
                    div()
                        .when(is_c, |d| {
                            d.child(
                                ui::action_button_compact(SharedString::from(format!("ds-rst-{id}")), "Reset item", ButtonTone::Secondary)
                                    .on_click(cx.listener(move |this, _, _, cx| this.apply_design_spec(reset_s.clone(), false, cx))),
                            )
                        })
                        .child(ui::toggle_switch(id, val, None).on_click(cx.listener(move |this, _, _, cx| {
                            this.apply_design_spec(next_s.clone(), false, cx);
                        }))),
                ))
                .when(show_gt_warn, |d| {
                    d.child(warn_line(
                        "Fallback notice: Runtime DirectWrite toggling arrives in L8.1.1 (GPUI fork sync). Until then, set GPUI_GRAYSCALE_TEXT=1 before launch to enable grayscale AA.",
                    ))
                });
            ov_rows.push(inner);
        };

        add_toggle(
            "genre_exclude_strikethrough",
            "ds-ov-strike",
            "Genre exclude strikethrough",
            "Strike through excluded genres inside the Browse Filter Drawer (quick filter chips stay clean).",
            spec.overrides.genre_exclude_strikethrough,
            def_ov.genre_exclude_strikethrough,
            |s, v| s.overrides.genre_exclude_strikethrough = v,
        );
        add_toggle(
            "use_dial_picker",
            "ds-ov-dial",
            "Use rotating Dial picker",
            "Preference for the rotating category Dial over standard dropdown menus.",
            spec.overrides.use_dial_picker,
            def_ov.use_dial_picker,
            |s, v| s.overrides.use_dial_picker = v,
        );
        add_toggle(
            "app_lock_stealth",
            "ds-ov-stealth",
            "App Lock stealth mode",
            "Hide KuroYomi branding and library counts on the lock screen for public privacy.",
            spec.overrides.app_lock_stealth,
            def_ov.app_lock_stealth,
            |s, v| s.overrides.app_lock_stealth = v,
        );
        add_toggle(
            "show_filter_summary",
            "ds-ov-fltsum",
            "Show active filter summary bar",
            "Display active filter count and quick Reset bar at the top of the Browse Filter Drawer.",
            spec.overrides.show_filter_summary,
            def_ov.show_filter_summary,
            |s, v| s.overrides.show_filter_summary = v,
        );
        add_toggle(
            "reader_filmstrip_default",
            "ds-ov-filmstrip",
            "Open Reader filmstrip by default",
            "Show the mini thumbnail filmstrip alongside the bottom HUD scrubber when opening a chapter.",
            spec.overrides.reader_filmstrip_default,
            def_ov.reader_filmstrip_default,
            |s, v| s.overrides.reader_filmstrip_default = v,
        );
        add_toggle(
            "grayscale_text",
            "ds-ov-grayscale",
            "Grayscale text anti-aliasing (vs ClearType)",
            "Prefer grayscale glyph AA over ClearType subpixel fringes on dark OLED/Kuro themes (runtime flag wires in L8.1.1).",
            spec.overrides.grayscale_text,
            def_ov.grayscale_text,
            |s, v| s.overrides.grayscale_text = v,
        );

        if !ov_rows.is_empty() {
            out.push(section(
                "Fine overrides (11)",
                "Layer targeted adjustments on top of the 22 component families.",
                self.tracked_row(schema::ids::APP_DESIGN_OVERRIDES, many(ov_rows)),
            ));
        }

        if !q.is_empty() && out.len() <= 2 {
            out.push(section(
                "No matches",
                "",
                one(
                    div()
                        .py(u(14.))
                        .text_size(u(12.5))
                        .text_color(rgb(theme::muted()))
                        .child(format!("No edges, families, or overrides match \"{q}\".")),
                ),
            ));
        }

        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_22_families_have_complete_variant_metadata_and_no_missing_glyphs() {
        let forbidden = ['✓', '✕', '★', '⋮', '⌘', '⇧', '⏎', '→', '−', '⋯', '⧉', '✗', '▾', '▶', '▼'];
        for &f in &Family::ALL {
            for &v in &Variant::ALL {
                let (name, desc) = variant_meta(f, v);
                assert!(!name.trim().is_empty(), "empty name for {:?} {:?}", f, v);
                assert!(!desc.trim().is_empty(), "empty desc for {:?} {:?}", f, v);
                for ch in forbidden {
                    assert!(
                        !name.contains(ch) && !desc.contains(ch),
                        "forbidden fallback glyph {ch:?} in {:?} {:?}: {name} / {desc}",
                        f,
                        v
                    );
                }
            }
        }
        for &st in &EdgeStyle::ALL {
            let desc = edge_desc(st);
            assert!(!desc.trim().is_empty());
            for ch in forbidden {
                assert!(!desc.contains(ch), "forbidden glyph {ch:?} in {st:?}");
            }
        }
    }

    #[test]
    fn design_search_matches_families_edges_and_overrides() {
        assert!(family_matches_query(Family::Sidebar, "outlined"));
        assert!(family_matches_query(Family::SeriesPanel, "12"));
        assert!(family_matches_query(Family::AppLock, "stealth"));
        assert!(!family_matches_query(Family::Stats, "filmpad-nonexistent"));
        assert!(edge_matches_query(EdgeStyle::PureWash, "v1"));
        assert!(edge_matches_query(EdgeStyle::TopSpecular, "specular"));
        assert!(override_matches_query("grayscale_text", "Grayscale text anti-aliasing", "cleartype", "cleartype"));
        assert!(!override_matches_query("density", "Layout density", "compact", "nonexistent"));
    }

    #[test]
    fn preview_snapshot_leaves_active_global_theme_untouched() {
        let _g = theme::tests::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        theme::apply("kuro", "");
        let before_bg = theme::bg();
        let before_light = theme::is_light();

        let paper = theme::preview_snapshot("paper", "", false);
        assert!(paper.is_light);
        assert_ne!(paper.bg, before_bg);
        let amoled = theme::preview_snapshot("amoled", "", false);
        assert_eq!(amoled.bg, 0x000000);

        assert_eq!(theme::bg(), before_bg, "preview_snapshot must not mutate global bg");
        assert_eq!(theme::is_light(), before_light, "preview_snapshot must not mutate global light flag");
    }
}
