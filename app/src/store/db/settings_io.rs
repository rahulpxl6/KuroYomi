//! Settings/repos/categories/trackers serialization, DPAPI/JSON preservation, and group hashing.

use super::{Data, Format, Res};
use rusqlite::types::Value as Sql;
use rusqlite::{Transaction, params};
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

pub(super) fn flag(v: bool) -> Sql {
    Sql::Integer(v as i64)
}

pub(super) fn int(v: i64) -> Sql {
    Sql::Integer(v)
}

pub(super) fn text(v: &str) -> Sql {
    Sql::Text(v.into())
}

/// What `Data` keeps outside the series, as rows. The lists and maps are rows of `setting_items`, a map's empty entries marked by position -1.
#[derive(Debug, Default)]
pub(super) struct Settings {
    scalars: Vec<(&'static str, Sql)>,
    items: Vec<(&'static str, String, i64, Sql)>,
    fonts: Vec<(String, String)>,
}

pub(super) fn format_name(f: Format) -> &'static str {
    match f {
        Format::Pages => "pages",
        Format::Cbz => "cbz",
    }
}

pub(super) fn settings(d: &Data) -> Settings {
    settings_inner(d, false, None)
}

pub(super) fn settings_protected(d: &Data, preserved: &HashMap<String, String>) -> Settings {
    settings_inner(d, true, Some(preserved))
}

pub(super) fn settings_inner(d: &Data, encrypt: bool, preserved: Option<&HashMap<String, String>>) -> Settings {
    let sec = |field: &str, v: &str| {
        if encrypt {
            if v.is_empty()
                && let Some(raw) = preserved.and_then(|m| m.get(field))
            {
                return text(raw);
            }
            text(&crate::security::protect_secret(v))
        } else {
            text(v)
        }
    };
    let json_pref = |field: &str, encoded: String, default_json: &str| {
        if encrypt
            && encoded == default_json
            && let Some(raw) = preserved.and_then(|m| m.get(field))
        {
            return text(raw);
        }
        text(&encoded)
    };
    let default_lib_opts = serde_json::to_string(&crate::store::LibraryOptions::default()).expect("serializable default library settings");
    let (p, n, s) = (&d.prefs, &d.prefs.nsfw, &d.sync);
    let opt = |v: Option<u32>| v.map_or(Sql::Null, |v| int(v as i64));
    let mut out = Settings {
        scalars: vec![
            ("host_heap_mb", opt(p.host_heap_mb)),
            ("vertical_reader", flag(p.vertical_reader)),
            ("right_to_left", flag(p.right_to_left)),
            ("double_page", flag(p.double_page)),
            ("shift_pages", flag(p.shift_pages)),
            ("page_gap", int(p.page_gap as i64)),
            ("sidebar_collapsed", flag(p.sidebar_collapsed)),
            ("side_sources_collapsed", flag(p.side_sources_collapsed)),
            ("panel_width", opt(p.panel_width.filter(|w| w.is_finite() && *w > 0.).map(|w| w.round() as u32))),
            ("auto_download", flag(p.auto_download)),
            ("auto_by_category", flag(p.auto_by_category)),
            ("auto_categories", json_pref("json:auto_categories", serde_json::to_string(&p.auto_categories).expect("serializable categories"), "[]")),
            ("launch_check_off", flag(p.launch_check_off)),
            ("ext_update_banner_off", flag(p.ext_update_banner_off)),
            ("dismissed_ext_update", text(&p.dismissed_ext_update)),
            ("catalog_show_nsfw", flag(p.catalog_show_nsfw)),
            ("paused_sources", json_pref("json:paused_sources", serde_json::to_string(&p.paused_sources).expect("serializable sources"), "[]")),
            ("paused_categories", json_pref("json:paused_categories", serde_json::to_string(&p.paused_categories).expect("serializable categories"), "[]")),
            ("reader_fullscreen", flag(p.reader_fullscreen)),
            ("chapters_oldest_first", flag(p.chapters_oldest_first)),
            ("hide_cover_hero", flag(p.hide_cover_hero)),
            ("updates_off", flag(p.updates_off)),
            ("migrate_skip_chapters", flag(p.migrate_skip_chapters)),
            ("migrate_skip_categories", flag(p.migrate_skip_categories)),
            ("migrate_delete_downloads", flag(p.migrate_delete_downloads)),
            ("last_update_check", int(p.last_update_check)),
            ("dismissed_update", text(&p.dismissed_update)),
            ("download_dir", text(&p.download_dir)),
            ("start_on", text(&p.start_on)),
            ("download_format", text(format_name(p.download_format))),
            ("download_badge", flag(p.download_badge)),
            ("nsfw.all", flag(n.all)),
            ("nsfw.mixed", flag(n.mixed)),
            ("nsfw.library", flag(n.library)),
            ("nsfw.updates", flag(n.updates)),
            ("nsfw.history", flag(n.history)),
            ("nsfw.downloaded", flag(n.downloaded)),
            ("nsfw.sources", flag(n.sources)),
            ("nsfw.extensions", flag(n.extensions)),
            ("theme", text(&p.theme)),
            ("accent", text(&p.accent)),
            ("adaptive_accent", flag(p.adaptive_accent)),
            ("library_filter", text(&p.library_filter)),
            ("library_sort", text(&p.library_sort)),
            ("library_reversed", flag(p.library_reversed)),
            ("library_display", text(&p.library_display)),
            ("library_card_size", text(&p.library_card_size)),
            ("library_count_mode", text(&p.library_count_mode)),
            ("category_tabs", flag(p.category_tabs)),
            ("default_category", p.default_category.map_or(Sql::Null, int)),
            ("show_source_badge", flag(p.show_source_badge)),
            ("history_list", flag(p.history_list)),
            ("reader_bg", text(&p.reader_bg)),
            ("reader_scale", text(&p.reader_scale)),
            ("reader_column_w", int(p.reader_column_w as i64)),
            ("reader_hud", flag(p.reader_hud)),
            ("reader_brightness", int(p.reader_brightness as i64)),
            ("reader_tint", text(&p.reader_tint)),
            ("reader_tap_zones", text(&p.reader_tap_zones)),
            ("auto_scroll_speed", int(p.auto_scroll_speed as i64)),
            ("updates_view", text(&p.updates_view)),
            ("hide_unread_badge", flag(p.hide_unread_badge)),
            ("show_lang_badge", flag(p.show_lang_badge)),
            ("show_status_badge", flag(p.show_status_badge)),
            ("reader_crop_borders", flag(p.reader_crop_borders)),
            ("reader_split_wide", flag(p.reader_split_wide)),
            ("reader_keep_zoom", flag(p.reader_keep_zoom)),
            ("reader_zoom_start", text(&p.reader_zoom_start)),
            ("reader_preload", int(p.reader_preload as i64)),
            ("reader_mark_read_pct", int(p.reader_mark_read_pct as i64)),
            ("reader_side_padding", int(p.reader_side_padding as i64)),
            ("reader_disable_vertical_zoom", flag(p.reader_disable_vertical_zoom)),
            ("reader_warm_strength", int(p.reader_warm_strength as i64)),
            ("reader_skip_read", flag(p.reader_skip_read)),
            ("reader_skip_duplicates", flag(p.reader_skip_duplicates)),
            ("skip_fetch_metadata", flag(p.skip_fetch_metadata)),
            ("skip_fetch_chapters", flag(p.skip_fetch_chapters)),
            ("smart_updates", flag(p.smart_updates)),
            ("aggressive_pages", flag(p.aggressive_pages)),
            ("split_tall", flag(p.split_tall)),
            ("auto_webtoon", flag(p.auto_webtoon)),
            ("chapter_numbers", flag(p.chapter_numbers)),
            ("show_excluded_updates", flag(p.show_excluded_updates)),
            ("download_ahead", int(p.download_ahead as i64)),
            ("chapter_filter", text(&p.chapter_filter)),
            ("library_options", json_pref("json:library_options", serde_json::to_string(&p.library_options).expect("serializable library settings"), &default_lib_opts)),
            ("mark_duplicates_read", flag(p.mark_duplicates_read)),
            ("hide_library_feed", flag(p.hide_library_feed)),
            ("hide_library_browse", flag(p.hide_library_browse)),
            ("reader_skip_filtered", flag(p.reader_skip_filtered)),
            ("auto_delete_read", flag(p.auto_delete_read)),
            ("auto_delete_keep_bookmarked", flag(p.auto_delete_keep_bookmarked)),
            ("download_concurrency", int(p.download_concurrency as i64)),
            ("auto_backup_hours", int(p.auto_backup_hours as i64)),
            ("auto_backup_count", int(p.auto_backup_count as i64)),
            ("auto_backup_dir", text(&p.auto_backup_dir)),
            ("last_auto_backup", int(p.last_auto_backup)),
            ("auto_update_hours", int(p.auto_update_hours as i64)),
            ("last_library_update", int(p.last_library_update)),
            ("update_skip_completed", flag(p.update_skip_completed)),
            ("update_skip_with_unread", flag(p.update_skip_with_unread)),
            ("update_skip_not_started", flag(p.update_skip_not_started)),
            ("local_dir", text(&p.local_dir)),
            ("scanlator_display", text(&p.scanlator_display)),
            ("auto_link_tracker", flag(p.auto_link_tracker)),
            ("privacy_pin_hash", text(&p.privacy_pin_hash)),
            ("custom_themes_json", text(&p.custom_themes_json)),
            ("design_spec_json", text(&p.design_spec_json)),
            ("design_presets_json", text(&p.design_presets_json)),
            ("pure_black", flag(p.pure_black)),
            ("relative_timestamps", flag(p.relative_timestamps)),
            ("absolute_timestamps", flag(p.absolute_timestamps)),
            ("date_format", text(&p.date_format)),
            ("custom_user_agent", text(&p.custom_user_agent)),
            ("auto_delete_on_manual_mark", flag(p.auto_delete_on_manual_mark)),
            ("auto_delete_excluded_cats", json_pref("json:auto_delete_excluded_cats", serde_json::to_string(&p.auto_delete_excluded_cats).expect("serializable categories"), "[]")),
            ("reader_hidden_buttons", json_pref("json:reader_hidden_buttons", serde_json::to_string(&p.reader_hidden_buttons).expect("serializable buttons"), "[]")),
            ("preserve_position_on_read", flag(p.preserve_position_on_read)),
            ("track_on_mark_read", flag(p.track_on_mark_read)),
            ("track_two_way_sync", flag(p.track_two_way_sync)),
            ("discord_rpc", flag(p.discord_rpc)),
            ("discord_client_id", text(&p.discord_client_id)),
            ("tag_sort_tags", text(&p.tag_sort_tags)),
            ("show_empty_categories", flag(p.show_empty_categories)),
            ("reader_smart_scale", flag(p.reader_smart_scale)),
            ("reader_invert_double", flag(p.reader_invert_double)),
            ("reader_center_margin", int(p.reader_center_margin as i64)),
            ("reader_show_tap_zones", flag(p.reader_show_tap_zones)),
            ("time_format", text(&p.time_format)),
            ("hide_updates_nav", flag(p.hide_updates_nav)),
            ("hide_history_nav", flag(p.hide_history_nav)),
            ("hide_feed_nav", flag(p.hide_feed_nav)),
            ("allow_unredacted_logs", flag(p.allow_unredacted_logs)),
            ("webdav_url", text(&p.webdav_url)),
            ("webdav_user", text(&p.webdav_user)),
            ("webdav_pass", sec("webdav_pass", &p.webdav_pass)),
            ("reader_page_layout", text(&p.reader_page_layout)),
            ("reader_rotate_wide", flag(p.reader_rotate_wide)),
            ("reader_disable_zoom_in", flag(p.reader_disable_zoom_in)),
            ("reader_disable_zoom_out", flag(p.reader_disable_zoom_out)),
            ("reader_tap_invert", flag(p.reader_tap_invert)),
            ("reader_tap_smaller", flag(p.reader_tap_smaller)),
            ("reader_vertical_tap_zones", text(&p.reader_vertical_tap_zones)),
            ("reader_always_transition", flag(p.reader_always_transition)),
            ("reader_force_horizontal_seekbar", flag(p.reader_force_horizontal_seekbar)),
            ("download_page_concurrency", int(p.download_page_concurrency as i64)),
            ("download_skip_queue_retry", flag(p.download_skip_queue_retry)),
            ("download_group_by_source", flag(p.download_group_by_source)),
            ("saved_sort", text(&p.saved_sort)),
            ("saved_list_view", flag(p.saved_list_view)),
            ("download_sources_limit", int(p.download_sources_limit as i64)),
            ("download_delay_ms", int(p.download_delay_ms as i64)),
            ("auto_delete_on_remove", flag(p.auto_delete_on_remove)),
            ("trusted_extensions", json_pref("json:trusted_extensions", serde_json::to_string(&p.trusted_extensions).expect("serializable trusted extensions"), "[]")),
            ("history_panorama", flag(p.history_panorama)),
            ("app_lock_enabled", flag(p.app_lock_enabled)),
            ("app_lock_idle_mins", int(p.app_lock_idle_mins as i64)),
            ("app_lock_hello", flag(p.app_lock_hello)),
            ("cbz_password", sec("cbz_password", &p.cbz_password)),
            (
                "cbz_archive_passwords",
                if p.cbz_archive_passwords.is_empty() {
                    sec("cbz_archive_passwords", "")
                } else {
                    sec(
                        "cbz_archive_passwords",
                        &serde_json::to_string(&p.cbz_archive_passwords).unwrap_or_else(|_| "{}".into()),
                    )
                },
            ),
            ("gdrive_token", sec("gdrive_token", &p.gdrive_token)),
            ("webdav_auto_sync", flag(p.webdav_auto_sync)),
            ("webdav_last_sync", int(p.webdav_last_sync)),
            ("webdav_last_etag", text(&p.webdav_last_etag)),
            ("self_hosted_kind", text(&p.self_hosted_kind)),
            ("self_hosted_url", text(&p.self_hosted_url)),
            ("self_hosted_user", text(&p.self_hosted_user)),
            ("self_hosted_key", sec("self_hosted_key", &p.self_hosted_key)),
            ("doh_provider", text(&p.doh_provider)),
            ("doh_url", text(&p.doh_url)),
            ("proxy_url", sec("proxy_url", &p.proxy_url)),
            ("use_native_certs", flag(p.use_native_certs)),
            ("allow_insecure_http", flag(p.allow_insecure_http)),
            ("data_saver", flag(p.data_saver)),
            ("data_saver_quality", int(p.data_saver_quality as i64)),
            ("data_saver_proxy", text(&p.data_saver_proxy)),
            ("log_level", text(&p.log_level)),
            ("mangadex_refresh_token", sec("mangadex_refresh_token", &p.mangadex_refresh_token)),
            ("mangadex_access_token", sec("mangadex_access_token", &p.mangadex_access_token)),
            ("mangadex_token_expires_at", int(p.mangadex_token_expires_at)),
            ("ocr_lang", text(&p.ocr_lang)),
            ("app_icon_mode", text(&p.app_icon_mode)),
            ("app_icon_shape", text(&p.app_icon_shape)),
            ("app_icon_glyph", text(&p.app_icon_glyph)),
            ("app_icon_fixed_accent", flag(p.app_icon_fixed_accent)),
            ("card_glow_off", flag(p.card_glow_off)),
            ("card_glow_source", text(&p.card_glow_source)),
            ("card_glow_mode", text(&p.card_glow_mode)),
            ("card_glow_intensity", int(p.card_glow_intensity as i64)),
            ("zoom", d.zoom.map_or(Sql::Null, |z| Sql::Real(z as f64))),
            ("solver_url", text(&d.solver_url)),
            ("page_cache_mb", opt(d.page_cache_mb)),
            ("categories_changed", flag(d.categories_changed)),
            ("sync.host", text(&s.host)),
            ("sync.key", sec("sync.key", &s.key)),
            ("sync.device_id", text(&s.device_id)),
            ("sync.cursor", int(s.cursor)),
            ("sync.v1_etag", text(&s.v1_etag)),
        ],
        ..Default::default()
    };
    let mut list = |key: &'static str, sub: &str, values: Vec<Sql>| {
        if values.is_empty() {
            out.items.push((key, sub.to_string(), -1, Sql::Null));
        }
        out.items.extend(values.into_iter().enumerate().map(|(i, v)| (key, sub.to_string(), i as i64, v)));
    };
    let strings = |v: &[String]| v.iter().map(|s| text(s)).collect::<Vec<_>>();
    // A plain list that is empty needs no marker, only the entries of a map do.
    for (key, values) in [("source_order", strings(&p.source_order)), ("pinned", strings(&p.pinned)), ("nsfw_sources", strings(&p.nsfw_sources)), ("mixed_sources", strings(&p.mixed_sources)), ("deleted_categories", strings(&d.deleted_categories))] {
        if !values.is_empty() {
            list(key, "", values);
        }
    }
    if !p.nsfw_categories.is_empty() {
        list("nsfw_categories", "", p.nsfw_categories.iter().map(|c| int(*c)).collect());
    }
    if !p.hidden_categories.is_empty() {
        list("hidden_categories", "", p.hidden_categories.iter().map(|c| int(*c)).collect());
    }
    if !d.deleted_category_uids.is_empty() {
        list("deleted_category_uids", "", d.deleted_category_uids.iter().map(|u| int(*u)).collect());
    }
    for (key, map) in [("languages", &d.languages), ("sites", &d.sites)] {
        for (name, values) in map {
            list(key, name, strings(values));
        }
    }
    out.fonts = p.fonts.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    out.items.sort_by(|a, b| (a.0, &a.1, a.2).cmp(&(b.0, &b.1, b.2)));
    out.fonts.sort();
    out
}

pub(super) fn parse_json_pref<T: serde::de::DeserializeOwned + Default>(
    scalars: &HashMap<String, Sql>,
    key: &str,
    preserved: &mut HashMap<String, String>,
) -> T {
    match scalars.get(key) {
        None | Some(Sql::Null) => T::default(),
        Some(Sql::Text(raw)) if raw.trim().is_empty() => T::default(),
        Some(Sql::Text(raw)) => match serde_json::from_str::<T>(raw) {
            Ok(val) => val,
            Err(err) => {
                let msg = format!("Corrupt JSON setting '{key}': {err}; preserving raw value in DB.");
                tracing::error!(target: "store", "{msg}");
                crate::diag::record(1, "store", &msg);
                preserved.insert(format!("json:{key}"), raw.clone());
                T::default()
            }
        },
        Some(other) => {
            let kind = match other {
                Sql::Null => "null",
                Sql::Integer(_) => "integer",
                Sql::Real(_) => "real",
                Sql::Text(_) => "text",
                Sql::Blob(_) => "blob",
            };
            let msg = format!("Unexpected SQL type '{kind}' for JSON setting '{key}'");
            tracing::error!(target: "store", "{msg}");
            crate::diag::record(1, "store", &msg);
            T::default()
        }
    }
}

/// Reads settings back over the defaults, so a key this version doesn't know about yet keeps its default.
pub(super) fn apply_settings(
    d: &mut Data,
    scalars: HashMap<String, Sql>,
    items: Vec<(String, String, Sql)>,
    fonts: Vec<(String, String)>,
    preserved: &mut HashMap<String, String>,
) {
    let on = |k: &str, d: bool| match scalars.get(k) {
        Some(Sql::Integer(v)) => *v != 0,
        _ => d,
    };
    let num = |k: &str, d: i64| match scalars.get(k) {
        Some(Sql::Integer(v)) => *v,
        _ => d,
    };
    let opt = |k: &str, d: Option<u32>| match scalars.get(k) {
        Some(Sql::Integer(v)) => u32::try_from(*v).ok(),
        Some(Sql::Null) => None,
        _ => d,
    };
    let txt = |k: &str, d: &str| match scalars.get(k) {
        Some(Sql::Text(v)) => v.clone(),
        _ => d.to_string(),
    };
    let p = &mut d.prefs;
    p.host_heap_mb = opt("host_heap_mb", p.host_heap_mb);
    p.vertical_reader = on("vertical_reader", p.vertical_reader);
    p.right_to_left = on("right_to_left", p.right_to_left);
    p.double_page = on("double_page", p.double_page);
    p.shift_pages = on("shift_pages", p.shift_pages);
    p.page_gap = num("page_gap", p.page_gap as i64).max(0) as u32;
    p.sidebar_collapsed = on("sidebar_collapsed", p.sidebar_collapsed);
    p.side_sources_collapsed = on("side_sources_collapsed", p.side_sources_collapsed);
    p.panel_width = match scalars.get("panel_width") {
        Some(Sql::Integer(v)) => u32::try_from(*v).ok().filter(|&w| w > 0).map(|w| w as f32),
        Some(Sql::Real(v)) => (v.is_finite() && *v > 0.).then_some(*v as f32),
        Some(Sql::Null) => None,
        _ => p.panel_width,
    };
    p.auto_download = on("auto_download", p.auto_download);
    p.auto_by_category = on("auto_by_category", p.auto_by_category);
    p.auto_categories = parse_json_pref(&scalars, "auto_categories", preserved);
    p.launch_check_off = on("launch_check_off", p.launch_check_off);
    p.ext_update_banner_off = on("ext_update_banner_off", p.ext_update_banner_off);
    p.dismissed_ext_update = txt("dismissed_ext_update", &p.dismissed_ext_update);
    p.catalog_show_nsfw = on("catalog_show_nsfw", p.catalog_show_nsfw);
    p.paused_sources = parse_json_pref(&scalars, "paused_sources", preserved);
    p.paused_categories = parse_json_pref(&scalars, "paused_categories", preserved);
    p.reader_fullscreen = on("reader_fullscreen", p.reader_fullscreen);
    p.chapters_oldest_first = on("chapters_oldest_first", p.chapters_oldest_first);
    p.hide_cover_hero = on("hide_cover_hero", p.hide_cover_hero);
    p.updates_off = on("updates_off", p.updates_off);
    p.migrate_skip_chapters = on("migrate_skip_chapters", p.migrate_skip_chapters);
    p.migrate_skip_categories = on("migrate_skip_categories", p.migrate_skip_categories);
    p.migrate_delete_downloads = on("migrate_delete_downloads", p.migrate_delete_downloads);
    p.last_update_check = num("last_update_check", p.last_update_check);
    p.dismissed_update = txt("dismissed_update", &p.dismissed_update);
    p.download_dir = txt("download_dir", &p.download_dir);
    p.start_on = txt("start_on", &p.start_on);
    p.download_badge = on("download_badge", p.download_badge);
    p.download_format = match scalars.get("download_format") {
        Some(Sql::Text(v)) if v == "cbz" => Format::Cbz,
        Some(Sql::Text(_)) => Format::Pages,
        _ => p.download_format,
    };
    let n = &mut p.nsfw;
    n.all = on("nsfw.all", n.all);
    n.mixed = on("nsfw.mixed", n.mixed);
    n.library = on("nsfw.library", n.library);
    n.updates = on("nsfw.updates", n.updates);
    n.history = on("nsfw.history", n.history);
    n.downloaded = on("nsfw.downloaded", n.downloaded);
    n.sources = on("nsfw.sources", n.sources);
    n.extensions = on("nsfw.extensions", n.extensions);
    p.theme = txt("theme", &p.theme);
    p.accent = txt("accent", &p.accent);
    p.adaptive_accent = on("adaptive_accent", p.adaptive_accent);
    p.library_filter = txt("library_filter", &p.library_filter);
    p.library_sort = txt("library_sort", &p.library_sort);
    p.library_reversed = on("library_reversed", p.library_reversed);
    p.library_display = txt("library_display", &p.library_display);
    p.library_card_size = txt("library_card_size", &p.library_card_size);
    p.library_count_mode = txt("library_count_mode", &p.library_count_mode);
    p.category_tabs = on("category_tabs", p.category_tabs);
    p.default_category = match scalars.get("default_category") {
        Some(Sql::Integer(v)) => Some(*v),
        Some(Sql::Null) => None,
        _ => p.default_category,
    };
    p.show_source_badge = on("show_source_badge", p.show_source_badge);
    p.history_list = on("history_list", p.history_list);
    p.reader_bg = txt("reader_bg", &p.reader_bg);
    p.reader_scale = txt("reader_scale", &p.reader_scale);
    p.reader_column_w = num("reader_column_w", p.reader_column_w as i64).max(0) as u32;
    p.reader_hud = on("reader_hud", p.reader_hud);
    p.reader_brightness = num("reader_brightness", p.reader_brightness as i64).max(0) as u32;
    p.reader_tint = txt("reader_tint", &p.reader_tint);
    p.reader_tap_zones = txt("reader_tap_zones", &p.reader_tap_zones);
    p.auto_scroll_speed = num("auto_scroll_speed", p.auto_scroll_speed as i64).max(0) as u32;
    p.updates_view = txt("updates_view", &p.updates_view);
    p.hide_unread_badge = on("hide_unread_badge", p.hide_unread_badge);
    p.show_lang_badge = on("show_lang_badge", p.show_lang_badge);
    p.show_status_badge = on("show_status_badge", p.show_status_badge);
    p.reader_crop_borders = on("reader_crop_borders", p.reader_crop_borders);
    p.reader_split_wide = on("reader_split_wide", p.reader_split_wide);
    p.reader_keep_zoom = on("reader_keep_zoom", p.reader_keep_zoom);
    p.reader_zoom_start = txt("reader_zoom_start", &p.reader_zoom_start);
    p.reader_preload = num("reader_preload", p.reader_preload as i64).max(0) as u32;
    p.reader_mark_read_pct = num("reader_mark_read_pct", p.reader_mark_read_pct as i64).max(0) as u32;
    p.reader_side_padding = num("reader_side_padding", p.reader_side_padding as i64).max(0) as u32;
    p.reader_disable_vertical_zoom = on("reader_disable_vertical_zoom", p.reader_disable_vertical_zoom);
    p.reader_warm_strength = num("reader_warm_strength", p.reader_warm_strength as i64).max(0) as u32;
    p.reader_skip_read = on("reader_skip_read", p.reader_skip_read);
    p.reader_skip_duplicates = on("reader_skip_duplicates", p.reader_skip_duplicates);
    p.skip_fetch_metadata = on("skip_fetch_metadata", p.skip_fetch_metadata);
    p.skip_fetch_chapters = on("skip_fetch_chapters", p.skip_fetch_chapters);
    p.smart_updates = on("smart_updates", p.smart_updates);
    p.aggressive_pages = on("aggressive_pages", p.aggressive_pages);
    p.split_tall = on("split_tall", p.split_tall);
    p.auto_webtoon = on("auto_webtoon", p.auto_webtoon);
    p.chapter_numbers = on("chapter_numbers", p.chapter_numbers);
    p.show_excluded_updates = on("show_excluded_updates", p.show_excluded_updates);
    p.download_ahead = num("download_ahead", p.download_ahead as i64).clamp(0, 5) as u32;
    p.chapter_filter = txt("chapter_filter", &p.chapter_filter);
    p.library_options = parse_json_pref(&scalars, "library_options", preserved);
    p.mark_duplicates_read = on("mark_duplicates_read", p.mark_duplicates_read);
    p.hide_library_feed = on("hide_library_feed", p.hide_library_feed);
    p.hide_library_browse = on("hide_library_browse", p.hide_library_browse);
    p.reader_skip_filtered = on("reader_skip_filtered", p.reader_skip_filtered);
    p.auto_delete_read = on("auto_delete_read", p.auto_delete_read);
    p.auto_delete_keep_bookmarked = on("auto_delete_keep_bookmarked", p.auto_delete_keep_bookmarked);
    p.download_concurrency = num("download_concurrency", p.download_concurrency as i64).max(0) as u32;
    p.auto_backup_hours = num("auto_backup_hours", p.auto_backup_hours as i64).max(0) as u32;
    p.auto_backup_count = num("auto_backup_count", p.auto_backup_count as i64).max(0) as u32;
    p.auto_backup_dir = txt("auto_backup_dir", &p.auto_backup_dir);
    p.last_auto_backup = num("last_auto_backup", p.last_auto_backup);
    p.auto_update_hours = num("auto_update_hours", p.auto_update_hours as i64).max(0) as u32;
    p.last_library_update = num("last_library_update", p.last_library_update);
    p.update_skip_completed = on("update_skip_completed", p.update_skip_completed);
    p.update_skip_with_unread = on("update_skip_with_unread", p.update_skip_with_unread);
    p.update_skip_not_started = on("update_skip_not_started", p.update_skip_not_started);
    p.local_dir = txt("local_dir", &p.local_dir);
    p.scanlator_display = txt("scanlator_display", &p.scanlator_display);
    p.auto_link_tracker = on("auto_link_tracker", p.auto_link_tracker);
    p.privacy_pin_hash = txt("privacy_pin_hash", &p.privacy_pin_hash);
    p.custom_themes_json = txt("custom_themes_json", &p.custom_themes_json);
    p.design_spec_json = txt("design_spec_json", &p.design_spec_json);
    p.design_presets_json = txt("design_presets_json", &p.design_presets_json);
    p.pure_black = on("pure_black", p.pure_black);
    p.relative_timestamps = on("relative_timestamps", p.relative_timestamps);
    p.absolute_timestamps = on("absolute_timestamps", p.absolute_timestamps);
    p.date_format = txt("date_format", &p.date_format);
    p.custom_user_agent = txt("custom_user_agent", &p.custom_user_agent);
    p.auto_delete_on_manual_mark = on("auto_delete_on_manual_mark", p.auto_delete_on_manual_mark);
    p.auto_delete_excluded_cats = parse_json_pref(&scalars, "auto_delete_excluded_cats", preserved);
    p.reader_hidden_buttons = parse_json_pref(&scalars, "reader_hidden_buttons", preserved);
    p.preserve_position_on_read = on("preserve_position_on_read", p.preserve_position_on_read);
    p.track_on_mark_read = on("track_on_mark_read", p.track_on_mark_read);
    p.track_two_way_sync = on("track_two_way_sync", p.track_two_way_sync);
    p.discord_rpc = on("discord_rpc", p.discord_rpc);
    p.discord_client_id = txt("discord_client_id", &p.discord_client_id);
    p.tag_sort_tags = txt("tag_sort_tags", &p.tag_sort_tags);
    p.show_empty_categories = on("show_empty_categories", p.show_empty_categories);
    p.reader_smart_scale = on("reader_smart_scale", p.reader_smart_scale);
    p.reader_invert_double = on("reader_invert_double", p.reader_invert_double);
    p.reader_center_margin = num("reader_center_margin", p.reader_center_margin as i64).clamp(0, 48) as u32;
    p.reader_show_tap_zones = on("reader_show_tap_zones", p.reader_show_tap_zones);
    p.time_format = txt("time_format", &p.time_format);
    p.hide_updates_nav = on("hide_updates_nav", p.hide_updates_nav);
    p.hide_history_nav = on("hide_history_nav", p.hide_history_nav);
    p.hide_feed_nav = on("hide_feed_nav", p.hide_feed_nav);
    p.allow_unredacted_logs = on("allow_unredacted_logs", p.allow_unredacted_logs);
    p.trusted_extensions = parse_json_pref(&scalars, "trusted_extensions", preserved);
    p.webdav_url = txt("webdav_url", &p.webdav_url);
    p.webdav_user = txt("webdav_user", &p.webdav_user);
    let mut dec = |field: &str, current: &str| {
        let raw = txt(field, current);
        match crate::security::unprotect_secret_checked(&raw) {
            Ok(plain) => plain,
            Err(err) => {
                crate::diag::record(1, "security", &format!("Could not decrypt {field}: {err}; preserving encrypted value in DB."));
                preserved.insert(field.to_string(), raw);
                String::new()
            }
        }
    };
    p.webdav_pass = dec("webdav_pass", &p.webdav_pass);
    p.reader_page_layout = txt("reader_page_layout", &p.reader_page_layout);
    p.reader_rotate_wide = on("reader_rotate_wide", p.reader_rotate_wide);
    p.reader_disable_zoom_in = on("reader_disable_zoom_in", p.reader_disable_zoom_in);
    p.reader_disable_zoom_out = on("reader_disable_zoom_out", p.reader_disable_zoom_out);
    p.reader_tap_invert = on("reader_tap_invert", p.reader_tap_invert);
    p.reader_tap_smaller = on("reader_tap_smaller", p.reader_tap_smaller);
    p.reader_vertical_tap_zones = txt("reader_vertical_tap_zones", &p.reader_vertical_tap_zones);
    p.reader_always_transition = on("reader_always_transition", p.reader_always_transition);
    p.reader_force_horizontal_seekbar = on("reader_force_horizontal_seekbar", p.reader_force_horizontal_seekbar);
    p.download_page_concurrency = num("download_page_concurrency", p.download_page_concurrency as i64).clamp(0, 3) as u32;
    p.download_skip_queue_retry = on("download_skip_queue_retry", p.download_skip_queue_retry);
    p.download_group_by_source = on("download_group_by_source", p.download_group_by_source);
    p.saved_sort = txt("saved_sort", &p.saved_sort);
    p.saved_list_view = on("saved_list_view", p.saved_list_view);
    p.download_sources_limit = num("download_sources_limit", p.download_sources_limit as i64).clamp(0, 10) as u32;
    p.download_delay_ms = num("download_delay_ms", p.download_delay_ms as i64).clamp(0, 5000) as u32;
    p.auto_delete_on_remove = on("auto_delete_on_remove", p.auto_delete_on_remove);
    p.history_panorama = on("history_panorama", p.history_panorama);
    p.app_lock_enabled = on("app_lock_enabled", p.app_lock_enabled);
    p.app_lock_idle_mins = num("app_lock_idle_mins", p.app_lock_idle_mins as i64).clamp(0, 240) as u32;
    p.app_lock_hello = on("app_lock_hello", p.app_lock_hello);
    p.cbz_password = dec("cbz_password", &p.cbz_password);
    let mut preserve_cbz_map: Option<String> = None;
    {
        let raw_pw_map = dec("cbz_archive_passwords", "");
        if !raw_pw_map.is_empty() {
            match serde_json::from_str::<std::collections::BTreeMap<String, String>>(&raw_pw_map) {
                Ok(map) => p.cbz_archive_passwords = map,
                Err(_) => {
                    crate::diag::record(1, "security", "Could not parse cbz_archive_passwords; preserving stored value in DB.");
                    preserve_cbz_map = Some(txt("cbz_archive_passwords", ""));
                }
            }
        }
    }
    p.gdrive_token = dec("gdrive_token", &p.gdrive_token);
    p.webdav_auto_sync = on("webdav_auto_sync", p.webdav_auto_sync);
    p.webdav_last_sync = num("webdav_last_sync", p.webdav_last_sync);
    p.webdav_last_etag = txt("webdav_last_etag", &p.webdav_last_etag);
    p.self_hosted_kind = txt("self_hosted_kind", &p.self_hosted_kind);
    p.self_hosted_url = txt("self_hosted_url", &p.self_hosted_url);
    p.self_hosted_user = txt("self_hosted_user", &p.self_hosted_user);
    p.self_hosted_key = dec("self_hosted_key", &p.self_hosted_key);
    p.doh_provider = txt("doh_provider", &p.doh_provider);
    p.doh_url = txt("doh_url", &p.doh_url);
    p.proxy_url = dec("proxy_url", &p.proxy_url);
    p.use_native_certs = on("use_native_certs", p.use_native_certs);
    p.allow_insecure_http = on("allow_insecure_http", p.allow_insecure_http);
    p.data_saver = on("data_saver", p.data_saver);
    p.data_saver_quality = num("data_saver_quality", p.data_saver_quality as i64).clamp(0, 95) as u32;
    p.data_saver_proxy = txt("data_saver_proxy", &p.data_saver_proxy);
    p.log_level = txt("log_level", &p.log_level);
    p.mangadex_refresh_token = dec("mangadex_refresh_token", &p.mangadex_refresh_token);
    p.mangadex_access_token = dec("mangadex_access_token", &p.mangadex_access_token);
    p.mangadex_token_expires_at = num("mangadex_token_expires_at", p.mangadex_token_expires_at);
    p.ocr_lang = txt("ocr_lang", &p.ocr_lang);
    p.app_icon_mode = txt("app_icon_mode", &p.app_icon_mode);
    p.app_icon_shape = txt("app_icon_shape", &p.app_icon_shape);
    p.app_icon_glyph = txt("app_icon_glyph", &p.app_icon_glyph);
    p.app_icon_fixed_accent = on("app_icon_fixed_accent", p.app_icon_fixed_accent);
    p.card_glow_off = on("card_glow_off", p.card_glow_off);
    p.card_glow_source = txt("card_glow_source", &p.card_glow_source);
    p.card_glow_mode = txt("card_glow_mode", &p.card_glow_mode);
    p.card_glow_intensity = num("card_glow_intensity", p.card_glow_intensity as i64).clamp(0, 45) as u8;
    p.clamp_ranges();
    d.zoom = match scalars.get("zoom") {
        Some(Sql::Real(z)) => Some(*z as f32),
        Some(Sql::Null) => None,
        _ => d.zoom,
    };
    d.solver_url = txt("solver_url", &d.solver_url);
    d.page_cache_mb = opt("page_cache_mb", d.page_cache_mb);
    d.categories_changed = on("categories_changed", d.categories_changed);
    d.sync.host = txt("sync.host", &d.sync.host);
    d.sync.key = dec("sync.key", &d.sync.key);
    drop(dec);
    if let Some(raw) = preserve_cbz_map {
        preserved.insert("cbz_archive_passwords".to_string(), raw);
    }
    d.sync.device_id = txt("sync.device_id", &d.sync.device_id);
    d.sync.cursor = num("sync.cursor", d.sync.cursor);
    d.sync.v1_etag = txt("sync.v1_etag", &d.sync.v1_etag);
    d.prefs.fonts = fonts.into_iter().collect();
    for (key, sub, value) in items {
        let word = || if let Sql::Text(t) = &value { Some(t.clone()) } else { None };
        match key.as_str() {
            "source_order" => d.prefs.source_order.extend(word()),
            "pinned" => d.prefs.pinned.extend(word()),
            "nsfw_sources" => d.prefs.nsfw_sources.extend(word()),
            "mixed_sources" => d.prefs.mixed_sources.extend(word()),
            "deleted_categories" => d.deleted_categories.extend(word()),
            "nsfw_categories" => {
                if let Sql::Integer(c) = value {
                    d.prefs.nsfw_categories.push(c);
                }
            }
            "hidden_categories" => {
                if let Sql::Integer(c) = value {
                    d.prefs.hidden_categories.push(c);
                }
            }
            "deleted_category_uids" => {
                if let Sql::Integer(u) = value {
                    d.deleted_category_uids.push(u);
                }
            }
            "languages" | "sites" => {
                let map = if key == "languages" { &mut d.languages } else { &mut d.sites };
                let entry = map.entry(sub).or_default();
                entry.extend(word());
            }
            _ => {}
        }
    }
}

/// Replaces the rows of the small tables, which are cheap enough to rewrite whole when any of them changes.
pub(super) fn write_group(tx: &Transaction, group: &str, d: &Data, preserved: &HashMap<String, String>) -> Res<()> {
    match group {
        "settings" => {
            let s = settings_protected(d, preserved);
            for t in ["settings", "setting_items", "fonts"] {
                tx.execute(&format!("DELETE FROM {t}"), [])?;
            }
            let mut put = tx.prepare_cached("INSERT INTO settings(key, value) VALUES(?1, ?2)")?;
            for (k, v) in &s.scalars {
                put.execute(params![k, v])?;
            }
            let mut put = tx.prepare_cached("INSERT INTO setting_items(key, sub, pos, value) VALUES(?1, ?2, ?3, ?4)")?;
            for (k, sub, pos, v) in &s.items {
                put.execute(params![k, sub, pos, v])?;
            }
            let mut put = tx.prepare_cached("INSERT INTO fonts(key, value) VALUES(?1, ?2)")?;
            for (k, v) in &s.fonts {
                put.execute(params![k, v])?;
            }
        }
        "repos" => {
            tx.execute("DELETE FROM repos", [])?;
            let mut put = tx.prepare_cached("INSERT INTO repos(pos, url, name, key) VALUES(?1, ?2, ?3, ?4)")?;
            for (i, r) in d.repos.iter().enumerate() {
                put.execute(params![i as i64, r.url, r.name, r.key])?;
            }
        }
        "categories" => {
            // Upsert instead of DELETE-all so ON DELETE CASCADE never wipes surviving series_categories rows.
            let keep: HashSet<i64> = d.categories.iter().map(|c| c.id).collect();
            let existing: Vec<i64> = tx
                .prepare("SELECT id FROM categories")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            let mut del = tx.prepare_cached("DELETE FROM categories WHERE id = ?1")?;
            for id in &existing {
                if !keep.contains(id) {
                    del.execute(params![id])?;
                }
            }
            let min_db: i64 = tx.query_row("SELECT COALESCE(MIN(MIN(pos, sort)), 0) FROM categories", [], |r| r.get(0))?;
            let min_in = d.categories.iter().map(|c| c.order).min().unwrap_or(0);
            let park_base = min_db.min(min_in).min(0).saturating_sub(1);
            let mut park = tx.prepare_cached("UPDATE categories SET pos = ?2, sort = ?2, name = ?3, uid = 0 WHERE id = ?1")?;
            for (idx, id) in existing.iter().filter(|id| keep.contains(id)).enumerate() {
                let slot = park_base.saturating_sub(idx as i64);
                park.execute(params![id, slot, format!("\u{1}tmp\u{1}{id}")])?;
            }
            let mut put = tx.prepare_cached(
                "INSERT INTO categories(id, pos, name, sort, flags, uid, version, modified) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(id) DO UPDATE SET pos = excluded.pos, name = excluded.name, sort = excluded.sort, flags = excluded.flags, uid = excluded.uid, version = excluded.version, modified = excluded.modified",
            )?;
            for (i, c) in d.categories.iter().enumerate() {
                put.execute(params![c.id, i as i64, c.name, c.order, c.flags, c.uid, c.version, c.modified])?;
            }
        }
        _ => {
            tx.execute("DELETE FROM trackers", [])?;
            let mut put = tx.prepare_cached("INSERT INTO trackers(tracker, access, refresh, expires, user, user_id, score_format) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)")?;
            for (id, l) in &d.trackers {
                let access = if l.access.is_empty()
                    && let Some(raw) = preserved.get(&format!("tracker:{id}:access"))
                {
                    raw.clone()
                } else {
                    crate::security::protect_secret(&l.access)
                };
                let refresh = if l.refresh.is_empty()
                    && let Some(raw) = preserved.get(&format!("tracker:{id}:refresh"))
                {
                    raw.clone()
                } else {
                    crate::security::protect_secret(&l.refresh)
                };
                put.execute(params![id, access, refresh, l.expires, l.user, l.user_id, l.score_format])?;
            }
        }
    }
    Ok(())
}

pub(super) fn hash_sql(h: &mut DefaultHasher, v: &Sql) {
    match v {
        Sql::Null => 0u8.hash(h),
        Sql::Integer(i) => {
            1u8.hash(h);
            i.hash(h);
        }
        Sql::Real(f) => {
            2u8.hash(h);
            f.to_bits().hash(h);
        }
        Sql::Text(t) => {
            3u8.hash(h);
            t.hash(h);
        }
        Sql::Blob(b) => {
            4u8.hash(h);
            b.hash(h);
        }
    }
}

/// Typed group hashes — never formats plaintext secrets with `{:?}`.
pub(super) fn group_hashes(d: &Data) -> [(&'static str, u64); 4] {
    let mut sh = DefaultHasher::new();
    let s = settings(d);
    s.scalars.len().hash(&mut sh);
    for (k, v) in &s.scalars {
        k.hash(&mut sh);
        hash_sql(&mut sh, v);
    }
    s.items.len().hash(&mut sh);
    for (k, sub, pos, v) in &s.items {
        k.hash(&mut sh);
        sub.hash(&mut sh);
        pos.hash(&mut sh);
        hash_sql(&mut sh, v);
    }
    s.fonts.hash(&mut sh);

    let mut rh = DefaultHasher::new();
    d.repos.len().hash(&mut rh);
    for r in &d.repos {
        r.url.hash(&mut rh);
        r.name.hash(&mut rh);
        r.key.hash(&mut rh);
    }

    let mut ch = DefaultHasher::new();
    d.categories.len().hash(&mut ch);
    for c in &d.categories {
        c.id.hash(&mut ch);
        c.name.hash(&mut ch);
        c.order.hash(&mut ch);
        c.flags.hash(&mut ch);
        c.uid.hash(&mut ch);
        c.version.hash(&mut ch);
        c.modified.hash(&mut ch);
    }

    let mut th = DefaultHasher::new();
    d.trackers.len().hash(&mut th);
    for (id, l) in &d.trackers {
        id.hash(&mut th);
        l.access.hash(&mut th);
        l.refresh.hash(&mut th);
        l.expires.hash(&mut th);
        l.user.hash(&mut th);
        l.user_id.hash(&mut th);
        l.score_format.hash(&mut th);
    }

    [
        ("settings", sh.finish()),
        ("repos", rh.finish()),
        ("categories", ch.finish()),
        ("trackers", th.finish()),
    ]
}

/// Partition of preserved unreadable DB entries exposed for explicit user cleanup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreservedKind {
    Secrets,
    CorruptJson,
}

pub(super) fn preserved_is_json(key: &str) -> bool {
    key.starts_with("json:")
}

pub fn preserved_label(key: &str) -> String {
    match key {
        "webdav_pass" => "WebDAV password".into(),
        "cbz_password" => "CBZ archive password".into(),
        "cbz_archive_passwords" => "Remembered archive passwords".into(),
        "gdrive_token" => "Google Drive token".into(),
        "self_hosted_key" => "Self-hosted API key".into(),
        "mangadex_refresh_token" => "MangaDex refresh token".into(),
        "mangadex_access_token" => "MangaDex access token".into(),
        "proxy_url" => "HTTP / SOCKS5 proxy URL".into(),
        "sync.key" => "SyncYomi API key".into(),
        "json:library_options" => "Library view options (library_options)".into(),
        "json:auto_delete_excluded_cats" => "Auto-delete excluded categories".into(),
        "json:reader_hidden_buttons" => "Reader hidden toolbar buttons".into(),
        "json:trusted_extensions" => "Trusted unknown extensions".into(),
        _ => {
            if let Some(rest) = key.strip_prefix("tracker:")
                && let Some((id_str, field)) = rest.split_once(':')
            {
                let tname = id_str
                    .parse::<i64>()
                    .ok()
                    .map(crate::track::name)
                    .unwrap_or(id_str);
                return format!("{tname} {field} token");
            }
            if let Some(rest) = key.strip_prefix("json:") {
                return format!("JSON setting '{rest}'");
            }
            key.to_string()
        }
    }
}

pub(super) fn prune_preserved_secrets<'a>(preserved: &mut HashMap<String, String>, d: &Data, groups: impl IntoIterator<Item = &'a str>) {
    for group in groups {
        match group {
            "settings" => {
                for (field, val) in [
                    ("webdav_pass", d.prefs.webdav_pass.as_str()),
                    ("cbz_password", d.prefs.cbz_password.as_str()),
                    ("cbz_archive_passwords", if d.prefs.cbz_archive_passwords.is_empty() { "" } else { "set" }),
                    ("gdrive_token", d.prefs.gdrive_token.as_str()),
                    ("self_hosted_key", d.prefs.self_hosted_key.as_str()),
                    ("mangadex_refresh_token", d.prefs.mangadex_refresh_token.as_str()),
                    ("mangadex_access_token", d.prefs.mangadex_access_token.as_str()),
                    ("proxy_url", d.prefs.proxy_url.as_str()),
                    ("sync.key", d.sync.key.as_str()),
                ] {
                    if !val.is_empty() {
                        preserved.remove(field);
                    }
                }
                for (field, current, default) in [
                    (
                        "json:library_options",
                        serde_json::to_string(&d.prefs.library_options).ok(),
                        serde_json::to_string(&crate::store::LibraryOptions::default()).ok(),
                    ),
                    (
                        "json:auto_delete_excluded_cats",
                        serde_json::to_string(&d.prefs.auto_delete_excluded_cats).ok(),
                        Some("[]".to_string()),
                    ),
                    (
                        "json:reader_hidden_buttons",
                        serde_json::to_string(&d.prefs.reader_hidden_buttons).ok(),
                        Some("[]".to_string()),
                    ),
                    (
                        "json:trusted_extensions",
                        serde_json::to_string(&d.prefs.trusted_extensions).ok(),
                        Some("[]".to_string()),
                    ),
                ] {
                    if current.is_some() && current != default {
                        preserved.remove(field);
                    }
                }
            }
            "trackers" => {
                preserved.retain(|k, _| {
                    let Some(rest) = k.strip_prefix("tracker:") else { return true };
                    let Some((id_str, _)) = rest.split_once(':') else { return true };
                    id_str.parse::<i64>().is_ok_and(|id| d.trackers.contains_key(&id))
                });
                for (id, l) in &d.trackers {
                    if !l.access.is_empty() {
                        preserved.remove(&format!("tracker:{id}:access"));
                    }
                    if !l.refresh.is_empty() {
                        preserved.remove(&format!("tracker:{id}:refresh"));
                    }
                }
            }
            _ => {}
        }
    }
}
