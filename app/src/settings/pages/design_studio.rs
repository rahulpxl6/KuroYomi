//! Native `Settings -> Appearance -> Design Studio` live customizer (`L5.2.2`).
//!
//! Mirrors `kuroyomi_design_system_lab.html` inside KuroYomi using `crate::design` as the single
//! source of truth: V1–V6 edge styles, 5 category tabs across all 22 families (with miniature
//! previews rendered against a non-destructive floating palette preview switcher), 11 fine
//! overrides, JSON copy/paste import, per-item & full resets, and live conflict hints.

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WiringStatus {
    Live,
    Partial,
    PreviewOnly,
}

fn family_wiring_status(family: Family) -> WiringStatus {
    match family {
        Family::Chrome
        | Family::Sidebar
        | Family::Headers
        | Family::Buttons
        | Family::Toggles
        | Family::NavControls
        | Family::Inputs
        | Family::SeriesPanel => WiringStatus::Live,
        Family::Cards
        | Family::Rows
        | Family::SettingsCard
        | Family::BulkUndo
        | Family::Stats
        | Family::Filters
        | Family::AppLock => WiringStatus::Partial,
        Family::Tokens
        | Family::Palette
        | Family::Updates
        | Family::Modals
        | Family::Extensions
        | Family::Trackers
        | Family::ReaderEmpty => WiringStatus::PreviewOnly,
    }
}

fn edge_desc(style: EdgeStyle) -> &'static str {
    match style {
        EdgeStyle::PureWash => "Translucent tinted wash fills with subtle neutral hairlines. Zero opaque colored curves.",
        EdgeStyle::NeutralHairline => "Neutral 1px line() borders for structure, no colored accents.",
        EdgeStyle::SolidFill => "Clean tonal surface steps — flat and borderless.",
        EdgeStyle::ElevatedDot => "Elevated neutral surfaces (subtle shadow) with clean semantic dots.",
        EdgeStyle::SoftGlowRim => "Soft translucent accent glow rims with alpha strictly capped at 36%.",
        EdgeStyle::TopSpecular => "Neutral rim_strong() hairline with bright 1px top specular edge.",
    }
}

fn edge_keywords(style: EdgeStyle) -> &'static str {
    match style {
        EdgeStyle::PureWash => "v1 pure tinted wash neutral hairline translucent",
        EdgeStyle::NeutralHairline => "v2 neutral hairline border line outline",
        EdgeStyle::SolidFill => "v3 solid fill borderless flat tonal",
        EdgeStyle::ElevatedDot => "v4 elevated shadow dot neutral",
        EdgeStyle::SoftGlowRim => "v5 soft glow rim accent border ring",
        EdgeStyle::TopSpecular => "v6 top specular highlight rim neutral edge",
    }
}

fn variant_meta(family: Family, variant: Variant) -> (&'static str, &'static str) {
    match (family, variant) {
        // 01 Design Tokens (5-tier radii scale via `radius_scale`; semantic washes always active)
        (Family::Tokens, Variant::Current) => ("Soft Pill + Ad-hoc", "Preview: legacy rounded pill tokens and ad-hoc fills."),
        (Family::Tokens, Variant::A) => ("Rounded Soft", "Preview: full-pill badges with WCAG semantic washes."),
        (Family::Tokens, Variant::B) => ("Crisp Editorial", "Preview: tight radii and 4px status badges."),
        (Family::Tokens, Variant::C) => ("Hybrid Tokens", "Preview: 12px cards, 8px controls, pill badges."),
        (Family::Tokens, Variant::D) => ("Merged V1 Tokens", "Preview: 4/6/8/12/999 radius preset (base radii live via scale)."),

        // 02 Chrome
        (Family::Chrome, Variant::Current) => ("Text 32px Bar", "32px text-only bar with 5px scrollbar."),
        (Family::Chrome, Variant::A) => ("Glyph + Breadcrumb", "32px bar with mini mark and 4-to-8px scrollbar."),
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
        (Family::Buttons, Variant::Current) => ("All Full-Pill", "Full-pill buttons with true red danger."),
        (Family::Buttons, Variant::A) => ("Pill + Red Danger", "Full-pill geometry with true red danger."),
        (Family::Buttons, Variant::B) => ("Crisp 6px Desktop", "Tight 6px radius across toolbars and modals."),
        (Family::Buttons, Variant::C) => ("Soft-Rect 8px", "8px command buttons (hero CTA follows override)."),
        (Family::Buttons, Variant::D) => ("6px + V1 Danger", "6px everywhere (solid-red Confirm? step on all variants)."),

        // 06 Toggles
        (Family::Toggles, Variant::Current) => ("Flat 36x20", "Quiet 36x20 pill with plain 14px thumb."),
        (Family::Toggles, Variant::A) => ("36x20 + Crisp Box", "Quiet switch plus 16px checkbox and radio."),
        (Family::Toggles, Variant::B) => ("Material 42x24", "Larger switch with check mark inside thumb."),
        (Family::Toggles, Variant::C) => ("Labelled ON/OFF", "Inline mono ON/OFF text beside the track."),
        (Family::Toggles, Variant::D) => ("38x22 Check Thumb", "Compact check thumb with unified controls."),

        // 07 Nav Controls
        (Family::NavControls, Variant::Current) => ("Mixed Pills", "White Segmented with violet Settings pills."),
        (Family::NavControls, Variant::A) => ("All-Violet Pill", "Unified violet pill across switchers."),
        (Family::NavControls, Variant::B) => ("3 Distinct Shapes", "Line tabs, 8px violet Segmented, V1 chips."),
        (Family::NavControls, Variant::C) => ("Quiet Monochrome", "White 8px Segmented and hairline tabs."),
        (Family::NavControls, Variant::D) => ("3-Shape Grammar", "Box+bar tabs, 8px violet Segmented, V1 chips."),

        // 08 Inputs
        (Family::Inputs, Variant::Current) => ("Pill Search", "Rounded pill field with search shortcut hint."),
        (Family::Inputs, Variant::A) => ("Pill + Select", "Pill search with clean dropdown menu."),
        (Family::Inputs, Variant::B) => ("Soft-Rect Focus", "8px field with border focus highlight."),
        (Family::Inputs, Variant::C) => ("Bottom Accent Line", "8px fill with 2px bottom line (suppressed in V1)."),
        (Family::Inputs, Variant::D) => ("8px Wash Input", "Borderless 8px wash focus with clear button."),

        // 09 Palette
        (Family::Palette, Variant::Current) => ("Plain Launcher", "Flat list without grouped section headings."),
        (Family::Palette, Variant::A) => ("Grouped + Caps", "Headings and native shortcut key caps."),
        (Family::Palette, Variant::B) => ("Icon-Rich Rows", "Mini cover thumbnails with source subtitles."),
        (Family::Palette, Variant::C) => ("Compact Strip", "Tighter spotlight width with single hint."),
        (Family::Palette, Variant::D) => ("Merged Launcher", "Grouped headings, mini covers, native caps."),

        // 10 Cards
        (Family::Cards, Variant::Current) => ("Clean Poster", "Unframed 2:3 cover with pill badges."),
        (Family::Cards, Variant::A) => ("Poster + Progress", "Unframed poster preview (read bar always shown)."),
        (Family::Cards, Variant::B) => ("Framed Meta Card", "Surface card frame wrapping cover and Ch. meta."),
        (Family::Cards, Variant::C) => ("Scrim Overlay", "Preview: title and source over dark bottom scrim."),
        (Family::Cards, Variant::D) => ("Framed + Progress", "V1 framed card, corner pills, progress bar."),

        // 11 Updates
        (Family::Updates, Variant::Current) => ("Mixed Rows", "Standard chapter rows without day grouping."),
        (Family::Updates, Variant::A) => ("Day Headers + Actions", "Sticky day labels with Read and DL buttons."),
        (Family::Updates, Variant::B) => ("Series Accordion", "Collapsed '+N new' grouped series card."),
        (Family::Updates, Variant::C) => ("Dense Strip", "Compact single-line rows for huge lists."),
        (Family::Updates, Variant::D) => ("Day + Group + Quick", "Day labels, '+N new' pills, inline actions."),

        // 12 Series Panel
        (Family::SeriesPanel, Variant::Current) => ("440px Side Hero", "Core 440px side rail without resize toggle."),
        (Family::SeriesPanel, Variant::A) => ("Split CTA + Resize", "Core 440px rail with draggable resize edge."),
        (Family::SeriesPanel, Variant::B) => ("Full-Width Sheet", "Always expands cleanly across the content pane."),
        (Family::SeriesPanel, Variant::C) => ("Text-First Rail", "Core 440px rail previewing compact header."),
        (Family::SeriesPanel, Variant::D) => ("440px + Expand", "Core 440px rail + resize + Expand toggle."),

        // 13 Rows
        (Family::Rows, Variant::Current) => ("Mixed Dividers", "Flat hairlines without left status rail."),
        (Family::Rows, Variant::A) => ("Unified Hairlines", "Clean dividers without left status rail."),
        (Family::Rows, Variant::B) => ("Individual Cards", "Preview: separated rounded cards with gaps."),
        (Family::Rows, Variant::C) => ("2px Status Rail", "Left rail colors unread, saved, and failed."),
        (Family::Rows, Variant::D) => ("Hairline + Rail", "Hairlines, 2px left rail, V1 status pills."),

        // 14 Settings Card
        (Family::SettingsCard, Variant::Current) => ("Plain Panel Card", "12px card without left jump-rail bar."),
        (Family::SettingsCard, Variant::A) => ("Card + Jump Pulse", "Adds left accent rail pulse on search jump."),
        (Family::SettingsCard, Variant::B) => ("Open Canvas", "Preview: borderless rows directly on bg."),
        (Family::SettingsCard, Variant::C) => ("Icon Tiles", "Preview: 32px rounded leading icon tile per row."),
        (Family::SettingsCard, Variant::D) => ("Card + Tile + Pulse", "Grouped card with live left jump-rail pulse."),

        // 15 Bulk & Undo
        (Family::BulkUndo, Variant::Current) => ("Plain Bar + Undo", "12px floating dock with plain Undo strip."),
        (Family::BulkUndo, Variant::A) => ("Pill Dock", "Floating pill-radius dock with shadow."),
        (Family::BulkUndo, Variant::B) => ("Countdown Toast", "12px dock previewing timer bar toast."),
        (Family::BulkUndo, Variant::C) => ("Top Inline Strip", "Preview: pinned full-width top bar."),
        (Family::BulkUndo, Variant::D) => ("12px Dock + Toast", "Floating 12px dock with timer undo toast."),

        // 16 Modals
        (Family::Modals, Variant::Current) => ("Ad-hoc Shells", "Preview: mixed border radii and close buttons."),
        (Family::Modals, Variant::A) => ("Unified Modal", "12px shell, dimmed backdrop, Esc cap."),
        (Family::Modals, Variant::B) => ("Drawer First", "Non-blocking right-edge sheets for tools."),
        (Family::Modals, Variant::C) => ("Compact Menu", "Tight 8px context menus with 28px items."),
        (Family::Modals, Variant::D) => ("Modal+Drawer+Menu", "Cohesive overlays honoring active edge style."),

        // 17 Stats
        (Family::Stats, Variant::Current) => ("Flat KPI Boxes", "Surface boxes with mono labels and bars."),
        (Family::Stats, Variant::A) => ("Tick + Legend", "12px cards, delta pills, 5-step legend."),
        (Family::Stats, Variant::B) => ("Editorial Hairlines", "Large display numbers split by hairlines."),
        (Family::Stats, Variant::C) => ("Compact Pill Strip", "Inline pills keeping charts above the fold."),
        (Family::Stats, Variant::D) => ("Editorial + Delta", "Hairline KPIs, V1 delta pills, 5-step heat."),

        // 18 Reader & Empty
        (Family::ReaderEmpty, Variant::Current) => ("Solid Bar + Card", "Solid bottom bar without clock pill."),
        (Family::ReaderEmpty, Variant::A) => ("Pill Scrubber", "Translucent pill scrubber with live clock."),
        (Family::ReaderEmpty, Variant::B) => ("Slim Edge Bars", "Full-width 36px docked top/bottom chrome."),
        (Family::ReaderEmpty, Variant::C) => ("Side Filmstrip", "Toggleable mini thumbnail rail beside HUD."),
        (Family::ReaderEmpty, Variant::D) => ("Pill + Filmstrip", "Pill scrubber, slim header, filmstrip, empty."),

        // 19 Filters
        (Family::Filters, Variant::Current) => ("Low-Contrast Tri", "Wash include without solid fill contrast."),
        (Family::Filters, Variant::A) => ("High-Contrast Tri", "Solid accent include with red wash exclude."),
        (Family::Filters, Variant::B) => ("Genre Pill Chips", "Wrap-friendly pills for fast multi-pick."),
        (Family::Filters, Variant::C) => ("Any / In / Out", "Wash include previewing 3-way flag switcher."),
        (Family::Filters, Variant::D) => ("V1 Pills + Summary", "Solid include, Any/In/Out, summary bar."),

        // 20 Extensions
        (Family::Extensions, Variant::Current) => ("Flat Legacy Row", "Plain row using legacy small buttons."),
        (Family::Extensions, Variant::A) => ("Semantic Pills", "Unified button with 18+ and Trusted pills."),
        (Family::Extensions, Variant::B) => ("2-Col Store Grid", "Rich card with health dot and full button."),
        (Family::Extensions, Variant::C) => ("Dense List", "Compact hairline list fitting 15+ sources."),
        (Family::Extensions, Variant::D) => ("Compact V1 Row", "Compact row, health dot, 18+/Trusted pills."),

        // 21 Trackers
        (Family::Trackers, Variant::Current) => ("Fallback Glyphs", "Legacy text row before icon/stepper upgrade."),
        (Family::Trackers, Variant::A) => ("Metric Strip", "4 clean cells with sync status and Unlink."),
        (Family::Trackers, Variant::B) => ("Inline Stepper", "Pill bar with -/+ decimal chapter stepper."),
        (Family::Trackers, Variant::C) => ("Expanded Card", "Shows dates, reread, private, and notes."),
        (Family::Trackers, Variant::D) => ("Strip + Stepper", "Metric strip, -/+ stepper, collapsible notes."),

        // 22 App Lock
        (Family::AppLock, Variant::Current) => ("Centered Emblem", "Solid backdrop with emblem and PIN field."),
        (Family::AppLock, Variant::A) => ("Card + Hello CTA", "Centered card, Hello primary, backoff pill."),
        (Family::AppLock, Variant::B) => ("Minimal Dot Pad", "Calm emblem with tactile PIN dot row."),
        (Family::AppLock, Variant::C) => ("Stealth Mode", "Hides KuroYomi branding on the lock screen."),
        (Family::AppLock, Variant::D) => ("V1 Card + Stealth", "Card, Hello CTA, PIN dots, optional stealth."),
    }
}

fn token_matches(haystack: &str, q: &str) -> bool {
    let q_lower = q.to_lowercase();
    let query_tokens: Vec<&str> = q_lower.split_whitespace().collect();
    if query_tokens.is_empty() {
        return true;
    }
    let words: Vec<String> = haystack
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let hay_lower = haystack.to_lowercase();
    query_tokens.iter().all(|tok| {
        if tok.contains(['+', '/', '.']) {
            return hay_lower.contains(tok);
        }
        if *tok == "v1-v6" {
            return hay_lower.contains("v1") || hay_lower.contains("v2") || hay_lower.contains("v6");
        }
        if tok.len() == 1 {
            words.iter().any(|w| w == tok)
        } else {
            words.iter().any(|w| {
                if *tok == "border" && w == "borderless" {
                    return false;
                }
                w.starts_with(tok) || w.contains(tok)
            })
        }
    })
}

fn is_toolbar_query(q: &str) -> bool {
    let ql = q.trim().to_lowercase();
    !ql.is_empty()
        && matches!(
            ql.as_str(),
            "copy" | "paste" | "import" | "export" | "reset" | "conflict" | "conflicts" | "json"
        )
}

fn format_custom_radius_label(scale: f32) -> String {
    let label_2 = format!("{scale:.2}x");
    let collides = RADIUS_STOPS
        .iter()
        .any(|&(val, _)| format!("{val:.2}x") == label_2);
    if collides {
        format!("Custom {scale:.4}x")
    } else {
        format!("Custom {label_2}")
    }
}

fn family_matches_query(family: Family, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    let num_s = format!("{:02}", family.num());
    if q.trim() == num_s || q.trim() == family.num().to_string() {
        return true;
    }
    let mut hay = format!(
        "{} {} {} {}",
        family.key(),
        family.title(),
        family.group().label(),
        if family == Family::Tokens { "radius radii" } else { "" }
    );
    for &v in &Variant::ALL {
        let (name, desc) = variant_meta(family, v);
        hay.push(' ');
        hay.push_str(name);
        hay.push(' ');
        hay.push_str(desc);
    }
    token_matches(&hay, q)
}

fn edge_matches_query(style: EdgeStyle, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    let hay = format!("{} {} {} {}", edge_keywords(style), style.code(), style.label(), edge_desc(style));
    token_matches(&hay, q)
}

fn override_matches_query(key: &str, title: &str, desc: &str, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    let hay = format!("{key} {title} {desc}");
    token_matches(&hay, q)
}

fn preview_box_rim(d: gpui::Div, r: &ResolvedDesign, pal: &ThemeSnapshot) -> gpui::Div {
    match r.edge_style {
        EdgeStyle::PureWash => d.border_1().border_color(pal.rim()),
        EdgeStyle::NeutralHairline => d.border_1().border_color(rgb(pal.line)),
        EdgeStyle::SolidFill => d,
        EdgeStyle::ElevatedDot => d.border_1().border_color(pal.rim()).shadow_sm(),
        EdgeStyle::SoftGlowRim => d.border_1().border_color(theme::with_alpha(
            pal.accent,
            (r.max_accent_border_alpha * 255.).round() as u8,
        )),
        EdgeStyle::TopSpecular => d
            .relative()
            .border_1()
            .border_color(pal.rim_strong())
            .child(ui::top_specular_bar(r, pal.is_light)),
    }
}

fn pal_wash_rgba(pal: &ThemeSnapshot, color: u32) -> gpui::Rgba {
    theme::with_alpha(color, if pal.is_light { 0x24 } else { 0x29 })
}

fn mini_pill(label: impl Into<SharedString>, bg: u32, fg: u32, rad: f32) -> gpui::Div {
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
        .child(label.into())
}

fn mini_svg(path: &'static str, sz: f32, color: u32) -> gpui::Svg {
    gpui::svg().path(path).flex_none().size(u(sz)).text_color(rgb(color))
}

fn render_edge_swatch(style: EdgeStyle, pal: &ThemeSnapshot, r: &ResolvedDesign) -> gpui::Div {
    let inner = div()
        .h(u(26.))
        .w_full()
        .px(u(8.))
        .rounded(u(r.radii.btn))
        .flex()
        .items_center()
        .justify_between()
        .gap(u(6.));
    let bar = div()
        .h(u(5.))
        .w(u(34.))
        .rounded(u(r.radii.pill))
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
            .child(div().size(u(6.)).rounded(u(r.radii.pill)).bg(rgb(pal.muted))),
        EdgeStyle::SolidFill => inner
            .bg(rgb(pal.hover))
            .child(bar)
            .child(div().size(u(6.)).rounded(u(r.radii.pill)).bg(rgb(pal.accent))),
        EdgeStyle::ElevatedDot => inner
            .bg(rgb(pal.surface))
            .border_1()
            .border_color(pal.rim())
            .shadow_sm()
            .child(bar)
            .child(div().size(u(6.)).rounded(u(r.radii.pill)).bg(rgb(pal.success))),
        EdgeStyle::SoftGlowRim => inner
            .bg(pal_wash_rgba(pal, pal.accent))
            .border_1()
            .border_color(theme::with_alpha(
                pal.accent,
                (design::SOFT_GLOW_MAX_ALPHA * 255.0).round() as u8,
            ))
            .child(bar)
            .child(mini_svg("icons/sparkle.svg", 9., pal.accent_text)),
        EdgeStyle::TopSpecular => inner
            .relative()
            .bg(rgb(pal.surface))
            .border_1()
            .border_color(pal.rim_strong())
            .child(ui::top_specular_bar(r, pal.is_light))
            .child(bar)
            .child(div().size(u(6.)).rounded(u(r.radii.pill)).bg(rgb(pal.info))),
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
                Variant::B | Variant::D => r.status_badge_radius,
                Variant::C => r.radii.ctrl,
            };
            let btn_rad = match variant {
                Variant::Current | Variant::A => r.radii.pill,
                Variant::B => r.radii.btn,
                Variant::C | Variant::D => r.radii.ctrl,
            };
            let lbl_badge = b_rad.min(99.);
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
                        .px(u(8.))
                        .max_w_full()
                        .self_start()
                        .rounded(u(btn_rad))
                        .bg(rgb(pal.accent))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(u(8.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::on(pal.accent)))
                        .child(div().min_w_0().truncate().child(if b_rad >= 99. {
                            format!("pill / {:.0}px card", r.radii.card)
                        } else {
                            format!("{:.0}/{:.0}/{:.0}px", lbl_badge, btn_rad, r.radii.card)
                        })),
                )
        }
        Family::Chrome => {
            let h = (r.titlebar_height_px * 0.62).round().clamp(16., 24.);
            let bar = div()
                .w_full()
                .h(u(h))
                .px(u(6.))
                .bg(rgb(if variant == Variant::B { pal.panel_bg } else { pal.surface }))
                .when(variant != Variant::B, |d| d.border_b_1().border_color(rgb(pal.rule)))
                .flex()
                .items_center()
                .justify_between()
                .gap(u(4.))
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(u(4.))
                        .when(matches!(variant, Variant::A | Variant::C | Variant::D), |d| {
                            d.child(div().flex_none().text_size(u(9.)).font_weight(FontWeight::BOLD).text_color(rgb(pal.accent_text)).child("玄"))
                        })
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_family(fonts::mono())
                                .text_size(u(8.))
                                .text_color(rgb(pal.muted))
                                .child(if matches!(variant, Variant::A | Variant::D) { "Updates / Ch.42" } else { "KuroYomi" }),
                        ),
                )
                .child(div().flex_none().w(u(16.)).h(u(3.)).rounded(u(r.radii.pill)).bg(rgb(pal.line)));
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
                        .child(div().w(u(r.scrollbar_idle_px)).h(u(14.)).rounded(u(r.radii.pill)).bg(rgb(pal.accent_text))),
                )
        }
        Family::Sidebar => {
            let row_h = (r.sidebar_row_height_px * 0.56).clamp(14., 20.);
            let show_tick = matches!(variant, Variant::A | Variant::D);
            let active = div()
                .relative()
                .w_full()
                .h(u(row_h))
                .px(u(6.))
                .rounded(u(r.radii.btn))
                .flex()
                .items_center()
                .justify_between()
                .gap(u(4.))
                .when(show_tick, |d| d.bg(pal_wash_rgba(pal, pal.accent)))
                .when(variant == Variant::B, |d| {
                    d.bg(rgb(pal.surface)).when(r.edge_style != EdgeStyle::SolidFill, |d| {
                        d.border_1().border_color(if r.allows_colored_outer_ring {
                            theme::with_alpha(pal.accent, (r.max_accent_border_alpha * 255.).round() as u8)
                        } else {
                            rgb(pal.line)
                        })
                    })
                })
                .when(matches!(variant, Variant::Current | Variant::C), |d| d.bg(rgb(pal.surface)))
                .when(show_tick, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left(u(0.))
                            .top(u(3.))
                            .bottom(u(3.))
                            .w(u(3.))
                            .when(r.radius_scale > 0.0, |d| d.rounded_full())
                            .bg(rgb(pal.accent)),
                    )
                })
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(u(4.))
                        .child(div().flex_none().text_size(u(8.5)).text_color(rgb(pal.accent_text)).child("書"))
                        .child(div().min_w_0().truncate().text_size(u(8.5)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal.text)).child("Library")),
                )
                .child(match r.overrides.sidebar_counter_style {
                    SidebarCounterStyle::Dot => div().flex_none().size(u(6.)).rounded(u(r.radii.pill)).bg(rgb(pal.accent)),
                    SidebarCounterStyle::QuietWash => mini_pill("99+", pal.wash, pal.accent_text, r.inline_count_pill_radius),
                    SidebarCounterStyle::SolidPill => mini_pill("99+", pal.accent, theme::on(pal.accent), r.inline_count_pill_radius),
                });
            let idle = div()
                .w_full()
                .h(u(row_h))
                .px(u(6.))
                .flex()
                .items_center()
                .gap(u(4.))
                .child(div().flex_none().text_size(u(8.5)).text_color(rgb(pal.faint)).child("更"))
                .child(div().min_w_0().truncate().text_size(u(8.5)).text_color(rgb(pal.muted)).child("Updates"));
            div().w_full().flex().flex_col().gap(u(2.)).child(active).child(idle)
        }
        Family::Headers => {
            let title_sz = if variant == Variant::C { 11.5 } else { 14. };
            div()
                .w_full()
                .pb(u(4.))
                .when(matches!(variant, Variant::A | Variant::D), |d| {
                    d.border_b_1().border_color(rgb(pal.rule))
                })
                .flex()
                .items_center()
                .justify_between()
                .gap(u(4.))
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
                                .flex()
                                .items_center()
                                .gap(u(4.))
                                .child(div().min_w_0().truncate().font_family(fonts::display()).font_weight(FontWeight::EXTRA_BOLD).text_size(u(title_sz)).text_color(rgb(pal.text)).child("LIBRARY"))
                                .when(matches!(variant, Variant::A | Variant::D), |d| {
                                    d.child(mini_pill("14", pal.wash, pal.accent_text, r.inline_count_pill_radius))
                                }),
                        )
                        .when(matches!(variant, Variant::B | Variant::D), |d| {
                            d.child(div().min_w_0().truncate().font_family(fonts::mono()).text_size(u(8.)).text_color(rgb(pal.muted)).child("213 series"))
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
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap(u(3.))
                .child(mini_pill(
                    if variant == Variant::C { "Read" } else { "Update" },
                    pal.accent,
                    theme::on(pal.accent),
                    if variant == Variant::C { r.hero_cta_radius } else { b_rad },
                ))
                .child(mini_pill("Del", d_bg, d_fg, b_rad))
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
            let tr_rad = r.radii.pill;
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
                        .rounded(u(tr_rad))
                        .bg(rgb(pal.accent))
                        .flex()
                        .items_center()
                        .justify_end()
                        .child(
                            div()
                                .size(u(knob))
                                .rounded(u(tr_rad))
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
                            .rounded(u(r.radii.pill))
                            .bg(pal_wash_rgba(pal, pal.accent))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(div().size(u(5.)).rounded(u(r.radii.pill)).bg(rgb(pal.accent))),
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
                )
        }
        Family::Inputs => {
            let i_rad = match variant {
                Variant::Current | Variant::A => r.radii.pill,
                Variant::B | Variant::C | Variant::D => r.radii.ctrl,
            };
            let key_cap = ui::shortcut_label(&[ui::ShortcutMod::CmdOrCtrl], "K");
            let kbd_rad = if r.radius_scale == 0.0 { 0. } else { 3. * r.radius_scale };
            div()
                .relative()
                .w_full()
                .h(u(22.))
                .px(u(7.))
                .rounded(u(i_rad))
                .bg(rgb(pal.surface))
                .when(variant == Variant::B && r.edge_style != EdgeStyle::SolidFill, |d| {
                    d.border_1().border_color(if r.allows_colored_outer_ring {
                        theme::with_alpha(pal.accent, (r.max_accent_border_alpha * 255.).round() as u8)
                    } else {
                        pal.rim_strong()
                    })
                })
                .when(r.input_bottom_accent_line, |d| {
                    d.child(
                        div()
                            .absolute()
                            .bottom(u(0.))
                            .left(u(i_rad.min(6.)))
                            .right(u(i_rad.min(6.)))
                            .h(u(2.))
                            .bg(rgb(pal.accent)),
                    )
                })
                .flex()
                .items_center()
                .justify_between()
                .gap(u(4.))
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
                                .child(if r.overrides.use_dial_picker { "Search / Dial..." } else { "Search..." }),
                        ),
                )
                .child(mini_pill(key_cap, pal.hover, pal.body, kbd_rad))
        }
        Family::Palette => {
            let enter_cap = ui::shortcut_enter();
            let width_el = preview_box_rim(
                div()
                    .when(variant == Variant::C, |d| d.w(u(108.)))
                    .when(variant != Variant::C, |d| d.w_full())
                    .p(u(4.))
                    .rounded(u(r.radii.ctrl))
                    .bg(rgb(pal.surface))
                    .flex()
                    .flex_col()
                    .gap(u(2.)),
                &r,
                pal,
            );
            width_el
                .when(matches!(variant, Variant::A | Variant::D), |d| {
                    d.child(div().font_family(fonts::mono()).text_size(u(8.)).text_color(rgb(pal.faint)).child("SERIES"))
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
                        .gap(u(4.))
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(u(4.))
                                .when(matches!(variant, Variant::B | Variant::D), |d| {
                                    d.child(div().flex_none().w(u(8.)).h(u(11.)).rounded(u(if r.radius_scale == 0.0 { 0. } else { 2. })).bg(rgb(pal.accent)))
                                })
                                .child(div().min_w_0().truncate().text_size(u(8.5)).text_color(rgb(pal.text)).child("Solo Leveling")),
                        )
                        .child(div().flex_none().font_family(fonts::mono()).text_size(u(8.)).text_color(rgb(pal.muted)).child(if variant == Variant::Current { "Open" } else { enter_cap })),
                )
        }
        Family::Cards => {
            if variant == Variant::C {
                div()
                    .relative()
                    .w(u(64.))
                    .h(u(42.))
                    .rounded(u(r.radii.btn))
                    .bg(rgb(pal.hover))
                    .overflow_hidden()
                    .child(div().absolute().top(u(3.)).left(u(3.)).px(u(3.)).rounded(u(r.corner_unread_radius)).bg(rgb(pal.accent)).font_family(fonts::mono()).text_size(u(8.)).text_color(rgb(theme::on(pal.accent))).child("3"))
                    .child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .px(u(4.))
                            .py(u(2.))
                            .bg(theme::with_alpha(0x000000, 0xB8))
                            .child(div().truncate().text_size(u(8.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(0xFAF7F2)).child("Title")),
                    )
            } else {
                let framed = matches!(variant, Variant::B | Variant::D);
                let card = div()
                    .h(u(42.))
                    .w(u(96.))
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
                        .rounded(u(r.radii.badge))
                        .bg(rgb(pal.hover))
                        .overflow_hidden()
                        .child(div().absolute().top(u(2.)).left(u(2.)).px(u(2.5)).rounded(u(r.corner_unread_radius)).bg(rgb(pal.accent)).font_family(fonts::mono()).text_size(u(7.5)).text_color(rgb(theme::on(pal.accent))).child("3"))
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
                        .child(div().min_w_0().truncate().text_size(u(8.5)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal.text)).child("Title"))
                        .child(div().min_w_0().truncate().font_family(fonts::mono()).text_size(u(8.)).text_color(rgb(pal.muted)).child("48 / 60")),
                )
            }
        }
        Family::Updates => div()
            .w_full()
            .flex()
            .flex_col()
            .gap(u(3.))
            .when(matches!(variant, Variant::A | Variant::D), |d| {
                d.child(div().min_w_0().truncate().font_family(fonts::mono()).text_size(u(8.)).text_color(rgb(pal.muted)).child("TODAY - 2 SERIES"))
            })
            .child(
                preview_box_rim(
                    div()
                        .w_full()
                        .px(u(5.))
                        .py(u(3.))
                        .rounded(u(r.radii.btn))
                        .bg(rgb(pal.surface))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(u(4.)),
                    &r,
                    pal,
                )
                    .child(div().flex_1().min_w_0().truncate().text_size(u(8.5)).text_color(rgb(pal.text)).child(if variant == Variant::C { "Ch. 142 - 2h" } else { "Ch. 142" }))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(u(3.))
                            .when(matches!(variant, Variant::B | Variant::D), |d| {
                                d.child(mini_pill("+3 new", pal.wash, pal.accent_text, r.inline_count_pill_radius))
                            })
                            .when(matches!(variant, Variant::A | Variant::D), |d| {
                                d.child(mini_pill("DL", pal.surface, pal.body, r.radii.btn))
                            }),
                    ),
            ),
        Family::SeriesPanel => preview_box_rim(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(u(5.))
                .px(u(5.))
                .py(u(4.))
                .rounded(u(r.radii.btn))
                .bg(rgb(if variant == Variant::B { pal.surface } else { pal.panel_bg })),
            &r,
            pal,
        )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(u(5.))
                    .when(variant != Variant::C, |d| {
                        d.child(div().flex_none().w(u(if variant == Variant::B { 20. } else { 15. })).h(u(24.)).rounded(u(if r.radius_scale == 0.0 { 0. } else { 3. })).bg(rgb(pal.accent)))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(u(2.))
                            .child(div().min_w_0().truncate().font_family(fonts::mono()).text_size(u(8.)).text_color(rgb(pal.text)).child(match variant {
                                Variant::B => "Full-width sheet",
                                Variant::C => "Ch. 142 (compact)",
                                _ => "440px rail",
                            }))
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
                    .relative()
                    .w_full()
                    .h(u(17.))
                    .px(u(6.))
                    .when(variant == Variant::B, |d| d.rounded(u(r.radii.badge)).bg(rgb(pal.surface)))
                    .when(variant != Variant::B, |d| d.border_b_1().border_color(rgb(pal.rule)))
                    .overflow_hidden()
                    .when(r.row_status_rail, |d| {
                        d.child(div().absolute().left_0().top_0().bottom_0().w(u(2.)).bg(rgb(pal.accent)))
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(u(4.))
                    .child(div().min_w_0().truncate().text_size(u(8.5)).text_color(rgb(pal.text)).child("Ch. 48"))
                    .child(mini_pill("Saved", pal.success_wash, pal.success, r.status_badge_radius)),
            )
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(u(17.))
                    .px(u(6.))
                    .rounded(u(if variant == Variant::B { r.radii.badge } else { 0. }))
                    .bg(rgb(pal.danger_wash))
                    .overflow_hidden()
                    .when(r.row_status_rail, |d| {
                        d.child(div().absolute().left_0().top_0().bottom_0().w(u(2.)).bg(rgb(pal.danger)))
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(u(4.))
                    .child(div().min_w_0().truncate().text_size(u(8.5)).text_color(rgb(pal.body)).child("Ch. 47"))
                    .child(mini_pill("Retry", pal.danger_wash, pal.danger_text, r.status_badge_radius)),
            ),
        Family::SettingsCard => {
            let box_el = div()
                .relative()
                .w_full()
                .px(u(7.))
                .py(u(5.))
                .when(variant != Variant::B, |d| {
                    preview_box_rim(d.rounded(u(r.radii.btn)).bg(rgb(pal.panel_bg)), &r, pal)
                })
                .when(r.settings_jump_bar, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left(u(0.))
                            .top(u(3.))
                            .bottom(u(3.))
                            .w(u(2.))
                            .when(r.radius_scale > 0.0, |d| d.rounded_full())
                            .bg(rgb(pal.accent)),
                    )
                })
                .flex()
                .items_center()
                .gap(u(6.));
            box_el
                .when(matches!(variant, Variant::C | Variant::D), |d| {
                    d.child(
                        div()
                            .flex_none()
                            .size(u(18.))
                            .rounded(u(r.radii.badge))
                            .bg(rgb(pal.surface))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(mini_svg("icons/layout.svg", 9., pal.muted)),
                    )
                })
                .child(div().flex_1().min_w_0().truncate().text_size(u(8.5)).text_color(rgb(pal.text)).child("Appearance"))
                .child(div().flex_none().w(u(16.)).h(u(9.)).rounded(u(r.radii.pill)).bg(rgb(pal.accent)))
        }
        Family::BulkUndo => {
            let dock_r = match variant {
                Variant::A => r.radii.pill,
                Variant::C => 0.,
                _ => r.radii.btn,
            };
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(u(4.))
                .child(
                    if variant == Variant::C {
                        div()
                            .w_full()
                            .px(u(6.))
                            .py(u(3.))
                            .rounded(u(dock_r))
                            .bg(rgb(pal.panel_bg))
                            .border_b_1()
                            .border_color(rgb(pal.rule))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(u(4.))
                            .child(div().min_w_0().truncate().font_family(fonts::mono()).text_size(u(8.)).text_color(rgb(pal.accent_text)).child("3 selected"))
                            .child(mini_pill("Remove", pal.danger_wash, pal.danger_text, r.radii.btn))
                    } else {
                        preview_box_rim(
                            div()
                                .w_full()
                                .px(u(6.))
                                .py(u(3.))
                                .rounded(u(dock_r))
                                .bg(rgb(pal.surface))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(u(4.))
                                .child(div().min_w_0().truncate().font_family(fonts::mono()).text_size(u(8.)).text_color(rgb(pal.accent_text)).child("3 selected"))
                                .child(mini_pill("Remove", pal.danger_wash, pal.danger_text, r.radii.btn)),
                            &r,
                            pal,
                        )
                    },
                )
                .when(matches!(variant, Variant::B | Variant::D), |d| {
                    d.child(div().w_full().h(u(3.)).rounded(u(r.radii.pill)).bg(rgb(pal.hover)).child(div().h_full().w(gpui::relative(0.6)).rounded(u(r.radii.pill)).bg(rgb(pal.accent))))
                })
        }
        Family::Modals => {
            let esc_rad = if r.radius_scale == 0.0 { 0. } else { 3. * r.radius_scale };
            match variant {
                Variant::B => div()
                    .w_full()
                    .h_full()
                    .flex()
                    .justify_end()
                    .child(preview_box_rim(
                        div()
                            .w(u(68.))
                            .h_full()
                            .px(u(6.))
                            .rounded(u(r.radii.badge))
                            .bg(rgb(pal.panel_bg))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(div().min_w_0().truncate().text_size(u(8.5)).text_color(rgb(pal.text)).child("Drawer")),
                        &r,
                        pal,
                    )),
                Variant::C => preview_box_rim(
                    div()
                        .w(u(88.))
                        .p(u(4.))
                        .rounded(u(r.radii.btn))
                        .bg(rgb(pal.surface))
                        .flex()
                        .flex_col()
                        .gap(u(2.))
                        .child(div().text_size(u(8.)).text_color(rgb(pal.text)).child("Open"))
                        .child(div().text_size(u(8.)).text_color(rgb(pal.danger_text)).child("Delete")),
                    &r,
                    pal,
                ),
                _ => preview_box_rim(
                    div()
                        .w_full()
                        .p(u(6.))
                        .rounded(u(if variant == Variant::Current { r.radii.card } else { r.radii.ctrl }))
                        .bg(rgb(pal.surface))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(u(4.))
                        .child(div().min_w_0().truncate().text_size(u(8.5)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal.text)).child("Confirm"))
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(u(3.))
                                .child(mini_pill("Esc", pal.hover, pal.body, esc_rad))
                                .child(mini_pill("OK", pal.accent, theme::on(pal.accent), r.radii.btn)),
                        ),
                    &r,
                    pal,
                ),
            }
        }
        Family::Stats => {
            if variant == Variant::C {
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap(u(4.))
                    .child(mini_pill("213 series", pal.surface, pal.text, r.radii.pill))
                    .child(mini_pill("42h read", pal.wash, pal.accent_text, r.radii.pill))
            } else {
                let sq_r = if r.radius_scale == 0.0 { 0. } else { 2. * r.radius_scale };
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(u(6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(matches!(variant, Variant::B | Variant::D), |d| d.border_r_1().border_color(rgb(pal.rule)))
                            .flex()
                            .flex_col()
                            .child(div().font_family(fonts::display()).text_size(u(14.)).font_weight(FontWeight::BOLD).text_color(rgb(pal.text)).child("213"))
                            .child(div().font_family(fonts::mono()).text_size(u(8.)).text_color(rgb(pal.muted)).child("SERIES")),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(u(2.))
                            .when(matches!(variant, Variant::A | Variant::D), |d| {
                                d.child(mini_pill("+18", pal.success_wash, pal.success, r.status_badge_radius))
                            })
                            .children([0.14f32, 0.30, 0.50, 0.72, 1.0].into_iter().map(|a| {
                                div().size(u(6.)).rounded(u(sq_r)).bg(theme::with_alpha(pal.accent, (a * 255.) as u8))
                            })),
                    )
            }
        }
        Family::ReaderEmpty => {
            let show_strip = matches!(variant, Variant::C | Variant::D) || r.overrides.reader_filmstrip_default;
            let bar_r = if variant == Variant::B {
                if r.radius_scale == 0.0 { 0. } else { 3. * r.radius_scale }
            } else {
                r.radii.pill
            };
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(u(5.))
                .child(
                    preview_box_rim(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(u(22.))
                            .px(u(7.))
                            .rounded(u(bar_r))
                            .bg(rgb(pal.surface))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(u(4.)),
                        &r,
                        pal,
                    )
                        .child(div().flex_none().font_family(fonts::mono()).text_size(u(8.)).text_color(rgb(pal.text)).child(if variant == Variant::Current { "12/24" } else { "12/24 9p" }))
                        .child(div().flex_1().min_w(u(14.)).h(u(3.)).rounded(u(r.radii.pill)).bg(rgb(pal.accent))),
                )
                .when(show_strip, |d| {
                    let tile_r = if r.radius_scale == 0.0 { 0. } else { 2. * r.radius_scale };
                    d.child(
                        div()
                            .flex_none()
                            .flex()
                            .gap(u(2.))
                            .child(div().w(u(6.)).h(u(14.)).rounded(u(tile_r)).bg(rgb(pal.accent)))
                            .child(div().w(u(6.)).h(u(14.)).rounded(u(tile_r)).bg(rgb(pal.hover))),
                    )
                })
        }
        Family::Filters => {
            let (inc_bg, inc_fg) = if r.drawer_genre_include_solid {
                (pal.accent, theme::on(pal.accent))
            } else {
                (pal.wash, pal.accent_text)
            };
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap(u(3.))
                .child(mini_pill("Action", inc_bg, inc_fg, if variant == Variant::Current { r.radii.badge } else { r.radii.pill }))
                .child(
                    mini_pill("Gore", pal.danger_wash, pal.danger_text, if variant == Variant::Current { r.radii.badge } else { r.radii.pill })
                        .when(r.drawer_genre_exclude_strikethrough, |d| d.line_through()),
                )
                .when(matches!(variant, Variant::C | Variant::D), |d| {
                    d.child(mini_pill("Any/In/Out", pal.surface, pal.muted, r.radii.btn))
                })
        }
        Family::Extensions => preview_box_rim(
            div()
                .w_full()
                .px(u(6.))
                .py(u(if variant == Variant::C { 3. } else { 5. }))
                .rounded(u(r.radii.btn))
                .bg(rgb(pal.surface))
                .flex()
                .items_center()
                .justify_between()
                .gap(u(4.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(u(3.))
                        .when(matches!(variant, Variant::B | Variant::D), |d| {
                            d.child(div().flex_none().size(u(5.)).rounded(u(r.radii.pill)).bg(rgb(pal.success)))
                        })
                        .child(div().min_w_0().truncate().text_size(u(8.5)).text_color(rgb(pal.text)).child("MangaDex"))
                        .when(matches!(variant, Variant::A | Variant::D), |d| {
                            d.child(mini_pill("18+", pal.danger_wash, pal.danger_text, r.status_badge_radius))
                        }),
                )
                .child(mini_pill(
                    if variant == Variant::B { "Install" } else { "Open" },
                    pal.wash,
                    pal.accent_text,
                    r.radii.btn,
                )),
            &r,
            pal,
        ),
        Family::Trackers => div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap(u(3.))
            .child(mini_pill(
                if matches!(variant, Variant::B | Variant::D) { "- 48.5 +" } else { "48/120" },
                pal.wash,
                pal.accent_text,
                r.radii.btn,
            ))
            .child(mini_pill(
                if variant == Variant::Current { "Score 8" } else { "8.5/10" },
                if variant == Variant::Current { pal.surface } else { pal.warning_wash },
                if variant == Variant::Current { pal.muted } else { pal.warning },
                r.radii.btn,
            ))
            .when(matches!(variant, Variant::A | Variant::C | Variant::D), |d| {
                d.child(mini_pill(if variant == Variant::C { "Note" } else { "Unlink" }, pal.danger_wash, pal.danger_text, r.radii.btn))
            }),
        Family::AppLock => preview_box_rim(
            div()
                .w_full()
                .px(u(7.))
                .py(u(5.))
                .rounded(u(r.radii.btn))
                .bg(rgb(if variant == Variant::Current { pal.bg } else { pal.panel_bg }))
                .flex()
                .items_center()
                .justify_between()
                .gap(u(4.))
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(u(5.))
                        .when(r.lock_show_brand, |d| {
                            d.child(div().flex_none().text_size(u(10.)).font_weight(FontWeight::BOLD).text_color(rgb(pal.accent_text)).child("玄"))
                        })
                        .when(!r.lock_show_brand, |d| {
                            d.child(mini_svg("icons/eye-off.svg", 10., pal.muted))
                        })
                        .when(matches!(variant, Variant::B | Variant::D), |d| {
                            d.child(
                                div()
                                    .flex()
                                    .gap(u(3.))
                                    .children((0..4).map(|i| {
                                        div().size(u(5.)).rounded(u(r.radii.pill)).bg(rgb(if i < 2 { pal.accent } else { pal.line }))
                                    })),
                            )
                        })
                        .when(matches!(variant, Variant::Current | Variant::A | Variant::C), |d| {
                            d.child(div().min_w_0().truncate().font_family(fonts::mono()).text_size(u(8.)).text_color(rgb(pal.muted)).child(if r.lock_show_brand { "PIN" } else { "Locked" }))
                        }),
                )
                .when(variant != Variant::B, |d| {
                    d.child(mini_pill("Hello", pal.accent, theme::on(pal.accent), r.radii.btn))
                }),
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

    fn apply_design_spec(&mut self, spec: DesignSpec, preserve_preset_id: bool, cx: &mut Context<Self>) {
        self.clear_confirms();
        if !preserve_preset_id {
            self.design_note.clear();
            self.design_note_tone = DesignNoteTone::Info;
            self.design_note_is_import = false;
        }
        self.store.update(cx, |s, cx| {
            s.set_design_spec(spec, preserve_preset_id, cx);
        });
        cx.refresh_windows();
    }

    fn reset_design_to_default(&mut self, cx: &mut Context<Self>) {
        self.design_note_tone = DesignNoteTone::Info;
        self.design_note_is_import = false;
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
        self.design_note_tone = DesignNoteTone::Info;
        self.design_note_is_import = false;
        self.design_note = "Copied Design Studio JSON to clipboard.".into();
        cx.emit(SettingsEvent::Toast {
            message: "Copied Design Studio JSON to clipboard.".into(),
            is_error: false,
        });
        cx.notify();
    }

    pub(in crate::settings) fn import_design_json(&mut self, raw: &str, cx: &mut Context<Self>) {
        self.import_design_json_inner(raw, true, cx);
    }

    fn import_design_json_inner(&mut self, raw: &str, clear_draft: bool, cx: &mut Context<Self>) {
        match design::validate_import_json(raw) {
            Ok((spec, warnings)) => {
                if clear_draft {
                    self.design_import.update(cx, |i, cx| i.clear(cx));
                    self.design_import_open = false;
                }
                self.design_note_is_import = true;
                self.design_note_tone = if warnings.is_empty() {
                    DesignNoteTone::Info
                } else {
                    DesignNoteTone::Warn
                };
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
                self.design_note_is_import = true;
                self.design_note_tone = DesignNoteTone::Error;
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
                let tip: SharedString = if id.is_empty() {
                    "Preview mini-cards with your active app theme".into()
                } else {
                    format!("Preview mini-cards with {lbl} palette only (app theme unchanged)").into()
                };
                choice_item(("ds-float-pal", i), lbl, on)
                    .h(u(24.))
                    .px(u(8.))
                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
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
                    .gap(u(6.))
                    .child(ui::status_pill(
                        status_text,
                        if custom_n == 0 { ui::StatusTone::Neutral } else { ui::StatusTone::Accent },
                    ))
                    .when(preview_only, |d| {
                        d.child(ui::status_pill("Preview only", ui::StatusTone::Warn))
                    })
                    .child(div().w(gpui::px(1.)).h(u(16.)).bg(rgb(theme::rule())))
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
        let can_reset_all = custom_n > 0 || design::last_error().is_some();
        let status_label = if custom_n == 0 {
            "22/22 set · Default".to_string()
        } else {
            format!("22/22 set · {custom_n} customized")
        };

        let reset_all_armed = self.confirm_design_reset;
        let reset_btn = ui::confirm_button_compact(
            "ds-reset-all",
            "Reset all to KuroYomi Default",
            "Confirm reset?",
            reset_all_armed,
        )
        .when(!can_reset_all, |d| d.opacity(0.45).cursor_default())
        .tooltip(move |_, cx| {
            let msg = if can_reset_all {
                "Reset edge style, all 22 families, and all 11 overrides to KuroYomi Default"
            } else {
                "Already using KuroYomi Default"
            };
            cx.new(|_| crate::Tip(msg.into())).into()
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            if !can_reset_all {
                return;
            }
            if !this.confirm_design_reset {
                this.clear_confirms();
                this.confirm_design_reset = true;
                this.arm_confirm_timer(cx);
                return cx.notify();
            }
            this.reset_design_to_default(cx);
        }));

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
                                    .tooltip(|_, cx| cx.new(|_| crate::Tip("Copy active Design Studio JSON to clipboard".into())).into())
                                    .on_click(cx.listener(|this, _, _, cx| this.copy_design_json(cx))),
                            )
                            .child(
                                ui::action_button_compact(
                                    "ds-paste-toggle",
                                    if self.design_import_open { "Hide paste" } else { "Paste JSON" },
                                    if self.design_import_open { ButtonTone::AccentText } else { ButtonTone::Secondary },
                                )
                                .tooltip(|_, cx| cx.new(|_| crate::Tip("Open inline JSON paste box or import directly from clipboard".into())).into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.design_import_open = !this.design_import_open;
                                    if !this.design_import_open && this.design_note_is_import {
                                        this.design_note.clear();
                                        this.design_note_tone = DesignNoteTone::Info;
                                        this.design_note_is_import = false;
                                    }
                                    cx.notify();
                                })),
                            )
                            .child(reset_btn),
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
                                    this.import_design_json_inner(&raw, true, cx);
                                })),
                        )
                        .child(
                            ui::action_button_compact("ds-import-clip", "From clipboard", ButtonTone::Secondary)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let raw = cx.read_clipboard(gpui::ClipboardKind::Standard).and_then(|c| c.text()).unwrap_or_default();
                                    if raw.trim().is_empty() {
                                        this.design_note_is_import = true;
                                        this.design_note_tone = DesignNoteTone::Error;
                                        this.design_note = "Clipboard is empty.".into();
                                        cx.notify();
                                    } else {
                                        this.import_design_json_inner(&raw, false, cx);
                                    }
                                })),
                        ),
                )
            })
            .when(!self.design_note.is_empty(), |d| {
                d.child(match self.design_note_tone {
                    DesignNoteTone::Info => note_line(&self.design_note),
                    DesignNoteTone::Warn | DesignNoteTone::Error => warn_line(&self.design_note),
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
                        } else if resolved.edge_style == EdgeStyle::SolidFill {
                            "V3 borderless".to_string()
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
                                .relative()
                                .flex_1()
                                .min_w(u(220.))
                                .max_w_full()
                                .p(u(10.))
                                .rounded(u(resolved.radii.card))
                                .bg(if on { theme::wash_rgba(theme::accent()) } else { rgb(theme::bg()) })
                                .when(resolved.edge_style == EdgeStyle::ElevatedDot, |d| d.shadow_sm())
                                .when(resolved.edge_style != EdgeStyle::SolidFill, |d| {
                                    d.border_1().border_color(if on && resolved.allows_colored_outer_ring {
                                        theme::with_alpha(theme::accent(), (resolved.max_accent_border_alpha * 255.).round() as u8)
                                    } else if on || resolved.edge_style == EdgeStyle::TopSpecular {
                                        theme::rim_strong()
                                    } else {
                                        rgb(theme::line())
                                    })
                                })
                                .when(resolved.edge_style == EdgeStyle::TopSpecular, |d| {
                                    d.child(ui::top_specular_bar(&resolved, theme::is_light()))
                                })
                                .flex()
                                .flex_col()
                                .gap(u(8.))
                                .cursor_pointer()
                                .when(resolved.edge_style != EdgeStyle::SolidFill, |d| {
                                    d.hover(|s| s.border_color(theme::rim_strong()))
                                })
                                .when(resolved.edge_style == EdgeStyle::SolidFill, |d| {
                                    d.hover(|s| s.bg(rgb(theme::hover())))
                                })
                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.apply_design_spec(next_spec.clone(), false, cx);
                                }))
                                .child(render_edge_swatch(style, &pal, &resolved))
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
                                        // Use `body()` on active wash for >= 4.5:1 across all 13 themes (incl. Latte / Cotton Candy).
                                        .text_color(rgb(if on { theme::body() } else { theme::muted() }))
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
                let on = q.is_empty() && !self.design_show_all && self.design_group == grp;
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
            choice_item("ds-grp-all", "All (22)", q.is_empty() && self.design_show_all)
                .tooltip(|_, cx| cx.new(|_| crate::Tip("Show all 22 component families on one page".into())).into())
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
                    let wiring = family_wiring_status(family);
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
                                        .when(wiring == WiringStatus::Partial, |d| {
                                            d.child(ui::status_pill("Partial", ui::StatusTone::Warn))
                                        })
                                        .when(wiring == WiringStatus::PreviewOnly, |d| {
                                            d.child(ui::status_pill("Preview", ui::StatusTone::Neutral))
                                        })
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
                                        .relative()
                                        .flex_1()
                                        .min_w(u(170.))
                                        .max_w_full()
                                        .p(u(8.))
                                        .rounded(u(resolved.radii.ctrl))
                                        .bg(if on { theme::wash_rgba(theme::accent()) } else { rgb(theme::surface()) })
                                        .when(resolved.edge_style == EdgeStyle::ElevatedDot, |d| d.shadow_sm())
                                        .when(resolved.edge_style != EdgeStyle::SolidFill, |d| {
                                            d.border_1().border_color(if on && resolved.allows_colored_outer_ring {
                                                theme::with_alpha(theme::accent(), (resolved.max_accent_border_alpha * 255.).round() as u8)
                                            } else if on || resolved.edge_style == EdgeStyle::TopSpecular {
                                                theme::rim_strong()
                                            } else {
                                                rgb(theme::border())
                                            })
                                        })
                                        .when(resolved.edge_style == EdgeStyle::TopSpecular, |d| {
                                            d.child(ui::top_specular_bar(&resolved, theme::is_light()))
                                        })
                                        .flex()
                                        .flex_col()
                                        .gap(u(6.))
                                        .cursor_pointer()
                                        .when(resolved.edge_style != EdgeStyle::SolidFill, |d| {
                                            d.hover(|s| s.border_color(theme::rim_strong()))
                                        })
                                        .when(resolved.edge_style == EdgeStyle::SolidFill, |d| {
                                            d.hover(|s| s.bg(rgb(theme::hover())))
                                        })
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
                                                .text_color(rgb(if on { theme::body() } else { theme::muted() }))
                                                .child(v_desc),
                                        )
                                })),
                        )
                })
                .collect();

            out.push(section(
                "Component families (22)",
                "Unbadged families apply live now. Partial = primary flag live; Preview = saved for Layer 6 layout polish.",
                self.tracked_row(
                    schema::ids::APP_DESIGN_FAMILIES,
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(u(10.))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(u(8.))
                                .child(choice_group(group_tabs))
                                .when(!q.is_empty(), |d| {
                                    d.child(ui::status_pill("Searching all 22", ui::StatusTone::Info))
                                }),
                        )
                        .child(many(family_rows)),
                ),
            ));
        }

        // 11 Fine Overrides.
        let mut ov_rows: Vec<gpui::Div> = Vec::new();
        let def_ov = design::DesignOverrides::default();

        if override_matches_query("radius_scale", "Corner radius scale", "square tight subtle default soft round 0x 0.5x 0.75x 1x 1.25x 1.5x badge btn ctrl card custom", &q) {
            let active_scale = resolved.radius_scale;
            let is_c = (active_scale - def_ov.radius_scale).abs() > 1e-4;
            let matches_stop = RADIUS_STOPS
                .iter()
                .any(|&(val, _)| (active_scale - val).abs() <= 1e-4);
            let reset_s = {
                let mut s = spec.clone();
                s.overrides.radius_scale = def_ov.radius_scale;
                s
            };
            let mut rad_items: Vec<AnyElement> = RADIUS_STOPS
                .iter()
                .enumerate()
                .map(|(i, &(val, lbl))| {
                    let on = (active_scale - val).abs() <= 1e-4;
                    let next = {
                        let mut s = spec.clone();
                        s.overrides.radius_scale = val;
                        s
                    };
                    choice_item(("ds-rad", i), lbl, on)
                        .on_click(cx.listener(move |this, _, _, cx| this.apply_design_spec(next.clone(), false, cx)))
                        .into_any_element()
                })
                .collect();
            if !matches_stop {
                let seg_style = ui::segmented_style(&resolved);
                let custom_lbl = format_custom_radius_label(active_scale);
                rad_items.push(
                    div()
                        .id("ds-rad-custom")
                        .flex_none()
                        .max_w_full()
                        .h(u(ui::SEG_INNER_H))
                        .px(u(11.))
                        .rounded(u(seg_style.inner_radius))
                        .bg(rgb(seg_style.active_bg))
                        .text_color(rgb(seg_style.active_fg))
                        .font_family(fonts::sans())
                        .text_size(u(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_default()
                        .tooltip(|_, cx| cx.new(|_| crate::Tip("Custom radius scale loaded from JSON. Choose a preset stop or Reset item to change.".into())).into())
                        .child(div().min_w_0().truncate().child(custom_lbl))
                        .into_any_element(),
                );
            }
            ov_rows.push(labelled_row(
                label(
                    "Corner radius scale",
                    format!(
                        "Active {:.2}x — badge {:.1} / btn {:.1} / ctrl {:.1} / card {:.1} px.",
                        active_scale, resolved.radii.badge, resolved.radii.btn, resolved.radii.ctrl, resolved.radii.card
                    ),
                ),
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(6.))
                    .child(choice_group(rad_items))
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
                label(
                    "Layout density",
                    format!(
                        "Live on wide sidebar ({:.0}px) and sidebar rows ({:.0}px); list row density ({:.0}px) lands in Layer 6.",
                        resolved.sidebar_width_wide, resolved.sidebar_row_height_px, resolved.row_height_px
                    ),
                ),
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
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(6.))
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
            "Use rotating Dial picker (saved for Layer 6)",
            "Saved preference for rotating category Dial vs dropdown menu (wiring lands in Layer 6).",
            spec.overrides.use_dial_picker,
            def_ov.use_dial_picker,
            |s, v| s.overrides.use_dial_picker = v,
        );
        add_toggle(
            "app_lock_stealth",
            "ds-ov-stealth",
            "App Lock stealth mode",
            "Hide KuroYomi branding on the lock screen for public privacy.",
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
            "Show the mini thumbnail filmstrip when opening a chapter (applies to newly opened chapters).",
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

        if !q.is_empty() && out.len() <= 2 && !is_toolbar_query(&q) {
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

    fn composite_rgb(fg: u32, bg: u32, alpha: f32) -> u32 {
        let ch = |c: u32, s: u32| ((c >> s) & 0xFF) as f32;
        let mix_c = |s: u32| (ch(fg, s) * alpha + ch(bg, s) * (1.0 - alpha)).round().clamp(0.0, 255.0) as u32;
        (mix_c(16) << 16) | (mix_c(8) << 8) | mix_c(0)
    }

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
    fn design_search_matches_tokens_without_single_letter_spam() {
        assert!(family_matches_query(Family::Sidebar, "outlined"));
        assert!(family_matches_query(Family::SeriesPanel, "12"));
        assert!(family_matches_query(Family::AppLock, "stealth"));
        assert!(!family_matches_query(Family::Stats, "a"), "single letter 'a' must not match every family");
        assert!(!family_matches_query(Family::Stats, "filmpad-nonexistent"));

        assert!(edge_matches_query(EdgeStyle::PureWash, "v1"));
        assert!(edge_matches_query(EdgeStyle::TopSpecular, "specular"));
        assert!(!edge_matches_query(EdgeStyle::SolidFill, "ring"));
        assert!(!edge_matches_query(EdgeStyle::NeutralHairline, "ring"));
        assert!(!edge_matches_query(EdgeStyle::SolidFill, "border"));
        assert!(!edge_matches_query(EdgeStyle::TopSpecular, "a"));
        assert!(!edge_matches_query(EdgeStyle::PureWash, "e"), "single letter 'e' must not match all edges");
        assert!(family_matches_query(Family::Extensions, "18+"));
        assert!(family_matches_query(Family::Toggles, "on/off"));
        assert!(family_matches_query(Family::Filters, "any/in/out"));
        assert!(family_matches_query(Family::Updates, "+n"));
        assert!(family_matches_query(Family::Tokens, "radius"));
        assert!(edge_matches_query(EdgeStyle::PureWash, "v1-v6"));
        assert!(is_toolbar_query("import"));
        assert_eq!(format_custom_radius_label(1.4999), "Custom 1.4999x");
        assert_eq!(format_custom_radius_label(0.83), "Custom 0.83x");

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
        // Case-insensitive built-in theme lookup.
        assert_eq!(theme::find("KURO").id, "kuro");
        assert_eq!(theme::find("Nano").id, "kuro");

        assert_eq!(theme::bg(), before_bg, "preview_snapshot must not mutate global bg");
        assert_eq!(theme::is_light(), before_light, "preview_snapshot must not mutate global light flag");
    }

    #[test]
    fn active_studio_cards_meet_wcag_contrast_across_all_themes_and_pure_black() {
        for t in theme::THEMES {
            for pure_black in [false, true] {
                let pal = theme::preview_snapshot(t.id, "", pure_black);
                let alpha = if pal.is_light { 0x24 as f32 / 255.0 } else { 0x29 as f32 / 255.0 };
                let on_panel = composite_rgb(pal.accent, pal.panel_bg, alpha);
                let ratio = theme::contrast_ratio(pal.body, on_panel);
                assert!(
                    ratio >= 4.5,
                    "active card body() text failed WCAG 4.5:1 on {} (pure_black={}): {:.2}",
                    t.id,
                    pure_black,
                    ratio
                );
                let pill_bg = composite_rgb(pal.text, pal.panel_bg, 0x14 as f32 / 255.0);
                let pill_ratio = theme::contrast_ratio(pal.body, pill_bg);
                assert!(
                    pill_ratio >= 4.5,
                    "StatusTone::Neutral body() failed WCAG 4.5:1 on {} panel_bg (pure_black={}): {:.2}",
                    t.id,
                    pure_black,
                    pill_ratio
                );
                let kbd_ratio = theme::contrast_ratio(pal.body, pal.hover);
                assert!(
                    kbd_ratio >= 4.5,
                    "keycap body() on hover failed WCAG 4.5:1 on {} (pure_black={}): {:.2}",
                    t.id,
                    pure_black,
                    kbd_ratio
                );
            }
        }
    }
}
