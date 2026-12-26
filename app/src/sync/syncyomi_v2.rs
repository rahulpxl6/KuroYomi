//! SyncYomi v2 incremental snapshot/merge sync (`/api/v2/sync/*`).

use super::proto::{
    B_CATEGORIES, B_MANGA, MAX_SYNC_BYTES, M_SOURCE, M_URL, Msg, Raw, Reply, Upload, category_msg, decode, gzip,
    merge_series, outgoing, outgoing_since, put_sources, whole,
};
use super::{Config, Meta, Sent, Snapshot, check_sync_https, dirty, status_error, sync_agent};
use crate::store::{Category, Store, now_ms};
use std::collections::HashMap;
use std::path::PathBuf;

/// The full library, or None if unchanged since `cursor`. Much faster than a merge.
pub(super) fn snapshot(cfg: &Config, cursor: i64) -> Result<Option<Reply>, String> {
    let host = cfg.host.trim().trim_end_matches('/');
    check_sync_https(cfg, host)?;
    let ag = sync_agent();
    let res = crate::net::execute_with_retry_for(&format!("{host}/api/sync/v2/snapshot"), 2, true, true, || {
        ag.get(format!("{host}/api/sync/v2/snapshot"))
            .config()
            .http_status_as_error(false)
            .build()
            .header("X-API-Token", cfg.key.trim())
            .header("X-Device-ID", &cfg.device_id)
            .header("X-Device-Name", crate::ui::APP_NAME)
            .header("X-Sync-Cursor", cursor.to_string())
            .call()
    });
    // A fresh server 404s until the first upload. Treat that as an empty library.
    let res = match res {
        Err(ureq::Error::StatusCode(404)) => return Ok(Some(Reply { mangas: vec![], categories: vec![], sources: HashMap::new(), cursor: 0, full_requested: false })),
        r => r.map_err(status_error)?,
    };
    if res.status() == 304 {
        return Ok(None);
    }
    let etag = res.headers().get("ETag").and_then(|v| v.to_str().ok()).unwrap_or("").trim_matches('"').to_string();
    let cursor = etag.strip_prefix("seq=").and_then(|v| v.parse().ok()).ok_or("The server sent no sync cursor")?;
    let bytes = crate::net::read_bytes_capped(res, MAX_SYNC_BYTES)?;
    decode(bytes, cursor, false).map(Some)
}

pub(super) fn merge(cfg: &Config, body: &Msg, full: bool, deleted: &[i64]) -> Result<Reply, String> {
    let host = cfg.host.trim().trim_end_matches('/');
    check_sync_https(cfg, host)?;
    let gz = gzip(&body.encode())?;
    let ag = sync_agent();
    let del_hdr = (!deleted.is_empty()).then(|| deleted.iter().map(i64::to_string).collect::<Vec<_>>().join(","));
    let res = crate::net::execute_with_retry_for(&format!("{host}/api/sync/v2/merge"), 2, false, true, || {
        let mut req = ag.post(format!("{host}/api/sync/v2/merge"))
            .config()
            .http_status_as_error(false)
            .build()
            .header("X-API-Token", cfg.key.trim())
            .header("X-Device-ID", &cfg.device_id)
            .header("X-Device-Name", crate::ui::APP_NAME)
            .header("X-Sync-Cursor", if full { "0".into() } else { cfg.cursor.to_string() })
            .header("X-Sync-Full", if full { "true" } else { "false" })
            // Lets an empty list clear a series' categories.
            .header("X-Sync-Known-Fields", "manga=1-17,19-536870911")
            .header("Content-Type", "application/octet-stream")
            .header("Content-Encoding", "gzip");
        if let Some(d) = del_hdr.as_deref() {
            req = req.header("X-Sync-Deleted-Categories", d);
        }
        req.send(&gz[..])
    })
    .map_err(status_error)?;
    let header = |k: &str| res.headers().get(k).and_then(|v| v.to_str().ok()).map(str::to_string);
    let cursor = header("X-Sync-Cursor").and_then(|v| v.parse().ok()).ok_or("The server sent no sync cursor")?;
    let full_requested = header("X-Sync-Full-Requested").is_some_and(|v| v.eq_ignore_ascii_case("true"));
    let bytes = crate::net::read_bytes_capped(res, MAX_SYNC_BYTES)?;
    decode(bytes, cursor, full_requested)
}

impl Store {
    pub(super) fn sync_dirty(&self) -> bool {
        let categories = self.categories();
        self.categories_changed() || !self.deleted_category_uids().is_empty() || categories.iter().any(|c| c.modified == 0) || self.all_series().iter().any(|s| dirty(s, &categories))
    }

    pub(super) fn sync_dir(&self) -> PathBuf {
        self.dir().join("sync")
    }

    /// `full` includes unchanged series too.
    pub(super) fn sync_outgoing(&self, full: bool) -> Upload {
        let (now, dir) = (now_ms(), self.sync_dir());
        let mut body = Msg::default();
        let mut sent = vec![];
        let mut sources: HashMap<String, String> = HashMap::new();
        let categories = self.categories();
        let unstamped: Vec<i64> = categories.iter().filter(|c| c.modified == 0).map(|c| c.id).collect();
        for s in self.all_series() {
            // A version tie keeps the phone's copy, so these go up again.
            let again = s.categories.iter().any(|id| unstamped.contains(id));
            let changed = again || dirty(s, &categories);
            if !changed && !full {
                continue;
            }
            let raw = s.sync.as_ref().and_then(|_| Raw::load(&dir, &s.source, s.url()));
            let (m, raw) = match (changed, raw) {
                (true, raw) if !again => outgoing(s, raw, now, &categories),
                (true, raw) => {
                    // Forgetting the sent orders counts its categories as changed.
                    let old = s.sync.as_ref().map(|m| Snapshot { category_orders: vec![], ..m.sent.clone() });
                    outgoing_since(s, old.as_ref(), raw, now, &categories)
                }
                (false, Some(raw)) => (Msg::default(), raw),
                (false, None) => continue,
            };
            body.push(B_MANGA, &if full { whole(&raw, s) } else { m });
            sources.insert(s.source.clone(), s.source_name.clone());
            if changed {
                sent.push(Sent { source: s.source.clone(), url: s.url().to_string(), snapshot: Snapshot::of(s, &categories), raw });
            }
        }
        put_sources(&mut body, sources);
        // Category numbers refer to this list.
        let changed = self.categories_changed();
        for c in &categories {
            // A first stamp needs a newer version or the server keeps its copy.
            let new = c.modified == 0;
            let stamped = Category { modified: if new { now / 1000 } else { c.modified }, ..c.clone() };
            body.push(B_CATEGORIES, &category_msg(&stamped, c.version + (changed || new) as i64));
        }
        Upload { body, sent, categories, deleted: self.deleted_category_uids() }
    }

    pub fn mark_synced(&mut self, sent: Vec<Sent>, cx: &mut gpui::Context<Self>) {
        let dir = self.sync_dir();
        for s in &sent {
            s.raw.save(&dir, &s.source, &s.url);
        }
        self.edit_series(cx, |series| {
            for x in sent {
                if let Some(s) = series.iter_mut().find(|s| s.source == x.source && s.url() == x.url) {
                    s.sync = Some(Meta { sent: x.snapshot });
                }
            }
        });
    }

    pub(super) fn apply_sync(&mut self, reply: &Reply, cursor: i64, sent: Option<&[Category]>, cx: &mut gpui::Context<Self>) -> usize {
        // An empty server says nothing about deletions.
        if reply.cursor != 0 {
            self.take_categories(reply.categories.clone(), sent);
        }
        let categories = self.categories();
        for m in &reply.mangas {
            let (source, url) = ((m.int(M_SOURCE) as u64).to_string(), m.str(M_URL));
            self.ensure_chapters(&source, &url);
        }
        let dir = self.sync_dir();
        let mut taken = 0;
        self.edit_series(cx, |series| {
            for m in &reply.mangas {
                let (source, url) = ((m.int(M_SOURCE) as u64).to_string(), m.str(M_URL));
                let known = series.iter().any(|s| s.source == source && s.url() == url);
                let raw = if known { Raw::load(&dir, &source, &url) } else { None };
                if let Some((_, raw)) = merge_series(series, m, raw, &reply.sources, false, &categories) {
                    raw.save(&dir, &source, &url);
                    taken += 1;
                }
            }
        });
        self.set_sync_cursor(cursor, cx);
        taken
    }
}
