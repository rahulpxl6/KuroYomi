//! The tracking drawer: find a series on a tracker, then set its status, chapters and score.

use crate::covers::{Covers, Fetch, cover};
use crate::images::ImageCache;
use crate::input::{InputEvent, TextInput};
use crate::store::{Store, Track};
use crate::track::{self, Found};
use crate::{design, theme, u, ui};
use gpui::{
    AnyElement, AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window, div, prelude::FluentBuilder, rgb,
};
use std::collections::HashMap;

pub struct Close;

pub struct Tracking {
    store: Entity<Store>,
    /// The series' source id and url.
    key: (String, String),
    title: String,
    query: Entity<TextInput>,
    chapters: HashMap<i64, (Entity<TextInput>, String)>,
    scores: HashMap<i64, (Entity<TextInput>, String)>,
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

impl EventEmitter<Close> for Tracking {}

impl Tracking {
    pub fn new(store: Entity<Store>, cache: Entity<ImageCache>, key: (String, String), title: String, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| {
            let mut i = TextInput::new("Search by title or id:12345", cx);
            i.text = title.clone();
            i
        });
        let subs = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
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
        Tracking {
            scroll: Default::default(),
            store,
            key,
            title,
            query,
            chapters: HashMap::new(),
            scores: HashMap::new(),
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
        }
    }

    fn track(&self, tracker: i64, cx: &Context<Self>) -> Option<Track> {
        let s = self.store.read(cx).get(&self.key.0, &self.key.1)?;
        s.tracks.iter().find(|t| t.tracker == tracker).cloned()
    }

    fn search(&mut self, tracker: i64, cx: &mut Context<Self>) {
        let query = self.query.read(cx).text.trim().to_string();
        self.searching = Some(tracker);
        self.search_query = query;
        self.search_page = 1;
        self.search_cursor = None;
        self.search_has_next = false;
        self.results.clear();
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
                            this.results.extend(pg.items);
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
                        this.searching = None;
                        this.search_has_next = false;
                        this.search_cursor = None;
                        this.search_loading = false;
                        this.search_gen = this.search_gen.wrapping_add(1);
                        this.results.clear();
                        this.status = "".into();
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

    /// Pulls the latest remote progress for one linked tracker and optionally advances local read marks.
    fn refresh_tracker(&mut self, tracker: i64, cx: &mut Context<Self>) {
        let (Some(initial), Some(login)) = (self.track(tracker, cx), self.store.read(cx).login(tracker).cloned()) else { return };
        if self.store.read(cx).has_pending_track(tracker, initial.media_id) {
            self.status = format!("{} has unsent offline updates; retrying before refresh.", track::name(tracker)).into();
            self.store.update(cx, |s, cx| s.flush_track_queue(cx));
            cx.notify();
            return;
        }
        self.status = format!("Refreshing {}…", track::name(tracker)).into();
        cx.notify();
        let key = self.key.clone();
        cx.spawn(async move |this, cx| {
            let mut fetched = initial.clone();
            let (fresh, result) = cx
                .background_executor()
                .spawn(async move {
                    track::signed_in(tracker, login, |l| {
                        let found = track::fetch_progress(l, &mut fetched)?;
                        Ok(found.map(|()| fetched.clone()))
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(l) = fresh {
                    this.store.update(cx, |s, cx| s.update_login_tokens(tracker, l, cx));
                }
                match result {
                    Ok(Some(remote)) => {
                        let mut skipped = false;
                        this.store.update(cx, |s, cx| {
                            let current = s.get(&key.0, &key.1).and_then(|x| x.tracks.iter().find(|t| t.tracker == tracker));
                            let pending = s.has_pending_track(tracker, initial.media_id);
                            if track::should_apply_remote_track(&initial, current, pending) {
                                s.put_track(&key, remote, cx);
                                if s.prefs().track_two_way_sync {
                                    s.sync_tracks_to_local(&key.0, &key.1, cx);
                                }
                            } else {
                                skipped = true;
                            }
                        });
                        this.status = if skipped {
                            format!("Skipped {} refresh to keep newer local changes.", track::name(tracker)).into()
                        } else {
                            format!("Refreshed {}.", track::name(tracker)).into()
                        };
                    }
                    Ok(None) => {
                        this.status = format!("Not found on {} list.", track::name(tracker)).into();
                    }
                    Err(e) => {
                        this.status = e.message.into();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn sync_box(&mut self, t: &Track, cx: &mut Context<Self>) {
        let (tracker, text) = (t.tracker, (t.last_read as i64).to_string());
        if !self.chapters.contains_key(&tracker) {
            let input = cx.new(|cx| {
                let mut i = TextInput::new("0", cx);
                (i.icon, i.numeric, i.compact, i.text) = (false, true, true, text.clone());
                i
            });
            self._subs.push(cx.subscribe(&input, move |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Submit) {
                    this.commit_chapters(tracker, cx);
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

    fn commit_chapters(&mut self, tracker: i64, cx: &mut Context<Self>) {
        let (Some(t), Some(input)) = (self.track(tracker, cx), self.chapters.get(&tracker).map(|(i, _)| i.clone())) else { return };
        let n = input.read(cx).text.trim().parse::<u32>().map_or(t.last_read as i64, i64::from);
        if n != t.last_read as i64 {
            self.change(t, track::PushOpts::default(), |t| t.last_read = n as f32, cx);
        }
        let text = n.to_string();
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
                if matches!(ev, InputEvent::Submit) {
                    this.commit_score(tracker, cx);
                }
            }));
            self.scores.insert(tracker, (input, text.clone()));
        }
        let Some((input, synced)) = self.scores.get_mut(&tracker) else { return };
        input.update(cx, |i, _| {
            i.numeric = !decimal;
            i.decimal = decimal;
        });
        if !input.read(cx).is_composing() && input.read(cx).text == *synced && *synced != text {
            input.update(cx, |i, cx| i.set_text(text.clone(), cx));
            *synced = text;
        }
    }

    fn commit_score(&mut self, tracker: i64, cx: &mut Context<Self>) {
        // An untouched box holds a rounded score, so committing it would change the real one
        if self.scores.get(&tracker).is_some_and(|(i, synced)| i.read(cx).text == *synced) {
            return;
        }
        let (Some(t), Some(input)) = (self.track(tracker, cx), self.scores.get(&tracker).map(|(i, _)| i.clone())) else { return };
        let scale = self.score_scale(tracker, cx);
        if !matches!(scale, track::ScoreScale::Range { .. }) {
            return;
        }
        let raw = input.read(cx).text.clone();
        let score = scale.parse_range(&raw).unwrap_or(t.score);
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

    fn linked(&self, t: Track, cx: &mut Context<Self>) -> AnyElement {
        let r = design::resolved();
        let id = |name: &str, i: i64| SharedString::from(format!("{name}-{}-{i}", t.tracker));
        let status_label = track::statuses(t.tracker)
            .into_iter()
            .find(|(v, _)| *v == t.status)
            .map(|(_, l)| l)
            .unwrap_or("Reading");
        let statuses = track::statuses(t.tracker).into_iter().map(|(value, label)| {
            let t = t.clone();
            ui::filter_chip_compact(id("status", value), label, t.status == value)
                .on_click(cx.listener(move |this, _, _, cx| this.change(t.clone(), track::PushOpts::default(), |t| t.status = value, cx)))
        });
        let scale = self.score_scale(t.tracker, cx);
        let fmt = self.store.read(cx).login(t.tracker).map(|l| l.score_format.as_str()).unwrap_or("");
        let uses_stars = track::score_uses_stars(t.tracker, fmt);
        let score_summary = if t.score > 0. {
            match &scale {
                track::ScoreScale::Chips(opts) => {
                    let sel = scale.selected_chip(t.tracker, t.score);
                    opts.get(sel)
                        .map(|(l, _)| if uses_stars && sel > 0 { format!("{l}/5") } else { (*l).to_string() })
                        .unwrap_or_else(|| format!("{:.1}", t.score))
                }
                track::ScoreScale::Range { max, .. } => format!("{} / {}", scale.format_range(t.score), *max as i64),
            }
        } else {
            "Unrated".into()
        };
        let score_picker: AnyElement = match &scale {
            track::ScoreScale::Chips(opts) => {
                let selected = scale.selected_chip(t.tracker, t.score);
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
                let score_step = |name: &'static str, label: &'static str, dir: i32, t: &Track| {
                    let (t, scale) = (t.clone(), scale.clone());
                    ui::action_button_compact(id(name, 0), label, ui::ButtonTone::Secondary)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.change(t.clone(), track::PushOpts { score_dirty: true, ..Default::default() }, |t| t.score = scale.step_range(t.score, dir), cx)
                        }))
                };
                let clear = (t.score > 0.).then(|| {
                    let t = t.clone();
                    ui::action_button_compact(id("score-clear", 0), "Clear", ui::ButtonTone::Ghost)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.change(t.clone(), track::PushOpts { score_dirty: true, ..Default::default() }, |t| t.score = 0., cx)
                        }))
                });
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .child(score_step("score-less", "−", -1, &t))
                    .children(self.scores.get(&t.tracker).map(|(i, _)| div().w(u(72.)).font_family(crate::fonts::mono()).text_size(u(13.5)).child(i.clone())))
                    .child(div().font_family(crate::fonts::mono()).text_size(u(13.)).text_color(rgb(theme::muted())).child(format!("/ {max}")))
                    .child(score_step("score-more", "+", 1, &t))
                    .children(clear)
                    .into_any_element()
            }
        };
        let total = if t.total > 0 { t.total.to_string() } else { "?".into() };
        let step = |name: &'static str, label: &'static str, by: i64, t: &Track| {
            let t = t.clone();
            ui::action_button_compact(id(name, 0), label, ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| {
                this.change(t.clone(), track::PushOpts::default(), |t| t.last_read = (t.last_read as i64 + by).max(0) as f32, cx)
            }))
        };
        let (url, tracker) = (t.url.clone(), t.tracker);
        let label = |s: &'static str| div().font_family(crate::fonts::mono()).text_size(u(10.5)).text_color(rgb(theme::faint())).child(s);
        ui::apply_surface_rim(
            div()
                .p(u(12.))
                .rounded(u(r.radii.card))
                .bg(rgb(theme::panel_bg()))
                .flex()
                .flex_col()
                .gap(u(10.))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(u(6.))
                        .child(
                            div()
                                .id(id("open", 0))
                                .flex_1()
                                .min_w(u(100.))
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .hover(|s| s.underline())
                                .child(t.title.clone())
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                        )
                        .child(ui::status_pill("Synced", ui::StatusTone::Ok))
                        .child(ui::action_button_compact(id("refresh", 0), "Refresh", ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| this.refresh_tracker(tracker, cx))))
                        .child(ui::action_button_compact(id("change", 0), "Change", ui::ButtonTone::Secondary).on_click(cx.listener(move |this, _, _, cx| this.search(tracker, cx))))
                        .child(
                            ui::action_button_compact(id("remove", 0), "Unlink", ui::ButtonTone::Danger)
                                .tooltip(|_, cx| cx.new(|_| crate::Tip("Removes link locally; entry stays on site.".into())).into())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    // Local only, like Mihon's default. The site keeps its entry.
                                    let key = this.key.clone();
                                    this.store.update(cx, |s, cx| s.put_track(&key, Track { tracker, ..Track::default() }, cx));
                                    crate::sync::run(this.store.clone(), cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(u(6.))
                        .child(ui::tracker_metric_cell(status_label, ui::StatusTone::Neutral))
                        .child(ui::tracker_metric_cell(format!("Ch. {} / {total}", t.last_read as i64), ui::StatusTone::Accent))
                        .child(ui::tracker_metric_cell(
                            score_summary,
                            if t.score > 0. { ui::StatusTone::Warn } else { ui::StatusTone::Neutral },
                        )),
                )
                .child(label("STATUS"))
                .child(div().flex().flex_wrap().gap(u(6.)).children(statuses))
                .child(label("CHAPTERS"))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .child(step("less", "−", -1, &t))
                        .children(self.chapters.get(&t.tracker).map(|(i, _)| div().w(u(72.)).font_family(crate::fonts::mono()).text_size(u(13.5)).child(i.clone())))
                        .child(div().font_family(crate::fonts::mono()).text_size(u(13.)).text_color(rgb(theme::muted())).child(format!("/ {total}")))
                        .child(step("more", "+", 1, &t)),
                )
                .child(label("SCORE"))
                .child(score_picker),
            &r,
            r.radii.card,
        )
        .into_any_element()
    }

    fn results(&mut self, tracker: i64, cx: &mut Context<Self>) -> AnyElement {
        let mut rows = vec![];
        for (i, f) in self.results.clone().into_iter().enumerate() {
            // Only web addresses, since the fetch would also read a local path
            let url = Some(f.cover.as_str()).filter(|u| u.starts_with("https://"));
            let image = self.covers.get(&self.cache, Some(Fetch::Thumb), url, |t: &mut Tracking| &mut t.covers, cx);
            let found = f.clone();
            let detail = [f.kind.clone(), f.year.clone(), if f.chapters > 0 { format!("{} chapters", f.chapters) } else { String::new() }]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            rows.push(div()
                .id(SharedString::from(format!("found-{tracker}-{i}")))
                .flex()
                .items_center()
                .gap(u(12.))
                .py(u(9.))
                .px(u(10.))
                .rounded(u(design::resolved().radii.btn))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::hover())))
                .child(div().flex_none().rounded(u(design::resolved().radii.badge)).when(design::resolved().edge_style != design::EdgeStyle::SolidFill, |d| {
                    d.border_1().border_color(ui::control_border_color(&design::resolved()))
                }).child(cover(image, "", 44., 64., 0)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_size(u(14.)).font_weight(FontWeight::MEDIUM).line_clamp(2).child(f.title.clone()))
                        .child(div().text_size(u(12.)).text_color(rgb(theme::muted())).child(detail)),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.bind(tracker, found.clone(), cx))));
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
            .children(rows)
            .when(self.search_has_next && !self.results.is_empty(), |d| {
                d.child(
                    ui::action_button_compact(
                        SharedString::from(format!("load-more-{tracker}")),
                        if self.search_loading { "Loading…" } else { "Load more" },
                        ui::ButtonTone::Secondary,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.load_more_search(tracker, cx))),
                )
            })
            .into_any_element()
    }
}

impl Render for Tracking {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (error, queued) = {
            let s = self.store.read(cx);
            (s.track_error.clone(), s.pending_track_count())
        };
        for tracker in track::TRACKERS.into_iter().filter(|t| track::configured(*t)) {
            if let Some(t) = self.track(tracker, cx) {
                self.sync_box(&t, cx);
                self.sync_score_box(&t, cx);
            }
        }
        let sections: Vec<AnyElement> = track::TRACKERS
            .into_iter()
            .filter(|t| track::configured(*t))
            .map(|tracker| {
                let signed_in = self.store.read(cx).login(tracker).is_some();
                let body = if self.searching == Some(tracker) {
                    self.results(tracker, cx)
                } else if let Some(t) = self.track(tracker, cx) {
                    self.linked(t, cx)
                } else if signed_in {
                    ui::action_button_compact(SharedString::from(format!("find-{tracker}")), format!("Find on {}", track::name(tracker)), ui::ButtonTone::AccentText)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let title = this.title.clone();
                            this.query.update(cx, |i, cx| i.set_text(title, cx));
                            this.search(tracker, cx)
                        }))
                        .into_any_element()
                } else {
                    div().text_size(u(13.)).text_color(rgb(theme::muted())).child(format!("Sign in to {} in Settings to track this series.", track::name(tracker))).into_any_element()
                };
                div()
                    .py(u(16.))
                    .flex()
                    .flex_col()
                    .gap(u(12.))
                    .border_b_1()
                    .border_color(rgb(theme::rule()))
                    .child(div().text_size(u(15.)).font_weight(FontWeight::SEMIBOLD).child(track::name(tracker)))
                    .child(body)
                    .into_any_element()
            })
            .collect();
        ui::drawer_shell("tracking", 440.)
            .w_full()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                for tracker in this.chapters.keys().copied().collect::<Vec<_>>() {
                    this.commit_chapters(tracker, cx);
                }
                for tracker in this.scores.keys().copied().collect::<Vec<_>>() {
                    this.commit_score(tracker, cx);
                }
            }))
            .absolute()
            .top_0()
            .right_0()
            .bottom_0()
            .left_0()
            .child(
                div()
                    .px(u(24.))
                    .pt(u(24.))
                    .pb(u(8.))
                    .flex()
                    .items_center()
                    .child(div().flex_1().min_w_0().truncate().text_size(u(17.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::text())).child("Tracking"))
                    .child(ui::action_button_compact("tracking-close", "Close", ui::ButtonTone::Secondary).on_click(cx.listener(|_, _, _, cx| cx.emit(Close)))),
            )
            .child(
                div()
                    .id("tracking-scroll")
                    .track_scroll(&self.scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(u(24.))
                    .pb(u(24.))
                    .when(!self.status.is_empty(), |d| d.child(div().py(u(8.)).text_size(u(13.)).text_color(rgb(theme::accent_text())).child(self.status.clone())))
                    .when(queued > 0, |d| {
                        let label = if queued == 1 {
                            "1 tracker update queued for retry.".to_string()
                        } else {
                            format!("{queued} tracker updates queued for retry.")
                        };
                        d.child(div().py(u(6.)).text_size(u(12.5)).text_color(rgb(theme::warning())).child(label))
                    })
                    .when_some(error, |d, e| d.child(div().py(u(8.)).text_size(u(13.)).text_color(rgb(theme::accent_text())).child(e)))
                    .children(sections)
                    .child(div().pt(u(14.)).text_size(u(12.)).text_color(rgb(theme::faint())).child(
                        "Chapters you read here update your list there. Tracking syncs with your phone through SyncYomi.",
                    )),
            )
            .child(crate::scrollbar("tracking-scroll", self.scroll.clone()))
    }
}
