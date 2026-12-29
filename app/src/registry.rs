//! Installed extensions and their sources. Every jar is loaded into the host at startup.

use crate::extensions::{self, Ext, Repo};
use crate::host::Host;
use crate::store::Store;
use crate::{Source, call};
use gpui::{AsyncApp, Context, Entity, SharedString, WeakEntity};
use serde_json::json;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
pub struct SourceInfo {
    pub id: String,
    pub name: String,
    pub lang: String,
    pub pkg: String,
    pub supports_latest: bool,
    pub base_url: String,
}

pub struct Registry {
    host: Arc<Host>,
    data_dir: PathBuf,
    pub sources: Vec<SourceInfo>,
    pub installed: HashSet<String>,
    /// Installed version per package, for extensions no added repo lists.
    pub versions: std::collections::HashMap<String, String>,
    /// Originating repo index URL (or `"local"`) per package for strict store-locking.
    pub origins: std::collections::HashMap<String, String>,
    /// Signing key hex per installed package for offline `Trusted` badge checks.
    pub keys: std::collections::HashMap<String, String>,
    pub icons: std::collections::HashMap<String, String>,
    /// Merged extension icon lookup (index + installed icons) so the sidebar doesn't rebuild it per frame.
    icon_lookup: std::collections::HashMap<String, String>,
    /// Cached probe of whether the default local folder contains any entries.
    local_probe: std::cell::Cell<Option<(PathBuf, bool, std::time::Instant)>>,
    /// True once every installed extension has been tried.
    pub ready: bool,
    pub busy: HashSet<String>,
    pub errors: std::collections::HashMap<String, String>,
    pub index: Option<Arc<Vec<Ext>>>,
    update_count: usize,
    index_gen: u64,
    pub status: SharedString,
    pub index_errors: Vec<String>,
}

impl Registry {
    pub fn new(host: Arc<Host>, data_dir: PathBuf, cx: &mut Context<Self>) -> Self {
        let this = Registry {
            host,
            data_dir,
            sources: vec![],
            installed: HashSet::new(),
            versions: Default::default(),
            origins: Default::default(),
            keys: Default::default(),
            icons: Default::default(),
            icon_lookup: Default::default(),
            local_probe: std::cell::Cell::new(None),
            ready: false,
            busy: HashSet::new(),
            errors: Default::default(),
            index: None,
            update_count: 0,
            index_gen: 0,
            status: "Loading extensions…".into(),
            index_errors: vec![],
        };
        cx.spawn(async move |this, cx| {
            let (host, dir) = this.read_with(cx, |r, _| (r.host.clone(), r.data_dir.clone())).ok()?;
            struct PreparedExt {
                pkg: String,
                jar: PathBuf,
                key: String,
                version: String,
                icon: Option<String>,
                origin: Option<String>,
            }
            let prepared: Vec<PreparedExt> = cx
                .background_executor()
                .spawn(async move {
                    extensions::sweep(&dir);
                    extensions::installed(&dir)
                        .into_iter()
                        .map(|(pkg, jar)| PreparedExt {
                            key: extensions::key_for(&jar),
                            version: extensions::version_of(&jar),
                            icon: extensions::icon_for(&jar),
                            origin: extensions::repo_for(&jar),
                            pkg,
                            jar,
                        })
                        .collect()
                })
                .await;
            let loaded = futures::future::join_all(prepared.into_iter().map(|e| {
                let host = host.clone();
                let cx = cx.clone();
                async move {
                    let mut cx = cx;
                    let result = call(&host, &mut cx, "load", json!({ "jar": e.jar, "signingKey": e.key })).await;
                    (e.pkg, e.version, e.key, e.icon, e.origin, result)
                }
            }))
            .await;
            this.update(cx, |r, cx| {
                for (pkg, version, key, icon, origin, result) in loaded {
                    apply_loaded(r, pkg, version, key, icon, origin, result);
                }
                r.sources.sort_by(|a, b| crate::chapter_num::natural_cmp(&a.name, &b.name));
                r.rebuild_icon_lookup();
                r.rebuild_update_count();
                r.ready = true;
                if r.status.starts_with("Loading") {
                    r.status = "".into();
                }
                cx.notify();
            })
            .ok()
        })
        .detach();
        this
    }

    pub fn source(&self, id: &str) -> Option<Source> {
        if id == crate::local::SOURCE_ID {
            return Some(Source {
                host: self.host.clone(),
                id: crate::local::SOURCE_ID.into(),
                name: crate::local::SOURCE_NAME.into(),
                lang: "local".into(),
                base_url: String::new(),
                installed: true,
            });
        }
        self.sources.iter().find(|s| s.id == id).map(|s| Source { host: self.host.clone(), id: s.id.clone(), name: s.name.clone(), lang: s.lang.clone(), base_url: s.base_url.clone(), installed: true })
    }

    /// Whether the extension behind a saved series is gone (local source is always built-in).
    pub fn orphaned(&self, id: &str) -> bool {
        self.ready && id != crate::local::SOURCE_ID && !self.sources.iter().any(|s| s.id == id)
    }

    pub fn source_lang(&self, id: &str) -> Option<&str> {
        if id == crate::local::SOURCE_ID {
            return Some("local");
        }
        self.sources.iter().find(|s| s.id == id).map(|s| s.lang.as_str())
    }

    pub fn icon_url(&self, pkg: &str) -> Option<&str> {
        self.icon_lookup.get(pkg).map(String::as_str).filter(|u| !u.is_empty())
    }

    fn rebuild_icon_lookup(&mut self) {
        self.icon_lookup.clear();
        if let Some(index) = &self.index {
            for e in index.iter() {
                if !e.icon_url.is_empty() {
                    self.icon_lookup.entry(e.pkg.clone()).or_insert_with(|| e.icon_url.clone());
                }
            }
        }
        for (pkg, icon) in &self.icons {
            if !icon.is_empty() {
                self.icon_lookup.entry(pkg.clone()).or_insert_with(|| icon.clone());
            }
        }
    }

    fn local_has_items(&self, dir: &PathBuf) -> bool {
        if let Some((cached_dir, has, at)) = self.local_probe.take()
            && cached_dir == *dir
            && at.elapsed() < std::time::Duration::from_secs(10)
        {
            self.local_probe.set(Some((cached_dir, has, at)));
            return has;
        }
        let has = dir.is_dir() && std::fs::read_dir(dir).is_ok_and(|mut it| it.next().is_some());
        self.local_probe.set(Some((dir.clone(), has, std::time::Instant::now())));
        has
    }

    /// Cached number of installed extension packages with a newer version listed in their originating repo.
    pub fn update_count(&self) -> usize {
        self.update_count
    }

    fn rebuild_update_count(&mut self) {
        let Some(index) = self.index.as_deref() else {
            self.update_count = 0;
            return;
        };
        let mut seen = HashSet::new();
        self.update_count = index
            .iter()
            .filter(|e| {
                if !self.installed.contains(&e.pkg) {
                    return false;
                }
                let origin = self.origins.get(&e.pkg).map(String::as_str);
                self.versions.get(&e.pkg).is_some_and(|have| e.is_update_over_from(have, origin)) && seen.insert(e.pkg.as_str())
            })
            .count();
    }

    /// The installed source whose downloads folder is named `dir`, like "MangaDex (EN)".
    pub fn by_folder(&self, dir: &str) -> Option<Source> {
        let s = self.sources.iter().find(|s| crate::downloads::valid_name(&format!("{} ({})", s.name, s.lang.to_uppercase()), 240) == dir)?;
        self.source(&s.id)
    }

    /// Falls back to a stand-in that opens the series from what was saved.
    pub fn source_or_saved(&self, id: &str, name: &str) -> Source {
        if id == crate::local::SOURCE_ID {
            return self.source(id).unwrap();
        }
        self.source(id).unwrap_or_else(|| Source { host: self.host.clone(), id: id.into(), name: name.into(), lang: String::new(), base_url: String::new(), installed: false })
    }

    /// Resolves a chapter's true source (and actual `installed` flag) when `_sourceId` is attached.
    pub fn source_for_chapter(&self, base: &Source, ch: &serde_json::Value) -> Source {
        let Some(id) = ch["_sourceId"].as_str().filter(|id| !id.is_empty() && *id != base.id) else {
            return base.clone();
        };
        let name = ch["_sourceName"].as_str().unwrap_or(&base.name);
        self.source_or_saved(id, name)
    }

    pub fn languages(&self, pkg: &str) -> Vec<String> {
        let mut langs: Vec<String> = self.sources.iter().filter(|s| s.pkg == pkg).map(|s| s.lang.clone()).collect();
        langs.sort_by(|a, b| lang_sort_key(a).cmp(&lang_sort_key(b)).then_with(|| a.cmp(b)));
        langs.dedup();
        langs
    }

    /// The chosen languages, else English, else everything.
    pub fn enabled_languages(&self, pkg: &str, store: &Store) -> Vec<String> {
        if let Some(chosen) = store.languages(pkg) {
            return chosen.clone();
        }
        let all = self.languages(pkg);
        if all.iter().any(|l| l == "en") { vec!["en".into()] } else { all }
    }

    fn is_lang_enabled(&self, pkg: &str, lang: &str, store: &Store) -> bool {
        if let Some(chosen) = store.languages(pkg) {
            return chosen.iter().any(|l| l == lang);
        }
        if self.sources.iter().any(|s| s.pkg == pkg && s.lang == "en") {
            lang == "en"
        } else {
            true
        }
    }

    /// Each extension's sources in its enabled languages, pinned ones first, then in the order the user arranged them.
    pub fn browsable(&self, store: &Store) -> Vec<SourceInfo> {
        let mut out: Vec<SourceInfo> = self
            .sources
            .iter()
            .filter(|s| {
                self.is_lang_enabled(&s.pkg, &s.lang, store)
                    && store.sites(&s.pkg).is_none_or(|on| on.contains(&extensions::site_of(&s.name)))
                    && !store.hides(crate::store::Area::Sources, &s.id)
            })
            .cloned()
            .collect();
        let prefs = store.prefs();
        out.sort_by_key(|s| (!prefs.pinned.contains(&s.pkg), prefs.source_order.iter().position(|id| *id == s.id).unwrap_or(usize::MAX)));
        let local_dir = store.local_dir();
        if !prefs.local_dir.trim().is_empty() || self.local_has_items(&local_dir) {
            out.push(SourceInfo {
                id: crate::local::SOURCE_ID.into(),
                name: crate::local::SOURCE_NAME.into(),
                lang: "local".into(),
                pkg: "local.source".into(),
                supports_latest: false,
                base_url: String::new(),
            });
        }
        out
    }

    /// Reads the lists saved on disk, without the network, unless a list is already loaded. Lets NSFW sources be told apart before the Extensions screen is ever opened.
    pub fn load_cached_index(&mut self, repos: Vec<Repo>, cx: &mut Context<Self>) {
        let generation = self.index_gen;
        let dir = self.data_dir.clone();
        cx.spawn(async move |this, cx| {
            let cached = cx.background_executor().spawn(async move { extensions::cached_index(&repos, &dir) }).await;
            let _ = this.update(cx, |r, cx| {
                if r.index_gen == generation && r.index.is_none() {
                    r.index = Some(Arc::new(cached));
                    r.rebuild_icon_lookup();
                    r.rebuild_update_count();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Shows the cached lists right away, then fetches fresh ones. Call again after the repos change.
    pub fn refresh_index(&mut self, repos: Vec<Repo>, cx: &mut Context<Self>) {
        self.index_gen = self.index_gen.wrapping_add(1);
        let generation = self.index_gen;
        let dir = self.data_dir.clone();
        cx.spawn(async move |this, cx| {
            let cached = { let (dir, repos) = (dir.clone(), repos.clone()); cx.background_executor().spawn(async move { extensions::cached_index(&repos, &dir) }).await };
            let _ = this.update(cx, |r, cx| {
                if r.index_gen != generation {
                    return;
                }
                r.index = Some(Arc::new(cached));
                r.rebuild_icon_lookup();
                r.rebuild_update_count();
                cx.notify();
            });
            let (fresh, errors) = cx.background_executor().spawn(async move { extensions::fetch_index(&repos, &dir) }).await;
            let _ = this.update(cx, |r, cx| {
                if r.index_gen != generation {
                    return;
                }
                r.index = Some(Arc::new(fresh));
                r.rebuild_icon_lookup();
                r.rebuild_update_count();
                r.index_errors = errors;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn install(&mut self, ext: Ext, cx: &mut Context<Self>) {
        let pkg = ext.pkg.clone();
        self.run_install(pkg, move |dir| extensions::install(&ext, dir), |_, _| {}, cx);
    }

    /// A first install that also shows `lang` in Browse, when the extension has it and nothing was chosen before.
    pub fn install_in(&mut self, ext: Ext, lang: Option<String>, store: Entity<Store>, cx: &mut Context<Self>) {
        let pkg = ext.pkg.clone();
        let p = pkg.clone();
        let then = move |r: &mut Registry, cx: &mut Context<Registry>| {
            if store.read(cx).languages(&p).is_some() {
                return;
            }
            if let Some(langs) = preferred(lang.as_deref(), &r.languages(&p)) {
                store.update(cx, |s, cx| s.set_languages(&p, langs, cx));
            }
        };
        self.run_install(pkg, move |dir| extensions::install(&ext, dir), then, cx);
    }

    pub fn inspect(&self, path: PathBuf, cx: &mut Context<Self>) -> gpui::Task<Result<extensions::Local, String>> {
        let host = self.host.clone();
        cx.spawn(async move |_, cx| {
            let info = call(&host, cx, "inspect", json!({ "jar": path })).await?;
            if let Some(w) = info["extLibWarning"].as_str() {
                tracing::warn!(target: "registry", "compat warning: {w}");
            }
            extensions::local_from(path, &info)
        })
    }

    pub fn install_local(&mut self, local: extensions::Local, icon: String, cx: &mut Context<Self>) {
        let pkg = local.pkg.clone();
        self.run_install(pkg, move |dir| extensions::install_local(&local, &icon, dir), |_, _| {}, cx);
    }

    fn run_install(
        &mut self,
        pkg: String,
        job: impl FnOnce(&std::path::Path) -> Result<PathBuf, String> + Send + 'static,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if !self.busy.insert(pkg.clone()) {
            return;
        }
        cx.notify();
        let (host, dir) = (self.host.clone(), self.data_dir.clone());
        cx.spawn(async move |this, cx| {
            let jar = cx.background_executor().spawn(async move { job(&dir) }).await;
            match jar {
                Ok(jar) => load(&this, &host, cx, pkg.clone(), jar).await,
                Err(e) => {
                    let _ = this.update(cx, |r, _| r.status = e.into());
                }
            }
            let _ = this.update(cx, |r, cx| {
                r.busy.remove(&pkg);
                then(r, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Unloads the package's classloader in the host and removes its JAR immediately when unlocked.
    pub fn uninstall(&mut self, pkg: &str, cx: &mut Context<Self>) {
        if !self.busy.insert(pkg.to_string()) {
            return;
        }
        extensions::uninstall(pkg, &self.data_dir);
        self.installed.remove(pkg);
        self.versions.remove(pkg);
        self.origins.remove(pkg);
        self.keys.remove(pkg);
        self.icons.remove(pkg);
        self.errors.remove(pkg);
        self.sources.retain(|s| s.pkg != pkg);
        self.rebuild_icon_lookup();
        self.rebuild_update_count();
        let host = self.host.clone();
        let dir = self.data_dir.clone();
        let pkg_owned = pkg.to_string();
        cx.spawn(async move |this, cx| {
            let _ = host.call("unload", json!({ "pkg": pkg_owned })).await;
            let dir_pkg = pkg_owned.clone();
            cx.background_executor().spawn(async move { extensions::sweep_pkg(&dir, &dir_pkg) }).await;
            let _ = this.update(cx, |r, cx| {
                r.busy.remove(&pkg_owned);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

/// The languages to switch on for a new multi-language extension, given the Extensions screen's filter.
fn preferred(filter: Option<&str>, offered: &[String]) -> Option<Vec<String>> {
    let lang = filter.filter(|f| offered.len() > 1 && offered.iter().any(|l| l == f))?;
    Some(vec![lang.to_string()])
}

fn apply_loaded(
    r: &mut Registry,
    pkg: String,
    version: String,
    key: String,
    icon: Option<String>,
    origin: Option<String>,
    result: Result<serde_json::Value, String>,
) {
    match result {
        Ok(list) => {
            r.installed.insert(pkg.clone());
            r.versions.insert(pkg.clone(), version);
            if !key.is_empty() {
                r.keys.insert(pkg.clone(), key);
            } else {
                r.keys.remove(&pkg);
            }
            match origin {
                Some(origin) if !origin.is_empty() => r.origins.insert(pkg.clone(), origin),
                _ => r.origins.remove(&pkg),
            };
            match icon {
                Some(icon) => r.icons.insert(pkg.clone(), icon),
                None => r.icons.remove(&pkg),
            };
            r.errors.remove(&pkg);
            r.sources.retain(|s| s.pkg != pkg);
            r.sources.extend(list.as_array().into_iter().flatten().filter_map(|s| {
                Some(SourceInfo {
                    id: s["id"].as_str()?.to_string(),
                    name: s["name"].as_str()?.to_string(),
                    lang: s["lang"].as_str().unwrap_or("").to_string(),
                    pkg: pkg.clone(),
                    supports_latest: s["supportsLatest"].as_bool().unwrap_or(true),
                    base_url: s["baseUrl"].as_str().unwrap_or("").to_string(),
                })
            }));
        }
        Err(e) => {
            tracing::warn!(target: "registry", "{pkg}: {e}");
            r.keys.remove(&pkg);
            r.status = format!("{pkg}: {}", e.lines().next().unwrap_or(&e)).into();
            r.errors.insert(pkg, e);
        }
    }
}

async fn load(this: &WeakEntity<Registry>, host: &Arc<Host>, cx: &mut AsyncApp, pkg: String, jar: PathBuf) {
    let key = extensions::key_for(&jar);
    let version = extensions::version_of(&jar);
    let icon = extensions::icon_for(&jar);
    let origin = extensions::repo_for(&jar);
    let result = call(host, cx, "load", json!({ "jar": jar, "signingKey": key })).await;
    let _ = this.update(cx, |r, cx| {
        apply_loaded(r, pkg, version, key, icon, origin, result);
        r.sources.sort_by(|a, b| crate::chapter_num::natural_cmp(&a.name, &b.name));
        r.rebuild_icon_lookup();
        r.rebuild_update_count();
        cx.notify();
    });
}

/// Human-readable display label for an extension or source language tag (case-insensitive).
/// Distinct regional tags use distinct labels so separate groups never show duplicate headers.
pub fn lang_label(code: &str) -> String {
    let low = code.trim().to_ascii_lowercase();
    match low.as_str() {
        "all" => "Multi".into(),
        "ab" => "Abkhaz".into(),
        "af" => "Afrikaans".into(),
        "am" => "Amharic".into(),
        "ar" => "Arabic".into(),
        "az" => "Azerbaijani".into(),
        "be" => "Belarusian".into(),
        "bg" => "Bulgarian".into(),
        "bn" => "Bengali".into(),
        "ca" => "Catalan".into(),
        "ceb" => "Cebuano".into(),
        "cs" => "Czech".into(),
        "da" => "Danish".into(),
        "de" => "German".into(),
        "el" => "Greek".into(),
        "en" => "English".into(),
        "eo" => "Esperanto".into(),
        "es" => "Spanish".into(),
        "es-419" => "Spanish (Latin America)".into(),
        "et" => "Estonian".into(),
        "eu" => "Basque".into(),
        "fa" => "Persian".into(),
        "fi" => "Finnish".into(),
        "fr" => "French".into(),
        "ga" => "Irish".into(),
        "gl" => "Galician".into(),
        "gu" => "Gujarati".into(),
        "he" | "iw" => "Hebrew".into(),
        "hi" => "Hindi".into(),
        "hr" => "Croatian".into(),
        "hu" => "Hungarian".into(),
        "id" | "in" => "Indonesian".into(),
        "is" => "Icelandic".into(),
        "it" => "Italian".into(),
        "ja" => "Japanese".into(),
        "jv" => "Javanese".into(),
        "ka" => "Georgian".into(),
        "kk" => "Kazakh".into(),
        "km" => "Khmer".into(),
        "kn" => "Kannada".into(),
        "ko" => "Korean".into(),
        "ku" => "Kurdish".into(),
        "la" => "Latin".into(),
        "lt" => "Lithuanian".into(),
        "lv" => "Latvian".into(),
        "mk" => "Macedonian".into(),
        "ml" => "Malayalam".into(),
        "mn" => "Mongolian".into(),
        "mr" => "Marathi".into(),
        "ms" => "Malay".into(),
        "my" => "Burmese".into(),
        "ne" => "Nepali".into(),
        "nl" => "Dutch".into(),
        "no" => "Norwegian".into(),
        "nb" => "Norwegian (Bokmål)".into(),
        "nn" => "Norwegian (Nynorsk)".into(),
        "pl" => "Polish".into(),
        "pt" => "Portuguese".into(),
        "pt-br" => "Portuguese (Brazil)".into(),
        "ro" => "Romanian".into(),
        "ru" => "Russian".into(),
        "sh" => "Serbo-Croatian".into(),
        "sr" => "Serbian".into(),
        "si" => "Sinhala".into(),
        "sk" => "Slovak".into(),
        "sl" => "Slovenian".into(),
        "sq" => "Albanian".into(),
        "sv" => "Swedish".into(),
        "sw" => "Swahili".into(),
        "ta" => "Tamil".into(),
        "te" => "Telugu".into(),
        "th" => "Thai".into(),
        "tl" | "fil" => "Filipino".into(),
        "tr" => "Turkish".into(),
        "uk" => "Ukrainian".into(),
        "ur" => "Urdu".into(),
        "uz" => "Uzbek".into(),
        "vi" => "Vietnamese".into(),
        "zh" | "zh-hans" => "Chinese (Simplified)".into(),
        "zh-hant" => "Chinese (Traditional)".into(),
        "local" => "Local".into(),
        "" => "Unknown".into(),
        _ => code.trim().to_ascii_uppercase(),
    }
}

/// Consistent language ordering used across Registry, Sources, and Extension Settings:
/// Multi first, English second, alphabetical by display label, Local and Unknown last.
pub fn lang_sort_key(code: &str) -> (bool, bool, u8, String) {
    let low = code.trim().to_ascii_lowercase();
    let tail = if low == "local" {
        1
    } else if low.is_empty() {
        2
    } else {
        0
    };
    (low != "all", low != "en", tail, lang_label(code).to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_filter_language_is_picked_only_when_a_multi_language_extension_has_it() {
        let offered = ["en".to_string(), "ja".to_string()];
        assert_eq!(preferred(Some("ja"), &offered), Some(vec!["ja".to_string()]));
        assert_eq!(preferred(Some("fr"), &offered), None);
        assert_eq!(preferred(None, &offered), None);
        assert_eq!(preferred(Some("ja"), &offered[1..]), None);
    }

    #[test]
    fn apply_loaded_does_not_mark_failed_package_installed() {
        let (wv_tx, _wv_rx) = futures::channel::mpsc::unbounded();
        let host = Host::dummy_for_test(wv_tx);
        let mut r = Registry {
            host,
            data_dir: PathBuf::new(),
            sources: vec![],
            installed: HashSet::new(),
            versions: Default::default(),
            origins: Default::default(),
            keys: Default::default(),
            icons: Default::default(),
            icon_lookup: Default::default(),
            local_probe: std::cell::Cell::new(None),
            ready: false,
            busy: HashSet::new(),
            errors: Default::default(),
            index: None,
            update_count: 0,
            index_gen: 0,
            status: "".into(),
            index_errors: vec![],
        };
        apply_loaded(&mut r, "bad.ext".into(), "1.0".into(), "bad-key".into(), Some("https://i/x.png".into()), Some("https://r/index.json".into()), Err("boom".into()));
        assert!(!r.installed.contains("bad.ext"));
        assert!(!r.versions.contains_key("bad.ext"));
        assert!(!r.keys.contains_key("bad.ext"));
        assert!(!r.icons.contains_key("bad.ext"));
        assert!(!r.origins.contains_key("bad.ext"));
        assert_eq!(r.errors.get("bad.ext").map(String::as_str), Some("boom"));

        apply_loaded(&mut r, "good.ext".into(), "2.0".into(), "signing-key".into(), None, Some("https://r/index.json".into()), Ok(json!([{ "id": "1", "name": "Good", "lang": "en" }])));
        assert!(r.installed.contains("good.ext"));
        assert_eq!(r.versions.get("good.ext").map(String::as_str), Some("2.0"));
        assert_eq!(r.keys.get("good.ext").map(String::as_str), Some("signing-key"));
        assert_eq!(r.origins.get("good.ext").map(String::as_str), Some("https://r/index.json"));

        let mut bad_origin = Ext::orphan("good.ext", "Good", "2.9", vec!["en".into()], String::new());
        bad_origin.key = "signing-key".into();
        bad_origin.repo_url = "https://other/index.json".into();
        let mut ext = Ext::orphan("good.ext", "Good", "2.1", vec!["en".into()], String::new());
        ext.key = "signing-key".into();
        ext.repo_url = "https://r/index.json".into();
        r.index = Some(Arc::new(vec![bad_origin, ext]));
        r.rebuild_update_count();
        assert_eq!(r.update_count(), 1, "non-originating duplicate entry must not hide an originating update");
        r.installed.remove("good.ext");
        r.rebuild_update_count();
        assert_eq!(r.update_count(), 0);
    }

    #[test]
    fn orphaned_respects_ready_and_local_source() {
        let (wv_tx, _wv_rx) = futures::channel::mpsc::unbounded();
        let host = Host::dummy_for_test(wv_tx);
        let mut r = Registry {
            host,
            data_dir: PathBuf::new(),
            sources: vec![SourceInfo {
                id: "present".into(),
                name: "Present".into(),
                lang: "en".into(),
                pkg: "pkg".into(),
                supports_latest: true,
                base_url: String::new(),
            }],
            installed: HashSet::new(),
            versions: Default::default(),
            origins: Default::default(),
            keys: Default::default(),
            icons: Default::default(),
            icon_lookup: Default::default(),
            local_probe: std::cell::Cell::new(None),
            ready: false,
            busy: HashSet::new(),
            errors: Default::default(),
            index: None,
            update_count: 0,
            index_gen: 0,
            status: "".into(),
            index_errors: vec![],
        };
        assert!(!r.orphaned("missing"), "not orphaned before registry is ready");
        r.ready = true;
        assert!(!r.orphaned(crate::local::SOURCE_ID), "local source is never orphaned");
        assert!(!r.orphaned("present"));
        assert!(r.orphaned("missing"));
    }

    #[test]
    fn lang_label_and_sort_key_are_case_insensitive_and_consistent() {
        assert_eq!(lang_label("all"), "Multi");
        assert_eq!(lang_label("en"), "English");
        assert_eq!(lang_label("PT-br"), "Portuguese (Brazil)");
        assert_eq!(lang_label("es-419"), "Spanish (Latin America)");
        assert_eq!(lang_label("zh-hant"), "Chinese (Traditional)");
        assert_eq!(lang_label("local"), "Local");
        assert!(lang_sort_key("all") < lang_sort_key("en"));
        assert!(lang_sort_key("en") < lang_sort_key("ja"));
        assert!(lang_sort_key("ja") < lang_sort_key("local"));
    }

    #[test]
    fn source_for_chapter_uses_secondary_installed_state() {
        let (wv_tx, _wv_rx) = futures::channel::mpsc::unbounded();
        let host = Host::dummy_for_test(wv_tx);
        let r = Registry {
            host: host.clone(),
            data_dir: PathBuf::new(),
            sources: vec![SourceInfo {
                id: "primary".into(),
                name: "Primary".into(),
                lang: "en".into(),
                pkg: "pkg.p".into(),
                supports_latest: true,
                base_url: String::new(),
            }],
            installed: HashSet::new(),
            versions: Default::default(),
            origins: Default::default(),
            keys: Default::default(),
            icons: Default::default(),
            icon_lookup: Default::default(),
            local_probe: std::cell::Cell::new(None),
            ready: true,
            busy: HashSet::new(),
            errors: Default::default(),
            index: None,
            update_count: 0,
            index_gen: 0,
            status: "".into(),
            index_errors: vec![],
        };
        let base = r.source("primary").unwrap();
        assert!(base.installed);
        let primary_ch = serde_json::json!({ "url": "/c1" });
        assert!(r.source_for_chapter(&base, &primary_ch).installed);
        let missing_secondary = serde_json::json!({ "url": "/c2", "_sourceId": "uninstalled", "_sourceName": "Gone" });
        let sec = r.source_for_chapter(&base, &missing_secondary);
        assert_eq!(sec.id, "uninstalled");
        assert!(!sec.installed, "must not inherit primary installed=true");
        assert_eq!(sec.name, "Gone");
    }
}
