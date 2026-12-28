//! Protobuf wire format, gzip framing, raw server payload preservation, and series merge codecs.

use super::{Meta, Sent, Snapshot, category_orders};
use crate::store::{Category, Progress, Series, Track, category_id_from_order, category_order_from_id};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Val {
    Varint(u64),
    Fixed64(u64),
    Bytes(Vec<u8>),
    Fixed32(u32),
}

#[derive(Clone, Default, Debug, PartialEq)]
pub(super) struct Msg(pub(super) Vec<(u32, Val)>);

pub(super) fn varint(b: &[u8], i: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *b.get(*i)?;
        *i += 1;
        // 10th byte (shift 63) may only carry bit 0 (0x00 or 0x01); higher bits overflow u64.
        if shift == 63 && byte > 1 {
            return None;
        }
        v |= ((byte & 0x7f) as u64) << shift;
        if byte < 0x80 {
            return Some(v);
        }
    }
    None
}

pub(super) fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

impl Msg {
    pub(super) fn parse(b: &[u8]) -> Option<Msg> {
        let (mut i, mut fields) = (0, vec![]);
        while i < b.len() {
            let tag = varint(b, &mut i)?;
            let val = match tag & 7 {
                0 => Val::Varint(varint(b, &mut i)?),
                1 => {
                    let v = u64::from_le_bytes(b.get(i..i + 8)?.try_into().ok()?);
                    i += 8;
                    Val::Fixed64(v)
                }
                2 => {
                    let n = usize::try_from(varint(b, &mut i)?).ok()?;
                    let v = b.get(i..i.checked_add(n)?)?.to_vec();
                    i += n;
                    Val::Bytes(v)
                }
                5 => {
                    let v = u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?);
                    i += 4;
                    Val::Fixed32(v)
                }
                _ => return None,
            };
            fields.push(((tag >> 3) as u32, val));
        }
        Some(Msg(fields))
    }

    pub(super) fn encoded_len(&self) -> usize {
        let varint_len = |x: u64| 1usize + (63 - x.max(1).leading_zeros() as usize) / 7;
        let mut total = 0usize;
        for (n, v) in &self.0 {
            let wire = match v {
                Val::Varint(_) => 0,
                Val::Fixed64(_) => 1,
                Val::Bytes(_) => 2,
                Val::Fixed32(_) => 5,
            };
            total += varint_len(((*n as u64) << 3) | wire);
            total += match v {
                Val::Varint(x) => varint_len(*x),
                Val::Fixed64(_) => 8,
                Val::Bytes(x) => varint_len(x.len() as u64) + x.len(),
                Val::Fixed32(_) => 4,
            };
        }
        total
    }

    pub(super) fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.encoded_len());
        for (n, v) in &self.0 {
            let wire = match v {
                Val::Varint(_) => 0,
                Val::Fixed64(_) => 1,
                Val::Bytes(_) => 2,
                Val::Fixed32(_) => 5,
            };
            put_varint(&mut out, ((*n as u64) << 3) | wire);
            match v {
                Val::Varint(x) => put_varint(&mut out, *x),
                Val::Fixed64(x) => out.extend(x.to_le_bytes()),
                Val::Bytes(x) => {
                    put_varint(&mut out, x.len() as u64);
                    out.extend(x);
                }
                Val::Fixed32(x) => out.extend(x.to_le_bytes()),
            }
        }
        out
    }

    pub(super) fn get(&self, n: u32) -> Option<&Val> {
        self.0.iter().rev().find(|(k, _)| *k == n).map(|(_, v)| v)
    }

    pub(super) fn int(&self, n: u32) -> i64 {
        match self.get(n) {
            Some(Val::Varint(v)) => *v as i64,
            _ => 0,
        }
    }

    pub(super) fn bool(&self, n: u32) -> Option<bool> {
        match self.get(n) {
            Some(Val::Varint(v)) => Some(*v != 0),
            _ => None,
        }
    }

    pub(super) fn str(&self, n: u32) -> String {
        match self.get(n) {
            Some(Val::Bytes(b)) => String::from_utf8_lossy(b).into_owned(),
            _ => String::new(),
        }
    }

    pub(super) fn f32(&self, n: u32) -> f32 {
        match self.get(n) {
            Some(Val::Fixed32(v)) => f32::from_bits(*v),
            _ => 0.,
        }
    }

    pub(super) fn all(&self, n: u32) -> impl Iterator<Item = &[u8]> {
        self.0.iter().filter(move |(k, _)| *k == n).filter_map(|(_, v)| if let Val::Bytes(b) = v { Some(b.as_slice()) } else { None })
    }

    /// A repeated number field, whether written one per entry (Kotlin) or packed (proto3, as the Go server does).
    pub(super) fn ints(&self, n: u32) -> Vec<i64> {
        let mut out = vec![];
        for (k, v) in &self.0 {
            match v {
                Val::Varint(x) if *k == n => out.push(*x as i64),
                Val::Bytes(b) if *k == n => {
                    let mut i = 0;
                    while i < b.len() {
                        let Some(x) = varint(b, &mut i) else { break };
                        out.push(x as i64);
                    }
                }
                _ => {}
            }
        }
        out
    }

    pub(super) fn without(&self, ns: &[u32]) -> Msg {
        Msg(self.0.iter().filter(|(k, _)| !ns.contains(k)).cloned().collect())
    }

    pub(super) fn set(&mut self, n: u32, v: Val) {
        self.0.retain(|(k, _)| *k != n);
        self.0.push((n, v));
    }

    pub(super) fn set_int(&mut self, n: u32, v: i64) {
        self.set(n, Val::Varint(v as u64));
    }

    pub(super) fn set_str(&mut self, n: u32, s: &str) {
        self.set(n, Val::Bytes(s.as_bytes().to_vec()));
    }

    pub(super) fn push(&mut self, n: u32, m: &Msg) {
        self.0.push((n, Val::Bytes(m.encode())));
    }
}

// Field numbers from SyncYomi's backup.proto.
pub(super) const B_MANGA: u32 = 1;
pub(super) const B_CATEGORIES: u32 = 2;
pub(super) const CAT_NAME: u32 = 1;
pub(super) const CAT_ORDER: u32 = 2;
pub(super) const CAT_FLAGS: u32 = 100;
pub(super) const CAT_VERSION: u32 = 601;
pub(super) const CAT_UID: u32 = 602;
pub(super) const CAT_MODIFIED: u32 = 603;
pub(super) const M_CATEGORIES: u32 = 17;
pub(super) const B_SOURCES: u32 = 101;
pub(super) const B_PREFERENCES: u32 = 104;
pub(super) const B_SOURCE_PREFERENCES: u32 = 105;
pub(super) const B_EXTENSION_REPOS: u32 = 106;
pub(super) const M_SOURCE: u32 = 1;
pub(super) const M_URL: u32 = 2;
pub(super) const M_TITLE: u32 = 3;
pub(super) const M_ARTIST: u32 = 4;
pub(super) const M_AUTHOR: u32 = 5;
pub(super) const M_DESC: u32 = 6;
pub(super) const M_GENRE: u32 = 7;
pub(super) const M_STATUS: u32 = 8;
pub(super) const M_THUMB: u32 = 9;
pub(super) const M_ADDED: u32 = 13;
pub(super) const M_VIEWER_LEGACY: u32 = 14;
pub(super) const M_CHAPTERS: u32 = 16;
pub(super) const M_FAVORITE: u32 = 100;
pub(super) const M_CHAPTER_FLAGS: u32 = 101;
pub(super) const M_VIEWER_FLAGS: u32 = 103;
pub(super) const M_HISTORY: u32 = 104;
pub(super) const M_UPDATE_STRATEGY: u32 = 105;
pub(super) const M_MODIFIED: u32 = 106;
pub(super) const M_EXCLUDED_SCANLATORS: u32 = 108;
pub(super) const M_VERSION: u32 = 109;
pub(super) const M_NOTES: u32 = 110;
pub(super) const M_MEMO: u32 = 112;
pub(super) const M_NEXT_UPDATE: u32 = 113;
pub(super) const M_CUSTOM_COVER: u32 = 603;
pub(super) const C_URL: u32 = 1;
pub(super) const C_NAME: u32 = 2;
pub(super) const C_SCANLATOR: u32 = 3;
pub(super) const C_READ: u32 = 4;
pub(super) const C_BOOKMARK: u32 = 5;
pub(super) const C_PAGE: u32 = 6;
pub(super) const C_UPLOAD: u32 = 8;
pub(super) const C_NUMBER: u32 = 9;
pub(super) const C_ORDER: u32 = 10;
pub(super) const C_MODIFIED: u32 = 11;
pub(super) const C_VERSION: u32 = 12;
pub(super) const C_MEMO: u32 = 13;
pub(super) const M_TRACKING: u32 = 18;
pub(super) const T_SYNC_ID: u32 = 1;
pub(super) const T_LIBRARY_ID: u32 = 2;
pub(super) const T_MEDIA_ID_INT: u32 = 3;
pub(super) const T_URL: u32 = 4;
pub(super) const T_TITLE: u32 = 5;
pub(super) const T_LAST_READ: u32 = 6;
pub(super) const T_TOTAL: u32 = 7;
pub(super) const T_SCORE: u32 = 8;
pub(super) const T_STATUS: u32 = 9;
pub(super) const T_STARTED: u32 = 10;
pub(super) const T_FINISHED: u32 = 11;
pub(super) const T_PRIVATE: u32 = 12;
pub(super) const T_MEDIA_ID: u32 = 100;
pub(super) const H_URL: u32 = 1;
pub(super) const H_READ_AT: u32 = 2;

/// Maps KuroYomi source IDs to Mihon protobuf `source` IDs without colliding arbitrary non-numeric IDs into `0`.
/// Mihon reserves `0` exclusively for `LocalSource` (`local::SOURCE_ID`).
pub(super) fn encode_source_id(source: &str) -> Option<i64> {
    if source == crate::local::SOURCE_ID {
        return Some(0);
    }
    source.parse::<u64>().ok().filter(|&id| id != 0).map(|id| id as i64)
}

/// Decodes a Mihon protobuf `source` ID back into KuroYomi's source ID string.
pub(super) fn decode_source_id(id: i64) -> String {
    if id == 0 {
        crate::local::SOURCE_ID.to_string()
    } else {
        (id as u64).to_string()
    }
}

/// The server's copy of a series, kept in `sync/` because it's too big for library.json.
#[derive(Clone, Default)]
pub(super) struct Raw {
    pub(super) manga: Msg,
    pub(super) chapters: HashMap<String, Msg>,
}

fn raw_matches(m: &Msg, source: &str, url: &str) -> bool {
    m.get(M_URL).is_some()
        && m.str(M_URL) == url
        && encode_source_id(source).is_some_and(|id| id == m.int(M_SOURCE))
}

impl Raw {
    /// A delta may only carry some of the chapters.
    pub(super) fn update(&mut self, m: &Msg) {
        self.manga = m.without(&[M_CHAPTERS, M_HISTORY]);
        for c in m.all(M_CHAPTERS).filter_map(Msg::parse) {
            self.chapters.insert(c.str(C_URL), c);
        }
    }

    pub(super) fn path(dir: &Path, source: &str, url: &str) -> PathBuf {
        let h = crate::fnv(&format!("{source}|{url}"));
        dir.join(format!("{h:016x}.pb"))
    }

    pub(super) fn collision_path(dir: &Path, source: &str, url: &str) -> PathBuf {
        let h1 = crate::fnv(&format!("{source}|{url}"));
        let h2 = crate::fnv(&format!("{}:{source}\u{1}{url}", source.len()));
        dir.join(format!("{h1:016x}-{h2:016x}.pb"))
    }

    pub(super) fn load(dir: &Path, source: &str, url: &str) -> Option<Raw> {
        for path in [Raw::path(dir, source, url), Raw::collision_path(dir, source, url)] {
            let Ok(bytes) = std::fs::read(&path) else { continue };
            let Some(msg) = Msg::parse(&bytes) else { continue };
            if raw_matches(&msg, source, url) {
                let mut raw = Raw::default();
                raw.update(&msg);
                return Some(raw);
            }
            tracing::warn!(target: "sync", "Raw hash collision detected reading {}", path.display());
        }
        None
    }

    pub(super) fn save(&self, dir: &Path, source: &str, url: &str) {
        let mut m = self.manga.clone();
        for c in self.chapters.values() {
            m.push(M_CHAPTERS, c);
        }
        let primary = Raw::path(dir, source, url);
        let path = if primary.is_file()
            && std::fs::read(&primary)
                .ok()
                .and_then(|b| Msg::parse(&b))
                .is_some_and(|existing| !raw_matches(&existing, source, url))
        {
            tracing::warn!(target: "sync", "Raw hash collision detected writing {}; using disambiguated file", primary.display());
            Raw::collision_path(dir, source, url)
        } else {
            primary
        };
        if let Err(e) = crate::fs_util::atomic_write(&path, m.encode()) {
            tracing::warn!(target: "sync", "save {}: {e}", path.display());
        }
    }
}

pub(super) fn load_raw_map(dir: &Path, keys: &[(String, String)]) -> HashMap<(String, String), Raw> {
    let mut out = HashMap::with_capacity(keys.len());
    for (source, url) in keys {
        if let Some(raw) = Raw::load(dir, source, url) {
            out.insert((source.clone(), url.clone()), raw);
        }
    }
    out
}

pub(super) fn save_raw_batch(dir: &Path, items: &[(String, String, Raw)]) {
    for (source, url, raw) in items {
        raw.save(dir, source, url);
    }
}

pub(super) fn new_manga(s: &Series) -> Msg {
    let mut m = Msg::default();
    let text = |k: &str| s.manga[k].as_str().unwrap_or("").to_string();
    m.set_int(M_SOURCE, encode_source_id(&s.source).unwrap_or(0));
    m.set_str(M_URL, s.url());
    m.set_str(M_TITLE, s.title());
    for (n, k) in [(M_ARTIST, "artist"), (M_AUTHOR, "author"), (M_DESC, "description"), (M_THUMB, "thumbnailUrl")] {
        if !text(k).is_empty() {
            m.set_str(n, &text(k));
        }
    }
    for g in text("genre").split(',').map(str::trim).filter(|g| !g.is_empty()) {
        m.0.push((M_GENRE, Val::Bytes(g.as_bytes().to_vec())));
    }
    if let Some(memo) = s.manga.get("memo").filter(|v| v.is_object() && v.as_object().is_some_and(|o| !o.is_empty())) {
        m.set(M_MEMO, Val::Bytes(memo.to_string().into_bytes()));
    }
    m.set_int(M_STATUS, s.manga["status"].as_i64().unwrap_or(0));
    m
}

pub(super) fn new_chapter(c: &Value, order: usize) -> Msg {
    let mut m = Msg::default();
    m.set_str(C_URL, c["url"].as_str().unwrap_or(""));
    m.set_str(C_NAME, c["name"].as_str().unwrap_or(""));
    if let Some(g) = c["scanlator"].as_str().filter(|g| !g.is_empty()) {
        m.set_str(C_SCANLATOR, g);
    }
    m.set_int(C_UPLOAD, c["dateUpload"].as_i64().unwrap_or(0));
    m.set(C_NUMBER, Val::Fixed32((c["chapterNumber"].as_f64().unwrap_or(-1.) as f32).to_bits()));
    m.set_int(C_ORDER, order as i64);
    if let Some(memo) = c.get("memo").filter(|v| v.is_object() && v.as_object().is_some_and(|o| !o.is_empty())) {
        m.set(C_MEMO, Val::Bytes(memo.to_string().into_bytes()));
    }
    m
}

pub(super) fn encode_pref_value(type_name: &str, inner: Msg) -> Msg {
    let mut wrapper = Msg::default();
    wrapper.set_str(1, type_name);
    wrapper.push(2, &inner);
    wrapper
}

pub(super) fn pref_str(key: &str, val: &str) -> Msg {
    let mut inner = Msg::default();
    inner.set_str(1, val);
    let mut p = Msg::default();
    p.set_str(1, key);
    p.push(2, &encode_pref_value("eu.kanade.tachiyomi.data.backup.models.StringPreferenceValue", inner));
    p
}

pub(super) fn pref_bool(key: &str, val: bool) -> Msg {
    let mut inner = Msg::default();
    inner.set_int(1, val as i64);
    let mut p = Msg::default();
    p.set_str(1, key);
    p.push(2, &encode_pref_value("eu.kanade.tachiyomi.data.backup.models.BooleanPreferenceValue", inner));
    p
}

pub(super) fn pref_int(key: &str, val: i64) -> Msg {
    let mut inner = Msg::default();
    inner.set_int(1, val);
    let mut p = Msg::default();
    p.set_str(1, key);
    p.push(2, &encode_pref_value("eu.kanade.tachiyomi.data.backup.models.IntPreferenceValue", inner));
    p
}

pub(super) fn pref_str_set(key: &str, vals: &[String]) -> Msg {
    let mut inner = Msg::default();
    for v in vals {
        inner.0.push((1, Val::Bytes(v.as_bytes().to_vec())));
    }
    let mut p = Msg::default();
    p.set_str(1, key);
    p.push(2, &encode_pref_value("eu.kanade.tachiyomi.data.backup.models.StringSetPreferenceValue", inner));
    p
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum PrefVal {
    Str(String),
    Bool(bool),
    Int(i64),
    StrSet(Vec<String>),
}

pub(super) fn decode_backup_pref(m: &Msg) -> Option<(String, PrefVal)> {
    let key = m.str(1);
    if key.is_empty() {
        return None;
    }
    let wrapper = match m.get(2) {
        Some(Val::Bytes(b)) => Msg::parse(b)?,
        _ => return None,
    };
    let kind = wrapper.str(1);
    let inner = match wrapper.get(2) {
        Some(Val::Bytes(b)) => Msg::parse(b)?,
        _ => return None,
    };
    let val = if kind.ends_with("StringPreferenceValue") {
        PrefVal::Str(inner.str(1))
    } else if kind.ends_with("BooleanPreferenceValue") {
        PrefVal::Bool(inner.bool(1).unwrap_or(false))
    } else if kind.ends_with("IntPreferenceValue") || kind.ends_with("LongPreferenceValue") {
        PrefVal::Int(inner.int(1))
    } else if kind.ends_with("StringSetPreferenceValue") {
        PrefVal::StrSet(inner.all(1).map(|b| String::from_utf8_lossy(b).into_owned()).collect())
    } else {
        return None;
    };
    Some((key, val))
}

pub(super) fn extension_repo_msg(repo: &crate::extensions::Repo) -> Msg {
    let mut m = Msg::default();
    m.set_str(1, &repo.url);
    m.set_str(2, &repo.name);
    m.set_str(4, &repo.url);
    if !repo.key.is_empty() {
        m.set_str(5, &repo.key);
    }
    m
}

pub(super) fn decode_extension_repo(m: &Msg) -> Option<crate::extensions::Repo> {
    let url = m.str(1);
    if url.trim().is_empty() {
        return None;
    }
    let name = m.str(2);
    let key = m.str(5);
    Some(crate::extensions::Repo {
        url,
        name: if name.is_empty() { "Extension repo".into() } else { name },
        key,
    })
}

pub(super) fn reader_mode_to_viewer_flags(mode: &str, existing: i64) -> Option<i64> {
    let bits = match mode {
        "ltr" => 1,
        "rtl" => 2,
        "vertical" => 4,
        _ => return None,
    };
    Some((existing & !0x07) | bits)
}

pub(super) type ChaptersLoader = Box<dyn Fn(&str) -> Arc<Vec<Value>> + Send>;

pub(super) fn viewer_flags_to_reader_mode(flags: i64) -> &'static str {
    match flags & 0x07 {
        1 => "ltr",
        2 => "rtl",
        3..=5 => "vertical",
        _ => "",
    }
}

pub(super) fn parse_chapter_memo(c: &Msg) -> Option<Value> {
    let Val::Bytes(bytes) = c.get(C_MEMO)? else { return None };
    if bytes.is_empty() {
        return None;
    }
    serde_json::from_slice::<Value>(bytes)
        .ok()
        .filter(|v| v.is_object() && v.as_object().is_some_and(|o| !o.is_empty()))
}

/// The series to send, and the server's copy as it will be after.
#[cfg(test)]
pub(super) fn outgoing(s: &Series, raw: Option<Raw>, now: i64, categories: &[Category]) -> (Msg, Raw) {
    outgoing_since_mode(s, s.sync.as_ref().map(|m| &m.sent), raw, now, categories, false)
}

/// `old` is what the server file last had.
#[cfg(test)]
pub(super) fn outgoing_since(
    s: &Series,
    old: Option<&Snapshot>,
    raw: Option<Raw>,
    now: i64,
    categories: &[Category]
) -> (Msg, Raw) {
    outgoing_since_mode(s, old, raw, now, categories, false)
}

/// `v1` leaves categories and trackers untouched because the legacy whole-file format does not own them.
pub(super) fn outgoing_since_mode(
    s: &Series,
    old: Option<&Snapshot>,
    raw: Option<Raw>,
    now: i64,
    categories: &[Category],
    v1: bool,
) -> (Msg, Raw) {
    let secs = now / 1000;
    let mut raw = raw.unwrap_or_else(|| Raw { manga: new_manga(s), chapters: HashMap::new() });
    if old.is_none_or(|o| o.in_library != s.in_library) {
        let m = &mut raw.manga;
        m.set_int(M_FAVORITE, s.in_library as i64);
        if s.in_library && s.added_at > 0 {
            m.set_int(M_ADDED, s.added_at);
        }
        m.set_int(M_VERSION, m.int(M_VERSION) + 1);
        m.set_int(M_MODIFIED, secs);
    }
    if !v1 {
        let current_order_categories = category_orders(&s.categories, categories);
        if old.is_none_or(|o| {
            o.categories != s.categories
                || o.category_orders != current_order_categories
        }) {
            let m = &mut raw.manga;
            *m = m.without(&[M_CATEGORIES]);
            for &id in &s.categories {
                if let Some(order) = category_order_from_id(categories, id) {
                    m.0.push((M_CATEGORIES, Val::Varint(order as u64)));
                }
            }
            m.set_int(M_VERSION, m.int(M_VERSION) + 1);
            m.set_int(M_MODIFIED, secs);
        }
        if old.map_or(!s.tracks.is_empty(), |o| o.tracks != s.tracks) {
            let m = &mut raw.manga;
            put_tracks(m, &s.tracks);
            m.set_int(M_VERSION, m.int(M_VERSION) + 1);
            m.set_int(M_MODIFIED, secs);
        }
    }
    let mut out = raw.manga.clone();
    // Same fields as Mihon's backup: read (4), bookmark (5) and last page read (6), each with a version bump.
    // Iterate ALL chapters (not s.visible()) so hidden-scanlator marks/bookmarks/progress still sync.
    let is_scoped = |k: &str| k.starts_with(crate::store::MERGED_KEY_PREFIX);
    let chapters = s.chapters.as_ref();
    let read = s.read_flags(chapters);
    let p = s.progress.as_ref().filter(|p| !is_scoped(&p.chapter_url));
    let reading = p.and_then(|p| {
        chapters.iter().position(|c| {
            crate::store::effective_chapter_source(&s.source, c) == s.source
                && c["url"] == p.chapter_url.as_str()
        })
    });
    let cur_progress = p.map(|p| (p.chapter_url.as_str(), p.page, p.at));
    let progress_moved = old.is_none_or(|o| o.progress.as_ref().map(|p| (p.0.as_str(), p.1, p.2)) != cur_progress);
    for (i, c) in chapters.iter().enumerate() {
        // External SyncYomi payloads must only contain primary-source chapters with bare URLs.
        if crate::store::effective_chapter_source(&s.source, c) != s.source {
            continue;
        }
        let url = c["url"].as_str().unwrap_or("");
        if url.is_empty() || is_scoped(url) {
            continue;
        }
        let current = progress_moved && Some(i) == reading;
        let have = raw.chapters.get(url);
        let (was_read, page, was_marked) = have.map_or((false, 0, false), |m| {
            (
                m.bool(C_READ).unwrap_or(false),
                m.int(C_PAGE),
                m.bool(C_BOOKMARK).unwrap_or(false),
            )
        });
        // Only an explicit unread here clears a read from the phone.
        let unread_here = s.marks.get(url) == Some(&false) || (!read[i] && old.is_some_and(|o| o.marks.get(url) == Some(&true)));
        let send_read = (read[i] && !was_read) || (unread_here && was_read);
        let bookmarked = s.bookmarks.contains(url);
        let page_now = p.map_or(0, |p| p.page as i64);
        // Always send the current chapter once, so history has a chapter to point at.
        let send_page = current && (page != page_now || have.is_none());
        if !send_read && bookmarked == was_marked && !send_page {
            continue;
        }
        let mut ch = have.cloned().unwrap_or_else(|| new_chapter(c, i));
        if send_read {
            ch.set_int(C_READ, read[i] as i64);
        }
        if bookmarked != was_marked {
            ch.set_int(C_BOOKMARK, bookmarked as i64);
        }
        if send_page {
            ch.set_int(C_PAGE, page_now);
        }
        ch.set_int(C_VERSION, ch.int(C_VERSION) + 1);
        ch.set_int(C_MODIFIED, secs);
        out.push(M_CHAPTERS, &ch);
        raw.chapters.insert(url.to_string(), ch);
    }
    if let Some(p) = p.filter(|_| progress_moved) {
        let mut h = Msg::default();
        h.set_str(H_URL, &p.chapter_url);
        h.set_int(H_READ_AT, p.at);
        out.push(M_HISTORY, &h);
    }
    (out, raw)
}

/// Replaces the tracks Nano handles. Trackers it doesn't (Shikimori and the rest) go back as they came.
pub(super) fn put_tracks(m: &mut Msg, tracks: &[Track]) {
    let entries: Vec<Msg> = m.all(M_TRACKING).filter_map(Msg::parse).collect();
    let mut kept: Vec<Msg> = entries.iter().filter(|e| !crate::track::TRACKERS.contains(&e.int(T_SYNC_ID))).cloned().collect();
    for t in tracks {
        let old = entries.iter().find(|e| e.int(T_SYNC_ID) == t.tracker).cloned().unwrap_or_default();
        kept.push(track_msg(old, t));
    }
    *m = m.without(&[M_TRACKING]);
    for e in &kept {
        m.push(M_TRACKING, e);
    }
}

/// A track over the server's entry for it, so fields Nano doesn't know survive.
pub(super) fn track_msg(old: Msg, t: &Track) -> Msg {
    let mut e = old.without(&[T_MEDIA_ID_INT]);
    e.set_int(T_SYNC_ID, t.tracker);
    e.set_int(T_LIBRARY_ID, t.library_id);
    e.set_str(T_URL, &t.url);
    e.set_str(T_TITLE, &t.title);
    e.set(T_LAST_READ, Val::Fixed32(t.last_read.to_bits()));
    e.set_int(T_TOTAL, t.total);
    e.set(T_SCORE, Val::Fixed32(t.score.to_bits()));
    e.set_int(T_STATUS, t.status);
    e.set_int(T_STARTED, t.started);
    e.set_int(T_FINISHED, t.finished);
    e.set_int(T_PRIVATE, t.private as i64);
    e.set_int(T_MEDIA_ID, t.media_id);
    e
}

pub(super) fn track_of(e: &Msg) -> Track {
    // Old backups put the id in field 3.
    let media_id = if e.int(T_MEDIA_ID_INT) != 0 { e.int(T_MEDIA_ID_INT) } else { e.int(T_MEDIA_ID) };
    Track {
        tracker: e.int(T_SYNC_ID),
        library_id: e.int(T_LIBRARY_ID),
        media_id,
        url: e.str(T_URL),
        title: e.str(T_TITLE),
        last_read: e.f32(T_LAST_READ),
        total: e.int(T_TOTAL),
        score: e.f32(T_SCORE),
        status: e.int(T_STATUS),
        started: e.int(T_STARTED),
        finished: e.int(T_FINISHED),
        private: e.bool(T_PRIVATE).unwrap_or(false),
    }
}

/// Takes a server series into Nano. The newer reading position wins.
/// Sync leaves series that are only in history on the server; a restore brings them in with `history`.
#[cfg(test)]
pub(super) fn incoming(
    series: &mut Vec<Series>,
    m: &Msg,
    raw: Option<Raw>,
    source_names: &HashMap<String, String>,
    history: bool,
    categories: &[Category],
) -> Option<(usize, Raw)> {
    incoming_from(series, m, raw, source_names, history, false, categories)
}

pub(super) fn series_index(series: &[Series]) -> HashMap<(String, String), usize> {
    let mut index = HashMap::with_capacity(series.len());
    for (i, s) in series.iter().enumerate() {
        index.entry((s.source.clone(), s.url().to_string())).or_insert(i);
    }
    index
}

/// `v1` skips categories and trackers, which only the new protocol carries.
#[cfg(test)]
pub(super) fn incoming_from(
    series: &mut Vec<Series>,
    m: &Msg,
    raw: Option<Raw>,
    source_names: &HashMap<String, String>,
    history: bool,
    v1: bool,
    categories: &[Category],
) -> Option<(usize, Raw)> {
    let mut index = series_index(series);
    incoming_from_indexed(series, &mut index, m, raw, source_names, history, v1, categories)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn incoming_from_indexed(
    series: &mut Vec<Series>,
    index: &mut HashMap<(String, String), usize>,
    m: &Msg,
    raw: Option<Raw>,
    source_names: &HashMap<String, String>,
    history: bool,
    v1: bool,
    categories: &[Category],
) -> Option<(usize, Raw)> {
    let source = decode_source_id(m.int(M_SOURCE));
    let url = m.str(M_URL);
    let key = (source.clone(), url.clone());
    let existing = index.get(&key).copied();
    // Mihon backups and SyncYomi v1 omit `favorite` when true (Kotlin default = true).
    // SyncYomi v2 (proto3) omits `favorite` when false or omitted in partial updates, so
    // absent preserves local state if known and defaults to false for unknown series.
    let favorite = m.bool(M_FAVORITE).unwrap_or_else(|| {
        if v1 || history {
            true
        } else {
            existing.is_some_and(|ix| series[ix].in_library)
        }
    });
    let has_valid_track = || {
        m.all(M_TRACKING)
            .filter_map(Msg::parse)
            .map(|e| track_of(&e))
            .any(|t| crate::track::TRACKERS.contains(&t.tracker) && t.media_id != 0)
    };
    let ix = match existing {
        Some(ix) => ix,
        None if favorite
            || (history
                && (m.all(M_HISTORY).next().is_some()
                    || has_valid_track()
                    || m.all(M_CHAPTERS)
                        .filter_map(Msg::parse)
                        .any(|c| c.bool(C_READ).is_some() || c.bool(C_BOOKMARK) == Some(true) || c.int(C_PAGE) > 0))) => {
            let genre: Vec<String> = m
                .all(M_GENRE)
                .map(|g| String::from_utf8_lossy(g).into_owned())
                .collect();
            let manga = json!({
                "url": url, "title": m.str(M_TITLE), "artist": m.str(M_ARTIST), "author": m.str(M_AUTHOR),
                "description": m.str(M_DESC), "genre": genre.join(", "), "status": m.int(M_STATUS),
                "thumbnailUrl": m.str(M_THUMB), "initialized": true,
            });
            let name = source_names
                .get(&source)
                .cloned()
                .unwrap_or_else(|| format!("Source {source}"));
            let new_ix = series.len();
            series.push(Series::new(source.clone(), name, manga));
            index.entry(key).or_insert(new_ix);
            new_ix
        }
        None => return None,
    };
    let mut raw = raw.unwrap_or_default();
    let s = &mut series[ix];
    let synced = if v1 { s.sync1.is_some() } else { s.sync.is_some() };
    let had = |field| -> HashSet<String> { raw.chapters.iter().filter(|(_, c)| synced && c.bool(field) == Some(true)).map(|(url, _)| url.clone()).collect() };
    let (had_read, had_bookmark) = (had(C_READ), had(C_BOOKMARK));
    raw.update(m);
    if s.chapters_loaded && s.chapters.is_empty() {
        let mut list: Vec<&Msg> = raw.chapters.values().collect();
        list.sort_by_key(|c| c.int(C_ORDER));
        s.chapters = Arc::new(
            list.iter()
                .map(|c| {
                    let mut obj = json!({
                        "url": c.str(C_URL),
                        "name": c.str(C_NAME),
                        "scanlator": c.str(C_SCANLATOR),
                        "chapterNumber": c.f32(C_NUMBER),
                        "dateUpload": c.int(C_UPLOAD),
                    });
                    if let Some(memo) = parse_chapter_memo(c) {
                        obj["memo"] = memo;
                    }
                    obj
                })
                .collect(),
        );
    } else if history && s.chapters_loaded {
        // Fill chapter memos from backup without discarding local chapters.
        let memos: HashMap<String, Value> = raw
            .chapters
            .iter()
            .filter_map(|(u, c)| Some((u.clone(), parse_chapter_memo(c)?)))
            .collect();
        if !memos.is_empty() {
            let chapters = Arc::make_mut(&mut s.chapters);
            for ch in chapters.iter_mut() {
                if let Some(u) = ch["url"].as_str()
                    && ch.get("memo").is_none()
                    && let Some(memo) = memos.get(u)
                {
                    ch["memo"] = memo.clone();
                }
            }
        }
    }
    if history {
        let excluded: Vec<String> = m
            .all(M_EXCLUDED_SCANLATORS)
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .filter(|g| !g.is_empty())
            .collect();
        if !excluded.is_empty() {
            for g in excluded {
                if !s.hidden_scanlators.contains(&g) {
                    s.hidden_scanlators.push(g);
                }
            }
            s.scanlators_chosen = true;
        }
        let viewer_raw = m.get(M_VIEWER_FLAGS).map(|_| m.int(M_VIEWER_FLAGS)).or_else(|| m.get(M_VIEWER_LEGACY).map(|_| m.int(M_VIEWER_LEGACY)));
        if let Some(vf) = viewer_raw {
            let mode = viewer_flags_to_reader_mode(vf);
            if !mode.is_empty() {
                let r = s.reader.get_or_insert_with(Default::default);
                if r.mode.is_empty() {
                    r.mode = mode.to_string();
                }
            }
            s.manga["_viewerFlags"] = json!(vf);
        }
        if m.get(M_CHAPTER_FLAGS).is_some() {
            s.manga["_chapterFlags"] = json!(m.int(M_CHAPTER_FLAGS));
        }
        if m.get(M_UPDATE_STRATEGY).is_some() {
            s.manga["_updateStrategy"] = json!(m.int(M_UPDATE_STRATEGY));
        }
        if m.get(M_NEXT_UPDATE).is_some() {
            s.manga["_nextUpdate"] = json!(m.int(M_NEXT_UPDATE));
        }
        if let Some(Val::Bytes(bytes)) = m.get(M_MEMO)
            && let Ok(memo) = serde_json::from_slice::<Value>(bytes)
            && memo.is_object()
            && memo.as_object().is_some_and(|o| !o.is_empty())
        {
            s.manga["memo"] = memo;
        }
    }
    s.in_library = favorite;
    if favorite && s.added_at == 0 {
        s.added_at = m.int(M_ADDED);
    }
    let last = m
        .all(M_HISTORY)
        .filter_map(Msg::parse)
        .max_by_key(|h| h.int(H_READ_AT));
    let server = last.map(|h| {
        let url = h.str(H_URL);
        let ch = raw.chapters.get(&url);
        let page = ch.map_or(0, |c| c.int(C_PAGE).max(0) as usize);
        let name = ch.map(|c| c.str(C_NAME)).unwrap_or_default();
        let pages = s.chapter_progress.get(&url).map_or(0, |p| p.pages);
        Progress {
            chapter_url: url,
            chapter_name: name,
            page,
            pages,
            at: h.int(H_READ_AT),
        }
    });
    // Mihon leaves false fields out.
    let visible = s.visible();
    let derived = s.read_flags(&visible);
    let mut read_by_url: HashMap<&str, bool> = HashMap::with_capacity(visible.len());
    for (i, v) in visible.iter().enumerate() {
        if let Some(u) = v["url"].as_str() {
            read_by_url.entry(u).or_insert(derived[i]);
        }
    }
    for c in m.all(M_CHAPTERS).filter_map(Msg::parse) {
        let url = c.str(C_URL);
        let (read, bookmark) = (c.bool(C_READ), c.bool(C_BOOKMARK));
        if bookmark == Some(true) {
            s.bookmarks.insert(url.clone());
        } else if bookmark == Some(false) || had_bookmark.contains(&url) {
            s.bookmarks.remove(&url);
        }
        let read_here = read_by_url.get(url.as_str()).copied();
        match read {
            Some(true) if read_here != Some(true) => {
                s.marks.insert(url.clone(), true);
                s.chapter_progress.remove(&url);
            }
            None | Some(false) if s.marks.get(&url) == Some(&true) && (read.is_some() || had_read.contains(&url)) => {
                s.marks.remove(&url);
                s.chapter_progress.remove(&url);
            }
            _ => {}
        }
    }
    if !v1 {
        s.categories = m.ints(M_CATEGORIES)
            .into_iter()
            .filter_map(|order| {
                // We can search the ids from orders as we can guarantee that
                // categories from the server an local are already resolved from
                // take_categories()
                category_id_from_order(categories, order)
            })
            .collect();
        s.tracks = m.all(M_TRACKING).filter_map(Msg::parse).map(|e| track_of(&e)).filter(|t| crate::track::TRACKERS.contains(&t.tracker) && t.media_id != 0).collect();
    }
    let meta = if v1 { &mut s.sync1 } else { &mut s.sync }.get_or_insert_with(Meta::default);
    meta.sent.in_library = favorite;
    if v1 {
        meta.sent.categories.clear();
        meta.sent.category_orders.clear();
        meta.sent.tracks.clear();
    } else {
        meta.sent.categories = s.categories.clone();
        meta.sent.category_orders = category_orders(&s.categories, categories);
        meta.sent.tracks = s.tracks.clone();
    }
    meta.sent.marks = s.marks.clone();
    meta.sent.bookmarks = s.bookmarks.clone();
    if let Some(p) = server {
        meta.sent.progress = Some((p.chapter_url.clone(), p.page, p.at));
        if p.at > s.history_cleared_at && s.progress.as_ref().is_none_or(|l| p.at >= l.at) {
            s.set_progress(p);
        }
    }
    Some((ix, raw))
}

/// Takes a series from a sync reply, keeping whatever was changed here since the last sync
#[cfg(test)]
pub(super) fn merge_series(series: &mut Vec<Series>, m: &Msg, raw: Option<Raw>, source_names: &HashMap<String, String>, v1: bool, categories: &[Category]) -> Option<(usize, Raw)> {
    let mut index = series_index(series);
    merge_series_indexed(series, &mut index, m, raw, source_names, v1, categories)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn merge_series_indexed(
    series: &mut Vec<Series>,
    index: &mut HashMap<(String, String), usize>,
    m: &Msg,
    raw: Option<Raw>,
    source_names: &HashMap<String, String>,
    v1: bool,
    categories: &[Category],
) -> Option<(usize, Raw)> {
    let key = (decode_source_id(m.int(M_SOURCE)), m.str(M_URL));
    let before = index.get(&key).map(|&ix| series[ix].clone());
    let (ix, raw) = incoming_from_indexed(series, index, m, raw, source_names, false, v1, categories)?;
    if let Some(before) = before {
        keep_local(&mut series[ix], &before, v1, categories);
    }
    Some((ix, raw))
}

/// Puts local changes back over the server's, and leaves them marked as unsent
pub(super) fn keep_local(s: &mut Series, before: &Series, v1: bool, categories: &[Category]) {
    let last = if v1 { &before.sync1 } else { &before.sync };
    let now = if v1 { &mut s.sync1 } else { &mut s.sync };
    let (Some(last), Some(now)) = (last.as_ref().map(|m| &m.sent), now.as_mut().map(|m| &mut m.sent)) else { return };
    if before.in_library != last.in_library {
        s.in_library = before.in_library;
        now.in_library = last.in_library;
    }
    if !v1 {
        if before.categories != last.categories
            || category_orders(&before.categories, categories) != last.category_orders
        {
            s.categories = before.categories.clone();
            now.categories = last.categories.clone();
            now.category_orders = last.category_orders.clone();
        }
        if before.tracks != last.tracks {
            s.tracks = before.tracks.clone();
            now.tracks = last.tracks.clone();
        }
    }
    for url in before.marks.keys().chain(last.marks.keys()) {
        if before.marks.get(url) != last.marks.get(url) {
            put(&mut s.marks, url, before.marks.get(url).copied());
            put(&mut now.marks, url, last.marks.get(url).copied());
            match before.chapter_progress.get(url) {
                Some(p) => s.chapter_progress.insert(url.clone(), *p),
                None => s.chapter_progress.remove(url),
            };
        }
    }
    for url in before.bookmarks.symmetric_difference(&last.bookmarks) {
        if before.bookmarks.contains(url) {
            s.bookmarks.insert(url.clone());
            now.bookmarks.remove(url);
        } else {
            s.bookmarks.remove(url);
            now.bookmarks.insert(url.clone());
        }
    }
}

pub(super) fn put(marks: &mut std::collections::BTreeMap<String, bool>, url: &str, read: Option<bool>) {
    match read {
        Some(read) => marks.insert(url.to_string(), read),
        None => marks.remove(url),
    };
}

pub(super) fn reply_from(backup: &Msg, cursor: i64, full_requested: bool) -> Reply {
    let sources = backup.all(B_SOURCES).filter_map(Msg::parse).map(|s| (decode_source_id(s.int(2)), s.str(1))).collect();
    let mangas = backup.all(B_MANGA).filter_map(Msg::parse).collect();
    let categories = backup
        .all(B_CATEGORIES)
        .filter_map(Msg::parse)
        .map(|c| crate::store::Category { id: 0, name: c.str(CAT_NAME), order: c.int(CAT_ORDER), flags: c.int(CAT_FLAGS), uid: c.int(CAT_UID), version: c.int(CAT_VERSION), modified: c.int(CAT_MODIFIED) })
        .filter(|c| !c.name.is_empty())
        .collect();
    let preferences = backup
        .all(B_PREFERENCES)
        .filter_map(Msg::parse)
        .filter_map(|p| decode_backup_pref(&p))
        .collect();
    let source_preferences = backup
        .all(B_SOURCE_PREFERENCES)
        .filter_map(Msg::parse)
        .filter_map(|sp| {
            let src = sp.str(1);
            if src.is_empty() {
                return None;
            }
            let prefs = sp.all(2).filter_map(Msg::parse).filter_map(|p| decode_backup_pref(&p)).collect();
            Some((src, prefs))
        })
        .collect();
    let repos = backup
        .all(B_EXTENSION_REPOS)
        .filter_map(Msg::parse)
        .filter_map(|r| decode_extension_repo(&r))
        .collect();
    Reply { mangas, categories, sources, preferences, source_preferences, repos, cursor, full_requested }
}

pub(super) fn decode(bytes: Vec<u8>, cursor: i64, full_requested: bool) -> Result<Reply, String> {
    let backup = Msg::parse(&gunzip(bytes)?).ok_or("The server's backup couldn't be read")?;
    Ok(reply_from(&backup, cursor, full_requested))
}


pub(super) const MAX_SYNC_BYTES: u64 = 128 * 1024 * 1024;

pub(super) fn gunzip(b: Vec<u8>) -> Result<Vec<u8>, String> {
    gunzip_capped(b, MAX_SYNC_BYTES)
}

pub(super) fn gunzip_capped(b: Vec<u8>, limit: u64) -> Result<Vec<u8>, String> {
    if !b.starts_with(&[0x1f, 0x8b]) {
        if b.len() as u64 > limit {
            return Err("Sync payload exceeds size limit".into());
        }
        return Ok(b);
    }
    let mut out = vec![];
    flate2::read::GzDecoder::new(&b[..])
        .take(limit + 1)
        .read_to_end(&mut out)
        .map_err(|e| e.to_string())?;
    if out.len() as u64 > limit {
        return Err("Decompressed sync payload exceeds size limit".into());
    }
    Ok(out)
}

pub(super) fn gzip(b: &[u8]) -> Result<Vec<u8>, String> {
    let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::default());
    gz.write_all(b).map_err(|e| e.to_string())?;
    gz.finish().map_err(|e| e.to_string())
}

/// A merge and what it marks as sent.
pub(super) struct Upload {
    pub(super) body: Msg,
    pub(super) sent: Vec<Sent>,
    pub(super) categories: Vec<Category>,
    pub(super) deleted: Vec<i64>,
}

pub(super) struct Reply {
    pub(super) mangas: Vec<Msg>,
    pub(super) categories: Vec<crate::store::Category>,
    pub(super) sources: HashMap<String, String>,
    pub(super) preferences: Vec<(String, PrefVal)>,
    pub(super) source_preferences: Vec<(String, Vec<(String, PrefVal)>)>,
    pub(super) repos: Vec<crate::extensions::Repo>,
    pub(super) cursor: i64,
    pub(super) full_requested: bool,
}

pub(super) fn put_sources(body: &mut Msg, sources: HashMap<String, String>) {
    for (id, name) in sources {
        let Some(num) = encode_source_id(&id) else { continue };
        let mut src = Msg::default();
        src.set_str(1, &name);
        src.set_int(2, num);
        body.push(B_SOURCES, &src);
    }
}

/// The series as the server last had it.
pub(super) fn whole(raw: &Raw, s: &Series) -> Msg {
    let is_scoped = |k: &str| k.starts_with(crate::store::MERGED_KEY_PREFIX);
    let mut m = raw.manga.clone();
    for c in raw.chapters.values() {
        if !is_scoped(&c.str(C_URL)) {
            m.push(M_CHAPTERS, c);
        }
    }
    if let Some(p) = s.progress.as_ref().filter(|p| !is_scoped(&p.chapter_url)) {
        let mut h = Msg::default();
        h.set_str(H_URL, &p.chapter_url);
        h.set_int(H_READ_AT, p.at);
        m.push(M_HISTORY, &h);
    }
    m
}

pub(super) fn category_msg(c: &crate::store::Category, version: i64) -> Msg {
    let mut m = Msg::default();
    m.set_str(CAT_NAME, &c.name);
    m.set_int(CAT_ORDER, c.order);
    if c.flags != 0 {
        m.set_int(CAT_FLAGS, c.flags);
    }
    m.set_int(CAT_VERSION, version);
    m.set_int(CAT_UID, c.uid);
    if c.modified != 0 {
        m.set_int(CAT_MODIFIED, c.modified);
    }
    m
}
