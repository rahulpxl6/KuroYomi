//! User preferences, library view options, NSFW gates, repos, solver, and page cache settings.

use super::*;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct CardOptions {
    pub columns: usize,
    pub hide_subtitle: bool,
    pub resume_button: bool,
    /// Title clamp on grid cards: 0 = default (2 lines), 1 = 1 line, 2 = 2 lines, 3 = Full (3 lines).
    pub title_lines: u8,
    /// Cover aspect ratio on Standard/Dense/Cover cards: "" = 2:3, "3:4", "1:1".
    pub aspect: String,
    /// Card grid spacing: "" = normal (20px), "tight" (10px), "airy" (28px).
    pub gap: String,
    /// Card container style override: "" = follows Design Studio, "flat", "framed", "scrim".
    pub card_style: String,
    /// Cover badge corner placement: "" = top corners, "split" = tracked badge bottom-left.
    pub badge_pos: String,
    /// Show thin progress bar along bottom edge of Library covers (Lab v2 Tab 22 default: off).
    pub show_progress_bar: bool,
    /// Hide the opaque "CAUGHT UP" / "FINISHED" pill on Library covers.
    pub hide_caught_up_pill: bool,
    /// Dim caught-up Library cards to lower visual noise.
    pub dim_done: bool,
    /// Show compact tracker badge (e.g. "AL", "MAL") on linked Library covers.
    pub show_tracked_badge: bool,
    /// Show compact "LOCAL" / "CBZ" badge on local Library covers.
    pub show_local_badge: bool,
}

impl CardOptions {
    pub fn gap_px(&self) -> f32 {
        match self.gap.as_str() {
            "tight" => 10.,
            "airy" => 28.,
            _ => 20.,
        }
    }

    /// Returns `(clamp_lines, title_height_px)` for grid card titles.
    pub fn title_metrics(&self) -> (usize, f32) {
        match self.title_lines {
            1 => (1, 18.),
            3 => (3, 54.),
            _ => (2, 36.),
        }
    }

    /// Cover height / width ratio for non-Panorama Library grid cards.
    pub fn cover_aspect(&self) -> f32 {
        match self.aspect.as_str() {
            "3:4" => 4. / 3.,
            "1:1" => 1.,
            _ => crate::covers::CARD_H / crate::covers::CARD_W,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct CategoryView {
    pub sort: String,
    pub reversed: bool,
    pub display: String,
    pub size: String,
    pub cards: CardOptions,
    pub filter: String,
    pub filter_or: bool,
    pub tracker_statuses: Vec<i64>,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct LibraryPreset {
    pub id: i64,
    pub name: String,
    pub sort: String,
    pub reversed: bool,
    pub display: String,
    pub size: String,
    pub filter: String,
    pub filter_or: bool,
    pub tracker_statuses: Vec<i64>,
    pub query: String,
    #[serde(default)]
    pub cards: CardOptions,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct FetchTimes {
    pub checked: i64,
    pub fetched: i64,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct MergedSource {
    pub source: String,
    pub source_name: String,
    pub url: String,
    pub title: String,
    pub was_in_library: bool,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct DynamicCategory {
    pub id: i64,
    pub name: String,
    pub query: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct LibraryOptions {
    pub group: String,
    pub separate_views: bool,
    pub cards: CardOptions,
    pub categories: std::collections::BTreeMap<i64, CategoryView>,
    pub times: std::collections::BTreeMap<String, FetchTimes>,
    pub recent_sources: Vec<String>,
    pub updated_at: i64,
    pub merged_sources: std::collections::BTreeMap<String, Vec<MergedSource>>,
    /// When true, active Library filters match with OR instead of AND.
    pub filter_or: bool,
    /// Persisted Global Search history (most recent first, max 8).
    pub recent_global_searches: Vec<String>,
    /// Chapter list sort key: 0 = Source order, 1 = Number, 2 = Upload date, 3 = Alphabetical.
    pub chapter_sort: u8,
    /// Saved query-driven smart categories shown alongside regular categories.
    pub dynamic_categories: Vec<DynamicCategory>,
    /// Custom source categories mapping category name -> sorted source IDs.
    pub source_categories: std::collections::BTreeMap<String, Vec<String>>,
    /// Active canonical tracker-status filter buckets (1..=5).
    pub tracker_statuses: Vec<i64>,
    /// Saved smart filter/sort/display view presets (Mango).
    pub presets: Vec<LibraryPreset>,
    /// Per-series chapter sort override: `(sort_mode, oldest_first)` keyed by `series_key`.
    pub series_chapter_sorts: std::collections::BTreeMap<String, (u8, bool)>,
    /// Per-series included scanlators keyed by `series_key`.
    pub series_scan_include: std::collections::BTreeMap<String, Vec<String>>,
    /// Hide the Continue Reading shelf above the Library grid (`Lab v2` Tab 22 `crShelf`).
    pub hide_cr_shelf: bool,
    /// Hide numeric counts on Library category and smart tabs (`Lab v2` Tab 22 `catCounts`).
    pub hide_cat_counts: bool,
}

impl LibraryOptions {
    pub fn series_key(source: &str, url: &str) -> String {
        format!("{source}\u{1}{url}")
    }

    /// Trims, strips control/bidi/zero-width format chars, and clamps source category names to 64 chars.
    /// Returns `(cleaned, was_truncated)` after stripping format/control chars.
    pub(crate) fn clean_source_cat_name_checked(raw: &str) -> Option<(String, bool)> {
        let stripped: String = raw
            .trim()
            .chars()
            .filter(|c| {
                !c.is_control()
                    && !matches!(
                        *c,
                        '\u{200B}'..='\u{200F}'
                            | '\u{202A}'..='\u{202E}'
                            | '\u{2060}'..='\u{206F}'
                            | '\u{FEFF}'
                    )
            })
            .collect();
        let trimmed_stripped = stripped.trim();
        let truncated = trimmed_stripped.chars().count() > 64;
        let cleaned: String = trimmed_stripped.chars().take(64).collect();
        let trimmed = cleaned.trim();
        (!trimmed.is_empty()).then(|| (trimmed.to_string(), truncated))
    }

    pub(crate) fn clean_source_cat_name(raw: &str) -> Option<String> {
        Self::clean_source_cat_name_checked(raw).map(|(name, _)| name)
    }

    /// Returns `(sort_mode, oldest_first, has_series_override)`.
    pub fn effective_chapter_sort(&self, global_sort: u8, global_asc: bool, source: &str, url: &str) -> (u8, bool, bool) {
        let key = Self::series_key(source, url);
        match self.series_chapter_sorts.get(&key).copied() {
            Some((mode, asc)) => (mode.min(3), asc, true),
            None => (global_sort.min(3), global_asc, false),
        }
    }
}

/// Plain settings with no side effects, changed through `edit_prefs`.
#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Prefs {
    /// Unset means sized for this machine.
    #[serde(default)]
    pub host_heap_mb: Option<u32>,
    #[serde(default)]
    pub vertical_reader: bool,
    /// Paged mode turns pages right to left, as most manga reads.
    #[serde(default)]
    pub right_to_left: bool,
    /// Paged mode shows two pages side by side when neither is a wide spread.
    #[serde(default)]
    pub double_page: bool,
    /// Double mode shows the first page alone, for chapters whose spreads pair one page off.
    #[serde(default)]
    pub shift_pages: bool,
    /// Space in px between side-by-side pages (double mode) and stacked pages (vertical mode).
    #[serde(default)]
    pub page_gap: u32,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    #[serde(default)]
    pub side_sources_collapsed: bool,
    #[serde(default)]
    pub panel_width: Option<f32>,
    #[serde(default)]
    pub auto_download: bool,
    /// Restrict automatic new-chapter downloads to `auto_categories`.
    #[serde(default)]
    pub auto_by_category: bool,
    #[serde(default)]
    pub auto_categories: Vec<i64>,
    /// Skip automatic update check on launch (manual Check still works).
    #[serde(default)]
    pub launch_check_off: bool,
    /// Hide the floating extension-updates banner (sidebar and Browse badges stay active).
    #[serde(default)]
    pub ext_update_banner_off: bool,
    /// Sorted `pkg@ver` signature of extension updates dismissed from the floating banner.
    #[serde(default)]
    pub dismissed_ext_update: String,
    /// Persist the Catalog "Show 18+" toggle across restarts (still bounded by global NSFW settings).
    #[serde(default)]
    pub catalog_show_nsfw: bool,
    /// Source IDs excluded from automatic and full-library chapter checks.
    #[serde(default)]
    pub paused_sources: Vec<String>,
    /// Category IDs excluded from automatic and full-library chapter checks.
    #[serde(default)]
    pub paused_categories: Vec<i64>,
    #[serde(default)]
    pub fonts: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub reader_fullscreen: bool,
    #[serde(default)]
    pub chapters_oldest_first: bool,
    /// No cover behind the series header.
    #[serde(default)]
    pub hide_cover_hero: bool,
    /// Empty for the Library, else "updates", "history" or a category id.
    #[serde(default)]
    pub start_on: String,
    #[serde(default)]
    pub updates_off: bool,
    #[serde(default)]
    pub last_update_check: i64,
    #[serde(default)]
    pub dismissed_update: String,
    #[serde(default)]
    pub source_order: Vec<String>,
    /// Packages of the extensions kept at the top of the sidebar and the installed list
    #[serde(default)]
    pub pinned: Vec<String>,
    /// What a migration leaves behind, and whether it deletes the old downloads
    #[serde(default)]
    pub migrate_skip_chapters: bool,
    #[serde(default)]
    pub migrate_skip_categories: bool,
    #[serde(default)]
    pub migrate_delete_downloads: bool,
    /// Empty means the default folder inside Nano's data.
    #[serde(default)]
    pub download_dir: String,
    #[serde(default)]
    pub download_format: crate::downloads::Format,
    /// Show downloaded chapter counts on Library covers.
    #[serde(default)]
    pub download_badge: bool,
    /// Where NSFW sources are hidden.
    #[serde(default)]
    pub nsfw: Nsfw,
    /// Ids of the sources the repos flag as NSFW, remembered so they stay hidden after their extension is removed.
    #[serde(default)]
    pub nsfw_sources: Vec<String>,
    /// Same, for sources in extensions that mix 18+ content in with the rest.
    #[serde(default)]
    pub mixed_sources: Vec<String>,
    /// Categories marked NSFW, by internal `id`.
    #[serde(default)]
    pub nsfw_categories: Vec<i64>,
    /// Theme preset id ("" or "kuro" for the default warm-dark Kuro theme with Violet accent; "yomi" for dark-void Violet; legacy "nano" maps to "kuro").
    #[serde(default)]
    pub theme: String,
    /// Accent override preset id ("" keeps the theme's accent).
    #[serde(default)]
    pub accent: String,
    /// Tint series page accents from the cover art.
    #[serde(default)]
    pub adaptive_accent: bool,
    /// Persisted Library view state.
    #[serde(default)]
    pub library_filter: String,
    #[serde(default)]
    pub library_sort: String,
    #[serde(default)]
    pub library_reversed: bool,
    /// "", "compact", "cover", or "list".
    #[serde(default)]
    pub library_display: String,
    /// "", "small", or "large".
    #[serde(default)]
    pub library_card_size: String,
    /// Library badge/heading count mode: "" = new chapters (`unread`), "total" = total unread (`not_read`).
    #[serde(default)]
    pub library_count_mode: String,
    /// Show horizontal category tabs with series counts instead of only the dial.
    #[serde(default)]
    pub category_tabs: bool,
    /// Category automatically assigned to newly added library entries.
    #[serde(default)]
    pub default_category: Option<i64>,
    /// Categories hidden from Library tabs until revealed.
    #[serde(default)]
    pub hidden_categories: Vec<i64>,
    /// Show compact source badges on Library covers.
    #[serde(default)]
    pub show_source_badge: bool,
    /// Disable subtle 125° inner card glow diffusion (`Lab v2` Tab 21 Var B: ON by default).
    #[serde(default)]
    pub card_glow_off: bool,
    /// Card glow color source: "" = cover dominant color, "accent" = app accent.
    #[serde(default)]
    pub card_glow_source: String,
    /// Card glow trigger mode: "" = hybrid (always on Continue Reading, hover on grids), "always", "hover".
    #[serde(default)]
    pub card_glow_mode: String,
    /// Card glow opacity percentage: 0 = default 16% (otherwise clamped 5..=45).
    #[serde(default)]
    pub card_glow_intensity: u8,
    /// Show History as a date-grouped list instead of a cover grid.
    #[serde(default)]
    pub history_list: bool,
    /// Reader background: "", "black", "dark", "white", "paper", or "auto".
    #[serde(default)]
    pub reader_bg: String,
    /// Paged scaling: "", "width", "height", or "original".
    #[serde(default)]
    pub reader_scale: String,
    /// Max column width in vertical mode (0 = 900, 9999 = full width).
    #[serde(default)]
    pub reader_column_w: u32,
    /// Show a minimal progress corner indicator while reader controls are hidden.
    #[serde(default)]
    pub reader_hud: bool,
    /// Reader page brightness dim preset (0 = 100%, else 85 / 70 / 55).
    #[serde(default)]
    pub reader_brightness: u32,
    /// Reader colour filter: "", "warm", "grayscale", or "invert".
    #[serde(default)]
    pub reader_tint: String,
    /// Paged tap zone layout: "", "kindle", or "none".
    #[serde(default)]
    pub reader_tap_zones: String,
    /// Vertical auto-scroll speed in px/s (0 = 65).
    #[serde(default)]
    pub auto_scroll_speed: u32,
    /// Updates tab layout: "compact", "cards", "grouped" (default / ""), or "panorama".
    #[serde(default)]
    pub updates_view: String,
    #[serde(default)]
    pub hide_unread_badge: bool,
    #[serde(default)]
    pub show_lang_badge: bool,
    #[serde(default)]
    pub show_status_badge: bool,
    #[serde(default)]
    pub reader_crop_borders: bool,
    #[serde(default)]
    pub reader_split_wide: bool,
    #[serde(default)]
    pub reader_keep_zoom: bool,
    /// "", "fit", "top", or "center".
    #[serde(default)]
    pub reader_zoom_start: String,
    /// Pages to preload ahead (0 = 3).
    #[serde(default)]
    pub reader_preload: u32,
    /// Mark chapter read threshold % (0 = 100%, else 75 or 90).
    #[serde(default)]
    pub reader_mark_read_pct: u32,
    /// Horizontal padding % in vertical reader (0, 5, 10, 15, 20).
    #[serde(default)]
    pub reader_side_padding: u32,
    #[serde(default)]
    pub reader_disable_vertical_zoom: bool,
    /// Warm tint overlay strength in percent (0 = default 28%, else 10..=60).
    #[serde(default)]
    pub reader_warm_strength: u32,
    #[serde(default)]
    pub reader_skip_read: bool,
    #[serde(default)]
    pub reader_skip_duplicates: bool,
    #[serde(default)]
    pub skip_fetch_metadata: bool,
    #[serde(default)]
    pub skip_fetch_chapters: bool,
    #[serde(default)]
    pub smart_updates: bool,
    #[serde(default)]
    pub aggressive_pages: bool,
    #[serde(default)]
    pub split_tall: bool,
    #[serde(default)]
    pub auto_webtoon: bool,
    #[serde(default)]
    pub chapter_numbers: bool,
    #[serde(default)]
    pub show_excluded_updates: bool,
    #[serde(default)]
    pub download_ahead: u32,
    #[serde(default)]
    pub chapter_filter: String,
    #[serde(default)]
    pub library_options: LibraryOptions,
    #[serde(default)]
    pub mark_duplicates_read: bool,
    #[serde(default)]
    pub hide_library_feed: bool,
    #[serde(default)]
    pub hide_library_browse: bool,
    #[serde(default)]
    pub reader_skip_filtered: bool,
    #[serde(default)]
    pub auto_delete_read: bool,
    #[serde(default)]
    pub auto_delete_keep_bookmarked: bool,
    /// Max parallel chapter downloads (0 = 2).
    #[serde(default)]
    pub download_concurrency: u32,
    /// Automatic .tachibk backup interval in hours (0 = off, 24 = daily, 168 = weekly).
    #[serde(default)]
    pub auto_backup_hours: u32,
    /// Auto backups to retain (0 = 5).
    #[serde(default)]
    pub auto_backup_count: u32,
    #[serde(default)]
    pub auto_backup_dir: String,
    #[serde(default)]
    pub last_auto_backup: i64,
    /// Automatic library refresh interval in hours (0 = off).
    #[serde(default)]
    pub auto_update_hours: u32,
    #[serde(default)]
    pub last_library_update: i64,
    #[serde(default)]
    pub update_skip_completed: bool,
    #[serde(default)]
    pub update_skip_with_unread: bool,
    #[serde(default)]
    pub update_skip_not_started: bool,
    /// Custom folder for Local Source CBZ/ZIP/image folders (empty = data_dir/local).
    #[serde(default)]
    pub local_dir: String,
    /// Scanlator label format: "" = full, "title" = group only, "compact" = hidden.
    #[serde(default)]
    pub scanlator_display: String,
    #[serde(default)]
    pub auto_link_tracker: bool,
    /// SHA-256 hash for optional hidden-category privacy lock.
    #[serde(default)]
    pub privacy_pin_hash: String,
    /// JSON list of user-created themes.
    #[serde(default)]
    pub custom_themes_json: String,
    /// Versioned JSON design system specification (`app/src/design.rs`).
    #[serde(default)]
    pub design_spec_json: String,
    /// JSON array of user-saved Design Studio presets (`app/src/design.rs`).
    #[serde(default)]
    pub design_presets_json: String,
    #[serde(default)]
    pub pure_black: bool,
    #[serde(default)]
    pub relative_timestamps: bool,
    /// Opt-out flag so the relative date ladder defaults ON (`Lab v2` Tab 4 `Var A`) for both new and existing DBs.
    #[serde(default)]
    pub absolute_timestamps: bool,
    /// "", "dmy", "mdy", or "short".
    #[serde(default)]
    pub date_format: String,
    #[serde(default)]
    pub custom_user_agent: String,
    #[serde(default)]
    pub auto_delete_on_manual_mark: bool,
    #[serde(default)]
    pub auto_delete_excluded_cats: Vec<i64>,
    #[serde(default)]
    pub reader_hidden_buttons: Vec<String>,
    #[serde(default)]
    pub preserve_position_on_read: bool,
    #[serde(default)]
    pub track_on_mark_read: bool,
    #[serde(default)]
    pub track_two_way_sync: bool,
    #[serde(default)]
    pub discord_rpc: bool,
    #[serde(default)]
    pub discord_client_id: String,
    #[serde(default)]
    pub tag_sort_tags: String,
    #[serde(default)]
    pub show_empty_categories: bool,
    #[serde(default)]
    pub reader_smart_scale: bool,
    #[serde(default)]
    pub reader_invert_double: bool,
    #[serde(default)]
    pub reader_center_margin: u32,
    #[serde(default)]
    pub reader_show_tap_zones: bool,
    /// "", "12h", or "24h".
    #[serde(default)]
    pub time_format: String,
    #[serde(default)]
    pub hide_updates_nav: bool,
    #[serde(default)]
    pub hide_history_nav: bool,
    #[serde(default)]
    pub hide_feed_nav: bool,
    #[serde(default)]
    pub allow_unredacted_logs: bool,
    #[serde(default)]
    pub webdav_url: String,
    #[serde(default)]
    pub webdav_user: String,
    #[serde(default)]
    pub webdav_pass: String,
    /// "", "auto" (double on wide viewports, single on narrow viewports).
    #[serde(default)]
    pub reader_page_layout: String,
    #[serde(default)]
    pub reader_rotate_wide: bool,
    #[serde(default)]
    pub reader_disable_zoom_in: bool,
    #[serde(default)]
    pub reader_disable_zoom_out: bool,
    #[serde(default)]
    pub reader_tap_invert: bool,
    #[serde(default)]
    pub reader_tap_smaller: bool,
    /// "", "standard", or "kindle".
    #[serde(default)]
    pub reader_vertical_tap_zones: String,
    #[serde(default)]
    pub reader_always_transition: bool,
    #[serde(default)]
    pub reader_force_horizontal_seekbar: bool,
    /// Max concurrent page downloads per chapter (0 = 2, range 1..=3).
    #[serde(default)]
    pub download_page_concurrency: u32,
    #[serde(default)]
    pub download_skip_queue_retry: bool,
    #[serde(default)]
    pub download_group_by_source: bool,
    /// Saved offline view sort (`""` = title, `"chapters"`, `"size"`).
    #[serde(default)]
    pub saved_sort: String,
    /// Show Offline downloads as a compact list instead of cover cards.
    #[serde(default)]
    pub saved_list_view: bool,
    /// Max distinct sources downloading at once (0 = no extra limit, 1..=10).
    #[serde(default)]
    pub download_sources_limit: u32,
    /// Optional delay in ms between page downloads (0 = off).
    #[serde(default)]
    pub download_delay_ms: u32,
    /// Opt-in: delete downloaded files after a library removal commits past the undo window.
    #[serde(default)]
    pub auto_delete_on_remove: bool,
    /// Package names of sideloaded extensions explicitly trusted by the user.
    #[serde(default)]
    pub trusted_extensions: Vec<String>,
    /// Show History entries in wide Panorama cover cards instead of vertical Grid/List.
    #[serde(default)]
    pub history_panorama: bool,
    /// Require PIN or Windows Hello on launch (and optionally after idle).
    #[serde(default)]
    pub app_lock_enabled: bool,
    /// Minutes of inactivity before auto-locking (0 = launch only).
    #[serde(default)]
    pub app_lock_idle_mins: u32,
    /// Allow Windows Hello (fingerprint / face / Windows PIN) to unlock App Lock & hidden categories.
    #[serde(default)]
    pub app_lock_hello: bool,
    /// Optional AES-256 password for newly packed and opened CBZ archives (DPAPI-encrypted in DB).
    #[serde(default)]
    pub cbz_password: String,
    /// Per-archive remembered passwords keyed by normalized archive path (DPAPI-encrypted JSON in DB).
    #[serde(default)]
    pub cbz_archive_passwords: std::collections::BTreeMap<String, String>,
    /// Optional Google Drive OAuth Bearer token (DPAPI-encrypted in DB).
    #[serde(default)]
    pub gdrive_token: String,
    /// Continuously sync backup snapshots to WebDAV in the background.
    #[serde(default)]
    pub webdav_auto_sync: bool,
    #[serde(default)]
    pub webdav_last_sync: i64,
    /// Last seen remote WebDAV ETag (or Last-Modified fallback) for conditional sync.
    #[serde(default)]
    pub webdav_last_etag: String,
    /// Self-hosted server type: "komga", "kavita", or "suwayomi".
    #[serde(default)]
    pub self_hosted_kind: String,
    #[serde(default)]
    pub self_hosted_url: String,
    #[serde(default)]
    pub self_hosted_user: String,
    /// API key / password / Bearer token (DPAPI-encrypted in DB).
    #[serde(default)]
    pub self_hosted_key: String,
    /// DNS-over-HTTPS provider: "", "cloudflare", "google", "quad9", "adguard", or "custom".
    #[serde(default)]
    pub doh_provider: String,
    #[serde(default)]
    pub doh_url: String,
    /// Optional HTTP/HTTPS/SOCKS proxy URL for Rust HTTP callers (DPAPI-encrypted in DB).
    #[serde(default)]
    pub proxy_url: String,
    /// Trust OS native root certificates (`rustls-native-certs`) in addition to Mozilla WebPki.
    #[serde(default)]
    pub use_native_certs: bool,
    /// Explicit opt-in allowing plain `http://` outside localhost for remote credentials/proxies.
    #[serde(default)]
    pub allow_insecure_http: bool,
    /// Data Saver image compression/proxy mode.
    #[serde(default)]
    pub data_saver: bool,
    /// Compression quality 40..=90 (0 = 65).
    #[serde(default)]
    pub data_saver_quality: u32,
    #[serde(default)]
    pub data_saver_proxy: String,
    /// Session diagnostic log level: "" (info), "error", "warn", "debug".
    #[serde(default)]
    pub log_level: String,
    /// Optional MangaDex OAuth refresh token for auto-renewal (DPAPI-encrypted in DB).
    #[serde(default)]
    pub mangadex_refresh_token: String,
    /// Renewed MangaDex OAuth access token forwarded to `yomi-host` (DPAPI-encrypted in DB).
    #[serde(default)]
    pub mangadex_access_token: String,
    /// Epoch milliseconds when `mangadex_access_token` expires.
    #[serde(default)]
    pub mangadex_token_expires_at: i64,
    /// Windows Media OCR language tag ("", "ja", "ko", "en-US").
    #[serde(default)]
    pub ocr_lang: String,
    /// App icon mode: "" (auto match theme), "dark" (Obsidian), "amoled" (True Black), "light" (Crisp Pearl).
    #[serde(default)]
    pub app_icon_mode: String,
    /// App icon style: "" (`GlyphOnly` default transparent kanji), "brush", "borderless", "bordered", "neon", "panel", "eclipse",
    /// "glass", "hanko", "cyber", "peel", or "filled".
    #[serde(default)]
    pub app_icon_shape: String,
    /// App icon kanji slug ("" defaults to `"gen"` / `玄`).
    #[serde(default)]
    pub app_icon_glyph: String,
    /// When true, keeps the signature KuroYomi Violet palette instead of tinting to the app accent.
    #[serde(default)]
    pub app_icon_fixed_accent: bool,
    /// off again on next launch
    #[serde(skip)]
    pub incognito: bool,
}

impl Prefs {
    /// Clamps persisted and imported numeric preferences to the single canonical app range.
    /// Explicitly preserves sentinel values (`0` = default, `9999` = full Webtoon column width).
    pub fn clamp_ranges(&mut self) {
        self.page_gap = self.page_gap.min(200);
        self.reader_column_w = if self.reader_column_w == 9999 {
            9999
        } else {
            self.reader_column_w.min(4000)
        };
        self.reader_center_margin = self.reader_center_margin.min(48);
        self.reader_brightness = if self.reader_brightness == 0 {
            0
        } else {
            self.reader_brightness.clamp(45, 100)
        };
        self.reader_warm_strength = if self.reader_warm_strength == 0 {
            0
        } else {
            self.reader_warm_strength.clamp(10, 60)
        };
        self.download_ahead = self.download_ahead.min(5);
        self.download_page_concurrency = self.download_page_concurrency.clamp(0, 3);
        self.download_sources_limit = self.download_sources_limit.min(10);
        self.download_delay_ms = self.download_delay_ms.min(5000);
        self.data_saver_quality = if self.data_saver_quality == 0 {
            0
        } else {
            self.data_saver_quality.clamp(40, 90)
        };
        self.app_lock_idle_mins = self.app_lock_idle_mins.min(240);
        self.card_glow_intensity = if self.card_glow_intensity == 0 || self.card_glow_intensity == 16 {
            0
        } else {
            self.card_glow_intensity.clamp(5, 45)
        };
        self.host_heap_mb = self
            .host_heap_mb
            .map(|mb| mb.clamp(crate::host::MIN_HEAP_MB, 4096));
    }

    /// Whether to display the unified relative date ladder (ON by default unless user turned it off).
    pub fn use_relative_timestamps(&self) -> bool {
        !self.absolute_timestamps
    }

    /// Returns a privacy-safe copy of preferences for diagnostic bundle export.
    pub fn redacted_for_diag(&self) -> Self {
        let mut p = self.clone();
        p.webdav_pass.clear();
        p.gdrive_token.clear();
        p.self_hosted_key.clear();
        p.cbz_password.clear();
        p.cbz_archive_passwords.clear();
        p.mangadex_refresh_token.clear();
        p.mangadex_access_token.clear();
        p.mangadex_token_expires_at = 0;
        p.privacy_pin_hash.clear();
        p.design_presets_json.clear();
        p.custom_themes_json.clear();
        if !p.design_spec_json.trim().is_empty()
            && let Ok((mut spec, _)) = crate::design::validate_import_json(&p.design_spec_json)
            && !crate::design::is_reserved_preset_id(&spec.preset_id)
        {
            spec.preset_id = "custom".to_string();
            p.design_spec_json = crate::design::to_json(&spec);
        }
        p.webdav_url.clear();
        p.webdav_user.clear();
        p.webdav_last_etag.clear();
        p.self_hosted_url.clear();
        p.self_hosted_user.clear();
        p.doh_url.clear();
        p.proxy_url.clear();
        p.data_saver_proxy.clear();
        p.download_dir.clear();
        p.auto_backup_dir.clear();
        p.local_dir.clear();
        p.discord_client_id.clear();
        p.trusted_extensions.clear();
        p.dismissed_ext_update.clear();
        p.library_options.recent_sources.clear();
        p.library_options.recent_global_searches.clear();
        p.library_options.merged_sources.clear();
        p.library_options.dynamic_categories.clear();
        p.library_options.presets.clear();
        p.library_options.series_chapter_sorts.clear();
        p.library_options.series_scan_include.clear();
        p.library_options.source_categories.clear();
        p.hidden_categories.clear();
        p.nsfw_categories.clear();
        p.nsfw_sources.clear();
        p.mixed_sources.clear();
        p.paused_sources.clear();
        p.paused_categories.clear();
        p.auto_categories.clear();
        p
    }

    pub fn toggle_pin(&mut self, pkg: &str) {
        match self.pinned.iter().position(|p| p == pkg) {
            Some(i) => _ = self.pinned.remove(i),
            None => self.pinned.push(pkg.into()),
        }
    }

    /// Whether a series is excluded from new-chapter checks by source or category pause.
    pub fn pauses(&self, s: &Series) -> bool {
        self.paused_sources.contains(&s.source) || s.categories.iter().any(|c| self.paused_categories.contains(c))
    }

    /// Whether new chapters for a series auto-download, honoring per-series Always/Never overrides.
    pub fn downloads(&self, s: &Series) -> bool {
        s.auto_download.unwrap_or_else(|| self.auto_downloads(&s.categories))
    }

    /// Default auto-download decision before any per-series override.
    pub fn auto_downloads(&self, categories: &[i64]) -> bool {
        let categories = if categories.is_empty() { &[NO_CATEGORY] } else { categories };
        self.auto_download && (!self.auto_by_category || categories.iter().any(|c| self.auto_categories.contains(c)))
    }
}

/// Sentinel category ID representing uncategorized series in `auto_categories`.
pub const NO_CATEGORY: i64 = 0;

/// Toggles membership of `item` in `list`.
pub fn flip<T: PartialEq>(list: &mut Vec<T>, item: T) {
    match list.iter().position(|i| *i == item) {
        Some(i) => _ = list.remove(i),
        None => list.push(item),
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Area {
    Library,
    Updates,
    History,
    Downloaded,
    Sources,
    Extensions,
}

/// One switch per place NSFW can show up.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Nsfw {
    /// Hides everywhere, whatever the switches below say.
    pub all: bool,
    /// Counts sources from extensions that mix in 18+ content as NSFW too.
    pub mixed: bool,
    pub library: bool,
    pub updates: bool,
    pub history: bool,
    pub downloaded: bool,
    pub sources: bool,
    pub extensions: bool,
}

impl Default for Nsfw {
    fn default() -> Self {
        Nsfw {
            all: false,
            mixed: true,
            library: false,
            updates: false,
            history: false,
            downloaded: false,
            sources: false,
            extensions: false,
        }
    }
}

impl Nsfw {
    pub fn get(&self, area: Area) -> bool {
        self.all
            || match area {
            Area::Library => self.library,
            Area::Updates => self.updates,
            Area::History => self.history,
            Area::Downloaded => self.downloaded,
            Area::Sources => self.sources,
            Area::Extensions => self.extensions,
        }
    }
}

impl Store {
    pub(crate) fn edit_prefs_direct(&mut self, f: impl FnOnce(&mut Prefs)) {
        f(&mut self.data.prefs);
    }

    pub fn zoom(&self) -> f32 {
        self.data.zoom.unwrap_or(1.)
    }

    pub fn set_zoom(&mut self, z: f32, cx: &mut Context<Self>) {
        self.data.zoom = Some(z);
        self.save_meta(cx);
    }

    pub fn repos(&self) -> &[crate::extensions::Repo] {
        &self.data.repos
    }

    pub fn add_repo(&mut self, repo: crate::extensions::Repo, cx: &mut Context<Self>) {
        self.data.repos.retain(|r| !crate::extensions::same_repo_url(&r.url, &repo.url));
        self.data.repos.push(repo);
        self.save_meta(cx);
        cx.notify();
    }

    pub fn remove_repo(&mut self, url: &str, cx: &mut Context<Self>) {
        self.data.repos.retain(|r| !crate::extensions::same_repo_url(&r.url, url));
        self.save_meta(cx);
        cx.notify();
    }


    pub fn prefs(&self) -> &Prefs {
        &self.data.prefs
    }

    // View-only changes must not invalidate the library's cached chapters on every slider tick.
    pub fn edit_view(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Prefs)) {
        f(&mut self.data.prefs);
        self.save_meta(cx);
    }


    pub fn edit_prefs(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Prefs)) {
        let was_incognito = self.data.prefs.incognito;
        let before = (
            self.data.prefs.nsfw,
            self.data.prefs.nsfw_sources.clone(),
            self.data.prefs.mixed_sources.clone(),
            self.data.prefs.nsfw_categories.clone(),
            self.data.prefs.hidden_categories.clone(),
            self.data.prefs.show_excluded_updates,
        );
        f(&mut self.data.prefs);
        if !was_incognito && self.data.prefs.incognito {
            self.flush_read_event();
            crate::discord::clear();
            crate::webviews::set_incognito(true);
        } else if was_incognito && !self.data.prefs.incognito {
            crate::page_cache::clear_incognito();
            crate::webviews::set_incognito(false);
        }
        let after = (
            &self.data.prefs.nsfw,
            &self.data.prefs.nsfw_sources,
            &self.data.prefs.mixed_sources,
            &self.data.prefs.nsfw_categories,
            &self.data.prefs.hidden_categories,
            self.data.prefs.show_excluded_updates,
        );
        if before.0 != *after.0
            || before.1 != *after.1
            || before.2 != *after.2
            || before.3 != *after.3
            || before.4 != *after.4
            || before.5 != after.5
        {
            self.bump_library_gen();
        }
        self.apply_runtime_prefs();
        self.save_meta(cx);
        cx.notify();
    }

    /// Updates `design_spec_json` and the active `crate::design` snapshot directly without
    /// re-running unrelated network/download/theme runtime configuration or re-parsing JSON.
    pub fn set_design_spec(
        &mut self,
        mut spec: crate::design::DesignSpec,
        preserve_preset_id: bool,
        cx: &mut Context<Self>,
    ) {
        spec.version = crate::design::SCHEMA_VERSION;
        spec.overrides.radius_scale =
            crate::design::normalize_radius_scale(spec.overrides.radius_scale);
        spec.preset_id = crate::design::sanitize_preset_id(&spec.preset_id);
        let customized = spec.customized_count();
        let is_default_id = spec
            .preset_id
            .eq_ignore_ascii_case(crate::design::DEFAULT_PRESET_ID);
        let is_custom_sentinel = spec.preset_id.eq_ignore_ascii_case("custom");
        if customized == 0
            && (!preserve_preset_id
                || spec.preset_id.is_empty()
                || is_default_id
                || is_custom_sentinel
                || crate::design::find_preset(&spec.preset_id, &crate::design::custom_presets()).is_none())
        {
            spec.preset_id = crate::design::DEFAULT_PRESET_ID.to_string();
        } else if customized > 0 && (!preserve_preset_id || is_default_id) {
            spec.preset_id = "custom".to_string();
        }
        let raw = if spec == crate::design::DesignSpec::default() {
            String::new()
        } else {
            crate::design::to_json(&spec)
        };
        crate::design::set_spec_with_raw(spec, raw.clone());
        self.data.prefs.design_spec_json = raw;
        self.save_meta(cx);
        cx.notify();
    }

    /// Validates, normalizes, installs, and persists user-saved Design Studio presets
    /// (`design_presets_json`) without mutating global state on rejected input or re-running
    /// unrelated network/download/theme runtime configuration.
    pub fn set_design_presets_json(
        &mut self,
        json: String,
        cx: &mut Context<Self>,
    ) -> Result<usize, String> {
        let (list, warnings) = crate::design::parse_custom_presets_lenient(&json)?;
        if !warnings.is_empty() {
            tracing::warn!(target: "design", "normalized custom presets on save ({})", warnings.join(" "));
        }
        let normalized = crate::design::encode_custom_presets(&list);
        let count = crate::design::set_custom_presets(&normalized)?;
        self.data.prefs.design_presets_json = normalized;
        self.save_meta(cx);
        cx.notify();
        Ok(count)
    }

    pub(crate) fn apply_runtime_prefs(&self) {
        crate::net::set_redact_logs(!self.data.prefs.allow_unredacted_logs);
        crate::net::configure(
            &self.data.prefs.doh_provider,
            &self.data.prefs.doh_url,
            &self.data.prefs.proxy_url,
            self.data.prefs.use_native_certs,
            self.data.prefs.allow_insecure_http,
            &self.data.prefs.custom_user_agent,
        );
        crate::downloads::set_cbz_password(&self.data.prefs.cbz_password);
        crate::downloads::set_archive_passwords(&self.data.prefs.cbz_archive_passwords);
        crate::downloads::set_sources_limit(self.data.prefs.download_sources_limit);
        crate::downloads::set_page_delay_ms(self.data.prefs.download_delay_ms);
        crate::downloads::set_data_saver(self.data.prefs.data_saver, self.data.prefs.data_saver_quality);
        crate::diag::set_level(&self.data.prefs.log_level);
        crate::app_icon::configure(
            &self.data.prefs.app_icon_mode,
            &self.data.prefs.app_icon_shape,
            &self.data.prefs.app_icon_glyph,
            self.data.prefs.app_icon_fixed_accent,
        );
        if let Err(e) = crate::theme::set_custom_themes(&self.data.prefs.custom_themes_json) {
            tracing::warn!(target: "theme", "{e}");
        }
        crate::theme::set_pure_black(self.data.prefs.pure_black);
        crate::theme::apply(&self.data.prefs.theme, &self.data.prefs.accent);
        if let Err(e) = crate::design::configure(&self.data.prefs.design_spec_json) {
            tracing::warn!(target: "design", "{e}");
        }
        if let Err(e) = crate::design::set_custom_presets(&self.data.prefs.design_presets_json) {
            tracing::warn!(target: "design", "{e}");
        }
        crate::solver::set_url(&self.data.solver_url);
        if let Some(mb) = self.data.page_cache_mb {
            crate::page_cache::set_cap_mb(mb);
        }
    }

    pub fn solver_url(&self) -> &str {
        &self.data.solver_url
    }

    pub fn set_solver_url(&mut self, url: &str, cx: &mut Context<Self>) {
        if self.data.solver_url != url {
            self.data.solver_url = url.to_string();
            crate::solver::set_url(url);
            self.save_meta(cx);
        }
    }

    pub fn page_cache_mb(&self) -> u32 {
        self.data.page_cache_mb.unwrap_or(crate::page_cache::DEFAULT_MB)
    }

    pub fn set_page_cache_mb(&mut self, mb: u32, cx: &mut Context<Self>) {
        self.data.page_cache_mb = Some(mb);
        crate::page_cache::set_cap_mb(mb);
        self.save_meta(cx);
        cx.notify();
    }

        pub fn languages(&self, pkg: &str) -> Option<&Vec<String>> {
        self.data.languages.get(pkg)
    }

    pub fn set_languages(&mut self, pkg: &str, langs: Vec<String>, cx: &mut Context<Self>) {
        self.data.languages.insert(pkg.to_string(), langs);
        self.save_meta(cx);
        cx.notify();
    }

    pub fn sites(&self, pkg: &str) -> Option<&Vec<String>> {
        self.data.sites.get(pkg)
    }

    pub fn set_sites(&mut self, pkg: &str, sites: Vec<String>, cx: &mut Context<Self>) {
        self.data.sites.insert(pkg.to_string(), sites);
        self.save_meta(cx);
        cx.notify();
    }

    /// Cheap content signature for `Catalog`, avoiding rebuilds on unrelated store notifies.
    pub fn catalog_sig(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let p = &self.data.prefs;
        for r in &self.data.repos {
            r.url.hash(&mut h);
            r.name.hash(&mut h);
            r.key.hash(&mut h);
        }
        self.data.repos.len().hash(&mut h);
        p.pinned.hash(&mut h);
        p.nsfw.all.hash(&mut h);
        p.nsfw.sources.hash(&mut h);
        p.nsfw.extensions.hash(&mut h);
        p.nsfw.mixed.hash(&mut h);
        p.nsfw_sources.hash(&mut h);
        p.mixed_sources.hash(&mut h);
        p.trusted_extensions.hash(&mut h);
        p.source_order.hash(&mut h);
        p.catalog_show_nsfw.hash(&mut h);
        let mut langs: Vec<_> = self.data.languages.iter().collect();
        langs.sort_by_key(|(k, _)| *k);
        langs.hash(&mut h);
        let mut sites: Vec<_> = self.data.sites.iter().collect();
        sites.sort_by_key(|(k, _)| *k);
        sites.hash(&mut h);
        h.finish()
    }

}
