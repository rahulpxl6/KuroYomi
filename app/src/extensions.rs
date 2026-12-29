//! Extensions from the repos you add. A repo's signing key is pinned when you add it, and every jar is checked against it.
//! Everything here blocks, so run it off the main thread.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Extensions installed before repos could be added came from keiyoushi, signed with this.
const OLD_KEY: &str = "9add655a78e96c4ec7a53ef89dccb557cb5d767489fac5e785d671a5a75d4da2";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Repo {
    /// The repo's index.json.
    pub url: String,
    pub name: String,
    /// SHA-256 of the signing certificate, as listed when the repo was added.
    pub key: String,
}

#[derive(Clone, Debug)]
pub struct Ext {
    pub pkg: String,
    pub name: String,
    pub version: String,
    /// "all" for multi-language extensions.
    pub langs: Vec<String>,
    pub nsfw: bool,
    /// Some of its sources are 18+, some aren't.
    pub mixed: bool,
    /// Ids of its sources, which is how a series saved from one finds it after the extension is removed.
    pub source_ids: Vec<String>,
    pub sites: Vec<String>,
    pub site: Option<String>,
    pub icon_url: String,
    jar_url: String,
    /// The signing key of the repo it came from.
    pub key: String,
    /// The originating repo index URL (used for strict store-locking on updates).
    pub repo_url: String,
}

impl Ext {
    /// An installed extension that none of your repos lists any more.
    pub fn orphan(pkg: &str, name: &str, version: &str, langs: Vec<String>, icon_url: String) -> Ext {
        Ext { pkg: pkg.into(), name: name.into(), version: version.into(), langs, nsfw: false, mixed: false, source_ids: vec![], sites: vec![], site: None, icon_url, jar_url: String::new(), key: String::new(), repo_url: String::new() }
    }

    #[cfg(test)]
    pub fn is_update_over(&self, have: &str) -> bool {
        self.is_update_over_from_key(have, None, Some(&self.key))
    }

    /// Strict store-locking: updates are only offered from the originating repo URL (never across repos
    /// and never over a sideloaded `"local"` extension). Legacy installs without a `.repo` sidecar also
    /// enforce signing-key parity against `installed_key` when known.
    #[cfg(test)]
    pub fn is_update_over_from(&self, have: &str, origin_repo: Option<&str>) -> bool {
        self.is_update_over_from_key(have, origin_repo, None)
    }

    pub fn is_update_over_from_key(&self, have: &str, origin_repo: Option<&str>, installed_key: Option<&str>) -> bool {
        if self.key.is_empty() || !is_newer_version(&self.version, have) {
            return false;
        }
        let origin = origin_repo.filter(|s| !s.is_empty());
        let key = installed_key.filter(|s| !s.is_empty());
        if origin.is_none() && key.is_none() {
            return false;
        }
        if let Some(k) = key
            && !k.eq_ignore_ascii_case(&self.key)
        {
            return false;
        }
        match origin {
            Some("local") => false,
            Some(orig) => !self.repo_url.is_empty() && same_repo_url(&self.repo_url, orig),
            None => true,
        }
    }
}

/// True when `candidate` is strictly newer than `have` (semver first, with Android multi-part numeric fallback).
pub fn is_newer_version(candidate: &str, have: &str) -> bool {
    let normalize = |raw: &str| {
        let s = raw.trim();
        let s = s.strip_prefix('v').or_else(|| s.strip_prefix('V')).unwrap_or(s);
        let (main, build) = match s.split_once('+') {
            Some((m, b)) => (m, Some(b)),
            None => (s, None),
        };
        let main = main.replace('_', "-").to_ascii_lowercase();
        match build {
            Some(b) => format!("{main}+{b}"),
            None => main,
        }
    };
    let parse_semver = |s: &str| -> Option<semver::Version> {
        if let Ok(v) = semver::Version::parse(s) {
            return Some(v);
        }
        let (main, rest) = match s.find(['-', '+']) {
            Some(i) => (&s[..i], &s[i..]),
            None => (s, ""),
        };
        let parts: Vec<&str> = main.split('.').collect();
        match parts.len() {
            1 => semver::Version::parse(&format!("{}.0.0{rest}", parts[0])).ok(),
            2 => semver::Version::parse(&format!("{}.{}.0{rest}", parts[0], parts[1])).ok(),
            _ => None,
        }
    };
    let (cand_n, have_n) = (normalize(candidate), normalize(have));
    if cand_n.is_empty() || cand_n == have_n {
        return false;
    }
    if have_n.is_empty() {
        return true;
    }
    if let (Some(cv), Some(hv)) = (parse_semver(&cand_n), parse_semver(&have_n))
        && (cv.pre.is_empty() && hv.pre.is_empty() || !cv.pre.as_str().contains('-') && !hv.pre.as_str().contains('-'))
    {
        return cv > hv;
    }
    // Fallback for 4-part or non-semver Android versions (e.g. `1.4.2.10` vs `1.4.2.2`, `alpha_10` vs `alpha_2`).
    let split_ver = |s: &str| -> (Vec<u64>, Option<Vec<String>>) {
        let no_build = s.split('+').next().unwrap_or(s);
        let (core, pre) = match no_build.split_once('-') {
            Some((c, p)) => (
                c,
                Some(
                    p.split(['.', '-'])
                        .filter(|x| !x.is_empty())
                        .map(|x| x.to_ascii_lowercase())
                        .collect(),
                ),
            ),
            None => (no_build, None),
        };
        let nums: Option<Vec<u64>> = core.split('.').map(|seg| seg.parse::<u64>().ok()).collect();
        if let Some(mut v) = nums {
            while v.len() > 1 && v.last() == Some(&0) {
                v.pop();
            }
            (v, pre)
        } else {
            let parts: Vec<&str> = core.split('.').collect();
            let prefix_len = parts.iter().take_while(|seg| seg.parse::<u64>().is_ok()).count();
            if prefix_len > 0 {
                let mut v: Vec<u64> = parts[..prefix_len].iter().filter_map(|seg| seg.parse::<u64>().ok()).collect();
                while v.len() > 1 && v.last() == Some(&0) {
                    v.pop();
                }
                let mut trail: Vec<String> = parts[prefix_len..].iter().map(|s| s.to_ascii_lowercase()).collect();
                if let Some(p) = pre {
                    trail.extend(p);
                }
                (v, Some(trail))
            } else {
                (vec![], Some(vec![no_build.to_ascii_lowercase()]))
            }
        }
    };
    let (cc, cp) = split_ver(&cand_n);
    let (hc, hp) = split_ver(&have_n);
    if !cc.is_empty() && !hc.is_empty() {
        match cc.cmp(&hc) {
            std::cmp::Ordering::Greater => return true,
            std::cmp::Ordering::Less => return false,
            std::cmp::Ordering::Equal => {}
        }
        return match (cp, hp) {
            (None, Some(_)) => true,
            (Some(_), None) | (None, None) => false,
            (Some(a), Some(b)) => compare_prerelease(&a, &b) == std::cmp::Ordering::Greater,
        };
    }
    crate::chapter_num::natural_cmp(&cand_n, &have_n) == std::cmp::Ordering::Greater
}

fn compare_prerelease(a: &[String], b: &[String]) -> std::cmp::Ordering {
    for (x, y) in a.iter().zip(b.iter()) {
        let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(nx), Ok(ny)) => nx.cmp(&ny),
            (Ok(_), Err(_)) => std::cmp::Ordering::Less,
            (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
            (Err(_), Err(_)) => x.cmp(y),
        };
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

pub(crate) fn same_repo_url(a: &str, b: &str) -> bool {
    let split = |raw: &str| -> (String, String) {
        let t = raw.trim();
        let Some((scheme, rest)) = t.split_once("://") else {
            return (t.to_ascii_lowercase(), String::new());
        };
        let scheme_low = scheme.to_ascii_lowercase();
        let (host_raw, path_raw) = match rest.find(['/', '?', '#']) {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, ""),
        };
        let mut host_low = host_raw.to_ascii_lowercase();
        if scheme_low == "https" && let Some(h) = host_low.strip_suffix(":443") {
            host_low = h.to_string();
        } else if scheme_low == "http" && let Some(h) = host_low.strip_suffix(":80") {
            host_low = h.to_string();
        }
        let path = path_raw.trim_end_matches(['?', '#']);
        (format!("{scheme_low}://{host_low}"), path.to_string())
    };
    split(a) == split(b)
}

impl Ext {
    pub fn rows(&self) -> Vec<Ext> {
        if self.sites.is_empty() {
            return vec![self.clone()];
        }
        self.sites.iter().map(|s| Ext { name: s.clone(), site: Some(s.clone()), ..self.clone() }).collect()
    }
}

pub fn site_of(name: &str) -> String {
    let trimmed = name.trim_end();
    match trimmed.rsplit_once(" (") {
        Some((base, rest))
            if !base.trim().is_empty()
                && rest.strip_suffix(')').is_some_and(|digits| {
                    !digits.is_empty()
                        && !digits.starts_with('0')
                        && digits.bytes().all(|b| b.is_ascii_digit())
                        && digits.parse::<u32>().is_ok_and(|n| (2..=999).contains(&n))
                }) =>
        {
            base.trim_end().to_string()
        }
        _ => name.to_string(),
    }
}

pub fn split_sites(sources: &[(String, String)]) -> Vec<String> {
    let mut sites: Vec<String> = vec![];
    let mut split = false;
    for (lang, name) in sources {
        let site = site_of(name);
        split |= sources.iter().any(|(l, n)| l == lang && site_of(n) != site);
        if !sites.contains(&site) {
            sites.push(site);
        }
    }
    if split { sites } else { vec![] }
}

fn parse_url_scheme(raw: &str) -> Option<(&'static str, &str)> {
    let url = raw.trim();
    if url.is_empty() || url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return None;
    }
    let (scheme, rest) = match url.get(..7).filter(|s| s.eq_ignore_ascii_case("http://")) {
        Some(_) => ("http", &url[7..]),
        None => {
            url.get(..8).filter(|s| s.eq_ignore_ascii_case("https://"))?;
            ("https", &url[8..])
        }
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let host = if authority.starts_with('[') {
        let end = authority.find(']')?;
        let inner = &authority[1..end];
        let after = &authority[end + 1..];
        if inner.is_empty() || (!after.is_empty() && !after.starts_with(':')) {
            return None;
        }
        inner
    } else {
        authority.split(':').next().unwrap_or("")
    };
    if host.is_empty() || host.contains("..") {
        return None;
    }
    Some((scheme, url))
}

pub(crate) fn is_http_url(raw: &str) -> bool {
    parse_url_scheme(raw).is_some()
}

fn is_https_url(raw: &str) -> bool {
    matches!(parse_url_scheme(raw), Some(("https", _)))
}

/// Extension icons come from a public HTTP(S) CDN, never from the local filesystem.
pub fn fetch_icon(url: &str) -> Result<Vec<u8>, String> {
    let Some((scheme, clean)) = parse_url_scheme(url) else {
        return Err(format!("Refusing non-HTTP icon URL: {}", crate::net::redact_log(url)));
    };
    let profile = if scheme == "https" {
        crate::net::Profile::HttpsStrict
    } else {
        crate::net::Profile::IconHttp
    };
    let ag = crate::net::agent(profile);
    let res = crate::net::execute_with_retry(2, true, true, || {
        ag.get(clean).config().http_status_as_error(false).build().call()
    })
    .map_err(|e| format!("{}: {}", crate::net::redact_log(clean), crate::net::redact_log(&e.to_string())))?;
    crate::net::read_bytes_capped(res, 1024 * 1024)
}

fn split_url_tail(url: &str) -> (&str, &str) {
    match url.find(['?', '#']) {
        Some(i) => (&url[..i], &url[i..]),
        None => (url, ""),
    }
}

fn is_pb_index_url(input: &str) -> bool {
    let (head, _) = split_url_tail(input.trim());
    let path = head
        .split_once("://")
        .map_or(head, |(_, rest)| rest.find('/').map_or("", |i| &rest[i..]));
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .is_some_and(|file| file.to_ascii_lowercase().ends_with(".pb"))
}

/// Accepts index.min.json, repo.json, index.pb (mapped to sibling index.json), or just the repo folder.
fn index_url(input: &str) -> String {
    let (head, tail) = split_url_tail(input.trim());
    let head = head.trim_end_matches('/');
    let (prefix, path) = match head.split_once("://") {
        Some((scheme, rest)) => match rest.find('/') {
            Some(i) => (&head[..scheme.len() + 3 + i], &rest[i..]),
            None => (head, ""),
        },
        None => ("", head),
    };
    let base_path = match path.rsplit_once('/') {
        Some((dir, file))
            if {
                let low = file.to_ascii_lowercase();
                low.ends_with(".json") || low.ends_with(".pb")
            } =>
        {
            dir
        }
        _ => path,
    };
    format!("{prefix}{base_path}/index.json{tail}")
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_windows_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9" | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
    )
}

fn is_valid_pkg(pkg: &str) -> bool {
    !pkg.is_empty()
        && pkg.len() <= 200
        && !pkg.starts_with('.')
        && !pkg.ends_with('.')
        && !pkg.contains("..")
        && pkg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
        && !is_windows_reserved(pkg)
}

fn sanitize_version(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 100
        || trimmed.starts_with('.')
        || trimmed.ends_with('.')
        || trimmed.contains("..")
        || trimmed.contains(['/', '\\', ':', '\0'])
        || is_windows_reserved(trimmed)
    {
        return Err("Invalid extension version".into());
    }
    let clean = trimmed.replace('-', "_");
    if !clean.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'+') {
        return Err("Invalid extension version".into());
    }
    Ok(clean)
}

/// Reads a repo for the first time and remembers the key it's signed with.
pub fn add_repo(input: &str) -> Result<Repo, String> {
    let was_pb = is_pb_index_url(input);
    let url = index_url(input);
    if !is_https_url(&url) {
        return Err("Repo addresses start with https://".into());
    }
    let text = get(&url).and_then(Body::into_string).map_err(|e| {
        if was_pb {
            format!("Binary .pb repo indexes aren't supported directly (tried sibling index.json): {e}")
        } else {
            e
        }
    })?;
    let index: Value = serde_json::from_str(&text).map_err(|_| {
        if was_pb {
            "Binary .pb repo indexes aren't supported directly and no valid sibling index.json was found".into()
        } else {
            format!("{} isn't a repo index", crate::net::redact_log(&url))
        }
    })?;
    let key = index["signingKey"].as_str().filter(|k| is_hex64(k)).ok_or("This repo doesn't list a valid signing key")?.to_lowercase();
    let name = index["name"]
        .as_str()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or("Repo")
        .to_string();
    let list = parse_index_value(&index, &key, &url)?;
    if list.is_empty() {
        return Err(format!("This repo has no desktop (.jar) builds, so {} can't use its extensions", crate::ui::APP_NAME));
    }
    Ok(Repo { url, name, key })
}

/// Every repo's extensions, plus an error map keyed by `repo.url` for repos that failed.
pub fn fetch_index(repos: &[Repo], data_dir: &Path) -> (Vec<Ext>, HashMap<String, String>) {
    let mut list = vec![];
    let mut errors = HashMap::new();
    for repo in repos {
        let fetched = get(&repo.url).and_then(Body::into_string).and_then(|text| {
            let exts = parse_index(&text, &repo.key, &repo.url)?;
            if let Err(e) = save_index(&repo.url, &exts) {
                tracing::warn!(target: "extensions", "failed to cache index for {}: {e}", crate::net::redact_log(&repo.url));
            }
            Ok(exts)
        });
        match fetched {
            Ok(exts) => list.extend(exts),
            Err(e) => {
                let msg = if is_pb_index_url(&repo.url) {
                    format!("Binary .pb index requires a sibling index.json: {e}")
                } else {
                    e
                };
                errors.insert(repo.url.clone(), msg);
                list.extend(cached(repo, data_dir));
            }
        }
    }
    list.sort_by(|a, b| crate::chapter_num::natural_cmp(&a.name, &b.name));
    (list, errors)
}

fn encode_list(v: &[String]) -> Result<String, rusqlite::Error> {
    serde_json::to_string(v).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

/// Decodes JSON string arrays, falling back to legacy newline-delimited cache rows.
fn decode_list(s: String) -> Vec<String> {
    if s.is_empty() {
        return vec![];
    }
    if s.starts_with('[')
        && let Ok(list) = serde_json::from_str::<Vec<String>>(&s)
    {
        return list;
    }
    s.split('\n').map(str::to_string).collect()
}

fn save_index_on(c: &rusqlite::Connection, url: &str, exts: &[Ext]) -> rusqlite::Result<()> {
    let tx = c.unchecked_transaction()?;
    tx.execute("DELETE FROM repo_exts WHERE repo = ?1", [url])?;
    let mut put = tx.prepare(
        "INSERT INTO repo_exts(repo, pos, pkg, name, version, langs, nsfw, mixed, source_ids, sites, site, icon_url, jar_url, key) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
    )?;
    for (i, e) in exts.iter().enumerate() {
        put.execute(rusqlite::params![
            url,
            i as i64,
            e.pkg,
            e.name,
            e.version,
            encode_list(&e.langs)?,
            e.nsfw,
            e.mixed,
            encode_list(&e.source_ids)?,
            encode_list(&e.sites)?,
            e.site,
            e.icon_url,
            e.jar_url,
            e.key
        ])?;
    }
    drop(put);
    tx.commit()
}

/// Remembers what a repo listed, in place of the last list.
fn save_index(url: &str, exts: &[Ext]) -> Result<(), String> {
    match crate::cache_db::try_with(|c| save_index_on(c, url, exts)) {
        Some(Ok(())) => Ok(()),
        Some(Err(e)) => Err(e.to_string()),
        None => Err("cache database is not open".into()),
    }
}

fn load_index_on(c: &rusqlite::Connection, url: &str, key: &str) -> rusqlite::Result<Vec<Ext>> {
    let mut q = c.prepare("SELECT pkg, name, version, langs, nsfw, mixed, source_ids, sites, site, icon_url, jar_url, key FROM repo_exts WHERE repo = ?1 AND key = ?2 ORDER BY pos")?;
    q.query_map([url, key], |r| {
        Ok(Ext {
            pkg: r.get(0)?,
            name: r.get(1)?,
            version: r.get(2)?,
            langs: decode_list(r.get(3)?),
            nsfw: r.get(4)?,
            mixed: r.get(5)?,
            source_ids: decode_list(r.get(6)?),
            sites: decode_list(r.get(7)?),
            site: r.get(8)?,
            icon_url: r.get(9)?,
            jar_url: r.get(10)?,
            key: r.get(11)?,
            repo_url: url.to_string(),
        })
    })?
    .collect()
}

/// What a repo listed last time, only if it was listed under the key the repo has now.
fn load_index(url: &str, key: &str) -> Result<Vec<Ext>, String> {
    match crate::cache_db::try_with(|c| load_index_on(c, url, key)) {
        Some(Ok(rows)) => Ok(rows),
        Some(Err(e)) => Err(e.to_string()),
        None => Err("cache database is not open".into()),
    }
}

/// The saved list, or the file older versions kept in its place, which is moved into the database once saved successfully.
fn cached(repo: &Repo, data_dir: &Path) -> Vec<Ext> {
    match load_index(&repo.url, &repo.key) {
        Ok(saved) if !saved.is_empty() => return saved,
        Ok(_) => {}
        Err(e) => {
            tracing::warn!(target: "extensions", "failed to load cached index for {}: {e}", crate::net::redact_log(&repo.url));
        }
    }
    let file = legacy_file(data_dir, repo);
    let Some(exts) = std::fs::read_to_string(&file).ok().and_then(|t| parse_index(&t, &repo.key, &repo.url).ok()) else { return vec![] };
    match save_index(&repo.url, &exts) {
        Ok(()) => {
            let _ = std::fs::remove_file(file);
        }
        Err(e) => {
            tracing::warn!(target: "extensions", "keeping legacy index file after cache write error: {e}");
        }
    }
    exts
}

#[cfg(test)]
fn cached_on(c: &rusqlite::Connection, repo: &Repo, data_dir: &Path) -> Vec<Ext> {
    if let Ok(saved) = load_index_on(c, &repo.url, &repo.key)
        && !saved.is_empty()
    {
        return saved;
    }
    let file = legacy_file(data_dir, repo);
    let Some(exts) = std::fs::read_to_string(&file).ok().and_then(|t| parse_index(&t, &repo.key, &repo.url).ok()) else { return vec![] };
    if save_index_on(c, &repo.url, &exts).is_ok() {
        let _ = std::fs::remove_file(file);
    }
    exts
}

fn legacy_file(data_dir: &Path, repo: &Repo) -> PathBuf {
    let hash = crate::fnv(&repo.url);
    data_dir.join("repos").join(format!("{hash:016x}.json"))
}

pub fn cached_index(repos: &[Repo], data_dir: &Path) -> Vec<Ext> {
    let mut list: Vec<Ext> = repos.iter().flat_map(|r| cached(r, data_dir)).collect();
    list.sort_by(|a, b| crate::chapter_num::natural_cmp(&a.name, &b.name));
    list
}

/// Extensions without a desktop build are left out, since the host only loads jars.
fn parse_index(text: &str, key: &str, repo_url: &str) -> Result<Vec<Ext>, String> {
    let index: Value = serde_json::from_str(text).map_err(|e| format!("repo index: {e}"))?;
    parse_index_value(&index, key, repo_url)
}

fn parse_index_value(index: &Value, key: &str, repo_url: &str) -> Result<Vec<Ext>, String> {
    check_key(index["signingKey"].as_str(), key)?;
    let list: Vec<Ext> = index["extensionList"]["extensions"]
        .as_array()
        .ok_or("repo index has no extensions")?
        .iter()
        .filter_map(|e| {
            let mut langs: Vec<String> = e["sources"]
                .as_array()?
                .iter()
                .filter_map(|s| s["language"].as_str().map(|l| l.trim().to_ascii_lowercase()))
                .filter(|l| !l.is_empty())
                .collect();
            let pairs: Vec<(String, String)> = e["sources"]
                .as_array()?
                .iter()
                .filter_map(|s| Some((s["language"].as_str()?.trim().to_ascii_lowercase(), s["name"].as_str()?.to_string())))
                .collect();
            langs.sort();
            langs.dedup();
            if langs.len() > 3 {
                langs = vec!["all".into()];
            }
            let pkg = e["packageName"].as_str()?.trim();
            if !is_valid_pkg(pkg) {
                return None;
            }
            let version = sanitize_version(e["versionName"].as_str()?).ok()?;
            let jar_url = e["resources"]["jarUrl"].as_str()?.trim();
            if !is_https_url(jar_url) {
                return None;
            }
            let raw_icon = e["resources"]["iconUrl"].as_str().unwrap_or_default().trim();
            let icon_url = if is_http_url(raw_icon) { raw_icon.to_string() } else { String::new() };
            let raw_name = e["name"].as_str()?;
            Some(Ext {
                pkg: pkg.to_string(),
                name: raw_name.strip_prefix("Tachiyomi: ").unwrap_or(raw_name).to_string(),
                version,
                langs,
                nsfw: e["contentWarning"] == "CONTENT_WARNING_NSFW",
                mixed: e["contentWarning"] == "CONTENT_WARNING_MIXED",
                source_ids: e["sources"].as_array()?.iter().filter_map(|s| s["id"].as_str().map(str::to_string)).collect(),
                sites: split_sites(&pairs),
                site: None,
                icon_url,
                jar_url: jar_url.to_string(),
                key: key.to_string(),
                repo_url: repo_url.to_string(),
            })
        })
        .collect();
    Ok(list)
}

const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;

fn verify_manifest_entry<R: Read + std::io::Seek>(zip: &mut zip::ZipArchive<R>) -> Result<(), String> {
    let entry = zip
        .by_name("AndroidManifest.xml")
        .map_err(|_| "Extension JAR is missing AndroidManifest.xml.".to_string())?;
    if entry.is_dir() {
        return Err("Extension JAR AndroidManifest.xml is a directory.".into());
    }
    let mut limited = entry.take(MAX_MANIFEST_BYTES + 1);
    let read = std::io::copy(&mut limited, &mut std::io::sink())
        .map_err(|e| format!("Corrupt AndroidManifest.xml in extension JAR: {e}"))?;
    if read > MAX_MANIFEST_BYTES {
        return Err("Extension JAR AndroidManifest.xml exceeds size limit.".into());
    }
    Ok(())
}

fn verify_jar_bytes(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() < 4 || &bytes[..4] != b"PK\x03\x04" {
        return Err("Extension file is not a valid ZIP/JAR archive.".into());
    }
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|e| format!("Corrupt extension JAR archive: {e}"))?;
    verify_manifest_entry(&mut zip)
}

fn verify_jar_file(path: &Path) -> Result<(), String> {
    use std::io::Seek;
    let lp = crate::fs_util::long_path(path);
    let meta = std::fs::metadata(&lp).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() < 4 || meta.len() > 64 * 1024 * 1024 {
        return Err("Cached extension JAR is empty, too large, or not a file.".into());
    }
    let mut file = std::fs::File::open(&lp).map_err(|e| e.to_string())?;
    let mut magic = [0u8; 4];
    file.read_exact(&mut magic).map_err(|e| e.to_string())?;
    if &magic != b"PK\x03\x04" {
        return Err("Cached extension JAR has an invalid header.".into());
    }
    file.rewind().map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("Corrupt cached JAR: {e}"))?;
    verify_manifest_entry(&mut zip)
}

fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("extensions")
}

/// Downloads the jar unless a verified copy of this version is already here, enforces strict store/key locking, and removes older versions.
pub fn install(ext: &Ext, data_dir: &Path) -> Result<PathBuf, String> {
    if !is_https_url(&ext.jar_url) {
        return Err("Refusing non-HTTPS extension download URL.".into());
    }
    if !is_hex64(&ext.key) {
        return Err("Refusing extension with an invalid signing key.".into());
    }
    check_origin_lock(&ext.pkg, &ext.repo_url, &ext.key, data_dir)?;
    let jar = jar_path(data_dir, &ext.pkg, &ext.version)?;
    let jar_lp = crate::fs_util::long_path(&jar);
    let rem_lp = crate::fs_util::long_path(&jar.with_extension("removed"));
    let cached_ok = jar_lp.is_file() && !rem_lp.exists() && verify_jar_file(&jar).is_ok();
    let mut wrote_new = false;
    if !cached_ok {
        let bytes = get(&ext.jar_url)?.into_bytes()?;
        verify_jar_bytes(&bytes)?;
        write_jar(&jar, &bytes)?;
        wrote_new = true;
    }
    match finish(&ext.pkg, &jar, &ext.key, &ext.repo_url, data_dir) {
        Ok(p) => Ok(p),
        Err(e) => {
            if wrote_new {
                let _ = std::fs::remove_file(&jar_lp);
            }
            Err(e)
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Local {
    pub path: PathBuf,
    pub pkg: String,
    pub name: String,
    pub version: String,
    pub key: String,
}

pub fn local_from(path: PathBuf, info: &Value) -> Result<Local, String> {
    let text = |k: &str| info[k].as_str().unwrap_or_default().to_string();
    let (pkg, key) = (text("pkg"), text("key"));
    let name = Some(text("name")).filter(|n| !n.is_empty()).unwrap_or_else(|| pkg.rsplit('.').next().unwrap_or(&pkg).to_string());
    // The file name is `<package>-<version>.jar`, so neither may hold a dash or traversal characters.
    let version = sanitize_version(&text("version")).map_err(|_| "This jar doesn't look like an extension")?;
    if !is_valid_pkg(&pkg) || !is_hex64(&key) {
        return Err("This jar doesn't look like an extension".into());
    }
    Ok(Local { path, pkg, name, version, key: key.to_lowercase() })
}

/// The icon is a URL or a file. Locks sideloaded extensions to `"local"` so repos can't overwrite them.
pub fn install_local(local: &Local, icon: &str, data_dir: &Path) -> Result<PathBuf, String> {
    check_origin_lock(&local.pkg, "local", &local.key, data_dir)?;
    let jar = jar_path(data_dir, &local.pkg, &local.version)?;
    let bytes = crate::fs_util::read_file_capped(&local.path, 64 * 1024 * 1024, "extension jar")?;
    verify_jar_bytes(&bytes)?;
    let same_path = match (std::fs::canonicalize(&jar), std::fs::canonicalize(&local.path)) {
        (Ok(a), Ok(b)) => a == b,
        _ => crate::fs_util::long_path(&jar) == crate::fs_util::long_path(&local.path),
    };
    let mut wrote_new = false;
    if !same_path {
        write_jar(&jar, &bytes)?;
        wrote_new = true;
    }
    let finished = match finish_with_icon(&local.pkg, &jar, &local.key, "local", Some(icon.trim()), data_dir) {
        Ok(p) => p,
        Err(e) => {
            if wrote_new {
                let _ = std::fs::remove_file(crate::fs_util::long_path(&jar));
            }
            return Err(e);
        }
    };
    Ok(finished)
}

fn check_origin_lock(pkg: &str, incoming_repo: &str, incoming_key: &str, data_dir: &Path) -> Result<(), String> {
    if incoming_repo.trim().is_empty() {
        return Err("Refusing extension install without an originating repo URL.".into());
    }
    for (p, existing) in installed(data_dir) {
        if p != pkg {
            continue;
        }
        let existing_key = key_for(&existing);
        if !existing_key.eq_ignore_ascii_case(incoming_key) {
            return Err("Extension is already installed with a different signing key; uninstall it first to switch sources.".into());
        }
        if let Some(orig) = repo_for(&existing) {
            if orig == "local" && incoming_repo != "local" {
                return Err("This extension was installed locally; uninstall it first before installing from a repo.".into());
            }
            if orig != "local" && incoming_repo == "local" {
                return Err("This extension came from a repo; uninstall it first before installing a local JAR.".into());
            }
            if !same_repo_url(&orig, incoming_repo) {
                return Err("Extension is locked to its originating repo; uninstall it first to switch repos.".into());
            }
        }
    }
    Ok(())
}

fn jar_path(data_dir: &Path, pkg: &str, version: &str) -> Result<PathBuf, String> {
    if !is_valid_pkg(pkg) {
        return Err("Invalid extension package name".into());
    }
    if version.contains('-') {
        return Err("Invalid extension version".into());
    }
    let clean_ver = sanitize_version(version)?;
    let dir = dir(data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file_name = format!("{pkg}-{clean_ver}.jar");
    let path = dir.join(&file_name);
    if path.parent() != Some(dir.as_path()) || path.file_name().and_then(|f| f.to_str()) != Some(file_name.as_str()) {
        return Err("Extension path escapes extensions directory".into());
    }
    Ok(path)
}

fn write_jar(jar: &Path, bytes: &[u8]) -> Result<(), String> {
    let lp = crate::fs_util::long_path(jar);
    if let Some(parent) = lp.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let part = crate::fs_util::TempFileGuard::new(crate::fs_util::temp_sibling_with_ext(&lp, "part"));
    std::fs::write(part.path(), bytes).map_err(|e| e.to_string())?;
    crate::fs_util::rename_retry(part.path(), &lp).map_err(|e| e.to_string())?;
    let _ = part.disarm();
    Ok(())
}

fn finish(pkg: &str, jar: &Path, key: &str, repo_url: &str, data_dir: &Path) -> Result<PathBuf, String> {
    finish_with_icon(pkg, jar, key, repo_url, None, data_dir)
}

fn finish_with_icon(
    pkg: &str,
    jar: &Path,
    key: &str,
    repo_url: &str,
    icon: Option<&str>,
    data_dir: &Path,
) -> Result<PathBuf, String> {
    let repo_file = jar.with_extension("repo");
    let repo_lp = crate::fs_util::long_path(&repo_file);
    let key_file = jar.with_extension("key");
    let key_lp = crate::fs_util::long_path(&key_file);
    let icon_file = jar.with_extension("icon");
    let icon_lp = crate::fs_util::long_path(&icon_file);
    let rem_lp = crate::fs_util::long_path(&jar.with_extension("removed"));

    let prev_repo = std::fs::read(&repo_lp).ok();
    let prev_key = std::fs::read(&key_lp).ok();
    let prev_icon = std::fs::read(&icon_lp).ok();
    let restore = |file: &Path, lp: &Path, prev: Option<&Vec<u8>>| match prev {
        Some(old) => {
            let _ = crate::fs_util::atomic_write(file, old);
        }
        None => {
            let _ = std::fs::remove_file(lp);
        }
    };

    if !repo_url.trim().is_empty() {
        crate::fs_util::atomic_write(&repo_file, repo_url.trim()).map_err(|e| e.to_string())?;
    }
    if let Err(e) = crate::fs_util::atomic_write(&key_file, key) {
        if !repo_url.trim().is_empty() {
            restore(&repo_file, &repo_lp, prev_repo.as_ref());
        }
        return Err(e.to_string());
    }
    if let Some(icon_val) = icon {
        let icon_res = if icon_val.is_empty() {
            if icon_lp.exists() {
                std::fs::remove_file(&icon_lp)
            } else {
                Ok(())
            }
        } else {
            crate::fs_util::atomic_write(&icon_file, icon_val)
        };
        if let Err(e) = icon_res {
            if !repo_url.trim().is_empty() {
                restore(&repo_file, &repo_lp, prev_repo.as_ref());
            }
            restore(&key_file, &key_lp, prev_key.as_ref());
            restore(&icon_file, &icon_lp, prev_icon.as_ref());
            return Err(e.to_string());
        }
    }
    if rem_lp.exists()
        && let Err(e) = std::fs::remove_file(&rem_lp)
    {
        if !repo_url.trim().is_empty() {
            restore(&repo_file, &repo_lp, prev_repo.as_ref());
        }
        restore(&key_file, &key_lp, prev_key.as_ref());
        if icon.is_some() {
            restore(&icon_file, &icon_lp, prev_icon.as_ref());
        }
        return Err(format!("Could not clear pending removal marker: {e}"));
    }
    for (p, other) in installed(data_dir) {
        if p == pkg && other != jar {
            remove(&other);
        }
    }
    Ok(jar.to_path_buf())
}

fn remove(jar: &Path) {
    // Windows can't delete a jar the host has open, so it's marked here and swept at the next start
    if std::fs::remove_file(jar).is_err() && jar.exists() {
        let _ = crate::fs_util::atomic_write(&jar.with_extension("removed"), b"");
    } else {
        let _ = std::fs::remove_file(jar.with_extension("removed"));
    }
    let _ = std::fs::remove_file(jar.with_extension("key"));
    let _ = std::fs::remove_file(jar.with_extension("icon"));
    let _ = std::fs::remove_file(jar.with_extension("repo"));
}

/// Originating repo index URL (or `"local"` for sideloaded JARs), if recorded.
pub fn repo_for(jar: &Path) -> Option<String> {
    std::fs::read_to_string(jar.with_extension("repo")).ok().map(|r| r.trim().to_string()).filter(|r| !r.is_empty())
}

pub fn icon_for(jar: &Path) -> Option<String> {
    std::fs::read_to_string(jar.with_extension("icon")).ok().map(|i| i.trim().to_string()).filter(|i| !i.is_empty())
}

/// The key a jar must be signed with: the one its repo had when it was installed.
pub fn key_for(jar: &Path) -> String {
    std::fs::read_to_string(jar.with_extension("key")).map(|k| k.trim().to_lowercase()).unwrap_or_else(|_| OLD_KEY.into())
}

/// The version in `<package>-<version>.jar`.
pub fn version_of(jar: &Path) -> String {
    jar.file_stem().and_then(|f| f.to_str()).and_then(|f| f.rsplit_once('-')).map_or(String::new(), |(_, v)| v.to_string())
}

pub fn uninstall(pkg: &str, data_dir: &Path) {
    for (p, jar) in installed(data_dir) {
        if p == pkg {
            remove(&jar);
        }
    }
}

/// Retries deleting tombstoned JARs for `pkg` and cleans stale `.part`/`.tmp` files immediately after the host closes their classloader.
pub fn sweep_pkg(data_dir: &Path, pkg: &str) {
    for (p, jar) in jars(data_dir) {
        if p == pkg && jar.with_extension("removed").exists() {
            remove(&jar);
        }
    }
    sweep_temp_files(data_dir, Some(pkg));
}

fn sweep_temp_files(data_dir: &Path, only_pkg: Option<&str>) {
    let Ok(entries) = std::fs::read_dir(dir(data_dir)) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        let is_tmp = name.ends_with(".part") || name.ends_with(".tmp");
        if !is_tmp {
            continue;
        }
        // Hashed >240-byte `.kuroyomi.<hex>...` temps are swept during startup `sweep()`.
        let matches = match only_pkg {
            None => true,
            Some(pkg) => name.starts_with(&format!(".{pkg}-")),
        };
        if matches {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Installed jars, leaving out the ones waiting to be deleted.
pub fn installed(data_dir: &Path) -> Vec<(String, PathBuf)> {
    jars(data_dir).into_iter().filter(|(_, jar)| !jar.with_extension("removed").exists()).collect()
}

/// Deletes what couldn't be while the host had it open, plus stale temp files and orphaned sidecars.
pub fn sweep(data_dir: &Path) {
    let all = jars(data_dir);
    let keyed = |jar: &Path| jar.with_extension("key").exists();
    for (pkg, jar) in &all {
        // Older builds lost the key but not the jar, which is only certain when another version has one
        let left_behind = !keyed(jar) && all.iter().any(|(p, other)| p == pkg && keyed(other));
        if left_behind || jar.with_extension("removed").exists() {
            remove(jar);
        }
    }
    sweep_temp_files(data_dir, None);
    let live_stems: std::collections::HashSet<_> = jars(data_dir)
        .into_iter()
        .filter_map(|(_, p)| p.file_stem().map(|s| s.to_os_string()))
        .collect();
    if let Ok(entries) = std::fs::read_dir(dir(data_dir)) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else { continue };
            if matches!(ext, "key" | "icon" | "repo" | "removed")
                && let Some(stem) = path.file_stem()
                && !live_stems.contains(stem)
            {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

/// Every jar on disk, named `<package>-<version>.jar`.
fn jars(data_dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir(data_dir)) else { return vec![] };
    let mut list: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter_map(|p| Some((package_of(p.file_name()?.to_str()?)?, p)))
        .collect();
    list.sort();
    list
}

pub(crate) fn package_of(file: &str) -> Option<String> {
    Some(file.strip_suffix(".jar")?.rsplit_once('-')?.0.to_string())
}

/// A key other than the pinned one means the repo changed hands or was tampered with.
fn check_key(listed: Option<&str>, pinned: &str) -> Result<(), String> {
    if !is_hex64(pinned) {
        return Err("pinned signing key is invalid".into());
    }
    match listed {
        Some(k) if is_hex64(k) && k.eq_ignore_ascii_case(pinned) => Ok(()),
        Some(k) if !is_hex64(k) => Err("repo index has an invalid signingKey".into()),
        Some(k) => Err(format!(
            "this repo now lists a different signing key ({k}), so nothing from it will be installed. \
             It may have changed hands or been tampered with. Remove and re-add it only if you trust the new key."
        )),
        None => Err("repo index has no signingKey".into()),
    }
}

fn get(url: &str) -> Result<Body, String> {
    if !is_https_url(url) {
        return Err(format!("Refusing non-HTTPS URL: {}", crate::net::redact_log(url)));
    }
    let ag = crate::net::agent(crate::net::Profile::Extension);
    crate::net::execute_with_retry(2, true, true, || {
        ag.get(url).config().http_status_as_error(false).build().call()
    })
    .map(Body)
    .map_err(|e| format!("{}: {}", crate::net::redact_log(url), crate::net::redact_log(&e.to_string())))
}

struct Body(ureq::http::Response<ureq::Body>);

impl Body {
    fn into_bytes(self) -> Result<Vec<u8>, String> {
        crate::net::read_bytes_capped(self.0, 64 * 1024 * 1024)
    }
    fn into_string(self) -> Result<String, String> {
        crate::net::read_string_capped(self.0, 64 * 1024 * 1024)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> Repo {
        Repo { url: "https://r.example/index.json".into(), name: "R".into(), key: "ab".repeat(32) }
    }

    /// Spelled out with no `..` so a new field stops this compiling until it's saved in `save_index` and read in `load_index`.
    fn ext(n: usize) -> Ext {
        Ext {
            pkg: format!("pkg.{n}"),
            name: format!("Ext {n}"),
            version: "1.4.2".into(),
            langs: vec!["en".into(), "ja".into()],
            nsfw: true,
            mixed: true,
            source_ids: vec!["11".into(), "22".into()],
            sites: vec!["a.example".into(), "b.example".into()],
            site: Some("a.example".into()),
            icon_url: "https://i.example/icon.png".into(),
            jar_url: "https://j.example/ext.jar".into(),
            key: repo().key,
            repo_url: repo().url,
        }
    }

    fn make_test_jar_bytes() -> Vec<u8> {
        use std::io::Write;
        let buf = std::io::Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(buf);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("AndroidManifest.xml", opts).unwrap();
        zip.write_all(b"<manifest/>").unwrap();
        zip.finish().unwrap().into_inner()
    }

    fn unique_temp_dir(label: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("nano-{label}-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_saved_list_reads_back_whole_and_in_order() {
        let conn = crate::cache_db::memory();
        let list = vec![ext(2), ext(1), Ext { langs: vec![], source_ids: vec![], sites: vec![], site: None, nsfw: false, mixed: false, ..ext(3) }];
        save_index_on(&conn, &repo().url, &list).unwrap();
        let back = load_index_on(&conn, &repo().url, &repo().key).unwrap();
        assert_eq!(format!("{back:?}"), format!("{list:?}"), "a field was not saved, add it to save_index and load_index");
        // Verify JSON array encoding & legacy newline fallback.
        let raw_langs: String = conn
            .query_row("SELECT langs FROM repo_exts WHERE repo = ?1 AND pos = 0", [repo().url], |r| r.get(0))
            .unwrap();
        assert_eq!(raw_langs, r#"["en","ja"]"#);
        assert_eq!(decode_list("en\nja".into()), vec!["en", "ja"]);
        assert_eq!(decode_list(r#"["a\nb","c"]"#.into()), vec!["a\nb", "c"]);
        assert_eq!(decode_list(String::new()), Vec::<String>::new());

        save_index_on(&conn, &repo().url, &list[..1]).unwrap();
        assert_eq!(load_index_on(&conn, &repo().url, &repo().key).unwrap().len(), 1, "a new list replaces the old one");
        assert!(load_index_on(&conn, &repo().url, &"cd".repeat(32)).unwrap().is_empty(), "a list saved under another key isn't trusted");
    }

    #[test]
    fn only_a_listed_extension_with_another_version_is_an_update() {
        assert!(ext(1).is_update_over("1.4.1"));
        assert!(!ext(1).is_update_over("1.4.2"));
        assert!(!ext(1).is_update_over("1.4.3"), "downgrades are not updates");
        assert!(!ext(1).is_update_over("2.0.0"), "downgrades are not updates");
        assert!(!Ext::orphan("p", "n", "1", vec![], String::new()).is_update_over("0.9"));
        assert!(is_newer_version("1.4.2.10", "1.4.2.2"));
        assert!(!is_newer_version("1.4.2.2", "1.4.2.10"));
        assert!(is_newer_version("1.4.2-alpha_10", "1.4.2-alpha_2"));
        assert!(!is_newer_version("1.4.2-alpha_2", "1.4.2-alpha_10"));
        assert!(!is_newer_version("1.4.2.alpha", "1.4.2"));
        assert!(is_newer_version("1.4.2", "1.4.2.alpha"));
        assert!(is_newer_version("1.4.2", "1.4.2-beta"));
        assert!(is_newer_version("1.4.2-Beta", "1.4.2-alpha"));
        assert!(!is_newer_version("1.4.2_beta", "1.4.2"));
        assert!(!is_newer_version("1.4.0", "1.4"));
        assert!(is_newer_version("v1.5", "1.4.9"));
        // Legacy install without origin enforces signing-key equality when known, and rejects missing key.
        assert!(!ext(1).is_update_over_from_key("1.4.1", None, Some(&"cd".repeat(32))));
        assert!(!ext(1).is_update_over_from_key("1.4.1", None, None));
        assert!(ext(1).is_update_over_from_key("1.4.1", None, Some(&repo().key)));
    }

    #[test]
    fn the_file_older_versions_kept_is_moved_into_the_database() {
        let dir = unique_temp_dir("legacy");
        let repo = Repo { url: "https://legacy.example/index.json".into(), ..repo() };
        std::fs::create_dir_all(dir.join("repos")).unwrap();
        let index = serde_json::json!({ "signingKey": repo.key, "extensionList": { "extensions": [{
            "packageName": "pkg.old", "name": "Tachiyomi: Old", "versionName": "1.0",
            "sources": [{ "id": "5", "language": "en", "name": "Old" }], "resources": { "jarUrl": "https://j.example/old.jar" } }] } });
        let file = legacy_file(&dir, &repo);
        std::fs::write(&file, index.to_string()).unwrap();
        let conn = crate::cache_db::memory();
        assert_eq!(cached_on(&conn, &repo, &dir).iter().map(|e| e.pkg.as_str()).collect::<Vec<_>>(), ["pkg.old"]);
        assert!(!file.exists(), "the old file is gone once it's imported");
        assert_eq!(cached_on(&conn, &repo, &dir).len(), 1, "and the list now comes from the database");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_picked_jar_installs_under_its_own_key_and_replaces_older_versions() {
        let dir = unique_temp_dir("local");
        std::fs::create_dir_all(&dir).unwrap();
        let picked = dir.join("mine.jar");
        std::fs::write(&picked, make_test_jar_bytes()).unwrap();
        let info = |v: &str| serde_json::json!({ "pkg": "my.ext", "version": v, "name": "Mine", "key": "ab".repeat(32) });
        let old = local_from(picked.clone(), &info("1.0-beta")).unwrap();
        assert_eq!(old.version, "1.0_beta", "a dash would break the file name");
        install_local(&old, "", &dir).unwrap();
        let new = local_from(picked, &info("1.1")).unwrap();
        let jar = install_local(&new, " /tmp/icon.png ", &dir).unwrap();
        assert_eq!(installed(&dir), vec![("my.ext".to_string(), jar.clone())], "the older version is gone");
        assert_eq!(key_for(&jar), "ab".repeat(32));
        assert_eq!(icon_for(&jar).as_deref(), Some("/tmp/icon.png"));
        // Rejects corrupt / non-JAR files.
        let bad = dir.join("corrupt.jar");
        std::fs::write(&bad, b"not a zip").unwrap();
        let bad_local = local_from(bad, &info("1.2")).unwrap();
        assert!(install_local(&bad_local, "", &dir).is_err());
        assert!(local_from(dir.join("x.jar"), &serde_json::json!({ "pkg": "../x", "key": "ab".repeat(32) })).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_the_pinned_key_is_accepted() {
        assert!(check_key(Some(OLD_KEY), OLD_KEY).is_ok());
        assert!(check_key(Some(&OLD_KEY.to_uppercase()), OLD_KEY).is_ok());
        assert!(check_key(Some("00".repeat(32).as_str()), OLD_KEY).unwrap_err().contains("different signing key"));
        assert!(check_key(None, OLD_KEY).is_err());
    }

    #[test]
    fn any_file_in_a_repo_folder_points_at_its_index() {
        let want = "https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.json";
        for input in [
            "https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.min.json",
            "https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.pb",
            "https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.min.PB",
            "https://raw.githubusercontent.com/keiyoushi/extensions/repo/repo.json",
            "https://raw.githubusercontent.com/keiyoushi/extensions/repo/",
            " https://raw.githubusercontent.com/keiyoushi/extensions/repo ",
        ] {
            assert_eq!(index_url(input), want);
        }
        assert_eq!(
            index_url("https://example.com/repo/index.json?ref=main"),
            "https://example.com/repo/index.json?ref=main"
        );
        assert!(is_pb_index_url("https://example.com/repo/index.pb?v=1"));
        assert!(!is_pb_index_url("https://example.com/repo/index.json"));
    }

    #[test]
    fn parses_the_index_and_jar_names() {
        let index = serde_json::json!({
            "signingKey": OLD_KEY,
            "extensionList": { "extensions": [
                { "name": "Tachiyomi: Zeta", "packageName": "a.zeta", "versionName": "1.4.2",
                  "contentWarning": "CONTENT_WARNING_NSFW", "resources": { "jarUrl": "https://x/z.jar" },
                  "sources": [{ "language": "en", "id": "11" }, { "language": "es" }, { "language": "en" }] },
                { "name": "Alpha", "packageName": "a.alpha", "versionName": "1.0",
                  "contentWarning": "CONTENT_WARNING_MIXED", "resources": { "jarUrl": "https://x/a.jar" },
                  "sources": [{ "language": "fr" }, { "language": "de" }, { "language": "it" }, { "language": "pt" }] }
            ]}
        });
        let mut list = parse_index(&index.to_string(), OLD_KEY, "https://r.example/index.json").unwrap();
        list.sort_by(|a, b| crate::chapter_num::natural_cmp(&a.name, &b.name));
        assert_eq!(list.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Alpha", "Zeta"]);
        assert_eq!(list[0].langs, ["all"]);
        assert_eq!(list[1].langs, ["en", "es"]);
        assert_eq!(list[1].source_ids, ["11"]);
        assert!(list[1].nsfw && !list[0].nsfw && list[0].mixed && !list[1].mixed);
        assert_eq!(package_of("eu.kanade.tachiyomi.extension.all.mangadex-1.6.4.jar").unwrap(), "eu.kanade.tachiyomi.extension.all.mangadex");
        assert_eq!(package_of("x.part"), None);
    }

    #[test]
    fn sweeps_jars_that_could_not_be_deleted() {
        let data = std::env::temp_dir().join(format!("nano-sweep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(dir(&data)).unwrap();
        let file = |name: &str| dir(&data).join(name);
        for name in ["gone-1.jar", "gone-1.removed", "old-1.jar", "old-2.jar", "old-2.key", "legacy-1.jar"] {
            std::fs::write(file(name), "").unwrap();
        }
        let names = || installed(&data).into_iter().map(|(_, j)| j.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(names(), ["legacy-1.jar", "old-1.jar", "old-2.jar"]);
        sweep(&data);
        assert_eq!(names(), ["legacy-1.jar", "old-2.jar"]);
        assert!(!file("gone-1.jar").exists() && !file("gone-1.removed").exists() && !file("old-1.jar").exists());
        // Temp files (.part/.tmp) and orphaned sidecars are swept cleanly.
        std::fs::write(file("orphan.key"), "abc").unwrap();
        std::fs::write(file(".partial.1.2.part"), "abc").unwrap();
        sweep(&data);
        assert!(!file("orphan.key").exists() && !file(".partial.1.2.part").exists());
        // A directory can't be removed as a file, which stands in for a locked jar
        std::fs::create_dir(file("held-1.jar")).unwrap();
        uninstall("held", &data);
        assert!(file("held-1.removed").exists() && !names().contains(&"held-1.jar".to_string()));
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn splits_sites_sharing_a_jar() {
        let src = |v: &[(&str, &str)]| v.iter().map(|(l, n)| (l.to_string(), n.to_string())).collect::<Vec<_>>();
        assert_eq!(split_sites(&src(&[("en", "LewdManhwa"), ("en", "Toonx"), ("en", "Toonz")])), ["LewdManhwa", "Toonx", "Toonz"]);
        assert!(split_sites(&src(&[("all", "Komga"), ("all", "Komga (2)"), ("all", "Komga (3)")])).is_empty());
        assert!(split_sites(&src(&[("en", "MangaToon"), ("es", "MangaToon"), ("fr", "MangaToon")])).is_empty());
        assert!(split_sites(&src(&[("en", "Site"), ("es", "Sitio")])).is_empty());
        assert_eq!(site_of("Shadow Manga (+18)"), "Shadow Manga (+18)");
        assert_eq!(site_of("(2024)"), "(2024)");
        assert_eq!(site_of("Manga (2024)"), "Manga (2024)");
        assert_eq!(site_of(" (2)"), " (2)");
        assert_eq!(site_of("Foo (0)"), "Foo (0)");
        assert_eq!(site_of("Foo (00)"), "Foo (00)");
        assert_eq!(site_of("Foo (2) "), "Foo");
        assert_eq!(site_of("Foo  (2)"), "Foo");
    }

    #[test]
    fn blocks_local_and_malformed_icon_urls() {
        for bad in [
            r"C:\Windows\System32\drivers\etc\hosts",
            "/etc/passwd",
            r"\\attacker\share\icon.png",
            "file:///etc/passwd",
            "httpfoo://evil.example/icon.png",
            "https://user@evil.example/icon.png",
            "https://evil.example/icon.png\nX-Injected: 1",
            "",
        ] {
            assert!(!is_http_url(bad), "expected reject for {bad}");
            assert!(fetch_icon(bad).is_err(), "fetch_icon must reject {bad}");
        }
        assert!(is_http_url("http://cdn.example/icon.png"));
        assert!(is_http_url("https://cdn.example/icon.png"));
        assert!(is_https_url("https://cdn.example/icon.png"));
        assert!(!is_https_url("http://cdn.example/icon.png"));
    }

    #[test]
    fn rejects_traversal_reserved_and_insecure_repo_entries() {
        let index = serde_json::json!({
            "signingKey": OLD_KEY,
            "extensionList": { "extensions": [
                { "name": "BadPkg", "packageName": "../evil", "versionName": "1.0", "resources": { "jarUrl": "https://x/a.jar" }, "sources": [{ "language": "en", "name": "A" }] },
                { "name": "BadVer", "packageName": "a.ok", "versionName": "../1.0", "resources": { "jarUrl": "https://x/a.jar" }, "sources": [{ "language": "en", "name": "A" }] },
                { "name": "EmptyVer", "packageName": "a.ok2", "versionName": "", "resources": { "jarUrl": "https://x/a.jar" }, "sources": [{ "language": "en", "name": "A" }] },
                { "name": "Reserved", "packageName": "CON", "versionName": "1.0", "resources": { "jarUrl": "https://x/a.jar" }, "sources": [{ "language": "en", "name": "A" }] },
                { "name": "HttpJar", "packageName": "a.http", "versionName": "1.0", "resources": { "jarUrl": "http://x/a.jar" }, "sources": [{ "language": "en", "name": "A" }] },
                { "name": "Good", "packageName": "a.good", "versionName": "1.2-beta", "resources": { "jarUrl": "https://x/g.jar", "iconUrl": "/etc/passwd" }, "sources": [{ "language": "en", "name": "G" }] }
            ]}
        });
        let list = parse_index(&index.to_string(), OLD_KEY, "https://r.example/index.json").unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].pkg, "a.good");
        assert_eq!(list[0].version, "1.2_beta");
        assert_eq!(list[0].icon_url, "", "local icon path in repo index must be stripped");

        let bad_key = "zz".repeat(32);
        assert!(check_key(Some(&bad_key), &bad_key).is_err());
        assert!(local_from(PathBuf::from("x.jar"), &serde_json::json!({ "pkg": "a.b", "version": "../1", "key": OLD_KEY })).is_err());
        assert!(local_from(PathBuf::from("x.jar"), &serde_json::json!({ "pkg": "a.b", "version": "1.0", "key": bad_key })).is_err());
        assert!(jar_path(Path::new("."), "a.b", "1.0/../../x").is_err());
        assert!(jar_path(Path::new("."), "a.b", "1.0-beta").is_err());
        assert!(get("http://insecure.example/index.json").is_err());
    }

    #[test]
    fn store_locking_blocks_cross_repo_and_local_overwrites() {
        let data = std::env::temp_dir().join(format!("nano-store-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(dir(&data)).unwrap();
        let jar_a = jar_path(&data, "pkg.lock", "1.0").unwrap();
        std::fs::write(&jar_a, b"jar").unwrap();
        finish("pkg.lock", &jar_a, OLD_KEY, "https://repo-a.example/index.json", &data).unwrap();
        assert_eq!(repo_for(&jar_a).as_deref(), Some("https://repo-a.example/index.json"));

        let same_repo = Ext { pkg: "pkg.lock".into(), version: "1.1".into(), key: OLD_KEY.into(), repo_url: "https://repo-a.example/index.json".into(), ..ext(1) };
        let other_repo = Ext { pkg: "pkg.lock".into(), version: "1.1".into(), key: OLD_KEY.into(), repo_url: "https://repo-b.example/index.json".into(), ..ext(1) };
        let diff_key = Ext { pkg: "pkg.lock".into(), version: "1.1".into(), key: "cd".repeat(32), repo_url: "https://repo-a.example/index.json".into(), ..ext(1) };

        assert!(same_repo.is_update_over_from("1.0", Some("https://repo-a.example/index.json")));
        assert!(!other_repo.is_update_over_from("1.0", Some("https://repo-a.example/index.json")));
        assert!(!same_repo.is_update_over_from("1.0", Some("local")));
        assert!(check_origin_lock("pkg.lock", "https://repo-a.example/index.json", OLD_KEY, &data).is_ok());
        assert!(check_origin_lock("pkg.lock", "https://repo-b.example/index.json", OLD_KEY, &data).is_err());
        assert!(check_origin_lock("pkg.lock", "", OLD_KEY, &data).is_err());
        assert!(check_origin_lock("pkg.lock", "local", OLD_KEY, &data).is_err());
        assert!(check_origin_lock("pkg.lock", "https://repo-a.example/index.json", &diff_key.key, &data).is_err());

        uninstall("pkg.lock", &data);
        assert!(!jar_a.with_extension("repo").exists());

        // Local install locks against repo updates.
        let picked = data.join("local.jar");
        std::fs::write(&picked, make_test_jar_bytes()).unwrap();
        let local = Local { path: picked, pkg: "pkg.lock".into(), name: "Lock".into(), version: "1.0".into(), key: OLD_KEY.into() };
        let installed_local = install_local(&local, "", &data).unwrap();
        assert_eq!(repo_for(&installed_local).as_deref(), Some("local"));
        assert!(check_origin_lock("pkg.lock", "https://repo-a.example/index.json", OLD_KEY, &data).is_err());
        assert!(check_origin_lock("pkg.lock", "local", OLD_KEY, &data).is_ok());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    #[ignore = "needs the network"]
    fn adds_keiyoushi_from_its_mihon_address() {
        let repo = add_repo("https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.min.json").unwrap();
        assert_eq!(repo.key, OLD_KEY);
        let dir = std::env::temp_dir().join("nano-repo-test");
        let (list, errors) = fetch_index(&[repo], &dir);
        assert!(errors.is_empty() && list.len() > 100);
    }
}
