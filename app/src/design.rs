//! App-wide design system specification, immutable snapshot, lenient JSON codec, and conflict resolver.
//!
//! Encodes the locked §4D `KuroYomi Default` (22 component families, `V1` Pure Tinted Wash edge rule,
//! 5-tier radii, and 11 fine overrides) as a single versioned `Arc<DesignSpec>` / `Arc<ResolvedDesign>`
//! snapshot so `ui.rs` primitives and the Design Customization Studio share one source of truth.

// Consumed progressively by L5.1.3a/b (`ui.rs`) and L5.2.2/L5.2.3 (Design Studio & presets).
#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::sync::{Arc, LazyLock, RwLock};

pub const SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_PRESET_ID: &str = "kuroyomi_default";

/// Unified 5-tier base radii (§4D Conflict Resolution Rule 1).
pub const R_BADGE_BASE: f32 = 4.0;
pub const R_BTN_BASE: f32 = 6.0;
pub const R_CTRL_BASE: f32 = 8.0;
pub const R_CARD_BASE: f32 = 12.0;
pub const R_PILL_BASE: f32 = 999.0;

pub const MIN_RADIUS_SCALE: f32 = 0.0;
pub const MAX_RADIUS_SCALE: f32 = 1.5;
pub const SOFT_GLOW_MAX_ALPHA: f32 = 0.36;

pub const MIN_TEXT_CONTRAST: f32 = 4.5;
pub const MIN_UI_CONTRAST: f32 = 3.0;

pub const SERIES_PANEL_BASE_WIDTH: f32 = 440.0;
pub const SIDEBAR_RAIL_WIDTH: f32 = 64.0;

/// Edge & surface treatment (`V1`–`V6`). Default is `PureWash` (`V1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EdgeStyle {
    /// V1: No opaque `1px` colored curved outer borders; translucent wash + neutral `rgba` hairline.
    #[default]
    PureWash,
    /// V2: Neutral hairline borders without colored accents.
    NeutralHairline,
    /// V3: Solid tonal fill steps with no outer borders.
    SolidFill,
    /// V4: Elevated neutral surfaces (subtle shadow) with clean semantic dots in previews.
    ElevatedDot,
    /// V5: Soft translucent glow rim (capped alpha, never opaque).
    SoftGlowRim,
    /// V6: Neutral `rim_strong()` hairline with a subtle bright top specular edge.
    TopSpecular,
}

impl EdgeStyle {
    pub const ALL: [EdgeStyle; 6] = [
        EdgeStyle::PureWash,
        EdgeStyle::NeutralHairline,
        EdgeStyle::SolidFill,
        EdgeStyle::ElevatedDot,
        EdgeStyle::SoftGlowRim,
        EdgeStyle::TopSpecular,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::PureWash => "V1",
            Self::NeutralHairline => "V2",
            Self::SolidFill => "V3",
            Self::ElevatedDot => "V4",
            Self::SoftGlowRim => "V5",
            Self::TopSpecular => "V6",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::PureWash => "Pure Tinted Wash",
            Self::NeutralHairline => "Neutral Hairline",
            Self::SolidFill => "Solid Fill",
            Self::ElevatedDot => "Elevated + Dot",
            Self::SoftGlowRim => "Soft Glow Rim",
            Self::TopSpecular => "Top Specular",
        }
    }
}

/// Design Lab variant choice offered across all 22 component families.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Variant {
    Current,
    A,
    B,
    C,
    #[default]
    D,
}

impl Variant {
    pub const ALL: [Variant; 5] = [
        Variant::Current,
        Variant::A,
        Variant::B,
        Variant::C,
        Variant::D,
    ];

    pub fn short_code(self) -> &'static str {
        match self {
            Self::Current => "Current",
            Self::A => "A",
            Self::B => "B",
            Self::C => "C",
            Self::D => "D",
        }
    }

    pub fn label(self) -> &'static str {
        self.short_code()
    }
}

/// High-level Design Studio tab grouping matching `kuroyomi_design_system_lab.html`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FamilyGroup {
    Foundation,
    Controls,
    Surfaces,
    Overlays,
    Domain,
}

impl FamilyGroup {
    pub const ALL: [FamilyGroup; 5] = [
        FamilyGroup::Foundation,
        FamilyGroup::Controls,
        FamilyGroup::Surfaces,
        FamilyGroup::Overlays,
        FamilyGroup::Domain,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Foundation => "Foundations & Chrome",
            Self::Controls => "Core Controls",
            Self::Surfaces => "Cards, Rows & Screens",
            Self::Overlays => "Overlays, Stats & Reader",
            Self::Domain => "Filters, Ext, Track & Lock",
        }
    }
}

/// Enumeration of all 22 component families in §4D.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    Tokens,
    Chrome,
    Sidebar,
    Headers,
    Buttons,
    Toggles,
    NavControls,
    Inputs,
    Palette,
    Cards,
    Updates,
    SeriesPanel,
    Rows,
    SettingsCard,
    BulkUndo,
    Modals,
    Stats,
    ReaderEmpty,
    Filters,
    Extensions,
    Trackers,
    AppLock,
}

impl Family {
    pub const ALL: [Family; 22] = [
        Family::Tokens,
        Family::Chrome,
        Family::Sidebar,
        Family::Headers,
        Family::Buttons,
        Family::Toggles,
        Family::NavControls,
        Family::Inputs,
        Family::Palette,
        Family::Cards,
        Family::Updates,
        Family::SeriesPanel,
        Family::Rows,
        Family::SettingsCard,
        Family::BulkUndo,
        Family::Modals,
        Family::Stats,
        Family::ReaderEmpty,
        Family::Filters,
        Family::Extensions,
        Family::Trackers,
        Family::AppLock,
    ];

    pub fn num(self) -> u8 {
        match self {
            Self::Tokens => 1,
            Self::Chrome => 2,
            Self::Sidebar => 3,
            Self::Headers => 4,
            Self::Buttons => 5,
            Self::Toggles => 6,
            Self::NavControls => 7,
            Self::Inputs => 8,
            Self::Palette => 9,
            Self::Cards => 10,
            Self::Updates => 11,
            Self::SeriesPanel => 12,
            Self::Rows => 13,
            Self::SettingsCard => 14,
            Self::BulkUndo => 15,
            Self::Modals => 16,
            Self::Stats => 17,
            Self::ReaderEmpty => 18,
            Self::Filters => 19,
            Self::Extensions => 20,
            Self::Trackers => 21,
            Self::AppLock => 22,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Tokens => "tokens",
            Self::Chrome => "chrome",
            Self::Sidebar => "sidebar",
            Self::Headers => "headers",
            Self::Buttons => "buttons",
            Self::Toggles => "toggles",
            Self::NavControls => "navcontrols",
            Self::Inputs => "inputs",
            Self::Palette => "palette",
            Self::Cards => "cards",
            Self::Updates => "updates",
            Self::SeriesPanel => "series_panel",
            Self::Rows => "rows",
            Self::SettingsCard => "settings_card",
            Self::BulkUndo => "bulk_undo",
            Self::Modals => "modals",
            Self::Stats => "stats",
            Self::ReaderEmpty => "reader_empty",
            Self::Filters => "filters",
            Self::Extensions => "extensions",
            Self::Trackers => "trackers",
            Self::AppLock => "applock",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Tokens => "Design Tokens",
            Self::Chrome => "Titlebar & Scrollbar",
            Self::Sidebar => "Sidebar Rail",
            Self::Headers => "Page Headers & Badges",
            Self::Buttons => "Buttons & Danger State",
            Self::Toggles => "Toggles, Checkboxes & Radios",
            Self::NavControls => "Tabs, Segmented & Chips",
            Self::Inputs => "Inputs & Pickers",
            Self::Palette => "Command Palette",
            Self::Cards => "Cover Cards & Continue",
            Self::Updates => "Updates Layouts",
            Self::SeriesPanel => "Series Detail Panel",
            Self::Rows => "Chapter & Queue Rows",
            Self::SettingsCard => "Settings Cards & Rows",
            Self::BulkUndo => "Bulk Dock & Undo/Toast",
            Self::Modals => "Modals, Drawers & Menus",
            Self::Stats => "Stats & Heatmap",
            Self::ReaderEmpty => "Reader HUD & Empty State",
            Self::Filters => "Filter Drawer Controls",
            Self::Extensions => "Extensions & Sources",
            Self::Trackers => "Tracker Rows & Editor",
            Self::AppLock => "App Lock Screen",
        }
    }

    pub fn group(self) -> FamilyGroup {
        match self {
            Self::Tokens | Self::Chrome | Self::Sidebar | Self::Headers => FamilyGroup::Foundation,
            Self::Buttons | Self::Toggles | Self::NavControls | Self::Inputs | Self::Palette => {
                FamilyGroup::Controls
            }
            Self::Cards | Self::Updates | Self::SeriesPanel | Self::Rows | Self::SettingsCard => {
                FamilyGroup::Surfaces
            }
            Self::BulkUndo | Self::Modals | Self::Stats | Self::ReaderEmpty => FamilyGroup::Overlays,
            Self::Filters | Self::Extensions | Self::Trackers | Self::AppLock => FamilyGroup::Domain,
        }
    }

    /// Locked §4D `KuroYomi Default` (`03 sidebar = B`, `06 toggles = A`, all other 20 families = `D`).
    pub fn default_variant(self) -> Variant {
        match self {
            Self::Sidebar => Variant::B,
            Self::Toggles => Variant::A,
            _ => Variant::D,
        }
    }
}

/// Variant selection for every one of the 22 §4D component families.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FamilyVariants {
    pub tokens: Variant,
    pub chrome: Variant,
    pub sidebar: Variant,
    pub headers: Variant,
    pub buttons: Variant,
    pub toggles: Variant,
    pub navcontrols: Variant,
    pub inputs: Variant,
    pub palette: Variant,
    pub cards: Variant,
    pub updates: Variant,
    pub series_panel: Variant,
    pub rows: Variant,
    pub settings_card: Variant,
    pub bulk_undo: Variant,
    pub modals: Variant,
    pub stats: Variant,
    pub reader_empty: Variant,
    pub filters: Variant,
    pub extensions: Variant,
    pub trackers: Variant,
    pub applock: Variant,
}

impl Default for FamilyVariants {
    fn default() -> Self {
        Self {
            tokens: Family::Tokens.default_variant(),
            chrome: Family::Chrome.default_variant(),
            sidebar: Family::Sidebar.default_variant(),
            headers: Family::Headers.default_variant(),
            buttons: Family::Buttons.default_variant(),
            toggles: Family::Toggles.default_variant(),
            navcontrols: Family::NavControls.default_variant(),
            inputs: Family::Inputs.default_variant(),
            palette: Family::Palette.default_variant(),
            cards: Family::Cards.default_variant(),
            updates: Family::Updates.default_variant(),
            series_panel: Family::SeriesPanel.default_variant(),
            rows: Family::Rows.default_variant(),
            settings_card: Family::SettingsCard.default_variant(),
            bulk_undo: Family::BulkUndo.default_variant(),
            modals: Family::Modals.default_variant(),
            stats: Family::Stats.default_variant(),
            reader_empty: Family::ReaderEmpty.default_variant(),
            filters: Family::Filters.default_variant(),
            extensions: Family::Extensions.default_variant(),
            trackers: Family::Trackers.default_variant(),
            applock: Family::AppLock.default_variant(),
        }
    }
}

impl FamilyVariants {
    pub fn get(&self, family: Family) -> Variant {
        match family {
            Family::Tokens => self.tokens,
            Family::Chrome => self.chrome,
            Family::Sidebar => self.sidebar,
            Family::Headers => self.headers,
            Family::Buttons => self.buttons,
            Family::Toggles => self.toggles,
            Family::NavControls => self.navcontrols,
            Family::Inputs => self.inputs,
            Family::Palette => self.palette,
            Family::Cards => self.cards,
            Family::Updates => self.updates,
            Family::SeriesPanel => self.series_panel,
            Family::Rows => self.rows,
            Family::SettingsCard => self.settings_card,
            Family::BulkUndo => self.bulk_undo,
            Family::Modals => self.modals,
            Family::Stats => self.stats,
            Family::ReaderEmpty => self.reader_empty,
            Family::Filters => self.filters,
            Family::Extensions => self.extensions,
            Family::Trackers => self.trackers,
            Family::AppLock => self.applock,
        }
    }

    pub fn set(&mut self, family: Family, variant: Variant) {
        match family {
            Family::Tokens => self.tokens = variant,
            Family::Chrome => self.chrome = variant,
            Family::Sidebar => self.sidebar = variant,
            Family::Headers => self.headers = variant,
            Family::Buttons => self.buttons = variant,
            Family::Toggles => self.toggles = variant,
            Family::NavControls => self.navcontrols = variant,
            Family::Inputs => self.inputs = variant,
            Family::Palette => self.palette = variant,
            Family::Cards => self.cards = variant,
            Family::Updates => self.updates = variant,
            Family::SeriesPanel => self.series_panel = variant,
            Family::Rows => self.rows = variant,
            Family::SettingsCard => self.settings_card = variant,
            Family::BulkUndo => self.bulk_undo = variant,
            Family::Modals => self.modals = variant,
            Family::Stats => self.stats = variant,
            Family::ReaderEmpty => self.reader_empty = variant,
            Family::Filters => self.filters = variant,
            Family::Extensions => self.extensions = variant,
            Family::Trackers => self.trackers = variant,
            Family::AppLock => self.applock = variant,
        }
    }

    pub fn customized_count(&self) -> usize {
        Family::ALL
            .iter()
            .filter(|&&f| self.get(f) != f.default_variant())
            .count()
    }
}

/// Shape override for the primary hero CTA (`#5 D` `Crisp6px` default vs `#12 D` `FullPill`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HeroCtaShape {
    #[default]
    Crisp6px,
    FullPill,
}

impl HeroCtaShape {
    pub fn label(self) -> &'static str {
        match self {
            Self::Crisp6px => "Crisp 6px",
            Self::FullPill => "Full Pill",
        }
    }
}

/// Shape override for status & corner unread badges (`#1 D` `Crisp4px` default vs `FullPill`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BadgeShape {
    #[default]
    Crisp4px,
    FullPill,
}

impl BadgeShape {
    pub fn label(self) -> &'static str {
        match self {
            Self::Crisp4px => "Crisp 4px",
            Self::FullPill => "Full Pill",
        }
    }
}

/// Style for expanded sidebar count indicators (`#3 B` `SolidPill` default).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SidebarCounterStyle {
    #[default]
    SolidPill,
    QuietWash,
    Dot,
}

impl SidebarCounterStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::SolidPill => "Solid Pill",
            Self::QuietWash => "Quiet Wash",
            Self::Dot => "Dot Only",
        }
    }
}

/// Overall spacing & row density scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    Compact,
    #[default]
    Comfortable,
    Spacious,
}

impl Density {
    pub fn label(self) -> &'static str {
        match self {
            Self::Compact => "Compact",
            Self::Comfortable => "Comfortable",
            Self::Spacious => "Spacious",
        }
    }
}

/// Border style applied to the active sidebar row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SidebarActiveBorder {
    /// Neutral `theme::line()` border (`#3 B` under `V1`).
    NeutralLine,
    /// No outer border (translucent wash only).
    None,
    /// Translucent accent rim (only permitted under `SoftGlowRim`).
    SoftAccentRim,
}

/// Fine-grained customization overrides layered over the 22 family variants.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesignOverrides {
    pub radius_scale: f32,
    pub hero_cta_shape: HeroCtaShape,
    pub badge_shape: BadgeShape,
    pub sidebar_counter_style: SidebarCounterStyle,
    pub genre_exclude_strikethrough: bool,
    pub use_dial_picker: bool,
    pub density: Density,
    pub app_lock_stealth: bool,
    pub show_filter_summary: bool,
    pub reader_filmstrip_default: bool,
    /// Grayscale AA toggle (wired to runtime GPUI flag in L8.1.1; graceful fallback notice before then).
    pub grayscale_text: bool,
}

impl Default for DesignOverrides {
    fn default() -> Self {
        Self {
            radius_scale: 1.0,
            hero_cta_shape: HeroCtaShape::Crisp6px,
            badge_shape: BadgeShape::Crisp4px,
            sidebar_counter_style: SidebarCounterStyle::SolidPill,
            genre_exclude_strikethrough: true,
            use_dial_picker: false,
            density: Density::Comfortable,
            app_lock_stealth: false,
            show_filter_summary: true,
            reader_filmstrip_default: false,
            grayscale_text: false,
        }
    }
}

impl DesignOverrides {
    pub fn customized_count(&self) -> usize {
        let def = Self::default();
        let mut n = 0;
        if (self.radius_scale - def.radius_scale).abs() > 1e-4 {
            n += 1;
        }
        n += usize::from(self.hero_cta_shape != def.hero_cta_shape);
        n += usize::from(self.badge_shape != def.badge_shape);
        n += usize::from(self.sidebar_counter_style != def.sidebar_counter_style);
        n += usize::from(self.genre_exclude_strikethrough != def.genre_exclude_strikethrough);
        n += usize::from(self.use_dial_picker != def.use_dial_picker);
        n += usize::from(self.density != def.density);
        n += usize::from(self.app_lock_stealth != def.app_lock_stealth);
        n += usize::from(self.show_filter_summary != def.show_filter_summary);
        n += usize::from(self.reader_filmstrip_default != def.reader_filmstrip_default);
        n += usize::from(self.grayscale_text != def.grayscale_text);
        n
    }
}

/// Persisted user design specification (versioned JSON inside `Prefs::design_spec_json`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesignSpec {
    pub version: u32,
    pub preset_id: String,
    pub edge_style: EdgeStyle,
    pub families: FamilyVariants,
    pub overrides: DesignOverrides,
}

impl Default for DesignSpec {
    /// Exact §4D `KuroYomi Default` (`V1` Pure Tinted Wash, `03 sidebar = B`, `06 toggles = A`,
    /// all other 20 families = `D`, unified 5-tier radii, neutral borders).
    fn default() -> Self {
        Self {
            version: SCHEMA_VERSION,
            preset_id: DEFAULT_PRESET_ID.to_string(),
            edge_style: EdgeStyle::PureWash,
            families: FamilyVariants::default(),
            overrides: DesignOverrides::default(),
        }
    }
}

impl DesignSpec {
    pub fn customized_count(&self) -> usize {
        let edge_diff = usize::from(self.edge_style != EdgeStyle::PureWash);
        edge_diff + self.families.customized_count() + self.overrides.customized_count()
    }

    /// Resolves this specification into concrete, conflict-free rendering parameters implementing
    /// all 9 §4D Conflict Resolution Rules.
    pub fn resolve(&self) -> ResolvedDesign {
        let mut notes = Vec::new();
        let raw_scale = self.overrides.radius_scale;
        let radius_scale = if raw_scale.is_finite() {
            let clamped = raw_scale.clamp(MIN_RADIUS_SCALE, MAX_RADIUS_SCALE);
            if (clamped - raw_scale).abs() > 1e-4 {
                notes.push(format!(
                    "Clamped radius_scale from {raw_scale} to {clamped}."
                ));
            }
            normalize_radius_scale(clamped)
        } else {
            notes.push("Replaced non-finite radius_scale with 1.0.".to_string());
            1.0
        };

        let radii = Radii {
            badge: R_BADGE_BASE * radius_scale,
            btn: R_BTN_BASE * radius_scale,
            ctrl: R_CTRL_BASE * radius_scale,
            card: R_CARD_BASE * radius_scale,
            pill: if radius_scale == 0.0 { 0.0 } else { R_PILL_BASE },
        };

        // Edge-style ring & hairline guard (§4D Edge Rule + Rules 2 & 6).
        // Only V5 SoftGlowRim permits translucent capped accent outer rings; V1–V4 and V6 stay neutral.
        let (allows_colored_outer_ring, max_accent_border_alpha, overlay_uses_neutral_rim) =
            match self.edge_style {
                EdgeStyle::PureWash => (false, 0.0, true),
                EdgeStyle::NeutralHairline => (false, 0.0, true),
                EdgeStyle::SolidFill => (false, 0.0, true),
                EdgeStyle::ElevatedDot => (false, 0.0, true),
                EdgeStyle::SoftGlowRim => (true, SOFT_GLOW_MAX_ALPHA, false),
                EdgeStyle::TopSpecular => (false, 0.0, true),
            };

        // Rule 2: `#3 B` Outlined Active Pill uses neutral `theme::line()` under V1/V2/V4/V6,
        // no outer border under V3 SolidFill, and capped accent rim under V5 SoftGlowRim.
        let sidebar_active_border = match (self.families.sidebar, self.edge_style) {
            (Variant::B, EdgeStyle::SolidFill) => SidebarActiveBorder::None,
            (Variant::B, EdgeStyle::SoftGlowRim) => SidebarActiveBorder::SoftAccentRim,
            (Variant::B, _) => SidebarActiveBorder::NeutralLine,
            _ => SidebarActiveBorder::None,
        };

        // Rule 3: `#5 D` Crisp6px hero CTA default; `FullPill` stays opt-in.
        let hero_cta_radius = match self.overrides.hero_cta_shape {
            HeroCtaShape::Crisp6px => radii.btn,
            HeroCtaShape::FullPill => {
                if self.families.buttons == Variant::D {
                    notes.push(
                        "Hero CTA uses FullPill override while standard buttons stay Crisp 6px."
                            .to_string(),
                    );
                }
                radii.pill
            }
        };

        // Rule 4: Straight 2px single-edge indicator lines only on scope tab / row rail / Settings jump / `inputs C` (suppressed in V1).
        // In the Design Lab, `inputs` variant `C` is "Minimal Surface + Bottom Accent"; all others have no bottom line.
        let input_bottom_accent_line = if self.families.inputs != Variant::C {
            false
        } else if self.edge_style == EdgeStyle::PureWash {
            notes.push(
                "Suppressed colored input bottom line to honor V1 Pure Tinted Wash.".to_string(),
            );
            false
        } else {
            true
        };
        let scope_tab_bottom_bar =
            matches!(self.families.navcontrols, Variant::Current | Variant::B | Variant::D);
        let row_status_rail = matches!(self.families.rows, Variant::C | Variant::D);
        let settings_jump_bar = matches!(self.families.settings_card, Variant::A | Variant::D);

        // Rule 5: `#12 D` preserves core 440px Series Detail Panel & Hero intact;
        // `Variant::B` expands continuously to full width as a sheet view.
        let series_panel_base_width = SERIES_PANEL_BASE_WIDTH;
        let series_panel_supports_resize = matches!(self.families.series_panel, Variant::A | Variant::D);
        let series_panel_supports_expand = self.families.series_panel == Variant::D;
        let series_panel_always_expanded = self.families.series_panel == Variant::B;

        // Rule 7: Status & corner unread badges follow `badge_shape` (default 4px);
        // inline numeric count pills stay `R_PILL` (unless radius_scale == 0).
        let status_badge_radius = match self.overrides.badge_shape {
            BadgeShape::Crisp4px => radii.badge,
            BadgeShape::FullPill => {
                if self.families.tokens == Variant::D {
                    notes.push(
                        "Status and corner badges use FullPill override instead of Crisp 4px."
                            .to_string(),
                    );
                }
                radii.pill
            }
        };
        let corner_unread_radius = status_badge_radius;
        let inline_count_pill_radius = radii.pill;

        // Rule 8: Branded `玄` App Lock default; `app_lock_stealth` or `#22 C` hides branding & counts.
        let stealth_from_family = self.families.applock == Variant::C;
        if stealth_from_family && !self.overrides.app_lock_stealth {
            notes.push(
                "App Lock variant C enables stealth mode (hides branding and library counts)."
                    .to_string(),
            );
        }
        let lock_stealth = self.overrides.app_lock_stealth || stealth_from_family;

        // Rule 9: Quick toolbar chips never strike through; drawer genre chips honor override.
        let quick_filter_exclude_strikethrough = false;
        let drawer_genre_exclude_strikethrough = self.overrides.genre_exclude_strikethrough;
        let drawer_genre_include_solid = matches!(self.families.filters, Variant::A | Variant::B | Variant::D);

        let (density_pad_scale, row_height_px, sidebar_width_wide) = match self.overrides.density {
            Density::Compact => (0.85, 30.0, 208.0),
            Density::Comfortable => (1.0, 36.0, 232.0),
            Density::Spacious => (1.15, 42.0, 248.0),
        };

        let sidebar_row_height_px = match (self.families.sidebar, self.overrides.density) {
            (Variant::C, _) | (_, Density::Compact) => 28.0,
            (Variant::D, Density::Comfortable) => 30.0,
            (_, Density::Spacious) => 36.0,
            _ => 32.0,
        };

        let titlebar_height_px = match self.families.chrome {
            Variant::B => 36.0,
            Variant::C | Variant::D => 28.0,
            _ => 32.0,
        };
        let scrollbar_idle_px = if matches!(self.families.chrome, Variant::A | Variant::D) {
            4.0
        } else {
            5.0
        };

        ResolvedDesign {
            edge_style: self.edge_style,
            families: self.families.clone(),
            overrides: self.overrides.clone(),
            radius_scale,
            radii,
            allows_colored_outer_ring,
            max_accent_border_alpha,
            overlay_uses_neutral_rim,
            sidebar_active_border,
            sidebar_collapsed_uses_dot: true,
            hero_cta_radius,
            status_badge_radius,
            corner_unread_radius,
            inline_count_pill_radius,
            input_bottom_accent_line,
            scope_tab_bottom_bar,
            row_status_rail,
            settings_jump_bar,
            series_panel_base_width,
            series_panel_supports_resize,
            series_panel_supports_expand,
            series_panel_always_expanded,
            lock_show_brand: !lock_stealth,
            lock_show_counts: !lock_stealth,
            quick_filter_exclude_strikethrough,
            drawer_genre_exclude_strikethrough,
            drawer_genre_include_solid,
            density_pad_scale,
            row_height_px,
            sidebar_row_height_px,
            sidebar_width_wide,
            sidebar_width_rail: SIDEBAR_RAIL_WIDTH,
            titlebar_height_px,
            scrollbar_idle_px,
            scrollbar_hover_px: 8.0,
            min_text_contrast: MIN_TEXT_CONTRAST,
            min_ui_contrast: MIN_UI_CONTRAST,
            customized_count: self.customized_count(),
            notes,
        }
    }
}

/// Scaled 5-tier radius tokens (`badge <= btn <= ctrl <= card <= pill`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Radii {
    pub badge: f32,
    pub btn: f32,
    pub ctrl: f32,
    pub card: f32,
    pub pill: f32,
}

/// Conflict-resolved immutable snapshot consumed by `ui.rs` and screen renderers.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedDesign {
    pub edge_style: EdgeStyle,
    pub families: FamilyVariants,
    pub overrides: DesignOverrides,
    pub radius_scale: f32,
    pub radii: Radii,
    pub allows_colored_outer_ring: bool,
    pub max_accent_border_alpha: f32,
    pub overlay_uses_neutral_rim: bool,
    pub sidebar_active_border: SidebarActiveBorder,
    pub sidebar_collapsed_uses_dot: bool,
    pub hero_cta_radius: f32,
    pub status_badge_radius: f32,
    pub corner_unread_radius: f32,
    pub inline_count_pill_radius: f32,
    pub input_bottom_accent_line: bool,
    pub scope_tab_bottom_bar: bool,
    pub row_status_rail: bool,
    pub settings_jump_bar: bool,
    pub series_panel_base_width: f32,
    pub series_panel_supports_resize: bool,
    pub series_panel_supports_expand: bool,
    pub series_panel_always_expanded: bool,
    pub lock_show_brand: bool,
    pub lock_show_counts: bool,
    pub quick_filter_exclude_strikethrough: bool,
    pub drawer_genre_exclude_strikethrough: bool,
    pub drawer_genre_include_solid: bool,
    pub density_pad_scale: f32,
    pub row_height_px: f32,
    pub sidebar_row_height_px: f32,
    pub sidebar_width_wide: f32,
    pub sidebar_width_rail: f32,
    pub titlebar_height_px: f32,
    pub scrollbar_idle_px: f32,
    pub scrollbar_hover_px: f32,
    pub min_text_contrast: f32,
    pub min_ui_contrast: f32,
    pub customized_count: usize,
    pub notes: Vec<String>,
}

/// Coherent runtime snapshot holder (no torn reads between `spec` and `resolved`).
#[derive(Clone, Debug)]
struct DesignState {
    spec: Arc<DesignSpec>,
    resolved: Arc<ResolvedDesign>,
    last_raw: Option<String>,
    last_error: Option<String>,
    last_fatal: bool,
}

impl Default for DesignState {
    fn default() -> Self {
        let spec = DesignSpec::default();
        let resolved = spec.resolve();
        Self {
            spec: Arc::new(spec),
            resolved: Arc::new(resolved),
            last_raw: None,
            last_error: None,
            last_fatal: false,
        }
    }
}

impl DesignState {
    fn current(&self) -> Arc<DesignSpec> {
        Arc::clone(&self.spec)
    }

    fn resolved(&self) -> Arc<ResolvedDesign> {
        Arc::clone(&self.resolved)
    }

    fn last_error(&self) -> Option<String> {
        self.last_error.clone()
    }

    fn set_spec_with_raw(&mut self, mut spec: DesignSpec, raw: Option<String>) {
        spec.version = SCHEMA_VERSION;
        spec.preset_id = sanitize_preset_id(&spec.preset_id);
        spec.overrides.radius_scale = normalize_radius_scale(spec.overrides.radius_scale);
        let resolved = spec.resolve();
        self.spec = Arc::new(spec);
        self.resolved = Arc::new(resolved);
        self.last_raw = raw;
        self.last_error = None;
        self.last_fatal = false;
    }

    fn configure(&mut self, json: &str) -> Result<Vec<String>, String> {
        let trimmed = json.trim();
        if trimmed.is_empty() {
            if self.last_raw.as_deref() == Some("") && !self.last_fatal {
                return Ok(Vec::new());
            }
            let spec = DesignSpec::default();
            let resolved = spec.resolve();
            self.spec = Arc::new(spec);
            self.resolved = Arc::new(resolved);
            self.last_raw = Some(String::new());
            self.last_error = None;
            self.last_fatal = false;
            return Ok(Vec::new());
        }
        if self.last_raw.as_deref() == Some(trimmed) && !self.last_fatal {
            return Ok(Vec::new());
        }
        match from_json_lenient(trimmed) {
            Ok((spec, warnings)) => {
                let resolved = spec.resolve();
                self.spec = Arc::new(spec);
                self.resolved = Arc::new(resolved);
                self.last_raw = Some(trimmed.to_string());
                self.last_fatal = false;
                self.last_error = if warnings.is_empty() {
                    None
                } else {
                    let msg = warnings.join(" ");
                    tracing::warn!(target: "design", "{msg}");
                    Some(msg)
                };
                Ok(warnings)
            }
            Err(err) => {
                let msg = format!("Could not load design spec JSON: {err}");
                tracing::warn!(target: "design", "{msg}");
                self.last_raw = None;
                self.last_fatal = true;
                self.last_error = Some(msg.clone());
                Err(msg)
            }
        }
    }
}

static STATE: LazyLock<RwLock<DesignState>> = LazyLock::new(|| RwLock::new(DesignState::default()));

/// Returns the active immutable `DesignSpec` snapshot.
pub fn current() -> Arc<DesignSpec> {
    STATE.read().unwrap_or_else(|e| e.into_inner()).current()
}

/// Returns the active conflict-resolved `ResolvedDesign` snapshot.
pub fn resolved() -> Arc<ResolvedDesign> {
    STATE.read().unwrap_or_else(|e| e.into_inner()).resolved()
}

/// Returns the last parse or validation error/warning message, if any.
pub fn last_error() -> Option<String> {
    STATE.read().unwrap_or_else(|e| e.into_inner()).last_error()
}

/// Returns `true` when the last `configure()` call failed fatally (preserving previous valid state).
pub fn last_fatal() -> bool {
    STATE.read().unwrap_or_else(|e| e.into_inner()).last_fatal
}

/// Replaces the active design specification immediately and clears `last_error`.
pub fn set_spec(spec: DesignSpec) {
    STATE.write().unwrap_or_else(|e| e.into_inner()).set_spec_with_raw(spec, None);
}

/// Replaces the active design specification and caches its serialized JSON so subsequent
/// `configure(&raw)` calls hit the cache without re-parsing or re-resolving.
pub fn set_spec_with_raw(spec: DesignSpec, raw: String) {
    let cached = Some(raw.trim().to_string());
    STATE
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .set_spec_with_raw(spec, cached);
}

/// Resets the active design specification to §4D `KuroYomi Default`.
pub fn reset_to_default() -> DesignSpec {
    let spec = DesignSpec::default();
    set_spec(spec.clone());
    spec
}

/// Parses and installs `json`. On empty input, installs `DesignSpec::default()`.
/// On corrupt JSON or unsupported schema version, preserves the previous valid snapshot.
pub fn configure(json: &str) -> Result<Vec<String>, String> {
    STATE.write().unwrap_or_else(|e| e.into_inner()).configure(json)
}

/// Encodes a `DesignSpec` as pretty JSON with current `SCHEMA_VERSION`.
pub fn to_json(spec: &DesignSpec) -> String {
    let mut normalized = spec.clone();
    normalized.version = SCHEMA_VERSION;
    normalized.preset_id = sanitize_preset_id(&normalized.preset_id);
    normalized.overrides.radius_scale = normalize_radius_scale(normalized.overrides.radius_scale);
    serde_json::to_string_pretty(&normalized).unwrap_or_default()
}

/// Exports the active design spec as pretty JSON.
pub fn export_current_json() -> String {
    to_json(&current())
}

/// Validates JSON pasted/imported by the user (rejects empty, corrupt, non-object, or unsupported version).
pub fn validate_import_json(json: &str) -> Result<(DesignSpec, Vec<String>), String> {
    if json.trim().is_empty() {
        return Err("Design JSON is empty.".to_string());
    }
    from_json_lenient(json)
}

pub(crate) fn normalize_radius_scale(raw: f32) -> f32 {
    if !raw.is_finite() {
        return 1.0;
    }
    let clamped = raw.clamp(MIN_RADIUS_SCALE, MAX_RADIUS_SCALE);
    for stop in [0.0f32, 0.5, 0.75, 1.0, 1.25, 1.5] {
        if (clamped - stop).abs() <= 1e-4 {
            return stop;
        }
    }
    clamped
}

pub(crate) fn sanitize_preset_id(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 || trimmed.chars().any(char::is_control) {
        return DEFAULT_PRESET_ID.to_string();
    }
    trimmed.to_string()
}

fn parse_enum_field<T: serde::de::DeserializeOwned>(
    obj: &Map<String, Value>,
    key: &str,
    default: T,
    warnings: &mut Vec<String>,
) -> T {
    let Some(val) = obj.get(key) else {
        return default;
    };
    match serde_json::from_value::<T>(val.clone()) {
        Ok(parsed) => parsed,
        Err(_) => {
            warnings.push(format!("Unknown value for '{key}'; using default."));
            default
        }
    }
}

fn parse_bool_field(
    obj: &Map<String, Value>,
    key: &str,
    default: bool,
    warnings: &mut Vec<String>,
) -> bool {
    let Some(val) = obj.get(key) else {
        return default;
    };
    match val.as_bool() {
        Some(b) => b,
        None => {
            warnings.push(format!("Expected boolean for '{key}'; using default."));
            default
        }
    }
}

fn parse_f32_field(
    obj: &Map<String, Value>,
    key: &str,
    default: f32,
    min: f32,
    max: f32,
    warnings: &mut Vec<String>,
) -> f32 {
    let Some(val) = obj.get(key) else {
        return default;
    };
    match val.as_f64() {
        Some(n) if n.is_finite() => {
            let f = n as f32;
            if !f.is_finite() {
                warnings.push(format!("Invalid number for '{key}'; using default."));
                return default;
            }
            let clamped = f.clamp(min, max);
            if (clamped - f).abs() > 1e-4 {
                warnings.push(format!("Clamped '{key}' from {f} to {clamped}."));
            }
            clamped
        }
        _ => {
            warnings.push(format!("Invalid number for '{key}'; using default."));
            default
        }
    }
}

/// Parses a JSON design specification leniently:
/// - Rejects invalid JSON, non-object top-level values, and unsupported `version` (`0` or `> SCHEMA_VERSION`).
/// - Preserves valid fields when sibling fields have unknown enum variants or wrong types.
/// - Ignores unknown keys cleanly while reporting them in the returned warnings vector.
pub fn from_json_lenient(json: &str) -> Result<(DesignSpec, Vec<String>), String> {
    let value: Value = serde_json::from_str(json).map_err(|e| format!("Invalid JSON: {e}"))?;
    let Some(root) = value.as_object() else {
        return Err("Design JSON must be an object.".to_string());
    };

    let mut warnings = Vec::new();
    let version = match root.get("version") {
        None => SCHEMA_VERSION,
        Some(v) => match v.as_u64() {
            Some(n) if (1..=SCHEMA_VERSION as u64).contains(&n) => n as u32,
            Some(n) => {
                return Err(format!(
                    "Unsupported design spec version {n} (expected 1..={SCHEMA_VERSION})."
                ));
            }
            None => return Err("Design spec 'version' must be a positive integer.".to_string()),
        },
    };

    for k in root.keys() {
        if !matches!(k.as_str(), "version" | "preset_id" | "edge_style" | "families" | "overrides")
        {
            warnings.push(format!("Ignored unknown design key '{k}'."));
        }
    }

    let mut spec = DesignSpec {
        version,
        ..DesignSpec::default()
    };

    if let Some(v) = root.get("preset_id") {
        match v.as_str() {
            Some(s) => spec.preset_id = sanitize_preset_id(s),
            None => warnings.push("Invalid 'preset_id'; using default.".to_string()),
        }
    }

    if let Some(v) = root.get("edge_style") {
        let parsed = v
            .as_str()
            .and_then(|s| match s.trim().to_ascii_lowercase().as_str() {
                "v1" | "pure_wash" => Some(EdgeStyle::PureWash),
                "v2" | "neutral_hairline" => Some(EdgeStyle::NeutralHairline),
                "v3" | "solid_fill" => Some(EdgeStyle::SolidFill),
                "v4" | "elevated_dot" => Some(EdgeStyle::ElevatedDot),
                "v5" | "soft_glow_rim" => Some(EdgeStyle::SoftGlowRim),
                "v6" | "top_specular" => Some(EdgeStyle::TopSpecular),
                _ => None,
            })
            .or_else(|| serde_json::from_value::<EdgeStyle>(v.clone()).ok());
        match parsed {
            Some(style) => spec.edge_style = style,
            None => warnings.push("Unknown 'edge_style'; using default V1 Pure Tinted Wash.".to_string()),
        }
    }

    if let Some(fams_val) = root.get("families") {
        match fams_val.as_object() {
            Some(fams_obj) => {
                for k in fams_obj.keys() {
                    if !Family::ALL.iter().any(|f| f.key() == k.as_str()) {
                        warnings.push(format!("Ignored unknown family '{k}'."));
                    }
                }
                for &fam in &Family::ALL {
                    let key = fam.key();
                    if let Some(val) = fams_obj.get(key) {
                        let parsed = val
                            .as_str()
                            .and_then(|s| match s.trim().to_ascii_lowercase().as_str() {
                                "current" => Some(Variant::Current),
                                "a" => Some(Variant::A),
                                "b" => Some(Variant::B),
                                "c" => Some(Variant::C),
                                "d" => Some(Variant::D),
                                _ => None,
                            })
                            .or_else(|| serde_json::from_value::<Variant>(val.clone()).ok());
                        match parsed {
                            Some(v) => spec.families.set(fam, v),
                            None => warnings.push(format!(
                                "Unknown variant for family '{key}'; using default."
                            )),
                        }
                    }
                }
            }
            None => warnings.push("Expected object for 'families'; using defaults.".to_string()),
        }
    }

    if let Some(ov_val) = root.get("overrides") {
        match ov_val.as_object() {
            Some(ov_obj) => {
                for k in ov_obj.keys() {
                    if !matches!(
                        k.as_str(),
                        "radius_scale"
                            | "hero_cta_shape"
                            | "badge_shape"
                            | "sidebar_counter_style"
                            | "genre_exclude_strikethrough"
                            | "use_dial_picker"
                            | "density"
                            | "app_lock_stealth"
                            | "show_filter_summary"
                            | "reader_filmstrip_default"
                            | "grayscale_text"
                    ) {
                        warnings.push(format!("Ignored unknown override '{k}'."));
                    }
                }
                let def = DesignOverrides::default();
                spec.overrides.radius_scale = parse_f32_field(
                    ov_obj,
                    "radius_scale",
                    def.radius_scale,
                    MIN_RADIUS_SCALE,
                    MAX_RADIUS_SCALE,
                    &mut warnings,
                );
                spec.overrides.hero_cta_shape =
                    parse_enum_field(ov_obj, "hero_cta_shape", def.hero_cta_shape, &mut warnings);
                spec.overrides.badge_shape =
                    parse_enum_field(ov_obj, "badge_shape", def.badge_shape, &mut warnings);
                spec.overrides.sidebar_counter_style = parse_enum_field(
                    ov_obj,
                    "sidebar_counter_style",
                    def.sidebar_counter_style,
                    &mut warnings,
                );
                spec.overrides.genre_exclude_strikethrough = parse_bool_field(
                    ov_obj,
                    "genre_exclude_strikethrough",
                    def.genre_exclude_strikethrough,
                    &mut warnings,
                );
                spec.overrides.use_dial_picker = parse_bool_field(
                    ov_obj,
                    "use_dial_picker",
                    def.use_dial_picker,
                    &mut warnings,
                );
                spec.overrides.density =
                    parse_enum_field(ov_obj, "density", def.density, &mut warnings);
                spec.overrides.app_lock_stealth = parse_bool_field(
                    ov_obj,
                    "app_lock_stealth",
                    def.app_lock_stealth,
                    &mut warnings,
                );
                spec.overrides.show_filter_summary = parse_bool_field(
                    ov_obj,
                    "show_filter_summary",
                    def.show_filter_summary,
                    &mut warnings,
                );
                spec.overrides.reader_filmstrip_default = parse_bool_field(
                    ov_obj,
                    "reader_filmstrip_default",
                    def.reader_filmstrip_default,
                    &mut warnings,
                );
                spec.overrides.grayscale_text = parse_bool_field(
                    ov_obj,
                    "grayscale_text",
                    def.grayscale_text,
                    &mut warnings,
                );
            }
            None => warnings.push("Expected object for 'overrides'; using defaults.".to_string()),
        }
    }

    Ok((spec, warnings))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_spec_matches_locked_4d_kuroyomi_default() {
        let spec = DesignSpec::default();
        assert_eq!(spec.version, SCHEMA_VERSION);
        assert_eq!(spec.preset_id, DEFAULT_PRESET_ID);
        assert_eq!(spec.edge_style, EdgeStyle::PureWash);
        assert_eq!(spec.customized_count(), 0);
        assert_eq!(spec.families.sidebar, Variant::B);
        assert_eq!(spec.families.toggles, Variant::A);
        let mut keys = std::collections::HashSet::new();
        for (idx, &f) in Family::ALL.iter().enumerate() {
            assert_eq!(f.num() as usize, idx + 1, "family {} numbering mismatch", f.key());
            assert!(keys.insert(f.key()), "duplicate family key {}", f.key());
            if f == Family::Sidebar {
                assert_eq!(spec.families.get(f), Variant::B);
            } else if f == Family::Toggles {
                assert_eq!(spec.families.get(f), Variant::A);
            } else {
                assert_eq!(spec.families.get(f), Variant::D, "family {}", f.key());
            }
        }
        let r = spec.resolve();
        assert_eq!(r.radii.badge, 4.0);
        assert_eq!(r.radii.btn, 6.0);
        assert_eq!(r.radii.ctrl, 8.0);
        assert_eq!(r.radii.card, 12.0);
        assert_eq!(r.radii.pill, 999.0);
        assert!(!r.allows_colored_outer_ring);
        assert_eq!(r.max_accent_border_alpha, 0.0);
        assert!(r.overlay_uses_neutral_rim);
        assert_eq!(r.sidebar_active_border, SidebarActiveBorder::NeutralLine);
        assert!(r.sidebar_collapsed_uses_dot);
        assert_eq!(r.hero_cta_radius, 6.0);
        assert_eq!(r.status_badge_radius, 4.0);
        assert_eq!(r.corner_unread_radius, 4.0);
        assert_eq!(r.inline_count_pill_radius, 999.0);
        assert!(!r.input_bottom_accent_line);
        assert!(r.scope_tab_bottom_bar);
        assert!(r.row_status_rail);
        assert!(r.settings_jump_bar);
        assert_eq!(r.series_panel_base_width, 440.0);
        assert!(r.series_panel_supports_resize);
        assert!(r.series_panel_supports_expand);
        assert!(r.lock_show_brand);
        assert!(r.lock_show_counts);
        assert!(!r.quick_filter_exclude_strikethrough);
        assert!(r.drawer_genre_exclude_strikethrough);
        assert!(r.drawer_genre_include_solid);
        assert_eq!(r.titlebar_height_px, 28.0);
        assert_eq!(r.scrollbar_idle_px, 4.0);
        assert_eq!(r.sidebar_row_height_px, 32.0);
        assert_eq!(r.sidebar_width_wide, 232.0);
        assert!(r.notes.is_empty());
    }

    #[test]
    fn json_round_trip_preserves_all_fields() {
        let mut spec = DesignSpec {
            preset_id: "custom_test".into(),
            edge_style: EdgeStyle::ElevatedDot,
            ..Default::default()
        };
        for &f in &Family::ALL {
            spec.families.set(f, Variant::ALL[(f.num() as usize) % Variant::ALL.len()]);
        }
        spec.overrides = DesignOverrides {
            radius_scale: 1.25,
            hero_cta_shape: HeroCtaShape::FullPill,
            badge_shape: BadgeShape::FullPill,
            sidebar_counter_style: SidebarCounterStyle::QuietWash,
            genre_exclude_strikethrough: false,
            use_dial_picker: true,
            density: Density::Compact,
            app_lock_stealth: true,
            show_filter_summary: false,
            reader_filmstrip_default: true,
            grayscale_text: true,
        };
        let encoded = to_json(&spec);
        let (decoded, warnings) = from_json_lenient(&encoded).unwrap();
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        assert_eq!(decoded, spec);
        assert!(decoded.customized_count() > 0);
    }

    #[test]
    fn unknown_keys_and_invalid_enum_values_fall_back_safely() {
        let raw = r#"{
            "version": 1,
            "future_top_key": true,
            "edge_style": "V99_hologram",
            "families": {
                "sidebar": "C",
                "toggles": "future_variant_e",
                "cards": "a",
                "imaginary_family": "B"
            },
            "overrides": {
                "radius_scale": 9.0,
                "hero_cta_shape": "octagon",
                "badge_shape": "full_pill",
                "density": 42,
                "app_lock_stealth": "yes",
                "unknown_override": "abc"
            }
        }"#;
        let (spec, warnings) = from_json_lenient(raw).unwrap();
        assert_eq!(spec.edge_style, EdgeStyle::PureWash, "unknown edge_style falls back to V1");
        assert_eq!(spec.families.sidebar, Variant::C, "valid sibling family preserved");
        assert_eq!(spec.families.cards, Variant::A, "case-insensitive variant alias accepted");
        assert_eq!(spec.families.toggles, Variant::A, "invalid variant falls back to default");
        assert_eq!(spec.overrides.radius_scale, MAX_RADIUS_SCALE, "radius_scale clamped");
        assert_eq!(spec.overrides.hero_cta_shape, HeroCtaShape::Crisp6px);
        assert_eq!(spec.overrides.badge_shape, BadgeShape::FullPill, "valid sibling override preserved");
        assert_eq!(spec.overrides.density, Density::Comfortable);
        assert!(!spec.overrides.app_lock_stealth);
        assert!(!warnings.is_empty());

        // Short V1..V6 aliases also deserialize cleanly.
        for (code, expected) in [
            ("V1", EdgeStyle::PureWash),
            ("V2", EdgeStyle::NeutralHairline),
            ("V3", EdgeStyle::SolidFill),
            ("V4", EdgeStyle::ElevatedDot),
            ("V5", EdgeStyle::SoftGlowRim),
            ("V6", EdgeStyle::TopSpecular),
        ] {
            let (s, w) = from_json_lenient(&format!(r#"{{"edge_style":"{code}"}}"#)).unwrap();
            assert_eq!(s.edge_style, expected);
            assert!(w.is_empty());
        }
    }

    #[test]
    fn state_preserves_previous_valid_snapshot_on_corrupt_json_or_bad_version() {
        let mut state = DesignState::default();
        let custom = DesignSpec {
            edge_style: EdgeStyle::NeutralHairline,
            families: FamilyVariants {
                sidebar: Variant::A,
                ..Default::default()
            },
            overrides: DesignOverrides {
                density: Density::Spacious,
                ..Default::default()
            },
            ..Default::default()
        };
        let encoded = to_json(&custom);
        assert!(state.configure(&encoded).unwrap().is_empty());
        assert_eq!(state.current().edge_style, EdgeStyle::NeutralHairline);
        assert_eq!(state.resolved().sidebar_width_wide, 248.0);

        for bad in ["{not valid json", "[]", r#"{"version":0}"#, r#"{"version":99}"#] {
            assert!(state.configure(bad).is_err(), "expected error for {bad}");
            assert_eq!(state.current().edge_style, EdgeStyle::NeutralHairline, "previous snapshot kept");
            assert_eq!(state.current().families.sidebar, Variant::A);
            assert!(state.last_error().is_some());
        }

        // Re-applying the previous valid JSON clears last_error rather than hitting a stale cache.
        assert!(state.configure(&encoded).unwrap().is_empty());
        assert!(state.last_error().is_none());

        // Empty string resets to default cleanly and clears last_error.
        assert!(state.configure("   ").unwrap().is_empty());
        assert_eq!(*state.current(), DesignSpec::default());
        assert!(state.last_error().is_none());

        // validate_import_json rejects empty input as well.
        assert!(validate_import_json("  ").is_err());
    }

    #[test]
    fn set_spec_and_json_parser_normalize_radius_scale_and_reject_overflow() {
        let mut state = DesignState::default();
        let mut spec = DesignSpec::default();
        spec.overrides.radius_scale = 9.0;
        state.set_spec_with_raw(spec, None);
        assert_eq!(state.current().overrides.radius_scale, 1.5);
        assert_eq!(state.resolved().radius_scale, 1.5);

        let mut near_zero = DesignSpec::default();
        near_zero.overrides.radius_scale = 0.00005;
        state.set_spec_with_raw(near_zero, None);
        assert_eq!(state.current().overrides.radius_scale, 0.0);
        assert_eq!(state.resolved().radii.pill, 0.0);
        assert_eq!(normalize_radius_scale(f32::NAN), 1.0);
        assert_eq!(normalize_radius_scale(1.00005), 1.0);

        let (parsed, warnings) =
            from_json_lenient(r#"{"overrides":{"radius_scale":1e300}}"#).unwrap();
        assert_eq!(parsed.overrides.radius_scale, 1.0);
        assert!(
            warnings.iter().any(|w| w.contains("Invalid number")),
            "expected invalid-number warning for f32 overflow, got {warnings:?}"
        );
        assert!(!state.last_fatal);
        assert!(state.configure("{bad").is_err());
        assert!(state.last_fatal);
    }

    #[test]
    fn resolve_enforces_all_nine_conflict_resolution_rules() {
        // Rule 1: 5-tier monotonic scaling + non-finite fallback + scale=0 square corners.
        let mut s = DesignSpec::default();
        s.overrides.radius_scale = f32::NAN;
        let r = s.resolve();
        assert_eq!(r.radius_scale, 1.0);
        assert!(r.radii.badge <= r.radii.btn && r.radii.btn <= r.radii.ctrl && r.radii.ctrl <= r.radii.card && r.radii.card <= r.radii.pill);
        assert!(!r.notes.is_empty());

        s.overrides.radius_scale = 0.0;
        let sq = s.resolve();
        assert_eq!((sq.radii.badge, sq.radii.btn, sq.radii.ctrl, sq.radii.card, sq.radii.pill), (0.0, 0.0, 0.0, 0.0, 0.0));
        assert_eq!(sq.inline_count_pill_radius, 0.0);

        // Rule 2 & 6: V1, V2, V4, V6 keep neutral rims and zero colored outer rings; V3 drops outer border.
        for style in [
            EdgeStyle::PureWash,
            EdgeStyle::NeutralHairline,
            EdgeStyle::ElevatedDot,
            EdgeStyle::TopSpecular,
        ] {
            let st = DesignSpec {
                edge_style: style,
                ..Default::default()
            };
            let rs = st.resolve();
            assert!(!rs.allows_colored_outer_ring);
            assert_eq!(rs.max_accent_border_alpha, 0.0);
            assert!(rs.overlay_uses_neutral_rim);
            assert_eq!(rs.sidebar_active_border, SidebarActiveBorder::NeutralLine);
        }
        let v3 = DesignSpec {
            edge_style: EdgeStyle::SolidFill,
            ..Default::default()
        }
        .resolve();
        assert!(!v3.allows_colored_outer_ring);
        assert!(v3.overlay_uses_neutral_rim);
        assert_eq!(v3.sidebar_active_border, SidebarActiveBorder::None);
        // V5 SoftGlowRim caps translucent accent border alpha (never opaque).
        let v5 = DesignSpec {
            edge_style: EdgeStyle::SoftGlowRim,
            ..Default::default()
        }
        .resolve();
        assert!(v5.allows_colored_outer_ring);
        assert!(v5.max_accent_border_alpha > 0.0 && v5.max_accent_border_alpha < 0.5);
        assert_eq!(v5.sidebar_active_border, SidebarActiveBorder::SoftAccentRim);

        // Rule 3: Hero CTA FullPill override emits note when buttons stay D.
        let mut s3 = DesignSpec::default();
        s3.overrides.hero_cta_shape = HeroCtaShape::FullPill;
        let r3 = s3.resolve();
        assert_eq!(r3.hero_cta_radius, 999.0);
        assert_eq!(r3.radii.btn, 6.0);
        assert!(!r3.notes.is_empty());

        // Rule 4: Only `inputs` variant C uses a bottom accent line, and PureWash suppresses it.
        let mut s4 = DesignSpec::default();
        s4.families.inputs = Variant::Current;
        assert!(!s4.resolve().input_bottom_accent_line);
        s4.edge_style = EdgeStyle::SoftGlowRim;
        assert!(!s4.resolve().input_bottom_accent_line, "Current input has no bottom accent line");
        s4.families.inputs = Variant::C;
        assert!(s4.resolve().input_bottom_accent_line);
        s4.edge_style = EdgeStyle::PureWash;
        let r4_v1 = s4.resolve();
        assert!(!r4_v1.input_bottom_accent_line, "PureWash suppresses variant C bottom line");
        assert!(!r4_v1.notes.is_empty());

        // Lab variant parity for navcontrols B, chrome C, rows C, settings_card A, sidebar C/D.
        let lab_check = DesignSpec {
            families: FamilyVariants {
                chrome: Variant::C,
                sidebar: Variant::C,
                navcontrols: Variant::B,
                rows: Variant::C,
                settings_card: Variant::A,
                ..Default::default()
            },
            ..Default::default()
        };
        let r_lab = lab_check.resolve();
        assert_eq!(r_lab.titlebar_height_px, 28.0);
        assert_eq!(r_lab.sidebar_row_height_px, 28.0);
        assert!(r_lab.scope_tab_bottom_bar);
        assert!(r_lab.row_status_rail);
        assert!(r_lab.settings_jump_bar);

        // Rule 5: 440px Series Detail Panel preserved across all variants.
        let mut s5 = DesignSpec::default();
        s5.families.series_panel = Variant::Current;
        let r5 = s5.resolve();
        assert_eq!(r5.series_panel_base_width, 440.0);
        assert!(!r5.series_panel_supports_resize);
        assert!(!r5.series_panel_supports_expand);
        assert!(!r5.series_panel_always_expanded);
        s5.families.series_panel = Variant::B;
        let r5b = s5.resolve();
        assert!(r5b.series_panel_always_expanded);
        assert!(!r5b.series_panel_supports_expand);

        // Rule 7: Badge override updates status/corner unread while inline counts stay pill.
        let mut s7 = DesignSpec::default();
        s7.overrides.badge_shape = BadgeShape::FullPill;
        let r7 = s7.resolve();
        assert_eq!(r7.status_badge_radius, 999.0);
        assert_eq!(r7.corner_unread_radius, 999.0);
        assert_eq!(r7.inline_count_pill_radius, 999.0);

        // Rule 8: Stealth enabled by either toggle or applock variant C.
        let mut s8 = DesignSpec::default();
        s8.families.applock = Variant::C;
        let r8 = s8.resolve();
        assert!(!r8.lock_show_brand);
        assert!(!r8.lock_show_counts);
        assert!(!r8.notes.is_empty());

        // Rule 9: Quick toolbar chips never strike through; drawer genre chips follow override.
        let mut s9 = DesignSpec::default();
        s9.overrides.genre_exclude_strikethrough = true;
        s9.families.filters = Variant::C;
        let r9 = s9.resolve();
        assert!(!r9.quick_filter_exclude_strikethrough);
        assert!(r9.drawer_genre_exclude_strikethrough);
        assert!(!r9.drawer_genre_include_solid);
        s9.families.filters = Variant::B;
        assert!(s9.resolve().drawer_genre_include_solid);
        s9.families.chrome = Variant::B;
        assert_eq!(s9.resolve().titlebar_height_px, 36.0);
        s9.families.chrome = Variant::A;
        assert_eq!(s9.resolve().scrollbar_idle_px, 4.0);
        s9.families.series_panel = Variant::A;
        assert!(s9.resolve().series_panel_supports_resize);
    }
}
