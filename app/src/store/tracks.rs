//! External tracker sign-ins, local track entries, and two-way remote progress pulls.

use super::*;

impl Store {
    pub fn login(&self, tracker: i64) -> Option<&crate::track::Login> {
        self.data.trackers.get(&tracker)
    }

    pub fn set_login(
        &mut self,
        tracker: i64,
        login: Option<crate::track::Login>,
        cx: &mut Context<Self>,
    ) {
        match login {
            Some(l) => self.data.trackers.insert(tracker, l),
            None => self.data.trackers.remove(&tracker),
        };
        self.save_meta(cx);
        cx.notify();
    }

    /// Saves a track and sends it, refreshing the sign-in first if needed.
    pub fn push_track(&mut self, key: (String, String), mut t: Track, cx: &mut Context<Self>) {
        let Some(login) = self.login(t.tracker).cloned() else { return };
        self.put_track(&key, t.clone(), cx);
        cx.spawn(async move |this, cx| {
            let tracker = t.tracker;
            let (fresh, result) = cx
                .background_executor()
                .spawn(async move {
                    crate::track::signed_in(tracker, login, move |l| {
                        crate::track::push(l, &mut t)?;
                        Ok(t)
                    })
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                if let Some(l) = fresh {
                    store.set_login(tracker, Some(l), cx);
                }
                match result {
                    Ok(t) => {
                        store.put_track(&key, t, cx);
                        store.track_error = None;
                    }
                    Err(e) => {
                        let e = crate::webdav::redact_log(&e);
                        tracing::warn!(target: "track", "{}: {e}", crate::track::name(tracker));
                        store.track_error = Some(format!("{}: {e}", crate::track::name(tracker)));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Replaces or adds a series' entry for that tracker, or removes it when `t.media_id` is 0.
    pub fn put_track(&mut self, key: &(String, String), t: Track, cx: &mut Context<Self>) {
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


    /// Pulls latest remote progress for every linked tracker on a series, then marks local chapters read if two-way sync is enabled.
    pub fn sync_tracks_from_remote(&mut self, source: &str, url: &str, cx: &mut Context<Self>) {
        if !self.data.prefs.track_two_way_sync {
            return;
        }
        let Some(tracks) = self.get(source, url).map(|s| s.tracks.clone()) else { return };
        let jobs: Vec<(Track, crate::track::Login)> = tracks
            .into_iter()
            .filter_map(|t| self.login(t.tracker).cloned().map(|l| (t, l)))
            .collect();
        if jobs.is_empty() {
            return;
        }
        let key = (source.to_owned(), url.to_owned());
        cx.spawn(async move |this, cx| {
            let mut updated_tracks = Vec::new();
            let mut fresh_logins = Vec::new();
            for (mut t, login) in jobs {
                let tracker = t.tracker;
                let (fresh, res) = cx
                    .background_executor()
                    .spawn(async move {
                        crate::track::signed_in(tracker, login, move |l| {
                            let found = crate::track::fetch_progress(l, &mut t)?;
                            Ok(found.map(|()| t))
                        })
                    })
                    .await;
                if let Some(l) = fresh {
                    fresh_logins.push((tracker, l));
                }
                if let Ok(Some(remote)) = res {
                    updated_tracks.push(remote);
                }
            }
            let _ = this.update(cx, |store, cx| {
                for (tracker, l) in fresh_logins {
                    store.set_login(tracker, Some(l), cx);
                }
                for t in updated_tracks {
                    store.put_track(&key, t, cx);
                }
                store.sync_tracks_to_local(&key.0, &key.1, cx);
            });
        })
        .detach();
    }

}
