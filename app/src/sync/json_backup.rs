//! Versioned native KuroYomi JSON backup export and restore (excluding secrets).

use crate::store::{
    Category, Prefs, ReadEvent, SavedSearch, Series, SeriesOverride, SessionStat, Store,
    merge_reader_prefs_into,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Serialize, Deserialize)]
struct OverrideEntry {
    source: String,
    url: String,
    #[serde(rename = "override")]
    ov: SeriesOverride,
}

/// Snapshot taken cheaply on the UI thread so JSON backup encoding and DB reads run off the UI thread.
pub struct BackupJsonSnapshot {
    series: Vec<(Series, String)>,
    categories: Vec<Category>,
    prefs: Prefs,
    zoom: Option<f32>,
    solver_url: String,
    page_cache_mb: Option<u32>,
    repos: Vec<crate::extensions::Repo>,
    languages: HashMap<String, Vec<String>>,
    sites: HashMap<String, Vec<String>>,
    overrides: Vec<OverrideEntry>,
    saved_searches: Vec<SavedSearch>,
    load_chapters: super::proto::ChaptersLoader,
    load_read_events: Box<dyn Fn() -> Vec<ReadEvent> + Send>,
    load_sessions: Box<dyn Fn() -> Vec<SessionStat> + Send>,
}

fn strip_url_userinfo(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Some((scheme, rest)) = trimmed.split_once("://") {
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(end);
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        return format!("{scheme}://{host}{tail}");
    }
    trimmed.to_string()
}

fn strip_url_secrets(raw: &str) -> String {
    let no_user = strip_url_userinfo(raw);
    match no_user.split_once(['?', '#']) {
        Some((base, _)) => base.to_string(),
        None => no_user,
    }
}

fn clear_secrets(prefs: &mut Prefs) {
    prefs.webdav_pass.clear();
    prefs.webdav_last_etag.clear();
    prefs.privacy_pin_hash.clear();
    prefs.cbz_password.clear();
    prefs.cbz_archive_passwords.clear();
    prefs.gdrive_token.clear();
    prefs.self_hosted_key.clear();
    prefs.mangadex_refresh_token.clear();
    prefs.mangadex_access_token.clear();
    prefs.mangadex_token_expires_at = 0;
    prefs.proxy_url.clear();
    prefs.data_saver_proxy.clear();
    prefs.webdav_url = strip_url_secrets(&prefs.webdav_url);
    prefs.self_hosted_url = strip_url_secrets(&prefs.self_hosted_url);
    prefs.doh_url = strip_url_secrets(&prefs.doh_url);
}

fn restore_local_secrets_and_runtime(dst: &mut Prefs, local: &Prefs) {
    // Secrets & security-sensitive endpoints/flags must never be redirected or weakened by an imported backup.
    dst.webdav_url = local.webdav_url.clone();
    dst.webdav_user = local.webdav_user.clone();
    dst.webdav_pass = local.webdav_pass.clone();
    dst.self_hosted_kind = local.self_hosted_kind.clone();
    dst.self_hosted_url = local.self_hosted_url.clone();
    dst.self_hosted_user = local.self_hosted_user.clone();
    dst.self_hosted_key = local.self_hosted_key.clone();
    dst.doh_provider = local.doh_provider.clone();
    dst.doh_url = local.doh_url.clone();
    dst.privacy_pin_hash = local.privacy_pin_hash.clone();
    dst.app_lock_enabled = local.app_lock_enabled;
    dst.app_lock_idle_mins = local.app_lock_idle_mins;
    dst.app_lock_hello = local.app_lock_hello;
    dst.allow_insecure_http = local.allow_insecure_http;
    dst.allow_unredacted_logs = local.allow_unredacted_logs;
    dst.trusted_extensions = local.trusted_extensions.clone();
    dst.cbz_password = local.cbz_password.clone();
    dst.cbz_archive_passwords = local.cbz_archive_passwords.clone();
    dst.gdrive_token = local.gdrive_token.clone();
    dst.mangadex_refresh_token = local.mangadex_refresh_token.clone();
    dst.mangadex_access_token = local.mangadex_access_token.clone();
    dst.mangadex_token_expires_at = local.mangadex_token_expires_at;
    dst.proxy_url = local.proxy_url.clone();
    dst.data_saver_proxy = local.data_saver_proxy.clone();
    dst.last_auto_backup = local.last_auto_backup;
    dst.last_library_update = local.last_library_update;
    dst.webdav_last_sync = local.webdav_last_sync;
    dst.webdav_last_etag = local.webdav_last_etag.clone();
    dst.last_update_check = local.last_update_check;
    dst.incognito = local.incognito;
    dst.download_dir = local.download_dir.clone();
    dst.local_dir = local.local_dir.clone();
    dst.auto_backup_dir = local.auto_backup_dir.clone();
    dst.auto_delete_on_remove = local.auto_delete_on_remove;
    dst.auto_delete_read = local.auto_delete_read;
    dst.auto_delete_on_manual_mark = local.auto_delete_on_manual_mark;
    dst.migrate_delete_downloads = local.migrate_delete_downloads;
}

fn remap_cat_id(id: i64, cat_map: &HashMap<i64, String>, categories: &[Category]) -> Option<i64> {
    let name = cat_map.get(&id)?;
    categories.iter().find(|c| c.name.eq_ignore_ascii_case(name)).map(|c| c.id)
}

pub(super) fn restore_json_series(
    series: &mut Vec<Series>,
    incoming: Vec<Series>,
    cat_map: &HashMap<i64, String>,
    categories: &[Category],
) -> usize {
    let mut index = super::proto::series_index(series);
    let mut taken = 0;
    for mut inc in incoming {
        if inc.url().is_empty() {
            continue;
        }
        let mut remapped: Vec<i64> = Vec::new();
        for cat_id in &inc.categories {
            if let Some(target_id) = remap_cat_id(*cat_id, cat_map, categories)
                && !remapped.contains(&target_id)
            {
                remapped.push(target_id);
            }
        }
        inc.categories = remapped;
        // Strip sync snapshots from foreign backups so they resync cleanly.
        inc.sync = None;
        inc.sync1 = None;
        let key = (inc.source.clone(), inc.url().to_string());
        match index.get(&key).copied() {
            None => {
                inc.chapter_progress.retain(|ch_url, _| inc.marks.get(ch_url) != Some(&false));
                if let Some(p) = inc.progress.take()
                    && p.at > inc.history_cleared_at
                {
                    let ch_url = p.chapter_url.clone();
                    inc.set_progress(p);
                    if inc.marks.get(&ch_url) == Some(&false) {
                        inc.chapter_progress.remove(&ch_url);
                    }
                }
                inc.seed_chapter_progress();
                let new_ix = series.len();
                series.push(inc);
                index.entry(key).or_insert(new_ix);
                taken += 1;
            }
            Some(i) => {
                let cur = &mut series[i];
                cur.history_cleared_at = cur.history_cleared_at.max(inc.history_cleared_at);
                if inc.in_library {
                    cur.in_library = true;
                }
                if cur.added_at == 0 || (inc.added_at > 0 && inc.added_at < cur.added_at) {
                    cur.added_at = inc.added_at;
                }
                if cur.source_name.is_empty() && !inc.source_name.is_empty() {
                    cur.source_name = inc.source_name;
                }
                if cur.chapters_loaded && cur.chapters.is_empty() && !inc.chapters.is_empty() {
                    cur.chapters = inc.chapters;
                }
                for (ch_url, cp) in inc.chapter_progress {
                    if cur.marks.get(&ch_url) != Some(&false) && inc.marks.get(&ch_url) != Some(&false) {
                        cur.chapter_progress.entry(ch_url).or_insert(cp);
                    }
                }
                for (u, read) in inc.marks {
                    cur.marks.entry(u).and_modify(|v| *v = *v || read).or_insert(read);
                }
                if let Some(np) = inc.progress {
                    let cur_at = cur.progress.as_ref().map_or(0, |op| op.at);
                    if np.at > cur.history_cleared_at && (cur.progress.is_none() || np.at > cur_at) {
                        let ch_url = np.chapter_url.clone();
                        cur.set_progress(np);
                        if cur.marks.get(&ch_url) == Some(&false) {
                            cur.chapter_progress.remove(&ch_url);
                        }
                    }
                }
                cur.seed_chapter_progress();
                cur.bookmarks.extend(inc.bookmarks);
                for c in inc.categories {
                    if !cur.categories.contains(&c) {
                        cur.categories.push(c);
                    }
                }
                for t in inc.tracks {
                    if !cur.tracks.iter().any(|x| x.tracker == t.tracker) {
                        cur.tracks.push(t);
                    }
                }
                for g in inc.hidden_scanlators {
                    if !cur.hidden_scanlators.contains(&g) {
                        cur.hidden_scanlators.push(g);
                    }
                }
                cur.scanlators_chosen |= inc.scanlators_chosen;
                cur.auto_download = cur.auto_download.or(inc.auto_download);
                merge_reader_prefs_into(&mut cur.reader, &inc.reader);
                taken += 1;
            }
        }
    }
    taken
}

impl BackupJsonSnapshot {
    pub fn build_json(self) -> Result<(Vec<u8>, usize), String> {
        let series: Vec<Series> = self
            .series
            .into_iter()
            .map(|(mut c, db_key)| {
                if !c.chapters_loaded {
                    c.chapters = (self.load_chapters)(&db_key);
                    c.chapters_loaded = true;
                }
                c
            })
            .collect();
        let count = series.len();
        let mut prefs = self.prefs;
        // Never export credentials or secrets into portable backup JSON.
        clear_secrets(&mut prefs);
        let prefs_val = serde_json::to_value(&prefs).map_err(|e| format!("Couldn't serialize preferences: {e}"))?;
        let read_events = (self.load_read_events)();
        let reading_sessions = (self.load_sessions)();
        let doc = serde_json::json!({
            "format": "kuroyomi-backup",
            "version": 1,
            "exported_at": crate::store::now_ms(),
            "categories": self.categories,
            "series": series,
            "prefs": prefs_val,
            "zoom": self.zoom,
            "solver_url": strip_url_secrets(&self.solver_url),
            "page_cache_mb": self.page_cache_mb,
            "repos": self.repos,
            "languages": self.languages,
            "sites": self.sites,
            "series_overrides": self.overrides,
            "saved_searches": self.saved_searches,
            "read_events": read_events,
            "reading_sessions": reading_sessions,
        });
        let bytes = serde_json::to_vec_pretty(&doc).map_err(|e| format!("Couldn't encode JSON backup: {e}"))?;
        Ok((bytes, count))
    }
}

impl Store {
    /// Captures a lightweight snapshot for building native JSON backups off the UI thread.
    pub fn backup_json_snapshot(&self) -> BackupJsonSnapshot {
        let db_keys = self.db_keys_snapshot();
        let mut series = Vec::new();
        for (i, s) in self.all_series().iter().enumerate() {
            if super::tachibk::has_backup_data(s) {
                let key = db_keys
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| format!("{}\u{1}{}", s.source, s.url()));
                series.push(((**s).clone(), key));
            }
        }
        let overrides = self
            .all_overrides()
            .iter()
            .map(|((source, url), ov)| OverrideEntry {
                source: source.clone(),
                url: url.clone(),
                ov: ov.clone(),
            })
            .collect();
        let db_ch = self.backup_db_reader();
        let db_ev = db_ch.clone();
        let db_sess = db_ch.clone();
        BackupJsonSnapshot {
            series,
            categories: self.categories(),
            prefs: self.prefs().clone(),
            zoom: self.zoom_raw(),
            solver_url: self.solver_url().to_string(),
            page_cache_mb: self.page_cache_mb_raw(),
            repos: self.repos().to_vec(),
            languages: self.all_languages().clone(),
            sites: self.all_sites().clone(),
            overrides,
            saved_searches: self.all_saved_searches().to_vec(),
            load_chapters: Box::new(move |key: &str| {
                db_ch.chapters_of_ro(key).unwrap_or_else(|e| {
                    tracing::warn!(target: "store", "chapters_of_ro({key}): {e}");
                    std::sync::Arc::default()
                })
            }),
            load_read_events: Box::new(move || db_ev.read_events_ro(usize::MAX)),
            load_sessions: Box::new(move || db_sess.session_stats_ro()),
        }
    }

    /// The library and history as a versioned native JSON backup file (excluding secrets), and how many series it holds.
    #[cfg(test)]
    pub fn backup_json(&self) -> Result<(Vec<u8>, usize), String> {
        self.backup_json_snapshot().build_json()
    }

    pub(crate) fn apply_json_restore(&mut self, bytes: Vec<u8>) -> Result<(usize, bool), String> {
        let doc: Value = serde_json::from_slice(&bytes)
            .map_err(|e| format!("That file isn't a valid JSON backup ({e})"))?;
        if !matches!(doc["format"].as_str(), Some("kuroyomi-backup" | "nanoyomi-plus-backup")) {
            return Err("That JSON file isn't a KuroYomi backup".into());
        }
        let version = doc["version"].as_u64().unwrap_or(0);
        if version == 0 || version > 1 {
            return Err(format!("Unsupported KuroYomi backup version {version}"));
        }
        let incoming_cats: Vec<Category> = doc
            .get("categories")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        let incoming_series: Vec<Series> = doc
            .get("series")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .ok_or_else(|| "That backup has no valid series list".to_string())?;
        if incoming_series.is_empty() {
            return Err("That backup has no series in it".into());
        }
        // Key by category ID (not sort order) so Series.categories and category-ID prefs resolve accurately.
        let cat_map: HashMap<i64, String> = incoming_cats.iter().map(|c| (c.id, c.name.clone())).collect();
        self.restore_categories(incoming_cats);
        let keys: Vec<(String, String)> = incoming_series
            .iter()
            .map(|inc| (inc.source.clone(), inc.url().to_string()))
            .collect();
        self.ensure_chapters_for_keys(&keys);
        let categories = self.categories();
        let taken = self.apply_series_edit_vec(|series| restore_json_series(series, incoming_series, &cat_map, &categories));

        let mut meta_changed = false;
        if let Some(repos) = doc.get("repos").and_then(|v| serde_json::from_value::<Vec<crate::extensions::Repo>>(v.clone()).ok()) {
            meta_changed |= self.merge_repos(repos);
        }
        if let Some(langs) = doc.get("languages").and_then(|v| serde_json::from_value::<HashMap<String, Vec<String>>>(v.clone()).ok()) {
            meta_changed |= self.merge_languages(langs);
        }
        if let Some(sites) = doc.get("sites").and_then(|v| serde_json::from_value::<HashMap<String, Vec<String>>>(v.clone()).ok()) {
            meta_changed |= self.merge_sites(sites);
        }
        let zoom = doc.get("zoom").and_then(|v| v.as_f64()).map(|z| z as f32);
        let solver_url = doc.get("solver_url").and_then(|v| v.as_str()).map(str::to_string);
        let page_cache_mb = doc.get("page_cache_mb").and_then(|v| v.as_u64()).and_then(|n| u32::try_from(n).ok());
        meta_changed |= self.set_meta_fields(zoom, solver_url, page_cache_mb);

        if let Some(overrides) = doc.get("series_overrides").and_then(|v| serde_json::from_value::<Vec<OverrideEntry>>(v.clone()).ok()) {
            for entry in overrides {
                self.merge_override_entry(&entry.source, &entry.url, &entry.ov);
            }
        }
        if let Some(searches) = doc.get("saved_searches").and_then(|v| serde_json::from_value::<Vec<SavedSearch>>(v.clone()).ok()) {
            self.merge_saved_searches(searches);
        }
        let events: Vec<ReadEvent> = doc
            .get("read_events")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        let sessions: Vec<SessionStat> = doc
            .get("reading_sessions")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        self.merge_backup_history(events, sessions);

        // Restore all non-secret prefs while keeping local secrets/endpoints/security flags,
        // merging list prefs non-destructively, and remapping ONLY incoming category IDs.
        if let Some(prefs_val) = doc.get("prefs")
            && let Some(src_obj) = prefs_val.as_object()
        {
            let mut merged_json = serde_json::to_value(self.prefs()).unwrap_or_else(|_| serde_json::json!({}));
            let mut incoming_opts: Option<(crate::store::LibraryOptions, serde_json::Map<String, Value>)> = None;
            let cat_id_keys = [
                "default_category",
                "hidden_categories",
                "nsfw_categories",
                "auto_delete_excluded_cats",
                "paused_categories",
                "auto_categories",
                "start_on",
            ];
            let merge_list_keys = [
                "source_order",
                "pinned",
                "nsfw_sources",
                "mixed_sources",
                "paused_sources",
                "reader_hidden_buttons",
            ];
            let skip_keys = [
                "library_options",
                "design_spec_json",
                "design_presets_json",
                "custom_themes_json",
                "fonts",
                "webdav_url",
                "webdav_user",
                "webdav_pass",
                "self_hosted_kind",
                "self_hosted_url",
                "self_hosted_user",
                "self_hosted_key",
                "doh_provider",
                "doh_url",
                "privacy_pin_hash",
                "app_lock_enabled",
                "app_lock_idle_mins",
                "app_lock_hello",
                "allow_insecure_http",
                "allow_unredacted_logs",
                "trusted_extensions",
                "cbz_password",
                "cbz_archive_passwords",
                "gdrive_token",
                "mangadex_refresh_token",
                "mangadex_access_token",
                "mangadex_token_expires_at",
                "proxy_url",
                "data_saver_proxy",
                "last_auto_backup",
                "last_library_update",
                "webdav_last_sync",
                "webdav_last_etag",
                "last_update_check",
                "download_dir",
                "local_dir",
                "auto_backup_dir",
                "auto_delete_on_remove",
                "auto_delete_read",
                "auto_delete_on_manual_mark",
                "migrate_delete_downloads",
                "nsfw",
            ];
            if let Some(dst_obj) = merged_json.as_object_mut() {
                for (k, v) in src_obj {
                    if k == "library_options" {
                        if let (Ok(parsed_opts), Some(raw_obj)) = (
                            serde_json::from_value::<crate::store::LibraryOptions>(v.clone()),
                            v.as_object(),
                        ) {
                            incoming_opts = Some((parsed_opts, raw_obj.clone()));
                        }
                        continue;
                    }
                    if cat_id_keys.contains(&k.as_str())
                        || merge_list_keys.contains(&k.as_str())
                        || skip_keys.contains(&k.as_str())
                    {
                        continue;
                    }
                    dst_obj.insert(k.clone(), v.clone());
                }
            }
            match serde_json::from_value::<Prefs>(merged_json) {
                Ok(mut parsed) => {
                    let local = self.prefs().clone();
                    restore_local_secrets_and_runtime(&mut parsed, &local);
                    if let Some(inc_design) = src_obj.get("design_spec_json") {
                        match inc_design.as_str() {
                            Some(s) if s.trim().is_empty() => parsed.design_spec_json.clear(),
                            Some(s) => match crate::design::validate_import_json(s) {
                                Ok((mut spec, warnings)) => {
                                    if !warnings.is_empty() {
                                        tracing::warn!(target: "sync", "normalized imported design_spec_json ({})", warnings.join(" "));
                                    }
                                    spec.version = crate::design::SCHEMA_VERSION;
                                    spec.overrides.radius_scale = crate::design::normalize_radius_scale(spec.overrides.radius_scale);
                                    spec.preset_id = crate::design::sanitize_preset_id(&spec.preset_id);
                                    parsed.design_spec_json = if spec == crate::design::DesignSpec::default() {
                                        String::new()
                                    } else {
                                        crate::design::to_json(&spec)
                                    };
                                }
                                Err(e) => {
                                    tracing::warn!(target: "sync", "keeping local design_spec_json (backup value invalid: {e})");
                                    parsed.design_spec_json = local.design_spec_json.clone();
                                }
                            },
                            None => {
                                tracing::warn!(target: "sync", "keeping local design_spec_json (backup value is not a string)");
                                parsed.design_spec_json = local.design_spec_json.clone();
                            }
                        }
                    }
                    if let Some(inc_presets) = src_obj.get("design_presets_json") {
                        match inc_presets.as_str() {
                            Some(s) if s.trim().is_empty() => {
                                // Keep local custom presets when restoring a fresh-install/empty backup.
                                parsed.design_presets_json = local.design_presets_json.clone();
                            }
                            Some(s) => match crate::design::parse_custom_presets_lenient(s) {
                                Ok((list, warnings)) => {
                                    if !warnings.is_empty() {
                                        tracing::warn!(target: "sync", "normalized imported design_presets_json ({})", warnings.join(" "));
                                    }
                                    let mut merged = crate::design::parse_custom_presets_lenient(&local.design_presets_json)
                                        .map(|(cur, _)| cur)
                                        .unwrap_or_default();
                                    for mut inc in list {
                                        if merged.len() >= crate::design::CUSTOM_PRESET_MAX
                                            || merged.iter().any(|x| x.name.eq_ignore_ascii_case(&inc.name))
                                        {
                                            continue;
                                        }
                                        let mut id = inc.id.clone();
                                        if id.is_empty()
                                            || crate::design::is_reserved_preset_id(&id)
                                            || merged.iter().any(|x| x.id.eq_ignore_ascii_case(&id))
                                        {
                                            let slug: String = id
                                                .trim_start_matches("custom-")
                                                .chars()
                                                .take(48)
                                                .collect();
                                            let base = if slug.is_empty() {
                                                "custom-imported".to_string()
                                            } else {
                                                format!("custom-{slug}")
                                            };
                                            let mut cand = base.clone();
                                            let mut n = 2usize;
                                            while crate::design::is_reserved_preset_id(&cand)
                                                || merged.iter().any(|x| x.id.eq_ignore_ascii_case(&cand))
                                            {
                                                cand = format!("{base}-{n}");
                                                n += 1;
                                            }
                                            id = cand;
                                        }
                                        inc.id = id.clone();
                                        inc.spec.preset_id = id;
                                        merged.push(inc);
                                    }
                                    parsed.design_presets_json = crate::design::encode_custom_presets(&merged);
                                }
                                Err(e) => {
                                    tracing::warn!(target: "sync", "keeping local design_presets_json (backup value invalid: {e})");
                                    parsed.design_presets_json = local.design_presets_json.clone();
                                }
                            },
                            None => {
                                tracing::warn!(target: "sync", "keeping local design_presets_json (backup value is not a string)");
                                parsed.design_presets_json = local.design_presets_json.clone();
                            }
                        }
                    }
                    if let Some(inc_themes) = src_obj.get("custom_themes_json") {
                        match inc_themes.as_str() {
                            Some(s) if s.trim().is_empty() => parsed.custom_themes_json.clear(),
                            Some(s) => match crate::theme::validate_custom_themes_json(s) {
                                Ok(()) => parsed.custom_themes_json = s.to_string(),
                                Err(e) => {
                                    tracing::warn!(target: "sync", "keeping local custom_themes_json (backup value invalid: {e})");
                                    parsed.custom_themes_json = local.custom_themes_json.clone();
                                }
                            },
                            None => {
                                tracing::warn!(target: "sync", "keeping local custom_themes_json (backup value is not a string)");
                                parsed.custom_themes_json = local.custom_themes_json.clone();
                            }
                        }
                    }
                    // Only remap category IDs that actually came from `src_obj`, never local IDs.
                    if let Some(inc_def) = src_obj.get("default_category").and_then(|v| v.as_i64())
                        && parsed.default_category.is_none()
                    {
                        parsed.default_category = remap_cat_id(inc_def, &cat_map, &categories);
                    }
                    if let Some(start_str) = src_obj.get("start_on").and_then(|v| v.as_str())
                        && parsed.start_on.is_empty()
                    {
                        parsed.start_on = match start_str.parse::<i64>() {
                            Ok(id) => remap_cat_id(id, &cat_map, &categories)
                                .map(|mapped| mapped.to_string())
                                .unwrap_or_default(),
                            Err(_) => start_str.to_string(),
                        };
                    }
                    for (key, dst_list) in [
                        ("hidden_categories", &mut parsed.hidden_categories),
                        ("nsfw_categories", &mut parsed.nsfw_categories),
                        ("auto_delete_excluded_cats", &mut parsed.auto_delete_excluded_cats),
                        ("paused_categories", &mut parsed.paused_categories),
                    ] {
                        if let Some(arr) = src_obj.get(key).and_then(|v| v.as_array()) {
                            for raw_id in arr.iter().filter_map(|v| v.as_i64()) {
                                if let Some(target_id) = remap_cat_id(raw_id, &cat_map, &categories)
                                    && !dst_list.contains(&target_id)
                                {
                                    dst_list.push(target_id);
                                }
                            }
                        }
                    }
                    if let Some(arr) = src_obj.get("auto_categories").and_then(|v| v.as_array()) {
                        for raw_id in arr.iter().filter_map(|v| v.as_i64()) {
                            let target_id = if raw_id == crate::store::NO_CATEGORY {
                                Some(crate::store::NO_CATEGORY)
                            } else {
                                remap_cat_id(raw_id, &cat_map, &categories)
                            };
                            if let Some(target_id) = target_id
                                && !parsed.auto_categories.contains(&target_id)
                            {
                                parsed.auto_categories.push(target_id);
                            }
                        }
                    }
                    for (key, dst_list) in [
                        ("source_order", &mut parsed.source_order),
                        ("pinned", &mut parsed.pinned),
                        ("nsfw_sources", &mut parsed.nsfw_sources),
                        ("mixed_sources", &mut parsed.mixed_sources),
                        ("paused_sources", &mut parsed.paused_sources),
                        ("reader_hidden_buttons", &mut parsed.reader_hidden_buttons),
                    ] {
                        if let Some(arr) = src_obj.get(key).and_then(|v| v.as_array()) {
                            for item in arr.iter().filter_map(|v| v.as_str()) {
                                if !dst_list.iter().any(|x| x == item) {
                                    dst_list.push(item.to_string());
                                }
                            }
                        }
                    }
                    if let Some(fonts_obj) = src_obj.get("fonts").and_then(|v| v.as_object()) {
                        for (k, v) in fonts_obj {
                            if let Some(val) = v.as_str() {
                                parsed.fonts.entry(k.clone()).or_insert_with(|| val.to_string());
                            }
                        }
                    }
                    if let Some(nsfw_obj) = src_obj.get("nsfw").and_then(|v| v.as_object()) {
                        let apply = |dst: &mut bool, key: &str| {
                            if let Some(b) = nsfw_obj.get(key).and_then(|v| v.as_bool()) {
                                *dst = b;
                            }
                        };
                        apply(&mut parsed.nsfw.all, "all");
                        apply(&mut parsed.nsfw.mixed, "mixed");
                        apply(&mut parsed.nsfw.library, "library");
                        apply(&mut parsed.nsfw.updates, "updates");
                        apply(&mut parsed.nsfw.history, "history");
                        apply(&mut parsed.nsfw.downloaded, "downloaded");
                        apply(&mut parsed.nsfw.sources, "sources");
                        apply(&mut parsed.nsfw.extensions, "extensions");
                    }
                    if let Some((opts, raw_opts)) = incoming_opts {
                        // Restore non-ephemeral view fields when explicitly present in the backup.
                        // Keep `recent_sources`, `recent_global_searches`, `times`, and `updated_at` local.
                        if raw_opts.contains_key("group") {
                            parsed.library_options.group = opts.group;
                        }
                        if raw_opts.contains_key("separate_views") {
                            parsed.library_options.separate_views = opts.separate_views;
                        }
                        if let Some(raw_cards) = raw_opts.get("cards").and_then(Value::as_object)
                            && let Ok(mut card_json) = serde_json::to_value(&parsed.library_options.cards)
                            && let Some(dst_cards) = card_json.as_object_mut()
                        {
                            for (k, v) in raw_cards {
                                dst_cards.insert(k.clone(), v.clone());
                            }
                            if let Ok(merged_cards) = serde_json::from_value::<crate::store::CardOptions>(card_json) {
                                parsed.library_options.cards = merged_cards;
                            }
                        }
                        if raw_opts.contains_key("filter_or") {
                            parsed.library_options.filter_or = opts.filter_or;
                        }
                        if raw_opts.contains_key("tracker_statuses") {
                            parsed.library_options.tracker_statuses = opts.tracker_statuses;
                        }
                        if raw_opts.contains_key("chapter_sort") {
                            parsed.library_options.chapter_sort = opts.chapter_sort.min(3);
                        }
                        if raw_opts.contains_key("hide_cr_shelf") {
                            parsed.library_options.hide_cr_shelf = opts.hide_cr_shelf;
                        }
                        if raw_opts.contains_key("hide_cat_counts") {
                            parsed.library_options.hide_cat_counts = opts.hide_cat_counts;
                        }
                        for (k, list) in opts.merged_sources {
                            let entry = parsed.library_options.merged_sources.entry(k).or_default();
                            for m in list {
                                if !entry.iter().any(|x| x.source == m.source && x.url == m.url) {
                                    entry.push(m);
                                }
                            }
                        }
                        for dc in opts.dynamic_categories {
                            if !parsed.library_options.dynamic_categories.iter().any(|x| x.name.eq_ignore_ascii_case(&dc.name)) {
                                let next_id = parsed.library_options.dynamic_categories.iter().map(|x| x.id).max().unwrap_or(0) + 1;
                                parsed.library_options.dynamic_categories.push(crate::store::DynamicCategory {
                                    id: next_id,
                                    name: dc.name,
                                    query: dc.query,
                                });
                            }
                        }
                        for pr in opts.presets {
                            let lower = pr.name.to_lowercase();
                            if !parsed.library_options.presets.iter().any(|x| x.name.to_lowercase() == lower) {
                                let next_id = parsed.library_options.presets.iter().map(|x| x.id).max().unwrap_or(0) + 1;
                                let mut added = pr;
                                added.id = next_id;
                                parsed.library_options.presets.push(added);
                            }
                        }
                        for (name, srcs) in opts.source_categories {
                            let Some(clean) = crate::store::LibraryOptions::clean_source_cat_name(&name) else {
                                continue;
                            };
                            let key = parsed
                                .library_options
                                .source_categories
                                .keys()
                                .find(|k| k.eq_ignore_ascii_case(&clean))
                                .cloned()
                                .unwrap_or(clean);
                            let entry = parsed.library_options.source_categories.entry(key).or_default();
                            for src in srcs {
                                if !src.trim().is_empty() && !entry.contains(&src) {
                                    entry.push(src);
                                }
                            }
                            entry.sort();
                        }
                        for (raw_cat_id, view) in opts.categories {
                            if let Some(target_id) = remap_cat_id(raw_cat_id, &cat_map, &categories) {
                                parsed.library_options.categories.entry(target_id).or_insert(view);
                            }
                        }
                        for (k, sort) in opts.series_chapter_sorts {
                            parsed.library_options.series_chapter_sorts.entry(k).or_insert(sort);
                        }
                        for (k, list) in opts.series_scan_include {
                            parsed.library_options.series_scan_include.entry(k).or_insert(list);
                        }
                    }
                    parsed.clamp_ranges();
                    self.edit_prefs_direct(|p| *p = parsed);
                    meta_changed = true;
                }
                Err(e) => {
                    tracing::warn!(target: "sync", "skipping incompatible prefs in JSON backup: {e}");
                }
            }
        }
        Ok((taken, meta_changed))
    }

    /// Merges a versioned KuroYomi JSON backup into the library. Newer reading progress wins; nothing is removed.
    pub fn restore_json(&mut self, bytes: Vec<u8>, cx: &mut gpui::Context<Self>) -> Result<usize, String> {
        let (taken, prefs_changed) = self.apply_json_restore(bytes)?;
        if prefs_changed {
            self.apply_runtime_prefs();
            self.save_meta(cx);
        }
        self.save_soon(cx);
        cx.notify();
        Ok(taken)
    }
}
