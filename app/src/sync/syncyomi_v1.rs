//! Legacy SyncYomi v1 whole-file sync (`/api/sync/content` with ETag / `If-Match`).

use super::proto::{
    B_MANGA, B_SOURCES, C_ORDER, C_URL, MAX_SYNC_BYTES, M_CHAPTERS, M_HISTORY, M_SOURCE, M_TRACKING, M_URL, Msg,
    Raw, Reply, T_LIBRARY_ID, Val, gunzip, gzip, merge_series, outgoing_since, put_sources, reply_from,
};
use super::{Config, Meta, Sent, Snapshot, check_sync_https, dirty1, status_error, sync_agent};
use crate::store::{Category, Series, Store, now_ms};
use gpui::Entity;
use std::collections::HashMap;

pub(super) enum V1Get {
    Missing,
    Unchanged,
    Got(Vec<u8>, String),
}

/// The old protocol keeps the whole library in one ETag-guarded file.
pub(super) fn v1_get(cfg: &Config, etag: &str) -> Result<V1Get, String> {
    let host = cfg.host.trim().trim_end_matches('/');
    check_sync_https(cfg, host)?;
    let ag = sync_agent();
    let res = crate::net::execute_with_retry_for(&format!("{host}/api/sync/content"), 2, true, true, || {
        let mut req = ag.get(format!("{host}/api/sync/content"))
            .config()
            .http_status_as_error(false)
            .build()
            .header("X-API-Token", cfg.key.trim())
            .header("X-Device-ID", &cfg.device_id)
            .header("X-Device-Name", crate::ui::APP_NAME);
        if !etag.is_empty() {
            req = req.header("If-None-Match", etag);
        }
        req.call()
    });
    let res = match res {
        Err(ureq::Error::StatusCode(404)) => return Ok(V1Get::Missing),
        r => r.map_err(status_error)?,
    };
    if res.status() == 304 {
        return Ok(V1Get::Unchanged);
    }
    let tag = res.headers().get("ETag").and_then(|v| v.to_str().ok()).ok_or("The server sent no ETag")?.to_string();
    let bytes = crate::net::read_bytes_capped(res, MAX_SYNC_BYTES)?;
    Ok(V1Get::Got(bytes, tag))
}

/// None if another device changed the file since we read it.
pub(super) fn v1_put(cfg: &Config, body: &Msg, etag: &str) -> Result<Option<String>, String> {
    let host = cfg.host.trim().trim_end_matches('/');
    check_sync_https(cfg, host)?;
    let gz = gzip(&body.encode())?;
    let ag = sync_agent();
    let res = crate::net::execute_with_retry_for(&format!("{host}/api/sync/content"), 2, true, true, || {
        ag.put(format!("{host}/api/sync/content"))
            .config()
            .http_status_as_error(false)
            .build()
            .header("X-API-Token", cfg.key.trim())
            .header("X-Device-ID", &cfg.device_id)
            .header("X-Device-Name", crate::ui::APP_NAME)
            .header("If-Match", etag)
            .header("Content-Type", "application/octet-stream")
            .header("Content-Encoding", "gzip")
            .send(&gz[..])
    });
    match res {
        Err(ureq::Error::StatusCode(412)) => Ok(None),
        r => {
            let res = r.map_err(status_error)?;
            Ok(Some(res.headers().get("ETag").and_then(|v| v.to_str().ok()).unwrap_or("").to_string()))
        }
    }
}

/// Keeps the old whole-library file in step too, if the server has one.
pub(super) async fn v1_pass(store: &Entity<Store>, cfg: &mut Config, cx: &mut gpui::AsyncApp) -> Result<usize, String> {
    let fetch = store.read_with(cx, |s, _| s.sync_dirty_v1() || !s.sync_dir().join("v1").exists());
    // Changes or no copy yet, so fetch it.
    let etag = if fetch { String::new() } else { cfg.v1_etag.clone() };
    let c = cfg.clone();
    enum V1Parsed {
        Skip,
        Got { bytes: Vec<u8>, tag: String, remote: Msg, reply: Reply },
    }
    let parsed = cx
        .background_executor()
        .spawn(async move {
            match v1_get(&c, &etag)? {
                V1Get::Got(bytes, tag) => {
                    let raw = gunzip(bytes.clone())?;
                    let remote = Msg::parse(&raw).ok_or("The server's old library file couldn't be read")?;
                    let reply = reply_from(&remote, 0, false);
                    Ok::<_, String>(V1Parsed::Got { bytes, tag, remote, reply })
                }
                V1Get::Missing | V1Get::Unchanged => Ok(V1Parsed::Skip),
            }
        })
        .await?;
    let V1Parsed::Got { bytes, tag, remote, reply } = parsed else { return Ok(0) };
    let taken = store.update(cx, |s, cx| s.apply_v1(&reply, cx));
    cfg.v1_etag = tag.clone();
    let (mut body, sent) = store.read_with(cx, |s, _| s.v1_outgoing(&remote));
    let repaired = fill_library_ids(&mut body);
    if sent.is_empty() && !repaired {
        store.update(cx, |s, cx| s.set_v1_etag(tag, cx));
        return Ok(taken);
    }
    // The file is replaced whole, so keep the last one we saw.
    let kept = store.read_with(cx, |s, _| s.sync_dir().join("v1-before-upload.bin"));
    let c = cfg.clone();
    let put = cx
        .background_executor()
        .spawn(async move {
            let _ = crate::fs_util::atomic_write(&kept, &bytes);
            v1_put(&c, &body, &tag)
        })
        .await?;
    match put {
        Some(new_tag) => {
            cfg.v1_etag = new_tag.clone();
            store.update(cx, |s, cx| {
                s.mark_synced_v1(sent, cx);
                s.set_v1_etag(new_tag, cx);
            });
        }
        // Another device wrote first, so start over from its file next time.
        None => store.update(cx, |s, cx| s.set_v1_etag(String::new(), cx)),
    }
    Ok(taken)
}

pub(super) fn fill_library_ids(body: &mut Msg) -> bool {
    let mut filled = false;
    for (n, v) in &mut body.0 {
        let (&mut B_MANGA, Val::Bytes(b)) = (n, v) else { continue };
        let Some(mut manga) = Msg::parse(b) else { continue };
        let mut changed = false;
        for (n, v) in &mut manga.0 {
            let (&mut M_TRACKING, Val::Bytes(t)) = (n, v) else { continue };
            let Some(mut track) = Msg::parse(t).filter(|t| t.get(T_LIBRARY_ID).is_none()) else { continue };
            track.set_int(T_LIBRARY_ID, 0);
            *t = track.encode();
            changed = true;
        }
        if changed {
            *b = manga.encode();
            filled = true;
        }
    }
    filled
}

/// The old file with our changes laid into it.
pub(super) fn v1_merge(series: &[Series], remote: &Msg, now: i64, categories: &[Category]) -> (Msg, Vec<Sent>) {
    let mut body = remote.clone();
    let mut sent = vec![];
    let mut sources: HashMap<String, String> = HashMap::new();
    for s in series.iter().filter(|s| dirty1(s, categories)) {
        let at = body.0.iter().position(|(n, v)| {
            matches!((n, v), (&B_MANGA, Val::Bytes(b)) if Msg::parse(b).is_some_and(|m| (m.int(M_SOURCE) as u64).to_string() == s.source && m.str(M_URL) == s.url()))
        });
        let theirs = at.and_then(|i| match &body.0[i].1 {
            Val::Bytes(b) => Msg::parse(b),
            _ => None,
        });
        let raw = theirs.as_ref().map(|m| {
            let mut raw = Raw::default();
            raw.update(m);
            raw
        });
        let (out, raw) = outgoing_since(s, s.sync1.as_ref().map(|m| &m.sent), raw, now, categories);
        // Their chapters and history stay, ours replace or join them.
        let mut full = raw.manga.clone();
        let mut seen = std::collections::HashSet::new();
        if let Some(t) = &theirs {
            for c in t.all(M_CHAPTERS).filter_map(Msg::parse) {
                let url = c.str(C_URL);
                full.push(M_CHAPTERS, raw.chapters.get(&url).unwrap_or(&c));
                seen.insert(url);
            }
            for h in t.all(M_HISTORY).filter_map(Msg::parse) {
                full.push(M_HISTORY, &h);
            }
        }
        let mut fresh: Vec<&Msg> = raw.chapters.values().filter(|c| !seen.contains(&c.str(C_URL))).collect();
        fresh.sort_by_key(|c| c.int(C_ORDER));
        for c in fresh {
            full.push(M_CHAPTERS, c);
        }
        for h in out.all(M_HISTORY).filter_map(Msg::parse) {
            full.push(M_HISTORY, &h);
        }
        match at {
            Some(i) => body.0[i].1 = Val::Bytes(full.encode()),
            None => body.push(B_MANGA, &full),
        }
        sources.insert(s.source.clone(), s.source_name.clone());
        sent.push(Sent { source: s.source.clone(), url: s.url().to_string(), snapshot: Snapshot::of(s, categories), raw });
    }
    let known: std::collections::HashSet<String> = remote.all(B_SOURCES).filter_map(Msg::parse).map(|m| (m.int(2) as u64).to_string()).collect();
    sources.retain(|id, _| !known.contains(id));
    put_sources(&mut body, sources);
    (body, sent)
}

impl Store {
    pub(super) fn sync_dirty_v1(&self) -> bool {
        let categories = self.categories();
        self.all_series().iter().any(|s| dirty1(s, &categories))
    }

    pub(super) fn v1_outgoing(&self, remote: &Msg) -> (Msg, Vec<Sent>) {
        v1_merge(self.all_series(), remote, now_ms(), &self.categories())
    }

    pub(super) fn mark_synced_v1(&mut self, sent: Vec<Sent>, cx: &mut gpui::Context<Self>) {
        let dir = self.sync_dir().join("v1");
        for s in &sent {
            s.raw.save(&dir, &s.source, &s.url);
        }
        self.edit_series(cx, |series| {
            for x in sent {
                if let Some(s) = series.iter_mut().find(|s| s.source == x.source && s.url() == x.url) {
                    s.sync1 = Some(Meta { sent: x.snapshot });
                }
            }
        });
    }

    pub(super) fn apply_v1(&mut self, reply: &Reply, cx: &mut gpui::Context<Self>) -> usize {
        let dir = self.sync_dir().join("v1");
        let mut taken = 0;
        for m in &reply.mangas {
            let (source, url) = ((m.int(M_SOURCE) as u64).to_string(), m.str(M_URL));
            self.ensure_chapters(&source, &url);
        }
        let categories = self.categories();
        self.edit_series(cx, |series| {
            for m in &reply.mangas {
                let (source, url) = ((m.int(M_SOURCE) as u64).to_string(), m.str(M_URL));
                if let Some((_, raw)) = merge_series(series, m, Raw::load(&dir, &source, &url), &reply.sources, true, &categories) {
                    raw.save(&dir, &source, &url);
                    taken += 1;
                }
            }
        });
        taken
    }
}
