//! Versioned native KuroYomi JSON backup export and restore (excluding secrets).

use crate::store::{Category, Series, Store};
use std::collections::HashMap;

pub(super) fn restore_json_series(
    series: &mut Vec<Series>,
    incoming: Vec<Series>,
    cat_map: &HashMap<i64, String>,
    categories: &[Category],
) -> usize {
    let mut taken = 0;
    for mut inc in incoming {
        if inc.url().is_empty() {
            continue;
        }
        let mut remapped: Vec<i64> = Vec::new();
        for cat_id in &inc.categories {
            if let Some(name) = cat_map.get(cat_id)
                && let Some(cat) = categories.iter().find(|c| c.name.eq_ignore_ascii_case(name))
                && !remapped.contains(&cat.id)
            {
                remapped.push(cat.id);
            }
        }
        inc.categories = remapped;
        // Strip sync snapshots from foreign backups so they resync cleanly.
        inc.sync = None;
        inc.sync1 = None;
        match series.iter().position(|x| x.source == inc.source && x.url() == inc.url()) {
            None => {
                inc.chapter_progress.retain(|ch_url, _| inc.marks.get(ch_url) != Some(&false));
                if let Some(p) = inc.progress.take()
                    && p.at > inc.history_cleared_at
                {
                    inc.set_progress(p);
                }
                inc.seed_chapter_progress();
                series.push(inc);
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
                if cur.chapters_loaded && cur.chapters.is_empty() && !inc.chapters.is_empty() {
                    cur.chapters = inc.chapters;
                }
                for (ch_url, cp) in inc.chapter_progress {
                    if cur.marks.get(&ch_url) != Some(&false) {
                        cur.chapter_progress.entry(ch_url).or_insert(cp);
                    }
                }
                if let Some(np) = inc.progress {
                    let cur_at = cur.progress.as_ref().map_or(0, |op| op.at);
                    if np.at > cur.history_cleared_at && (cur.progress.is_none() || np.at > cur_at) {
                        cur.set_progress(np);
                    }
                }
                cur.seed_chapter_progress();
                for (u, read) in inc.marks {
                    cur.marks.entry(u).and_modify(|v| *v = *v || read).or_insert(read);
                }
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
                taken += 1;
            }
        }
    }
    taken
}

impl Store {
    /// The library and history as a versioned native JSON backup file (excluding secrets), and how many series it holds.
    pub fn backup_json(&self) -> Result<(Vec<u8>, usize), String> {
        let categories = self.categories();
        let series: Vec<Series> = self
            .all_series()
            .iter()
            .filter(|s| !s.url().is_empty() && (s.in_library || s.progress.is_some()))
            .map(|s| {
                let mut c = s.clone();
                if !c.chapters_loaded {
                    c.chapters = self.chapters_of(s);
                    c.chapters_loaded = true;
                }
                c
            })
            .collect();
        let count = series.len();
        let mut prefs = self.prefs().clone();
        // Never export credentials or secrets into portable backup JSON.
        prefs.webdav_pass.clear();
        prefs.privacy_pin_hash.clear();
        prefs.cbz_password.clear();
        prefs.gdrive_token.clear();
        prefs.self_hosted_key.clear();
        prefs.mangadex_refresh_token.clear();
        prefs.proxy_url.clear();
        prefs.data_saver_proxy.clear();
        let prefs_val = serde_json::to_value(&prefs).map_err(|e| format!("Couldn't serialize preferences: {e}"))?;
        let doc = serde_json::json!({
            "format": "kuroyomi-backup",
            "version": 1,
            "exported_at": crate::store::now_ms(),
            "categories": categories,
            "series": series,
            "prefs": prefs_val,
        });
        let bytes = serde_json::to_vec_pretty(&doc).map_err(|e| format!("Couldn't encode JSON backup: {e}"))?;
        Ok((bytes, count))
    }

    pub(super) fn apply_json_restore(&mut self, bytes: Vec<u8>) -> Result<(usize, bool), String> {
        let doc: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|e| format!("That file isn't a valid JSON backup ({e})"))?;
        if !matches!(doc["format"].as_str(), Some("kuroyomi-backup" | "nanoyomi-plus-backup")) {
            return Err("That JSON file isn't a KuroYomi backup".into());
        }
        let version = doc["version"].as_u64().unwrap_or(0);
        if version == 0 || version > 1 {
            return Err(format!("Unsupported KuroYomi backup version {version}"));
        }
        let incoming_cats: Vec<crate::store::Category> = doc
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
        // Key by category ID (not sort order) so Series.categories resolves accurately.
        let cat_map: std::collections::HashMap<i64, String> = incoming_cats.iter().map(|c| (c.id, c.name.clone())).collect();
        self.restore_categories(incoming_cats);
        for inc in &incoming_series {
            self.ensure_chapters(&inc.source, inc.url());
        }
        let categories = self.categories();
        let taken = self.apply_series_edit(|series| restore_json_series(series, incoming_series, &cat_map, &categories));
        // Merge smart/source categories non-destructively if present.
        let mut prefs_changed = false;
        if let Some(opts) = doc
            .get("prefs")
            .and_then(|p| p.get("library_options"))
            .and_then(|v| serde_json::from_value::<crate::store::LibraryOptions>(v.clone()).ok())
            && (!opts.dynamic_categories.is_empty() || !opts.source_categories.is_empty())
        {
            self.edit_prefs_direct(|p| {
                for dc in opts.dynamic_categories {
                    if !p.library_options.dynamic_categories.iter().any(|x| x.name.eq_ignore_ascii_case(&dc.name)) {
                        let next_id = p.library_options.dynamic_categories.iter().map(|x| x.id).max().unwrap_or(0) + 1;
                        p.library_options.dynamic_categories.push(crate::store::DynamicCategory {
                            id: next_id,
                            name: dc.name,
                            query: dc.query,
                        });
                        prefs_changed = true;
                    }
                }
                for (name, srcs) in opts.source_categories {
                    let entry = p.library_options.source_categories.entry(name).or_default();
                    for src in srcs {
                        if !entry.contains(&src) {
                            entry.push(src);
                            prefs_changed = true;
                        }
                    }
                    entry.sort();
                }
            });
        }
        Ok((taken, prefs_changed))
    }

    /// Merges a versioned KuroYomi JSON backup into the library. Newer reading progress wins; nothing is removed.
    pub fn restore_json(&mut self, bytes: Vec<u8>, cx: &mut gpui::Context<Self>) -> Result<usize, String> {
        let (taken, prefs_changed) = self.apply_json_restore(bytes)?;
        if prefs_changed {
            self.save_meta(cx);
        }
        self.save_soon(cx);
        cx.notify();
        Ok(taken)
    }

}
