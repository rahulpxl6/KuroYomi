//! Declarative single source of truth for all Settings rows, search keywords,
//! conditional visibility, mode-jump pills, and scroll-to-row anchors.

use super::SettingsPage;
use crate::store::Prefs;

/// Exact anchor IDs rendered via `Settings::tracked_row` across all 11 settings pages.
/// Every constant here must appear in `SETTINGS_SCHEMA` and in its page file (enforced by test).
pub(crate) mod ids {
    // Appearance
    pub(crate) const APP_THEME: &str = "app-theme";
    pub(crate) const APP_PURE_BLACK: &str = "app-pure-black";
    pub(crate) const APP_ACCENT: &str = "app-accent";
    pub(crate) const APP_CUSTOM_THEME: &str = "app-custom-theme";
    pub(crate) const APP_DESIGN_STUDIO: &str = "app-design-studio";
    pub(crate) const APP_UI_ZOOM: &str = "app-ui-zoom";
    pub(crate) const APP_DESIGN_PRESETS: &str = "app-design-presets";
    pub(crate) const APP_DESIGN_EDGE: &str = "app-design-edge";
    pub(crate) const APP_DESIGN_FAMILIES: &str = "app-design-families";
    pub(crate) const APP_DESIGN_OVERRIDES: &str = "app-design-overrides";
    pub(crate) const APP_DESIGN_TITLEBAR: &str = "app-design-titlebar";
    pub(crate) const APP_DESIGN_COMING_SOON: &str = "app-design-coming-soon";
    pub(crate) const APP_DESIGN_ADVANCED: &str = "app-design-advanced";
    pub(crate) const APP_LOGO_STYLE: &str = "app-logo-style";
    pub(crate) const APP_LOGO_GLYPH: &str = "app-logo-glyph";
    pub(crate) const APP_LOGO_MODE: &str = "app-logo-mode";
    pub(crate) const APP_LOGO_COLOR: &str = "app-logo-color";
    pub(crate) const APP_COVER_BACKDROP: &str = "app-cover-backdrop";
    pub(crate) const APP_CARD_GLOW: &str = "app-card-glow";
    pub(crate) const APP_ADAPTIVE_ACCENT: &str = "app-adaptive-accent";
    pub(crate) const APP_SIDEBAR_ITEMS: &str = "app-sidebar-items";
    pub(crate) const APP_REL_TS: &str = "app-rel-ts";
    pub(crate) const APP_DATE_FMT: &str = "app-date-fmt";
    pub(crate) const APP_TIME_FMT: &str = "app-time-fmt";
    pub(crate) const APP_FONTS: &str = "app-fonts";

    // Library
    pub(crate) const LIB_START_ON: &str = "lib-start-on";
    pub(crate) const LIB_COUNT_MODE: &str = "lib-count-mode";
    pub(crate) const LIB_EMPTY_CATS: &str = "lib-empty-cats";
    pub(crate) const LIB_TAG_SORT: &str = "lib-tag-sort";
    pub(crate) const LIB_SRC_BADGE: &str = "lib-src-badge";
    pub(crate) const LIB_EXTRA_BADGES: &str = "lib-extra-badges";
    pub(crate) const LIB_SCANLATOR: &str = "lib-scanlator";
    pub(crate) const LIB_MARK_DUPS: &str = "lib-mark-dups";
    pub(crate) const LIB_CATEGORIES: &str = "lib-categories";
    pub(crate) const LIB_FETCH_META: &str = "lib-fetch-meta";
    pub(crate) const LIB_FETCH_CH: &str = "lib-fetch-ch";
    pub(crate) const LIB_AUTO_REFRESH: &str = "lib-auto-refresh";
    pub(crate) const LIB_LAUNCH_CHECK: &str = "lib-launch-check";
    pub(crate) const LIB_PAUSED_CHECKS: &str = "lib-paused-checks";
    pub(crate) const LIB_SMART_UPDATE: &str = "lib-smart-update";
    pub(crate) const LIB_UPDATE_FILTERS: &str = "lib-update-filters";

    // Reader
    pub(crate) const RDR_MODE: &str = "rdr-mode";
    pub(crate) const RDR_AUTO_WEBTOON: &str = "rdr-auto-webtoon";
    pub(crate) const RDR_PAGE_LAYOUT: &str = "rdr-page-layout";
    pub(crate) const RDR_PAGE_OFFSET: &str = "rdr-page-offset";
    pub(crate) const RDR_INVERT_DOUBLE: &str = "rdr-invert-double";
    pub(crate) const RDR_CENTER_MARGIN: &str = "rdr-center-margin";
    pub(crate) const RDR_PAGE_SPACING: &str = "rdr-page-spacing";
    pub(crate) const RDR_SPLIT_WIDE: &str = "rdr-split-wide";
    pub(crate) const RDR_ROTATE_WIDE: &str = "rdr-rotate-wide";
    pub(crate) const RDR_CROP_BORDERS: &str = "rdr-crop-borders";
    pub(crate) const RDR_BG: &str = "rdr-bg";
    pub(crate) const RDR_SCALE: &str = "rdr-scale";
    pub(crate) const RDR_WEBTOON_WIDTH: &str = "rdr-webtoon-width";
    pub(crate) const RDR_SMART_SCALE: &str = "rdr-smart-scale";
    pub(crate) const RDR_SIDE_PAD: &str = "rdr-side-pad";
    pub(crate) const RDR_SPLIT_TALL: &str = "rdr-split-tall";
    pub(crate) const RDR_BRIGHTNESS: &str = "rdr-brightness";
    pub(crate) const RDR_TINT: &str = "rdr-tint";
    pub(crate) const RDR_WARM_STRENGTH: &str = "rdr-warm-strength";
    pub(crate) const RDR_TAP_ZONES: &str = "rdr-tap-zones";
    pub(crate) const RDR_VTAP_ZONES: &str = "rdr-vtap-zones";
    pub(crate) const RDR_TAP_INVERT: &str = "rdr-tap-invert";
    pub(crate) const RDR_TAP_SMALLER: &str = "rdr-tap-smaller";
    pub(crate) const RDR_TAP_OVERLAY: &str = "rdr-tap-overlay";
    pub(crate) const RDR_ZOOM_START: &str = "rdr-zoom-start";
    pub(crate) const RDR_KEEP_ZOOM: &str = "rdr-keep-zoom";
    pub(crate) const RDR_DIS_ZOOM_IN: &str = "rdr-dis-zoom-in";
    pub(crate) const RDR_DIS_ZOOM_OUT: &str = "rdr-dis-zoom-out";
    pub(crate) const RDR_AUTO_SCROLL: &str = "rdr-auto-scroll";
    pub(crate) const RDR_DIS_VZOOM: &str = "rdr-dis-vzoom";
    pub(crate) const RDR_PRELOAD: &str = "rdr-preload";
    pub(crate) const RDR_AGGRESSIVE: &str = "rdr-aggressive";
    pub(crate) const RDR_MARK_READ_PCT: &str = "rdr-mark-read-pct";
    pub(crate) const RDR_SKIP_CHAPTERS: &str = "rdr-skip-chapters";
    pub(crate) const RDR_SKIP_DUPS: &str = "rdr-skip-dups";
    pub(crate) const RDR_PRESERVE_POS: &str = "rdr-preserve-pos";
    pub(crate) const RDR_ALWAYS_TRANS: &str = "rdr-always-trans";
    pub(crate) const RDR_FORCE_HSEEK: &str = "rdr-force-hseek";
    pub(crate) const RDR_BOTTOM_BTNS: &str = "rdr-bottom-btns";
    pub(crate) const RDR_HUD: &str = "rdr-hud";
    pub(crate) const RDR_FULLSCREEN: &str = "rdr-fullscreen";
    pub(crate) const RDR_OCR_LANG: &str = "rdr-ocr-lang";

    // Downloads
    pub(crate) const DL_AUTO_NEW: &str = "dl-auto-new";
    pub(crate) const DL_AUTO_CATS: &str = "dl-auto-cats";
    pub(crate) const DL_AUTO_READING: &str = "dl-auto-reading";
    pub(crate) const DL_FOLDER: &str = "dl-folder";
    pub(crate) const DL_FORMAT: &str = "dl-format";
    pub(crate) const DL_CBZ_PW: &str = "dl-cbz-pw";
    pub(crate) const DL_CONC_CH: &str = "dl-conc-ch";
    pub(crate) const DL_CONC_SRC: &str = "dl-conc-src";
    pub(crate) const DL_CONC_PG: &str = "dl-conc-pg";
    pub(crate) const DL_PAGE_DELAY: &str = "dl-page-delay";
    pub(crate) const DL_SKIP_QUEUE: &str = "dl-skip-queue";
    pub(crate) const DL_GROUP_SOURCE: &str = "dl-group-source";
    pub(crate) const DL_ADEL_READ: &str = "dl-adel-read";
    pub(crate) const DL_ADEL_MANUAL: &str = "dl-adel-manual";
    pub(crate) const DL_ADEL_BOOKMARK: &str = "dl-adel-bookmark";
    pub(crate) const DL_ADEL_REMOVE: &str = "dl-adel-remove";
    pub(crate) const DL_ADEL_EXCL_CATS: &str = "dl-adel-excl-cats";
    pub(crate) const DL_BADGE: &str = "dl-badge";

    // Tracking
    pub(crate) const TRK_SERVICES: &str = "trk-services";
    pub(crate) const TRK_AUTO_LINK: &str = "trk-auto-link";
    pub(crate) const TRK_MARK_READ: &str = "trk-mark-read";
    pub(crate) const TRK_TWO_WAY: &str = "trk-two-way";
    pub(crate) const TRK_SELF_HOSTED: &str = "trk-self-hosted";
    pub(crate) const TRK_MANGADEX_RT: &str = "trk-mangadex-rt";

    // Connections
    pub(crate) const CON_DISCORD_RPC: &str = "con-discord-rpc";
    pub(crate) const CON_DISCORD_ID: &str = "con-discord-id";
    pub(crate) const CON_SYNCYOMI: &str = "con-syncyomi";

    // Browse
    pub(crate) const BRW_LOCAL_DIR: &str = "brw-local-dir";
    pub(crate) const BRW_EXT_MEM: &str = "brw-ext-mem";
    pub(crate) const BRW_EXT_UPDATES: &str = "brw-ext-updates";
    pub(crate) const BRW_TRUSTED: &str = "brw-trusted";
    pub(crate) const BRW_NSFW: &str = "brw-nsfw";
    pub(crate) const BRW_NSFW_CATS: &str = "brw-nsfw-cats";

    // Data & storage
    pub(crate) const DATA_STORAGE_DIAG: &str = "data-storage-diag";
    pub(crate) const DATA_COVERS: &str = "data-covers";
    pub(crate) const DATA_PAGES: &str = "data-pages";
    pub(crate) const DATA_MANUAL_BACKUP: &str = "data-manual-backup";
    pub(crate) const DATA_AUTO_BACKUP: &str = "data-auto-backup";
    pub(crate) const DATA_WEBDAV: &str = "data-webdav";
    pub(crate) const DATA_GDRIVE: &str = "data-gdrive";
    pub(crate) const DATA_EXPORT_LIST: &str = "data-export-list";

    // Security & privacy
    pub(crate) const SEC_LOCK: &str = "sec-lock";
    pub(crate) const SEC_INCOGNITO: &str = "sec-incognito";
    pub(crate) const SEC_CBZ_ENC: &str = "sec-cbz-enc";
    pub(crate) const SEC_REDACT_LOGS: &str = "sec-redact-logs";
    pub(crate) const SEC_COOKIES: &str = "sec-cookies";

    // Advanced
    pub(crate) const ADV_SOLVER: &str = "adv-solver";
    pub(crate) const ADV_UA: &str = "adv-ua";
    pub(crate) const ADV_DOH: &str = "adv-doh";
    pub(crate) const ADV_PROXY: &str = "adv-proxy";
    pub(crate) const ADV_NATIVE_CERTS: &str = "adv-native-certs";
    pub(crate) const ADV_ALLOW_HTTP: &str = "adv-allow-http";
    pub(crate) const ADV_DATA_SAVER: &str = "adv-data-saver";
    pub(crate) const ADV_LOG_DIAG: &str = "adv-log-diag";
    pub(crate) const ADV_MAINT: &str = "adv-maint";
    pub(crate) const ADV_FOLDERS: &str = "adv-folders";

    // About
    pub(crate) const ABOUT_HERO: &str = "about-hero";
    pub(crate) const ABOUT_UPDATES: &str = "about-updates";
    pub(crate) const ABOUT_SHORTCUTS: &str = "about-shortcuts";
}

/// Visibility condition controlling whether a setting row is currently rendered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingCondition {
    Always,
    PagedOnly,
    PagedDoubleOnly,
    VerticalOnly,
    GapVisible,
    WarmTintOnly,
    AutoDownloadOn,
    AutoDeleteReadOn,
    CustomDohOnly,
    DataSaverOnly,
}

impl SettingCondition {
    pub(crate) fn is_met(self, prefs: &Prefs) -> bool {
        match self {
            Self::Always => true,
            Self::PagedOnly => !prefs.vertical_reader,
            Self::PagedDoubleOnly => {
                !prefs.vertical_reader && (prefs.double_page || prefs.reader_page_layout == "auto")
            }
            Self::VerticalOnly => prefs.vertical_reader,
            Self::GapVisible => {
                prefs.vertical_reader || prefs.double_page || prefs.reader_page_layout == "auto"
            }
            Self::WarmTintOnly => prefs.reader_tint == "warm",
            Self::AutoDownloadOn => prefs.auto_download,
            Self::AutoDeleteReadOn => prefs.auto_delete_read,
            Self::CustomDohOnly => prefs.doh_provider == "custom",
            Self::DataSaverOnly => prefs.data_saver,
        }
    }

    pub(crate) fn badge_label(self) -> Option<&'static str> {
        match self {
            Self::Always => None,
            Self::PagedOnly => Some("Paged only"),
            Self::PagedDoubleOnly => Some("Double spread"),
            Self::VerticalOnly => Some("Vertical only"),
            Self::GapVisible => Some("Vertical / Double"),
            Self::WarmTintOnly => Some("Warm tint"),
            Self::AutoDownloadOn => Some("Auto-download"),
            Self::AutoDeleteReadOn => Some("Auto-delete read"),
            Self::CustomDohOnly => Some("Custom DoH"),
            Self::DataSaverOnly => Some("Data Saver"),
        }
    }

    pub(crate) fn jump_pill_label(self) -> Option<&'static str> {
        match self {
            Self::Always => None,
            Self::PagedOnly => Some("Switch to Paged"),
            Self::PagedDoubleOnly => Some("Switch to Double"),
            Self::VerticalOnly | Self::GapVisible => Some("Switch to Vertical"),
            Self::WarmTintOnly => Some("Enable Warm tint"),
            Self::AutoDownloadOn => Some("Enable Auto-download"),
            Self::AutoDeleteReadOn => Some("Enable Auto-delete"),
            Self::CustomDohOnly => Some("Select Custom DoH"),
            Self::DataSaverOnly => Some("Enable Data Saver"),
        }
    }

    /// The visible setting row to pulse as fallback when the user clicks the row body without switching modes.
    pub(crate) fn controller_anchor(self, prefs: &Prefs) -> Option<&'static str> {
        match self {
            Self::Always => None,
            Self::PagedOnly | Self::VerticalOnly | Self::GapVisible => Some(ids::RDR_MODE),
            Self::PagedDoubleOnly => {
                if prefs.vertical_reader {
                    Some(ids::RDR_MODE)
                } else {
                    Some(ids::RDR_PAGE_LAYOUT)
                }
            }
            Self::WarmTintOnly => Some(ids::RDR_TINT),
            Self::AutoDownloadOn => Some(ids::DL_AUTO_NEW),
            Self::AutoDeleteReadOn => Some(ids::DL_ADEL_READ),
            Self::CustomDohOnly => Some(ids::ADV_DOH),
            Self::DataSaverOnly => Some(ids::ADV_DATA_SAVER),
        }
    }

    /// Applies the minimum preference change needed so the row becomes visible.
    /// Returns `true` when `SettingsEvent::ApplyNetwork` must be emitted.
    pub(crate) fn apply(self, prefs: &mut Prefs) -> bool {
        match self {
            Self::Always => false,
            Self::PagedOnly => {
                prefs.vertical_reader = false;
                false
            }
            Self::PagedDoubleOnly => {
                prefs.vertical_reader = false;
                if !prefs.double_page && prefs.reader_page_layout != "auto" {
                    prefs.reader_page_layout.clear();
                    prefs.double_page = true;
                }
                false
            }
            Self::VerticalOnly | Self::GapVisible => {
                prefs.vertical_reader = true;
                false
            }
            Self::WarmTintOnly => {
                prefs.reader_tint = "warm".into();
                false
            }
            Self::AutoDownloadOn => {
                prefs.auto_download = true;
                false
            }
            Self::AutoDeleteReadOn => {
                prefs.auto_delete_read = true;
                false
            }
            Self::CustomDohOnly => {
                prefs.doh_provider = "custom".into();
                true
            }
            Self::DataSaverOnly => {
                prefs.data_saver = true;
                true
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SettingEntry {
    pub id: &'static str,
    pub anchor: &'static str,
    pub page: SettingsPage,
    pub section: &'static str,
    pub title: &'static str,
    pub keywords: &'static str,
    pub condition: SettingCondition,
}

pub(crate) const SETTINGS_SCHEMA: &[SettingEntry] = &[
    // Appearance
    SettingEntry { id: "app-theme", anchor: ids::APP_THEME, page: SettingsPage::Appearance, section: "Theme & colors", title: "Theme palette", keywords: "kuro yomi amoled paper catppuccin nord mihon green strawberry tokyo night cotton candy lavender dark light violet", condition: SettingCondition::Always },
    SettingEntry { id: "app-pure-black", anchor: ids::APP_PURE_BLACK, page: SettingsPage::Appearance, section: "Theme & colors", title: "Pure black dark mode", keywords: "amoled oled true black overlay", condition: SettingCondition::Always },
    SettingEntry { id: "app-accent", anchor: ids::APP_ACCENT, page: SettingsPage::Appearance, section: "Theme & colors", title: "Accent color", keywords: "highlight preset swatch color", condition: SettingCondition::Always },
    SettingEntry { id: "app-custom-theme", anchor: ids::APP_CUSTOM_THEME, page: SettingsPage::Appearance, section: "Theme & colors", title: "Custom theme creator", keywords: "json import export colors hex", condition: SettingCondition::Always },
    SettingEntry { id: "app-design-studio", anchor: ids::APP_DESIGN_STUDIO, page: SettingsPage::Appearance, section: "Layout & styling", title: "Design Studio", keywords: "customize layout studio live preview variants 22 component styles json import export copy paste conflict reset", condition: SettingCondition::Always },
    SettingEntry { id: "app-ui-zoom", anchor: ids::APP_UI_ZOOM, page: SettingsPage::Appearance, section: "Layout & styling", title: "UI zoom", keywords: "zoom scale size font scaling dpi 100% reset ctrl plus minus", condition: SettingCondition::Always },
    SettingEntry { id: "app-design-presets", anchor: ids::APP_DESIGN_PRESETS, page: SettingsPage::Appearance, section: "Design Studio", title: "Design presets", keywords: "preset presets builtin custom save duplicate rename delete kuroyomi default crisp editorial soft pill compact power elevated calm stealth minimal", condition: SettingCondition::Always },
    SettingEntry { id: "app-design-edge", anchor: ids::APP_DESIGN_EDGE, page: SettingsPage::Appearance, section: "Design Studio", title: "Edge & surface style", keywords: "pure tinted wash neutral hairline solid fill elevated dot soft glow rim top specular border reset", condition: SettingCondition::Always },
    SettingEntry { id: "app-design-fam-foundation", anchor: ids::APP_DESIGN_FAMILIES, page: SettingsPage::Appearance, section: "Design Studio", title: "Controls & surfaces — Foundations & Chrome", keywords: "tokens spacing radii chrome titlebar sidebar headers section labels", condition: SettingCondition::Always },
    SettingEntry { id: "app-design-fam-controls", anchor: ids::APP_DESIGN_FAMILIES, page: SettingsPage::Appearance, section: "Design Studio", title: "Controls & surfaces — Core Controls", keywords: "buttons toggles switches checkboxes nav controls segmented tabs inputs search palette command", condition: SettingCondition::Always },
    SettingEntry { id: "app-design-fam-surfaces", anchor: ids::APP_DESIGN_FAMILIES, page: SettingsPage::Appearance, section: "Design Studio", title: "Controls & surfaces — Cards, Rows & Screens", keywords: "cards library updates series panel hero rows chapters settings card", condition: SettingCondition::Always },
    SettingEntry { id: "app-design-fam-overlays", anchor: ids::APP_DESIGN_FAMILIES, page: SettingsPage::Appearance, section: "Design Studio", title: "Controls & surfaces — Overlays, Stats & Reader", keywords: "bulk undo toast modals drawers menus stats statistics heatmap reader empty", condition: SettingCondition::Always },
    SettingEntry { id: "app-design-fam-domain", anchor: ids::APP_DESIGN_FAMILIES, page: SettingsPage::Appearance, section: "Design Studio", title: "Controls & surfaces — Filters, Ext, Track & Lock", keywords: "filters genre chips extensions repos trackers applock lock screen", condition: SettingCondition::Always },
    SettingEntry { id: "app-design-overrides", anchor: ids::APP_DESIGN_OVERRIDES, page: SettingsPage::Appearance, section: "Design Studio", title: "Fine-tune layout & shapes", keywords: "radius scale square corner hero cta crisp pill badge shape sidebar counter density compact comfortable spacious stealth privacy filter summary genre strikethrough exclude filmstrip page strip dial picker reset", condition: SettingCondition::Always },
    SettingEntry { id: "app-design-titlebar", anchor: ids::APP_DESIGN_TITLEBAR, page: SettingsPage::Appearance, section: "Design Studio", title: "Titlebar customization", keywords: "titlebar header layout left only center path breadcrumb logo kanji hide show option", condition: SettingCondition::Always },
    SettingEntry { id: "app-design-coming-soon", anchor: ids::APP_DESIGN_COMING_SOON, page: SettingsPage::Appearance, section: "Design Studio", title: "Upcoming styles", keywords: "grayscale text smoothing cleartype subpixel anti-aliasing aa oled dark coming soon planned", condition: SettingCondition::Always },
    SettingEntry { id: "app-design-advanced", anchor: ids::APP_DESIGN_ADVANCED, page: SettingsPage::Appearance, section: "Design Studio", title: "Share or import style code", keywords: "advanced style code json share copy paste clipboard import export", condition: SettingCondition::Always },
    SettingEntry { id: "app-logo-style", anchor: ids::APP_LOGO_STYLE, page: SettingsPage::Appearance, section: "KuroYomi Logo Studio", title: "KuroYomi Logo Studio — design style", keywords: "app icon logo gen brush neon panel eclipse glass hanko cyber peel violet bloom signature rim obsidian flat manga glyph transparent", condition: SettingCondition::Always },
    SettingEntry { id: "app-logo-glyph", anchor: ids::APP_LOGO_GLYPH, page: SettingsPage::Appearance, section: "KuroYomi Logo Studio", title: "KuroYomi Logo Studio — kanji mark", keywords: "kanji mark glyph surprise random icon", condition: SettingCondition::Always },
    SettingEntry { id: "app-logo-mode", anchor: ids::APP_LOGO_MODE, page: SettingsPage::Appearance, section: "KuroYomi Logo Studio", title: "Icon surface", keywords: "transparent glyph auto framed obsidian true black crisp pearl light dark amoled taskbar titlebar", condition: SettingCondition::Always },
    SettingEntry { id: "app-logo-color", anchor: ids::APP_LOGO_COLOR, page: SettingsPage::Appearance, section: "KuroYomi Logo Studio", title: "Icon accent color", keywords: "signature violet follow app accent logo", condition: SettingCondition::Always },
    SettingEntry { id: "app-cover-backdrop", anchor: ids::APP_COVER_BACKDROP, page: SettingsPage::Appearance, section: "Series page & navigation", title: "Cover backdrop", keywords: "series page hero blur banner hide", condition: SettingCondition::Always },
    SettingEntry { id: "app-card-glow", anchor: ids::APP_CARD_GLOW, page: SettingsPage::Appearance, section: "Card glow", title: "Card glow & color diffusion", keywords: "glow wash inner ambient cover color accent intensity hover trigger continue reading hybrid display menu", condition: SettingCondition::Always },
    SettingEntry { id: "app-adaptive-accent", anchor: ids::APP_ADAPTIVE_ACCENT, page: SettingsPage::Appearance, section: "Series page & navigation", title: "Cover-adaptive accent", keywords: "dynamic color tint series", condition: SettingCondition::Always },
    SettingEntry { id: "app-sidebar-items", anchor: ids::APP_SIDEBAR_ITEMS, page: SettingsPage::Appearance, section: "Series page & navigation", title: "Sidebar navigation items", keywords: "hide updates feed history rail", condition: SettingCondition::Always },
    SettingEntry { id: "app-rel-ts", anchor: ids::APP_REL_TS, page: SettingsPage::Appearance, section: "Dates & timestamps", title: "Relative timestamps", keywords: "ago relative date", condition: SettingCondition::Always },
    SettingEntry { id: "app-date-fmt", anchor: ids::APP_DATE_FMT, page: SettingsPage::Appearance, section: "Dates & timestamps", title: "Date format", keywords: "iso dmy mdy short yyyy-mm-dd", condition: SettingCondition::Always },
    SettingEntry { id: "app-time-fmt", anchor: ids::APP_TIME_FMT, page: SettingsPage::Appearance, section: "Dates & timestamps", title: "Time format", keywords: "12h 24h clock history", condition: SettingCondition::Always },
    SettingEntry { id: "app-fonts", anchor: ids::APP_FONTS, page: SettingsPage::Appearance, section: "Fonts", title: "Fonts", keywords: "google fonts display sans mono download typography", condition: SettingCondition::Always },

    // Library
    SettingEntry { id: "lib-start-on", anchor: ids::LIB_START_ON, page: SettingsPage::Library, section: "Display & startup", title: "Open KuroYomi on", keywords: "startup page library updates history category", condition: SettingCondition::Always },
    SettingEntry { id: "lib-count-mode", anchor: ids::LIB_COUNT_MODE, page: SettingsPage::Library, section: "Display & startup", title: "Library badge count", keywords: "new chapters total unread count mode badge display menu", condition: SettingCondition::Always },
    SettingEntry { id: "lib-empty-cats", anchor: ids::LIB_EMPTY_CATS, page: SettingsPage::Library, section: "Display & startup", title: "Show empty categories", keywords: "hide show filter search tabs", condition: SettingCondition::Always },
    SettingEntry { id: "lib-tag-sort", anchor: ids::LIB_TAG_SORT, page: SettingsPage::Library, section: "Display & startup", title: "Tag priority sorting", keywords: "tags genres sort library", condition: SettingCondition::Always },
    SettingEntry { id: "lib-src-badge", anchor: ids::LIB_SRC_BADGE, page: SettingsPage::Library, section: "Display & startup", title: "Source badges", keywords: "circular icon cover", condition: SettingCondition::Always },
    SettingEntry { id: "lib-extra-badges", anchor: ids::LIB_EXTRA_BADGES, page: SettingsPage::Library, section: "Display & startup", title: "Extra cover badges", keywords: "unread language status pills", condition: SettingCondition::Always },
    SettingEntry { id: "lib-scanlator", anchor: ids::LIB_SCANLATOR, page: SettingsPage::Library, section: "Display & startup", title: "Scanlator display", keywords: "compact title full group hidden", condition: SettingCondition::Always },
    SettingEntry { id: "lib-mark-dups", anchor: ids::LIB_MARK_DUPS, page: SettingsPage::Library, section: "Display & startup", title: "Mark duplicate chapters read", keywords: "duplicate scanlator chapters", condition: SettingCondition::Always },
    SettingEntry { id: "lib-categories", anchor: ids::LIB_CATEGORIES, page: SettingsPage::Library, section: "Categories", title: "Categories", keywords: "tabs default hidden reorder rename delete undo shelves", condition: SettingCondition::Always },
    SettingEntry { id: "lib-fetch-meta", anchor: ids::LIB_FETCH_META, page: SettingsPage::Library, section: "Global update", title: "Fetch metadata on add", keywords: "skip add library fast details", condition: SettingCondition::Always },
    SettingEntry { id: "lib-fetch-ch", anchor: ids::LIB_FETCH_CH, page: SettingsPage::Library, section: "Global update", title: "Fetch chapters on add", keywords: "skip add library fast chapters", condition: SettingCondition::Always },
    SettingEntry { id: "lib-auto-refresh", anchor: ids::LIB_AUTO_REFRESH, page: SettingsPage::Library, section: "Global update", title: "Automatic library refresh", keywords: "auto update schedule 12h daily 3 days", condition: SettingCondition::Always },
    SettingEntry { id: "lib-launch-check", anchor: ids::LIB_LAUNCH_CHECK, page: SettingsPage::Library, section: "Global update", title: "Check for updates on startup", keywords: "startup launch open check new chapters", condition: SettingCondition::Always },
    SettingEntry { id: "lib-paused-checks", anchor: ids::LIB_PAUSED_CHECKS, page: SettingsPage::Library, section: "Global update", title: "Paused sources & categories", keywords: "pause skip exclude source category chapter checks", condition: SettingCondition::Always },
    SettingEntry { id: "lib-smart-update", anchor: ids::LIB_SMART_UPDATE, page: SettingsPage::Library, section: "Global update", title: "Smart Update", keywords: "predict median skip schedule", condition: SettingCondition::Always },
    SettingEntry { id: "lib-update-filters", anchor: ids::LIB_UPDATE_FILTERS, page: SettingsPage::Library, section: "Global update", title: "Skip during global update", keywords: "smart update filters skip completed unread not started excluded updates show_excluded_updates", condition: SettingCondition::Always },

    // Reader
    SettingEntry { id: "rdr-mode", anchor: ids::RDR_MODE, page: SettingsPage::Reader, section: "Reading mode & layout", title: "Reading mode", keywords: "paged vertical continuous webtoon rtl ltr", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-auto-webtoon", anchor: ids::RDR_AUTO_WEBTOON, page: SettingsPage::Reader, section: "Reading mode & layout", title: "Auto Webtoon Mode", keywords: "manhwa long strip vertical automatic", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-page-layout", anchor: ids::RDR_PAGE_LAYOUT, page: SettingsPage::Reader, section: "Reading mode & layout", title: "Page layout", keywords: "single double spread auto", condition: SettingCondition::PagedOnly },
    SettingEntry { id: "rdr-page-offset", anchor: ids::RDR_PAGE_OFFSET, page: SettingsPage::Reader, section: "Reading mode & layout", title: "Page offset", keywords: "shift first page cover spread", condition: SettingCondition::PagedDoubleOnly },
    SettingEntry { id: "rdr-invert-double", anchor: ids::RDR_INVERT_DOUBLE, page: SettingsPage::Reader, section: "Reading mode & layout", title: "Invert double-page order", keywords: "swap left right spread", condition: SettingCondition::PagedDoubleOnly },
    SettingEntry { id: "rdr-center-margin", anchor: ids::RDR_CENTER_MARGIN, page: SettingsPage::Reader, section: "Reading mode & layout", title: "Double-page center margin", keywords: "center gutter spread spacing", condition: SettingCondition::PagedDoubleOnly },
    SettingEntry { id: "rdr-page-spacing", anchor: ids::RDR_PAGE_SPACING, page: SettingsPage::Reader, section: "Reading mode & layout", title: "Page spacing", keywords: "gap vertical margin", condition: SettingCondition::GapVisible },
    SettingEntry { id: "rdr-split-wide", anchor: ids::RDR_SPLIT_WIDE, page: SettingsPage::Reader, section: "Reading mode & layout", title: "Split wide spreads", keywords: "double spread landscape split rtl ltr", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-rotate-wide", anchor: ids::RDR_ROTATE_WIDE, page: SettingsPage::Reader, section: "Reading mode & layout", title: "Rotate wide pages", keywords: "landscape spread rotate 90 portrait fit", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-crop-borders", anchor: ids::RDR_CROP_BORDERS, page: SettingsPage::Reader, section: "Reading mode & layout", title: "Crop white/black borders", keywords: "auto crop trim whitespace margin", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-bg", anchor: ids::RDR_BG, page: SettingsPage::Reader, section: "Display & color", title: "Background color", keywords: "black white gray grey sepia auto canvas", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-scale", anchor: ids::RDR_SCALE, page: SettingsPage::Reader, section: "Display & color", title: "Image scaling", keywords: "fit width height original paged", condition: SettingCondition::PagedOnly },
    SettingEntry { id: "rdr-webtoon-width", anchor: ids::RDR_WEBTOON_WIDTH, page: SettingsPage::Reader, section: "Display & color", title: "Webtoon width", keywords: "column width vertical scroll", condition: SettingCondition::VerticalOnly },
    SettingEntry { id: "rdr-smart-scale", anchor: ids::RDR_SMART_SCALE, page: SettingsPage::Reader, section: "Display & color", title: "Smart scale on wide screens", keywords: "ultrawide monitor webtoon column", condition: SettingCondition::VerticalOnly },
    SettingEntry { id: "rdr-side-pad", anchor: ids::RDR_SIDE_PAD, page: SettingsPage::Reader, section: "Display & color", title: "Webtoon side padding", keywords: "horizontal margin padding vertical", condition: SettingCondition::VerticalOnly },
    SettingEntry { id: "rdr-split-tall", anchor: ids::RDR_SPLIT_TALL, page: SettingsPage::Reader, section: "Display & color", title: "Split tall webtoon images", keywords: "tile gpu tall vertical performance", condition: SettingCondition::VerticalOnly },
    SettingEntry { id: "rdr-brightness", anchor: ids::RDR_BRIGHTNESS, page: SettingsPage::Reader, section: "Display & color", title: "Brightness", keywords: "dim night eye comfort", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-tint", anchor: ids::RDR_TINT, page: SettingsPage::Reader, section: "Display & color", title: "Color filter", keywords: "warm sepia grayscale invert tint", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-warm-strength", anchor: ids::RDR_WARM_STRENGTH, page: SettingsPage::Reader, section: "Display & color", title: "Warm tint strength", keywords: "sepia warm intensity overlay", condition: SettingCondition::WarmTintOnly },
    SettingEntry { id: "rdr-tap-zones", anchor: ids::RDR_TAP_ZONES, page: SettingsPage::Reader, section: "Navigation & zoom", title: "Tap zones", keywords: "standard kindle off touch click", condition: SettingCondition::PagedOnly },
    SettingEntry { id: "rdr-vtap-zones", anchor: ids::RDR_VTAP_ZONES, page: SettingsPage::Reader, section: "Navigation & zoom", title: "Vertical tap zones", keywords: "scroll click zones standard kindle", condition: SettingCondition::VerticalOnly },
    SettingEntry { id: "rdr-tap-invert", anchor: ids::RDR_TAP_INVERT, page: SettingsPage::Reader, section: "Navigation & zoom", title: "Invert tap zones", keywords: "swap prev next click", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-tap-smaller", anchor: ids::RDR_TAP_SMALLER, page: SettingsPage::Reader, section: "Navigation & zoom", title: "Smaller tap zones", keywords: "shrink edges larger menu", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-tap-overlay", anchor: ids::RDR_TAP_OVERLAY, page: SettingsPage::Reader, section: "Navigation & zoom", title: "Show tap zones overlay", keywords: "guide click areas paged vertical", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-zoom-start", anchor: ids::RDR_ZOOM_START, page: SettingsPage::Reader, section: "Navigation & zoom", title: "Zoom start position", keywords: "fit top center oversized", condition: SettingCondition::PagedOnly },
    SettingEntry { id: "rdr-keep-zoom", anchor: ids::RDR_KEEP_ZOOM, page: SettingsPage::Reader, section: "Navigation & zoom", title: "Keep zoom across pages", keywords: "lock zoom level", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-dis-zoom-in", anchor: ids::RDR_DIS_ZOOM_IN, page: SettingsPage::Reader, section: "Navigation & zoom", title: "Disable zoom in", keywords: "lock zoom wheel pinch double click max", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-dis-zoom-out", anchor: ids::RDR_DIS_ZOOM_OUT, page: SettingsPage::Reader, section: "Navigation & zoom", title: "Disable zoom out", keywords: "lock zoom shrink min", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-auto-scroll", anchor: ids::RDR_AUTO_SCROLL, page: SettingsPage::Reader, section: "Navigation & zoom", title: "Auto-scroll speed", keywords: "hands free scroll speed vertical", condition: SettingCondition::VerticalOnly },
    SettingEntry { id: "rdr-dis-vzoom", anchor: ids::RDR_DIS_VZOOM, page: SettingsPage::Reader, section: "Navigation & zoom", title: "Disable vertical zoom", keywords: "lock zoom webtoon scroll", condition: SettingCondition::VerticalOnly },
    SettingEntry { id: "rdr-preload", anchor: ids::RDR_PRELOAD, page: SettingsPage::Reader, section: "Behavior, toolbar & OCR", title: "Preload pages ahead", keywords: "prefetch cache ahead pages", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-aggressive", anchor: ids::RDR_AGGRESSIVE, page: SettingsPage::Reader, section: "Behavior, toolbar & OCR", title: "Aggressively load pages", keywords: "background prefetch whole chapter", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-mark-read-pct", anchor: ids::RDR_MARK_READ_PCT, page: SettingsPage::Reader, section: "Behavior, toolbar & OCR", title: "Mark chapter read at", keywords: "percent threshold 75 90 100", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-skip-chapters", anchor: ids::RDR_SKIP_CHAPTERS, page: SettingsPage::Reader, section: "Behavior, toolbar & OCR", title: "Skip chapters", keywords: "skip read filtered jump", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-skip-dups", anchor: ids::RDR_SKIP_DUPS, page: SettingsPage::Reader, section: "Behavior, toolbar & OCR", title: "Skip duplicate chapters", keywords: "duplicate scanlator chapters", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-preserve-pos", anchor: ids::RDR_PRESERVE_POS, page: SettingsPage::Reader, section: "Behavior, toolbar & OCR", title: "Preserve position on read", keywords: "keep page reopened read chapter", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-always-trans", anchor: ids::RDR_ALWAYS_TRANS, page: SettingsPage::Reader, section: "Behavior, toolbar & OCR", title: "Always show chapter transition", keywords: "preview adjacent chapter end card", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-force-hseek", anchor: ids::RDR_FORCE_HSEEK, page: SettingsPage::Reader, section: "Behavior, toolbar & OCR", title: "Force horizontal seekbar", keywords: "scrubber slider horizontal vertical", condition: SettingCondition::VerticalOnly },
    SettingEntry { id: "rdr-bottom-btns", anchor: ids::RDR_BOTTOM_BTNS, page: SettingsPage::Reader, section: "Behavior, toolbar & OCR", title: "Reader bottom buttons", keywords: "toolbar customize bookmark auto-scroll zoom ocr", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-hud", anchor: ids::RDR_HUD, page: SettingsPage::Reader, section: "Behavior, toolbar & OCR", title: "Page indicator HUD", keywords: "overlay chapter page percent bar", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-fullscreen", anchor: ids::RDR_FULLSCREEN, page: SettingsPage::Reader, section: "Behavior, toolbar & OCR", title: "Fullscreen reader", keywords: "f11 hide chrome borderless", condition: SettingCondition::Always },
    SettingEntry { id: "rdr-ocr-lang", anchor: ids::RDR_OCR_LANG, page: SettingsPage::Reader, section: "Behavior, toolbar & OCR", title: "OCR language (Windows Media OCR)", keywords: "japanese korean chinese english yomitan jisho naver guided panels", condition: SettingCondition::Always },

    // Downloads
    SettingEntry { id: "dl-auto-new", anchor: ids::DL_AUTO_NEW, page: SettingsPage::Downloads, section: "Automatic downloads", title: "Download new chapters", keywords: "auto download refresh library offline category always never", condition: SettingCondition::Always },
    SettingEntry { id: "dl-auto-cats", anchor: ids::DL_AUTO_CATS, page: SettingsPage::Downloads, section: "Automatic downloads", title: "Categories to auto-download", keywords: "auto download category uncategorized always never", condition: SettingCondition::AutoDownloadOn },
    SettingEntry { id: "dl-auto-reading", anchor: ids::DL_AUTO_READING, page: SettingsPage::Downloads, section: "Automatic downloads", title: "Auto download while reading", keywords: "download ahead upcoming offline", condition: SettingCondition::Always },
    SettingEntry { id: "dl-folder", anchor: ids::DL_FOLDER, page: SettingsPage::Downloads, section: "Location & format", title: "Downloads folder", keywords: "path directory storage location", condition: SettingCondition::Always },
    SettingEntry { id: "dl-format", anchor: ids::DL_FORMAT, page: SettingsPage::Downloads, section: "Location & format", title: "Download format", keywords: "cbz folder archive pages", condition: SettingCondition::Always },
    SettingEntry { id: "dl-cbz-pw", anchor: ids::DL_CBZ_PW, page: SettingsPage::Downloads, section: "Location & format", title: "CBZ archive password", keywords: "aes encryption password cbz security clear saved remembered", condition: SettingCondition::Always },
    SettingEntry { id: "dl-conc-ch", anchor: ids::DL_CONC_CH, page: SettingsPage::Downloads, section: "Queue & concurrency", title: "Parallel chapter downloads", keywords: "concurrency threads 1 2 3 4", condition: SettingCondition::Always },
    SettingEntry { id: "dl-conc-src", anchor: ids::DL_CONC_SRC, page: SettingsPage::Downloads, section: "Queue & concurrency", title: "Sources downloading at once", keywords: "speed limit sources parallel concurrent cap", condition: SettingCondition::Always },
    SettingEntry { id: "dl-conc-pg", anchor: ids::DL_CONC_PG, page: SettingsPage::Downloads, section: "Queue & concurrency", title: "Parallel page downloads", keywords: "concurrent page threads parallel faster", condition: SettingCondition::Always },
    SettingEntry { id: "dl-page-delay", anchor: ids::DL_PAGE_DELAY, page: SettingsPage::Downloads, section: "Queue & concurrency", title: "Delay between pages", keywords: "speed throttle rate limit slow backoff ms", condition: SettingCondition::Always },
    SettingEntry { id: "dl-skip-queue", anchor: ids::DL_SKIP_QUEUE, page: SettingsPage::Downloads, section: "Queue & concurrency", title: "Skip queue on retry", keywords: "retry failed front jump queue", condition: SettingCondition::Always },
    SettingEntry { id: "dl-group-source", anchor: ids::DL_GROUP_SOURCE, page: SettingsPage::Downloads, section: "Queue & concurrency", title: "Group queue by source", keywords: "group downloads source headers", condition: SettingCondition::Always },
    SettingEntry { id: "dl-adel-read", anchor: ids::DL_ADEL_READ, page: SettingsPage::Downloads, section: "Auto-delete & badges", title: "Auto-delete read chapters", keywords: "remove read chapters cleanup", condition: SettingCondition::Always },
    SettingEntry { id: "dl-adel-manual", anchor: ids::DL_ADEL_MANUAL, page: SettingsPage::Downloads, section: "Auto-delete & badges", title: "Delete after manual mark read", keywords: "remove downloads mark read", condition: SettingCondition::AutoDeleteReadOn },
    SettingEntry { id: "dl-adel-bookmark", anchor: ids::DL_ADEL_BOOKMARK, page: SettingsPage::Downloads, section: "Auto-delete & badges", title: "Keep bookmarked chapters", keywords: "skip auto delete bookmarked", condition: SettingCondition::AutoDeleteReadOn },
    SettingEntry { id: "dl-adel-remove", anchor: ids::DL_ADEL_REMOVE, page: SettingsPage::Downloads, section: "Auto-delete & badges", title: "Auto-delete on library removal", keywords: "delete downloads remove library", condition: SettingCondition::Always },
    SettingEntry { id: "dl-adel-excl-cats", anchor: ids::DL_ADEL_EXCL_CATS, page: SettingsPage::Downloads, section: "Auto-delete & badges", title: "Exclude categories from auto-delete", keywords: "keep category downloads", condition: SettingCondition::AutoDeleteReadOn },
    SettingEntry { id: "dl-badge", anchor: ids::DL_BADGE, page: SettingsPage::Downloads, section: "Auto-delete & badges", title: "Download badge", keywords: "show count cover library", condition: SettingCondition::Always },

    // Tracking
    SettingEntry { id: "trk-services", anchor: ids::TRK_SERVICES, page: SettingsPage::Tracking, section: "Tracking services", title: "Tracking services", keywords: "overview cross-tracker mal myanimelist anilist kitsu shikimori bangumi mangaupdates hikka mangabaka comick sign in token", condition: SettingCondition::Always },
    SettingEntry { id: "trk-auto-link", anchor: ids::TRK_AUTO_LINK, page: SettingsPage::Tracking, section: "Sync behavior", title: "Auto-link tracker on add", keywords: "prompt tracker add library", condition: SettingCondition::Always },
    SettingEntry { id: "trk-mark-read", anchor: ids::TRK_MARK_READ, page: SettingsPage::Tracking, section: "Sync behavior", title: "Update tracker when marked read", keywords: "push progress manual mark read", condition: SettingCondition::Always },
    SettingEntry { id: "trk-two-way", anchor: ids::TRK_TWO_WAY, page: SettingsPage::Tracking, section: "Sync behavior", title: "Two-way tracker sync", keywords: "sync ahead progress tracker", condition: SettingCondition::Always },
    SettingEntry { id: "trk-self-hosted", anchor: ids::TRK_SELF_HOSTED, page: SettingsPage::Tracking, section: "Enhanced self-hosted tracking", title: "Self-hosted server (preview)", keywords: "komga kavita suwayomi enhanced tracker api key connection test preview", condition: SettingCondition::Always },
    SettingEntry { id: "trk-mangadex-rt", anchor: ids::TRK_MANGADEX_RT, page: SettingsPage::Tracking, section: "Source accounts", title: "MangaDex auto-renew auth", keywords: "oauth refresh token mangadex renew", condition: SettingCondition::Always },

    // Connections
    SettingEntry { id: "con-discord-rpc", anchor: ids::CON_DISCORD_RPC, page: SettingsPage::Connections, section: "Discord Rich Presence", title: "Discord Rich Presence", keywords: "rpc ipc local status reading", condition: SettingCondition::Always },
    SettingEntry { id: "con-discord-id", anchor: ids::CON_DISCORD_ID, page: SettingsPage::Connections, section: "Discord Rich Presence", title: "Discord Application ID", keywords: "client id developer app", condition: SettingCondition::Always },
    SettingEntry { id: "con-syncyomi", anchor: ids::CON_SYNCYOMI, page: SettingsPage::Connections, section: "Cross-device sync", title: "SyncYomi", keywords: "sync devices server host api key", condition: SettingCondition::Always },
    SettingEntry { id: "con-syncyomi-qr", anchor: ids::CON_SYNCYOMI, page: SettingsPage::Connections, section: "Cross-device sync", title: "SyncYomi QR pairing", keywords: "qr code scan pair mobile phone json", condition: SettingCondition::Always },

    // Browse
    SettingEntry { id: "brw-local-dir", anchor: ids::BRW_LOCAL_DIR, page: SettingsPage::Browse, section: "Local source", title: "Local source folder", keywords: "cbz zip folder comicinfo local files year month day custom cover", condition: SettingCondition::Always },
    SettingEntry { id: "brw-ext-mem", anchor: ids::BRW_EXT_MEM, page: SettingsPage::Browse, section: "Extensions", title: "Extension memory", keywords: "jvm heap ram", condition: SettingCondition::Always },
    SettingEntry { id: "brw-ext-updates", anchor: ids::BRW_EXT_UPDATES, page: SettingsPage::Browse, section: "Extensions", title: "Extension update banner", keywords: "extensions updates banner notify badge outdated floating", condition: SettingCondition::Always },
    SettingEntry { id: "brw-trusted", anchor: ids::BRW_TRUSTED, page: SettingsPage::Browse, section: "Extensions", title: "Trusted unknown extensions", keywords: "sideload revoke jar extension security", condition: SettingCondition::Always },
    SettingEntry { id: "brw-nsfw", anchor: ids::BRW_NSFW, page: SettingsPage::Browse, section: "Content filter (NSFW)", title: "NSFW filter", keywords: "18+ mature hide sources mixed adult", condition: SettingCondition::Always },
    SettingEntry { id: "brw-nsfw-cats", anchor: ids::BRW_NSFW_CATS, page: SettingsPage::Browse, section: "Content filter (NSFW)", title: "NSFW categories", keywords: "hide adult mature shelves category tags", condition: SettingCondition::Always },

    // Data & storage
    SettingEntry { id: "data-storage-diag", anchor: ids::DATA_STORAGE_DIAG, page: SettingsPage::DataStorage, section: "Storage usage", title: "Storage diagnostics", keywords: "disk usage space breakdown covers pages downloads library.db cache.db webview ebwebview wal host-cache aot clear corrupt json unreadable", condition: SettingCondition::Always },
    SettingEntry { id: "data-covers", anchor: ids::DATA_COVERS, page: SettingsPage::DataStorage, section: "Storage usage", title: "Cover cache", keywords: "clear covers open folder thumbnails", condition: SettingCondition::Always },
    SettingEntry { id: "data-pages", anchor: ids::DATA_PAGES, page: SettingsPage::DataStorage, section: "Storage usage", title: "Page cache", keywords: "cap limit mb gb clear", condition: SettingCondition::Always },
    SettingEntry { id: "data-manual-backup", anchor: ids::DATA_MANUAL_BACKUP, page: SettingsPage::DataStorage, section: "Backups", title: "Manual backup", keywords: "tachibk mihon json native versioned export import", condition: SettingCondition::Always },
    SettingEntry { id: "data-auto-backup", anchor: ids::DATA_AUTO_BACKUP, page: SettingsPage::DataStorage, section: "Backups", title: "Automatic backups", keywords: "schedule daily weekly retain count prune folder", condition: SettingCondition::Always },
    SettingEntry { id: "data-webdav", anchor: ids::DATA_WEBDAV, page: SettingsPage::DataStorage, section: "Cloud backups", title: "WebDAV backup", keywords: "cloud nextcloud owncloud continuous sync 15m", condition: SettingCondition::Always },
    SettingEntry { id: "data-gdrive", anchor: ids::DATA_GDRIVE, page: SettingsPage::DataStorage, section: "Cloud backups", title: "Google Drive backup", keywords: "cloud oauth token drive appdata upload restore", condition: SettingCondition::Always },
    SettingEntry { id: "data-export-list", anchor: ids::DATA_EXPORT_LIST, page: SettingsPage::DataStorage, section: "Exports", title: "Export library list", keywords: "csv markdown list export", condition: SettingCondition::Always },

    // Security & privacy
    SettingEntry { id: "sec-lock", anchor: ids::SEC_LOCK, page: SettingsPage::Security, section: "App lock & Windows Hello", title: "App Lock, Privacy PIN & Windows Hello", keywords: "fingerprint biometric pin lock now idle dpapi encryption hidden categories pbkdf2 unreadable secrets", condition: SettingCondition::Always },
    SettingEntry { id: "sec-hello", anchor: ids::SEC_LOCK, page: SettingsPage::Security, section: "App lock & Windows Hello", title: "Windows Hello biometric unlock", keywords: "hello fingerprint face windows biometric", condition: SettingCondition::Always },
    SettingEntry { id: "sec-incognito", anchor: ids::SEC_INCOGNITO, page: SettingsPage::Security, section: "Privacy", title: "Incognito mode", keywords: "private history tracking pause session", condition: SettingCondition::Always },
    SettingEntry { id: "sec-cbz-enc", anchor: ids::SEC_CBZ_ENC, page: SettingsPage::Security, section: "Privacy", title: "CBZ archive encryption", keywords: "aes 256 password dpapi status", condition: SettingCondition::Always },
    SettingEntry { id: "sec-redact-logs", anchor: ids::SEC_REDACT_LOGS, page: SettingsPage::Security, section: "Privacy", title: "Redact sensitive headers in logs", keywords: "privacy headers tokens cookies", condition: SettingCondition::Always },
    SettingEntry { id: "sec-cookies", anchor: ids::SEC_COOKIES, page: SettingsPage::Security, section: "Privacy", title: "Cookies & WebView data", keywords: "clear cookies cache reset logout cloudflare", condition: SettingCondition::Always },

    // Advanced
    SettingEntry { id: "adv-solver", anchor: ids::ADV_SOLVER, page: SettingsPage::Advanced, section: "Network", title: "Cloudflare solver", keywords: "flaresolverr byparr bypass url network", condition: SettingCondition::Always },
    SettingEntry { id: "adv-ua", anchor: ids::ADV_UA, page: SettingsPage::Advanced, section: "Network", title: "Custom User-Agent", keywords: "user-agent ua browser header network", condition: SettingCondition::Always },
    SettingEntry { id: "adv-doh", anchor: ids::ADV_DOH, page: SettingsPage::Advanced, section: "Network", title: "DNS-over-HTTPS (DoH)", keywords: "cloudflare google quad9 adguard custom dns", condition: SettingCondition::Always },
    SettingEntry { id: "adv-doh-custom", anchor: ids::ADV_DOH, page: SettingsPage::Advanced, section: "Network", title: "Custom DoH endpoint URL", keywords: "custom dns doh url endpoint https", condition: SettingCondition::CustomDohOnly },
    SettingEntry { id: "adv-proxy", anchor: ids::ADV_PROXY, page: SettingsPage::Advanced, section: "Network", title: "HTTP / SOCKS5 proxy", keywords: "proxy socks4 socks5 http https network", condition: SettingCondition::Always },
    SettingEntry { id: "adv-native-certs", anchor: ids::ADV_NATIVE_CERTS, page: SettingsPage::Advanced, section: "Network", title: "Trust OS root certificates", keywords: "tls ssl antivirus corporate native certs", condition: SettingCondition::Always },
    SettingEntry { id: "adv-allow-http", anchor: ids::ADV_ALLOW_HTTP, page: SettingsPage::Advanced, section: "Network", title: "Allow plain http:// for remote servers", keywords: "insecure http credentials opt-in warning https", condition: SettingCondition::Always },
    SettingEntry { id: "adv-data-saver", anchor: ids::ADV_DATA_SAVER, page: SettingsPage::Advanced, section: "Network", title: "Data Saver compression", keywords: "bandwidth jpeg quality webp images", condition: SettingCondition::Always },
    SettingEntry { id: "adv-data-saver-proxy", anchor: ids::ADV_DATA_SAVER, page: SettingsPage::Advanced, section: "Network", title: "Data Saver image proxy", keywords: "wsrv proxy webp compression bandwidth", condition: SettingCondition::DataSaverOnly },
    SettingEntry { id: "adv-log-diag", anchor: ids::ADV_LOG_DIAG, page: SettingsPage::Advanced, section: "Diagnostics & repair", title: "Log level & diagnostics", keywords: "zip logs debug warn error redact export bundle", condition: SettingCondition::Always },
    SettingEntry { id: "adv-maint", anchor: ids::ADV_MAINT, page: SettingsPage::Advanced, section: "Diagnostics & repair", title: "Maintenance & repair", keywords: "reindex downloads clear non-library db reset reader overrides refresh covers browser-only hosts", condition: SettingCondition::Always },
    SettingEntry { id: "adv-maint-reindex", anchor: ids::ADV_MAINT, page: SettingsPage::Advanced, section: "Diagnostics & repair", title: "Reindex downloads", keywords: "repair rescan disk chapters", condition: SettingCondition::Always },
    SettingEntry { id: "adv-maint-clear-db", anchor: ids::ADV_MAINT, page: SettingsPage::Advanced, section: "Diagnostics & repair", title: "Clear non-library DB", keywords: "cleanup database cache", condition: SettingCondition::Always },
    SettingEntry { id: "adv-maint-reset-reader", anchor: ids::ADV_MAINT, page: SettingsPage::Advanced, section: "Diagnostics & repair", title: "Reset reader overrides", keywords: "per-series reader defaults", condition: SettingCondition::Always },
    SettingEntry { id: "adv-maint-browser-only", anchor: ids::ADV_MAINT, page: SettingsPage::Advanced, section: "Diagnostics & repair", title: "Reset browser-only hosts", keywords: "cloudflare browser fetch reset webview fallback", condition: SettingCondition::Always },
    SettingEntry { id: "adv-maint-refresh-covers", anchor: ids::ADV_MAINT, page: SettingsPage::Advanced, section: "Diagnostics & repair", title: "Refresh covers", keywords: "clear refetch artwork", condition: SettingCondition::Always },
    SettingEntry { id: "adv-folders", anchor: ids::ADV_FOLDERS, page: SettingsPage::Advanced, section: "Diagnostics & repair", title: "App folders", keywords: "data downloads local fonts open", condition: SettingCondition::Always },

    // About
    SettingEntry { id: "about-hero", anchor: ids::ABOUT_HERO, page: SettingsPage::About, section: "Overview", title: "Version & build", keywords: "kuroyomi license mpl github upstream", condition: SettingCondition::Always },
    SettingEntry { id: "about-updates", anchor: ids::ABOUT_UPDATES, page: SettingsPage::About, section: "Updates", title: "Updates", keywords: "check release install version github", condition: SettingCondition::Always },
    SettingEntry { id: "about-shortcuts", anchor: ids::ABOUT_SHORTCUTS, page: SettingsPage::About, section: "Shortcuts & data", title: "Keyboard shortcuts & data", keywords: "hotkeys ctrl+k ctrl+, ctrl+/ comma shortcuts data folder", condition: SettingCondition::Always },
];

pub(crate) fn design_group_for_entry(entry_id: &str) -> Option<crate::design::FamilyGroup> {
    match entry_id {
        "app-design-fam-foundation" => Some(crate::design::FamilyGroup::Foundation),
        "app-design-fam-controls" => Some(crate::design::FamilyGroup::Controls),
        "app-design-fam-surfaces" => Some(crate::design::FamilyGroup::Surfaces),
        "app-design-fam-overlays" => Some(crate::design::FamilyGroup::Overlays),
        "app-design-fam-domain" => Some(crate::design::FamilyGroup::Domain),
        _ => None,
    }
}

pub(crate) fn search_entries(query: &str) -> Vec<&'static SettingEntry> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return vec![];
    }
    let tokens: Vec<&str> = q.split_whitespace().collect();
    let mut direct: Vec<(&'static SettingEntry, u8)> = SETTINGS_SCHEMA
        .iter()
        .filter_map(|e| {
            let t = e.title.to_lowercase();
            let s = e.section.to_lowercase();
            let k = e.keywords.to_lowercase();
            if t == q {
                Some((e, 0))
            } else if t.starts_with(&q) {
                Some((e, 1))
            } else if t.contains(&q) {
                Some((e, 2))
            } else if s.contains(&q) || k.contains(&q) {
                Some((e, 3))
            } else if tokens.len() > 1 {
                let hay = format!("{t} {s} {k} {}", e.page.title().to_lowercase());
                tokens.iter().all(|tok| hay.contains(tok)).then_some((e, 4))
            } else {
                None
            }
        })
        .collect();
    if !direct.is_empty() {
        direct.sort_by_key(|&(_, rank)| rank);
        return direct.into_iter().map(|(e, _)| e).collect();
    }
    SETTINGS_SCHEMA
        .iter()
        .filter(|e| {
            e.page.title().to_lowercase().contains(&q)
                || e.page.subtitle().to_lowercase().contains(&q)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    fn page_files_for(page: SettingsPage) -> &'static [&'static str] {
        match page {
            SettingsPage::Appearance => &["appearance.rs", "design_studio.rs"],
            SettingsPage::Library => &["library.rs"],
            SettingsPage::Reader => &["reader.rs"],
            SettingsPage::Downloads => &["downloads.rs"],
            SettingsPage::Tracking => &["tracking.rs"],
            SettingsPage::Connections => &["connections.rs"],
            SettingsPage::Browse => &["browse.rs"],
            SettingsPage::DataStorage => &["data.rs"],
            SettingsPage::Security => &["security.rs"],
            SettingsPage::Advanced => &["advanced.rs"],
            SettingsPage::About => &["about.rs"],
        }
    }

    fn extract_schema_id_refs(source: &str) -> BTreeSet<String> {
        let needle = "schema::ids::";
        let mut out = BTreeSet::new();
        let mut rest = source;
        while let Some(pos) = rest.find(needle) {
            let after = &rest[pos + needle.len()..];
            let end = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(after.len());
            if end > 0 {
                out.insert(after[..end].to_string());
            }
            rest = &after[end..];
        }
        out
    }

    fn const_name_for_anchor(anchor: &str) -> &'static str {
        match anchor {
            ids::APP_THEME => "APP_THEME",
            ids::APP_PURE_BLACK => "APP_PURE_BLACK",
            ids::APP_ACCENT => "APP_ACCENT",
            ids::APP_CUSTOM_THEME => "APP_CUSTOM_THEME",
            ids::APP_DESIGN_STUDIO => "APP_DESIGN_STUDIO",
            ids::APP_UI_ZOOM => "APP_UI_ZOOM",
            ids::APP_DESIGN_PRESETS => "APP_DESIGN_PRESETS",
            ids::APP_DESIGN_EDGE => "APP_DESIGN_EDGE",
            ids::APP_DESIGN_FAMILIES => "APP_DESIGN_FAMILIES",
            ids::APP_DESIGN_OVERRIDES => "APP_DESIGN_OVERRIDES",
            ids::APP_DESIGN_TITLEBAR => "APP_DESIGN_TITLEBAR",
            ids::APP_DESIGN_COMING_SOON => "APP_DESIGN_COMING_SOON",
            ids::APP_DESIGN_ADVANCED => "APP_DESIGN_ADVANCED",
            ids::APP_LOGO_STYLE => "APP_LOGO_STYLE",
            ids::APP_LOGO_GLYPH => "APP_LOGO_GLYPH",
            ids::APP_LOGO_MODE => "APP_LOGO_MODE",
            ids::APP_LOGO_COLOR => "APP_LOGO_COLOR",
            ids::APP_COVER_BACKDROP => "APP_COVER_BACKDROP",
            ids::APP_CARD_GLOW => "APP_CARD_GLOW",
            ids::APP_ADAPTIVE_ACCENT => "APP_ADAPTIVE_ACCENT",
            ids::APP_SIDEBAR_ITEMS => "APP_SIDEBAR_ITEMS",
            ids::APP_REL_TS => "APP_REL_TS",
            ids::APP_DATE_FMT => "APP_DATE_FMT",
            ids::APP_TIME_FMT => "APP_TIME_FMT",
            ids::APP_FONTS => "APP_FONTS",
            ids::LIB_START_ON => "LIB_START_ON",
            ids::LIB_COUNT_MODE => "LIB_COUNT_MODE",
            ids::LIB_EMPTY_CATS => "LIB_EMPTY_CATS",
            ids::LIB_TAG_SORT => "LIB_TAG_SORT",
            ids::LIB_SRC_BADGE => "LIB_SRC_BADGE",
            ids::LIB_EXTRA_BADGES => "LIB_EXTRA_BADGES",
            ids::LIB_SCANLATOR => "LIB_SCANLATOR",
            ids::LIB_MARK_DUPS => "LIB_MARK_DUPS",
            ids::LIB_CATEGORIES => "LIB_CATEGORIES",
            ids::LIB_FETCH_META => "LIB_FETCH_META",
            ids::LIB_FETCH_CH => "LIB_FETCH_CH",
            ids::LIB_AUTO_REFRESH => "LIB_AUTO_REFRESH",
            ids::LIB_LAUNCH_CHECK => "LIB_LAUNCH_CHECK",
            ids::LIB_PAUSED_CHECKS => "LIB_PAUSED_CHECKS",
            ids::LIB_SMART_UPDATE => "LIB_SMART_UPDATE",
            ids::LIB_UPDATE_FILTERS => "LIB_UPDATE_FILTERS",
            ids::RDR_MODE => "RDR_MODE",
            ids::RDR_AUTO_WEBTOON => "RDR_AUTO_WEBTOON",
            ids::RDR_PAGE_LAYOUT => "RDR_PAGE_LAYOUT",
            ids::RDR_PAGE_OFFSET => "RDR_PAGE_OFFSET",
            ids::RDR_INVERT_DOUBLE => "RDR_INVERT_DOUBLE",
            ids::RDR_CENTER_MARGIN => "RDR_CENTER_MARGIN",
            ids::RDR_PAGE_SPACING => "RDR_PAGE_SPACING",
            ids::RDR_SPLIT_WIDE => "RDR_SPLIT_WIDE",
            ids::RDR_ROTATE_WIDE => "RDR_ROTATE_WIDE",
            ids::RDR_CROP_BORDERS => "RDR_CROP_BORDERS",
            ids::RDR_BG => "RDR_BG",
            ids::RDR_SCALE => "RDR_SCALE",
            ids::RDR_WEBTOON_WIDTH => "RDR_WEBTOON_WIDTH",
            ids::RDR_SMART_SCALE => "RDR_SMART_SCALE",
            ids::RDR_SIDE_PAD => "RDR_SIDE_PAD",
            ids::RDR_SPLIT_TALL => "RDR_SPLIT_TALL",
            ids::RDR_BRIGHTNESS => "RDR_BRIGHTNESS",
            ids::RDR_TINT => "RDR_TINT",
            ids::RDR_WARM_STRENGTH => "RDR_WARM_STRENGTH",
            ids::RDR_TAP_ZONES => "RDR_TAP_ZONES",
            ids::RDR_VTAP_ZONES => "RDR_VTAP_ZONES",
            ids::RDR_TAP_INVERT => "RDR_TAP_INVERT",
            ids::RDR_TAP_SMALLER => "RDR_TAP_SMALLER",
            ids::RDR_TAP_OVERLAY => "RDR_TAP_OVERLAY",
            ids::RDR_ZOOM_START => "RDR_ZOOM_START",
            ids::RDR_KEEP_ZOOM => "RDR_KEEP_ZOOM",
            ids::RDR_DIS_ZOOM_IN => "RDR_DIS_ZOOM_IN",
            ids::RDR_DIS_ZOOM_OUT => "RDR_DIS_ZOOM_OUT",
            ids::RDR_AUTO_SCROLL => "RDR_AUTO_SCROLL",
            ids::RDR_DIS_VZOOM => "RDR_DIS_VZOOM",
            ids::RDR_PRELOAD => "RDR_PRELOAD",
            ids::RDR_AGGRESSIVE => "RDR_AGGRESSIVE",
            ids::RDR_MARK_READ_PCT => "RDR_MARK_READ_PCT",
            ids::RDR_SKIP_CHAPTERS => "RDR_SKIP_CHAPTERS",
            ids::RDR_SKIP_DUPS => "RDR_SKIP_DUPS",
            ids::RDR_PRESERVE_POS => "RDR_PRESERVE_POS",
            ids::RDR_ALWAYS_TRANS => "RDR_ALWAYS_TRANS",
            ids::RDR_FORCE_HSEEK => "RDR_FORCE_HSEEK",
            ids::RDR_BOTTOM_BTNS => "RDR_BOTTOM_BTNS",
            ids::RDR_HUD => "RDR_HUD",
            ids::RDR_FULLSCREEN => "RDR_FULLSCREEN",
            ids::RDR_OCR_LANG => "RDR_OCR_LANG",
            ids::DL_AUTO_NEW => "DL_AUTO_NEW",
            ids::DL_AUTO_CATS => "DL_AUTO_CATS",
            ids::DL_AUTO_READING => "DL_AUTO_READING",
            ids::DL_FOLDER => "DL_FOLDER",
            ids::DL_FORMAT => "DL_FORMAT",
            ids::DL_CBZ_PW => "DL_CBZ_PW",
            ids::DL_CONC_CH => "DL_CONC_CH",
            ids::DL_CONC_SRC => "DL_CONC_SRC",
            ids::DL_CONC_PG => "DL_CONC_PG",
            ids::DL_PAGE_DELAY => "DL_PAGE_DELAY",
            ids::DL_SKIP_QUEUE => "DL_SKIP_QUEUE",
            ids::DL_GROUP_SOURCE => "DL_GROUP_SOURCE",
            ids::DL_ADEL_READ => "DL_ADEL_READ",
            ids::DL_ADEL_MANUAL => "DL_ADEL_MANUAL",
            ids::DL_ADEL_BOOKMARK => "DL_ADEL_BOOKMARK",
            ids::DL_ADEL_REMOVE => "DL_ADEL_REMOVE",
            ids::DL_ADEL_EXCL_CATS => "DL_ADEL_EXCL_CATS",
            ids::DL_BADGE => "DL_BADGE",
            ids::TRK_SERVICES => "TRK_SERVICES",
            ids::TRK_AUTO_LINK => "TRK_AUTO_LINK",
            ids::TRK_MARK_READ => "TRK_MARK_READ",
            ids::TRK_TWO_WAY => "TRK_TWO_WAY",
            ids::TRK_SELF_HOSTED => "TRK_SELF_HOSTED",
            ids::TRK_MANGADEX_RT => "TRK_MANGADEX_RT",
            ids::CON_DISCORD_RPC => "CON_DISCORD_RPC",
            ids::CON_DISCORD_ID => "CON_DISCORD_ID",
            ids::CON_SYNCYOMI => "CON_SYNCYOMI",
            ids::BRW_LOCAL_DIR => "BRW_LOCAL_DIR",
            ids::BRW_EXT_MEM => "BRW_EXT_MEM",
            ids::BRW_EXT_UPDATES => "BRW_EXT_UPDATES",
            ids::BRW_TRUSTED => "BRW_TRUSTED",
            ids::BRW_NSFW => "BRW_NSFW",
            ids::BRW_NSFW_CATS => "BRW_NSFW_CATS",
            ids::DATA_STORAGE_DIAG => "DATA_STORAGE_DIAG",
            ids::DATA_COVERS => "DATA_COVERS",
            ids::DATA_PAGES => "DATA_PAGES",
            ids::DATA_MANUAL_BACKUP => "DATA_MANUAL_BACKUP",
            ids::DATA_AUTO_BACKUP => "DATA_AUTO_BACKUP",
            ids::DATA_WEBDAV => "DATA_WEBDAV",
            ids::DATA_GDRIVE => "DATA_GDRIVE",
            ids::DATA_EXPORT_LIST => "DATA_EXPORT_LIST",
            ids::SEC_LOCK => "SEC_LOCK",
            ids::SEC_INCOGNITO => "SEC_INCOGNITO",
            ids::SEC_CBZ_ENC => "SEC_CBZ_ENC",
            ids::SEC_REDACT_LOGS => "SEC_REDACT_LOGS",
            ids::SEC_COOKIES => "SEC_COOKIES",
            ids::ADV_SOLVER => "ADV_SOLVER",
            ids::ADV_UA => "ADV_UA",
            ids::ADV_DOH => "ADV_DOH",
            ids::ADV_PROXY => "ADV_PROXY",
            ids::ADV_NATIVE_CERTS => "ADV_NATIVE_CERTS",
            ids::ADV_ALLOW_HTTP => "ADV_ALLOW_HTTP",
            ids::ADV_DATA_SAVER => "ADV_DATA_SAVER",
            ids::ADV_LOG_DIAG => "ADV_LOG_DIAG",
            ids::ADV_MAINT => "ADV_MAINT",
            ids::ADV_FOLDERS => "ADV_FOLDERS",
            ids::ABOUT_HERO => "ABOUT_HERO",
            ids::ABOUT_UPDATES => "ABOUT_UPDATES",
            ids::ABOUT_SHORTCUTS => "ABOUT_SHORTCUTS",
            other => panic!("unmapped anchor constant: {other}"),
        }
    }

    #[test]
    fn schema_has_100_percent_bidirectional_page_coverage_and_clean_keywords() {
        let mut seen_ids = BTreeSet::new();
        let mut expected_by_page: BTreeMap<usize, BTreeSet<&'static str>> = BTreeMap::new();

        for entry in SETTINGS_SCHEMA {
            assert!(
                seen_ids.insert(entry.id),
                "duplicate schema entry id: {}",
                entry.id
            );
            assert!(!entry.anchor.is_empty(), "empty anchor on {}", entry.id);
            assert!(!entry.section.is_empty(), "empty section on {}", entry.id);
            assert!(!entry.title.is_empty(), "empty title on {}", entry.id);
            assert!(!entry.keywords.is_empty(), "empty keywords on {}", entry.id);
            assert_eq!(
                entry.keywords,
                entry.keywords.to_lowercase(),
                "keywords should be lowercase on {}",
                entry.id
            );
            let mut kw_seen = BTreeSet::new();
            for tok in entry.keywords.split_whitespace() {
                assert!(
                    kw_seen.insert(tok),
                    "duplicate keyword '{tok}' on {}",
                    entry.id
                );
            }
            if entry.condition != SettingCondition::Always {
                assert!(entry.condition.badge_label().is_some());
                assert!(entry.condition.jump_pill_label().is_some());
                assert!(entry.condition.controller_anchor(&Prefs::default()).is_some());
            }
            expected_by_page
                .entry(entry.page as usize)
                .or_default()
                .insert(const_name_for_anchor(entry.anchor));
        }

        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/settings/pages");
        for pg in SettingsPage::ALL {
            let files = page_files_for(pg);
            let mut rendered = BTreeSet::new();
            for file in files {
                let src = std::fs::read_to_string(base.join(file))
                    .unwrap_or_else(|e| panic!("missing {file}: {e}"));
                rendered.extend(extract_schema_id_refs(&src));
            }
            let expected: BTreeSet<String> = expected_by_page
                .get(&(pg as usize))
                .expect("page must have schema entries")
                .iter()
                .map(|s| (*s).to_string())
                .collect();
            assert_eq!(
                rendered, expected,
                "schema anchor mismatch in {files:?}: rendered={rendered:?}, expected={expected:?}"
            );
        }
    }

    #[test]
    fn condition_jump_pills_and_apply_make_hidden_rows_visible() {
        let mut p = Prefs {
            vertical_reader: false,
            double_page: false,
            reader_page_layout: String::new(),
            ..Prefs::default()
        };
        assert!(!SettingCondition::VerticalOnly.is_met(&p));
        assert!(!SettingCondition::PagedDoubleOnly.is_met(&p));
        assert!(!SettingCondition::WarmTintOnly.is_met(&p));
        assert!(!SettingCondition::CustomDohOnly.is_met(&p));
        assert!(!SettingCondition::DataSaverOnly.is_met(&p));

        // Controller anchors must themselves be visible in every failing state.
        let vertical_p = Prefs {
            vertical_reader: true,
            double_page: false,
            reader_page_layout: String::new(),
            ..Prefs::default()
        };
        assert_eq!(SettingCondition::PagedDoubleOnly.controller_anchor(&p), Some(ids::RDR_PAGE_LAYOUT));
        assert_eq!(SettingCondition::PagedDoubleOnly.controller_anchor(&vertical_p), Some(ids::RDR_MODE));
        for cond in [
            SettingCondition::PagedOnly,
            SettingCondition::PagedDoubleOnly,
            SettingCondition::VerticalOnly,
            SettingCondition::GapVisible,
            SettingCondition::WarmTintOnly,
            SettingCondition::AutoDownloadOn,
            SettingCondition::AutoDeleteReadOn,
            SettingCondition::CustomDohOnly,
            SettingCondition::DataSaverOnly,
        ] {
            for state in [&p, &vertical_p] {
                if !cond.is_met(state) {
                    let ctrl = cond.controller_anchor(state).unwrap();
                    let entry = SETTINGS_SCHEMA.iter().find(|e| e.anchor == ctrl).unwrap();
                    assert!(
                        entry.condition.is_met(state),
                        "controller {ctrl} for {cond:?} must be visible"
                    );
                }
            }
        }

        assert!(!SettingCondition::VerticalOnly.apply(&mut p));
        assert!(SettingCondition::VerticalOnly.is_met(&p));
        assert!(!SettingCondition::PagedOnly.is_met(&p));

        assert!(!SettingCondition::PagedDoubleOnly.apply(&mut p));
        assert!(SettingCondition::PagedOnly.is_met(&p));
        assert!(SettingCondition::PagedDoubleOnly.is_met(&p));

        assert!(!SettingCondition::WarmTintOnly.apply(&mut p));
        assert!(SettingCondition::WarmTintOnly.is_met(&p));

        assert!(!SettingCondition::AutoDownloadOn.apply(&mut p));
        assert!(SettingCondition::AutoDownloadOn.is_met(&p));

        assert!(!SettingCondition::AutoDeleteReadOn.apply(&mut p));
        assert!(SettingCondition::AutoDeleteReadOn.is_met(&p));

        assert!(!SettingCondition::GapVisible.is_met(&Prefs { vertical_reader: false, double_page: false, reader_page_layout: String::new(), ..Prefs::default() }));
        assert!(!SettingCondition::GapVisible.apply(&mut p));
        assert!(SettingCondition::GapVisible.is_met(&p));

        assert!(SettingCondition::CustomDohOnly.apply(&mut p));
        assert!(SettingCondition::CustomDohOnly.is_met(&p));

        assert!(SettingCondition::DataSaverOnly.apply(&mut p));
        assert!(SettingCondition::DataSaverOnly.is_met(&p));
    }

    #[test]
    fn search_entries_ranks_exact_and_finds_renamed_rows() {
        let hits = search_entries("hello");
        assert!(hits.iter().any(|e| e.anchor == ids::SEC_LOCK));
        let zoom_in = search_entries("disable zoom in");
        assert_eq!(zoom_in[0].id, "rdr-dis-zoom-in");
        let ui_zoom = search_entries("ui zoom");
        assert_eq!(ui_zoom[0].anchor, ids::APP_UI_ZOOM);
        let fam_trk = search_entries("trackers");
        assert!(fam_trk.iter().any(|e| design_group_for_entry(e.id) == Some(crate::design::FamilyGroup::Domain)));
        let adv_ds = search_entries("style code");
        assert!(adv_ds.iter().any(|e| e.anchor == ids::APP_DESIGN_ADVANCED));
        let aot = search_entries("aot");
        assert_eq!(aot[0].anchor, ids::DATA_STORAGE_DIAG);
        let reindex = search_entries("reindex");
        assert_eq!(reindex[0].anchor, ids::ADV_MAINT);
        let shortcuts = search_entries("ctrl k");
        assert!(shortcuts.iter().any(|e| e.anchor == ids::ABOUT_SHORTCUTS));
        let clear_dl = search_entries("clear downloads");
        assert!(clear_dl.iter().any(|e| e.anchor == ids::DATA_STORAGE_DIAG));
        assert!(!search_entries("appearance").is_empty());
        assert!(search_entries("   ").is_empty());
    }
}
