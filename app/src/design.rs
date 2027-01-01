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
pub const CUSTOM_PRESET_MAX: usize = 64;
pub const PRESET_NAME_MAX_CHARS: usize = 48;
pub const MAX_IMPORT_JSON_BYTES: usize = 64 * 1024;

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

/// Style for expanded sidebar count indicators (`#3 B` `SolidPill`, `#3 D` `QuietWash`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SidebarCounterStyle {
    #[default]
    Auto,
    SolidPill,
    QuietWash,
    Dot,
}

impl SidebarCounterStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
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

/// Titlebar text & path alignment (`Lab v2` Tab 8 `Option 2` default; `Options 1 & 3` in Design Studio).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TitlebarLayout {
    /// Option 2 (default): app name left only, full empty drag center.
    #[default]
    LeftOnly,
    /// Option 1: app name left + live path/location centered.
    LeftCrumb,
    /// Option 3: app name centered only.
    CenterOnly,
}

impl TitlebarLayout {
    pub const ALL: [TitlebarLayout; 3] = [
        TitlebarLayout::LeftOnly,
        TitlebarLayout::LeftCrumb,
        TitlebarLayout::CenterOnly,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::LeftOnly => "App name left only",
            Self::LeftCrumb => "Left + path center",
            Self::CenterOnly => "App name center only",
        }
    }
}

/// Fine-grained customization overrides layered over the 22 family variants.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesignOverrides {
    pub radius_scale: f32,
    pub hero_cta_shape: HeroCtaShape,
    pub badge_shape: BadgeShape,
    pub sidebar_counter_style: SidebarCounterStyle,
    pub titlebar_layout: TitlebarLayout,
    pub show_titlebar_logo: bool,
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
            sidebar_counter_style: SidebarCounterStyle::QuietWash,
            titlebar_layout: TitlebarLayout::LeftOnly,
            show_titlebar_logo: false,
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
        n += usize::from(self.titlebar_layout != def.titlebar_layout);
        n += usize::from(self.show_titlebar_logo != def.show_titlebar_logo);
        n += usize::from(self.genre_exclude_strikethrough != def.genre_exclude_strikethrough);
        n += usize::from(self.use_dial_picker != def.use_dial_picker);
        n += usize::from(self.density != def.density);
        n += usize::from(self.app_lock_stealth != def.app_lock_stealth);
        n += usize::from(self.show_filter_summary != def.show_filter_summary);
        n += usize::from(self.reader_filmstrip_default != def.reader_filmstrip_default);
        // `grayscale_text` is Planned (no runtime effect yet); exclude from customized count.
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

    /// Compares visual styling only (ignoring `version` and `preset_id`, with float tolerance on `radius_scale`).
    pub fn same_style(&self, other: &DesignSpec) -> bool {
        self.edge_style == other.edge_style
            && self.families == other.families
            && (self.overrides.radius_scale - other.overrides.radius_scale).abs() <= 1e-4
            && self.overrides.hero_cta_shape == other.overrides.hero_cta_shape
            && self.overrides.badge_shape == other.overrides.badge_shape
            && self.overrides.sidebar_counter_style == other.overrides.sidebar_counter_style
            && self.overrides.titlebar_layout == other.overrides.titlebar_layout
            && self.overrides.show_titlebar_logo == other.overrides.show_titlebar_logo
            && self.overrides.genre_exclude_strikethrough
                == other.overrides.genre_exclude_strikethrough
            && self.overrides.use_dial_picker == other.overrides.use_dial_picker
            && self.overrides.density == other.overrides.density
            && self.overrides.app_lock_stealth == other.overrides.app_lock_stealth
            && self.overrides.show_filter_summary == other.overrides.show_filter_summary
            && self.overrides.reader_filmstrip_default == other.overrides.reader_filmstrip_default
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
                    "Corner roundness was adjusted from {raw_scale:.2}x to {clamped:.2}x to stay within the supported range."
                ));
            }
            normalize_radius_scale(clamped)
        } else {
            notes.push("Invalid corner roundness was reset to Default (1.0x).".to_string());
            1.0
        };

        // Base 5-tier radius preset driven by `families.tokens` (PDF p.1), multiplied by `radius_scale`.
        // `Current`/`A` keep pill buttons/badges (A uses 14px cards); `B` tightens to 4/6/6/8;
        // `C` is hybrid 999/8/8/12; `D` locks the default 4/6/8/12/999 rhythm.
        let (b_badge, b_btn, b_ctrl, b_card) = match self.families.tokens {
            Variant::Current => (R_PILL_BASE, R_PILL_BASE, 10.0, 12.0),
            Variant::A => (R_PILL_BASE, R_PILL_BASE, 10.0, 14.0),
            Variant::B => (R_BADGE_BASE, R_BTN_BASE, 6.0, 8.0),
            Variant::C => (R_PILL_BASE, 8.0, 8.0, 12.0),
            Variant::D => (R_BADGE_BASE, R_BTN_BASE, R_CTRL_BASE, R_CARD_BASE),
        };
        let scale_or_pill = |base: f32| {
            if radius_scale == 0.0 {
                0.0
            } else if base >= R_PILL_BASE {
                R_PILL_BASE
            } else {
                base * radius_scale
            }
        };
        let radii = Radii {
            badge: scale_or_pill(b_badge),
            btn: scale_or_pill(b_btn),
            ctrl: scale_or_pill(b_ctrl),
            card: scale_or_pill(b_card),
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
                        "Primary Resume button uses pill shape while standard buttons stay crisp."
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
                "Bottom typing line is hidden while Pure Tinted Wash surface style is active."
                    .to_string(),
            );
            false
        } else {
            true
        };
        let scope_tab_bottom_bar =
            matches!(self.families.navcontrols, Variant::Current | Variant::B | Variant::D);
        let row_status_rail = matches!(self.families.rows, Variant::C | Variant::D);
        let row_card_style = self.families.rows == Variant::B;
        let row_hairline_rule = matches!(self.families.rows, Variant::A | Variant::D);
        let row_progress_px = if self.families.rows == Variant::Current { 4.0 } else { 3.0 };
        let settings_jump_bar = matches!(self.families.settings_card, Variant::A | Variant::D);

        // Rule 5: `#12 D` preserves core 440px Series Detail Panel & Hero intact;
        // `Variant::B` expands continuously to full width as a sheet view;
        // `Variant::C` switches to a compact text-first rail.
        let series_panel_base_width = SERIES_PANEL_BASE_WIDTH;
        let series_panel_supports_resize = matches!(self.families.series_panel, Variant::A | Variant::D);
        let series_panel_supports_expand = self.families.series_panel == Variant::D;
        let series_panel_always_expanded = self.families.series_panel == Variant::B;
        let series_panel_text_first = self.families.series_panel == Variant::C;

        // Rule 7: Status & corner unread badges follow `badge_shape` (default 4px);
        // inline numeric count pills stay `R_PILL` (unless radius_scale == 0).
        let status_badge_radius = match self.overrides.badge_shape {
            BadgeShape::Crisp4px => radii.badge,
            BadgeShape::FullPill => {
                if self.families.tokens == Variant::D {
                    notes.push(
                        "Status and corner badges are using pill shape instead of crisp corners."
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
                "The selected App Lock style turns on privacy mode (hides branding).".to_string(),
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

        let effective_sidebar_counter_style = match self.overrides.sidebar_counter_style {
            SidebarCounterStyle::Auto => {
                if self.families.sidebar == Variant::D {
                    SidebarCounterStyle::QuietWash
                } else {
                    SidebarCounterStyle::SolidPill
                }
            }
            explicit => explicit,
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
            effective_sidebar_counter_style,
            sidebar_collapsed_uses_dot: true,
            hero_cta_radius,
            status_badge_radius,
            corner_unread_radius,
            inline_count_pill_radius,
            input_bottom_accent_line,
            scope_tab_bottom_bar,
            row_status_rail,
            row_card_style,
            row_hairline_rule,
            row_progress_px,
            settings_jump_bar,
            series_panel_base_width,
            series_panel_supports_resize,
            series_panel_supports_expand,
            series_panel_always_expanded,
            series_panel_text_first,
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
            titlebar_layout: self.overrides.titlebar_layout,
            show_titlebar_logo: self.overrides.show_titlebar_logo,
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
    pub effective_sidebar_counter_style: SidebarCounterStyle,
    pub sidebar_collapsed_uses_dot: bool,
    pub hero_cta_radius: f32,
    pub status_badge_radius: f32,
    pub corner_unread_radius: f32,
    pub inline_count_pill_radius: f32,
    pub input_bottom_accent_line: bool,
    pub scope_tab_bottom_bar: bool,
    pub row_status_rail: bool,
    pub row_card_style: bool,
    pub row_hairline_rule: bool,
    pub row_progress_px: f32,
    pub settings_jump_bar: bool,
    pub series_panel_base_width: f32,
    pub series_panel_supports_resize: bool,
    pub series_panel_supports_expand: bool,
    pub series_panel_always_expanded: bool,
    pub series_panel_text_first: bool,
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
    pub titlebar_layout: TitlebarLayout,
    pub show_titlebar_logo: bool,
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
                let msg = format!("Could not load saved style settings: {err}");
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

/// Validates JSON pasted/imported by the user (rejects empty, oversized, corrupt, non-object, or unsupported version).
pub fn validate_import_json(json: &str) -> Result<(DesignSpec, Vec<String>), String> {
    if json.trim().is_empty() {
        return Err("Style code is empty.".to_string());
    }
    if json.len() > MAX_IMPORT_JSON_BYTES {
        return Err(format!(
            "Style code is too large (maximum {} KB).",
            MAX_IMPORT_JSON_BYTES / 1024
        ));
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

fn is_disallowed_preset_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{061C}'
                | '\u{115F}'..='\u{1160}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200D}'
                | '\u{200E}'..='\u{200F}'
                | '\u{2028}'..='\u{2029}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{E0000}'..='\u{E007F}'
        )
}

pub(crate) fn sanitize_preset_id(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 || trimmed.chars().any(is_disallowed_preset_char) {
        return DEFAULT_PRESET_ID.to_string();
    }
    trimmed.to_string()
}

/// A named built-in or user-saved Design Studio preset (`L5.2.3`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DesignPreset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub builtin: bool,
    pub spec: DesignSpec,
}

const BUILTIN_PRESET_IDS: &[&str] = &[
    DEFAULT_PRESET_ID,
    "crisp_editorial",
    "soft_pill",
    "compact_power",
    "elevated_calm",
    "stealth_minimal",
];

fn make_builtin_preset(
    id: &str,
    name: &str,
    description: &str,
    mut spec: DesignSpec,
) -> DesignPreset {
    spec.version = SCHEMA_VERSION;
    spec.preset_id = id.to_string();
    spec.overrides.radius_scale = normalize_radius_scale(spec.overrides.radius_scale);
    DesignPreset {
        id: id.to_string(),
        name: name.to_string(),
        description: description.to_string(),
        builtin: true,
        spec,
    }
}

/// Returns the 6 locked built-in Design Studio presets (`L5.2.3`).
pub fn builtin_presets() -> Vec<DesignPreset> {
    vec![
        make_builtin_preset(
            DEFAULT_PRESET_ID,
            "KuroYomi Default",
            "Default KuroYomi look: soft tinted fills, outlined rail item, crisp corners.",
            DesignSpec::default(),
        ),
        make_builtin_preset(
            "crisp_editorial",
            "Crisp Editorial",
            "Compact spacing, subtle neutral borders, and monochrome view switchers.",
            DesignSpec {
                edge_style: EdgeStyle::NeutralHairline,
                families: FamilyVariants {
                    tokens: Variant::B,
                    chrome: Variant::C,
                    sidebar: Variant::B,
                    headers: Variant::A,
                    buttons: Variant::B,
                    toggles: Variant::A,
                    navcontrols: Variant::C,
                    inputs: Variant::D,
                    palette: Variant::A,
                    cards: Variant::B,
                    updates: Variant::A,
                    series_panel: Variant::A,
                    rows: Variant::D,
                    settings_card: Variant::A,
                    bulk_undo: Variant::D,
                    modals: Variant::A,
                    stats: Variant::B,
                    reader_empty: Variant::B,
                    filters: Variant::A,
                    extensions: Variant::A,
                    trackers: Variant::A,
                    applock: Variant::A,
                },
                overrides: DesignOverrides {
                    radius_scale: 0.75,
                    hero_cta_shape: HeroCtaShape::Crisp6px,
                    badge_shape: BadgeShape::Crisp4px,
                    sidebar_counter_style: SidebarCounterStyle::QuietWash,
                    density: Density::Compact,
                    ..DesignOverrides::default()
                },
                ..DesignSpec::default()
            },
        ),
        make_builtin_preset(
            "soft_pill",
            "Soft Pill",
            "Classic rounded pill styling across buttons, inputs, and badges.",
            DesignSpec {
                edge_style: EdgeStyle::PureWash,
                families: FamilyVariants {
                    tokens: Variant::A,
                    chrome: Variant::A,
                    sidebar: Variant::D,
                    headers: Variant::B,
                    buttons: Variant::A,
                    toggles: Variant::B,
                    navcontrols: Variant::A,
                    inputs: Variant::A,
                    palette: Variant::D,
                    cards: Variant::A,
                    updates: Variant::D,
                    series_panel: Variant::D,
                    rows: Variant::A,
                    settings_card: Variant::C,
                    bulk_undo: Variant::A,
                    modals: Variant::D,
                    stats: Variant::A,
                    reader_empty: Variant::A,
                    filters: Variant::B,
                    extensions: Variant::D,
                    trackers: Variant::B,
                    applock: Variant::B,
                },
                overrides: DesignOverrides {
                    radius_scale: 1.0,
                    hero_cta_shape: HeroCtaShape::FullPill,
                    badge_shape: BadgeShape::FullPill,
                    sidebar_counter_style: SidebarCounterStyle::Auto,
                    density: Density::Comfortable,
                    ..DesignOverrides::default()
                },
                ..DesignSpec::default()
            },
        ),
        make_builtin_preset(
            "compact_power",
            "Compact Power",
            "Tighter sidebar and titlebar with dense rows that fit more on screen.",
            DesignSpec {
                edge_style: EdgeStyle::NeutralHairline,
                families: FamilyVariants {
                    tokens: Variant::B,
                    chrome: Variant::C,
                    sidebar: Variant::C,
                    headers: Variant::C,
                    buttons: Variant::B,
                    toggles: Variant::C,
                    navcontrols: Variant::D,
                    inputs: Variant::D,
                    palette: Variant::C,
                    cards: Variant::B,
                    updates: Variant::C,
                    series_panel: Variant::A,
                    rows: Variant::D,
                    settings_card: Variant::D,
                    bulk_undo: Variant::C,
                    modals: Variant::C,
                    stats: Variant::C,
                    reader_empty: Variant::B,
                    filters: Variant::D,
                    extensions: Variant::C,
                    trackers: Variant::A,
                    applock: Variant::A,
                },
                overrides: DesignOverrides {
                    radius_scale: 0.75,
                    hero_cta_shape: HeroCtaShape::Crisp6px,
                    badge_shape: BadgeShape::Crisp4px,
                    sidebar_counter_style: SidebarCounterStyle::Dot,
                    density: Density::Compact,
                    ..DesignOverrides::default()
                },
                ..DesignSpec::default()
            },
        ),
        make_builtin_preset(
            "elevated_calm",
            "Elevated Calm",
            "Raised cards with gentle shadows, clean status dots, and roomy spacing.",
            DesignSpec {
                edge_style: EdgeStyle::ElevatedDot,
                families: FamilyVariants {
                    tokens: Variant::D,
                    chrome: Variant::B,
                    sidebar: Variant::B,
                    headers: Variant::B,
                    buttons: Variant::D,
                    toggles: Variant::B,
                    navcontrols: Variant::D,
                    inputs: Variant::D,
                    palette: Variant::D,
                    cards: Variant::D,
                    updates: Variant::B,
                    series_panel: Variant::D,
                    rows: Variant::B,
                    settings_card: Variant::D,
                    bulk_undo: Variant::D,
                    modals: Variant::D,
                    stats: Variant::A,
                    reader_empty: Variant::D,
                    filters: Variant::D,
                    extensions: Variant::B,
                    trackers: Variant::D,
                    applock: Variant::D,
                },
                overrides: DesignOverrides {
                    radius_scale: 1.0,
                    hero_cta_shape: HeroCtaShape::Crisp6px,
                    badge_shape: BadgeShape::Crisp4px,
                    sidebar_counter_style: SidebarCounterStyle::QuietWash,
                    density: Density::Spacious,
                    ..DesignOverrides::default()
                },
                ..DesignSpec::default()
            },
        ),
        make_builtin_preset(
            "stealth_minimal",
            "Stealth Minimal",
            "Discreet unbranded lock screen, borderless flat surfaces, and minimal chrome.",
            DesignSpec {
                edge_style: EdgeStyle::SolidFill,
                families: FamilyVariants {
                    tokens: Variant::D,
                    chrome: Variant::C,
                    sidebar: Variant::Current,
                    headers: Variant::C,
                    buttons: Variant::D,
                    toggles: Variant::A,
                    navcontrols: Variant::C,
                    inputs: Variant::D,
                    palette: Variant::C,
                    cards: Variant::Current,
                    updates: Variant::C,
                    series_panel: Variant::C,
                    rows: Variant::A,
                    settings_card: Variant::B,
                    bulk_undo: Variant::D,
                    modals: Variant::C,
                    stats: Variant::B,
                    reader_empty: Variant::B,
                    filters: Variant::C,
                    extensions: Variant::C,
                    trackers: Variant::A,
                    applock: Variant::C,
                },
                overrides: DesignOverrides {
                    radius_scale: 0.75,
                    hero_cta_shape: HeroCtaShape::Crisp6px,
                    badge_shape: BadgeShape::Crisp4px,
                    sidebar_counter_style: SidebarCounterStyle::Dot,
                    genre_exclude_strikethrough: false,
                    density: Density::Compact,
                    app_lock_stealth: true,
                    show_filter_summary: false,
                    ..DesignOverrides::default()
                },
                ..DesignSpec::default()
            },
        ),
    ]
}

pub fn find_builtin_preset(id: &str) -> Option<DesignPreset> {
    builtin_presets()
        .into_iter()
        .find(|p| p.id.eq_ignore_ascii_case(id.trim()))
}

pub fn find_preset(id: &str, custom: &[DesignPreset]) -> Option<DesignPreset> {
    find_builtin_preset(id).or_else(|| {
        custom
            .iter()
            .find(|p| p.id.eq_ignore_ascii_case(id.trim()))
            .cloned()
    })
}

/// Identifies which preset (built-in or custom) matches `spec`, and whether `spec` was modified from it.
pub fn active_preset_summary(spec: &DesignSpec, custom: &[DesignPreset]) -> (Option<DesignPreset>, bool) {
    if let Some(p) = find_preset(&spec.preset_id, custom) {
        let modified = !spec.same_style(&p.spec);
        return (Some(p), modified);
    }
    for p in builtin_presets().into_iter().chain(custom.iter().cloned()) {
        if p.spec.same_style(spec) {
            return (Some(p), false);
        }
    }
    (None, true)
}

/// Returns true when `id` is empty, generic (`"custom"` / `"default"` / `"nano"`), or reserved by a built-in preset.
pub fn is_reserved_preset_id(id: &str) -> bool {
    let key = id.trim().to_ascii_lowercase();
    key.is_empty()
        || matches!(key.as_str(), "custom" | "default" | "nano")
        || BUILTIN_PRESET_IDS.iter().any(|b| b.eq_ignore_ascii_case(&key))
}

/// Returns true when `name` matches a built-in preset name (case-insensitive).
pub fn is_builtin_preset_name(name: &str) -> bool {
    let trimmed = name.trim();
    builtin_presets()
        .iter()
        .any(|p| p.name.eq_ignore_ascii_case(trimmed))
}

/// Collapses a preset name into a lowercase ASCII slug matching `[a-z0-9-]`.
pub fn slugify_preset_id(name: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = true;
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
            prev_dash = false;
        } else if !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
    }
    slug.trim_matches('-')
        .chars()
        .take(48)
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

pub fn validate_custom_preset_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Enter a name for the preset.".to_string());
    }
    if trimmed.chars().any(is_disallowed_preset_char) {
        return Err("Preset name cannot contain control or invisible formatting characters.".to_string());
    }
    if trimmed.chars().count() > PRESET_NAME_MAX_CHARS {
        return Err(format!(
            "Preset name must be {PRESET_NAME_MAX_CHARS} characters or fewer."
        ));
    }
    Ok(trimmed.to_string())
}

pub fn validate_custom_preset_id(id: &str) -> Result<String, String> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err("Preset ID must not be empty.".to_string());
    }
    if trimmed.len() > 64 {
        return Err("Preset ID must be 64 characters or fewer.".to_string());
    }
    if trimmed.starts_with('-')
        || trimmed.ends_with('-')
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(
            "Preset ID may only contain ASCII letters, digits, '-' or '_'.".to_string(),
        );
    }
    if is_reserved_preset_id(trimmed) {
        return Err(format!("Preset ID \"{trimmed}\" is reserved."));
    }
    Ok(trimmed.to_string())
}

/// Generates a non-reserved, unique ID (`custom-<slug>`, with `-2`, `-3`, ... suffix on collisions).
pub fn make_unique_preset_id(name: &str, existing: &[DesignPreset]) -> String {
    let raw_slug = slugify_preset_id(name);
    let base_slug = if raw_slug.is_empty() { "preset" } else { &raw_slug };
    let base = format!("custom-{base_slug}");
    if !is_reserved_preset_id(&base) && !existing.iter().any(|p| p.id.eq_ignore_ascii_case(&base)) {
        return base;
    }
    for n in 2..=10_000 {
        let suffix = format!("-{n}");
        let max_base = 64usize.saturating_sub(suffix.len());
        let stem = base[..base.len().min(max_base)].trim_end_matches('-');
        let cand = format!("{stem}{suffix}");
        if !is_reserved_preset_id(&cand)
            && !existing.iter().any(|p| p.id.eq_ignore_ascii_case(&cand))
        {
            return cand;
        }
    }
    format!("custom-{}", std::process::id())
}

/// Generates a unique copy name within `PRESET_NAME_MAX_CHARS` (e.g. `"My Look copy"`, `"My Look copy 2"`).
pub fn make_unique_preset_name(base: &str, existing: &[DesignPreset]) -> String {
    let cleaned = base.trim();
    let base_name = if cleaned.is_empty() { "Preset" } else { cleaned };
    let taken = |cand: &str| {
        let cand_low = cand.to_lowercase();
        is_builtin_preset_name(cand)
            || existing.iter().any(|p| p.name.to_lowercase() == cand_low)
    };
    for n in 1..=1000 {
        let suffix = if n == 1 {
            " copy".to_string()
        } else {
            format!(" copy {n}")
        };
        let max_stem = PRESET_NAME_MAX_CHARS.saturating_sub(suffix.chars().count());
        let stem: String = base_name.chars().take(max_stem).collect();
        let cand = format!("{}{}", stem.trim_end(), suffix);
        if !taken(&cand) {
            return cand;
        }
    }
    "Preset copy".to_string()
}

/// Parses a JSON array of custom design presets leniently while skipping invalid/duplicate entries.
/// Rejects corrupt JSON, non-arrays, and arrays where every entry failed validation.
pub fn parse_custom_presets_lenient(json: &str) -> Result<(Vec<DesignPreset>, Vec<String>), String> {
    let trimmed = json.trim();
    if trimmed.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let val: Value = serde_json::from_str(trimmed)
        .map_err(|e| format!("Could not read saved presets ({e})."))?;
    let Some(arr) = val.as_array() else {
        return Err("Saved presets list is invalid.".to_string());
    };
    let mut seen_ids = std::collections::HashSet::new();
    let mut seen_names = std::collections::HashSet::new();
    let mut valid = Vec::with_capacity(arr.len().min(CUSTOM_PRESET_MAX));
    let mut warnings = Vec::new();
    for (idx, item) in arr.iter().enumerate() {
        if valid.len() >= CUSTOM_PRESET_MAX {
            warnings.push(format!(
                "Ignored extra custom presets beyond limit of {CUSTOM_PRESET_MAX}."
            ));
            break;
        }
        let Some(obj) = item.as_object() else {
            warnings.push(format!("Skipped custom preset #{idx}: expected object."));
            continue;
        };
        let raw_name = obj.get("name").and_then(Value::as_str).unwrap_or("");
        let name = match validate_custom_preset_name(raw_name) {
            Ok(n) => n,
            Err(e) => {
                warnings.push(format!("Skipped custom preset #{idx}: {e}"));
                continue;
            }
        };
        if is_builtin_preset_name(&name) {
            warnings.push(format!(
                "Skipped custom preset \"{name}\": name is reserved by a built-in preset."
            ));
            continue;
        }
        let raw_id = obj.get("id").and_then(Value::as_str).unwrap_or("");
        let id = match validate_custom_preset_id(raw_id) {
            Ok(id) => id,
            Err(e) => {
                warnings.push(format!("Skipped custom preset \"{name}\": {e}"));
                continue;
            }
        };
        if !seen_ids.insert(id.to_ascii_lowercase()) {
            warnings.push(format!("Skipped duplicate custom preset ID \"{id}\"."));
            continue;
        }
        if !seen_names.insert(name.to_lowercase()) {
            seen_ids.remove(&id.to_ascii_lowercase());
            warnings.push(format!("Skipped duplicate custom preset name \"{name}\"."));
            continue;
        }
        let Some(spec_val) = obj.get("spec") else {
            seen_ids.remove(&id.to_ascii_lowercase());
            seen_names.remove(&name.to_lowercase());
            warnings.push(format!("Skipped custom preset \"{name}\": missing spec."));
            continue;
        };
        let spec_str = {
            let mut spec_clone = spec_val.clone();
            if let Some(m) = spec_clone.as_object_mut() {
                m.remove("preset_id");
            }
            match serde_json::to_string(&spec_clone) {
                Ok(s) => s,
                Err(e) => {
                    seen_ids.remove(&id.to_ascii_lowercase());
                    seen_names.remove(&name.to_lowercase());
                    warnings.push(format!("Skipped custom preset \"{name}\": {e}"));
                    continue;
                }
            }
        };
        let (mut spec, spec_warnings) = match from_json_lenient(&spec_str) {
            Ok(res) => res,
            Err(e) => {
                seen_ids.remove(&id.to_ascii_lowercase());
                seen_names.remove(&name.to_lowercase());
                warnings.push(format!("Skipped custom preset \"{name}\": {e}"));
                continue;
            }
        };
        for w in spec_warnings {
            warnings.push(format!("Preset \"{name}\": {w}"));
        }
        spec.version = SCHEMA_VERSION;
        spec.preset_id = id.clone();
        spec.overrides.radius_scale = normalize_radius_scale(spec.overrides.radius_scale);
        let desc = obj
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.chars().any(is_disallowed_preset_char))
            .map(|s| s.chars().take(120).collect::<String>())
            .unwrap_or_default();
        valid.push(DesignPreset {
            id,
            name,
            description: desc,
            builtin: false,
            spec,
        });
    }
    if valid.is_empty() && !warnings.is_empty() {
        return Err(warnings.join(" "));
    }
    Ok((valid, warnings))
}

pub fn encode_custom_presets(list: &[DesignPreset]) -> String {
    if list.is_empty() {
        return String::new();
    }
    let normalized: Vec<DesignPreset> = list
        .iter()
        .map(|p| {
            let mut c = p.clone();
            c.builtin = false;
            c.spec.version = SCHEMA_VERSION;
            c.spec.preset_id = c.id.clone();
            c.spec.overrides.radius_scale = normalize_radius_scale(c.spec.overrides.radius_scale);
            c
        })
        .collect();
    serde_json::to_string(&normalized).unwrap_or_default()
}

pub fn validate_custom_presets_json(json: &str) -> Result<(), String> {
    parse_custom_presets_lenient(json).map(|_| ())
}

#[derive(Clone, Debug, Default)]
struct CustomPresetsState {
    list: Vec<DesignPreset>,
    last_raw: Option<String>,
    last_error: Option<String>,
    last_fatal: bool,
}

static CUSTOM_PRESETS: LazyLock<RwLock<CustomPresetsState>> =
    LazyLock::new(|| RwLock::new(CustomPresetsState::default()));

fn set_custom_presets_on(state: &mut CustomPresetsState, json: &str) -> Result<usize, String> {
    let trimmed = json.trim();
    if trimmed.is_empty() {
        state.list.clear();
        state.last_raw = Some(String::new());
        state.last_error = None;
        state.last_fatal = false;
        return Ok(0);
    }
    if state.last_raw.as_deref() == Some(trimmed) && !state.last_fatal {
        return Ok(state.list.len());
    }
    match parse_custom_presets_lenient(trimmed) {
        Ok((list, warnings)) => {
            let count = list.len();
            state.list = list;
            state.last_raw = Some(trimmed.to_string());
            state.last_fatal = false;
            state.last_error = if warnings.is_empty() {
                None
            } else {
                let msg = warnings.join(" ");
                tracing::warn!(target: "design", "{msg}");
                Some(msg)
            };
            Ok(count)
        }
        Err(msg) => {
            tracing::warn!(target: "design", "{msg}");
            state.last_raw = None;
            state.last_fatal = true;
            state.last_error = Some(msg.clone());
            Err(msg)
        }
    }
}

/// Parses and installs custom design presets with raw-string caching so repeated `apply_runtime_prefs()`
/// calls skip re-parsing. On corrupt JSON or all-rejected array, preserves the previous valid list.
pub fn set_custom_presets(json: &str) -> Result<usize, String> {
    let mut state = CUSTOM_PRESETS.write().unwrap_or_else(|e| e.into_inner());
    set_custom_presets_on(&mut state, json)
}

pub fn custom_presets() -> Vec<DesignPreset> {
    CUSTOM_PRESETS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .list
        .clone()
}

pub fn custom_presets_error() -> Option<String> {
    CUSTOM_PRESETS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .last_error
        .clone()
}

pub fn custom_presets_fatal() -> bool {
    CUSTOM_PRESETS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .last_fatal
}

fn friendly_field_name(key: &str) -> &'static str {
    match key {
        "schema_version" | "version" => "format version",
        "preset_id" => "preset name",
        "edge_style" => "surface edge style",
        "overrides" => "style adjustments",
        "radius_scale" => "corner roundness",
        "hero_cta_shape" => "hero button shape",
        "badge_shape" => "badge shape",
        "sidebar_counter_style" => "sidebar counter style",
        "titlebar_layout" => "titlebar layout",
        "show_titlebar_logo" => "titlebar logo",
        "genre_exclude_strikethrough" => "excluded genre strikethrough",
        "use_dial_picker" => "dial picker",
        "density" => "spacing density",
        "app_lock_stealth" => "privacy lock mode",
        "show_filter_summary" => "filter summary bar",
        "reader_filmstrip_default" => "default filmstrip",
        "grayscale_text" => "grayscale text (planned)",
        _ => "setting",
    }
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
            warnings.push(format!("Unrecognized value for {}; kept default.", friendly_field_name(key)));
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
            warnings.push(format!("Expected true/false for {}; used default.", friendly_field_name(key)));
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
                warnings.push(format!("Invalid number for {}; used default.", friendly_field_name(key)));
                return default;
            }
            let clamped = f.clamp(min, max);
            if (clamped - f).abs() > 1e-4 {
                warnings.push(format!("Adjusted {} from {f} to {clamped}.", friendly_field_name(key)));
            }
            clamped
        }
        _ => {
            warnings.push(format!("Invalid number for {}; used default.", friendly_field_name(key)));
            default
        }
    }
}

/// Parses a JSON design specification leniently:
/// - Rejects invalid JSON, non-object top-level values, and unsupported `version` (`0` or `> SCHEMA_VERSION`).
/// - Preserves valid fields when sibling fields have unknown enum variants or wrong types.
/// - Ignores unknown keys cleanly while reporting them in the returned warnings vector.
pub fn from_json_lenient(json: &str) -> Result<(DesignSpec, Vec<String>), String> {
    if json.len() > MAX_IMPORT_JSON_BYTES {
        return Err(format!(
            "Style code is too large (maximum {} KB).",
            MAX_IMPORT_JSON_BYTES / 1024
        ));
    }
    let value: Value = serde_json::from_str(json).map_err(|_| "Style code isn't valid JSON. Copy a full KuroYomi style code and try again.".to_string())?;
    let Some(root) = value.as_object() else {
        return Err("Style code must represent a single style object.".to_string());
    };

    let mut warnings = Vec::new();
    let version = match root.get("version") {
        None => SCHEMA_VERSION,
        Some(v) => match v.as_u64() {
            Some(n) if (1..=SCHEMA_VERSION as u64).contains(&n) => n as u32,
            Some(n) => {
                return Err(format!(
                    "Unsupported style format version {n} (expected 1..={SCHEMA_VERSION})."
                ));
            }
            None => return Err("Style format version must be a positive number.".to_string()),
        },
    };

    for k in root.keys() {
        if !matches!(k.as_str(), "version" | "preset_id" | "edge_style" | "families" | "overrides")
        {
            warnings.push(format!("Ignored unrecognized field ({}).", friendly_field_name(k)));
        }
    }

    let mut spec = DesignSpec {
        version,
        ..DesignSpec::default()
    };

    if let Some(v) = root.get("preset_id") {
        match v.as_str() {
            Some(s) => spec.preset_id = sanitize_preset_id(s),
            None => warnings.push("Invalid preset name; using default.".to_string()),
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
            None => warnings.push("Unknown surface style; using Pure Tinted Wash.".to_string()),
        }
    }

    if let Some(fams_val) = root.get("families") {
        match fams_val.as_object() {
            Some(fams_obj) => {
                for k in fams_obj.keys() {
                    if !Family::ALL.iter().any(|f| f.key() == k.as_str()) {
                        warnings.push("Ignored an unrecognized style section.".to_string());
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
                                "Unrecognized choice for '{}'; kept default.",
                                fam.title()
                            )),
                        }
                    }
                }
            }
            None => warnings.push("Style settings section was invalid; kept defaults.".to_string()),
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
                            | "titlebar_layout"
                            | "show_titlebar_logo"
                            | "genre_exclude_strikethrough"
                            | "use_dial_picker"
                            | "density"
                            | "app_lock_stealth"
                            | "show_filter_summary"
                            | "reader_filmstrip_default"
                            | "grayscale_text"
                    ) {
                        warnings.push(format!("Ignored unrecognized option ({}).", friendly_field_name(k)));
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
                spec.overrides.titlebar_layout = parse_enum_field(
                    ov_obj,
                    "titlebar_layout",
                    def.titlebar_layout,
                    &mut warnings,
                );
                spec.overrides.show_titlebar_logo = parse_bool_field(
                    ov_obj,
                    "show_titlebar_logo",
                    def.show_titlebar_logo,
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

    spec.overrides.radius_scale = normalize_radius_scale(spec.overrides.radius_scale);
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
        assert_eq!(spec.overrides.titlebar_layout, TitlebarLayout::LeftOnly);
        assert!(!spec.overrides.show_titlebar_logo);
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
            titlebar_layout: TitlebarLayout::LeftCrumb,
            show_titlebar_logo: true,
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

        // `families.tokens` drives distinct base radius presets scaled cleanly by `radius_scale`.
        let mut s_tok = DesignSpec::default();
        s_tok.families.tokens = Variant::Current;
        let rc = s_tok.resolve();
        assert_eq!((rc.radii.badge, rc.radii.btn, rc.radii.ctrl, rc.radii.card), (999.0, 999.0, 10.0, 12.0));
        s_tok.families.tokens = Variant::A;
        let ra = s_tok.resolve();
        assert_eq!((ra.radii.badge, ra.radii.btn, ra.radii.ctrl, ra.radii.card), (999.0, 999.0, 10.0, 14.0));
        s_tok.families.tokens = Variant::B;
        let rb = s_tok.resolve();
        assert_eq!((rb.radii.badge, rb.radii.btn, rb.radii.ctrl, rb.radii.card), (4.0, 6.0, 6.0, 8.0));
        s_tok.families.tokens = Variant::C;
        let r_hyb = s_tok.resolve();
        assert_eq!((r_hyb.radii.badge, r_hyb.radii.btn, r_hyb.radii.ctrl, r_hyb.radii.card), (999.0, 8.0, 8.0, 12.0));
        s_tok.overrides.radius_scale = 0.0;
        let r0 = s_tok.resolve();
        assert_eq!((r0.radii.badge, r0.radii.btn, r0.radii.ctrl, r0.radii.card, r0.radii.pill), (0.0, 0.0, 0.0, 0.0, 0.0));
        s_tok.families.tokens = Variant::B;
        s_tok.overrides.radius_scale = 1.5;
        let r15 = s_tok.resolve();
        assert_eq!((r15.radii.badge, r15.radii.btn, r15.radii.ctrl, r15.radii.card), (6.0, 9.0, 9.0, 12.0));

        // Default uses `QuietWash`; explicit `Auto` gives soft wash badges on Sidebar D and solid pills elsewhere.
        let mut s_sb = DesignSpec::default();
        assert_eq!(s_sb.resolve().effective_sidebar_counter_style, SidebarCounterStyle::QuietWash);
        s_sb.overrides.sidebar_counter_style = SidebarCounterStyle::Auto;
        assert_eq!(s_sb.resolve().effective_sidebar_counter_style, SidebarCounterStyle::SolidPill);
        s_sb.families.sidebar = Variant::D;
        assert_eq!(s_sb.resolve().effective_sidebar_counter_style, SidebarCounterStyle::QuietWash);
        s_sb.overrides.sidebar_counter_style = SidebarCounterStyle::SolidPill;
        assert_eq!(s_sb.resolve().effective_sidebar_counter_style, SidebarCounterStyle::SolidPill);
    }

    #[test]
    fn builtin_presets_are_complete_unique_clean_and_conflict_free() {
        let builtins = builtin_presets();
        assert_eq!(builtins.len(), 6);
        let mut ids = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        for p in &builtins {
            assert!(p.builtin);
            assert!(ids.insert(p.id.to_ascii_lowercase()), "duplicate preset id {}", p.id);
            assert!(names.insert(p.name.to_ascii_lowercase()), "duplicate preset name {}", p.name);
            assert!(!p.description.trim().is_empty());
            assert_eq!(p.spec.preset_id, p.id);
            assert_eq!(p.spec.version, SCHEMA_VERSION);
            let r = p.spec.resolve();
            assert!(r.notes.is_empty(), "preset {} emitted unexpected notes: {:?}", p.id, r.notes);
            let encoded = to_json(&p.spec);
            let (decoded, warnings) = from_json_lenient(&encoded).unwrap();
            assert!(warnings.is_empty(), "preset {} warnings: {:?}", p.id, warnings);
            assert!(decoded.same_style(&p.spec));
        }

        let def = find_builtin_preset(DEFAULT_PRESET_ID).unwrap();
        assert!(def.spec.same_style(&DesignSpec::default()));
        let mut other_id = def.spec.clone();
        other_id.preset_id = "renamed".into();
        assert!(def.spec.same_style(&other_id));

        let crisp = find_builtin_preset("crisp_editorial").unwrap();
        assert_eq!(crisp.spec.edge_style, EdgeStyle::NeutralHairline);
        assert_eq!(crisp.spec.families.navcontrols, Variant::C);
        assert_eq!(crisp.spec.overrides.density, Density::Compact);
        assert_eq!(crisp.spec.overrides.radius_scale, 0.75);

        let soft = find_builtin_preset("soft_pill").unwrap();
        assert_eq!(soft.spec.overrides.radius_scale, 1.0);
        assert_eq!(soft.spec.overrides.hero_cta_shape, HeroCtaShape::FullPill);
        assert_eq!(soft.spec.overrides.badge_shape, BadgeShape::FullPill);
        let soft_r = soft.spec.resolve();
        assert_eq!(soft_r.radii.card, 14.0);
        assert_eq!(soft_r.radii.pill, 999.0);

        let compact = find_builtin_preset("compact_power").unwrap();
        assert_eq!(compact.spec.families.sidebar, Variant::C);
        assert_eq!(compact.spec.families.updates, Variant::C);
        assert_eq!(compact.spec.resolve().sidebar_row_height_px, 28.0);
        assert_eq!(compact.spec.overrides.density, Density::Compact);

        let calm = find_builtin_preset("elevated_calm").unwrap();
        assert_eq!(calm.spec.edge_style, EdgeStyle::ElevatedDot);
        assert_eq!(calm.spec.overrides.density, Density::Spacious);

        let stealth = find_builtin_preset("stealth_minimal").unwrap();
        assert_eq!(stealth.spec.edge_style, EdgeStyle::SolidFill);
        assert_eq!(stealth.spec.families.applock, Variant::C);
        assert!(stealth.spec.overrides.app_lock_stealth);
        assert!(!stealth.spec.resolve().lock_show_brand);
        assert!(!stealth.spec.resolve().lock_show_counts);
    }

    #[test]
    fn custom_presets_codec_validation_uniqueness_and_fatal_safety() {
        // Test via pure parser + isolated CustomPresetsState so parallel tests never race the global RwLock.
        assert!(validate_custom_preset_name("   ").is_err());
        assert!(validate_custom_preset_name("Bad\nName").is_err());
        assert!(validate_custom_preset_name(&"a".repeat(PRESET_NAME_MAX_CHARS + 1)).is_err());
        assert!(is_reserved_preset_id("kuroyomi_default"));
        assert!(is_reserved_preset_id("custom"));
        assert!(is_reserved_preset_id("Stealth_Minimal"));
        assert!(is_builtin_preset_name("Soft Pill"));
        assert!(!is_reserved_preset_id("custom-late-night"));

        let mut list = vec![DesignPreset {
            id: "custom-late-night".into(),
            name: "Late Night".into(),
            description: "V4 · 1x · Spacious".into(),
            builtin: false,
            spec: DesignSpec {
                preset_id: "custom-late-night".into(),
                edge_style: EdgeStyle::ElevatedDot,
                overrides: DesignOverrides {
                    radius_scale: 1.25,
                    ..Default::default()
                },
                ..Default::default()
            },
        }];
        let dup_name = make_unique_preset_name("Late Night", &list);
        assert_eq!(dup_name, "Late Night copy");
        let dup_id = make_unique_preset_id(&dup_name, &list);
        assert_eq!(dup_id, "custom-late-night-copy");
        list.push(DesignPreset {
            id: dup_id.clone(),
            name: dup_name,
            description: String::new(),
            builtin: false,
            spec: DesignSpec {
                preset_id: dup_id,
                ..Default::default()
            },
        });
        assert_eq!(make_unique_preset_name("Late Night", &list), "Late Night copy 2");

        let long_name = "X".repeat(PRESET_NAME_MAX_CHARS);
        let long_copy = make_unique_preset_name(&long_name, &[]);
        assert!(long_copy.chars().count() <= PRESET_NAME_MAX_CHARS);
        assert!(long_copy.ends_with(" copy"));

        let encoded = encode_custom_presets(&list);
        let (decoded, warnings) = parse_custom_presets_lenient(&encoded).unwrap();
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        assert_eq!(decoded.len(), 2);
        assert_eq!(decoded[0].spec.edge_style, EdgeStyle::ElevatedDot);
        assert_eq!(decoded[0].spec.overrides.radius_scale, 1.25);

        // Partial corruption skips bad entries without losing valid siblings.
        let mixed = serde_json::json!([
            { "id": "kuroyomi_default", "name": "Spoof", "spec": { "version": 1 } },
            { "id": "custom-bad-name", "name": "Soft Pill", "spec": { "version": 1 } },
            { "id": "custom-good", "name": "Good Look", "spec": { "version": 1, "edge_style": "V2" } },
            { "id": "custom-good", "name": "Dup ID", "spec": { "version": 1 } },
            { "id": "custom-dup-name", "name": "good look", "spec": { "version": 1 } },
            "not-an-object"
        ])
        .to_string();
        let (partial, pwarn) = parse_custom_presets_lenient(&mixed).unwrap();
        assert_eq!(partial.len(), 1);
        assert_eq!(partial[0].id, "custom-good");
        assert_eq!(partial[0].spec.edge_style, EdgeStyle::NeutralHairline);
        assert!(pwarn.len() >= 4);

        // State preserves valid list when fatal JSON/non-array/all-invalid arrives.
        let all_bad = r#"[{"id":"kuroyomi_default","name":"Bad","spec":{"version":1}}]"#;
        let mut st = CustomPresetsState::default();
        assert!(set_custom_presets_on(&mut st, &encoded).is_ok());
        assert_eq!(st.list.len(), 2);
        for bad in ["{broken", "{}", all_bad] {
            assert!(set_custom_presets_on(&mut st, bad).is_err());
            assert!(st.last_fatal);
            assert_eq!(st.list.len(), 2, "previous valid presets kept for {bad}");
        }
        assert_eq!(set_custom_presets_on(&mut st, "").unwrap(), 0);
        assert!(!st.last_fatal);
        assert!(st.list.is_empty());

        // Unicode case-insensitive duplicate name rejection & radius_scale normalization in from_json_lenient.
        let unicode_dup = serde_json::json!([
            { "id": "custom-cafe-1", "name": "CAFÉ", "spec": { "version": 1 } },
            { "id": "custom-cafe-2", "name": "café", "spec": { "version": 1 } }
        ])
        .to_string();
        let (uparsed, uwarns) = parse_custom_presets_lenient(&unicode_dup).unwrap();
        assert_eq!(uparsed.len(), 1);
        assert!(uwarns.iter().any(|w| w.contains("duplicate")));
        assert_eq!(make_unique_preset_name("café", &uparsed), "café copy");

        let (norm_a, _) = from_json_lenient(r#"{"overrides":{"radius_scale":0.75009}}"#).unwrap();
        let (norm_b, _) = from_json_lenient(r#"{"overrides":{"radius_scale":0.74991}}"#).unwrap();
        assert!(norm_a.same_style(&norm_b));

        // validate_custom_presets_json rejects invalid payloads without touching global state.
        assert!(validate_custom_presets_json("{bad").is_err());
        assert!(validate_custom_presets_json(all_bad).is_err());
        assert!(validate_custom_presets_json(&encoded).is_ok());

        // Invisible Unicode Cf / bidi spoof characters are rejected in names and stripped from descriptions.
        assert!(validate_custom_preset_name("\u{200B}").is_err());
        assert!(validate_custom_preset_name("Soft Pill\u{200B}").is_err());
        assert!(validate_custom_preset_name("Look\u{202E}Spoof").is_err());
        assert_eq!(sanitize_preset_id("custom\u{202E}x"), DEFAULT_PRESET_ID);
        let spoof_json = serde_json::json!([
            {
                "id": "custom-clean",
                "name": "Clean",
                "description": "Bad\u{202E}desc",
                "spec": { "version": 1, "preset_id": 123 }
            }
        ])
        .to_string();
        let (clean_list, clean_warns) = parse_custom_presets_lenient(&spoof_json).unwrap();
        assert_eq!(clean_list.len(), 1);
        assert!(clean_list[0].description.is_empty(), "bidi description should be dropped");
        assert!(clean_warns.is_empty(), "inner non-string preset_id should not emit spurious warning: {clean_warns:?}");

        // Cap CUSTOM_PRESET_MAX enforced.
        let over_cap: Vec<DesignPreset> = (0..(CUSTOM_PRESET_MAX + 5))
            .map(|i| DesignPreset {
                id: format!("custom-p{i}"),
                name: format!("Preset {i}"),
                description: String::new(),
                builtin: false,
                spec: DesignSpec::default(),
            })
            .collect();
        let (capped, cap_warns) = parse_custom_presets_lenient(&encode_custom_presets(&over_cap)).unwrap();
        assert_eq!(capped.len(), CUSTOM_PRESET_MAX);
        assert!(!cap_warns.is_empty());
    }

    #[test]
    fn active_preset_summary_tracks_exact_modified_and_custom_specs() {
        let custom = vec![DesignPreset {
            id: "custom-midnight".into(),
            name: "Midnight".into(),
            description: String::new(),
            builtin: false,
            spec: DesignSpec {
                preset_id: "custom-midnight".into(),
                edge_style: EdgeStyle::SoftGlowRim,
                ..Default::default()
            },
        }];

        let (m, is_mod) = active_preset_summary(&custom[0].spec, &custom);
        assert_eq!(m.unwrap().id, "custom-midnight");
        assert!(!is_mod);

        let mut drifted = custom[0].spec.clone();
        drifted.overrides.app_lock_stealth = true;
        let (m2, is_mod2) = active_preset_summary(&drifted, &custom);
        assert_eq!(m2.unwrap().id, "custom-midnight");
        assert!(is_mod2);

        let mut unnamed_match = custom[0].spec.clone();
        unnamed_match.preset_id = "custom".into();
        let (m3, is_mod3) = active_preset_summary(&unnamed_match, &custom);
        assert_eq!(m3.unwrap().id, "custom-midnight");
        assert!(!is_mod3);

        let mut purely_custom = DesignSpec {
            preset_id: "custom".into(),
            edge_style: EdgeStyle::TopSpecular,
            ..Default::default()
        };
        purely_custom.overrides.radius_scale = 1.5;
        let (m4, is_mod4) = active_preset_summary(&purely_custom, &custom);
        assert!(m4.is_none());
        assert!(is_mod4);
    }

    #[test]
    fn row_variants_distinguish_all_five_options() {
        let mut s = DesignSpec::default();
        s.families.rows = Variant::Current;
        let r_cur = s.resolve();
        assert!(!r_cur.row_status_rail && !r_cur.row_card_style && !r_cur.row_hairline_rule);
        assert_eq!(r_cur.row_progress_px, 4.0);

        s.families.rows = Variant::A;
        let r_a = s.resolve();
        assert!(!r_a.row_status_rail && !r_a.row_card_style && r_a.row_hairline_rule);
        assert_eq!(r_a.row_progress_px, 3.0);

        s.families.rows = Variant::B;
        let r_b = s.resolve();
        assert!(!r_b.row_status_rail && r_b.row_card_style);
        assert_eq!(r_b.row_progress_px, 3.0);

        s.families.rows = Variant::C;
        let r_c = s.resolve();
        assert!(r_c.row_status_rail && !r_c.row_card_style && !r_c.row_hairline_rule);
        assert_eq!(r_c.row_progress_px, 3.0);

        s.families.rows = Variant::D;
        let r_d = s.resolve();
        assert!(r_d.row_status_rail && !r_d.row_card_style && r_d.row_hairline_rule);
        assert_eq!(r_d.row_progress_px, 3.0);
    }

    #[test]
    fn oversized_import_json_is_rejected_before_parsing() {
        let huge = format!(r#"{{"version":1,"pad":"{}"}}"#, "x".repeat(MAX_IMPORT_JSON_BYTES));
        assert!(huge.len() > MAX_IMPORT_JSON_BYTES);
        assert!(validate_import_json(&huge).unwrap_err().contains("maximum 64 KB"));
        assert!(from_json_lenient(&huge).unwrap_err().contains("maximum 64 KB"));
    }
}
