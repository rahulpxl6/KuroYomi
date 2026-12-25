//! Database hygiene, export, auto-delete policy, two-way tracker sync and multi-source merging.
use super::*;

fn csv_cell(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

fn md_cell(s: &str) -> String {
    s.replace('|', "\\|").replace(['\n', '\r'], " ")
}

fn status_name(code: Option<i64>) -> &'static str {
    match code {
        Some(1) => "Ongoing",
        Some(2) => "Completed",
        Some(3) => "Licensed",
        Some(4) => "Publishing finished",
        Some(5) => "Cancelled",
        Some(6) => "Hiatus",
        _ => "Unknown",
    }
}

impl Store {
    /// Removes non-library entries from memory and schedules a save; read events stay intact.
    pub fn clear_non_library(&mut self, cx: &mut Context<Self>) -> usize {
        let before = self.data.series.len();
        let merged_keys: std::collections::HashSet<String> = self
            .data
            .prefs
            .library_options
            .merged_sources
            .values()
            .flatten()
            .map(|m| LibraryOptions::series_key(&m.source, &m.url))
            .collect();
        self.data.series.retain(|s| {
            s.in_library || merged_keys.contains(&LibraryOptions::series_key(&s.source, s.url()))
        });
        let removed = before.saturating_sub(self.data.series.len());
        if removed > 0 {
            self.library_urls.take();
            self.series_dirty_all = true;
            self.save_soon(cx);
            cx.notify();
        }
        removed
    }

    /// Clears saved per-series reader overrides so every title inherits global reader defaults.
    pub fn reset_reader_overrides(&mut self, cx: &mut Context<Self>) -> usize {
        let mut count = 0;
        for s in &mut self.data.series {
            if s.reader.take().is_some() {
                count += 1;
            }
        }
        if count > 0 {
            self.series_dirty_all = true;
            self.save_soon(cx);
            cx.notify();
        }
        count
    }

    /// Central auto-delete check shared by reader completion and manual mark-as-read actions.
    pub fn auto_delete_allowed(&self, source: &str, url: &str, ch_url: &str, manual: bool) -> bool {
        if source == crate::local::SOURCE_ID {
            return false;
        }
        let p = &self.data.prefs;
        let enabled = if manual { p.auto_delete_on_manual_mark } else { p.auto_delete_read };
        if !enabled {
            return false;
        }
        let Some(s) = self.get(source, url) else {
            return false;
        };
        if p.auto_delete_keep_bookmarked && s.bookmarks.contains(ch_url) {
            return false;
        }
        if !p.auto_delete_excluded_cats.is_empty()
            && s.categories.iter().any(|c| p.auto_delete_excluded_cats.contains(c))
        {
            return false;
        }
        true
    }

    /// Exports the current library to `library-export.csv` or `library-export.md` inside `data_dir`.
    pub fn export_library_list(&self, markdown: bool) -> Result<PathBuf, String> {
        let hidden = &self.data.prefs.hidden_categories;
        let cat_names: HashMap<i64, &str> = self
            .data
            .categories
            .iter()
            .filter(|c| !self.hides_category(c.id) && !hidden.contains(&c.id))
            .map(|c| (c.id, c.name.as_str()))
            .collect();
        let mut items: Vec<&Series> = self
            .data
            .series
            .iter()
            .filter(|s| s.in_library && self.is_visible(crate::store::Area::Library, s, false))
            .collect();
        items.sort_by_cached_key(|s| s.title().to_lowercase());
        let mut out = String::new();
        if markdown {
            out.push_str(&format!("# {} Library Export\n\n", crate::ui::APP_NAME));
            out.push_str("| Title | Source | Status | Categories | Chapters | Unread | URL |\n");
            out.push_str("| --- | --- | --- | --- | ---: | ---: | --- |\n");
        } else {
            out.push_str("title,source,status,categories,chapters,read,unread,url,trackers\n");
        }
        for s in items {
            let stats = s.stats();
            let cats = s
                .categories
                .iter()
                .filter_map(|id| cat_names.get(id).copied())
                .collect::<Vec<_>>()
                .join("; ");
            let total = s.chapters.len();
            let read = total.saturating_sub(stats.not_read);
            let status = status_name(s.manga["status"].as_i64());
            let trackers = s
                .tracks
                .iter()
                .map(|t| format!("{}:{}", t.tracker, t.media_id))
                .collect::<Vec<_>>()
                .join("; ");
            if markdown {
                out.push_str(&format!(
                    "| {} | {} | {} | {} | {} | {} | {} |\n",
                    md_cell(s.title()),
                    md_cell(&s.source_name),
                    status,
                    md_cell(&cats),
                    total,
                    stats.not_read,
                    md_cell(s.url()),
                ));
            } else {
                out.push_str(&format!(
                    "{},{},{},{},{},{},{},{},{}\n",
                    csv_cell(s.title()),
                    csv_cell(&s.source_name),
                    status,
                    csv_cell(&cats),
                    total,
                    read,
                    stats.not_read,
                    csv_cell(s.url()),
                    csv_cell(&trackers),
                ));
            }
        }
        let path = self.dir().join(if markdown { "library-export.md" } else { "library-export.csv" });
        crate::fs_util::atomic_write(&path, out).map_err(|e| e.to_string())?;
        Ok(path)
    }

    pub fn merged_sources_for(&self, source: &str, url: &str) -> Vec<MergedSource> {
        let key = LibraryOptions::series_key(source, url);
        self.data.prefs.library_options.merged_sources.get(&key).cloned().unwrap_or_default()
    }

    /// Merges secondary series' chapters into `primary` non-destructively, tagging each with its source.
    pub fn merge_series(
        &mut self,
        primary_source: &str,
        primary_url: &str,
        secondaries: &[(String, String)],
        cx: &mut Context<Self>,
    ) -> usize {
        let Some(p_ix) = self.data.series.iter().position(|s| s.source == primary_source && s.url() == primary_url) else {
            return 0;
        };
        let p_key = LibraryOptions::series_key(primary_source, primary_url);
        let mut added_chapters = 0;
        let mut new_merged = Vec::new();
        let mut extra_chapters = Vec::new();
        let existing_urls: std::collections::HashSet<String> = self.data.series[p_ix]
            .chapters
            .iter()
            .filter_map(|c| c["url"].as_str().map(str::to_owned))
            .collect();
        for (src, url) in secondaries {
            if src == primary_source && url == primary_url {
                continue;
            }
            let Some(s_ix) = self.data.series.iter().position(|s| s.source == *src && s.url() == *url) else {
                continue;
            };
            let sec = &mut self.data.series[s_ix];
            let meta = MergedSource {
                source: sec.source.clone(),
                source_name: sec.source_name.clone(),
                url: sec.url().to_owned(),
                title: sec.title().to_owned(),
            };
            for ch in sec.chapters.iter() {
                let Some(ch_url) = ch["url"].as_str() else { continue };
                if existing_urls.contains(ch_url) {
                    continue;
                }
                let mut tagged = ch.clone();
                if let Some(obj) = tagged.as_object_mut() {
                    obj.insert("_sourceId".into(), Value::String(meta.source.clone()));
                    obj.insert("_sourceName".into(), Value::String(meta.source_name.clone()));
                    obj.insert("_mangaUrl".into(), Value::String(meta.url.clone()));
                    obj.insert("_mangaTitle".into(), Value::String(meta.title.clone()));
                }
                extra_chapters.push(tagged);
                added_chapters += 1;
            }
            sec.in_library = false;
            new_merged.push(meta);
        }
        if new_merged.is_empty() {
            return 0;
        }
        let primary = &mut self.data.series[p_ix];
        let mut list = (*primary.chapters).clone();
        list.extend(extra_chapters);
        primary.chapters = Arc::new(list);
        let entry = self.data.prefs.library_options.merged_sources.entry(p_key).or_default();
        for m in new_merged {
            if !entry.iter().any(|e| e.source == m.source && e.url == m.url) {
                entry.push(m);
            }
        }
        self.library_urls.take();
        self.meta_dirty = true;
        self.series_dirty_all = true;
        self.save_soon(cx);
        cx.notify();
        added_chapters
    }

    /// Detaches a merged secondary source, stripping its chapters and restoring it to the library.
    pub fn unmerge_source(
        &mut self,
        primary_source: &str,
        primary_url: &str,
        secondary_source: &str,
        secondary_url: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let p_key = LibraryOptions::series_key(primary_source, primary_url);
        let Some(list) = self.data.prefs.library_options.merged_sources.get_mut(&p_key) else {
            return false;
        };
        let before = list.len();
        list.retain(|m| !(m.source == secondary_source && m.url == secondary_url));
        if list.len() == before {
            return false;
        }
        if list.is_empty() {
            self.data.prefs.library_options.merged_sources.remove(&p_key);
        }
        if let Some(p) = self.data.series.iter_mut().find(|s| s.source == primary_source && s.url() == primary_url) {
            let kept: Vec<Value> = p
                .chapters
                .iter()
                .filter(|c| {
                    !(c["_sourceId"].as_str() == Some(secondary_source)
                        && c["_mangaUrl"].as_str() == Some(secondary_url))
                })
                .cloned()
                .collect();
            p.chapters = Arc::new(kept);
        }
        if let Some(sec) = self.data.series.iter_mut().find(|s| s.source == secondary_source && s.url() == secondary_url) {
            sec.in_library = true;
        }
        self.library_urls.take();
        self.meta_dirty = true;
        self.series_dirty_all = true;
        self.save_soon(cx);
        cx.notify();
        true
    }

    /// Preserves `_sourceId`-tagged merged chapters from `existing` when refreshing the primary series.
    pub fn merge_refreshed_chapters(existing: &[Value], mut fresh: Vec<Value>) -> Vec<Value> {
        let mut seen: std::collections::HashSet<String> = fresh
            .iter()
            .filter_map(|c| c["url"].as_str().map(str::to_string))
            .collect();
        for ch in existing {
            if ch["_sourceId"].as_str().is_some_and(|s| !s.is_empty()) {
                if let Some(u) = ch["url"].as_str()
                    && seen.insert(u.to_string())
                {
                    fresh.push(ch.clone());
                }
            }
        }
        fresh
    }

    /// Marks local chapters read up to the highest linked tracker progress when two-way sync is enabled.
    pub fn sync_tracks_to_local(&mut self, source: &str, url: &str, cx: &mut Context<Self>) -> usize {
        if !self.data.prefs.track_two_way_sync {
            return 0;
        }
        let Some(ix) = self.data.series.iter().position(|s| s.source == source && s.url() == url) else {
            return 0;
        };
        let max_remote = self.data.series[ix]
            .tracks
            .iter()
            .map(|t| t.last_read as f64)
            .fold(0.0_f64, f64::max);
        if max_remote <= 0.0 {
            return 0;
        }
        let dups = self.data.prefs.mark_duplicates_read;
        let to_mark: Vec<String> = self.data.series[ix]
            .chapters
            .iter()
            .filter_map(|c| {
                let u = c["url"].as_str()?;
                if self.data.series[ix].marks.get(u) == Some(&true) {
                    return None;
                }
                let n = crate::migrate::chapter_number(c)?;
                (n <= max_remote).then(|| u.to_owned())
            })
            .collect();
        if to_mark.is_empty() {
            return 0;
        }
        self.data.series[ix].mark_chapters(&to_mark, true, dups);
        self.series_dirty_all = true;
        self.save_soon(cx);
        cx.notify();
        to_mark.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_and_markdown_escape_special_chars() {
        assert_eq!(csv_cell("A, B"), "\"A, B\"");
        assert_eq!(csv_cell("Say \"Hi\""), "\"Say \"\"Hi\"\"\"");
        assert_eq!(md_cell("A | B\nC"), "A \\| B C");
    }

    #[test]
    fn merge_refreshed_chapters_preserves_secondary_merged_entries() {
        let existing = vec![
            serde_json::json!({ "url": "/p/1", "name": "Ch. 1" }),
            serde_json::json!({ "url": "/s/2", "name": "Ch. 2", "_sourceId": "sec", "_mangaUrl": "/s" }),
        ];
        let fresh = vec![
            serde_json::json!({ "url": "/p/1", "name": "Ch. 1 (updated)" }),
            serde_json::json!({ "url": "/p/3", "name": "Ch. 3" }),
        ];
        let merged = Store::merge_refreshed_chapters(&existing, fresh);
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0]["name"], "Ch. 1 (updated)");
        assert_eq!(merged[2]["_sourceId"], "sec");
    }

    #[test]
    fn export_library_list_omits_hidden_and_nsfw_series() {
        let dir = std::env::temp_dir().join(format!("kuro-exp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = Store::load(dir.join("library.json"));
        store.data.categories = vec![
            Category { id: 1, name: "Action".into(), order: 0, flags: 0, uid: 1, version: 1, modified: 1 },
            Category { id: 10, name: "SecretCat".into(), order: 1, flags: 0, uid: 10, version: 1, modified: 1 },
            Category { id: 20, name: "MatureCat".into(), order: 2, flags: 0, uid: 20, version: 1, modified: 1 },
        ];
        store.data.prefs.hidden_categories = vec![10];
        store.data.prefs.nsfw_categories = vec![20];
        store.data.prefs.nsfw_sources = vec!["nsfw-src".into()];
        store.data.prefs.nsfw.library = true;
        let mk = |src: &str, url: &str, title: &str, cats: Vec<i64>| {
            let mut s = Series::new(src.into(), src.into(), serde_json::json!({ "url": url, "title": title }));
            s.in_library = true;
            s.categories = cats;
            s
        };
        store.data.series = vec![
            mk("safe", "/ok", "VisibleTitle", vec![1]),
            mk("safe", "/dual", "DualTitle", vec![1, 10]),
            mk("safe", "/hid", "HiddenTitle", vec![10]),
            mk("safe", "/ncat", "NsfwCatTitle", vec![20]),
            mk("nsfw-src", "/nsrc", "NsfwSrcTitle", vec![1]),
        ];
        for md in [false, true] {
            let path = store.export_library_list(md).unwrap();
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(text.contains("VisibleTitle"));
            assert!(text.contains("DualTitle"));
            assert!(text.contains("Action"));
            assert!(!text.contains("SecretCat"));
            assert!(!text.contains("MatureCat"));
            assert!(!text.contains("HiddenTitle"));
            assert!(!text.contains("NsfwCatTitle"));
            assert!(!text.contains("NsfwSrcTitle"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
