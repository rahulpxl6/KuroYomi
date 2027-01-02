//! The tracking drawer: find a series on a tracker, then edit status, decimal chapters, score,
//! dates, privacy, rereads, personal notes, and remote removal with full `#21 D` Design Studio parity.

use crate::covers::{Covers, Fetch, cover};
use crate::design::{self, Variant};
use crate::images::ImageCache;
use crate::input::{InputEvent, TextInput};
use crate::store::{Store, Track};
use crate::track::{self, Found, TrackExtra, TrackExtraPatch};
use crate::{theme, u, ui};
use gpui::{
    AnyElement, AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window, div, prelude::FluentBuilder, rgb,
};
use std::collections::{HashMap, HashSet};

pub enum TrackingEvent {
    Close,
    OpenSettings,
}

/// Formats a UTC epoch-ms tracker date respecting `prefs.date_format` (`""` uses short `Jan 26` / `Jan 26 '25`).
fn short_date_label_fmt(ms: i64, date_fmt: &str) -> String {
    if ms <= 0 {
        return String::new();
    }
    if !date_fmt.is_empty() {
        return crate::time::format_date_utc(ms, date_fmt);
    }
    let ymd = crate::time::ymd_utc(ms);
    let mut parts = ymd.split('-');
    let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next()) else {
        return ymd;
    };
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mon = m.parse::<usize>().ok().and_then(|i| MONTHS.get(i.saturating_sub(1))).copied().unwrap_or(m);
    let day = d.trim_start_matches('0');
    let day = if day.is_empty() { d } else { day };
    let now_y = crate::time::ymd_utc(crate::store::now_ms());
    if now_y.starts_with(y) {
        format!("{mon} {day}")
    } else {
        let short_y = y.get(2..).unwrap_or(y);
        format!("{mon} {day} '{short_y}")
    }
}

#[cfg(test)]
fn short_date_label(ms: i64) -> String {
    short_date_label_fmt(ms, "")
}

/// Builds the concise inline metadata summary shown on `#21 D` (`Jan 26 · Reread 1× · Note`).
fn metadata_summary_fmt(t: &Track, extra: Option<&TrackExtra>, include_note_preview: bool, date_fmt: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    if track::caps(t.tracker).dates {
        if t.started > 0 && t.finished > 0 {
            parts.push(format!("{}–{}", short_date_label_fmt(t.started, date_fmt), short_date_label_fmt(t.finished, date_fmt)));
        } else if t.started > 0 {
            parts.push(short_date_label_fmt(t.started, date_fmt));
        } else if t.finished > 0 {
            parts.push(format!("Done {}", short_date_label_fmt(t.finished, date_fmt)));
        }
    }
    if let Some(rr) = extra.and_then(|e| e.rereads).filter(|&n| n > 0) {
        parts.push(format!("Reread {rr}×"));
    }
    if let Some(note) = extra.and_then(|e| e.notes.as_deref()).map(str::trim).filter(|s| !s.is_empty()) {
        if include_note_preview {
            let preview: String = note.chars().take(28).collect();
            let ell = if note.chars().count() > 28 { "…" } else { "" };
            parts.push(format!("\"{preview}{ell}\""));
        } else {
            parts.push("Note".into());
        }
    }
    parts.join(" · ")
}

#[cfg(test)]
fn metadata_summary(t: &Track, extra: Option<&TrackExtra>, include_note_preview: bool) -> String {
    metadata_summary_fmt(t, extra, include_note_preview, "")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TrackerPopover {
    Status,
    Score,
}

pub struct Tracking {
    store: Entity<Store>,
    /// The series' source id and url.
    key: (String, String),
    title: String,
    query: Entity<TextInput>,
    chapters: HashMap<i64, (Entity<TextInput>, String)>,
    scores: HashMap<i64, (Entity<TextInput>, String)>,
    started_inputs: HashMap<i64, (Entity<TextInput>, String)>,
    finished_inputs: HashMap<i64, (Entity<TextInput>, String)>,
    note_inputs: HashMap<i64, (Entity<TextInput>, String)>,
    extras: HashMap<i64, TrackExtra>,
    extras_fetched: HashSet<i64>,
    reread_gen: HashMap<i64, u64>,
    note_gen: HashMap<i64, u64>,
    expanded: HashSet<i64>,
    editing_chapter: Option<i64>,
    confirm_delete: Option<i64>,
    confirm_delete_task: Option<gpui::Task<()>>,
    confirm_unlink: Option<i64>,
    confirm_unlink_task: Option<gpui::Task<()>>,
    open_popover: Option<(i64, TrackerPopover)>,
    deleting: Option<i64>,
    delete_gen: u64,
    signed_out_expanded: bool,
    tracker_errors: HashMap<i64, String>,
    /// The tracker being searched, and what it found.
    searching: Option<i64>,
    search_query: String,
    search_page: u32,
    search_cursor: Option<String>,
    search_has_next: bool,
    search_loading: bool,
    search_gen: u64,
    results: Vec<Found>,
    cache: Entity<ImageCache>,
    covers: Covers,
    status: SharedString,
    scroll: gpui::ScrollHandle,
    _subs: Vec<Subscription>,
}

impl EventEmitter<TrackingEvent> for Tracking {}

impl Tracking {
    pub fn new(store: Entity<Store>, cache: Entity<ImageCache>, key: (String, String), title: String, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| {
            let mut i = TextInput::new("Search by title or id:12345", cx);
            i.text = title.clone();
            i
        });
        let subs = vec![
            cx.observe(&store, |this, _, cx| {
                this.sync_all_boxes(cx);
                cx.notify();
            }),
            cx.subscribe(&query, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Submit)
                    && let Some(t) = this.searching
                {
                    this.search(t, cx)
                }
            }),
        ];
        store.update(cx, |s, _| s.track_error = None);
        // Sync each configurable tracker's rating scale from the user's account in the background.
        for tracker in [track::ANILIST, track::KITSU, track::MANGABAKA] {
            let Some(login) = store.read(cx).login(tracker).cloned() else { continue };
            cx.spawn(async move |this, cx| {
                let (fresh, format) = cx
                    .background_executor()
                    .spawn(async move { track::signed_in(tracker, login, |l| track::fetch_score_format(tracker, l)) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.store.update(cx, |s, cx| {
                        let Some(mut current) = s.login(tracker).cloned() else { return };
                        if let Some(fresh) = fresh {
                            current.access = fresh.access;
                            current.refresh = fresh.refresh;
                            current.expires = fresh.expires;
                        }
                        if let Ok(format) = format
                            && !format.is_empty()
                        {
                            current.score_format = format;
                        }
                        if s.login(tracker) != Some(&current) {
                            s.update_login_tokens(tracker, current, cx);
                        }
                    });
                });
            })
            .detach();
        }
        let mut this = Tracking {
            scroll: Default::default(),
            store,
            key,
            title,
            query,
            chapters: HashMap::new(),
            scores: HashMap::new(),
            started_inputs: HashMap::new(),
            finished_inputs: HashMap::new(),
            note_inputs: HashMap::new(),
            extras: HashMap::new(),
            extras_fetched: HashSet::new(),
            reread_gen: HashMap::new(),
            note_gen: HashMap::new(),
            expanded: HashSet::new(),
            editing_chapter: None,
            confirm_delete: None,
            confirm_delete_task: None,
            confirm_unlink: None,
            confirm_unlink_task: None,
            open_popover: None,
            deleting: None,
            delete_gen: 0,
            signed_out_expanded: false,
            tracker_errors: HashMap::new(),
            searching: None,
            search_query: String::new(),
            search_page: 1,
            search_cursor: None,
            search_has_next: false,
            search_loading: false,
            search_gen: 0,
            results: vec![],
            cache,
            covers: Covers::default(),
            status: "".into(),
            _subs: subs,
        };
        this.sync_all_boxes(cx);
        for tracker in track::TRACKERS.into_iter().filter(|t| track::configured(*t)) {
            let c = track::caps(tracker);
            if (c.rereads || c.notes) && this.track(tracker, cx).is_some() {
                this.fetch_extra(tracker, false, cx);
            }
        }
        this
    }

    fn sync_all_boxes(&mut self, cx: &mut Context<Self>) {
        for tracker in track::TRACKERS.into_iter().filter(|t| track::configured(*t)) {
            if let Some(t) = self.track(tracker, cx) {
                let c = track::caps(tracker);
                self.sync_box(&t, cx);
                self.sync_score_box(&t, cx);
                if c.dates {
                    self.sync_date_box(tracker, true, t.started, cx);
                    self.sync_date_box(tracker, false, t.finished, cx);
                }
                if c.notes {
                    let note = self.extras.get(&tracker).and_then(|e| e.notes.as_deref()).unwrap_or("").to_string();
                    self.sync_note_box(tracker, &note, cx);
                }
            }
        }
    }

    fn set_tracker_error(&mut self, tracker: i64, msg: impl Into<String>) {
        self.tracker_errors.insert(tracker, msg.into());
    }

    fn clear_tracker_error(&mut self, tracker: i64) {
        self.tracker_errors.remove(&tracker);
    }

    fn unlink_local(&mut self, tracker: i64, cx: &mut Context<Self>) {
        let key = self.key.clone();
        self.store.update(cx, |s, cx| s.put_track(&key, Track { tracker, ..Track::default() }, cx));
        self.extras.remove(&tracker);
        self.extras_fetched.remove(&tracker);
        self.tracker_errors.remove(&tracker);
        self.delete_gen = self.delete_gen.wrapping_add(1);
        *self.reread_gen.entry(tracker).or_default() = self.reread_gen.get(&tracker).copied().unwrap_or(0).wrapping_add(1);
        *self.note_gen.entry(tracker).or_default() = self.note_gen.get(&tracker).copied().unwrap_or(0).wrapping_add(1);
        self.expanded.remove(&tracker);
        self.chapters.remove(&tracker);
        self.scores.remove(&tracker);
        self.note_inputs.remove(&tracker);
        self.started_inputs.remove(&tracker);
        self.finished_inputs.remove(&tracker);
        self.editing_chapter = None;
        self.confirm_delete = None;
        self.confirm_delete_task = None;
        self.confirm_unlink = None;
        self.confirm_unlink_task = None;
        self.open_popover = None;
        crate::sync::run(self.store.clone(), cx);
    }

    fn track(&self, tracker: i64, cx: &Context<Self>) -> Option<Track> {
        let s = self.store.read(cx).get(&self.key.0, &self.key.1)?;
        s.tracks.iter().find(|t| t.tracker == tracker).cloned()
    }

    fn search(&mut self, tracker: i64, cx: &mut Context<Self>) {
        let query = self.query.read(cx).text.trim().to_string();
        self.confirm_delete = None;
        self.confirm_delete_task = None;
        self.confirm_unlink = None;
        self.confirm_unlink_task = None;
        self.open_popover = None;
        self.editing_chapter = None;
        self.searching = Some(tracker);
        self.search_query = query.clone();
        self.search_page = 1;
        self.search_cursor = None;
        self.search_has_next = false;
        self.results.clear();
        if query.is_empty() {
            self.status = "Enter a title or id:12345 to search.".into();
            cx.notify();
            return;
        }
        self.run_search_page(tracker, 1, None, false, cx);
    }

    fn load_more_search(&mut self, tracker: i64, cx: &mut Context<Self>) {
        if self.search_loading || !self.search_has_next {
            return;
        }
        let next_page = self.search_page.saturating_add(1);
        let cursor = self.search_cursor.clone();
        self.run_search_page(tracker, next_page, cursor, true, cx);
    }

    fn run_search_page(
        &mut self,
        tracker: i64,
        page: u32,
        cursor: Option<String>,
        append: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(login) = self.store.read(cx).login(tracker).cloned() else { return };
        let query = self.search_query.clone();
        self.search_gen = self.search_gen.wrapping_add(1);
        let search_seq = self.search_gen;
        self.search_loading = true;
        self.status = if append { "Loading more…".into() } else { "Searching…".into() };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (fresh, result) = cx
                .background_executor()
                .spawn(async move {
                    track::signed_in(tracker, login, |l| {
                        track::search_page(tracker, l, &query, page, cursor.as_deref())
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(l) = fresh {
                    this.store.update(cx, |s, cx| s.update_login_tokens(tracker, l, cx));
                }
                if this.search_gen != search_seq || this.searching != Some(tracker) {
                    return;
                }
                this.search_loading = false;
                match result {
                    Ok(pg) => {
                        this.search_page = page;
                        this.search_cursor = pg.next_cursor;
                        this.search_has_next = pg.has_next;
                        if append {
                            for item in pg.items {
                                if !this.results.iter().any(|existing| existing.id == item.id) {
                                    this.results.push(item);
                                }
                            }
                            this.status = "".into();
                        } else {
                            this.status = if pg.items.is_empty() { "Nothing found. Try another title.".into() } else { "".into() };
                            this.results = pg.items;
                        }
                    }
                    Err(e) => this.status = e.message.into(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn bind(&mut self, tracker: i64, found: Found, cx: &mut Context<Self>) {
        let Some(login) = self.store.read(cx).login(tracker).cloned() else { return };
        let read = self.store.read(cx).get(&self.key.0, &self.key.1).map_or(0., |s| s.read_number());
        self.status = "Adding…".into();
        cx.notify();
        let key = self.key.clone();
        cx.spawn(async move |this, cx| {
            let (fresh, partial, result) = cx
                .background_executor()
                .spawn(async move { track::signed_in_bind(tracker, login, &found, read) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(l) = fresh {
                    this.store.update(cx, |s, cx| s.update_login_tokens(tracker, l, cx));
                }
                match result {
                    Ok(t) => {
                        this.store.update(cx, |s, cx| s.put_track(&key, t, cx));
                        this.extras.remove(&tracker);
                        this.extras_fetched.remove(&tracker);
                        *this.reread_gen.entry(tracker).or_default() = this.reread_gen.get(&tracker).copied().unwrap_or(0).wrapping_add(1);
                        *this.note_gen.entry(tracker).or_default() = this.note_gen.get(&tracker).copied().unwrap_or(0).wrapping_add(1);
                        this.chapters.remove(&tracker);
                        this.scores.remove(&tracker);
                        this.note_inputs.remove(&tracker);
                        this.started_inputs.remove(&tracker);
                        this.finished_inputs.remove(&tracker);
                        this.editing_chapter = None;
                        this.confirm_delete = None;
                        this.confirm_unlink = None;
                        this.confirm_unlink_task = None;
                        this.delete_gen = this.delete_gen.wrapping_add(1);
                        this.tracker_errors.remove(&tracker);
                        this.searching = None;
                        this.search_has_next = false;
                        this.search_cursor = None;
                        this.search_loading = false;
                        this.search_gen = this.search_gen.wrapping_add(1);
                        this.results.clear();
                        this.status = "".into();
                        this.sync_all_boxes(cx);
                        let c = track::caps(tracker);
                        if c.rereads || c.notes {
                            this.fetch_extra(tracker, false, cx);
                        }
                        crate::sync::run(this.store.clone(), cx);
                    }
                    Err(e) => {
                        if let Some(p) = partial {
                            this.store.update(cx, |s, cx| s.put_track(&key, p, cx));
                        }
                        this.status = e.message.into();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Edits a linked entry here and on the site.
    fn change(&mut self, t: Track, opts: track::PushOpts, f: impl FnOnce(&mut Track), cx: &mut Context<Self>) {
        let mut t = self.track(t.tracker, cx).unwrap_or(t);
        f(&mut t);
        let key = self.key.clone();
        self.store.update(cx, |s, cx| s.push_track_opts(key, t, opts, cx));
        crate::sync::run(self.store.clone(), cx);
    }

    fn fetch_extra(&mut self, tracker: i64, announce: bool, cx: &mut Context<Self>) {
        let (Some(initial), Some(login)) = (self.track(tracker, cx), self.store.read(cx).login(tracker).cloned()) else { return };
        if self.store.read(cx).has_pending_track(tracker, initial.media_id) {
            return;
        }
        if self.extras_fetched.contains(&tracker) && !announce {
            return;
        }
        let rr_seq = self.reread_gen.get(&tracker).copied().unwrap_or(0);
        let note_seq = self.note_gen.get(&tracker).copied().unwrap_or(0);
        let key = self.key.clone();
        cx.spawn(async move |this, cx| {
            let (fresh, remote, result) = cx
                .background_executor()
                .spawn(async move { track::signed_in_fetch_extra(tracker, login, initial) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(l) = fresh {
                    this.store.update(cx, |s, cx| s.update_login_tokens(tracker, l, cx));
                }
                if let Ok(Some(ex)) = result {
                    this.extras_fetched.insert(tracker);
                    let cur_media = this.track(tracker, cx).map(|t| t.media_id);
                    if cur_media == Some(remote.media_id) {
                        let slot = this.extras.entry(tracker).or_default();
                        if this.reread_gen.get(&tracker).copied().unwrap_or(0) == rr_seq {
                            slot.rereads = ex.rereads;
                        }
                        if this.note_gen.get(&tracker).copied().unwrap_or(0) == note_seq {
                            slot.notes = ex.notes;
                        }
                        this.store.update(cx, |s, cx| {
                            if let Some(cur) = s.get(&key.0, &key.1).and_then(|x| x.tracks.iter().find(|t| t.tracker == tracker))
                                && cur.total == 0
                                && remote.total > 0
                            {
                                let mut patched = cur.clone();
                                patched.total = remote.total;
                                s.put_track(&key, patched, cx);
                            }
                        });
                    }
                    this.sync_all_boxes(cx);
                    cx.notify();
                } else if announce
                    && let Err(e) = result
                {
                    this.set_tracker_error(tracker, e.message);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Pulls the latest remote progress + metadata for one linked tracker and optionally advances local read marks.
    fn refresh_tracker(&mut self, tracker: i64, cx: &mut Context<Self>) {
        let (Some(initial), Some(login)) = (self.track(tracker, cx), self.store.read(cx).login(tracker).cloned()) else { return };
        self.confirm_delete = None;
        self.editing_chapter = None;
        if self.store.read(cx).has_pending_track(tracker, initial.media_id) {
            self.status = format!("{} has unsent offline updates; retrying before refresh.", track::name(tracker)).into();
            self.store.update(cx, |s, cx| s.flush_track_queue(cx));
            cx.notify();
            return;
        }
        self.status = format!("Refreshing {}…", track::name(tracker)).into();
        cx.notify();
        let key = self.key.clone();
        let initial_snap = initial.clone();
        cx.spawn(async move |this, cx| {
            let (fresh, fetched, result) = cx
                .background_executor()
                .spawn(async move { track::signed_in_fetch_extra(tracker, login, initial) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(l) = fresh {
                    this.store.update(cx, |s, cx| s.update_login_tokens(tracker, l, cx));
                }
                match result {
                    Ok(Some(extra)) => {
                        let mut skipped = false;
                        this.store.update(cx, |s, cx| {
                            let current = s.get(&key.0, &key.1).and_then(|x| x.tracks.iter().find(|t| t.tracker == tracker));
                            let pending = s.has_pending_track(tracker, initial_snap.media_id);
                            if track::should_apply_remote_track(&initial_snap, current, pending) {
                                s.put_track(&key, fetched, cx);
                                if s.prefs().track_two_way_sync {
                                    s.sync_tracks_to_local(&key.0, &key.1, cx);
                                }
                            } else {
                                skipped = true;
                            }
                        });
                        if !skipped {
                            this.extras.insert(tracker, extra);
                            this.extras_fetched.insert(tracker);
                            this.clear_tracker_error(tracker);
                            this.sync_all_boxes(cx);
                        }
                        this.status = if skipped {
                            format!("Skipped {} refresh to keep newer local changes.", track::name(tracker)).into()
                        } else {
                            format!("Refreshed {}.", track::name(tracker)).into()
                        };
                    }
                    Ok(None) => {
                        this.set_tracker_error(tracker, format!("Not found on {} list.", track::name(tracker)));
                    }
                    Err(e) => {
                        this.set_tracker_error(tracker, e.message);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn delete_remote(&mut self, tracker: i64, cx: &mut Context<Self>) {
        let (Some(t), Some(login)) = (self.track(tracker, cx), self.store.read(cx).login(tracker).cloned()) else { return };
        let media_id = t.media_id;
        self.confirm_delete = None;
        self.confirm_delete_task = None;
        self.confirm_unlink = None;
        self.confirm_unlink_task = None;
        self.open_popover = None;
        self.deleting = Some(tracker);
        self.delete_gen = self.delete_gen.wrapping_add(1);
        let dgen = self.delete_gen;
        self.clear_tracker_error(tracker);
        self.status = format!("Removing from {}…", track::name(tracker)).into();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (fresh, result) = cx
                .background_executor()
                .spawn(async move { track::signed_in_delete(tracker, login, t) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.delete_gen != dgen {
                    return;
                }
                this.deleting = None;
                if let Some(l) = fresh {
                    this.store.update(cx, |s, cx| s.update_login_tokens(tracker, l, cx));
                }
                if this.track(tracker, cx).map(|cur| cur.media_id) != Some(media_id) {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(()) => {
                        this.unlink_local(tracker, cx);
                        this.status = format!("Removed from {}.", track::name(tracker)).into();
                    }
                    Err(e) => {
                        this.set_tracker_error(tracker, format!("Couldn't remove from {}: {}", track::name(tracker), e.message));
                        this.status = "".into();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn push_extra_patch(&mut self, tracker: i64, patch: TrackExtraPatch, ok_msg: Option<&'static str>, cx: &mut Context<Self>) {
        let (Some(t), Some(login)) = (self.track(tracker, cx), self.store.read(cx).login(tracker).cloned()) else { return };
        let prev_rereads = self.extras.get(&tracker).and_then(|e| e.rereads);
        let prev_notes = self.extras.get(&tracker).and_then(|e| e.notes.clone());
        let mut rr_seq = None;
        let mut note_seq = None;
        let entry = self.extras.entry(tracker).or_default();
        if let Some(rr) = patch.rereads {
            let next_seq = self.reread_gen.get(&tracker).copied().unwrap_or(0).wrapping_add(1);
            self.reread_gen.insert(tracker, next_seq);
            rr_seq = Some(next_seq);
            entry.rereads = Some(rr.max(0));
        }
        if let Some(ref note) = patch.notes {
            let next_seq = self.note_gen.get(&tracker).copied().unwrap_or(0).wrapping_add(1);
            self.note_gen.insert(tracker, next_seq);
            note_seq = Some(next_seq);
            entry.notes = Some(note.clone());
        }
        self.status = format!("Saving {} details…", track::name(tracker)).into();
        cx.notify();
        let key = self.key.clone();
        let patch_send = patch.clone();
        cx.spawn(async move |this, cx| {
            let (fresh, returned, res) = cx
                .background_executor()
                .spawn(async move { track::signed_in_push_extra(tracker, login, t, patch_send) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(l) = fresh {
                    this.store.update(cx, |s, cx| s.update_login_tokens(tracker, l, cx));
                }
                match res {
                    Ok(()) => {
                        if let Some(ref saved_note) = patch.notes
                            && note_seq.is_some_and(|s| this.note_gen.get(&tracker).copied().unwrap_or(0) == s)
                            && let Some(b) = this.note_inputs.get_mut(&tracker)
                        {
                            b.1 = saved_note.clone();
                        }
                        if returned.library_id > 0 {
                            this.store.update(cx, |s, cx| {
                                if let Some(mut cur) = s.get(&key.0, &key.1).and_then(|x| x.tracks.iter().find(|x| x.tracker == tracker && x.media_id == returned.media_id).cloned())
                                    && cur.library_id == 0
                                {
                                    cur.library_id = returned.library_id;
                                    s.put_track(&key, cur, cx);
                                }
                            });
                        }
                        if let Some(msg) = ok_msg {
                            this.status = msg.into();
                        } else {
                            this.status = "".into();
                        }
                    }
                    Err(e) => {
                        if this.track(tracker, cx).is_some_and(|cur| cur.media_id == returned.media_id) {
                            let slot = this.extras.entry(tracker).or_default();
                            if rr_seq.is_some_and(|s| this.reread_gen.get(&tracker).copied().unwrap_or(0) == s) {
                                slot.rereads = prev_rereads;
                            }
                            if note_seq.is_some_and(|s| this.note_gen.get(&tracker).copied().unwrap_or(0) == s) {
                                slot.notes = prev_notes;
                            }
                        }
                        this.set_tracker_error(tracker, e.message);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn sync_box(&mut self, t: &Track, cx: &mut Context<Self>) {
        let (tracker, text) = (t.tracker, track::format_chapter(t.last_read));
        if !self.chapters.contains_key(&tracker) {
            let input = cx.new(|cx| {
                let mut i = TextInput::new("0", cx);
                (i.icon, i.numeric, i.decimal, i.compact, i.text) = (false, false, true, true, text.clone());
                i
            });
            self._subs.push(cx.subscribe(&input, move |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Submit | InputEvent::Blur) {
                    this.commit_chapters(tracker, cx);
                    if matches!(ev, InputEvent::Submit) {
                        this.editing_chapter = None;
                    }
                }
            }));
            self.chapters.insert(tracker, (input, text.clone()));
        }
        let Some((input, synced)) = self.chapters.get_mut(&tracker) else { return };
        if !input.read(cx).is_composing() && input.read(cx).text == *synced && *synced != text {
            input.update(cx, |i, cx| i.set_text(text.clone(), cx));
            *synced = text;
        }
    }

    pub fn commit_all_inputs(&mut self, cx: &mut Context<Self>) {
        for tracker in self.chapters.keys().copied().collect::<Vec<_>>() {
            self.commit_chapters(tracker, cx);
        }
        for tracker in self.scores.keys().copied().collect::<Vec<_>>() {
            self.commit_score(tracker, cx);
        }
        for tracker in self.started_inputs.keys().copied().collect::<Vec<_>>() {
            self.commit_date(tracker, true, cx);
        }
        for tracker in self.finished_inputs.keys().copied().collect::<Vec<_>>() {
            self.commit_date(tracker, false, cx);
        }
        for tracker in self.note_inputs.keys().copied().collect::<Vec<_>>() {
            self.commit_note(tracker, cx);
        }
        self.editing_chapter = None;
    }

    fn commit_chapters(&mut self, tracker: i64, cx: &mut Context<Self>) {
        let (Some(t), Some(input)) = (self.track(tracker, cx), self.chapters.get(&tracker).map(|(i, _)| i.clone())) else { return };
        if self.chapters.get(&tracker).is_some_and(|(i, s)| i.read(cx).text == *s) {
            return;
        }
        let raw = input.read(cx).text.clone();
        let next = match track::parse_chapter(&raw) {
            Some(v) => v,
            None => {
                self.set_tracker_error(tracker, "Enter a valid chapter number (e.g. 48 or 48.5).");
                let restored = track::format_chapter(t.last_read);
                input.update(cx, |i, cx| i.set_text(restored.clone(), cx));
                if let Some(b) = self.chapters.get_mut(&tracker) {
                    b.1 = restored;
                }
                cx.notify();
                return;
            }
        };
        self.clear_tracker_error(tracker);
        if (next - t.last_read).abs() > 1e-4 {
            self.change(t, track::PushOpts::default(), |t| t.last_read = next, cx);
        }
        let text = track::format_chapter(next);
        input.update(cx, |i, cx| i.set_text(text.clone(), cx));
        if let Some(b) = self.chapters.get_mut(&tracker) {
            b.1 = text;
        }
        cx.notify();
    }

    fn score_scale(&self, tracker: i64, cx: &Context<Self>) -> track::ScoreScale {
        let format = self.store.read(cx).login(tracker).map(|l| l.score_format.as_str()).unwrap_or("");
        track::score_scale(tracker, format)
    }

    fn sync_score_box(&mut self, t: &Track, cx: &mut Context<Self>) {
        let scale = self.score_scale(t.tracker, cx);
        let track::ScoreScale::Range { decimals, .. } = scale else { return };
        let (tracker, text, decimal) = (t.tracker, scale.format_range(t.score), decimals > 0);
        if !self.scores.contains_key(&tracker) {
            let input = cx.new(|cx| {
                let mut i = TextInput::new("–", cx);
                (i.icon, i.numeric, i.decimal, i.compact, i.text) = (false, !decimal, decimal, true, text.clone());
                i
            });
            self._subs.push(cx.subscribe(&input, move |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Submit | InputEvent::Blur) {
                    this.commit_score(tracker, cx);
                }
            }));
            self.scores.insert(tracker, (input, text.clone()));
        }
        let Some((input, synced)) = self.scores.get_mut(&tracker) else { return };
        let needs_mode_update = input.read(cx).numeric != !decimal || input.read(cx).decimal != decimal;
        if needs_mode_update {
            input.update(cx, |i, _| {
                i.numeric = !decimal;
                i.decimal = decimal;
            });
        }
        if !input.read(cx).is_composing() && input.read(cx).text == *synced && *synced != text {
            input.update(cx, |i, cx| i.set_text(text.clone(), cx));
            *synced = text;
        }
    }

    fn commit_score(&mut self, tracker: i64, cx: &mut Context<Self>) {
        // An untouched box holds a rounded score, so committing it would change the real one.
        if self.scores.get(&tracker).is_some_and(|(i, synced)| i.read(cx).text == *synced) {
            return;
        }
        let (Some(t), Some(input)) = (self.track(tracker, cx), self.scores.get(&tracker).map(|(i, _)| i.clone())) else { return };
        let scale = self.score_scale(tracker, cx);
        let track::ScoreScale::Range { min, max, .. } = scale else {
            return;
        };
        let raw = input.read(cx).text.clone();
        let Some(score) = scale.parse_range(&raw) else {
            self.set_tracker_error(tracker, format!("Enter a valid score ({min}–{max}, or blank to clear)."));
            let restored = scale.format_range(t.score);
            input.update(cx, |i, cx| i.set_text(restored.clone(), cx));
            if let Some(b) = self.scores.get_mut(&tracker) {
                b.1 = restored;
            }
            cx.notify();
            return;
        };
        self.clear_tracker_error(tracker);
        if (score - t.score).abs() > 1e-4 {
            self.change(t, track::PushOpts { score_dirty: true, ..Default::default() }, |t| t.score = score, cx);
        }
        let text = scale.format_range(score);
        input.update(cx, |i, cx| i.set_text(text.clone(), cx));
        if let Some(b) = self.scores.get_mut(&tracker) {
            b.1 = text;
        }
        cx.notify();
    }

    fn sync_date_box(&mut self, tracker: i64, is_start: bool, ms: i64, cx: &mut Context<Self>) {
        let text = if ms > 0 { crate::time::ymd_utc(ms) } else { String::new() };
        let map = if is_start { &mut self.started_inputs } else { &mut self.finished_inputs };
        if let std::collections::hash_map::Entry::Vacant(e) = map.entry(tracker) {
            let input = cx.new(|cx| {
                let mut i = TextInput::new("YYYY-MM-DD", cx);
                (i.icon, i.compact, i.text) = (false, true, text.clone());
                i
            });
            self._subs.push(cx.subscribe(&input, move |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Submit | InputEvent::Blur) {
                    this.commit_date(tracker, is_start, cx);
                }
            }));
            e.insert((input, text.clone()));
        }
        let Some((input, synced)) = map.get_mut(&tracker) else { return };
        if !input.read(cx).is_composing() && input.read(cx).text == *synced && *synced != text {
            input.update(cx, |i, cx| i.set_text(text.clone(), cx));
            *synced = text;
        }
    }

    fn commit_date(&mut self, tracker: i64, is_start: bool, cx: &mut Context<Self>) {
        let map = if is_start { &self.started_inputs } else { &self.finished_inputs };
        if map.get(&tracker).is_some_and(|(i, synced)| i.read(cx).text == *synced) {
            return;
        }
        let (Some(t), Some(input)) = (self.track(tracker, cx), map.get(&tracker).map(|(i, _)| i.clone())) else { return };
        let prev = if is_start { t.started } else { t.finished };
        let restore_prev = |this: &mut Tracking, msg: String, cx: &mut Context<Tracking>| {
            this.set_tracker_error(tracker, msg);
            let restored = if prev > 0 { crate::time::ymd_utc(prev) } else { String::new() };
            input.update(cx, |i, cx| i.set_text(restored.clone(), cx));
            let map_mut = if is_start { &mut this.started_inputs } else { &mut this.finished_inputs };
            if let Some(b) = map_mut.get_mut(&tracker) {
                b.1 = restored;
            }
            cx.notify();
        };
        let raw = input.read(cx).text.clone();
        let Some(ms) = track::parse_date_input(&raw) else {
            return restore_prev(self, "Use YYYY-MM-DD for dates (leave empty to clear).".into(), cx);
        };
        let (chk_start, chk_finish) = if is_start { (ms, t.finished) } else { (t.started, ms) };
        if chk_start > 0 && chk_finish > 0 && chk_start > chk_finish {
            return restore_prev(self, "Start date must be on or before finish date.".into(), cx);
        }
        self.clear_tracker_error(tracker);
        if ms != prev {
            let opts = if is_start {
                track::PushOpts { started_dirty: true, ..Default::default() }
            } else {
                track::PushOpts { finished_dirty: true, ..Default::default() }
            };
            self.change(t, opts, |t| {
                if is_start {
                    t.started = ms;
                } else {
                    t.finished = ms;
                }
            }, cx);
        }
        let text = if ms > 0 { crate::time::ymd_utc(ms) } else { String::new() };
        input.update(cx, |i, cx| i.set_text(text.clone(), cx));
        let map_mut = if is_start { &mut self.started_inputs } else { &mut self.finished_inputs };
        if let Some(b) = map_mut.get_mut(&tracker) {
            b.1 = text;
        }
        cx.notify();
    }

    fn sync_note_box(&mut self, tracker: i64, note: &str, cx: &mut Context<Self>) {
        if !self.note_inputs.contains_key(&tracker) {
            let initial = note.to_string();
            let input = cx.new(|cx| {
                let mut i = TextInput::new("Personal note or comment…", cx);
                (i.icon, i.compact, i.text) = (false, true, initial.clone());
                i
            });
            self._subs.push(cx.subscribe(&input, move |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Submit | InputEvent::Blur) {
                    this.commit_note(tracker, cx);
                }
            }));
            self.note_inputs.insert(tracker, (input, initial));
        }
        let Some((input, synced)) = self.note_inputs.get_mut(&tracker) else { return };
        if !input.read(cx).is_composing() && input.read(cx).text == *synced && *synced != note {
            let next = note.to_string();
            input.update(cx, |i, cx| i.set_text(next.clone(), cx));
            *synced = next;
        }
    }

    fn commit_note(&mut self, tracker: i64, cx: &mut Context<Self>) {
        let Some((input, synced)) = self.note_inputs.get(&tracker).map(|(i, s)| (i.clone(), s.clone())) else {
            return;
        };
        let text = input.read(cx).text.clone();
        if text == synced {
            return;
        }
        self.save_note(tracker, cx);
    }

    fn save_note(&mut self, tracker: i64, cx: &mut Context<Self>) {
        let Some(input) = self.note_inputs.get(&tracker).map(|(i, _)| i.clone()) else { return };
        let text = input.read(cx).text.clone();
        if let Some((_, synced)) = self.note_inputs.get_mut(&tracker) {
            *synced = text.clone();
        }
        self.push_extra_patch(tracker, TrackExtraPatch { rereads: None, notes: Some(text) }, Some("Saved note."), cx);
    }

    fn accent_chapter_stepper(&self, t: &Track, total: &str, r: &design::ResolvedDesign, cx: &mut Context<Self>) -> AnyElement {
        let tracker = t.tracker;
        let id = |name: &str| SharedString::from(format!("{name}-{tracker}"));
        let ch_text = track::format_chapter(t.last_read);
        let editing = self.editing_chapter == Some(tracker);
        let caps = track::caps(tracker);
        let t_less = t.clone();
        let t_more = t.clone();
        let step_btn = |name: &'static str, plus: bool, delta: f32, tk: Track| {
            let icon = if plus {
                ui::plus_icon(10., theme::accent_text()).into_any_element()
            } else {
                ui::minus_icon(10., theme::accent_text()).into_any_element()
            };
            let tip = if plus { "Next chapter (+1)" } else { "Previous chapter (-1)" };
            div()
                .id(id(name))
                .flex_none()
                .px(u(7.))
                .py(u(5.))
                .rounded(u(r.radii.btn))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .hover(|s| s.bg(rgb(theme::hover())))
                .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.into())).into())
                .child(icon)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.editing_chapter = None;
                    this.change(tk.clone(), track::PushOpts::default(), |x| {
                        let mut next = ((x.last_read as f64 + delta as f64).max(0.) * 100.).round() / 100.;
                        if delta > 0. && x.total > 0 && next > x.total as f64 {
                            next = x.total as f64;
                        }
                        x.last_read = next as f32;
                    }, cx);
                }))
        };
        let center: AnyElement = if editing {
            if let Some((input, _)) = self.chapters.get(&tracker) {
                div()
                    .w(u(60.))
                    .font_family(crate::fonts::mono())
                    .text_size(u(11.5))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(input.clone())
                    .into_any_element()
            } else {
                div().child(ch_text).into_any_element()
            }
        } else {
            let input_opt = self.chapters.get(&tracker).map(|(i, _)| i.clone());
            div()
                .id(id("ch-edit"))
                .flex_none()
                .px(u(4.))
                .py(u(2.))
                .cursor_pointer()
                .font_family(crate::fonts::mono())
                .text_size(u(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::accent_text()))
                .hover(|s| s.underline())
                .when(!caps.decimal_chapters, |d| {
                    d.tooltip(|_, cx| cx.new(|_| crate::Tip("Click to enter chapter (decimals like 48.5 kept locally; API sends whole numbers).".into())).into())
                })
                .when(caps.decimal_chapters, |d| {
                    d.tooltip(|_, cx| cx.new(|_| crate::Tip("Click to edit chapter (supports decimals like 48.5).".into())).into())
                })
                .child(format!("{ch_text} / {total}"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.editing_chapter = Some(tracker);
                    if let Some(inp) = &input_opt {
                        inp.update(cx, |i, cx| i.focus(window, cx));
                    }
                    cx.notify();
                }))
                .into_any_element()
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(u(1.))
            .px(u(2.))
            .py(u(1.))
            .rounded(u(r.radii.ctrl))
            .bg(rgb(theme::wash()))
            .when(r.edge_style != design::EdgeStyle::SolidFill, |d| {
                d.border_1().border_color(ui::control_border_color(r))
            })
            .child(step_btn("ch-less", false, -1., t_less))
            .child(center)
            .child(step_btn("ch-more", true, 1., t_more))
            .into_any_element()
    }

    fn details_editor(&self, t: &Track, score_picker: AnyElement, statuses: Vec<AnyElement>, caps: track::TrackerCaps, cx: &mut Context<Self>) -> AnyElement {
        let tracker = t.tracker;
        let id = |name: &str| SharedString::from(format!("{name}-{tracker}"));
        let label = |s: &'static str| div().font_family(crate::fonts::mono()).text_size(u(10.)).text_color(rgb(theme::faint())).child(s);
        let extra = self.extras.get(&tracker);
        let rereads = extra.and_then(|e| e.rereads).unwrap_or(0);
        let confirming = self.confirm_delete == Some(tracker);
        let deleting = self.deleting == Some(tracker);

        let date_row = caps.dates.then(|| {
            let start_inp = self.started_inputs.get(&tracker).map(|(i, _)| i.clone());
            let finish_inp = self.finished_inputs.get(&tracker).map(|(i, _)| i.clone());
            let t_clr_s = t.clone();
            let t_clr_f = t.clone();
            div()
                .flex()
                .flex_col()
                .gap(u(6.))
                .child(label("DATES"))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(8.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(u(4.))
                                .child(div().text_size(u(11.)).text_color(rgb(theme::muted())).child("Start"))
                                .children(start_inp.map(|i| div().w(u(108.)).font_family(crate::fonts::mono()).text_size(u(11.5)).child(i)))
                                .when(t.started > 0, |d| {
                                    d.child(
                                        ui::icon_button_compact(id("date-start-clr"), "icons/close.svg", ui::ButtonTone::Ghost, ui::ControlState::Normal)
                                            .tooltip(|_, cx| cx.new(|_| crate::Tip("Clear start date".into())).into())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.change(t_clr_s.clone(), track::PushOpts { started_dirty: true, ..Default::default() }, |x| x.started = 0, cx);
                                            })),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(u(4.))
                                .child(div().text_size(u(11.)).text_color(rgb(theme::muted())).child("Finish"))
                                .children(finish_inp.map(|i| div().w(u(108.)).font_family(crate::fonts::mono()).text_size(u(11.5)).child(i)))
                                .when(t.finished > 0, |d| {
                                    d.child(
                                        ui::icon_button_compact(id("date-fin-clr"), "icons/close.svg", ui::ButtonTone::Ghost, ui::ControlState::Normal)
                                            .tooltip(|_, cx| cx.new(|_| crate::Tip("Clear finish date".into())).into())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.change(t_clr_f.clone(), track::PushOpts { finished_dirty: true, ..Default::default() }, |x| x.finished = 0, cx);
                                            })),
                                    )
                                }),
                        ),
                )
        });

        let priv_reread_row = (caps.private || caps.rereads).then(|| {
            let t_priv = t.clone();
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(u(12.))
                .when(caps.private, |d| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .child(label("PRIVACY"))
                            .child(ui::filter_chip_compact(id("priv-toggle"), if t.private { "Private" } else { "Public" }, t.private).on_click(cx.listener(move |this, _, _, cx| {
                                this.change(t_priv.clone(), track::PushOpts { private_dirty: true, ..Default::default() }, |x| x.private = !x.private, cx);
                            }))),
                    )
                })
                .when(caps.rereads, |d| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .child(label("REREADS"))
                            .child(
                                ui::action_button_compact(id("rr-less"), "", ui::ButtonTone::Secondary)
                                    .child(ui::minus_icon(10., theme::body()))
                                    .tooltip(|_, cx| cx.new(|_| crate::Tip("Decrease rereads".into())).into())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let next = (this.extras.get(&tracker).and_then(|e| e.rereads).unwrap_or(0) - 1).max(0);
                                        this.push_extra_patch(tracker, TrackExtraPatch { rereads: Some(next), notes: None }, None, cx);
                                    })),
                            )
                            .child(div().min_w(u(22.)).text_center().font_family(crate::fonts::mono()).text_size(u(12.)).text_color(rgb(theme::body())).child(format!("{rereads}×")))
                            .child(
                                ui::action_button_compact(id("rr-more"), "", ui::ButtonTone::Secondary)
                                    .child(ui::plus_icon(10., theme::body()))
                                    .tooltip(|_, cx| cx.new(|_| crate::Tip("Increase rereads".into())).into())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let next = this.extras.get(&tracker).and_then(|e| e.rereads).unwrap_or(0).saturating_add(1);
                                        this.push_extra_patch(tracker, TrackExtraPatch { rereads: Some(next), notes: None }, None, cx);
                                    })),
                            ),
                    )
                })
        });

        let note_row = caps.notes.then(|| {
            let note_inp = self.note_inputs.get(&tracker).map(|(i, _)| i.clone());
            div()
                .flex()
                .flex_col()
                .gap(u(6.))
                .child(label("PERSONAL NOTE"))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(6.))
                        .children(note_inp.map(|i| div().flex_1().min_w(u(120.)).child(i)))
                        .child(ui::action_button_compact(id("note-save"), "Save", ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| {
                            this.save_note(tracker, cx);
                        }))),
                )
        });

        let remote_delete = caps.delete.then(|| {
            if confirming {
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(6.))
                    .child(div().text_size(u(11.5)).text_color(rgb(theme::danger_text())).child(format!("Delete from {}?", track::name(tracker))))
                    .child(ui::action_button_compact(id("del-confirm"), ui::confirm_label("remove"), ui::ButtonTone::Danger).on_click(cx.listener(move |this, _, _, cx| {
                        this.delete_remote(tracker, cx);
                    })))
                    .child(ui::action_button_compact(id("del-cancel"), "Cancel", ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                        this.confirm_delete = None;
                        this.confirm_delete_task = None;
                        cx.notify();
                    })))
                    .into_any_element()
            } else {
                ui::action_button_compact(
                    id("del-remote"),
                    if deleting { "Removing…" } else { "Remove from tracker" },
                    ui::ButtonTone::Danger,
                )
                .tooltip(|_, cx| cx.new(|_| crate::Tip("Deletes this entry from the tracker website and unlinks it locally.".into())).into())
                .when(!deleting, |b| {
                    b.on_click(cx.listener(move |this, _, _, cx| {
                        this.confirm_unlink = None;
                        this.confirm_unlink_task = None;
                        let stamp = tracker;
                        this.confirm_delete = Some(stamp);
                        this.confirm_delete_task = Some(cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(ui::CONFIRM_FOR).await;
                            let _ = this.update(cx, |this, cx| {
                                if this.confirm_delete == Some(stamp) {
                                    this.confirm_delete = None;
                                    this.confirm_delete_task = None;
                                    cx.notify();
                                }
                            });
                        }));
                        cx.notify();
                    }))
                })
                .into_any_element()
            }
        });

        div()
            .pt(u(8.))
            .border_t_1()
            .border_color(rgb(theme::rule()))
            .flex()
            .flex_col()
            .gap(u(9.))
            .child(label("STATUS"))
            .child(div().flex().flex_wrap().gap(u(6.)).children(statuses))
            .child(label("SCORE"))
            .child(score_picker)
            .children(date_row)
            .children(priv_reread_row)
            .children(note_row)
            .children(remote_delete)
            .into_any_element()
    }

    fn linked(&self, t: Track, signed_in: bool, cx: &mut Context<Self>) -> AnyElement {
        let r = design::resolved();
        let variant = r.families.trackers;
        let tracker = t.tracker;
        let caps = track::caps(tracker);
        let id = |name: &str, i: i64| SharedString::from(format!("{name}-{tracker}-{i}"));
        let (mono_icon, _) = track::icons(tracker);
        let tracker_badge = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(u(5.))
            .child(gpui::svg().path(mono_icon).size(u(13.)).text_color(rgb(theme::muted())))
            .child(div().text_size(u(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::muted())).child(track::name(tracker)));
        let non_decimal_warn = (!caps.decimal_chapters && t.last_read.fract().abs() > 1e-4).then(|| {
            ui::status_pill(format!("API sends whole: {}", t.last_read.floor() as i64), ui::StatusTone::Warn)
        });
        let tracker_err = self.tracker_errors.get(&tracker).cloned();
        let status_label = track::statuses(tracker)
            .into_iter()
            .find(|(v, _)| *v == t.status)
            .map(|(_, l)| l)
            .unwrap_or("Reading");
        let statuses: Vec<AnyElement> = track::statuses(tracker)
            .into_iter()
            .map(|(value, label)| {
                let t = t.clone();
                ui::filter_chip_compact(id("status", value), label, t.status == value)
                    .on_click(cx.listener(move |this, _, _, cx| this.change(t.clone(), track::PushOpts::default(), |t| t.status = value, cx)))
                    .into_any_element()
            })
            .collect();
        let scale = self.score_scale(tracker, cx);
        let fmt = self.store.read(cx).login(tracker).map(|l| l.score_format.as_str()).unwrap_or("");
        let uses_stars = track::score_uses_stars(tracker, fmt);
        let score_badge = track::format_score_badge(tracker, fmt, t.score);
        let score_picker: AnyElement = match &scale {
            track::ScoreScale::Chips(opts) => {
                let selected = scale.selected_chip(tracker, t.score);
                let chips = opts.iter().enumerate().map(|(i, &(label, value))| {
                    let t = t.clone();
                    let on = selected == i;
                    let base = if uses_stars && i > 0 {
                        ui::filter_chip_compact(id("score", i as i64), label, on)
                            .gap(u(4.))
                            .child(
                                gpui::svg()
                                    .path("icons/star.svg")
                                    .flex_none()
                                    .size(u(11.))
                                    .text_color(rgb(if on { theme::accent_text() } else { theme::faint() })),
                            )
                    } else {
                        ui::filter_chip_compact(id("score", i as i64), label, on)
                    };
                    base.on_click(cx.listener(move |this, _, _, cx| {
                        this.change(t.clone(), track::PushOpts { score_dirty: true, ..Default::default() }, |t| t.score = value, cx)
                    }))
                });
                div().flex().flex_wrap().gap(u(6.)).children(chips).into_any_element()
            }
            track::ScoreScale::Range { max, .. } => {
                let max = *max as i64;
                let score_step = |name: &'static str, dir: i32, t: &Track| {
                    let (t, scale) = (t.clone(), scale.clone());
                    let icon = if dir > 0 {
                        ui::plus_icon(10., theme::body()).into_any_element()
                    } else {
                        ui::minus_icon(10., theme::body()).into_any_element()
                    };
                    let tip = if dir > 0 { "Increase score" } else { "Decrease score" };
                    ui::action_button_compact(id(name, 0), "", ui::ButtonTone::Secondary)
                        .child(icon)
                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.into())).into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.change(t.clone(), track::PushOpts { score_dirty: true, ..Default::default() }, |t| t.score = scale.step_range(t.score, dir), cx)
                        }))
                };
                let clear = (t.score > 0.).then(|| {
                    let t = t.clone();
                    ui::action_button_compact(id("score-clear", 0), "Clear", ui::ButtonTone::Ghost).on_click(cx.listener(move |this, _, _, cx| {
                        this.change(t.clone(), track::PushOpts { score_dirty: true, ..Default::default() }, |t| t.score = 0., cx)
                    }))
                });
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .child(score_step("score-less", -1, &t))
                    .children(self.scores.get(&tracker).map(|(i, _)| div().w(u(72.)).font_family(crate::fonts::mono()).text_size(u(13.5)).child(i.clone())))
                    .child(div().font_family(crate::fonts::mono()).text_size(u(13.)).text_color(rgb(theme::muted())).child(format!("/ {max}")))
                    .child(score_step("score-more", 1, &t))
                    .children(clear)
                    .into_any_element()
            }
        };
        let total = if t.total > 0 { t.total.to_string() } else { "?".into() };
        let ch_text = track::format_chapter(t.last_read);
        let queued_here = self.store.read(cx).has_pending_track(tracker, t.media_id);
        let url = t.url.clone();
        let can_open = url.starts_with("https://") || url.starts_with("http://");
        let display_title = if t.title.trim().is_empty() {
            format!("ID {}", t.media_id)
        } else {
            t.title.clone()
        };
        let title_tip: SharedString = display_title.clone().into();
        let title_el = div()
            .id(id("open", 0))
            .flex_1()
            .min_w(u(72.))
            .truncate()
            .text_size(u(13.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(theme::text()))
            .tooltip(move |_, cx| cx.new(|_| crate::Tip(title_tip.clone())).into())
            .when(can_open, |d| {
                d.cursor_pointer().hover(|s| s.underline()).on_click(move |_, _, cx| cx.open_url(&url))
            })
            .child(display_title);
        let sync_pill = if !signed_in {
            ui::status_pill("Signed out", ui::StatusTone::Warn)
        } else if queued_here {
            ui::status_pill("Queued", ui::StatusTone::Warn)
        } else {
            ui::status_pill("Synced", ui::StatusTone::Ok)
        };
        let private_pill = t.private.then(|| ui::status_pill("Private", ui::StatusTone::Neutral));
        let unlink_armed = self.confirm_unlink == Some(tracker);
        let unlink_tip: SharedString = if queued_here {
            "Confirm unlink locally? Pending offline updates will clear; entry stays on site.".into()
        } else {
            "Unlink locally; entry stays on site.".into()
        };
        let unlink_btn = ui::confirm_button_compact(id("remove", 0), "Unlink", ui::confirm_label("unlink"), unlink_armed)
            .tooltip(move |_, cx| cx.new(|_| crate::Tip(unlink_tip.clone())).into())
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.confirm_unlink != Some(tracker) {
                    this.confirm_delete = None;
                    this.confirm_delete_task = None;
                    this.confirm_unlink = Some(tracker);
                    this.confirm_unlink_task = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(ui::CONFIRM_FOR).await;
                        let _ = this.update(cx, |this, cx| {
                            if this.confirm_unlink == Some(tracker) {
                                this.confirm_unlink = None;
                                this.confirm_unlink_task = None;
                                cx.notify();
                            }
                        });
                    }));
                    cx.notify();
                    return;
                }
                this.confirm_unlink_task = None;
                this.unlink_local(tracker, cx);
            }));
        if !signed_in {
            let body = div()
                .flex()
                .flex_col()
                .gap(u(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .child(tracker_badge)
                        .child(sync_pill)
                        .child(div().flex_1())
                        .child(unlink_btn),
                )
                .child(title_el)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(8.))
                        .child(div().flex_1().min_w(u(140.)).text_size(u(12.)).text_color(rgb(theme::muted())).child(format!("Sign in to {} to sync progress ({ch_text}/{total} saved).", track::name(tracker))))
                        .child(
                            ui::action_button_compact(id("reauth", 0), "Open Tracking Settings", ui::ButtonTone::Secondary)
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(TrackingEvent::OpenSettings))),
                        ),
                );
            return ui::apply_surface_rim(
                div()
                    .p(u(12.))
                    .rounded(u(r.radii.card))
                    .bg(rgb(theme::surface()))
                    .child(body),
                &r,
                r.radii.card,
            )
            .into_any_element();
        }
        let refresh_btn = ui::action_button_compact(id("refresh", 0), "Refresh", ui::ButtonTone::Secondary)
            .on_click(cx.listener(move |this, _, _, cx| this.refresh_tracker(tracker, cx)));
        let change_btn = ui::action_button_compact(id("change", 0), "Change", ui::ButtonTone::Secondary)
            .on_click(cx.listener(move |this, _, _, cx| this.search(tracker, cx)));

        let date_fmt = self.store.read(cx).prefs().date_format.clone();
        let active_pop = self.open_popover.filter(|(tid, _)| *tid == tracker).map(|(_, p)| p);
        let is_expanded = matches!(variant, Variant::C) || self.expanded.contains(&tracker);
        let summary_text = metadata_summary_fmt(&t, self.extras.get(&tracker), variant == Variant::C, &date_fmt);
        let inline_popover = (!is_expanded).then_some(active_pop).flatten();
        let (pop_el, details_el) = if let Some(kind) = inline_popover {
            let pop_body = match kind {
                TrackerPopover::Status => div()
                    .flex()
                    .flex_wrap()
                    .gap(u(6.))
                    .children(statuses)
                    .into_any_element(),
                TrackerPopover::Score => score_picker,
            };
            let pop = div()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .p(u(8.))
                .rounded(u(r.radii.btn))
                .bg(rgb(theme::panel_bg()))
                .when(r.edge_style != design::EdgeStyle::SolidFill, |d| {
                    d.border_1().border_color(ui::control_border_color(&r))
                })
                .flex()
                .flex_col()
                .gap(u(6.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .font_family(crate::fonts::mono())
                                .text_size(u(10.))
                                .text_color(rgb(theme::faint()))
                                .child(if kind == TrackerPopover::Status { "STATUS" } else { "SCORE" }),
                        )
                        .child(
                            ui::action_button_compact(id("pop-done", 0), "Done", ui::ButtonTone::Ghost)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_popover = None;
                                    cx.notify();
                                })),
                        ),
                )
                .child(pop_body);
            (Some(pop), None)
        } else {
            (None, is_expanded.then(|| self.details_editor(&t, score_picker, statuses, caps, cx)))
        };

        let card_body = match variant {
            Variant::Current => {
                // Classic compact text summary + direct chapter/status/score controls.
                let step = |name: &'static str, by: f32, tk: &Track| {
                    let tk = tk.clone();
                    let icon = if by > 0. {
                        ui::plus_icon(10., theme::body()).into_any_element()
                    } else {
                        ui::minus_icon(10., theme::body()).into_any_element()
                    };
                    let tip = if by > 0. { "Next chapter (+1)" } else { "Previous chapter (-1)" };
                    ui::action_button_compact(id(name, 0), "", ui::ButtonTone::Secondary)
                        .child(icon)
                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.into())).into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.change(tk.clone(), track::PushOpts::default(), |x| {
                                let mut next = ((x.last_read as f64 + by as f64).max(0.) * 100.).round() / 100.;
                                if by > 0. && x.total > 0 && next > x.total as f64 {
                                    next = x.total as f64;
                                }
                                x.last_read = next as f32;
                            }, cx);
                        }))
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .child(tracker_badge)
                            .child(sync_pill)
                            .children(private_pill)
                            .child(div().flex_1())
                            .child(unlink_btn),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(6.))
                            .child(title_el)
                            .child(div().text_size(u(12.)).text_color(rgb(theme::muted())).child(format!("{status_label} · {ch_text} / {total}"))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(6.))
                            .child(div().text_size(u(12.)).text_color(rgb(theme::body())).child(score_badge))
                            .children(non_decimal_warn)
                            .child(div().flex_1())
                            .child(refresh_btn)
                            .child(change_btn)
                            .child(ui::action_button_compact(id("cur-exp", 0), if is_expanded { "Hide" } else { "Edit" }, ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| {
                                if !this.expanded.remove(&tracker) {
                                    this.expanded.insert(tracker);
                                }
                                cx.notify();
                            }))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(8.))
                            .child(step("cur-less", -1., &t))
                            .children(self.chapters.get(&tracker).map(|(i, _)| div().w(u(72.)).font_family(crate::fonts::mono()).text_size(u(13.)).child(i.clone())))
                            .child(div().font_family(crate::fonts::mono()).text_size(u(12.5)).text_color(rgb(theme::muted())).child(format!("/ {total}")))
                            .child(step("cur-more", 1., &t)),
                    )
                    .children(details_el)
            }
            Variant::B => {
                // Single-row compact pill bar with inline decimal stepper + score chip + expand chevron.
                let b_sync_inline = queued_here.then(|| ui::status_pill("Queued", ui::StatusTone::Warn));
                let b_sync_expanded = (!queued_here).then_some(sync_pill);
                div()
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(6.))
                            .child(tracker_badge)
                            .child(title_el)
                            .children(b_sync_inline)
                            .child(ui::tracker_metric_cell(status_label, ui::StatusTone::Neutral))
                            .child(self.accent_chapter_stepper(&t, &total, &r, cx))
                            .child(ui::tracker_metric_cell(score_badge, if t.score > 0. { ui::StatusTone::Warn } else { ui::StatusTone::Neutral }))
                            .child(
                                ui::action_button_compact(id("b-exp", 0), "", ui::ButtonTone::Ghost)
                                    .child(ui::chevron_icon(
                                        12.,
                                        theme::muted(),
                                        if is_expanded { ui::ChevronDir::Up } else { ui::ChevronDir::Down },
                                    ))
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(if is_expanded { "Hide details" } else { "Show details" }.into())).into())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if !this.expanded.remove(&tracker) {
                                            this.expanded.insert(tracker);
                                        }
                                        cx.notify();
                                    })),
                            ),
                    )
                    .when(is_expanded, |d| {
                        d.child(div().flex().flex_wrap().items_center().gap(u(6.)).children(b_sync_expanded).children(private_pill).children(non_decimal_warn).child(refresh_btn).child(change_btn).child(unlink_btn))
                    })
                    .children(details_el)
            }
            Variant::A => {
                // Clean 4-cell metric strip + subtle sync state + Unlink tucked cleanly on row 1.
                div()
                    .flex()
                    .flex_col()
                    .gap(u(10.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .child(tracker_badge)
                            .child(sync_pill)
                            .children(private_pill)
                            .child(div().flex_1())
                            .child(unlink_btn),
                    )
                    .child(title_el)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(6.))
                            .child(
                                div()
                                    .id(id("a-status", 0))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.expanded.remove(&tracker);
                                        let next = Some((tracker, TrackerPopover::Status));
                                        this.open_popover = if this.open_popover == next { None } else { next };
                                        cx.notify();
                                    }))
                                    .child(ui::tracker_metric_cell(status_label, ui::StatusTone::Neutral)),
                            )
                            .child(ui::tracker_metric_cell(format!("{ch_text}/{total}"), ui::StatusTone::Accent))
                            .child(
                                div()
                                    .id(id("a-score", 0))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.expanded.remove(&tracker);
                                        let next = Some((tracker, TrackerPopover::Score));
                                        this.open_popover = if this.open_popover == next { None } else { next };
                                        cx.notify();
                                    }))
                                    .child(ui::tracker_metric_cell(score_badge, if t.score > 0. { ui::StatusTone::Warn } else { ui::StatusTone::Neutral })),
                            )
                            .children(non_decimal_warn)
                            .when(caps.dates && t.started > 0, |d| d.child(ui::tracker_metric_cell(short_date_label_fmt(t.started, &date_fmt), ui::StatusTone::Neutral)))
                            .child(div().flex_1())
                            .child(refresh_btn)
                            .child(change_btn)
                            .child(ui::action_button_compact(id("a-exp", 0), if is_expanded { "Hide" } else { "Edit" }, ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| {
                                this.open_popover = None;
                                if !this.expanded.remove(&tracker) {
                                    this.expanded.insert(tracker);
                                }
                                cx.notify();
                            }))),
                    )
                    .children(pop_el)
                    .children(details_el)
            }
            Variant::C => {
                // Full expanded card with dates, reread count, privacy, and note always visible inline.
                div()
                    .flex()
                    .flex_col()
                    .gap(u(10.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .child(tracker_badge)
                            .child(sync_pill)
                            .children(private_pill)
                            .child(div().flex_1())
                            .child(unlink_btn),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(6.))
                            .child(title_el)
                            .child(refresh_btn)
                            .child(change_btn),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(6.))
                            .child(ui::tracker_metric_cell(status_label, ui::StatusTone::Neutral))
                            .child(self.accent_chapter_stepper(&t, &total, &r, cx))
                            .child(ui::tracker_metric_cell(score_badge, if t.score > 0. { ui::StatusTone::Warn } else { ui::StatusTone::Neutral }))
                            .children(non_decimal_warn),
                    )
                    .when(!summary_text.is_empty(), |d| {
                        d.child(div().text_size(u(12.)).text_color(rgb(theme::muted())).child(summary_text))
                    })
                    .children(details_el)
            }
            Variant::D => {
                // PDF `#21 D` parity: tracker name inside header row + Synced + Private + Unlink (no lone wrap),
                // then Status · accent-wash `− 48.5 / 120 +` · amber `Score 8.5/10` · expandable summary.
                let toggle_status_pop = cx.listener(move |this: &mut Tracking, _, _, cx| {
                    if this.expanded.contains(&tracker) {
                        this.expanded.remove(&tracker);
                        this.open_popover = Some((tracker, TrackerPopover::Status));
                    } else {
                        let next = Some((tracker, TrackerPopover::Status));
                        this.open_popover = if this.open_popover == next { None } else { next };
                    }
                    cx.notify();
                });
                let meta_label = if summary_text.is_empty() {
                    if is_expanded { "Hide details".to_string() } else { "Details".to_string() }
                } else {
                    summary_text.clone()
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(u(10.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .child(tracker_badge)
                            .child(sync_pill)
                            .children(private_pill)
                            .child(div().flex_1())
                            .child(unlink_btn),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(6.))
                            .child(title_el)
                            .child(refresh_btn)
                            .child(change_btn),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(6.))
                            .child(
                                div()
                                    .id(id("d-status", 0))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(toggle_status_pop)
                                    .child(ui::tracker_metric_cell(status_label, ui::StatusTone::Neutral)),
                            )
                            .child(self.accent_chapter_stepper(&t, &total, &r, cx))
                            .child(
                                div()
                                    .id(id("d-score", 0))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.expanded.contains(&tracker) {
                                            this.expanded.remove(&tracker);
                                            this.open_popover = Some((tracker, TrackerPopover::Score));
                                        } else {
                                            let next = Some((tracker, TrackerPopover::Score));
                                            this.open_popover = if this.open_popover == next { None } else { next };
                                        }
                                        cx.notify();
                                    }))
                                    .child(ui::tracker_metric_cell(
                                        score_badge,
                                        if t.score > 0. { ui::StatusTone::Warn } else { ui::StatusTone::Neutral },
                                    )),
                            )
                            .children(non_decimal_warn)
                            .child({
                                let meta_tip: SharedString = meta_label.clone().into();
                                div()
                                    .id(id("d-meta", 0))
                                    .min_w_0()
                                    .max_w_full()
                                    .cursor_pointer()
                                    .px(u(4.))
                                    .py(u(2.))
                                    .rounded(u(r.radii.ctrl))
                                    .flex()
                                    .items_center()
                                    .gap(u(4.))
                                    .text_size(u(11.5))
                                    .text_color(rgb(theme::muted()))
                                    .hover(|s| s.text_color(rgb(theme::text())).bg(rgb(theme::hover())))
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(meta_tip.clone())).into())
                                    .child(div().min_w_0().truncate().child(meta_label))
                                    .child(ui::chevron_icon(
                                        11.,
                                        theme::muted(),
                                        if is_expanded { ui::ChevronDir::Up } else { ui::ChevronDir::Down },
                                    ))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_popover = None;
                                        if !this.expanded.remove(&tracker) {
                                            this.expanded.insert(tracker);
                                        }
                                        cx.notify();
                                    }))
                            }),
                    )
                    .children(pop_el)
                    .children(details_el)
            }
        };

        let err_el = tracker_err.map(|msg| {
            div()
                .mt(u(6.))
                .text_size(u(12.))
                .text_color(rgb(theme::danger_text()))
                .child(msg)
        });

        ui::apply_surface_rim(
            div()
                .p(u(12.))
                .rounded(u(r.radii.card))
                .bg(rgb(theme::surface()))
                .child(card_body)
                .children(err_el),
            &r,
            r.radii.card,
        )
        .into_any_element()
    }

    fn results(&mut self, tracker: i64, cx: &mut Context<Self>) -> AnyElement {
        let linked_id = self.track(tracker, cx).map(|t| t.media_id);
        let mut rows = vec![];
        for f in self.results.clone() {
            // Only web addresses, since the fetch would also read a local path.
            let url = Some(f.cover.as_str()).filter(|u| u.starts_with("https://"));
            let image = self.covers.get(&self.cache, Some(Fetch::Thumb), url, |t: &mut Tracking| &mut t.covers, cx);
            let found = f.clone();
            let is_cur = linked_id == Some(f.id);
            let ch_detail = if f.chapters == 1 {
                "1 chapter".to_string()
            } else if f.chapters > 1 {
                format!("{} chapters", crate::stats::fmt_num(f.chapters as u64))
            } else {
                String::new()
            };
            let detail = [f.kind.clone(), f.year.clone(), ch_detail]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            rows.push(
                div()
                    .id(SharedString::from(format!("found-{tracker}-{}", f.id)))
                    .flex()
                    .items_center()
                    .gap(u(12.))
                    .py(u(9.))
                    .px(u(10.))
                    .rounded(u(design::resolved().radii.btn))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::hover())))
                    .child(
                        div()
                            .flex_none()
                            .rounded(u(design::resolved().radii.badge))
                            .when(design::resolved().edge_style != design::EdgeStyle::SolidFill, |d| {
                                d.border_1().border_color(ui::control_border_color(&design::resolved()))
                            })
                            .child(cover(image, "", 44., 64., 0)),
                    )
                    .child({
                        let found_title = if f.title.trim().is_empty() {
                            format!("ID {}", f.id)
                        } else {
                            f.title.clone()
                        };
                        let found_tip: SharedString = found_title.clone().into();
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .id(SharedString::from(format!("found-title-{tracker}-{}", f.id)))
                                    .text_size(u(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .tooltip(move |_, cx| cx.new(|_| crate::Tip(found_tip.clone())).into())
                                    .child(found_title),
                            )
                            .child(div().text_size(u(12.)).text_color(rgb(theme::muted())).child(detail))
                    })
                    .when(is_cur, |d| d.child(ui::status_pill("Linked", ui::StatusTone::Ok)))
                    .on_click(cx.listener(move |this, _, _, cx| this.bind(tracker, found.clone(), cx))),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(u(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(self.query.clone()))
                    .child(
                        ui::action_button_compact(
                            SharedString::from(format!("search-btn-{tracker}")),
                            if self.search_loading { "…" } else { "Search" },
                            ui::ButtonTone::Primary,
                        )
                        .when(self.search_loading, |b| b.opacity(0.6))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.search_loading {
                                this.search(tracker, cx);
                            }
                        })),
                    )
                    .child(ui::action_button_compact(SharedString::from(format!("cancel-{tracker}")), "Cancel", ui::ButtonTone::Secondary).on_click(cx.listener(|this, _, _, cx| {
                        this.searching = None;
                        this.search_has_next = false;
                        this.search_cursor = None;
                        this.search_loading = false;
                        this.search_gen = this.search_gen.wrapping_add(1);
                        this.results.clear();
                        this.status = "".into();
                        cx.notify();
                    }))),
            )
            .when(self.search_loading && rows.is_empty(), |d| {
                d.child(div().py(u(16.)).text_size(u(12.5)).text_color(rgb(theme::muted())).child(format!("Searching {}…", track::name(tracker))))
            })
            .when(!self.search_loading && rows.is_empty() && !self.query.read(cx).text.trim().is_empty(), |d| {
                d.child(div().py(u(16.)).text_size(u(12.5)).text_color(rgb(theme::muted())).child("No matching titles found."))
            })
            .children(rows)
            .when(self.search_has_next && !self.results.is_empty(), |d| {
                d.child(
                    ui::action_button_compact(
                        SharedString::from(format!("load-more-{tracker}")),
                        if self.search_loading { "Loading…" } else { "Load more" },
                        ui::ButtonTone::Secondary,
                    )
                    .when(self.search_loading, |b| b.opacity(0.6).cursor_default())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.search_loading {
                            this.load_more_search(tracker, cx);
                        }
                    })),
                )
            })
            .into_any_element()
    }
}

impl Render for Tracking {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (error, pending_summary) = {
            let s = self.store.read(cx);
            (s.track_error.clone(), s.pending_track_summary())
        };
        let mut linked_sections: Vec<AnyElement> = Vec::new();
        let mut signed_in_sections: Vec<AnyElement> = Vec::new();
        let mut signed_out_rows: Vec<AnyElement> = Vec::new();
        let mut any_signed_in = false;
        let mut any_searching = false;

        for tracker in track::TRACKERS.into_iter().filter(|t| track::configured(*t)) {
            let signed_in = self.store.read(cx).login(tracker).is_some();
            if signed_in {
                any_signed_in = true;
            }
            if self.searching == Some(tracker) {
                any_searching = true;
                linked_sections.push(
                    div()
                        .py(u(12.))
                        .flex()
                        .flex_col()
                        .gap(u(10.))
                        .border_b_1()
                        .border_color(rgb(theme::rule()))
                        .child(div().text_size(u(14.)).font_weight(FontWeight::SEMIBOLD).child(format!("Find on {}", track::name(tracker))))
                        .child(self.results(tracker, cx))
                        .into_any_element(),
                );
            } else if let Some(t) = self.track(tracker, cx) {
                linked_sections.push(
                    div()
                        .py(u(10.))
                        .child(self.linked(t, signed_in, cx))
                        .into_any_element(),
                );
            } else if signed_in {
                let (mono_icon, _) = track::icons(tracker);
                signed_in_sections.push(
                    div()
                        .py(u(10.))
                        .border_b_1()
                        .border_color(rgb(theme::rule()))
                        .flex()
                        .items_center()
                        .gap(u(10.))
                        .child(gpui::svg().path(mono_icon).size(u(15.)).text_color(rgb(theme::muted())))
                        .child(div().flex_1().min_w_0().truncate().text_size(u(14.)).font_weight(FontWeight::MEDIUM).child(track::name(tracker)))
                        .child(
                            ui::action_button_compact(SharedString::from(format!("find-{tracker}")), "Link", ui::ButtonTone::AccentText)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let title = this.title.clone();
                                    this.query.update(cx, |i, cx| i.set_text(title, cx));
                                    this.search(tracker, cx)
                                })),
                        )
                        .into_any_element(),
                );
            } else {
                let (mono_icon, _) = track::icons(tracker);
                signed_out_rows.push(
                    div()
                        .py(u(8.))
                        .border_b_1()
                        .border_color(rgb(theme::rule()))
                        .flex()
                        .items_center()
                        .gap(u(10.))
                        .child(gpui::svg().path(mono_icon).size(u(14.)).text_color(rgb(theme::muted())))
                        .child(div().flex_1().min_w_0().truncate().text_size(u(13.)).text_color(rgb(theme::body())).child(track::name(tracker)))
                        .child(div().text_size(u(11.5)).text_color(rgb(theme::muted())).child("Not signed in"))
                        .into_any_element(),
                );
            }
        }

        let show_settings_card = (!any_signed_in || linked_sections.is_empty() && signed_in_sections.is_empty()) && !any_searching;
        let top_cta_card = show_settings_card.then(|| {
            let r_cta = design::resolved();
            ui::apply_surface_rim(
                div()
                    .my(u(10.))
                    .p(u(14.))
                    .rounded(u(r_cta.radii.card))
                    .bg(rgb(theme::surface()))
                    .flex()
                    .flex_col()
                    .gap(u(10.))
                    .child(div().text_size(u(14.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::text())).child("Connect a tracking service"))
                    .child(div().text_size(u(12.5)).text_color(rgb(theme::muted())).child("Sign in to AniList, MyAnimeList, Kitsu, Shikimori, or another tracker in Settings to sync chapters, scores, and reading status."))
                    .child(
                        div().flex().child(
                            ui::action_button("tracking-open-settings", "Open Tracking Settings", ui::ButtonTone::Primary)
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(TrackingEvent::OpenSettings))),
                        ),
                    ),
                &r_cta,
                r_cta.radii.card,
            )
        });
        let signed_out_count = signed_out_rows.len();
        let show_signed_out_rows = !any_signed_in || self.signed_out_expanded;
        let drawer = ui::drawer_shell("tracking", 460.)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                if this.open_popover.take().is_some() {
                    cx.notify();
                }
            }))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .px(u(24.))
                    .pt(u(24.))
                    .pb(u(10.))
                    .border_b_1()
                    .border_color(rgb(theme::rule()))
                    .child(ui::modal_header(
                        "Tracking",
                        "tracking-close",
                        cx.listener(|this, _, _, cx| {
                            this.commit_all_inputs(cx);
                            cx.emit(TrackingEvent::Close);
                        }),
                    )),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("tracking-scroll")
                            .track_scroll(&self.scroll)
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px(u(24.))
                            .pt(u(8.))
                            .pb(u(24.))
                            .when(!self.status.is_empty(), |d| {
                                let color = match crate::settings::classify_note_tone(&self.status) {
                                    crate::settings::NoteTone::Error => theme::danger_text(),
                                    crate::settings::NoteTone::Warn => theme::warning(),
                                    crate::settings::NoteTone::Info => theme::muted(),
                                };
                                d.child(div().py(u(8.)).text_size(u(13.)).text_color(rgb(color)).child(self.status.clone()))
                            })
                            .children(pending_summary.into_iter().map(|(trk, count, unauth, _last_err)| {
                                let tname = track::name(trk);
                                let msg = if unauth {
                                    format!("{tname} needs sign-in again — session expired ({} pending).", crate::stats::fmt_num(count as u64))
                                } else if count == 1 {
                                    format!("1 update to {tname} queued for retry.")
                                } else {
                                    format!("{} updates to {tname} queued for retry.", crate::stats::fmt_num(count as u64))
                                };
                                div()
                                    .my(u(6.))
                                    .p(u(10.))
                                    .rounded(u(design::resolved().radii.ctrl))
                                    .bg(rgb(if unauth { theme::danger_wash() } else { theme::warning_wash() }))
                                    .flex()
                                    .flex_col()
                                    .gap(u(6.))
                                    .child(div().text_size(u(12.5)).text_color(rgb(if unauth { theme::danger_text() } else { theme::warning() })).child(msg))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .gap(u(6.))
                                            .when(unauth, |b| {
                                                b.child(
                                                    ui::action_button_compact(SharedString::from(format!("pq-signin-{trk}")), "Sign in again", ui::ButtonTone::Primary)
                                                        .on_click(cx.listener(|_, _, _, cx| cx.emit(TrackingEvent::OpenSettings))),
                                                )
                                            })
                                            .child(
                                                ui::action_button_compact(SharedString::from(format!("pq-retry-{trk}")), "Retry now", ui::ButtonTone::Secondary)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.store.update(cx, |s, cx| s.retry_pending_tracker(trk, cx));
                                                    })),
                                            )
                                            .child(
                                                ui::action_button_compact(SharedString::from(format!("pq-drop-{trk}")), "Discard", ui::ButtonTone::Ghost)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.store.update(cx, |s, cx| s.discard_pending_tracker(trk, cx));
                                                    })),
                                            ),
                                    )
                            }))
                            .when_some(error, |d, e| d.child(div().py(u(8.)).text_size(u(13.)).text_color(rgb(theme::danger_text())).child(e)))
                            .children(top_cta_card)
                            .children(linked_sections)
                            .when(!signed_in_sections.is_empty(), |d| {
                                d.child(div().pt(u(14.)).pb(u(4.)).child(ui::section_label("AVAILABLE", Some(signed_in_sections.len()))))
                                    .children(signed_in_sections)
                            })
                            .when(signed_out_count > 0, |d| {
                                d.child(
                                    div()
                                        .pt(u(14.))
                                        .pb(u(4.))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(ui::section_label("NOT SIGNED IN", Some(signed_out_count)))
                                        .when(any_signed_in, |r| {
                                            r.child(
                                                ui::action_button_compact(
                                                    "toggle-signed-out",
                                                    if show_signed_out_rows { "Hide" } else { "Show" },
                                                    ui::ButtonTone::Ghost,
                                                )
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.signed_out_expanded = !this.signed_out_expanded;
                                                    cx.notify();
                                                })),
                                            )
                                        }),
                                )
                                .when(show_signed_out_rows, |list| list.children(signed_out_rows))
                            })
                            .child(div().pt(u(14.)).text_size(u(12.)).text_color(rgb(theme::faint())).child(
                                "Chapters you read here update your list there. Tracking syncs with your phone through SyncYomi.",
                            )),
                    )
                    .child(crate::scrollbar("tracking-scroll", self.scroll.clone())),
            );
        div()
            .id("tracking-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .bg(theme::scrim(0x66))
            .flex()
            .justify_end()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.commit_all_inputs(cx);
                cx.emit(TrackingEvent::Close);
            }))
            .child(drawer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_date_and_metadata_summary_format_cleanly() {
        assert_eq!(short_date_label(0), "");
        let y2020 = crate::track::parse_date_input("2020-01-26").unwrap();
        assert_eq!(short_date_label(y2020), "Jan 26 '20");

        let t = Track { tracker: crate::track::MAL, started: y2020, ..Track::default() };
        let ex = TrackExtra { rereads: Some(2), notes: Some("Peak arc".into()) };
        assert_eq!(metadata_summary(&t, Some(&ex), false), "Jan 26 '20 · Reread 2× · Note");
        assert_eq!(metadata_summary(&t, Some(&ex), true), "Jan 26 '20 · Reread 2× · \"Peak arc\"");
        assert_eq!(metadata_summary(&Track { started: y2020, ..Track::default() }, None, false), "");
        assert_eq!(metadata_summary(&Track::default(), None, false), "");
    }

    #[test]
    fn metadata_summary_handles_ranges_finished_only_and_note_truncation() {
        let s = crate::track::parse_date_input("2020-01-26").unwrap();
        let f = crate::track::parse_date_input("2020-02-04").unwrap();
        assert_eq!(short_date_label(-500), "");
        assert_eq!(metadata_summary(&Track { tracker: crate::track::MAL, finished: f, ..Track::default() }, None, false), "Done Feb 4 '20");
        assert_eq!(metadata_summary(&Track { tracker: crate::track::MAL, started: s, finished: f, ..Track::default() }, None, false), "Jan 26 '20–Feb 4 '20");

        let exact28 = "a".repeat(28);
        let over28 = format!("{exact28}b");
        assert_eq!(
            metadata_summary(&Track::default(), Some(&TrackExtra { rereads: Some(0), notes: Some("   ".into()) }), true),
            ""
        );
        assert_eq!(
            metadata_summary(&Track::default(), Some(&TrackExtra { rereads: None, notes: Some(exact28.clone()) }), true),
            format!("\"{exact28}\"")
        );
        assert_eq!(
            metadata_summary(&Track::default(), Some(&TrackExtra { rereads: None, notes: Some(over28) }), true),
            format!("\"{exact28}…\"")
        );
    }
}
