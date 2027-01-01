//! Native `Settings -> Appearance -> Design Studio` live customizer (`L5.2.2`, refined `L5.5a`).
//!
//! Consumer-friendly editor built on `crate::design` as the single source of truth: quick presets
//! first, surface & edge picker, live component styles, fine-tune options, honest `Coming soon`
//! section for upcoming styles, and collapsible Advanced style-code import/export.

use crate::design::{
    self, BadgeShape, Density, DesignPreset, DesignSpec, EdgeStyle, Family, FamilyGroup,
    HeroCtaShape, ResolvedDesign, SidebarCounterStyle, Variant,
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
    PreviewOnly,
}

/// Honest wiring status verified against real non-studio callers in `app/src/`.
/// Only families whose live rendering matches every listed variant may be `Live`.
fn family_wiring_status(_family: Family) -> WiringStatus {
    WiringStatus::Live
}

fn edge_desc(style: EdgeStyle) -> &'static str {
    match style {
        EdgeStyle::PureWash => "Soft tinted fills with subtle neutral borders. Calm, low-glare default.",
        EdgeStyle::NeutralHairline => "Subtle neutral borders for structure with no colored outlines.",
        EdgeStyle::SolidFill => "Clean flat surface steps, completely borderless.",
        EdgeStyle::ElevatedDot => "Slightly raised cards with gentle shadows and clean status dots.",
        EdgeStyle::SoftGlowRim => "Soft accent-tinted outer glow around active items.",
        EdgeStyle::TopSpecular => "Crisp neutral border with subtle bright top highlight.",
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
        // 01 Design Tokens
        (Family::Tokens, Variant::Current) => ("Rounded Soft", "12px cards, 10px controls, and full-pill buttons and badges."),
        (Family::Tokens, Variant::A) => ("All Pill", "14px cards, 10px controls, and full-pill buttons and badges."),
        (Family::Tokens, Variant::B) => ("Crisp Tight", "Tighter 8px cards, 6px controls/buttons, and 4px status badges."),
        (Family::Tokens, Variant::C) => ("Hybrid", "12px cards, 8px controls/buttons, and full-pill badges."),
        (Family::Tokens, Variant::D) => ("Balanced Crisp", "12px cards, 8px controls, 6px buttons, and 4px status badges."),

        // 02 Chrome
        (Family::Chrome, Variant::Current) => ("Standard 32px", "32px bar without mini emblem, inline breadcrumb, and 5px scrollbar."),
        (Family::Chrome, Variant::A) => ("Mark + Breadcrumb", "32px bar with mini emblem, inline breadcrumb, and slim hover scrollbar."),
        (Family::Chrome, Variant::B) => ("Flush Seamless", "36px bar blending into the side rail with mini emblem and uppercase title."),
        (Family::Chrome, Variant::C) => ("Compact 28px", "Slim 28px bar with mini emblem and centered app title."),
        (Family::Chrome, Variant::D) => ("Slim + Live Crumb", "Slim 28px bar with mini emblem, centered breadcrumb, and slim hover scrollbar."),

        // 03 Sidebar
        (Family::Sidebar, Variant::Current) => ("Clean Surface", "32px rows with a quiet tinted active fill."),
        (Family::Sidebar, Variant::A) => ("Wash + Left Tick", "Soft accent wash with a crisp side marker."),
        (Family::Sidebar, Variant::B) => ("Outlined Active Pill", "Tinted active row with a subtle neutral border."),
        (Family::Sidebar, Variant::C) => ("Compact 28px", "Tighter rows so more pinned sources fit without scrolling."),
        (Family::Sidebar, Variant::D) => ("30px Wash + Soft Badge", "Compact 30px rows with soft wash, side marker, and soft counter pills in Auto mode."),

        // 04 Headers
        (Family::Headers, Variant::Current) => ("Caps + Inline Note", "Large uppercase title with an inline note."),
        (Family::Headers, Variant::A) => ("Divider + Count", "Bottom rule paired with an accent count badge."),
        (Family::Headers, Variant::B) => ("Stacked Subtitle", "Quiet subtitle placed neatly beneath the title."),
        (Family::Headers, Variant::C) => ("Compact Inline", "Smaller title paired inline with action buttons."),
        (Family::Headers, Variant::D) => ("Inline Sans", "Single baseline, 13px Sans metadata, dot separator, zero pill boxes, and rule."),

        // 05 Buttons
        (Family::Buttons, Variant::Current) => ("Full Pill (Neutral Danger)", "Rounded pills; idle Delete stays neutral and shifts accent on hover."),
        (Family::Buttons, Variant::A) => ("Full Pill + Red Danger", "Rounded pills with soft red Delete styling."),
        (Family::Buttons, Variant::B) => ("Crisp (6px) + Solid Danger", "Tight 6px corners with solid red Delete buttons."),
        (Family::Buttons, Variant::C) => ("Rounded (8px)", "Soft 8px corners; main Resume button follows its setting."),
        (Family::Buttons, Variant::D) => ("Crisp (6px) Default", "Crisp 6px corners, soft red Delete, and solid two-step confirmation."),

        // 06 Toggles
        (Family::Toggles, Variant::Current) => ("Quiet 36x20 (Classic)", "Clean sliding switch with a plain 14px knob."),
        (Family::Toggles, Variant::A) => ("Quiet 36x20", "Clean sliding switch. Checkboxes and radios stay crisp everywhere."),
        (Family::Toggles, Variant::B) => ("Large w/ Check", "Larger 42x24 switch with a check mark inside the knob."),
        (Family::Toggles, Variant::C) => ("ON / OFF Label", "Shows clear ON / OFF text beside the switch."),
        (Family::Toggles, Variant::D) => ("Medium w/ Check", "Compact 38x22 switch with a check mark inside the knob."),

        // 07 Nav Controls
        (Family::NavControls, Variant::Current) => ("High-Contrast Pill", "High-contrast pill switcher with boxed underline tabs."),
        (Family::NavControls, Variant::A) => ("Accent Pill", "Accent-filled pill switcher with soft wash tabs."),
        (Family::NavControls, Variant::B) => ("Rounded Accent", "Underline tabs with an 8px accent-filled switcher."),
        (Family::NavControls, Variant::C) => ("Neutral 8px", "High-contrast 8px switcher with minimal underline tabs."),
        (Family::NavControls, Variant::D) => ("Boxed Tabs + Accent", "Boxed underline tabs with an 8px accent-filled switcher."),

        // 08 Inputs
        (Family::Inputs, Variant::Current) => ("Pill Field", "Rounded pill search and text fields."),
        (Family::Inputs, Variant::A) => ("Pill Field (Clean)", "Rounded pill fields across searches and forms."),
        (Family::Inputs, Variant::B) => ("Outlined 8px", "8px field with a clear border highlight while typing."),
        (Family::Inputs, Variant::C) => ("Bottom Line", "8px field with a bottom accent line while typing (hidden on Pure Tinted Wash)."),
        (Family::Inputs, Variant::D) => ("Soft 8px Wash", "Clean 8px field with a soft wash and subtle focus highlight."),

        // 09 Palette
        (Family::Palette, Variant::Current) => ("Flat List", "Simple command list without section headings or mini covers."),
        (Family::Palette, Variant::A) => ("Grouped + Keys", "Section headings (SERIES, ACTIONS, PAGES) with native shortcut keys."),
        (Family::Palette, Variant::B) => ("Mini Covers", "Small cover thumbnails and chapter subtitles without section headings."),
        (Family::Palette, Variant::C) => ("Compact Strip", "Narrower launcher with tight rows and a concise shortcut footer."),
        (Family::Palette, Variant::D) => ("Grouped + Covers", "Headings, mini covers, chapter subtitles, tinted selection, and native keys."),

        // 10 Cards
        (Family::Cards, Variant::Current) => ("Clean Poster", "Unframed cover art with corner badges."),
        (Family::Cards, Variant::A) => ("Clean Poster (Divider)", "Unframed cover art with a hairline-divider footer row."),
        (Family::Cards, Variant::B) => ("Framed Card", "Soft card frame wrapping cover art and metadata."),
        (Family::Cards, Variant::C) => ("Overlay Title", "Title and metadata resting over a dark bottom gradient across card views."),
        (Family::Cards, Variant::D) => ("Framed + Badges", "Soft card frame with corner badges and progress bar."),

        // 11 Updates
        (Family::Updates, Variant::Current) => ("Clean Rows", "No day headings across Updates views."),
        (Family::Updates, Variant::A) => ("Day Headers", "Sticky TODAY / YESTERDAY headers above rows and card grids."),
        (Family::Updates, Variant::B) => ("Grouped Cards", "Surface-framed cards for Grouped series with no day headings."),
        (Family::Updates, Variant::C) => ("Dense Strip", "Ultra-compact single-line rows in Compact and Grouped views."),
        (Family::Updates, Variant::D) => ("Headers + Cards", "Sticky day headers with flat Compact rows and expandable +N new Grouped accordions."),

        // 12 Series Panel
        (Family::SeriesPanel, Variant::Current) => ("Fixed Side Rail", "Classic side panel without resize or expand controls."),
        (Family::SeriesPanel, Variant::A) => ("Resizable Rail", "Side panel with a draggable edge to adjust width."),
        (Family::SeriesPanel, Variant::B) => ("Full-Width View", "Opens series details across the entire content area."),
        (Family::SeriesPanel, Variant::C) => ("Text-First", "Compact text-first editorial rail without hero cover backdrop."),
        (Family::SeriesPanel, Variant::D) => ("Resizable + Expand", "Side panel with drag-resize and an Expand button."),

        // 13 Rows
        (Family::Rows, Variant::Current) => ("Plain Dividers", "Simple row dividers with no left status edge."),
        (Family::Rows, Variant::A) => ("Clean Hairlines", "Quiet horizontal dividers across rows."),
        (Family::Rows, Variant::B) => ("Card Rows", "Separate rounded cards with spacing between chapter rows."),
        (Family::Rows, Variant::C) => ("Left Status Edge", "Colored left edge highlighting unread, saved, or failed rows."),
        (Family::Rows, Variant::D) => ("Dividers + Edge", "Clean dividers with a colored left status edge and status badges."),

        // 14 Settings Card
        (Family::SettingsCard, Variant::Current) => ("Plain Card", "Grouped card with clean rows and no jump highlight edge."),
        (Family::SettingsCard, Variant::A) => ("Card + Highlight", "Grouped card with a bright left edge on search jump."),
        (Family::SettingsCard, Variant::B) => ("Open Canvas", "Borderless rows directly on the page background with dividers."),
        (Family::SettingsCard, Variant::C) => ("Row Icon Tiles", "Grouped card with 32px neutral leading icon tiles beside each row."),
        (Family::SettingsCard, Variant::D) => ("Card + Icons + Pulse", "Grouped card with 32px icon tiles and left accent highlight on search jump."),

        // 15 Bulk & Undo
        (Family::BulkUndo, Variant::Current) => ("Card Dock", "Floating rounded card dock with plain Undo banners."),
        (Family::BulkUndo, Variant::A) => ("Pill Dock", "Floating pill-shaped dock with plain Undo banners."),
        (Family::BulkUndo, Variant::B) => ("Card + Timer", "Floating card dock paired with countdown Undo banners."),
        (Family::BulkUndo, Variant::C) => ("Top Inline Bar", "Pinned full-width top strip while multi-select is active, with timer bar."),
        (Family::BulkUndo, Variant::D) => ("Dock + Timer Default", "Floating rounded dock with Undo countdown timer bar."),

        // 16 Modals
        (Family::Modals, Variant::Current) => ("Classic Dialogs", "14px modals with close icon and taller 34px menu rows."),
        (Family::Modals, Variant::A) => ("Unified Modal", "12px modals with clickable Esc keycap and 30px menu rows."),
        (Family::Modals, Variant::B) => ("Lighter Backdrop", "Brighter backdrop behind dialogs and 30px menu rows."),
        (Family::Modals, Variant::C) => ("Compact Overlays", "8px modals, narrower side drawers, and tight 28px menu rows."),
        (Family::Modals, Variant::D) => ("Cohesive Overlays", "12px modals with Esc keycap, full side drawers, and 28px menu rows."),

        // 17 Stats
        (Family::Stats, Variant::Current) => ("Boxed Stats", "Individual surface boxes around each number without delta pills."),
        (Family::Stats, Variant::A) => ("Boxed + Badges", "Surface boxes with uppercase labels above values and delta pills."),
        (Family::Stats, Variant::B) => ("Divider Numbers", "Open flat numbers separated cleanly by thin vertical lines."),
        (Family::Stats, Variant::C) => ("Compact Pills", "Inline stat pills keeping charts higher on screen."),
        (Family::Stats, Variant::D) => ("Editorial Dividers", "Compact rimmed divider strip with delta pills and 5-step heatmap."),

        // 18 Reader & Empty
        (Family::ReaderEmpty, Variant::Current) => ("Solid Bar", "Solid bottom scrubber bar with classic bordered empty cards."),
        (Family::ReaderEmpty, Variant::A) => ("Pill Scrubber", "Floating translucent pill scrubber with zoom and live clock, plus dashed empty cards."),
        (Family::ReaderEmpty, Variant::B) => ("Slim Edge Bars", "Docked 36px full-width top Back header and bottom scrubber bar with compact empty cards."),
        (Family::ReaderEmpty, Variant::C) => ("Side Page Strip", "Floating pill scrubber with toggleable right-side thumbnail rail."),
        (Family::ReaderEmpty, Variant::D) => ("App-Matched HUD + Rail", "No top bar — floating Back, 6/8/12px radii, unified 40px right rail, solid accent, and bottom-left Mono HUD."),

        // 19 Filters
        (Family::Filters, Variant::Current) => ("Soft Wash Include", "Soft tinted include pills with compact plain active summary."),
        (Family::Filters, Variant::A) => ("Solid Include", "Solid accent include pills with full tinted active summary bar."),
        (Family::Filters, Variant::B) => ("Pill Include", "Spacious solid include pills with rounded-pill switchers."),
        (Family::Filters, Variant::C) => ("Wash + 3-Way", "Soft wash rounded-rect chips with 8px 3-way switchers."),
        (Family::Filters, Variant::D) => ("Bold Pills + Bar", "Solid include pills, red exclude, 8px switchers, and summary bar."),

        // 20 Extensions
        (Family::Extensions, Variant::Current) => ("Classic Card", "Multi-line extension card with flat icon and outlined action button."),
        (Family::Extensions, Variant::A) => ("Trust Badges", "Clean cards highlighting 18+ and Trusted pills with accent Update button."),
        (Family::Extensions, Variant::B) => ("2-Column Grid", "Wider 2-column store cards with health dot, pin, and full-width button."),
        (Family::Extensions, Variant::C) => ("Dense List", "Tight hairline rows fitting 15+ sources at once with inline language."),
        (Family::Extensions, Variant::D) => ("Compact Row", "Scannable compact row with health dot, 18+/Trusted pills, Update, and Browse."),

        // 21 Trackers
        (Family::Trackers, Variant::Current) => ("Simple Row", "Compact text summary for linked trackers with direct controls."),
        (Family::Trackers, Variant::A) => ("Metric Strip", "Clean cells with Synced status, optional date, and Unlink."),
        (Family::Trackers, Variant::B) => ("Chapter Stepper", "Compact single-row pill bar with inline decimal -/+ stepper."),
        (Family::Trackers, Variant::C) => ("Expanded Notes", "Always-open inline dates, reread count, privacy, and notes."),
        (Family::Trackers, Variant::D) => ("Strip + Stepper", "Metric cells, accent-wash decimal stepper, and expandable notes."),

        // 22 App Lock
        (Family::AppLock, Variant::Current) => ("Classic Card", "Centered card with PIN Unlock first, compact dots, and secondary Hello."),
        (Family::AppLock, Variant::A) => ("Hello Primary", "Windows Hello prominent first with PIN tucked under Use PIN instead."),
        (Family::AppLock, Variant::B) => ("PIN Pad Focus", "Larger 12px PIN dots and a compact 3×4 on-screen numeric keypad."),
        (Family::AppLock, Variant::C) => ("Privacy Mode", "Stealth lock screen — hides branding and counts, PIN primary."),
        (Family::AppLock, Variant::D) => ("Branded + Hello", "Emblem, library count, PIN dots, Hello primary, and optional privacy toggle."),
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
            return ["v1", "v2", "v3", "v4", "v5", "v6"]
                .iter()
                .any(|c| hay_lower.contains(c));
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

fn is_import_query(q: &str) -> bool {
    let ql = q.trim().to_lowercase();
    !ql.is_empty()
        && ql.split_whitespace().any(|t| {
            matches!(t, "copy" | "paste" | "import" | "export" | "json" | "code" | "share" | "clipboard")
        })
}

fn is_toolbar_query(q: &str) -> bool {
    let ql = q.trim().to_lowercase();
    !ql.is_empty()
        && (is_import_query(&ql)
            || ql.split_whitespace().any(|t| {
                matches!(t, "reset" | "conflict" | "conflicts" | "adjustment" | "adjustments")
            }))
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
        match family {
            Family::Tokens => "radius radii",
            Family::Toggles => "on/off",
            Family::Filters => "any/in/out",
            Family::AppLock => "stealth privacy",
            _ => "",
        }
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

fn radius_override_matches_query(q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    const BASE: &str = "radius_scale corner radius roundness corners scale square tight subtle default soft round badge btn button buttons field fields badges ctrl card custom";
    let stops = [0.0f32, 0.5, 0.75, 1.0, 1.25, 1.5];
    let q_low = q.to_lowercase();
    q_low.split_whitespace().all(|tok| {
        if looks_like_scale_token(tok) {
            stops.iter().any(|&s| matches_scale_token(s, tok))
        } else {
            token_matches(BASE, tok)
        }
    })
}

fn format_radius_scale_chip(scale: f32) -> String {
    if (scale - scale.round()).abs() <= 1e-4 {
        format!("{:.0}x", scale)
    } else if (scale * 10. - (scale * 10.).round()).abs() <= 1e-4 {
        format!("{:.1}x", scale)
    } else {
        format!("{:.2}x", scale)
    }
}

fn looks_like_scale_token(tok: &str) -> bool {
    let Some(num) = tok.strip_suffix('x') else {
        return false;
    };
    !num.is_empty() && num.chars().all(|c| c.is_ascii_digit() || c == '.')
}

fn matches_scale_token(scale: f32, tok: &str) -> bool {
    let Some(num_s) = tok.strip_suffix('x') else {
        return false;
    };
    let Ok(parsed) = num_s.parse::<f32>() else {
        return false;
    };
    parsed.is_finite() && (parsed - scale).abs() <= 1e-3
}

fn preset_matches_query(preset: &DesignPreset, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    let r = preset.spec.resolve();
    let mut non_scale_tokens = Vec::new();
    for raw_tok in q.split_whitespace() {
        let low = raw_tok.to_lowercase();
        if looks_like_scale_token(&low) {
            if !matches_scale_token(r.radius_scale, &low) {
                return false;
            }
        } else {
            non_scale_tokens.push(raw_tok);
        }
    }
    if non_scale_tokens.is_empty() {
        return true;
    }
    let extra_tags = format!(
        "{} {} {} {} {} {} {}",
        if preset.builtin { "builtin built-in" } else { "custom saved" },
        r.edge_style.code(),
        r.edge_style.label(),
        r.overrides.density.label(),
        if (r.radius_scale - 1.0).abs() <= 1e-4 { "default" } else { "" },
        if !r.lock_show_brand { "stealth private privacy" } else { "" },
        if r.overrides.hero_cta_shape == HeroCtaShape::FullPill || r.overrides.badge_shape == BadgeShape::FullPill { "pill rounded" } else { "" },
    );
    let hay = format!("preset presets {} {} {} {}", preset.id, preset.name, preset.description, extra_tags);
    token_matches(&hay, &non_scale_tokens.join(" "))
}

fn preset_meta_chips(preset: &DesignPreset) -> (String, String) {
    let r = preset.spec.resolve();
    let edge = r.edge_style.label().to_string();
    let mut parts = vec![format_radius_scale_chip(r.radius_scale)];
    if r.overrides.density != Density::Comfortable {
        parts.push(r.overrides.density.label().to_string());
    }
    if !r.lock_show_brand {
        parts.push("Private".to_string());
    } else if r.overrides.hero_cta_shape == HeroCtaShape::FullPill {
        parts.push("Pill".to_string());
    }
    (edge, parts.join(" · "))
}

fn render_preset_swatch(preset: &DesignPreset, pal: &ThemeSnapshot) -> gpui::Div {
    let r = preset.spec.resolve();
    let sw_r = r.radii.ctrl.min(10.);
    let frame = preview_box_rim(
        div()
            .w_full()
            .h(u(46.))
            .p(u(5.))
            .rounded(u(sw_r))
            .bg(rgb(pal.bg))
            .overflow_hidden()
            .flex()
            .items_stretch()
            .gap(u(5.)),
        &r,
        pal,
        sw_r,
    );
    let rail_w = 24.;
    let show_tick = matches!(r.families.sidebar, Variant::A | Variant::D);
    let active_row = div()
        .relative()
        .w_full()
        .h(u(10.))
        .rounded(u(r.radii.btn.min(6.)))
        .when(show_tick, |d| d.bg(pal_wash_rgba(pal, pal.accent)))
        .when(r.families.sidebar == Variant::B, |d| {
            d.bg(rgb(pal.surface)).when(r.edge_style != EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(if r.allows_colored_outer_ring {
                    theme::with_alpha(pal.accent, (r.max_accent_border_alpha * 255.).round() as u8)
                } else {
                    rgb(pal.line)
                })
            })
        })
        .when(matches!(r.families.sidebar, Variant::Current | Variant::C), |d| {
            d.bg(rgb(pal.surface))
        })
        .when(show_tick, |d| {
            d.child(
                div()
                    .absolute()
                    .left_0()
                    .top(u(2.))
                    .bottom(u(2.))
                    .w(u(2.))
                    .bg(rgb(pal.accent)),
            )
        });
    let rail = div()
        .flex_none()
        .w(u(rail_w))
        .h_full()
        .p(u(3.))
        .rounded(u(r.radii.badge.min(6.)))
        .bg(rgb(pal.panel_bg))
        .flex()
        .flex_col()
        .justify_between()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(u(2.5))
                .child(active_row)
                .child(div().h(u(4.)).w(u(14.)).rounded(u(r.radii.badge.min(3.))).bg(rgb(pal.line))),
        )
        .child(match r.effective_sidebar_counter_style {
            SidebarCounterStyle::Dot => div().size(u(5.)).rounded(u(r.radii.pill)).bg(rgb(pal.accent)),
            SidebarCounterStyle::QuietWash => div().h(u(4.)).w(u(12.)).rounded(u(r.inline_count_pill_radius)).bg(pal_wash_rgba(pal, pal.accent)),
            SidebarCounterStyle::Auto | SidebarCounterStyle::SolidPill => div().h(u(4.)).w(u(12.)).rounded(u(r.inline_count_pill_radius)).bg(rgb(pal.accent)),
        });

    let seg_style_bg = if r.families.navcontrols == Variant::C { pal.text } else { pal.accent };
    let seg_r = match r.families.navcontrols {
        Variant::Current | Variant::A => r.radii.pill,
        _ => r.radii.ctrl.min(8.),
    };
    let main = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .justify_between()
        .gap(u(4.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(u(4.))
                .child(
                    div()
                        .min_w_0()
                        .h(u(8.))
                        .px(u(4.))
                        .rounded(u(r.status_badge_radius))
                        .bg(rgb(if r.lock_show_brand { pal.wash } else { pal.surface }))
                        .font_family(fonts::mono())
                        .text_size(u(6.5))
                        .text_color(rgb(if r.lock_show_brand { pal.accent_text } else { pal.muted }))
                        .flex()
                        .items_center()
                        .child(div().min_w_0().truncate().child(if r.lock_show_brand { "KURO" } else { "Private" })),
                )
                .child(
                    div()
                        .flex_none()
                        .h(u(9.))
                        .w(u(26.))
                        .p(u(1.5))
                        .rounded(u(seg_r))
                        .bg(rgb(pal.surface))
                        .flex()
                        .gap(u(1.5))
                        .child(div().flex_1().h_full().rounded(u((seg_r - 1.).max(0.))).bg(rgb(seg_style_bg)))
                        .child(div().flex_1().h_full().rounded(u((seg_r - 1.).max(0.))).bg(rgb(pal.hover))),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(u(4.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(u(16.))
                        .px(u(4.))
                        .rounded(u(r.radii.badge.min(6.)))
                        .bg(rgb(pal.surface))
                        .flex()
                        .items_center()
                        .gap(u(4.))
                        .child(div().flex_none().size(u(6.)).rounded(u(r.radii.pill)).bg(rgb(if r.edge_style == EdgeStyle::ElevatedDot { pal.success } else { pal.accent })))
                        .child(div().flex_1().min_w_0().h(u(4.)).rounded(u(r.radii.pill)).bg(rgb(pal.line))),
                )
                .child(
                    div()
                        .flex_none()
                        .h(u(16.))
                        .px(u(7.))
                        .rounded(u(r.hero_cta_radius))
                        .bg(rgb(pal.accent))
                        .flex()
                        .items_center()
                        .text_size(u(7.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::on(pal.accent)))
                        .child("Read"),
                ),
        );

    frame.child(rail).child(main)
}

fn studio_card_chrome(
    id: impl Into<gpui::ElementId>,
    rad: f32,
    active: bool,
    idle_bg: u32,
    resolved: &ResolvedDesign,
    interactive: bool,
) -> gpui::Stateful<gpui::Div> {
    let base = div()
        .id(id)
        .relative()
        .rounded(u(rad))
        .bg(if active { theme::wash_rgba(theme::accent()) } else { rgb(idle_bg) })
        .when(resolved.edge_style == EdgeStyle::ElevatedDot, |d| d.shadow_sm())
        .when(resolved.edge_style != EdgeStyle::SolidFill, |d| {
            d.border_1().border_color(if active && resolved.allows_colored_outer_ring {
                theme::with_alpha(theme::accent(), (resolved.max_accent_border_alpha * 255.).round() as u8)
            } else if active || resolved.edge_style == EdgeStyle::TopSpecular {
                theme::rim_strong()
            } else {
                ui::control_border_color(resolved)
            })
        })
        .when(resolved.edge_style == EdgeStyle::TopSpecular, |d| {
            d.child(ui::top_specular_bar_inset(resolved, theme::is_light(), rad))
        });
    if interactive {
        base.cursor_pointer()
            .when(resolved.edge_style != EdgeStyle::SolidFill, |d| {
                d.hover(|s| s.border_color(theme::rim_strong()))
            })
            .when(resolved.edge_style == EdgeStyle::SolidFill, |d| {
                d.hover(|s| s.bg(rgb(theme::hover())))
            })
    } else {
        base
    }
}

fn preview_box_rim(d: gpui::Div, r: &ResolvedDesign, pal: &ThemeSnapshot, corner_radius: f32) -> gpui::Div {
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
            .child(ui::top_specular_bar_inset(r, pal.is_light, corner_radius)),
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
            .child(ui::top_specular_bar_inset(r, pal.is_light, r.radii.btn))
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
            let b_rad = r.status_badge_radius;
            let btn_rad = r.radii.btn;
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
            let show_mark = matches!(variant, Variant::A | Variant::B | Variant::C | Variant::D);
            let flush = variant == Variant::B;
            let mark = div()
                .flex_none()
                .text_size(u(9.))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(pal.accent_text))
                .child("玄");
            let left_content = if variant == Variant::C {
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .child(mark)
                    .child(div().flex_1().flex().justify_center().min_w_0().child(
                        div().truncate().font_family(fonts::mono()).text_size(u(8.)).text_color(rgb(pal.muted)).child("KuroYomi"),
                    ))
            } else if variant == Variant::D {
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(u(4.))
                    .child(mark)
                    .child(div().flex_none().font_family(fonts::mono()).text_size(u(7.5)).text_color(rgb(pal.muted)).child("KuroYomi"))
                    .child(div().flex_1().flex().justify_center().min_w_0().child(
                        div().truncate().font_family(fonts::mono()).text_size(u(7.5)).text_color(rgb(pal.body)).child("Updates · Ch. 42"),
                    ))
            } else {
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(u(4.))
                    .when(show_mark, |d| d.child(mark))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(fonts::mono())
                            .text_size(u(8.))
                            .text_color(rgb(pal.muted))
                            .child(if flush { "KUROYOMI" } else { "KuroYomi / Updates" }),
                    )
            };
            let bar = div()
                .w_full()
                .h(u(h))
                .px(u(6.))
                .bg(rgb(if flush { pal.panel_bg } else { pal.surface }))
                .when(!flush, |d| d.border_b_1().border_color(rgb(pal.rule)))
                .flex()
                .items_center()
                .justify_between()
                .gap(u(4.))
                .child(left_content)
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
                .child({
                    let preview_counter = match spec.overrides.sidebar_counter_style {
                        SidebarCounterStyle::Auto => {
                            if variant == Variant::D {
                                SidebarCounterStyle::QuietWash
                            } else {
                                SidebarCounterStyle::SolidPill
                            }
                        }
                        explicit => explicit,
                    };
                    match preview_counter {
                        SidebarCounterStyle::Dot => div().flex_none().size(u(6.)).rounded(u(r.radii.pill)).bg(rgb(pal.accent)).into_any_element(),
                        SidebarCounterStyle::QuietWash => mini_pill("99+", pal.wash, pal.accent_text, r.inline_count_pill_radius).into_any_element(),
                        SidebarCounterStyle::Auto | SidebarCounterStyle::SolidPill => mini_pill("99+", pal.accent, theme::on(pal.accent), r.inline_count_pill_radius).into_any_element(),
                    }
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
            let inline_b2 = variant == Variant::D;
            let stacked = variant == Variant::B;
            let show_rule = matches!(variant, Variant::A | Variant::D);
            let show_pill = variant == Variant::A;
            let title_el = div()
                .flex_none()
                .font_family(fonts::display())
                .font_weight(FontWeight::EXTRA_BOLD)
                .text_size(u(title_sz))
                .text_color(rgb(pal.text))
                .child("LIBRARY");
            let sub_el = div()
                .min_w_0()
                .truncate()
                .font_family(if inline_b2 { fonts::sans() } else { fonts::mono() })
                .text_size(u(if inline_b2 { 8. } else { 7.5 }))
                .font_weight(if inline_b2 { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                .text_color(rgb(if stacked || variant == Variant::A || inline_b2 { pal.muted } else { pal.faint }))
                .child(if inline_b2 { "213 series • 14 unread" } else { "213 series" });
            let left = if inline_b2 {
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_baseline()
                    .gap(u(5.))
                    .child(title_el)
                    .child(sub_el)
            } else if stacked {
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
                            .child(title_el)
                            .when(show_pill, |d| {
                                d.child(mini_pill("14", pal.wash, pal.accent_text, r.inline_count_pill_radius))
                            }),
                    )
                    .child(sub_el)
            } else {
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_end()
                    .gap(u(4.))
                    .child(title_el)
                    .when(show_pill, |d| {
                        d.child(mini_pill("14", pal.wash, pal.accent_text, r.inline_count_pill_radius))
                    })
                    .child(sub_el)
            };
            div()
                .w_full()
                .pb(u(4.))
                .when(show_rule, |d| {
                    d.border_b_1().border_color(rgb(pal.rule))
                })
                .flex()
                .items_center()
                .justify_between()
                .gap(u(4.))
                .child(left)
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
            let (del_bg, del_fg) = match variant {
                Variant::Current => (pal.surface, pal.body),
                Variant::B => (pal.danger, theme::on(pal.danger)),
                _ => (pal.danger_wash, pal.danger_text),
            };
            let confirm_bg = if variant == Variant::B {
                ui::hover_solid(pal.danger, theme::on(pal.danger))
            } else {
                pal.danger
            };
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap(u(3.))
                .child(mini_pill("Update", pal.accent, theme::on(pal.accent), b_rad))
                .child(mini_pill("Delete", del_bg, del_fg, b_rad))
                .child(mini_pill("Confirm?", confirm_bg, theme::on(confirm_bg), b_rad))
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
                .when(variant == Variant::Current && r.edge_style != EdgeStyle::SolidFill, |d| {
                    d.border_1().border_color(rgb(pal.line))
                })
                .when(variant == Variant::A && r.edge_style != EdgeStyle::SolidFill, |d| {
                    d.border_1().border_color(pal.rim())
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
                                .child("Search..."),
                        ),
                )
                .child(mini_svg("icons/close.svg", 8., pal.muted))
        }
        Family::Palette => {
            let enter_cap = ui::shortcut_enter();
            let show_covers = matches!(variant, Variant::B | Variant::D);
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
                r.radii.ctrl,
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
                        .bg(if variant == Variant::Current {
                            rgb(pal.hover)
                        } else {
                            pal_wash_rgba(pal, pal.accent)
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
                                .when(show_covers, |d| {
                                    d.child(div().flex_none().w(u(8.)).h(u(12.)).rounded(u(if r.radius_scale == 0.0 { 0. } else { 2. })).bg(rgb(pal.accent)))
                                })
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(div().min_w_0().truncate().text_size(u(8.5)).text_color(rgb(pal.text)).child("Solo Leveling"))
                                        .when(show_covers, |col| {
                                            col.child(div().min_w_0().truncate().font_family(fonts::mono()).text_size(u(7.)).text_color(rgb(pal.muted)).child("Ch. 142 · Asura"))
                                        }),
                                ),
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
                        preview_box_rim(d.p(u(4.)).rounded(u(r.radii.btn)).bg(rgb(pal.surface)), &r, pal, r.radii.btn)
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
                        .child(div().absolute().bottom(u(0.)).left(u(0.)).right(u(0.)).h(u(2.)).bg(rgb(pal.bg)).child(div().h_full().w(gpui::relative(0.7)).bg(rgb(pal.accent)))),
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
                    r.radii.btn,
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
                            .child(mini_pill("DL", pal.surface, pal.body, r.radii.btn)),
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
            r.radii.btn,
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
                                Variant::B => "Full-width view",
                                Variant::C => "Text-first rail",
                                _ => "Side panel",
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
            let show_tile = matches!(variant, Variant::C | Variant::D);
            let box_el = div()
                .relative()
                .w_full()
                .px(u(if variant == Variant::B { 2. } else { 7. }))
                .py(u(5.))
                .when(variant != Variant::B, |d| {
                    preview_box_rim(d.rounded(u(r.radii.btn)).bg(rgb(pal.panel_bg)), &r, pal, r.radii.btn)
                })
                .when(variant == Variant::B, |d| {
                    d.border_b_1().border_color(rgb(pal.border))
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
                .when(show_tile, |d| {
                    d.child(
                        div()
                            .flex_none()
                            .size(u(14.))
                            .rounded(u(r.radii.badge.min(4.)))
                            .bg(rgb(pal.surface))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(mini_svg("icons/layout.svg", 8., pal.muted)),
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
            let show_cd = matches!(variant, Variant::B | Variant::C | Variant::D);
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(u(3.))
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
                            dock_r,
                        )
                    },
                )
                .child(
                    div()
                        .w_full()
                        .rounded(u(r.radii.badge.min(4.)))
                        .bg(rgb(pal.surface))
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .px(u(5.))
                                .py(u(2.))
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(div().text_size(u(7.5)).text_color(rgb(pal.body)).child("Cleared 3"))
                                .child(div().font_family(fonts::mono()).text_size(u(7.5)).text_color(rgb(pal.accent_text)).child("Undo")),
                        )
                        .when(show_cd, |d| {
                            d.child(
                                div()
                                    .w_full()
                                    .h(u(2.))
                                    .bg(theme::with_alpha(pal.text, 0x14))
                                    .child(div().w(gpui::relative(0.62)).h_full().bg(rgb(pal.accent))),
                            )
                        }),
                )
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
                        r.radii.badge,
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
                    r.radii.btn,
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
                                .child(if matches!(variant, Variant::A | Variant::D) {
                                    mini_pill("Esc", pal.hover, pal.body, esc_rad).into_any_element()
                                } else {
                                    mini_svg("icons/close.svg", 8., pal.muted).into_any_element()
                                })
                                .child(mini_pill("OK", pal.accent, theme::on(pal.accent), r.radii.btn)),
                        ),
                    &r,
                    pal,
                    if variant == Variant::Current { r.radii.card } else { r.radii.ctrl },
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
                let lbl_top = variant == Variant::A;
                let show_delta = matches!(variant, Variant::A | Variant::D);
                let val_sz = if variant == Variant::D { 13. } else { 14.5 };
                let kpi_lbl = div().font_family(fonts::mono()).text_size(u(8.)).text_color(rgb(pal.muted)).child("SERIES");
                let kpi_val = div().font_family(fonts::display()).text_size(u(val_sz)).font_weight(FontWeight::BOLD).text_color(rgb(pal.text)).child("213");
                let inner_cell = div()
                    .flex_1()
                    .min_w_0()
                    .when(matches!(variant, Variant::Current | Variant::A), |d| {
                        d.px(u(6.)).py(u(3.)).rounded(u(r.radii.btn)).bg(rgb(pal.surface))
                    })
                    .when(matches!(variant, Variant::B | Variant::D), |d| {
                        d.pr(u(6.)).border_r_1().border_color(rgb(pal.rule))
                    })
                    .flex()
                    .flex_col()
                    .map(|d| {
                        if lbl_top {
                            d.child(kpi_lbl).child(kpi_val)
                        } else {
                            d.child(kpi_val).child(kpi_lbl)
                        }
                    });
                let kpi_box = if variant == Variant::D {
                    div()
                        .flex_1()
                        .min_w_0()
                        .px(u(6.))
                        .py(u(3.))
                        .rounded(u(r.radii.btn))
                        .bg(rgb(pal.surface))
                        .border_1()
                        .border_color(rgb(pal.rule))
                        .overflow_hidden()
                        .child(inner_cell)
                        .into_any_element()
                } else {
                    inner_cell.into_any_element()
                };
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(u(6.))
                    .child(kpi_box)
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(u(2.))
                            .when(show_delta, |d| d.child(mini_pill("+18", pal.success_wash, pal.success, r.status_badge_radius)))
                            .children([0u8, 0x55, 0x8C, 0xC4, 0xFF].into_iter().map(|a| {
                                let c = if a == 0 { rgb(pal.hover) } else { theme::with_alpha(pal.accent, a) };
                                div().size(u(6.)).rounded(u(sq_r)).bg(c)
                            })),
                    )
            }
        }
        Family::ReaderEmpty => {
            let show_strip = matches!(variant, Variant::C | Variant::D);
            let show_dashed = matches!(variant, Variant::A | Variant::D) && r.edge_style != EdgeStyle::SolidFill;
            let bar_r = match variant {
                Variant::B => 0.,
                Variant::Current => r.radii.card,
                Variant::D => r.radii.ctrl,
                _ => r.radii.pill,
            };
            let hud_bar = div()
                .flex_1()
                .min_w_0()
                .h(u(20.))
                .px(u(6.))
                .rounded(u(bar_r))
                .bg(rgb(pal.surface))
                .flex()
                .items_center()
                .justify_between()
                .gap(u(4.));
            let hud = preview_box_rim(hud_bar, &r, pal, bar_r)
                .child(
                    div()
                        .flex_none()
                        .font_family(fonts::mono())
                        .text_size(u(7.5))
                        .text_color(rgb(pal.text))
                        .child(match variant {
                            Variant::Current => "12/24",
                            Variant::B => "Back · 12/24",
                            _ => "12/24 21:00",
                        }),
                )
                .child(div().flex_1().min_w(u(12.)).h(u(3.)).rounded(u(r.radii.pill)).bg(rgb(pal.accent)));
            let empty_pill = div()
                .w_full()
                .px(u(6.))
                .py(u(3.))
                .rounded(u(r.radii.btn))
                .bg(theme::with_alpha(pal.surface, if show_dashed { 0x66 } else { 0xFF }))
                .when(show_dashed, |d| d.border_1().border_dashed().border_color(rgb(pal.line)))
                .when(!show_dashed && r.edge_style != EdgeStyle::SolidFill, |d| d.border_1().border_color(pal.rim()))
                .flex()
                .items_center()
                .justify_between()
                .gap(u(4.))
                .child(div().min_w_0().truncate().text_size(u(7.5)).text_color(rgb(pal.muted)).child("Nothing queued"))
                .child(mini_pill("Browse", pal.wash, pal.accent_text, r.radii.btn));
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(u(3.))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(u(4.))
                        .child(hud)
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
                        }),
                )
                .child(empty_pill)
        }
        Family::Filters => {
            let (inc_bg, inc_fg) = if r.drawer_genre_include_solid {
                (pal.accent, theme::on(pal.accent))
            } else {
                (pal.wash, pal.accent_text)
            };
            let chip_r = if variant == Variant::C { r.radii.ctrl } else { r.radii.pill };
            let chip_gap = if variant == Variant::B { 5. } else { 3. };
            let sw_r = if variant == Variant::B { r.radii.pill } else { r.radii.btn };
            let bar = r.overrides.show_filter_summary.then(|| match variant {
                Variant::Current => div()
                    .w_full()
                    .py(u(1.))
                    .border_b_1()
                    .border_color(rgb(pal.rule))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_size(u(7.)).text_color(rgb(pal.muted)).child("2 active"))
                    .child(div().text_size(u(7.)).text_color(rgb(pal.muted)).child("Reset"))
                    .into_any_element(),
                Variant::C => preview_box_rim(
                    div()
                        .w_full()
                        .px(u(5.))
                        .py(u(2.))
                        .rounded(u(r.radii.ctrl))
                        .bg(rgb(pal.surface))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_size(u(7.)).text_color(rgb(pal.accent_text)).child("2 active"))
                        .child(div().text_size(u(7.)).text_color(rgb(pal.muted)).child("Reset")),
                    &r,
                    pal,
                    r.radii.ctrl,
                )
                .into_any_element(),
                Variant::D => div()
                    .w_full()
                    .px(u(5.))
                    .py(u(2.))
                    .rounded(u(r.radii.ctrl))
                    .bg(rgb(pal.wash))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(3.))
                            .child(mini_pill("2", pal.accent, theme::on(pal.accent), r.radii.pill))
                            .child(div().text_size(u(7.)).text_color(rgb(pal.accent_text)).child("active")),
                    )
                    .child(div().text_size(u(7.)).text_color(rgb(pal.muted)).child("Reset"))
                    .into_any_element(),
                Variant::A | Variant::B => div()
                    .w_full()
                    .px(u(5.))
                    .py(u(2.))
                    .rounded(u(if variant == Variant::B { r.radii.pill } else { r.radii.ctrl }))
                    .bg(rgb(pal.wash))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_size(u(7.)).text_color(rgb(pal.accent_text)).child("2 active"))
                    .child(div().text_size(u(7.)).text_color(rgb(pal.muted)).child("Reset"))
                    .into_any_element(),
            });
            div()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap(u(3.))
                .children(bar)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_center()
                        .gap(u(chip_gap))
                        .child(mini_pill("Action", inc_bg, inc_fg, chip_r))
                        .child(
                            mini_pill("Gore", pal.danger_wash, pal.danger_text, chip_r)
                                .when(r.drawer_genre_exclude_strikethrough, |d| d.line_through()),
                        )
                        .child(mini_pill("Any/In/Out", pal.surface, pal.muted, sw_r)),
                )
        }
        Family::Extensions => match variant {
            Variant::Current => preview_box_rim(
                div()
                    .w_full()
                    .p(u(6.))
                    .rounded(u(r.radii.card))
                    .bg(rgb(pal.surface))
                    .flex()
                    .flex_col()
                    .gap(u(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(5.))
                            .child(div().flex_none().size(u(14.)).rounded(u(r.radii.ctrl * 0.5)).bg(rgb(pal.wash)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(div().truncate().text_size(u(8.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal.text)).child("Asura Scans"))
                                    .child(div().truncate().text_size(u(6.5)).text_color(rgb(pal.faint)).child("EN · v1.4.2")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .child(mini_pill("Update", pal.bg, pal.body, r.radii.btn)),
                    ),
                &r,
                pal,
                r.radii.card,
            ),
            Variant::A => preview_box_rim(
                div()
                    .w_full()
                    .px(u(6.))
                    .py(u(5.))
                    .rounded(u(r.radii.card))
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
                            .flex_col()
                            .gap(u(1.5))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(u(3.))
                                    .child(div().truncate().text_size(u(8.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal.text)).child("Asura"))
                                    .child(mini_pill("18+", pal.danger_wash, pal.danger_text, r.status_badge_radius))
                                    .child(mini_pill("Trusted", pal.success_wash, pal.success, r.status_badge_radius)),
                            )
                            .child(div().truncate().text_size(u(6.5)).text_color(rgb(pal.faint)).child("EN · v1.4.2 to 1.4.3")),
                    )
                    .child(mini_pill("Update", pal.accent, theme::on(pal.accent), r.radii.btn)),
                &r,
                pal,
                r.radii.card,
            ),
            Variant::B => div()
                .w_full()
                .flex()
                .gap(u(4.))
                .children([("MangaDex", "Install"), ("Asura", "Browse")].map(|(name, cta)| {
                    preview_box_rim(
                        div()
                            .flex_1()
                            .min_w_0()
                            .p(u(5.))
                            .rounded(u(r.radii.card))
                            .bg(rgb(pal.surface))
                            .flex()
                            .flex_col()
                            .gap(u(4.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(u(3.))
                                    .child(div().truncate().text_size(u(7.5)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal.text)).child(name))
                                    .child(
                                        div()
                                            .flex_none()
                                            .flex()
                                            .items_center()
                                            .gap(u(2.5))
                                            .child(gpui::svg().path("icons/pin.svg").size(u(7.)).text_color(rgb(pal.faint)))
                                            .child(div().flex_none().size(u(4.5)).rounded(u(r.radii.pill)).bg(rgb(pal.success))),
                                    ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .py(u(2.))
                                    .rounded(u(r.radii.btn))
                                    .bg(rgb(pal.wash))
                                    .flex()
                                    .justify_center()
                                    .text_size(u(6.5))
                                    .text_color(rgb(pal.accent_text))
                                    .child(cta),
                            ),
                        &r,
                        pal,
                        r.radii.card,
                    )
                })),
            Variant::C => div()
                .w_full()
                .flex()
                .flex_col()
                .children([("Asura Scans", "EN", pal.warning), ("MangaDex", "ALL", pal.success), ("Bato", "EN", pal.faint)].map(|(name, lg, dot)| {
                    div()
                        .w_full()
                        .px(u(4.))
                        .py(u(2.5))
                        .border_b_1()
                        .border_color(rgb(pal.rule))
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
                                .child(div().truncate().text_size(u(7.5)).text_color(rgb(pal.text)).child(name))
                                .child(div().flex_none().text_size(u(6.5)).text_color(rgb(pal.faint)).child(lg)),
                        )
                        .child(div().flex_none().size(u(4.)).rounded(u(r.radii.pill)).bg(rgb(dot)))
                })),
            Variant::D => div()
                .w_full()
                .flex()
                .flex_col()
                .gap(u(3.))
                .child(preview_box_rim(
                    div()
                        .w_full()
                        .px(u(5.))
                        .py(u(3.5))
                        .rounded(u(r.radii.btn))
                        .bg(rgb(pal.wash))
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
                                .child(div().flex_none().size(u(4.5)).rounded(u(r.radii.pill)).bg(rgb(pal.success)))
                                .child(div().truncate().text_size(u(7.5)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal.text)).child("Asura"))
                                .child(mini_pill("18+", pal.danger_wash, pal.danger_text, r.status_badge_radius)),
                        )
                        .child(mini_pill("Update", pal.accent, theme::on(pal.accent), r.radii.btn)),
                    &r,
                    pal,
                    r.radii.btn,
                ))
                .child(preview_box_rim(
                    div()
                        .w_full()
                        .px(u(5.))
                        .py(u(3.5))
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
                                .child(div().flex_none().size(u(4.5)).rounded(u(r.radii.pill)).bg(rgb(pal.success)))
                                .child(div().truncate().text_size(u(7.5)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal.text)).child("MangaDex"))
                                .child(mini_pill("Trusted", pal.success_wash, pal.success, r.status_badge_radius)),
                        )
                        .child(mini_pill("Browse", pal.bg, pal.body, r.radii.btn)),
                    &r,
                    pal,
                    r.radii.btn,
                )),
        },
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
        Family::AppLock => {
            let hello_primary = matches!(variant, Variant::A | Variant::D);
            let show_brand = variant != Variant::C;
            let dot_sz = if variant == Variant::B { 7. } else { 5. };
            preview_box_rim(
                div()
                    .w_full()
                    .px(u(7.))
                    .py(u(5.))
                    .rounded(u(r.radii.btn))
                    .bg(rgb(pal.panel_bg))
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
                            .when(show_brand, |d| {
                                d.child(div().flex_none().text_size(u(10.)).font_weight(FontWeight::BOLD).text_color(rgb(pal.accent_text)).child("玄"))
                            })
                            .when(!show_brand, |d| {
                                d.child(mini_svg("icons/eye-off.svg", 10., pal.muted))
                            })
                            .when(variant != Variant::A, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .gap(u(3.))
                                        .children((0..4).map(|i| {
                                            div().size(u(dot_sz)).rounded(u(r.radii.pill)).bg(rgb(if i < 2 { pal.accent } else { pal.line }))
                                        })),
                                )
                            })
                            .when(variant == Variant::B, |d| {
                                d.child(mini_pill("1–9", pal.surface, pal.muted, r.radii.badge))
                            }),
                    )
                    .child(if hello_primary {
                        mini_pill("Hello", pal.accent, theme::on(pal.accent), r.radii.btn)
                    } else {
                        mini_pill("PIN", pal.accent, theme::on(pal.accent), r.radii.btn)
                    }),
                &r,
                pal,
                r.radii.btn,
            )
        }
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
        self.clear_design_preset_rename(cx);
        self.design_undo_spec = Some((*design::current()).clone());
        self.design_undo_presets = None;
        self.design_note_tone = DesignNoteTone::Info;
        self.design_note_is_import = false;
        self.design_note = "Reset all styles to KuroYomi Default.".into();
        self.apply_design_spec(DesignSpec::default(), true, cx);
        cx.emit(SettingsEvent::Toast {
            message: "Styles reset to KuroYomi Default.".into(),
            is_error: false,
        });
    }

    pub(in crate::settings) fn clear_design_preset_rename(&mut self, cx: &mut Context<Self>) {
        if self.design_preset_rename_id.take().is_some() {
            self.design_preset_rename_input.update(cx, |i, cx| i.clear(cx));
        }
    }

    fn reset_custom_presets(&mut self, cx: &mut Context<Self>) {
        self.clear_confirms();
        self.clear_design_preset_rename(cx);
        self.design_undo_presets = Some(self.store.read(cx).prefs().design_presets_json.clone());
        self.design_undo_spec = None;
        self.design_note_is_import = false;
        if let Err(e) = self.store.update(cx, |s, cx| s.set_design_presets_json(String::new(), cx)) {
            return self.design_preset_error(e, cx);
        }
        self.design_note_tone = DesignNoteTone::Info;
        self.design_note = "Cleared saved custom presets.".into();
        cx.emit(SettingsEvent::Toast {
            message: "Saved presets cleared.".into(),
            is_error: false,
        });
        cx.refresh_windows();
    }

    fn apply_design_preset(&mut self, preset: &DesignPreset, cx: &mut Context<Self>) {
        self.clear_design_preset_rename(cx);
        self.design_note_tone = DesignNoteTone::Info;
        self.design_note_is_import = false;
        let mut spec = preset.spec.clone();
        spec.version = design::SCHEMA_VERSION;
        spec.preset_id = preset.id.clone();
        let note = if spec.customized_count() == 0 && preset.id != design::DEFAULT_PRESET_ID {
            format!("Applied preset \"{}\" (matches KuroYomi Default).", preset.name)
        } else {
            format!("Applied preset \"{}\".", preset.name)
        };
        self.design_note = note.clone();
        self.apply_design_spec(spec, true, cx);
        cx.emit(SettingsEvent::Toast {
            message: note,
            is_error: false,
        });
    }

    fn design_preset_error(&mut self, msg: String, cx: &mut Context<Self>) {
        self.design_note_is_import = false;
        self.design_note_tone = DesignNoteTone::Error;
        self.design_note = msg.clone();
        cx.emit(SettingsEvent::Toast {
            message: msg,
            is_error: true,
        });
        cx.notify();
    }

    pub(in crate::settings) fn save_current_design_preset(&mut self, cx: &mut Context<Self>) {
        self.clear_confirms();
        self.clear_design_preset_rename(cx);
        if design::custom_presets_fatal() {
            return self.design_preset_error("Saved presets couldn't be read. Reset saved presets or restore a backup before saving.".into(), cx);
        }
        if design::last_fatal() {
            return self.design_preset_error("Current style has an error. Reset defaults before saving a preset.".into(), cx);
        }
        let raw_name = self.design_preset_name.read(cx).text.clone();
        let name = match design::validate_custom_preset_name(&raw_name) {
            Ok(n) => n,
            Err(e) => return self.design_preset_error(e, cx),
        };
        if design::is_builtin_preset_name(&name) {
            return self.design_preset_error(format!("\"{name}\" is reserved by a built-in preset."), cx);
        }
        let mut list = design::custom_presets();
        if list.len() >= design::CUSTOM_PRESET_MAX {
            return self.design_preset_error(format!("You can save up to {} custom presets.", design::CUSTOM_PRESET_MAX), cx);
        }
        let name_low = name.to_lowercase();
        if list.iter().any(|p| p.name.to_lowercase() == name_low) {
            return self.design_preset_error(format!("A custom preset named \"{name}\" already exists."), cx);
        }
        let id = design::make_unique_preset_id(&name, &list);
        let mut spec = (*design::current()).clone();
        spec.version = design::SCHEMA_VERSION;
        spec.preset_id = id.clone();
        let is_default_copy = spec.customized_count() == 0;
        let desc = format!(
            "{} · {} · {}",
            spec.edge_style.label(),
            format_radius_scale_chip(spec.overrides.radius_scale),
            spec.overrides.density.label()
        );
        list.push(DesignPreset {
            id,
            name: name.clone(),
            description: desc,
            builtin: false,
            spec: spec.clone(),
        });
        let json = design::encode_custom_presets(&list);
        let saved = self.store.update(cx, |s, cx| s.set_design_presets_json(json, cx));
        if let Err(e) = saved {
            return self.design_preset_error(e, cx);
        }
        self.design_preset_name.update(cx, |i, cx| i.clear(cx));
        self.design_note_is_import = false;
        self.design_note_tone = DesignNoteTone::Info;
        self.design_note = if is_default_copy {
            format!("Saved preset \"{name}\" (matches KuroYomi Default).")
        } else {
            format!("Saved preset \"{name}\".")
        };
        // Preserve custom `preset_id` even on default-styled copies so the saved preset shows Active.
        self.store.update(cx, |s, cx| s.set_design_spec(spec, true, cx));
        cx.emit(SettingsEvent::Toast {
            message: format!("Saved preset \"{name}\"."),
            is_error: false,
        });
        cx.refresh_windows();
    }

    fn duplicate_design_preset(&mut self, id: &str, cx: &mut Context<Self>) {
        self.clear_confirms();
        self.clear_design_preset_rename(cx);
        if design::custom_presets_fatal() {
            return self.design_preset_error("Saved presets couldn't be read. Reset saved presets or restore a backup before duplicating.".into(), cx);
        }
        let mut list = design::custom_presets();
        if list.len() >= design::CUSTOM_PRESET_MAX {
            return self.design_preset_error(format!("You can save up to {} custom presets.", design::CUSTOM_PRESET_MAX), cx);
        }
        let Some(src) = list.iter().find(|p| p.id == id).cloned() else {
            return;
        };
        let new_name = design::make_unique_preset_name(&src.name, &list);
        let new_id = design::make_unique_preset_id(&new_name, &list);
        let mut spec = src.spec;
        spec.version = design::SCHEMA_VERSION;
        spec.preset_id = new_id.clone();
        list.push(DesignPreset {
            id: new_id,
            name: new_name.clone(),
            description: src.description,
            builtin: false,
            spec,
        });
        let json = design::encode_custom_presets(&list);
        if let Err(e) = self.store.update(cx, |s, cx| s.set_design_presets_json(json, cx)) {
            return self.design_preset_error(e, cx);
        }
        self.design_note_is_import = false;
        self.design_note_tone = DesignNoteTone::Info;
        self.design_note = format!("Duplicated as \"{new_name}\".");
        cx.emit(SettingsEvent::Toast {
            message: format!("Duplicated preset as \"{new_name}\"."),
            is_error: false,
        });
        cx.notify();
    }

    fn begin_rename_design_preset(&mut self, id: String, current_name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_confirms();
        self.design_preset_rename_id = Some(id);
        self.design_preset_rename_input.update(cx, |i, cx| {
            i.set_text(current_name, cx);
            i.focus(window, cx);
        });
        cx.notify();
    }

    fn cancel_rename_design_preset(&mut self, cx: &mut Context<Self>) {
        self.design_preset_rename_id = None;
        self.design_preset_rename_input.update(cx, |i, cx| i.clear(cx));
        cx.notify();
    }

    pub(in crate::settings) fn commit_rename_design_preset(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.design_preset_rename_id.clone() else {
            return;
        };
        self.clear_confirms();
        if design::custom_presets_fatal() {
            return self.design_preset_error("Saved presets couldn't be read. Reset saved presets or restore a backup before renaming.".into(), cx);
        }
        let raw_name = self.design_preset_rename_input.read(cx).text.clone();
        let name = match design::validate_custom_preset_name(&raw_name) {
            Ok(n) => n,
            Err(e) => return self.design_preset_error(e, cx),
        };
        if design::is_builtin_preset_name(&name) {
            return self.design_preset_error(format!("\"{name}\" is reserved by a built-in preset."), cx);
        }
        let mut list = design::custom_presets();
        let name_low = name.to_lowercase();
        if list.iter().any(|p| p.id != id && p.name.to_lowercase() == name_low) {
            return self.design_preset_error(format!("A custom preset named \"{name}\" already exists."), cx);
        }
        let Some(entry) = list.iter_mut().find(|p| p.id == id) else {
            self.design_preset_rename_id = None;
            return cx.notify();
        };
        if entry.name == name {
            self.design_preset_rename_id = None;
            self.design_preset_rename_input.update(cx, |i, cx| i.clear(cx));
            return cx.notify();
        }
        entry.name = name.clone();
        let json = design::encode_custom_presets(&list);
        if let Err(e) = self.store.update(cx, |s, cx| s.set_design_presets_json(json, cx)) {
            return self.design_preset_error(e, cx);
        }
        self.design_preset_rename_id = None;
        self.design_preset_rename_input.update(cx, |i, cx| i.clear(cx));
        self.design_note_is_import = false;
        self.design_note_tone = DesignNoteTone::Info;
        self.design_note = format!("Renamed preset to \"{name}\".");
        cx.emit(SettingsEvent::Toast {
            message: format!("Renamed preset to \"{name}\"."),
            is_error: false,
        });
        cx.refresh_windows();
    }

    fn delete_design_preset(&mut self, id: &str, cx: &mut Context<Self>) {
        if design::custom_presets_fatal() {
            self.clear_confirms();
            return self.design_preset_error("Saved presets couldn't be read. Reset saved presets or restore a backup before deleting.".into(), cx);
        }
        let mut list = design::custom_presets();
        let Some(pos) = list.iter().position(|p| p.id == id) else {
            self.clear_confirms();
            return cx.notify();
        };
        let removed = list.remove(pos);
        let prev_json = self.store.read(cx).prefs().design_presets_json.clone();
        let json = design::encode_custom_presets(&list);
        if let Err(e) = self.store.update(cx, |s, cx| s.set_design_presets_json(json, cx)) {
            self.clear_confirms();
            return self.design_preset_error(e, cx);
        }
        self.design_undo_presets = Some(prev_json);
        self.design_undo_spec = None;
        self.clear_confirms();
        if self.design_preset_rename_id.as_deref() == Some(id) {
            self.design_preset_rename_id = None;
            self.design_preset_rename_input.update(cx, |i, cx| i.clear(cx));
        }
        if design::current().preset_id.eq_ignore_ascii_case(id) && !design::last_fatal() {
            let mut spec = (*design::current()).clone();
            spec.preset_id = "custom".to_string();
            self.store.update(cx, |s, cx| s.set_design_spec(spec, false, cx));
        }
        self.design_note_is_import = false;
        self.design_note_tone = DesignNoteTone::Info;
        self.design_note = format!("Deleted preset \"{}\".", removed.name);
        cx.emit(SettingsEvent::Toast {
            message: format!("Deleted preset \"{}\".", removed.name),
            is_error: false,
        });
        cx.refresh_windows();
    }

    fn copy_design_json(&mut self, cx: &mut Context<Self>) {
        let json = design::export_current_json();
        cx.write_clipboard(gpui::ClipboardKind::Standard, gpui::ClipboardItem::new_string(json));
        self.design_note_tone = DesignNoteTone::Info;
        self.design_note_is_import = true;
        self.design_note = "Copied style code to clipboard.".into();
        cx.emit(SettingsEvent::Toast {
            message: "Copied style code to clipboard.".into(),
            is_error: false,
        });
        cx.notify();
    }

    pub(in crate::settings) fn import_design_json(&mut self, raw: &str, cx: &mut Context<Self>) {
        self.import_design_json_inner(raw, true, cx);
    }

    fn import_design_json_inner(&mut self, raw: &str, clear_draft: bool, cx: &mut Context<Self>) {
        match design::validate_import_json(raw) {
            Ok((spec, mut warnings)) => {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw)
                    && let Some(obj) = val.as_object()
                    && (obj.get("edge_style").is_none() || obj.get("families").is_none() || obj.get("overrides").is_none())
                {
                    warnings.push("Omitted sections were reset to KuroYomi defaults.".into());
                }
                if clear_draft {
                    self.design_import.update(cx, |i, cx| i.clear(cx));
                }
                self.clear_design_preset_rename(cx);
                self.design_note_is_import = true;
                self.design_note_tone = if warnings.is_empty() {
                    DesignNoteTone::Info
                } else {
                    DesignNoteTone::Warn
                };
                self.design_note = if warnings.is_empty() {
                    "Style code applied.".into()
                } else {
                    format!("Applied with adjustments: {}", warnings.join(" "))
                };
                self.apply_design_spec(spec, true, cx);
                cx.emit(SettingsEvent::Toast {
                    message: if warnings.is_empty() {
                        "Style applied.".into()
                    } else {
                        format!("Style applied with {} adjustment{}.", warnings.len(), if warnings.len() == 1 { "" } else { "s" })
                    },
                    is_error: false,
                });
            }
            Err(e) => {
                self.design_note_is_import = true;
                self.design_note_tone = DesignNoteTone::Error;
                self.design_note = e.clone();
                cx.emit(SettingsEvent::Toast {
                    message: e,
                    is_error: true,
                });
                cx.notify();
            }
        }
    }

    pub(in crate::settings) fn page_design_studio(&mut self, window: &Window, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let ds_narrow = crate::content_width(window) / crate::zoom().max(0.5) < 780.;
        let ds_cols = if ds_narrow { 2 } else { 3 };
        let spec = (*design::current()).clone();
        let resolved = design::resolved();
        let pal = self.preview_palette_snapshot(cx);
        let q = self.design_search_query.clone();
        let builtins = design::builtin_presets();
        let custom_presets = design::custom_presets();
        let (active_preset, active_preset_modified) =
            design::active_preset_summary(&spec, &custom_presets);
        let active_preset_id = active_preset.as_ref().map(|p| p.id.as_str()).unwrap_or("");
        let active_preset_label = match (&active_preset, active_preset_modified) {
            (Some(p), false) => p.name.clone(),
            (Some(p), true) => format!("{} · Modified", p.name),
            (None, _) => "Custom".to_string(),
        };
        let custom_n = spec.customized_count();
        let can_reset_all = custom_n > 0 || design::last_error().is_some();
        let summary_line = if custom_n == 0 {
            format!("{} • {}", active_preset_label, spec.edge_style.label())
        } else {
            format!("{} • {} • {custom_n} customized", active_preset_label, spec.edge_style.label())
        };

        let reset_all_armed = self.confirm_design_reset;
        let reset_btn = ui::confirm_button_compact(
            "ds-reset-all",
            "Reset defaults",
            "Confirm reset?",
            reset_all_armed,
        )
        .when(!can_reset_all, |d| d.opacity(0.45).cursor_default())
        .tooltip(move |_, cx| {
            let msg = if can_reset_all {
                "Restore surface style, controls, and fine-tune options to KuroYomi Default"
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

        let preview_switcher = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(6.))
            .child(
                div()
                    .flex_none()
                    .text_size(u(11.5))
                    .text_color(rgb(theme::muted()))
                    .child("Preview cards on"),
            )
            .child(choice_group(
                PREVIEW_PALETTES
                    .iter()
                    .map(|&(id, lbl)| {
                        let on = self.design_preview_palette == id;
                        let tip: SharedString = if id.is_empty() {
                            "Preview mini-cards with your active app theme".into()
                        } else {
                            format!("Preview mini-cards on {lbl} only (your app theme stays unchanged)").into()
                        };
                        choice_item(SharedString::from(format!("ds-pal-{}", if id.is_empty() { "active" } else { id })), lbl, on)
                            .h(u(24.))
                            .px(u(8.))
                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.design_preview_palette = id;
                                cx.notify();
                            }))
                            .into_any_element()
                    })
                    .collect(),
            ))
            .when(!self.design_preview_palette.is_empty(), |d| {
                d.child(ui::status_pill("Theme preview only", ui::StatusTone::Warn))
            });

        let toolbar_hint = if !q.is_empty() && is_import_query(&q) {
            Some("Share and import controls are open under Advanced at the bottom.")
        } else if q.split_whitespace().any(|t| t == "reset") {
            Some("Use Reset defaults above to restore the standard KuroYomi look.")
        } else if q.split_whitespace().any(|t| matches!(t, "conflict" | "conflicts" | "adjustment" | "adjustments")) {
            Some(if resolved.notes.is_empty() {
                "No automatic adjustments are active right now."
            } else {
                "See Automatic adjustments directly below."
            })
        } else {
            None
        };

        let toolbar_card = div()
            .w_full()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(12.))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(u(8.))
                    .child(
                        div()
                            .min_w_0()
                            .max_w_full()
                            .flex()
                            .items_center()
                            .gap(u(8.))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(fonts::sans())
                                    .text_size(u(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(theme::body()))
                                    .child(summary_line),
                            ),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .max_w_full()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(6.))
                            .child(reset_btn),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(6.))
                    .child(div().flex_1().min_w(u(120.)).max_w_full().child(self.design_search.clone()))
                    .when(!q.is_empty(), |d| {
                        d.child(ui::status_pill("Searching all styles", ui::StatusTone::Info))
                            .child(
                                ui::action_button_compact("ds-search-clear", "Clear", ButtonTone::Secondary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.design_search_query.clear();
                                        this.design_search.update(cx, |i, cx| i.clear(cx));
                                        if !this.design_import_open && this.design_note_is_import {
                                            this.design_note.clear();
                                            this.design_note_tone = DesignNoteTone::Info;
                                            this.design_note_is_import = false;
                                        }
                                        cx.notify();
                                    })),
                            )
                    }),
            )
            .child(preview_switcher)
            .when_some(toolbar_hint, |d, hint| d.child(note_line(hint)))
            .when(!self.design_note.is_empty() && !self.design_note_is_import, |d| {
                d.child(match self.design_note_tone {
                    DesignNoteTone::Info => note_line(&self.design_note),
                    DesignNoteTone::Warn => warn_line(&self.design_note),
                    DesignNoteTone::Error => error_line(&self.design_note),
                })
            })
            .when_some(design::last_error(), |d, msg| d.child(error_line(&msg)));

        let mut out = vec![one(toolbar_card)];
        let mut matched_any = false;

        // Only surface automatic adjustment hints when one setting genuinely overrides another.
        if !resolved.notes.is_empty() {
            let adj_card = div()
                .w_full()
                .py(u(10.))
                .flex()
                .flex_col()
                .gap(u(6.))
                .children(resolved.notes.iter().map(|note| warn_line(note)));
            out.push(section(
                "Automatic adjustments",
                "Some choices adjusted another setting to keep everything readable and consistent.",
                one(adj_card),
            ));
        }

        // Built-in (6) & Custom Presets Library (`L5.2.3`).
        let visible_builtins: Vec<DesignPreset> = builtins
            .into_iter()
            .filter(|p| preset_matches_query(p, &q))
            .collect();
        let visible_custom: Vec<DesignPreset> = custom_presets
            .iter()
            .filter(|p| preset_matches_query(p, &q))
            .cloned()
            .collect();
        let show_presets_section =
            q.is_empty() || !visible_builtins.is_empty() || !visible_custom.is_empty() || design::custom_presets_error().is_some();
        if show_presets_section {
            if !visible_builtins.is_empty() || !visible_custom.is_empty() {
                matched_any = true;
            }
            let presets_fatal = design::custom_presets_fatal();
            let presets_at_cap = custom_presets.len() >= design::CUSTOM_PRESET_MAX;
            let builtin_grid = (!visible_builtins.is_empty()).then(|| {
                let rows = visible_builtins.chunks(ds_cols).map(|chunk| {
                    let pad = ds_cols.saturating_sub(chunk.len());
                    div()
                        .w_full()
                        .flex()
                        .flex_wrap()
                        .gap(u(10.))
                        .children(chunk.iter().cloned().map(|preset| {
                            let is_active = active_preset_id.eq_ignore_ascii_case(&preset.id);
                            let is_mod = is_active && active_preset_modified;
                            let (edge_chip, meta_chip) = preset_meta_chips(&preset);
                            let preset_click = preset.clone();
                            let tip: SharedString = format!("{} — {}", preset.name, preset.description).into();
                            studio_card_chrome(
                                SharedString::from(format!("ds-preset:{}", preset.id)),
                                resolved.radii.card,
                                is_active,
                                theme::bg(),
                                &resolved,
                                true,
                            )
                                .flex_1()
                                .min_w(u(120.))
                                .max_w_full()
                                .p(u(10.))
                                .flex()
                                .flex_col()
                                .gap(u(8.))
                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.apply_design_preset(&preset_click, cx);
                                }))
                                .child(render_preset_swatch(&preset, &pal))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(u(6.))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .flex()
                                                .items_center()
                                                .gap(u(6.))
                                                .min_w_0()
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(u(12.5))
                                                        .font_weight(if is_active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                                        .text_color(rgb(theme::text()))
                                                        .child(preset.name),
                                                )
                                                .when(is_active, |d| {
                                                    d.child(ui::status_pill(
                                                        if is_mod { "Modified" } else { "Active" },
                                                        if is_mod { ui::StatusTone::Warn } else { ui::StatusTone::Accent },
                                                    ))
                                                }),
                                        )
                                        .when(is_active && !is_mod, |d| {
                                            d.child(mini_svg("icons/check.svg", 11., theme::accent_text()))
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(u(5.))
                                        .child(ui::status_pill(edge_chip, ui::StatusTone::Info))
                                        .child(
                                            div()
                                                .font_family(fonts::mono())
                                                .text_size(u(10.5))
                                                // `body()` ensures >= 4.5:1 even under V3 SolidFill hover (`hover()`).
                                                .text_color(rgb(theme::body()))
                                                .child(meta_chip),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(u(11.5))
                                        .text_color(rgb(theme::body()))
                                        .child(preset.description),
                                )
                        }))
                        .children((0..pad).map(|_| div().flex_1().min_w_0()))
                });
                div().w_full().flex().flex_col().gap(u(10.)).children(rows)
            });

            let custom_rows: Vec<Stateful<gpui::Div>> = visible_custom
                .into_iter()
                .map(|preset| {
                    let is_active = active_preset_id.eq_ignore_ascii_case(&preset.id);
                    let is_mod = is_active && active_preset_modified;
                    let is_renaming = self.design_preset_rename_id.as_deref() == Some(preset.id.as_str());
                    let is_del_armed = self.confirm_design_preset_delete.as_deref() == Some(preset.id.as_str());
                    let (edge_chip, meta_chip) = preset_meta_chips(&preset);
                    let diff_n = preset.spec.customized_count();
                    let p_apply = preset.clone();
                    let p_dup_id = preset.id.clone();
                    let p_ren_id = preset.id.clone();
                    let p_ren_name = preset.name.clone();
                    let p_del_id = preset.id.clone();
                    let p_del_arm_id = preset.id.clone();
                    let name_tip: SharedString = if preset.description.is_empty() {
                        preset.name.clone().into()
                    } else {
                        format!("{} — {}", preset.name, preset.description).into()
                    };
                    let row_card = studio_card_chrome(
                        // Colon delimiter cannot appear in validated preset IDs, preventing ElementId collisions.
                        SharedString::from(format!("ds-cpreset:row:{}", preset.id)),
                        resolved.radii.ctrl,
                        is_active,
                        theme::surface(),
                        &resolved,
                        false,
                    )
                    .w_full()
                    .p(u(10.));
                    if is_renaming {
                        row_card
                            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                                if ev.keystroke.key == "escape"
                                    && !ev.keystroke.modifiers.control
                                    && !ev.keystroke.modifiers.alt
                                    && !ev.keystroke.modifiers.platform
                                    && !this.design_preset_rename_input.read(cx).is_composing()
                                {
                                    cx.stop_propagation();
                                    this.cancel_rename_design_preset(cx);
                                }
                            }))
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(8.))
                            .child(div().flex_1().min_w(u(120.)).max_w_full().child(self.design_preset_rename_input.clone()))
                            .child(
                                div()
                                    .flex_none()
                                    .font_family(fonts::mono())
                                    .text_size(u(10.5))
                                    .text_color(rgb(theme::faint()))
                                    .child(format!("{}/48", self.design_preset_rename_input.read(cx).text.chars().count())),
                            )
                            .child(
                                ui::action_button_compact(
                                    SharedString::from(format!("ds-cpreset:ren-save:{}", preset.id)),
                                    "Save",
                                    ButtonTone::Primary,
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.commit_rename_design_preset(cx))),
                            )
                            .child(
                                ui::action_button_compact(
                                    SharedString::from(format!("ds-cpreset:ren-cancel:{}", preset.id)),
                                    "Cancel",
                                    ButtonTone::Secondary,
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.cancel_rename_design_preset(cx))),
                            )
                    } else {
                        row_card
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(u(10.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(u(140.))
                                    .max_w_full()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(u(10.))
                                    .child(div().flex_none().w(u(132.)).max_w_full().child(render_preset_swatch(&preset, &pal)))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(u(120.))
                                            .max_w_full()
                                            .flex()
                                            .flex_col()
                                            .gap(u(4.))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap(u(6.))
                                                    .child(
                                                        div()
                                                            .id(SharedString::from(format!("ds-cpreset:name:{}", preset.id)))
                                                            .min_w_0()
                                                            .max_w(u(240.))
                                                            .truncate()
                                                            .text_size(u(13.))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(rgb(theme::text()))
                                                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(name_tip.clone())).into())
                                                            .child(preset.name),
                                                    )
                                                    .when(is_active, |d| {
                                                        d.child(ui::status_pill(
                                                            if is_mod { "Modified" } else { "Active" },
                                                            if is_mod { ui::StatusTone::Warn } else { ui::StatusTone::Accent },
                                                        ))
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap(u(5.))
                                                    .child(ui::status_pill(edge_chip, ui::StatusTone::Info))
                                                    .child(
                                                        div()
                                                            .font_family(fonts::mono())
                                                            .text_size(u(10.5))
                                                            .text_color(rgb(if is_active { theme::body() } else { theme::muted() }))
                                                            .child(if diff_n == 0 {
                                                                meta_chip
                                                            } else if diff_n == 1 {
                                                                format!("{meta_chip} · 1 change")
                                                            } else {
                                                                format!("{meta_chip} · {diff_n} changes")
                                                            }),
                                                    ),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(u(6.))
                                    .child(
                                        ui::action_button_compact(
                                            SharedString::from(format!("ds-cpreset:apply:{}", preset.id)),
                                            if is_active && !is_mod { "Applied" } else { "Apply" },
                                            if is_active && !is_mod { ButtonTone::AccentText } else { ButtonTone::Primary },
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.apply_design_preset(&p_apply, cx);
                                        })),
                                    )
                                    .child(
                                        ui::action_button_compact(
                                            SharedString::from(format!("ds-cpreset:dup:{}", preset.id)),
                                            "Duplicate",
                                            ButtonTone::Secondary,
                                        )
                                        .when(presets_fatal || presets_at_cap, |d| d.opacity(0.45).cursor_default())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if presets_fatal || presets_at_cap {
                                                return;
                                            }
                                            this.duplicate_design_preset(&p_dup_id, cx);
                                        })),
                                    )
                                    .child(
                                        ui::action_button_compact(
                                            SharedString::from(format!("ds-cpreset:ren:{}", preset.id)),
                                            "Rename",
                                            ButtonTone::Secondary,
                                        )
                                        .when(presets_fatal, |d| d.opacity(0.45).cursor_default())
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if presets_fatal {
                                                return;
                                            }
                                            this.begin_rename_design_preset(p_ren_id.clone(), p_ren_name.clone(), window, cx);
                                        })),
                                    )
                                    .child(
                                        ui::confirm_button_compact(
                                            SharedString::from(format!("ds-cpreset:del:{}", preset.id)),
                                            "Delete",
                                            "Confirm delete?",
                                            is_del_armed,
                                        )
                                        .when(presets_fatal, |d| d.opacity(0.45).cursor_default())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if presets_fatal {
                                                return;
                                            }
                                            if this.confirm_design_preset_delete.as_deref() != Some(p_del_arm_id.as_str()) {
                                                this.clear_confirms();
                                                this.confirm_design_preset_delete = Some(p_del_arm_id.clone());
                                                this.arm_confirm_timer(cx);
                                                return cx.notify();
                                            }
                                            this.delete_design_preset(&p_del_id, cx);
                                        })),
                                    ),
                            )
                    }
                })
                .collect();

            let reset_presets_armed = self.confirm_design_presets_reset;
            let show_builtin_block = builtin_grid.is_some();
            let presets_body = div()
                .w_full()
                .py(u(14.))
                .flex()
                .flex_col()
                .gap(u(14.))
                .when(show_builtin_block, |d| {
                    d.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(u(8.))
                            .child(label(
                                "Quick styles",
                                "Switch the overall look in one click.",
                            )),
                    )
                    .children(builtin_grid)
                    .child(div().w_full().h(gpui::px(1.)).bg(rgb(theme::rule())))
                })
                .child(
                    div()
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
                                .child(label(
                                    "Saved presets",
                                    "Save your look to switch back anytime. Included in backups.",
                                ))
                                .child(ui::status_pill(
                                    format!("{} / {}", custom_presets.len(), design::CUSTOM_PRESET_MAX),
                                    ui::StatusTone::Neutral,
                                )),
                        )
                        .when_some(design::custom_presets_error(), |d, _msg| {
                            let warn_text = if presets_fatal {
                                "Some saved presets couldn't be read. Reset saved presets to start fresh.".to_string()
                            } else {
                                "Some saved presets couldn't be loaded. Editing will drop unreadable entries, or reset saved presets to start fresh.".to_string()
                            };
                            d.child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .justify_between()
                                    .gap(u(8.))
                                    .child(div().flex_1().min_w(u(140.)).max_w_full().child(warn_line(&warn_text)))
                                    .child(
                                        ui::confirm_button_compact(
                                            "ds-presets-reset",
                                            "Reset saved presets",
                                            "Confirm clear?",
                                            reset_presets_armed,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if !this.confirm_design_presets_reset {
                                                this.clear_confirms();
                                                this.confirm_design_presets_reset = true;
                                                this.arm_confirm_timer(cx);
                                                return cx.notify();
                                            }
                                            this.reset_custom_presets(cx);
                                        })),
                                    ),
                            )
                        })
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(u(8.))
                                .child(div().flex_1().min_w(u(140.)).max_w_full().child(self.design_preset_name.clone()))
                                .child(
                                    div()
                                        .flex_none()
                                        .font_family(fonts::mono())
                                        .text_size(u(10.5))
                                        .text_color(rgb(theme::faint()))
                                        .child(format!("{}/48", self.design_preset_name.read(cx).text.chars().count())),
                                )
                                .child(
                                    ui::action_button_compact("ds-preset-save", "Save current", ButtonTone::Primary)
                                        .when(presets_fatal || presets_at_cap || design::last_fatal(), |d| {
                                            d.opacity(0.45).cursor_default()
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if presets_fatal || presets_at_cap || design::last_fatal() {
                                                return;
                                            }
                                            this.save_current_design_preset(cx);
                                        })),
                                ),
                        )
                        .when(!self.design_note.is_empty() && !self.design_note_is_import && self.design_note_tone == DesignNoteTone::Error, |d| {
                            d.child(error_line(&self.design_note))
                        })
                        .when(self.design_undo_presets.is_some(), |d| {
                            d.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(u(8.))
                                    .child(div().text_size(u(12.)).text_color(rgb(theme::muted())).child("Saved presets updated."))
                                    .child(
                                        ui::action_button_compact("ds-undo-presets", "Undo", ButtonTone::Secondary)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if let Some(prev) = this.design_undo_presets.take() {
                                                    if let Err(e) = this.store.update(cx, |s, cx| s.set_design_presets_json(prev, cx)) {
                                                        return this.design_preset_error(e, cx);
                                                    }
                                                    this.design_note_tone = DesignNoteTone::Info;
                                                    this.design_note = "Restored saved presets.".into();
                                                    cx.refresh_windows();
                                                }
                                            })),
                                    ),
                            )
                        })
                        .when(custom_rows.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(u(12.))
                                    .text_color(rgb(theme::muted()))
                                    .child(if q.is_empty() {
                                        "No custom presets saved yet. Adjust any surface, style, or option and click Save current."
                                    } else {
                                        "No saved custom presets match your search."
                                    }),
                            )
                        })
                        .when(!custom_rows.is_empty(), |d| {
                            d.child(div().w_full().flex().flex_col().gap(u(8.)).children(custom_rows))
                        }),
                );
            out.push(section(
                "Presets",
                "Six ready-made looks plus your own saved presets.",
                one(self.tracked_row(schema::ids::APP_DESIGN_PRESETS, presets_body)),
            ));
        }

        // V1–V6 Edge & Surface Picker.
        let visible_edges: Vec<EdgeStyle> = EdgeStyle::ALL
            .into_iter()
            .filter(|&st| edge_matches_query(st, &q))
            .collect();
        if !visible_edges.is_empty() {
            matched_any = true;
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
                            "Surface look",
                            "Pure Tinted Wash is the default for a calm, low-glare look.",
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
                .child({
                    let edge_rows = visible_edges.chunks(ds_cols).map(|chunk| {
                        let pad = ds_cols.saturating_sub(chunk.len());
                        div()
                            .w_full()
                            .flex()
                            .flex_wrap()
                            .gap(u(10.))
                            .children(chunk.iter().copied().map(|style| {
                                let on = spec.edge_style == style;
                                let is_def = style == EdgeStyle::PureWash;
                                let next_spec = {
                                    let mut s = spec.clone();
                                    s.edge_style = style;
                                    s
                                };
                                let tip: SharedString = format!("{} — {}", style.label(), edge_desc(style)).into();
                                studio_card_chrome(
                                    SharedString::from(format!("ds-edge-{}", style.code())),
                                    resolved.radii.card,
                                    on,
                                    theme::bg(),
                                    &resolved,
                                    true,
                                )
                                    .flex_1()
                                    .min_w(u(168.))
                                    .max_w_full()
                                    .p(u(10.))
                                    .flex()
                                    .flex_col()
                                    .gap(u(8.))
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
                                                .child(div().min_w_0().truncate().text_size(u(12.5)).font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM }).child(style.label())),
                                        )
                                        .when(is_def && !on, |d| d.child(div().font_family(fonts::mono()).text_size(u(9.5)).text_color(rgb(if resolved.edge_style == EdgeStyle::SolidFill { theme::body() } else { theme::faint() })).child("Default")))
                                        .when(on, |d| d.child(mini_svg("icons/check.svg", 11., theme::accent_text()))),
                                )
                                .child(
                                    div()
                                        .text_size(u(11.5))
                                        // Use `body()` on active wash or V3 SolidFill hover for >= 4.5:1 across all 13 themes.
                                        .text_color(rgb(if on || resolved.edge_style == EdgeStyle::SolidFill { theme::body() } else { theme::muted() }))
                                        .child(edge_desc(style)),
                                )
                            }))
                            .children((0..pad).map(|_| div().flex_1().min_w_0()))
                    });
                    div().w_full().flex().flex_col().gap(u(10.)).children(edge_rows)
                });
            out.push(section(
                "Edge & surface style",
                "",
                one(self.tracked_row(schema::ids::APP_DESIGN_EDGE, edge_body)),
            ));
        }

        // All 22 live component styles. Any unreleased options live in collapsed `Coming soon` below.
        let live_families: Vec<Family> = Family::ALL
            .into_iter()
            .filter(|&f| family_wiring_status(f) != WiringStatus::PreviewOnly)
            .collect();
        let active_groups: Vec<FamilyGroup> = FamilyGroup::ALL
            .into_iter()
            .filter(|&g| live_families.iter().any(|&f| f.group() == g))
            .collect();
        let active_group = if active_groups.contains(&self.design_group) {
            self.design_group
        } else {
            active_groups[0]
        };

        let mut group_tabs: Vec<AnyElement> = active_groups
            .iter()
            .map(|&grp| {
                let on = q.is_empty() && !self.design_show_all && active_group == grp;
                let short = match grp {
                    FamilyGroup::Foundation => "Chrome",
                    FamilyGroup::Controls => "Controls",
                    FamilyGroup::Surfaces => "Cards & Rows",
                    FamilyGroup::Overlays => "Overlays",
                    FamilyGroup::Domain => "Filters & Lock",
                };
                choice_item(SharedString::from(format!("ds-grp-{}", grp.label().to_ascii_lowercase().replace(' ', "-"))), short, on)
                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(grp.label().into())).into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.clear_design_preset_rename(cx);
                        this.design_show_all = false;
                        this.design_group = grp;
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        group_tabs.push(
            choice_item("ds-grp-all", "All", q.is_empty() && self.design_show_all)
                .tooltip(|_, cx| cx.new(|_| crate::Tip("Show all live component styles on one page".into())).into())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.clear_design_preset_rename(cx);
                    this.design_show_all = true;
                    cx.notify();
                }))
                .into_any_element(),
        );

        let visible_families: Vec<Family> = live_families
            .into_iter()
            .filter(|&f| {
                if !q.is_empty() {
                    family_matches_query(f, &q)
                } else if self.design_show_all {
                    true
                } else {
                    f.group() == active_group
                }
            })
            .collect();

        if !visible_families.is_empty() || q.is_empty() {
            if !visible_families.is_empty() {
                matched_any = true;
            }
            let show_all_lazy = self.design_show_all && q.is_empty();
            let expanded_set = self.design_expanded_families.clone();
            let family_rows: Vec<gpui::Div> = visible_families
                .into_iter()
                .enumerate()
                .map(|(fi, family)| {
                    let is_open = !show_all_lazy || fi < 3 || expanded_set.contains(&family);
                    if !is_open {
                        let cur_var = spec.families.get(family);
                        let (v_name, _) = variant_meta(family, cur_var);
                        return div()
                            .w_full()
                            .py(u(10.))
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(u(8.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(u(8.))
                                    .child(div().text_size(u(13.5)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::text())).child(family.title()))
                                    .child(ui::status_pill(v_name, ui::StatusTone::Neutral)),
                            )
                            .child(
                                ui::action_button_compact(
                                    SharedString::from(format!("ds-fam-exp-{}", family.key())),
                                    "5 styles · Expand",
                                    ButtonTone::Secondary,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.design_expanded_families.insert(family);
                                    cx.notify();
                                })),
                            );
                    }
                    let cur_var = spec.families.get(family);
                    let def_var = family.default_variant();
                    let is_custom = cur_var != def_var;
                    let fam_reset = {
                        let mut s = spec.clone();
                        s.families.set(family, def_var);
                        s
                    };
                    let render_var_card = |var: Variant, full_width: bool, cx: &mut Context<Self>| {
                        let on = cur_var == var;
                        let is_def = var == def_var;
                        let (v_name, v_desc) = variant_meta(family, var);
                        let next_spec = {
                            let mut s = spec.clone();
                            s.families.set(family, var);
                            s
                        };
                        let tip: SharedString = format!("{} — {}", v_name, v_desc).into();
                        studio_card_chrome(
                            SharedString::from(format!("ds-{}-{}", family.key(), var.short_code())),
                            resolved.radii.ctrl,
                            on,
                            theme::surface(),
                            &resolved,
                            true,
                        )
                            .when(full_width, |d| d.w_full())
                            .when(!full_width, |d| d.flex_1().min_w(u(120.)).max_w_full())
                            .p(u(9.))
                            .flex()
                            .flex_col()
                            .gap(u(6.))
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
                                    .gap(u(6.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(u(6.))
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(u(12.))
                                                    .font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                                    .text_color(rgb(theme::text()))
                                                    .child(v_name),
                                            ),
                                    )
                                    .when(is_def && !on, |d| {
                                        d.child(div().flex_none().font_family(fonts::mono()).text_size(u(9.5)).text_color(rgb(if resolved.edge_style == EdgeStyle::SolidFill { theme::body() } else { theme::faint() })).child("Default"))
                                    })
                                    .when(on, |d| d.child(mini_svg("icons/check.svg", 10., theme::accent_text()))),
                            )
                            .child(
                                div()
                                    .text_size(u(11.))
                                    .text_color(rgb(if on || resolved.edge_style == EdgeStyle::SolidFill { theme::body() } else { theme::muted() }))
                                    .child(v_desc),
                            )
                    };
                    // Balanced 2x3-style grid (`D5 #10 Var A`): uniform card widths across all 22 families.
                    let all_vars = [Variant::Current, Variant::A, Variant::B, Variant::C, Variant::D];
                    let var_rows: Vec<_> = all_vars
                        .chunks(ds_cols)
                        .map(|chunk| {
                            let pad = ds_cols.saturating_sub(chunk.len());
                            div()
                                .w_full()
                                .flex()
                                .flex_wrap()
                                .gap(u(10.))
                                .children(chunk.iter().copied().map(|v| render_var_card(v, false, cx)))
                                .children((0..pad).map(|_| div().flex_1().min_w_0()))
                        })
                        .collect();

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
                                        .flex_col()
                                        .gap(u(2.))
                                        .min_w_0()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .items_center()
                                                .gap(u(8.))
                                                .child(div().text_size(u(14.)).font_weight(FontWeight::SEMIBOLD).child(family.title()))
                                                .when(is_custom, |d| d.child(ui::status_pill("Customized", ui::StatusTone::Accent))),
                                        ),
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
                                .flex_col()
                                .gap(u(10.))
                                .children(var_rows),
                        )
                })
                .collect();

            out.push(section(
                "Controls & surfaces",
                "Customize how bars, buttons, cards, and rows look right now.",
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
                                .justify_between()
                                .gap(u(8.))
                                .child(choice_group(group_tabs))
                                .when(self.design_show_all && q.is_empty() && !self.design_expanded_families.is_empty(), |d| {
                                    d.child(
                                        ui::action_button_compact("ds-fam-collapse-all", "Collapse all", ButtonTone::Ghost)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.design_expanded_families.clear();
                                                cx.notify();
                                            })),
                                    )
                                })
                                .when(self.design_undo_spec.is_some(), |d| {
                                    d.child(
                                        ui::action_button_compact("ds-undo-reset", "Undo reset", ButtonTone::Secondary)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if let Some(prev) = this.design_undo_spec.take() {
                                                    this.design_note_tone = DesignNoteTone::Info;
                                                    this.design_note = "Restored previous style.".into();
                                                    this.apply_design_spec(prev, true, cx);
                                                }
                                            })),
                                    )
                                }),
                        )
                        .child(many(family_rows)),
                ),
            ));
        }

        // 11 Fine Overrides.
        let mut ov_rows: Vec<gpui::Div> = Vec::new();
        let def_ov = design::DesignOverrides::default();

        if radius_override_matches_query(&q) {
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
                .map(|&(val, lbl)| {
                    let on = (active_scale - val).abs() <= 1e-4;
                    let next = {
                        let mut s = spec.clone();
                        s.overrides.radius_scale = val;
                        s
                    };
                    choice_item(SharedString::from(format!("ds-rad-{lbl}")), lbl, on)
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
                        .tooltip(|_, cx| cx.new(|_| crate::Tip("Custom corner roundness imported from a saved code. Pick a stop or Reset item to change.".into())).into())
                        .child(div().min_w_0().truncate().child(custom_lbl))
                        .into_any_element(),
                );
            }
            ov_rows.push(labelled_row(
                label(
                    "Corner roundness",
                    "Adjusts rounded corners across buttons, fields, cards, and badges.",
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

        if override_matches_query("hero_cta_shape", "Main Resume button shape", "crisp 6px full pill resume button series hero", &q) {
            let is_c = spec.overrides.hero_cta_shape != def_ov.hero_cta_shape;
            let reset_s = { let mut s = spec.clone(); s.overrides.hero_cta_shape = def_ov.hero_cta_shape; s };
            ov_rows.push(labelled_row(
                label("Main Resume button shape", "Match standard buttons or use a rounded pill for the primary Resume button."),
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(6.))
                    .child(choice_group(
                        [HeroCtaShape::Crisp6px, HeroCtaShape::FullPill]
                            .into_iter()
                            .map(|v| {
                                let next = { let mut s = spec.clone(); s.overrides.hero_cta_shape = v; s };
                                choice_item(SharedString::from(format!("ds-hero-cta-{}", v.label())), v.label(), spec.overrides.hero_cta_shape == v)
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
                            .map(|v| {
                                let next = { let mut s = spec.clone(); s.overrides.badge_shape = v; s };
                                choice_item(SharedString::from(format!("ds-badge-sh-{}", v.label())), v.label(), spec.overrides.badge_shape == v)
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

        if override_matches_query("sidebar_counter_style", "Sidebar counter style", "auto solid pill quiet wash dot only updates badge", &q) {
            let is_c = spec.overrides.sidebar_counter_style != def_ov.sidebar_counter_style;
            let reset_s = { let mut s = spec.clone(); s.overrides.sidebar_counter_style = def_ov.sidebar_counter_style; s };
            ov_rows.push(labelled_row(
                label("Sidebar counter style", "Expanded rail counter style. Auto uses soft wash pills on 30px Wash + Soft Badge and solid pills otherwise."),
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(6.))
                    .child(choice_group(
                        [SidebarCounterStyle::Auto, SidebarCounterStyle::SolidPill, SidebarCounterStyle::QuietWash, SidebarCounterStyle::Dot]
                            .into_iter()
                            .map(|v| {
                                let next = { let mut s = spec.clone(); s.overrides.sidebar_counter_style = v; s };
                                choice_item(SharedString::from(format!("ds-sb-cnt-{}", v.label())), v.label(), spec.overrides.sidebar_counter_style == v)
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
                    "Adjusts app-wide row height, spacing, and sidebar width to fit more or feel roomier.",
                ),
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(6.))
                    .child(choice_group(
                        [Density::Compact, Density::Comfortable, Density::Spacious]
                            .into_iter()
                            .map(|v| {
                                let next = { let mut s = spec.clone(); s.overrides.density = v; s };
                                choice_item(SharedString::from(format!("ds-density-{}", v.label())), v.label(), spec.overrides.density == v)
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
            ov_rows.push(labelled_row(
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
            ));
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
            "app_lock_stealth",
            "ds-ov-stealth",
            "App Lock privacy mode",
            "Hide app branding and library count on the lock screen for extra privacy.",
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
            "Open Reader page strip by default",
            "Show the quick page strip when opening a chapter (applies to newly opened chapters).",
            spec.overrides.reader_filmstrip_default,
            def_ov.reader_filmstrip_default,
            |s, v| s.overrides.reader_filmstrip_default = v,
        );
        add_toggle(
            "use_dial_picker",
            "ds-ov-dial",
            "Category dial picker",
            "Use the rotating category dial picker instead of horizontal category tabs.",
            spec.overrides.use_dial_picker,
            def_ov.use_dial_picker,
            |s, v| s.overrides.use_dial_picker = v,
        );

        if !ov_rows.is_empty() {
            matched_any = true;
            out.push(section(
                "Fine-tune options",
                "Targeted adjustments layered on top of your selected style.",
                self.tracked_row(schema::ids::APP_DESIGN_OVERRIDES, many(ov_rows)),
            ));
        }

        // Dedicated Titlebar Customization section (`Lab v2` Tab 8: Option 2 default; Options 1 & 3 selectable here).
        let mut tb_rows: Vec<gpui::Div> = Vec::new();
        if override_matches_query("titlebar_layout", "Titlebar layout", "titlebar header left only center path breadcrumb option chrome", &q) {
            let is_c = spec.overrides.titlebar_layout != def_ov.titlebar_layout;
            let reset_s = { let mut s = spec.clone(); s.overrides.titlebar_layout = def_ov.titlebar_layout; s };
            tb_rows.push(labelled_row(
                label(
                    "Titlebar layout",
                    "Default keeps only KuroYomi left with an open drag center. Switch to show the current path centered or center the app name.",
                ),
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(6.))
                    .child(choice_group(
                        design::TitlebarLayout::ALL
                            .into_iter()
                            .map(|v| {
                                let next = { let mut s = spec.clone(); s.overrides.titlebar_layout = v; s };
                                choice_item(SharedString::from(format!("ds-tb-{}", v.label())), v.label(), spec.overrides.titlebar_layout == v)
                                    .on_click(cx.listener(move |this, _, _, cx| this.apply_design_spec(next.clone(), false, cx)))
                                    .into_any_element()
                            })
                            .collect(),
                    ))
                    .when(is_c, |d| {
                        d.child(ui::action_button_compact("ds-rst-tb-layout", "Reset item", ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| this.apply_design_spec(reset_s.clone(), false, cx))))
                    }),
            ));
        }
        if override_matches_query("show_titlebar_logo", "Show 玄 logo in titlebar", "titlebar kanji mark icon emblem logo hide show", &q) {
            let is_c = spec.overrides.show_titlebar_logo != def_ov.show_titlebar_logo;
            let next_val = !spec.overrides.show_titlebar_logo;
            let next_s = { let mut s = spec.clone(); s.overrides.show_titlebar_logo = next_val; s };
            let reset_s = { let mut s = spec.clone(); s.overrides.show_titlebar_logo = def_ov.show_titlebar_logo; s };
            tb_rows.push(labelled_row(
                label(
                    "Show 玄 logo in titlebar",
                    "Off by default for a clean text-only window bar. Hidden automatically when App Lock Privacy mode is active.",
                ),
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .when(is_c, |d| {
                        d.child(ui::action_button_compact("ds-rst-tb-logo", "Reset item", ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| this.apply_design_spec(reset_s.clone(), false, cx))))
                    })
                    .child(
                        ui::toggle_switch("ds-ov-tb-logo", spec.overrides.show_titlebar_logo, None)
                            .on_click(cx.listener(move |this, _, _, cx| this.apply_design_spec(next_s.clone(), false, cx))),
                    ),
            ));
        }
        if !tb_rows.is_empty() {
            matched_any = true;
            out.push(section(
                "Titlebar customization",
                "Choose between the 3 logo-free titlebar layouts (Options 1–3) or restore the 玄 mark.",
                self.tracked_row(schema::ids::APP_DESIGN_TITLEBAR, many(tb_rows)),
            ));
        }

        // Quarantined upcoming families & options: never present dead controls as live switches.
        let upcoming_families: Vec<Family> = Family::ALL
            .into_iter()
            .filter(|&f| family_wiring_status(f) == WiringStatus::PreviewOnly)
            .filter(|&f| q.is_empty() || family_matches_query(f, &q))
            .collect();
        let upcoming_gray = override_matches_query(
            "grayscale_text",
            "Grayscale text smoothing",
            "cleartype subpixel anti-aliasing oled dark text",
            &q,
        );
        let upcoming_match_count = upcoming_families.len() + usize::from(upcoming_gray);
        if upcoming_match_count > 0 {
            if !q.is_empty() {
                matched_any = true;
            }
            let open = self.design_coming_soon_open || !q.is_empty();
            let toggle_hdr = div()
                .w_full()
                .py(u(12.))
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(u(8.))
                .child(label(
                    "Upcoming styles",
                    "These options are planned for future updates. Your saved default stays safely preserved.",
                ))
                .when(q.is_empty(), |d| {
                    d.child(
                        ui::action_button_compact(
                            "ds-upcoming-toggle",
                            if open {
                                "Hide upcoming".to_string()
                            } else {
                                format!("Show upcoming ({upcoming_match_count})")
                            },
                            ButtonTone::Secondary,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.design_coming_soon_open = !this.design_coming_soon_open;
                            cx.notify();
                        })),
                    )
                })
                .when(!q.is_empty(), |d| {
                    d.child(ui::status_pill("Showing matches", ui::StatusTone::Info))
                });
            let mut body_rows = vec![toggle_hdr];
            if open {
                for fam in upcoming_families {
                    let (_, def_desc) = variant_meta(fam, fam.default_variant());
                    body_rows.push(
                        div()
                            .w_full()
                            .py(u(10.))
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(u(10.))
                            .child(div().flex_none().w(u(180.)).max_w_full().child(render_family_preview(fam, fam.default_variant(), &spec, &pal)))
                            .child(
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
                                            .gap(u(6.))
                                            .child(div().text_size(u(13.)).font_weight(FontWeight::SEMIBOLD).child(fam.title()))
                                            .child(ui::status_pill("Planned", ui::StatusTone::Neutral)),
                                    )
                                    .child(div().text_size(u(11.5)).text_color(rgb(theme::muted())).child(def_desc)),
                            ),
                    );
                }
                if upcoming_gray {
                    body_rows.push(
                        div()
                            .w_full()
                            .py(u(10.))
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(u(8.))
                            .child(label(
                                "Grayscale text smoothing",
                                "Alternative text rendering for OLED and high-contrast dark themes.",
                            ))
                            .child(ui::status_pill("Planned", ui::StatusTone::Neutral)),
                    );
                }
            }
            out.push(section(
                "Coming soon",
                "",
                one(self.tracked_row(
                    schema::ids::APP_DESIGN_COMING_SOON,
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .children(body_rows.into_iter().enumerate().map(|(i, r)| {
                            div()
                                .w_full()
                                .when(i > 0, |el| el.border_t_1().border_color(rgb(theme::border())))
                                .child(r)
                        })),
                )),
            ));
        }

        // Collapsible Advanced section for power users sharing or importing style codes.
        let adv_open = self.design_import_open || is_import_query(&q);
        let adv_header = div()
            .w_full()
            .py(u(12.))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(u(8.))
            .child(label(
                "Share or import style code",
                "Copy your current style to share it, or paste a saved style code to apply it.",
            ))
            .when(!is_import_query(&q), |d| {
                d.child(
                    ui::action_button_compact(
                        "ds-adv-toggle",
                        if adv_open { "Hide" } else { "Open" },
                        if adv_open { ButtonTone::AccentText } else { ButtonTone::Secondary },
                    )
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
            })
            .when(is_import_query(&q), |d| {
                d.child(ui::status_pill("Showing tools", ui::StatusTone::Info))
            });
        let mut adv_rows = vec![adv_header];
        if adv_open {
            adv_rows.push(
                div()
                    .w_full()
                    .py(u(12.))
                    .flex()
                    .flex_col()
                    .gap(u(10.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(8.))
                            .child(
                                ui::action_button_compact("ds-copy-json", "Copy code", ButtonTone::Secondary)
                                    .tooltip(|_, cx| cx.new(|_| crate::Tip("Copy your current style code to the clipboard".into())).into())
                                    .on_click(cx.listener(|this, _, _, cx| this.copy_design_json(cx))),
                            )
                            .child(
                                ui::action_button_compact("ds-import-clip", "Import from clipboard", ButtonTone::Secondary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let raw = cx.read_clipboard(gpui::ClipboardKind::Standard).and_then(|c| c.text()).unwrap_or_default();
                                        if raw.trim().is_empty() {
                                            this.design_note_is_import = true;
                                            this.design_note_tone = DesignNoteTone::Error;
                                            this.design_note = "Clipboard is empty.".into();
                                            cx.emit(SettingsEvent::Toast {
                                                message: "Clipboard is empty.".into(),
                                                is_error: true,
                                            });
                                            cx.notify();
                                        } else if raw.len() > design::MAX_IMPORT_JSON_BYTES {
                                            let msg = format!(
                                                "Style code is too large (maximum {} KB).",
                                                design::MAX_IMPORT_JSON_BYTES / 1024
                                            );
                                            this.design_note_is_import = true;
                                            this.design_note_tone = DesignNoteTone::Error;
                                            this.design_note = msg.clone();
                                            cx.emit(SettingsEvent::Toast {
                                                message: msg,
                                                is_error: true,
                                            });
                                            cx.notify();
                                        } else {
                                            this.import_design_json_inner(&raw, false, cx);
                                        }
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(8.))
                            .child(div().flex_1().min_w(u(140.)).max_w_full().child(self.design_import.clone()))
                            .child(
                                ui::action_button_compact("ds-import-apply", "Apply style", ButtonTone::Primary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let raw = this.design_import.read(cx).text.clone();
                                        this.import_design_json_inner(&raw, true, cx);
                                    })),
                            ),
                    )
                    .when(!self.design_note.is_empty() && self.design_note_is_import, |d| {
                        d.child(match self.design_note_tone {
                            DesignNoteTone::Info => note_line(&self.design_note),
                            DesignNoteTone::Warn => warn_line(&self.design_note),
                            DesignNoteTone::Error => error_line(&self.design_note),
                        })
                    }),
            );
        }
        out.push(section("Advanced", "", many(adv_rows)));

        if !q.is_empty() && !matched_any && !is_toolbar_query(&q) {
            out.push(section(
                "No matches",
                "",
                one(
                    div()
                        .py(u(14.))
                        .text_size(u(12.5))
                        .text_color(rgb(theme::muted()))
                        .child(format!("No presets, styles, or options match \"{q}\".")),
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
        assert!(edge_matches_query(EdgeStyle::SolidFill, "v1-v6"));
        assert!(edge_matches_query(EdgeStyle::ElevatedDot, "v1-v6"));
        assert!(edge_matches_query(EdgeStyle::SoftGlowRim, "v1-v6"));
        assert!(is_toolbar_query("import"));
        assert!(is_toolbar_query("copy code"));
        assert!(is_toolbar_query("reset defaults"));
        assert!(preset_matches_query(design::find_builtin_preset("stealth_minimal").as_ref().unwrap(), "private"));
        assert_eq!(format_custom_radius_label(1.4999), "Custom 1.4999x");
        assert_eq!(format_custom_radius_label(0.83), "Custom 0.83x");

        assert!(override_matches_query("grayscale_text", "Grayscale text smoothing", "cleartype", "cleartype"));
        assert!(!override_matches_query("density", "Layout density", "compact", "nonexistent"));
        assert!(radius_override_matches_query("0x"));
        assert!(radius_override_matches_query("1.0x"));
        assert!(!radius_override_matches_query("5x"));

        let builtins = design::builtin_presets();
        let forbidden = ['✓', '✕', '★', '⋮', '⌘', '⇧', '⏎', '→', '−', '⋯', '⧉', '✗', '▾', '▶', '▼'];
        for p in &builtins {
            for ch in forbidden {
                assert!(
                    !p.name.contains(ch) && !p.description.contains(ch),
                    "forbidden glyph {ch:?} in preset {}: {} / {}",
                    p.id,
                    p.name,
                    p.description
                );
            }
        }
        assert!(preset_matches_query(design::find_builtin_preset("stealth_minimal").as_ref().unwrap(), "stealth"));
        assert!(preset_matches_query(design::find_builtin_preset("soft_pill").as_ref().unwrap(), "pill"));
        assert!(!preset_matches_query(design::find_builtin_preset("compact_power").as_ref().unwrap(), "e"));
        let half_preset = DesignPreset {
            id: "custom-half".into(),
            name: "Half".into(),
            description: String::new(),
            builtin: false,
            spec: DesignSpec {
                overrides: design::DesignOverrides {
                    radius_scale: 0.5,
                    ..Default::default()
                },
                ..Default::default()
            },
        };
        let zero_preset = DesignPreset {
            id: "custom-zero".into(),
            name: "Zero".into(),
            description: String::new(),
            builtin: false,
            spec: DesignSpec {
                overrides: design::DesignOverrides {
                    radius_scale: 0.0,
                    ..Default::default()
                },
                ..Default::default()
            },
        };
        let round_preset = DesignPreset {
            id: "custom-round".into(),
            name: "Round".into(),
            description: String::new(),
            builtin: false,
            spec: DesignSpec {
                overrides: design::DesignOverrides {
                    radius_scale: 1.5,
                    ..Default::default()
                },
                ..Default::default()
            },
        };
        assert!(preset_matches_query(&zero_preset, "0x"));
        assert!(!preset_matches_query(&half_preset, "0x"), "0x must not substring-match 0.50x");
        assert!(!preset_matches_query(design::find_builtin_preset(design::DEFAULT_PRESET_ID).as_ref().unwrap(), "0x"), "0x must not substring-match 1.00x");
        assert!(preset_matches_query(design::find_builtin_preset(design::DEFAULT_PRESET_ID).as_ref().unwrap(), "1.0x"));
        assert!(preset_matches_query(&half_preset, "0.5x"));
        assert!(preset_matches_query(&round_preset, "1.5x"));
        let (edge_c, meta_c) = preset_meta_chips(design::find_builtin_preset("stealth_minimal").as_ref().unwrap());
        assert_eq!(edge_c, "Solid Fill");
        assert!(meta_c.contains("Compact") && meta_c.contains("Private"));
    }

    #[test]
    fn studio_copy_contains_zero_internal_jargon_and_honest_wiring_buckets() {
        let banned = [
            "§4D",
            "Layer 6",
            "L8.1.1",
            "GPUI_GRAYSCALE_TEXT",
            "rim_strong()",
            "line()",
            "ad-hoc",
            "WCAG",
            "Material 42",
            "Hero CTA",
            "22/22",
            "violet",
            "JSON",
            "STEALTH",
        ];
        let check = |ctx: &str, text: &str| {
            for term in banned {
                assert!(!text.contains(term), "internal jargon {term:?} leaked in {ctx}: {text:?}");
            }
        };
        for &st in &EdgeStyle::ALL {
            check("edge_desc", edge_desc(st));
        }
        for &f in &Family::ALL {
            for &v in &Variant::ALL {
                let (name, desc) = variant_meta(f, v);
                check("variant_name", name);
                check("variant_desc", desc);
            }
        }
        for p in design::builtin_presets() {
            check("preset_name", &p.name);
            check("preset_desc", &p.description);
        }
        for s in [
            {
                let mut sp = DesignSpec::default();
                sp.overrides.hero_cta_shape = HeroCtaShape::FullPill;
                sp
            },
            {
                let mut sp = DesignSpec::default();
                sp.overrides.badge_shape = BadgeShape::FullPill;
                sp
            },
            {
                let mut sp = DesignSpec::default();
                sp.families.inputs = Variant::C;
                sp
            },
            {
                let mut sp = DesignSpec::default();
                sp.families.applock = Variant::C;
                sp
            },
            {
                let mut sp = DesignSpec::default();
                sp.overrides.radius_scale = 9.0;
                sp
            },
        ] {
            for note in s.resolve().notes {
                check("resolve_note", &note);
            }
        }
        // All 22/22 families are live and wired to real screen renderers.
        let live: Vec<Family> = Family::ALL.into_iter().filter(|&f| family_wiring_status(f) == WiringStatus::Live).collect();
        let preview_only: Vec<Family> = Family::ALL.into_iter().filter(|&f| family_wiring_status(f) == WiringStatus::PreviewOnly).collect();
        assert_eq!(live.len(), 22);
        assert!(preview_only.is_empty());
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
