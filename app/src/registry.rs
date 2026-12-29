//! Installed extensions and their sources. Every jar is loaded into the host at startup.

use crate::extensions::{self, Ext, Repo};
use crate::host::Host;
use crate::store::Store;
use crate::{Source, call};
use gpui::{AsyncApp, Context, Entity, SharedString, WeakEntity};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HealthKind {
    Cloudflare,
    WebViewJs,
    ExtBug,
    Network,
}

impl HealthKind {
    pub fn pill_label(self) -> &'static str {
        match self {
            Self::Cloudflare => "CF",
            Self::WebViewJs => "WebView JS",
            Self::ExtBug => "Ext bug",
            Self::Network => "Network",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceHealth {
    Unknown,
    Ok { ms: u64 },
    Warn { ms: u64, kind: HealthKind, detail: String },
    Fail { kind: HealthKind, detail: String },
}

pub fn classify_source_error(raw: &str, is_challenge: bool) -> (HealthKind, String) {
    let low = raw.to_ascii_lowercase();
    let short = raw
        .lines()
        .next()
        .unwrap_or(raw)
        .trim()
        .chars()
        .take(140)
        .collect::<String>();
    if is_challenge
        || low.contains("cf-ray")
        || low.contains("cloudflare")
        || low.contains("just a moment")
        || low.contains("bot protection")
        || low.contains("bot check")
        || low.contains("verify you are human")
        || ((low.contains("http error 403") || low.contains("http error 503")) && (low.contains("ddos") || low.contains("turnstile")))
    {
        return (HealthKind::Cloudflare, short);
    }
    if low.contains("timed out")
        || low.contains("timeout")
        || low.contains("ioexception")
        || low.contains("socketexception")
        || low.contains("sslhandshakeexception")
        || low.contains("sslpeerunverifiedexception")
        || low.contains("sslprotocol")
        || low.contains("sslexception")
        || low.contains("eofexception")
        || low.contains("noroutetohostexception")
        || low.contains("streamresetexception")
        || low.contains("connectionshutdownexception")
        || low.contains("portunreachableexception")
        || low.contains("closedchannelexception")
        || low.contains("unknownhostexception")
        || low.contains("connectexception")
        || low.contains("http error 403")
        || low.contains("http error 408")
        || low.contains("http error 429")
        || low.contains("http error 500")
        || low.contains("http error 502")
        || low.contains("http error 503")
        || low.contains("http error 504")
        || low.contains("http error 520")
        || low.contains("http error 521")
        || low.contains("http error 522")
        || low.contains("http error 523")
        || low.contains("http error 524")
        || low.contains("http error 525")
        || low.contains("http error 526")
    {
        return (HealthKind::Network, short);
    }
    if low.contains("webview")
        || low.contains("open in webview")
        || low.contains("evaluatejavascript")
        || low.contains("quickjs")
        || low.contains("javascript")
        || low.contains("scriptexception")
        || low.contains("jsexception")
        || low.contains("browseronly")
        || low.contains("wvevent")
        || low.contains("android.webkit.")
        || low.contains("app.cash.quickjs.")
    {
        return (HealthKind::WebViewJs, short);
    }
    (HealthKind::ExtBug, short)
}

/// Shared trust badge rule for installed packages across `SourcesView` and `Catalog`.
pub fn is_source_trusted(reg: &Registry, store: &Store, pkg: &str) -> bool {
    if pkg == "local.source" {
        return true;
    }
    if reg.errors.contains_key(pkg) {
        return false;
    }
    let key = reg.keys.get(pkg).map(String::as_str).unwrap_or("");
    if !key.is_empty() && store.repos().iter().any(|r| !r.key.is_empty() && r.key.eq_ignore_ascii_case(key)) {
        return true;
    }
    store.prefs().trusted_extensions.iter().any(|t| t == pkg)
}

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
    pub errors: HashMap<String, String>,
    pub health: HashMap<String, SourceHealth>,
    testing: HashMap<String, u64>,
    probe_gen: u64,
    pub index: Option<Arc<Vec<Ext>>>,
    /// `(pkg, version, nsfw, mixed)` for each currently outdated package, cached once per rebuild.
    update_candidates: Vec<(String, String, bool, bool)>,
    update_count: usize,
    struct_gen: u64,
    index_gen: u64,
    pub status: SharedString,
    pub index_errors: HashMap<String, String>,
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
            health: Default::default(),
            testing: HashMap::new(),
            probe_gen: 0,
            index: None,
            update_candidates: vec![],
            update_count: 0,
            struct_gen: 0,
            index_gen: 0,
            status: "Loading extensions…".into(),
            index_errors: HashMap::new(),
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
                r.struct_gen = r.struct_gen.wrapping_add(1);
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
        // Local/sideloaded `.icon` sidecars take precedence when they are valid HTTP(S) URLs.
        for (pkg, icon) in &self.icons {
            if extensions::is_http_url(icon) {
                self.icon_lookup.entry(pkg.clone()).or_insert_with(|| icon.clone());
            }
        }
        if let Some(index) = &self.index {
            // Prefer the originating repo's icon URL before falling back to other repos.
            for e in index.iter() {
                if !e.icon_url.is_empty() && self.origins.get(&e.pkg).is_some_and(|o| extensions::same_repo_url(o, &e.repo_url)) {
                    self.icon_lookup.entry(e.pkg.clone()).or_insert_with(|| e.icon_url.clone());
                }
            }
            for e in index.iter() {
                if !e.icon_url.is_empty() {
                    self.icon_lookup.entry(e.pkg.clone()).or_insert_with(|| e.icon_url.clone());
                }
            }
        }
    }

    fn local_has_items(&self, dir: &Path) -> bool {
        if let Some((cached_dir, has, at)) = self.local_probe.take()
            && cached_dir == dir
            && at.elapsed() < std::time::Duration::from_secs(10)
        {
            self.local_probe.set(Some((cached_dir, has, at)));
            return has;
        }
        let lp = crate::fs_util::long_path(dir);
        let has = lp.is_dir()
            && std::fs::read_dir(&lp).is_ok_and(|it| it.flatten().any(|e| !crate::local::is_hidden_path(&e.path())));
        self.local_probe.set(Some((dir.to_path_buf(), has, std::time::Instant::now())));
        has
    }

    /// True when `ext` is a genuine update for the currently installed package (semver + origin + key check).
    pub fn is_update_for(&self, ext: &Ext) -> bool {
        if !self.installed.contains(&ext.pkg) {
            return false;
        }
        let Some(have) = self.versions.get(&ext.pkg) else {
            return false;
        };
        let Some(key) = self.keys.get(&ext.pkg).filter(|k| !k.is_empty()).map(String::as_str) else {
            return false;
        };
        let origin = self.origins.get(&ext.pkg).map(String::as_str);
        ext.is_update_over_from_key(have, origin, Some(key))
    }

    pub fn struct_gen(&self) -> u64 {
        self.struct_gen
    }

    pub fn clear_status(&mut self, cx: &mut Context<Self>) {
        if !self.status.is_empty() {
            self.status = "".into();
            cx.notify();
        }
    }

    /// Cached count of outdated packages (unfiltered; used in tests and internal checks).
    #[cfg(test)]
    pub fn update_count(&self) -> usize {
        self.update_count
    }

    fn is_update_visible(&self, store: &Store, pkg: &str, e_nsfw: bool, e_mixed: bool) -> bool {
        let prefs = store.prefs();
        if !prefs.nsfw.get(crate::store::Area::Extensions) || self.errors.contains_key(pkg) {
            return true;
        }
        if e_nsfw || (prefs.nsfw.mixed && e_mixed) {
            return false;
        }
        let pkg_sources: Vec<&SourceInfo> = self.sources.iter().filter(|s| s.pkg == pkg).collect();
        if pkg_sources.is_empty() {
            return true;
        }
        // Match Catalog's per-site filtering: visible if any enabled site is not flagged.
        let sites_opt = store.sites(pkg);
        pkg_sources.iter().any(|s| {
            let site_on = sites_opt.is_none_or(|on| on.contains(&extensions::site_of(&s.name)));
            if !site_on {
                return false;
            }
            let src_nsfw = prefs.nsfw_sources.iter().any(|id| id == &s.id);
            let src_mixed = prefs.mixed_sources.iter().any(|id| id == &s.id);
            !(src_nsfw || (prefs.nsfw.mixed && src_mixed))
        })
    }

    /// NSFW-aware outdated package count matching what `Catalog` actually displays.
    pub fn visible_update_count(&self, store: &Store) -> usize {
        self.update_candidates
            .iter()
            .filter(|(pkg, _, nsfw, mixed)| self.is_update_visible(store, pkg, *nsfw, *mixed))
            .count()
    }

    /// NSFW-aware `(count, signature)` for the floating extension-updates banner.
    pub fn visible_update_summary(&self, store: &Store) -> (usize, String) {
        let mut items: Vec<String> = self
            .update_candidates
            .iter()
            .filter(|(pkg, _, nsfw, mixed)| self.is_update_visible(store, pkg, *nsfw, *mixed))
            .map(|(pkg, ver, _, _)| format!("{pkg}@{ver}"))
            .collect();
        let count = items.len();
        items.sort();
        (count, items.join(","))
    }

    pub fn source_health(&self, source_id: &str, pkg: &str) -> SourceHealth {
        if let Some(err) = self.errors.get(pkg) {
            let (kind, detail) = classify_source_error(err, false);
            return SourceHealth::Fail { kind, detail };
        }
        self.health.get(source_id).cloned().unwrap_or(SourceHealth::Unknown)
    }

    pub fn pkg_health(&self, pkg: &str, site: Option<&str>) -> SourceHealth {
        if let Some(err) = self.errors.get(pkg) {
            let (kind, detail) = classify_source_error(err, false);
            return SourceHealth::Fail { kind, detail };
        }
        let matching: Vec<&SourceInfo> = self
            .sources
            .iter()
            .filter(|s| s.pkg == pkg && site.is_none_or(|n| extensions::site_of(&s.name) == n))
            .collect();
        let multi = matching.len() > 1;
        let tag_detail = |s: &SourceInfo, detail: String| {
            if multi && !s.lang.is_empty() {
                format!("{}: {detail}", lang_label(&s.lang))
            } else {
                detail
            }
        };
        let mut best = SourceHealth::Unknown;
        for s in matching {
            let h = match self.health.get(&s.id).cloned().unwrap_or(SourceHealth::Unknown) {
                SourceHealth::Fail { kind, detail } => SourceHealth::Fail { kind, detail: tag_detail(s, detail) },
                SourceHealth::Warn { ms, kind, detail } => SourceHealth::Warn { ms, kind, detail: tag_detail(s, detail) },
                other => other,
            };
            best = match (best, h) {
                (cur @ SourceHealth::Fail { .. }, _) => cur,
                (_, f @ SourceHealth::Fail { .. }) => f,
                (cur @ SourceHealth::Warn { .. }, _) => cur,
                (_, w @ SourceHealth::Warn { .. }) => w,
                (_, ok @ SourceHealth::Ok { .. }) => ok,
                (cur, _) => cur,
            };
        }
        best
    }

    pub fn pkg_is_testing(&self, pkg: &str, site: Option<&str>) -> bool {
        self.sources
            .iter()
            .any(|s| s.pkg == pkg && site.is_none_or(|n| extensions::site_of(&s.name) == n) && self.testing.contains_key(&s.id))
    }

    /// Runs an isolated live probe (`filters -> popular -> update -> pages`) directly against the host with per-step timeouts.
    pub fn test_source(&mut self, source_id: String, cx: &mut Context<Self>) {
        if self.testing.contains_key(&source_id) {
            return;
        }
        self.probe_gen = self.probe_gen.wrapping_add(1);
        let token = self.probe_gen;
        self.testing.insert(source_id.clone(), token);
        let host = self.host.clone();
        let exec = cx.background_executor().clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let started = std::time::Instant::now();
            let outcome = run_source_probe(&host, &exec, &source_id, started).await;
            let _ = this.update(cx, |r, cx| {
                if r.testing.get(&source_id).copied() == Some(token) {
                    r.testing.remove(&source_id);
                    if r.sources.iter().any(|s| s.id == source_id) {
                        r.health.insert(source_id, outcome);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn rebuild_update_count(&mut self) {
        let Some(index) = self.index.as_deref() else {
            self.update_candidates.clear();
            self.update_count = 0;
            return;
        };
        let mut best: HashMap<&str, (String, bool, bool)> = HashMap::new();
        for e in index {
            if !self.is_update_for(e) {
                continue;
            }
            match best.get_mut(e.pkg.as_str()) {
                Some((cur_ver, cur_nsfw, cur_mixed)) => {
                    if extensions::is_newer_version(&e.version, cur_ver) {
                        *cur_ver = e.version.clone();
                        *cur_nsfw = e.nsfw;
                        *cur_mixed = e.mixed;
                    }
                }
                None => {
                    best.insert(e.pkg.as_str(), (e.version.clone(), e.nsfw, e.mixed));
                }
            }
        }
        self.update_candidates = best
            .into_iter()
            .map(|(pkg, (ver, nsfw, mixed))| (pkg.to_string(), ver, nsfw, mixed))
            .collect();
        self.update_count = self.update_candidates.len();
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

    /// Shows the cached lists right away (without clobbering an existing live index with empty data), then fetches fresh ones.
    pub fn refresh_index(&mut self, repos: Vec<Repo>, cx: &mut Context<Self>) {
        self.index_gen = self.index_gen.wrapping_add(1);
        let generation = self.index_gen;
        let dir = self.data_dir.clone();
        let active_urls: HashSet<String> = repos.iter().map(|r| r.url.clone()).collect();
        self.index_errors.retain(|k, _| active_urls.contains(k));
        cx.spawn(async move |this, cx| {
            let cached = { let (dir, repos) = (dir.clone(), repos.clone()); cx.background_executor().spawn(async move { extensions::cached_index(&repos, &dir) }).await };
            let _ = this.update(cx, |r, cx| {
                if r.index_gen != generation {
                    return;
                }
                let mut merged = cached;
                if let Some(prev) = r.index.as_deref() {
                    let cached_repos: HashSet<String> = merged.iter().map(|e| e.repo_url.clone()).collect();
                    for e in prev {
                        if active_urls.contains(&e.repo_url) && !cached_repos.contains(&e.repo_url) {
                            merged.push(e.clone());
                        }
                    }
                    merged.sort_by(|a, b| crate::chapter_num::natural_cmp(&a.name, &b.name));
                }
                if r.index.is_none() || !merged.is_empty() || active_urls.is_empty() {
                    r.index = Some(Arc::new(merged));
                    r.rebuild_icon_lookup();
                    r.rebuild_update_count();
                    r.struct_gen = r.struct_gen.wrapping_add(1);
                    cx.notify();
                }
            });
            let (mut fresh, errors) = cx.background_executor().spawn(async move { extensions::fetch_index(&repos, &dir) }).await;
            let _ = this.update(cx, |r, cx| {
                if r.index_gen != generation {
                    return;
                }
                // Preserve prior in-memory entries for repos that failed without cached rows.
                if !errors.is_empty()
                    && let Some(prev) = r.index.as_deref()
                {
                    let have_repos: HashSet<String> = fresh.iter().map(|e| e.repo_url.clone()).collect();
                    for e in prev {
                        if errors.contains_key(&e.repo_url) && !have_repos.contains(&e.repo_url) {
                            fresh.push(e.clone());
                        }
                    }
                    fresh.sort_by(|a, b| crate::chapter_num::natural_cmp(&a.name, &b.name));
                }
                r.index = Some(Arc::new(fresh));
                r.rebuild_icon_lookup();
                r.rebuild_update_count();
                r.index_errors = errors;
                r.struct_gen = r.struct_gen.wrapping_add(1);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn install(&mut self, ext: Ext, cx: &mut Context<Self>) {
        let pkg = ext.pkg.clone();
        let unload_first = self.installed.contains(&pkg) && self.versions.get(&pkg).is_some_and(|v| v == &ext.version);
        self.run_install(pkg, unload_first, move |dir| extensions::install(&ext, dir), |_, _, _| {}, cx);
    }

    /// A first install that also shows `lang` in Browse, when the extension has it and nothing was chosen before.
    pub fn install_in(&mut self, ext: Ext, lang: Option<String>, store: Entity<Store>, cx: &mut Context<Self>) {
        let pkg = ext.pkg.clone();
        let p = pkg.clone();
        let unload_first = self.installed.contains(&pkg) && self.versions.get(&pkg).is_some_and(|v| v == &ext.version);
        let then = move |r: &mut Registry, ok: bool, cx: &mut Context<Registry>| {
            if !ok || store.read(cx).languages(&p).is_some() {
                return;
            }
            if let Some(langs) = preferred(lang.as_deref(), &r.languages(&p)) {
                store.update(cx, |s, cx| s.set_languages(&p, langs, cx));
            }
        };
        self.run_install(pkg, unload_first, move |dir| extensions::install(&ext, dir), then, cx);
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

    /// Installs a sideloaded JAR and only adds it to `trusted_extensions` after install + load both succeed.
    pub fn install_local(&mut self, local: extensions::Local, icon: String, store: Entity<Store>, cx: &mut Context<Self>) {
        let pkg = local.pkg.clone();
        let p = pkg.clone();
        let unload_first = self.installed.contains(&pkg) && self.versions.get(&pkg).is_some_and(|v| v == &local.version);
        let then = move |_r: &mut Registry, ok: bool, cx: &mut Context<Registry>| {
            if !ok {
                return;
            }
            store.update(cx, |s, cx| {
                s.edit_prefs(cx, |prefs| {
                    if !prefs.trusted_extensions.contains(&p) {
                        prefs.trusted_extensions.push(p.clone());
                    }
                });
            });
        };
        self.run_install(pkg, unload_first, move |dir| extensions::install_local(&local, &icon, dir), then, cx);
    }

    fn run_install(
        &mut self,
        pkg: String,
        unload_first: bool,
        job: impl FnOnce(&std::path::Path) -> Result<PathBuf, String> + Send + 'static,
        then: impl FnOnce(&mut Self, bool, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if !self.busy.insert(pkg.clone()) {
            return;
        }
        cx.notify();
        let (host, dir) = (self.host.clone(), self.data_dir.clone());
        cx.spawn(async move |this, cx| {
            if unload_first
                && let Err(e) = host.call("unload", json!({ "pkg": pkg })).await
            {
                tracing::warn!(target: "registry", "pre-install unload {pkg} failed: {e}");
            }
            let jar = cx.background_executor().spawn(async move { job(&dir) }).await;
            let loaded_ok = match jar {
                Ok(jar) => load(&this, &host, cx, pkg.clone(), jar).await,
                Err(e) => {
                    let _ = this.update(cx, |r, _| r.status = e.into());
                    false
                }
            };
            let _ = this.update(cx, |r, cx| {
                r.busy.remove(&pkg);
                then(r, loaded_ok, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Unloads the package's classloader in the host and removes its JAR off the UI thread.
    pub fn uninstall(&mut self, pkg: &str, cx: &mut Context<Self>) {
        if !self.busy.insert(pkg.to_string()) {
            return;
        }
        let removed_sources: Vec<String> = self.sources.iter().filter(|s| s.pkg == pkg).map(|s| s.id.clone()).collect();
        self.installed.remove(pkg);
        self.versions.remove(pkg);
        self.origins.remove(pkg);
        self.keys.remove(pkg);
        self.icons.remove(pkg);
        self.errors.remove(pkg);
        for id in &removed_sources {
            self.health.remove(id);
            self.testing.remove(id);
        }
        self.sources.retain(|s| s.pkg != pkg);
        if self.status.starts_with(&format!("{pkg}: ")) {
            self.status = "".into();
        }
        self.rebuild_icon_lookup();
        self.rebuild_update_count();
        self.struct_gen = self.struct_gen.wrapping_add(1);
        let host = self.host.clone();
        let dir = self.data_dir.clone();
        let pkg_owned = pkg.to_string();
        cx.spawn(async move |this, cx| {
            let unload_err = host.call("unload", json!({ "pkg": pkg_owned })).await.err();
            if let Some(ref e) = unload_err {
                tracing::warn!(target: "registry", "unload {pkg_owned} failed: {e}");
            }
            let dir_pkg = pkg_owned.clone();
            cx.background_executor()
                .spawn(async move {
                    extensions::uninstall(&dir_pkg, &dir);
                    extensions::sweep_pkg(&dir, &dir_pkg);
                })
                .await;
            let _ = this.update(cx, |r, cx| {
                r.busy.remove(&pkg_owned);
                if let Some(e) = unload_err {
                    let msg = e.to_string();
                    let short = msg.lines().next().unwrap_or(&msg);
                    r.status = format!("Uninstalled on disk; restart to finish unloading {pkg_owned}: {short}").into();
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

async fn call_with_timeout(
    host: &Arc<Host>,
    exec: &gpui::BackgroundExecutor,
    op: &str,
    params: serde_json::Value,
    secs: u64,
) -> Result<serde_json::Value, crate::host::HostError> {
    let call_fut = Box::pin(host.call(op, params));
    let timer_fut = Box::pin(exec.timer(std::time::Duration::from_secs(secs)));
    match futures::future::select(call_fut, timer_fut).await {
        futures::future::Either::Left((res, _)) => res,
        futures::future::Either::Right((_, _)) => Err(crate::host::HostError::Failed(format!(
            "Timed out after {secs}s during {op}"
        ))),
    }
}

async fn run_source_probe(
    host: &Arc<Host>,
    exec: &gpui::BackgroundExecutor,
    source_id: &str,
    started: std::time::Instant,
) -> SourceHealth {
    const STEP_SECS: u64 = 20;
    let probe_err = |e: crate::host::HostError, started: std::time::Instant| -> SourceHealth {
        let is_cf = matches!(e, crate::host::HostError::Challenge { .. });
        let (kind, detail) = classify_source_error(&e.to_string(), is_cf);
        let ms = started.elapsed().as_millis() as u64;
        if is_cf {
            SourceHealth::Warn { ms, kind, detail }
        } else {
            SourceHealth::Fail { kind, detail }
        }
    };
    if let Err(e) = call_with_timeout(host, exec, "filters", json!({ "source": source_id }), STEP_SECS).await {
        return probe_err(e, started);
    }
    let popular = match call_with_timeout(host, exec, "popular", json!({ "source": source_id, "page": 1 }), STEP_SECS).await {
        Ok(v) => v,
        Err(e) => return probe_err(e, started),
    };
    let candidates: Vec<serde_json::Value> = popular["mangas"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter(|m| m["url"].as_str().is_some_and(|u| !u.is_empty()))
                .take(3)
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    if candidates.is_empty() {
        return SourceHealth::Fail {
            kind: HealthKind::ExtBug,
            detail: "Popular returned no series".into(),
        };
    }
    let mut first_chapter = None;
    let mut last_err = None;
    for manga in candidates {
        match call_with_timeout(
            host,
            exec,
            "update",
            json!({ "source": source_id, "manga": manga, "chapters": [], "needsDetails": true, "needsChapters": true }),
            STEP_SECS,
        )
        .await
        {
            Ok(updated) => {
                if let Some(ch) = updated["chapters"]
                    .as_array()
                    .and_then(|arr| arr.iter().find(|c| c["url"].as_str().is_some_and(|u| !u.is_empty())))
                    .cloned()
                {
                    first_chapter = Some(ch);
                    break;
                }
            }
            Err(e) => last_err = Some(e),
        }
    }
    let Some(first_chapter) = first_chapter else {
        return match last_err {
            Some(e) => probe_err(e, started),
            None => SourceHealth::Fail {
                kind: HealthKind::ExtBug,
                detail: "Update returned no chapters".into(),
            },
        };
    };
    let pages = match call_with_timeout(
        host,
        exec,
        "pages",
        json!({ "source": source_id, "chapter": first_chapter }),
        STEP_SECS,
    )
    .await
    {
        Ok(v) => v,
        Err(e) => return probe_err(e, started),
    };
    let valid_pages = pages.as_array().is_some_and(|arr| {
        arr.iter().any(|p| {
            p["url"].as_str().is_some_and(|u| !u.is_empty())
                || p["imageUrl"].as_str().is_some_and(|u| !u.is_empty())
        })
    });
    if !valid_pages {
        return SourceHealth::Fail {
            kind: HealthKind::ExtBug,
            detail: "Pages returned no image URLs".into(),
        };
    }
    SourceHealth::Ok { ms: started.elapsed().as_millis() as u64 }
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

async fn load(this: &WeakEntity<Registry>, host: &Arc<Host>, cx: &mut AsyncApp, pkg: String, jar: PathBuf) -> bool {
    let key = extensions::key_for(&jar);
    let version = extensions::version_of(&jar);
    let icon = extensions::icon_for(&jar);
    let origin = extensions::repo_for(&jar);
    let result = call(host, cx, "load", json!({ "jar": jar, "signingKey": key })).await;
    let ok = result.is_ok();
    let _ = this.update(cx, |r, cx| {
        apply_loaded(r, pkg, version, key, icon, origin, result);
        r.sources.sort_by(|a, b| crate::chapter_num::natural_cmp(&a.name, &b.name));
        r.rebuild_icon_lookup();
        r.rebuild_update_count();
        r.struct_gen = r.struct_gen.wrapping_add(1);
        cx.notify();
    });
    ok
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
        "en-gb" => "English (UK)".into(),
        "en-us" => "English (US)".into(),
        "eo" => "Esperanto".into(),
        "es" => "Spanish".into(),
        "es-es" => "Spanish (Spain)".into(),
        "es-mx" => "Spanish (Mexico)".into(),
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
        "pt-pt" => "Portuguese (Portugal)".into(),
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
        "zh" => "Chinese".into(),
        "zh-hans" => "Chinese (Simplified)".into(),
        "zh-cn" => "Chinese (Simplified, CN)".into(),
        "zh-hk" => "Chinese (Hong Kong)".into(),
        "zh-hant" => "Chinese (Traditional)".into(),
        "zh-tw" => "Chinese (Traditional, TW)".into(),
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
            health: Default::default(),
            testing: HashMap::new(),
            probe_gen: 0,
            index: None,
            update_candidates: vec![],
            update_count: 0,
            struct_gen: 0,
            index_gen: 0,
            status: "".into(),
            index_errors: HashMap::new(),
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
            health: Default::default(),
            testing: HashMap::new(),
            probe_gen: 0,
            index: None,
            update_candidates: vec![],
            update_count: 0,
            struct_gen: 0,
            index_gen: 0,
            status: "".into(),
            index_errors: HashMap::new(),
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
        assert_ne!(lang_label("zh"), lang_label("zh-hans"));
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
            health: Default::default(),
            testing: HashMap::new(),
            probe_gen: 0,
            index: None,
            update_candidates: vec![],
            update_count: 0,
            struct_gen: 0,
            index_gen: 0,
            status: "".into(),
            index_errors: HashMap::new(),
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

    #[test]
    fn classifies_source_probe_errors() {
        assert_eq!(classify_source_error("Challenge required", true).0, HealthKind::Cloudflare);
        assert_eq!(classify_source_error("HTTP error 503 cf-ray abc", false).0, HealthKind::Cloudflare);
        assert_eq!(classify_source_error("Please open in WebView", false).0, HealthKind::WebViewJs);
        assert_eq!(classify_source_error("app.cash.quickjs.QuickJsException: fail", false).0, HealthKind::WebViewJs);
        assert_eq!(classify_source_error("java.lang.IllegalStateException: SocketException reset", false).0, HealthKind::Network);
        assert_eq!(classify_source_error("java.lang.NoSuchMethodError: foo", false).0, HealthKind::ExtBug);
        assert_eq!(classify_source_error("java.net.SocketTimeoutException: timed out", false).0, HealthKind::Network);
        assert_eq!(classify_source_error("HTTP error 502", false).0, HealthKind::Network);
        assert_eq!(classify_source_error("HTTP error 403", false).0, HealthKind::Network);
        assert_eq!(classify_source_error("HTTP error 408", false).0, HealthKind::Network);
        assert_eq!(classify_source_error("HTTP error 522", false).0, HealthKind::Network);
        assert_eq!(classify_source_error("javax.net.ssl.SSLPeerUnverifiedException: javascript.example", false).0, HealthKind::Network);
    }

    #[test]
    fn icon_lookup_prefers_local_then_originating_repo() {
        let (wv_tx, _wv_rx) = futures::channel::mpsc::unbounded();
        let host = Host::dummy_for_test(wv_tx);
        let mut local_dup = Ext::orphan("p.local", "L", "1", vec![], "https://remote/wrong.png".into());
        local_dup.repo_url = "https://other/index.json".into();
        let mut other_repo = Ext::orphan("p.repo", "R", "1", vec![], "https://other/icon.png".into());
        other_repo.repo_url = "https://other/index.json".into();
        let mut orig_repo = Ext::orphan("p.repo", "R", "1", vec![], "https://orig/icon.png".into());
        orig_repo.repo_url = "https://orig/index.json".into();
        let mut r = Registry {
            host,
            data_dir: PathBuf::new(),
            sources: vec![],
            installed: HashSet::new(),
            versions: Default::default(),
            origins: [("p.local".into(), "local".into()), ("p.repo".into(), "https://orig/index.json".into())].into(),
            keys: Default::default(),
            icons: [("p.local".into(), "https://local-icon/a.png".into())].into(),
            icon_lookup: Default::default(),
            local_probe: std::cell::Cell::new(None),
            ready: true,
            busy: HashSet::new(),
            errors: Default::default(),
            health: Default::default(),
            testing: HashMap::new(),
            probe_gen: 0,
            index: Some(Arc::new(vec![local_dup, other_repo, orig_repo])),
            update_candidates: vec![],
            update_count: 0,
            struct_gen: 0,
            index_gen: 0,
            status: "".into(),
            index_errors: HashMap::new(),
        };
        r.rebuild_icon_lookup();
        assert_eq!(r.icon_url("p.local"), Some("https://local-icon/a.png"));
        assert_eq!(r.icon_url("p.repo"), Some("https://orig/icon.png"));
    }

    #[test]
    fn local_has_items_skips_hidden_files() {
        let dir = std::env::temp_dir().join(format!("nano-hidden-probe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".nomedia"), "").unwrap();
        std::fs::write(dir.join("desktop.ini"), "").unwrap();
        let (wv_tx, _wv_rx) = futures::channel::mpsc::unbounded();
        let host = Host::dummy_for_test(wv_tx);
        let r = Registry {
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
            ready: true,
            busy: HashSet::new(),
            errors: Default::default(),
            health: Default::default(),
            testing: HashMap::new(),
            probe_gen: 0,
            index: None,
            update_candidates: vec![],
            update_count: 0,
            struct_gen: 0,
            index_gen: 0,
            status: "".into(),
            index_errors: HashMap::new(),
        };
        assert!(!r.local_has_items(&dir));
        r.local_probe.set(None);
        std::fs::write(dir.join("Manga.cbz"), "").unwrap();
        assert!(r.local_has_items(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
