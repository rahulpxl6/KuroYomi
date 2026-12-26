//! SyncYomi sync and backup subsystem (`.tachibk`, native JSON v1, SyncYomi v1 & v2).
//! KuroYomi only mutates its own fields, so everything else on the server survives.

use crate::store::{Category, Series, Store, Track, category_order_from_id};
use gpui::{App, Entity};
use serde::{Deserialize, Serialize};

mod json_backup;
mod proto;
mod syncyomi_v1;
mod syncyomi_v2;
mod tachibk;
#[cfg(test)]
mod tests;

pub use tachibk::BackupSnapshot;

use proto::{Raw, Upload, encode_source_id, load_raw_map, save_raw_batch};
use std::collections::HashMap;
use syncyomi_v1::v1_pass;
use syncyomi_v2::{build_sync_outgoing, merge, snapshot};

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Config {
    pub host: String,
    pub key: String,
    pub device_id: String,
    pub cursor: i64,
    pub v1_etag: String,
}

/// Nano's view of a series as last synced.
#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Meta {
    pub(crate) sent: Snapshot,
}

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
pub(crate) struct Snapshot {
    pub(crate) in_library: bool,
    pub(crate) progress: Option<(String, usize, i64)>,
    #[serde(default)]
    pub(crate) marks: std::collections::BTreeMap<String, bool>,
    #[serde(default)]
    pub(crate) bookmarks: std::collections::BTreeSet<String>,
    #[serde(default)]
    pub(crate) categories: Vec<i64>,
    #[serde(default)]
    pub(crate) category_orders: Vec<i64>, // only for server's backup sync format
    #[serde(default)]
    pub(crate) tracks: Vec<Track>,
}

impl Snapshot {
    pub(super) fn of(s: &Series, categories: &[Category]) -> Self {
        Snapshot {
            in_library: s.in_library,
            progress: s.progress.as_ref().map(|p| (p.chapter_url.clone(), p.page, p.at)),
            marks: s.marks.clone(),
            bookmarks: s.bookmarks.clone(),
            categories: s.categories.clone(),
            category_orders: category_orders(&s.categories, categories),
            tracks: s.tracks.clone(),
        }
    }

    pub(super) fn for_v1(s: &Series) -> Self {
        Snapshot {
            in_library: s.in_library,
            progress: s.progress.as_ref().map(|p| (p.chapter_url.clone(), p.page, p.at)),
            marks: s.marks.clone(),
            bookmarks: s.bookmarks.clone(),
            categories: vec![],
            category_orders: vec![],
            tracks: vec![],
        }
    }

    // Excludes category_orders check
    // For local data persistence checks
    pub(super) fn matches_series(&self, s: &Series) -> bool {
        self.in_library == s.in_library
            && self.progress == s.progress.as_ref().map(|p| (p.chapter_url.clone(), p.page, p.at))
            && self.marks == s.marks
            && self.bookmarks == s.bookmarks
            && self.categories == s.categories
            && self.tracks == s.tracks
    }

    pub(super) fn matches_v1(&self, s: &Series) -> bool {
        self.in_library == s.in_library
            && self.progress == s.progress.as_ref().map(|p| (p.chapter_url.clone(), p.page, p.at))
            && self.marks == s.marks
            && self.bookmarks == s.bookmarks
    }
}

pub(super) fn category_orders(ids: &[i64], categories: &[Category]) -> Vec<i64> {
    ids.iter()
        .filter_map(|id| category_order_from_id(categories, *id))
        .collect()
}

/// Local data retention rule for the database
/// Changed here since the last sync.
pub fn unsent(s: &Series) -> bool {
    s.sync.as_ref().is_some_and(|m| !m.sent.matches_series(s))
}

/// Local data retention rule for the database
/// Changed here since the old whole-library file last had it.
pub fn unsent_v1(s: &Series) -> bool {
    s.sync1.as_ref().is_some_and(|m| !m.sent.matches_v1(s))
}

pub(super) fn dirty(s: &Series, categories: &[Category]) -> bool {
    dirty_in(s, &s.sync, categories, false)
}

pub(super) fn dirty1(s: &Series, categories: &[Category]) -> bool {
    dirty_in(s, &s.sync1, categories, true)
}

pub(super) fn dirty_in(s: &Series, meta: &Option<Meta>, categories: &[Category], v1: bool) -> bool {
    !s.url().is_empty()
        && encode_source_id(&s.source).is_some()
        && match meta {
            Some(m) if v1 => !m.sent.matches_v1(s),
            Some(m) => m.sent != Snapshot::of(s, categories),
            None => s.in_library || s.progress.is_some() || !s.marks.is_empty() || !s.bookmarks.is_empty() || (!v1 && !s.tracks.is_empty()),
        }
}

// Protobuf wire format, keeping unknown fields.


pub(super) fn sync_agent() -> ureq::Agent {
    crate::net::agent(crate::net::Profile::Sync)
}

pub(super) fn check_sync_https(cfg: &Config, host: &str) -> Result<(), String> {
    let has_creds = !cfg.key.trim().is_empty() || crate::net::url_has_userinfo(host);
    crate::net::check_remote_https("SyncYomi", host, has_creds, crate::net::allow_insecure_http())
}

pub(super) fn status_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(401) => "The server didn't accept the API key".to_string(),
        ureq::Error::StatusCode(404) => "No SyncYomi v2 server at that address".to_string(),
        e => crate::net::redact_log(&e.to_string()),
    }
}

/// Uses the snapshot when there's nothing to send, and a merge when there is.
pub fn run(store: Entity<Store>, cx: &mut App) {
    let Some(cfg) = store.update(cx, |s, cx| s.start_sync(cx)) else { return };
    let expected_gen = store.read(cx).sync_gen();
    cx.spawn(async move |cx| {
        let mut cfg = cfg;
        let stale = |cx: &gpui::AsyncApp| store.read_with(cx, |s, _| s.sync_gen() != expected_gen);
        let result: Result<usize, String> = async {
            let mut taken = 0;
            // No cursor means send everything.
            let full = cfg.cursor == 0;
            let dirty = store.read_with(cx, |s, _| s.sync_dirty());
            // Stamping re-sends categories, so start from the server's current copies.
            let unstamped = store.read_with(cx, |s, _| s.categories().iter().any(|c| c.modified == 0));
            if full || !dirty || unstamped {
                let (c, cursor) = (cfg.clone(), if unstamped { 0 } else { cfg.cursor });
                if let Some(reply) = cx.background_executor().spawn(async move { snapshot(&c, cursor) }).await? {
                    if stale(cx) {
                        return Ok(taken);
                    }
                    cfg.cursor = reply.cursor;
                    let (dir, existing_keys) = store.read_with(cx, |s, _| {
                        (s.sync_dir(), s.existing_sync_keys(&reply.mangas))
                    });
                    let preloaded = cx
                        .background_executor()
                        .spawn(async move { load_raw_map(&dir, &existing_keys) })
                        .await;
                    if stale(cx) {
                        return Ok(taken);
                    }
                    let (count, to_save) = store.update(cx, |s, cx| {
                        s.apply_sync_mem(&reply, reply.cursor, None, &preloaded, cx)
                    });
                    taken = count;
                    if !to_save.is_empty() && !stale(cx) {
                        let save_dir = store.read_with(cx, |s, _| s.sync_dir());
                        cx.background_executor()
                            .spawn(async move { save_raw_batch(&save_dir, &to_save) })
                            .await;
                    }
                }
            }
            if stale(cx) {
                return Ok(taken);
            }
            if full || store.read_with(cx, |s, _| s.sync_dirty()) {
                let prep = store.update(cx, |s, _| {
                    s.ensure_all_chapters();
                    s.prepare_sync_outgoing(full)
                });
                let (c, del_cfg) = (cfg.clone(), prep.deleted.clone());
                let (Upload { body: _, sent, categories, deleted }, reply, mut raw_map) = cx
                    .background_executor()
                    .spawn(async move {
                        let upload = build_sync_outgoing(prep);
                        let reply = merge(&c, &upload.body, full, &del_cfg)?;
                        let raw_map: HashMap<(String, String), Raw> =
                            upload.sent.iter().map(|s| ((s.source.clone(), s.url.clone()), s.raw.clone())).collect();
                        Ok::<_, String>((upload, reply, raw_map))
                    })
                    .await?;
                if stale(cx) {
                    return Ok(taken);
                }
                let save_dir = store.read_with(cx, |s, _| s.sync_dir());
                let sent_batch: Vec<(String, String, Raw)> =
                    sent.iter().map(|s| (s.source.clone(), s.url.clone(), s.raw.clone())).collect();
                if !sent_batch.is_empty() {
                    let sd = save_dir.clone();
                    cx.background_executor()
                        .spawn(async move { save_raw_batch(&sd, &sent_batch) })
                        .await;
                }
                let (dir, extra_keys) = store.read_with(cx, |s, _| {
                    let keys: Vec<(String, String)> = s
                        .existing_sync_keys(&reply.mangas)
                        .into_iter()
                        .filter(|k| !raw_map.contains_key(k))
                        .collect();
                    (s.sync_dir(), keys)
                });
                if !extra_keys.is_empty() {
                    let loaded = cx
                        .background_executor()
                        .spawn(async move { load_raw_map(&dir, &extra_keys) })
                        .await;
                    raw_map.extend(loaded);
                }
                if stale(cx) {
                    return Ok(taken);
                }
                let (count, to_save) = store.update(cx, |s, cx| {
                    s.mark_synced_mem(sent, cx);
                    s.categories_sent(&categories, &deleted);
                    s.apply_sync_mem(&reply, if reply.full_requested { 0 } else { reply.cursor }, Some(&categories), &raw_map, cx)
                });
                taken += count;
                if !to_save.is_empty() && !stale(cx) {
                    cx.background_executor()
                        .spawn(async move { save_raw_batch(&save_dir, &to_save) })
                        .await;
                }
            }
            if stale(cx) {
                return Ok(taken);
            }
            // The old file can't fail the sync; ensure unloaded non-library chapters are present before v1 outgoing too.
            if store.read_with(cx, |s, _| s.sync_dirty_v1()) {
                store.update(cx, |s, _| s.ensure_all_chapters());
            }
            taken += v1_pass(&store, &mut cfg, expected_gen, cx).await.unwrap_or_else(|e| {
                tracing::warn!(target: "sync", "old library file: {}", crate::webdav::redact_log(&e));
                0
            });
            Ok(taken)
        }
        .await;
        if stale(cx) {
            let again = store.update(cx, |s, cx| {
                s.sync_status = crate::store::SyncStatus::Idle;
                cx.notify();
                std::mem::take(&mut s.sync_again)
            });
            if again {
                cx.update(|cx| run(store, cx));
            }
            return;
        }
        if store.update(cx, |s, cx| s.finish_sync(result, cx)) {
            cx.update(|cx| run(store, cx));
        }
    })
    .detach();
}



pub struct Sent {
    source: String,
    url: String,
    snapshot: Snapshot,
    raw: Raw,
}
