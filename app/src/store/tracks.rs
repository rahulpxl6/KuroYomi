//! External tracker sign-ins, local track entries, durable offline mutation queue,
//! and parallel two-way remote progress pulls with conflict checks.

use super::*;
use crate::track::{PushOpts, TrackErrKind};

fn is_unauth_error(msg: &str) -> bool {
    let low = msg.to_ascii_lowercase();
    low.contains("http 401")
        || low.contains("401 unauthor")
        || low.contains("unauthor")
        || low.contains("expired")
        || low.contains("invalid token")
}

impl Store {
    pub fn login(&self, tracker: i64) -> Option<&crate::track::Login> {
        self.data.trackers.get(&tracker)
    }

    pub fn has_unauthorized_track(&self, tracker: i64) -> bool {
        self.pending_tracks
            .iter()
            .any(|m| m.tracker == tracker && is_unauth_error(&m.last_error))
    }

    /// Per-tracker summary of queued offline mutations: `(tracker_id, count, is_unauth, last_error)`.
    pub fn pending_track_summary(&self) -> Vec<(i64, usize, bool, String)> {
        let mut out: Vec<(i64, usize, bool, String)> = Vec::new();
        for m in &self.pending_tracks {
            let unauth = is_unauth_error(&m.last_error);
            if let Some(entry) = out.iter_mut().find(|(t, _, _, _)| *t == m.tracker) {
                entry.1 += 1;
                entry.2 |= unauth;
                if entry.3.is_empty() && !m.last_error.is_empty() {
                    entry.3 = m.last_error.clone();
                }
            } else {
                out.push((m.tracker, 1, unauth, m.last_error.clone()));
            }
        }
        out
    }

    pub fn retry_pending_tracker(&mut self, tracker: i64, cx: &mut Context<Self>) {
        let mut touched = false;
        for m in &mut self.pending_tracks {
            if m.tracker == tracker {
                m.next_attempt_at = 0;
                touched = true;
            }
        }
        if touched {
            self.db.reset_pending_track_backoff(tracker);
            self.flush_track_queue(cx);
            cx.notify();
        }
    }

    pub fn discard_pending_tracker(&mut self, tracker: i64, cx: &mut Context<Self>) {
        let removed: Vec<(i64, i64, i64)> = self
            .pending_tracks
            .iter()
            .filter(|m| m.tracker == tracker)
            .map(|m| (m.tracker, m.media_id, m.updated_at))
            .collect();
        if removed.is_empty() {
            return;
        }
        self.pending_tracks.retain(|m| m.tracker != tracker);
        for (t, mid, seq) in removed {
            let entry = self.last_ok_track_seq.entry((t, mid)).or_insert(0);
            if seq > *entry {
                *entry = seq;
            }
            self.db.remove_pending_track(t, mid, seq);
        }
        cx.notify();
    }

    pub fn has_pending_track(&self, tracker: i64, media_id: i64) -> bool {
        self.pending_tracks
            .iter()
            .any(|m| m.tracker == tracker && m.media_id == media_id)
    }

    pub fn has_due_track_mutations(&self, now: i64) -> bool {
        self.pending_tracks.iter().any(|m| {
            m.next_attempt_at <= now && self.login(m.tracker).is_some()
        })
    }

    fn next_track_queue_seq(&mut self) -> i64 {
        let now = now_ms();
        let next = now.max(self.last_track_queue_seq.saturating_add(1));
        self.last_track_queue_seq = next;
        next
    }

    fn queue_track_mutation(
        &mut self,
        key: &(String, String),
        t: Track,
        dirty_flags: u32,
        seq: i64,
        err: &crate::track::TrackErr,
    ) {
        let now = now_ms();
        let (tracker, media_id) = (t.tracker, t.media_id);
        let msg = crate::net::redact_log(&err.message);
        let is_unauth = err.kind == TrackErrKind::Unauthorized;
        if seq <= self.last_ok_track_seq.get(&(tracker, media_id)).copied().unwrap_or(0) {
            return;
        }
        if !self.get(&key.0, &key.1).is_some_and(|s| {
            s.tracks
                .iter()
                .any(|x| x.tracker == tracker && x.media_id == media_id)
        }) {
            return;
        }
        let existing_idx = self
            .pending_tracks
            .iter()
            .position(|m| m.tracker == tracker && m.media_id == media_id);
        let (attempts, merged_flags) = if let Some(ix) = existing_idx {
            let prev = &self.pending_tracks[ix];
            if seq < prev.updated_at {
                // Newer mutation already queued; union dirty flags and preserve any newly assigned library_id.
                let mut updated = PendingTrackMutation {
                    dirty_flags: prev.dirty_flags | dirty_flags,
                    ..prev.clone()
                };
                if updated.track.library_id == 0 && t.library_id > 0 {
                    updated.track.library_id = t.library_id;
                }
                self.pending_tracks[ix] = updated.clone();
                self.db.upsert_pending_track(updated);
                return;
            }
            (prev.attempts.saturating_add(1), prev.dirty_flags | dirty_flags)
        } else {
            (1, dirty_flags)
        };
        let delay_ms = if is_unauth {
            60 * 60_000u64
        } else {
            crate::track::queue_backoff_ms(attempts.saturating_sub(1), err.retry_after_ms)
        };
        let row = PendingTrackMutation {
            tracker,
            media_id,
            series_source: key.0.clone(),
            series_url: key.1.clone(),
            track: t,
            dirty_flags: merged_flags,
            attempts,
            next_attempt_at: now.saturating_add(delay_ms as i64),
            last_error: msg,
            updated_at: seq,
        };
        if let Some(ix) = existing_idx {
            self.pending_tracks[ix] = row.clone();
        } else {
            self.pending_tracks.push(row.clone());
        }
        self.db.upsert_pending_track(row);
    }

    fn clear_pending_track_up_to(&mut self, tracker: i64, media_id: i64, max_seq: i64) {
        let entry = self.last_ok_track_seq.entry((tracker, media_id)).or_insert(0);
        if max_seq > *entry {
            *entry = max_seq;
        }
        let before = self.pending_tracks.len();
        self.pending_tracks
            .retain(|m| !(m.tracker == tracker && m.media_id == media_id && m.updated_at <= max_seq));
        if self.pending_tracks.len() != before {
            self.db.remove_pending_track(tracker, media_id, max_seq);
        }
    }

    fn clear_pending_for_series_tracker(&mut self, key: &(String, String), tracker: i64) {
        let removed: Vec<(i64, i64, i64)> = self
            .pending_tracks
            .iter()
            .filter(|m| m.tracker == tracker && m.series_source == key.0 && m.series_url == key.1)
            .map(|m| (m.tracker, m.media_id, m.updated_at))
            .collect();
        if removed.is_empty() {
            return;
        }
        self.pending_tracks
            .retain(|m| !(m.tracker == tracker && m.series_source == key.0 && m.series_url == key.1));
        for (t, mid, seq) in removed {
            let entry = self.last_ok_track_seq.entry((t, mid)).or_insert(0);
            if seq > *entry {
                *entry = seq;
            }
            self.db.remove_pending_track(t, mid, seq);
        }
    }

    /// Updates persisted OAuth tokens silently (without resetting retry backoff or re-triggering queue flush).
    /// Refuses to resurrect a signed-out session or overwrite a switched account.
    pub fn update_login_tokens(
        &mut self,
        tracker: i64,
        login: crate::track::Login,
        cx: &mut Context<Self>,
    ) {
        let Some(cur) = self.data.trackers.get(&tracker) else { return };
        if cur == &login
            || (cur.user_id != 0 && login.user_id != 0 && cur.user_id != login.user_id)
            || (!cur.user.is_empty() && !login.user.is_empty() && cur.user != login.user)
        {
            return;
        }
        self.data.trackers.insert(tracker, login);
        self.save_meta(cx);
        cx.notify();
    }

    pub fn set_login(
        &mut self,
        tracker: i64,
        login: Option<crate::track::Login>,
        cx: &mut Context<Self>,
    ) {
        let signed_in_now = login.is_some();
        crate::track::clear_refresh_cache(tracker);
        match login {
            Some(l) => self.data.trackers.insert(tracker, l),
            None => self.data.trackers.remove(&tracker),
        };
        if signed_in_now {
            let mut touched = false;
            for m in &mut self.pending_tracks {
                if m.tracker == tracker {
                    m.attempts = 0;
                    m.next_attempt_at = 0;
                    touched = true;
                }
            }
            if touched {
                self.db.reset_pending_track_backoff(tracker);
                self.flush_track_queue(cx);
            }
        }
        self.save_meta(cx);
        cx.notify();
    }

    fn patch_library_id(
        &mut self,
        key: &(String, String),
        tracker: i64,
        media_id: i64,
        library_id: i64,
        cx: &mut Context<Self>,
    ) {
        if library_id <= 0 {
            return;
        }
        if let Some(cur) = self.get(&key.0, &key.1).and_then(|s| {
            s.tracks
                .iter()
                .find(|x| x.tracker == tracker && x.media_id == media_id)
                .cloned()
        }) && cur.library_id == 0
        {
            let mut patched = cur;
            patched.library_id = library_id;
            self.put_track(key, patched, cx);
        }
        if let Some(m) = self
            .pending_tracks
            .iter_mut()
            .find(|m| m.tracker == tracker && m.media_id == media_id && m.track.library_id == 0)
        {
            m.track.library_id = library_id;
            self.db.upsert_pending_track(m.clone());
        }
    }

    /// Saves a track and sends it with default dirty flags, refreshing the sign-in or queueing on offline/429 errors.
    pub fn push_track(&mut self, key: (String, String), t: Track, cx: &mut Context<Self>) {
        self.push_track_opts(key, t, PushOpts::default(), cx);
    }

    /// Saves a track and sends it with explicit dirty flags (`score_dirty`, `private_dirty`, etc.).
    pub fn push_track_opts(
        &mut self,
        key: (String, String),
        t: Track,
        opts: PushOpts,
        cx: &mut Context<Self>,
    ) {
        let Some(login) = self.login(t.tracker).cloned() else { return };
        // Union any already-queued dirty flags so a succeeding chapter push never drops an earlier offline rating-clear or privacy toggle.
        let pending_bits = self
            .pending_tracks
            .iter()
            .find(|m| m.tracker == t.tracker && m.media_id == t.media_id)
            .map_or(0, |m| m.dirty_flags);
        let opts = PushOpts::from_bits(opts.to_bits() | pending_bits);
        let initial_library_id = t.library_id;
        let seq = self.next_track_queue_seq();
        let dirty_flags = opts.to_bits();
        self.put_track(&key, t.clone(), cx);
        cx.spawn(async move |this, cx| {
            let tracker = t.tracker;
            let (fresh, returned, result) = cx
                .background_executor()
                .spawn(async move { crate::track::signed_in_push(tracker, login, t, opts) })
                .await;
            let _ = this.update(cx, |store, cx| {
                if let Some(l) = fresh {
                    store.update_login_tokens(tracker, l, cx);
                }
                match result {
                    Ok(()) => {
                        let media_id = returned.media_id;
                        // Only apply returned library_id/track if no newer local edit superseded this push.
                        if store.get(&key.0, &key.1).is_some_and(|s| {
                            s.tracks
                                .iter()
                                .any(|x| x.tracker == tracker && x.media_id == media_id)
                        }) {
                            let apply = !store
                                .pending_tracks
                                .iter()
                                .any(|m| m.tracker == tracker && m.media_id == media_id && m.updated_at > seq);
                            if apply {
                                store.put_track(&key, returned, cx);
                            } else if initial_library_id == 0 && returned.library_id > 0 {
                                store.patch_library_id(&key, tracker, media_id, returned.library_id, cx);
                            }
                        }
                        store.clear_pending_track_up_to(tracker, media_id, seq);
                        store.track_error = None;
                        if store.has_due_track_mutations(now_ms()) {
                            store.flush_track_queue(cx);
                        }
                        cx.notify();
                    }
                    Err(e) => {
                        // Persist newly assigned library_id (e.g. Kitsu create succeeded before update failed).
                        if initial_library_id == 0 && returned.library_id > 0 {
                            store.patch_library_id(&key, tracker, returned.media_id, returned.library_id, cx);
                        }
                        let safe_msg = crate::net::redact_log(&e.message);
                        tracing::warn!(target: "track", "{}: {safe_msg}", crate::track::name(tracker));
                        if e.should_queue() {
                            store.queue_track_mutation(&key, returned, dirty_flags, seq, &e);
                        }
                        store.track_error = Some(format!("{}: {safe_msg}", crate::track::name(tracker)));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Flushes due durable offline tracker mutations sequentially in the background with rate-limit backoff.
    pub fn flush_track_queue(&mut self, cx: &mut Context<Self>) {
        if self.flushing_tracks {
            return;
        }
        let now = now_ms();
        let due: Vec<(PendingTrackMutation, crate::track::Login)> = self
            .pending_tracks
            .iter()
            .filter(|m| m.next_attempt_at <= now)
            .filter_map(|m| self.login(m.tracker).cloned().map(|l| (m.clone(), l)))
            .collect();
        if due.is_empty() {
            return;
        }
        self.flushing_tracks = true;
        cx.spawn(async move |this, cx| {
            let mut outcomes = Vec::with_capacity(due.len());
            for (item, login) in due {
                let opts = PushOpts::from_bits(item.dirty_flags);
                let tracker = item.tracker;
                let sent_seq = item.updated_at;
                let initial_lib_id = item.track.library_id;
                let (fresh, returned, res) = cx
                    .background_executor()
                    .spawn(async move {
                        crate::track::signed_in_push(tracker, login, item.track, opts)
                    })
                    .await;
                outcomes.push((item.series_source, item.series_url, tracker, item.media_id, item.dirty_flags, sent_seq, initial_lib_id, fresh, returned, res));
            }
            let _ = this.update(cx, |store, cx| {
                store.flushing_tracks = false;
                let any_outcomes = !outcomes.is_empty();
                for (src, url, tracker, media_id, dirty_flags, sent_seq, initial_lib_id, fresh, returned, res) in outcomes {
                    if let Some(l) = fresh {
                        store.update_login_tokens(tracker, l, cx);
                    }
                    let key = (src, url);
                    // Persist newly created library_id even when a retry's follow-up update fails.
                    if initial_lib_id == 0 && returned.library_id > 0 {
                        store.patch_library_id(&key, tracker, media_id, returned.library_id, cx);
                    }
                    match res {
                        Ok(()) => {
                            store.clear_pending_track_up_to(tracker, media_id, sent_seq);
                        }
                        Err(e) if e.should_queue() => {
                            store.queue_track_mutation(&key, returned, dirty_flags, sent_seq, &e);
                        }
                        Err(e) => {
                            let safe_msg = crate::net::redact_log(&e.message);
                            tracing::warn!(target: "track", "Dropping permanent queued error for {}: {safe_msg}", crate::track::name(tracker));
                            store.clear_pending_track_up_to(tracker, media_id, sent_seq);
                            store.track_error = Some(format!("{}: {safe_msg}", crate::track::name(tracker)));
                        }
                    }
                }
                if any_outcomes {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Replaces or adds a series' entry for that tracker, or removes it when `t.media_id` is 0.
    pub fn put_track(&mut self, key: &(String, String), t: Track, cx: &mut Context<Self>) {
        if t.media_id == 0 {
            self.clear_pending_for_series_tracker(key, t.tracker);
        }
        let Some(ix) = self.index_position(&key.0, &key.1) else {
            return;
        };
        let s = Arc::make_mut(&mut self.data.series[ix]);
        s.tracks.retain(|x| x.tracker != t.tracker);
        if t.media_id != 0 {
            s.tracks.push(t);
        }
        let merged_keys = self.merged_target_keys();
        if !Self::keep_series(&self.data.series[ix], &merged_keys) {
            self.data.series.remove(ix);
            self.series_dirty_all = true;
        } else {
            self.dirty_series_keys.insert(key.clone());
        }
        self.invalidate_indices();
        self.bump_library_gen();
        self.save_soon(cx);
        cx.notify();
    }

    /// Pulls latest remote progress for every linked tracker on a series in parallel,
    /// skipping any entry with a pending offline mutation or concurrent local edit.
    pub fn sync_tracks_from_remote(&mut self, source: &str, url: &str, cx: &mut Context<Self>) {
        if !self.data.prefs.track_two_way_sync {
            return;
        }
        let Some(tracks) = self.get(source, url).map(|s| s.tracks.clone()) else { return };
        let jobs: Vec<(Track, crate::track::Login)> = tracks
            .into_iter()
            .filter_map(|t| {
                if self.has_pending_track(t.tracker, t.media_id) {
                    return None;
                }
                self.login(t.tracker).cloned().map(|l| (t, l))
            })
            .collect();
        if jobs.is_empty() {
            return;
        }
        let key = (source.to_owned(), url.to_owned());
        cx.spawn(async move |this, cx| {
            let results = cx
                .background_executor()
                .spawn(async move {
                    std::thread::scope(|scope| {
                        let handles: Vec<_> = jobs
                            .into_iter()
                            .map(|(initial, login)| {
                                scope.spawn(move || {
                                    let tracker = initial.tracker;
                                    let mut fetched = initial.clone();
                                    let (fresh, res) = crate::track::signed_in(tracker, login, |l| {
                                        let found = crate::track::fetch_progress(l, &mut fetched)?;
                                        Ok(found.map(|()| fetched.clone()))
                                    });
                                    (tracker, initial, fresh, res)
                                })
                            })
                            .collect();
                        handles
                            .into_iter()
                            .filter_map(|h| match h.join() {
                                Ok(v) => Some(v),
                                Err(_) => {
                                    tracing::warn!(target: "track", "tracker sync worker panicked");
                                    None
                                }
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                for (tracker, initial, fresh, res) in results {
                    if let Some(l) = fresh {
                        store.update_login_tokens(tracker, l, cx);
                    }
                    if let Ok(Some(remote)) = res {
                        let current = store
                            .get(&key.0, &key.1)
                            .and_then(|s| s.tracks.iter().find(|x| x.tracker == tracker));
                        let pending = store.has_pending_track(tracker, initial.media_id);
                        if crate::track::should_apply_remote_track(&initial, current, pending) {
                            store.put_track(&key, remote, cx);
                        }
                    }
                }
                store.sync_tracks_to_local(&key.0, &key.1, cx);
            });
        })
        .detach();
    }
}
