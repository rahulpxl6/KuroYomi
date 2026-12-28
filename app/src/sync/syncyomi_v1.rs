//! Legacy SyncYomi v1 whole-file sync (`/api/sync/content` with ETag / `If-Match`).

use super::proto::{
    B_MANGA, B_SOURCES, C_ORDER, C_URL, MAX_SYNC_BYTES, M_CHAPTERS, M_HISTORY, M_SOURCE, M_TRACKING, M_URL, Msg,
    Raw, Reply, T_LIBRARY_ID, Val, decode_source_id, encode_source_id, gunzip, gzip, load_raw_map,
    merge_series_indexed, outgoing_since_mode, put_sources, reply_from, save_raw_batch, series_index,
};
use super::{Config, Meta, Sent, Snapshot, check_sync_https, dirty1, status_error, sync_agent};
use crate::store::{Category, Series, Store, now_ms};
use gpui::Entity;
use std::collections::{HashMap, HashSet};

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
pub(super) async fn v1_pass(store: &Entity<Store>, cfg: &mut Config, expected_gen: u64, cx: &mut gpui::AsyncApp) -> Result<usize, String> {
    let stale = |cx: &gpui::AsyncApp| store.read_with(cx, |s, _| s.sync_gen() != expected_gen);
    let fetch = store.read_with(cx, |s, _| s.sync_dirty_v1() || !s.sync_dir().join("v1").exists());
    // Changes or no copy yet, so fetch it.
    let etag = if fetch { String::new() } else { cfg.v1_etag.clone() };
    let c = cfg.clone();
    enum V1Parsed {
        Skip,
        Got { bytes: Vec<u8>, tag: String, remote: Msg, reply: Box<Reply> },
    }
    let parsed = cx
        .background_executor()
        .spawn(async move {
            match v1_get(&c, &etag)? {
                V1Get::Got(bytes, tag) => {
                    let raw = gunzip(bytes.clone())?;
                    let remote = Msg::parse(&raw).ok_or("The server's old library file couldn't be read")?;
                    let reply = Box::new(reply_from(&remote, 0, false));
                    Ok::<_, String>(V1Parsed::Got { bytes, tag, remote, reply })
                }
                V1Get::Missing | V1Get::Unchanged => Ok(V1Parsed::Skip),
            }
        })
        .await?;
    let V1Parsed::Got { bytes, tag, remote, reply } = parsed else { return Ok(0) };
    if stale(cx) {
        return Ok(0);
    }
    let (v1_dir, existing_keys) = store.read_with(cx, |s, _| {
        (s.sync_dir().join("v1"), s.existing_sync_keys(&reply.mangas))
    });
    let preloaded = cx
        .background_executor()
        .spawn(async move {
            let _ = std::fs::create_dir_all(&v1_dir);
            load_raw_map(&v1_dir, &existing_keys)
        })
        .await;
    if stale(cx) {
        return Ok(0);
    }
    let (taken, to_save) = store.update(cx, |s, cx| s.apply_v1_mem(&reply, &preloaded, cx));
    if !to_save.is_empty() && !stale(cx) {
        let save_dir = store.read_with(cx, |s, _| s.sync_dir().join("v1"));
        cx.background_executor()
            .spawn(async move { save_raw_batch(&save_dir, &to_save) })
            .await;
    }
    if stale(cx) {
        return Ok(taken);
    }
    cfg.v1_etag = tag.clone();
    let (local_series, categories, kept, v1_dir) = store.read_with(cx, |s, _| {
        let dir = s.sync_dir();
        (
            s.all_series().iter().map(|x| (**x).clone()).collect::<Vec<_>>(),
            s.categories(),
            dir.join("v1-before-upload.bin"),
            dir.join("v1"),
        )
    });
    let c = cfg.clone();
    let tag_put = tag.clone();
    let prepared = cx
        .background_executor()
        .spawn(async move {
            let (mut body, sent) = v1_merge(&local_series, &remote, now_ms(), &categories);
            let repaired = fill_library_ids(&mut body);
            if sent.is_empty() && !repaired {
                return None;
            }
            Some((body, sent))
        })
        .await;
    if stale(cx) {
        return Ok(taken);
    }
    let Some((body, sent)) = prepared else {
        store.update(cx, |s, cx| s.set_v1_etag(tag, cx));
        return Ok(taken);
    };
    let put = cx
        .background_executor()
        .spawn(async move {
            // The file is replaced whole, so keep the last one we saw (only after stale check!).
            let _ = crate::fs_util::atomic_write(&kept, &bytes);
            v1_put(&c, &body, &tag_put)
        })
        .await?;
    if stale(cx) {
        return Ok(taken);
    }
    match put {
        Some(new_tag) => {
            let batch: Vec<(String, String, Raw)> =
                sent.iter().map(|s| (s.source.clone(), s.url.clone(), s.raw.clone())).collect();
            if !batch.is_empty() {
                cx.background_executor()
                    .spawn(async move { save_raw_batch(&v1_dir, &batch) })
                    .await;
            }
            if stale(cx) {
                return Ok(taken);
            }
            cfg.v1_etag = new_tag.clone();
            store.update(cx, |s, cx| {
                s.mark_synced_v1_mem(sent, cx);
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

/// The old file with our changes laid into it (O(R + S) via prebuilt `(source, url)` index).
pub(super) fn v1_merge(series: &[Series], remote: &Msg, now: i64, categories: &[Category]) -> (Msg, Vec<Sent>) {
    let mut body = remote.clone();
    let mut body_index: HashMap<(String, String), usize> = HashMap::new();
    for (i, (n, v)) in body.0.iter().enumerate() {
        if let (&B_MANGA, Val::Bytes(b)) = (n, v)
            && let Some(m) = Msg::parse(b)
        {
            body_index.entry((decode_source_id(m.int(M_SOURCE)), m.str(M_URL))).or_insert(i);
        }
    }
    let mut sent = vec![];
    let mut sources: HashMap<String, String> = HashMap::new();
    for s in series.iter().filter(|s| dirty1(s, categories)) {
        if encode_source_id(&s.source).is_none() {
            continue;
        }
        let key = (s.source.clone(), s.url().to_string());
        let at = body_index.get(&key).copied();
        let theirs = at.and_then(|i| match &body.0[i].1 {
            Val::Bytes(b) => Msg::parse(b),
            _ => None,
        });
        let raw = theirs.as_ref().map(|m| {
            let mut raw = Raw::default();
            raw.update(m);
            raw
        });
        let (out, raw) = outgoing_since_mode(s, s.sync1.as_ref().map(|m| &m.sent), raw, now, categories, true);
        // Their chapters and history stay, ours replace or join them.
        let mut full = raw.manga.clone();
        let mut seen = HashSet::new();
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
            None => {
                let pos = body.0.len();
                body.push(B_MANGA, &full);
                body_index.entry(key).or_insert(pos);
            }
        }
        sources.insert(s.source.clone(), s.source_name.clone());
        sent.push(Sent { source: s.source.clone(), url: s.url().to_string(), snapshot: Snapshot::for_v1(s), raw });
    }
    let known: HashSet<String> = remote.all(B_SOURCES).filter_map(Msg::parse).map(|m| decode_source_id(m.int(2))).collect();
    sources.retain(|id, _| !known.contains(id));
    put_sources(&mut body, sources);
    (body, sent)
}

impl Store {
    pub(super) fn sync_dirty_v1(&self) -> bool {
        let categories = self.categories();
        self.all_series().iter().any(|s| dirty1(s, &categories))
    }

    pub(super) fn mark_synced_v1_mem(&mut self, sent: Vec<Sent>, cx: &mut gpui::Context<Self>) {
        self.edit_series_vec(cx, |series| {
            let index = series_index(series);
            for x in sent {
                if let Some(&ix) = index.get(&(x.source, x.url)) {
                    series[ix].sync1 = Some(Meta { sent: x.snapshot });
                }
            }
        });
    }

    pub(super) fn apply_v1_mem(
        &mut self,
        reply: &Reply,
        preloaded: &HashMap<(String, String), Raw>,
        cx: &mut gpui::Context<Self>,
    ) -> (usize, Vec<(String, String, Raw)>) {
        let keys: Vec<(String, String)> = reply
            .mangas
            .iter()
            .map(|m| (decode_source_id(m.int(M_SOURCE)), m.str(M_URL)))
            .collect();
        self.ensure_chapters_for_keys(&keys);
        let categories = self.categories();
        let mut taken = 0;
        let mut to_save = Vec::new();
        self.edit_series_vec(cx, |series| {
            let mut index = series_index(series);
            for (m, key) in reply.mangas.iter().zip(keys) {
                let raw = preloaded.get(&key).cloned();
                if let Some((_, raw)) = merge_series_indexed(series, &mut index, m, raw, &reply.sources, true, &categories) {
                    to_save.push((key.0, key.1, raw));
                    taken += 1;
                }
            }
        });
        (taken, to_save)
    }
}
