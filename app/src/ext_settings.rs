//! An extension's own settings (content rating, image quality, mirrors...), drawn from what it declares.
//! Values live in the host under `source_<id>`, where Mihon keeps them too.

use crate::catalog::chip;
use crate::extensions::site_of;
use crate::input::{InputEvent, TextInput};
use crate::registry::Registry;
use crate::store::Store;
use crate::{Source, theme, u, ui};
use gpui::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window, div, prelude::FluentBuilder, rgb,
};
use serde_json::{Value, json};
use std::collections::HashMap;

pub struct Close;

fn is_secret_pref(p: &Value) -> bool {
    if p["secret"].as_bool() == Some(true) {
        return true;
    }
    let key = p["key"].as_str().unwrap_or_default().to_ascii_lowercase();
    let title = p["title"].as_str().unwrap_or_default().to_ascii_lowercase();
    let hay = format!("{key} {title}");
    for needle in [
        "password",
        "passwd",
        "passphrase",
        "api_key",
        "apikey",
        "api key",
        "secret",
        "access_token",
        "refresh_token",
        "auth_token",
        "bearer",
        "cookie",
        "webhook",
        "client_secret",
        "private_key",
        "authorization",
    ] {
        if hay.contains(needle) {
            return true;
        }
    }
    hay.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| matches!(w, "token" | "jwt" | "pin" | "pass"))
}

pub struct ExtSettings {
    /// One per language the extension offers. Each keeps its own settings.
    sources: Vec<Source>,
    picked: usize,
    store: Entity<Store>,
    pkg: String,
    shown: Vec<String>,
    /// True when the extension splits into multiple sites sharing one package language list.
    shared: bool,
    prefs: Vec<Value>,
    status: SharedString,
    /// True when any setting or language toggle was changed while the drawer was open.
    pub changed: bool,
    /// Optional subtitle shown beneath the drawer title.
    pub note: SharedString,
    scroll: gpui::ScrollHandle,
    load_gen: u64,
    texts: HashMap<String, Entity<TextInput>>,
    secret_keys: std::collections::HashSet<String>,
    last_saved_texts: HashMap<String, String>,
    confirmed_vals: HashMap<String, Value>,
    confirmed_seq: HashMap<String, u64>,
    write_seq: HashMap<String, u64>,
    next_write_seq: u64,
    inflight_writes: usize,
    closing: bool,
    last_enabled_seq: u64,
    saved_keys: HashMap<String, u64>,
    saved_seq: u64,
    _subs: Vec<Subscription>,
}

impl EventEmitter<Close> for ExtSettings {}

impl ExtSettings {
    /// Opens settings for `pkg`, optionally narrowed to one `site` and starting on source id `at`.
    pub fn open(
        registry: &Entity<Registry>,
        store: &Entity<Store>,
        pkg: &str,
        site: Option<&str>,
        at: Option<&str>,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        let r = registry.read(cx);
        let shown = r.enabled_languages(pkg, store.read(cx));
        let mut infos: Vec<_> = r
            .sources
            .iter()
            .filter(|s| s.pkg == pkg && site.is_none_or(|n| site_of(&s.name) == n))
            .cloned()
            .collect();
        infos.sort_by(|a, b| {
            (!shown.contains(&a.lang))
                .cmp(&(!shown.contains(&b.lang)))
                .then_with(|| crate::registry::lang_sort_key(&a.lang).cmp(&crate::registry::lang_sort_key(&b.lang)))
        });
        let sources: Vec<_> = infos.iter().filter_map(|s| r.source(&s.id)).collect();
        if sources.is_empty() {
            return None;
        }
        let picked = sources.iter().position(|s| Some(s.id.as_str()) == at).unwrap_or(0);
        let shared = site.is_some();
        let (store, pkg) = (store.clone(), pkg.to_string());
        Some(cx.new(|cx| {
            let mut this = ExtSettings {
                scroll: Default::default(),
                load_gen: 0,
                sources,
                picked,
                store,
                pkg,
                shown,
                shared,
                prefs: vec![],
                status: "Loading…".into(),
                changed: false,
                note: "".into(),
                texts: HashMap::new(),
                secret_keys: std::collections::HashSet::new(),
                last_saved_texts: HashMap::new(),
                confirmed_vals: HashMap::new(),
                confirmed_seq: HashMap::new(),
                write_seq: HashMap::new(),
                next_write_seq: 0,
                inflight_writes: 0,
                closing: false,
                last_enabled_seq: 0,
                saved_keys: HashMap::new(),
                saved_seq: 0,
                _subs: vec![],
            };
            this.load(cx);
            this
        }))
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub fn new(sources: Vec<Source>, shown: Vec<String>, pkg: String, store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let mut this = ExtSettings {
            scroll: Default::default(),
            load_gen: 0,
            sources,
            picked: 0,
            store,
            pkg,
            shown,
            shared: false,
            prefs: vec![],
            status: "Loading…".into(),
            changed: false,
            note: "".into(),
            texts: HashMap::new(),
            secret_keys: std::collections::HashSet::new(),
            last_saved_texts: HashMap::new(),
            confirmed_vals: HashMap::new(),
            confirmed_seq: HashMap::new(),
            write_seq: HashMap::new(),
            next_write_seq: 0,
            inflight_writes: 0,
            closing: false,
            last_enabled_seq: 0,
            saved_keys: HashMap::new(),
            saved_seq: 0,
            _subs: vec![],
        };
        this.load(cx);
        this
    }

    fn source(&self) -> Option<Source> {
        self.sources.get(self.picked).or_else(|| self.sources.first()).cloned()
    }

    fn clear_fields(&mut self) {
        self.prefs.clear();
        self.texts.clear();
        self.secret_keys.clear();
        self.last_saved_texts.clear();
        self.confirmed_vals.clear();
        self.confirmed_seq.clear();
        self.write_seq.clear();
        self.last_enabled_seq = 0;
        self._subs.clear();
        self.saved_keys.clear();
        self.scroll.set_offset(Default::default());
    }

    pub fn flush_dirty_texts(&mut self, cx: &mut Context<Self>) {
        let dirty: Vec<(String, String)> = self
            .texts
            .iter()
            .filter_map(|(k, input)| {
                let text = input.read(cx).text.clone();
                if self.last_saved_texts.get(k).map(String::as_str) != Some(text.as_str()) {
                    Some((k.clone(), text))
                } else {
                    None
                }
            })
            .collect();
        for (k, text) in dirty {
            self.set(&k, json!(text), cx);
        }
    }

    pub fn close_with_flush(&mut self, cx: &mut Context<Self>) {
        if self.closing {
            // Second Close/Escape dismisses immediately even if a host write is still pending.
            cx.emit(Close);
            return;
        }
        self.flush_dirty_texts(cx);
        if self.inflight_writes == 0 {
            cx.emit(Close);
        } else {
            self.closing = true;
            self.status = "Saving…".into();
            cx.notify();
        }
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.load_gen = self.load_gen.wrapping_add(1);
        let generation = self.load_gen;
        let Some(source) = self.source() else {
            self.clear_fields();
            self.status = "This extension has no sources.".into();
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = source.call(cx, "settings", json!({})).await;
            let _ = this.update(cx, |this, cx| {
                if this.load_gen != generation {
                    return;
                }
                match result {
                    Ok(Value::Array(list)) => {
                        this.status = if list.is_empty() { "This extension has no settings.".into() } else { "".into() };
                        this.set_prefs(list, cx);
                    }
                    Ok(_) => {
                        this.clear_fields();
                        this.status = "This extension has no settings.".into();
                    }
                    Err(e) => {
                        this.clear_fields();
                        this.status = e.into();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Text fields keep what's typed between redraws, saving on Enter or blur when modified.
    fn set_prefs(&mut self, list: Vec<Value>, cx: &mut Context<Self>) {
        self.texts.clear();
        self.secret_keys.clear();
        self.last_saved_texts.clear();
        self.confirmed_vals.clear();
        self.confirmed_seq.clear();
        self.write_seq.clear();
        self.last_enabled_seq = 0;
        self._subs.clear();
        self.saved_keys.clear();
        for p in &list {
            if let Some(k) = p["key"].as_str() {
                self.confirmed_vals.insert(k.to_string(), p["value"].clone());
            }
        }
        for p in list.iter().filter(|p| p["type"] == "text") {
            let key = p["key"].as_str().unwrap_or_default().to_string();
            let value = p["value"].as_str().unwrap_or_default().to_string();
            let secret = is_secret_pref(p);
            if secret {
                self.secret_keys.insert(key.clone());
            }
            let initial = value.clone();
            let input = cx.new(|cx| {
                let mut i = TextInput::new("Saves on Enter or blur", cx);
                i.text = value;
                i.icon = false;
                i.clear_on_escape = false;
                if secret {
                    i.set_secret(true);
                    i.set_sensitive(true);
                }
                i
            });
            let k = key.clone();
            self._subs.push(cx.subscribe(&input, move |this, input, ev: &InputEvent, cx| {
                if !matches!(ev, InputEvent::Submit | InputEvent::Blur) {
                    return;
                }
                let text = input.read(cx).text.clone();
                if this.last_saved_texts.get(&k).map(String::as_str) == Some(text.as_str()) {
                    return;
                }
                this.set(&k, json!(text), cx);
            }));
            self.last_saved_texts.insert(key.clone(), initial);
            self.texts.insert(key, input);
        }
        self.prefs = list;
    }

    /// Saves one value and updates it in place. Reloading right away can catch Kagane mid-refresh, and it drops values it can't see yet.
    fn set(&mut self, key: &str, value: Value, cx: &mut Context<Self>) {
        let Some(source) = self.source() else { return };
        let generation = self.load_gen;
        let source_id = source.id.clone();
        let key = key.to_string();
        self.next_write_seq = self.next_write_seq.wrapping_add(1);
        let wseq = self.next_write_seq;
        self.write_seq.insert(key.clone(), wseq);
        let sent_text = value.as_str().map(str::to_string);
        if let Some(p) = self.prefs.iter_mut().find(|p| p["key"] == key.as_str()) {
            p["value"] = value.clone();
        }
        if let Some(ref s) = sent_text {
            self.last_saved_texts.insert(key.clone(), s.clone());
        }
        self.inflight_writes += 1;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = source.call(cx, "setSetting", json!({ "key": key, "value": value.clone() })).await;
            let _ = this.update(cx, |this, cx| {
                this.inflight_writes = this.inflight_writes.saturating_sub(1);
                let confirmed_ok = matches!(&result, Ok(v) if !matches!(v, Value::Bool(false)));
                if confirmed_ok {
                    this.changed = true;
                }
                let emit_close = this.closing && this.inflight_writes == 0;
                if this.load_gen != generation || this.source().map(|s| s.id) != Some(source_id) {
                    if emit_close {
                        cx.emit(Close);
                    }
                    return;
                }
                let latest_for_key = this.write_seq.get(&key).copied() == Some(wseq);
                match result {
                    Ok(Value::Bool(false)) => {
                        if !latest_for_key {
                            if emit_close {
                                cx.emit(Close);
                            }
                            return;
                        }
                        let confirmed = this.confirmed_vals.get(&key).cloned();
                        if let (Some(prev), Some(p)) = (&confirmed, this.prefs.iter_mut().find(|p| p["key"] == key.as_str())) {
                            p["value"] = prev.clone();
                        }
                        if sent_text.is_some() {
                            let pt = confirmed.as_ref().and_then(Value::as_str).unwrap_or_default().to_string();
                            if let Some(inp) = this.texts.get(&key) {
                                inp.update(cx, |i, cx| {
                                    if sent_text.as_deref() == Some(i.text.as_str()) {
                                        i.set_text(pt.clone(), cx);
                                    }
                                });
                            }
                            this.last_saved_texts.insert(key.clone(), pt);
                        }
                        this.saved_keys.remove(&key);
                        this.status = "The extension didn't accept that value.".into();
                    }
                    Ok(reply) => {
                        let prev_cseq = this.confirmed_seq.get(&key).copied().unwrap_or(0);
                        if wseq >= prev_cseq {
                            this.confirmed_seq.insert(key.clone(), wseq);
                            this.confirmed_vals.insert(key.clone(), value);
                        }
                        if !latest_for_key {
                            if emit_close {
                                cx.emit(Close);
                            }
                            return;
                        }
                        if wseq >= this.last_enabled_seq {
                            this.last_enabled_seq = wseq;
                            apply_enabled(&mut this.prefs, &reply);
                        }
                        this.status = "".into();
                        this.saved_seq = this.saved_seq.wrapping_add(1);
                        let seq = this.saved_seq;
                        this.saved_keys.insert(key.clone(), seq);
                        let key_clear = key.clone();
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(std::time::Duration::from_millis(2400)).await;
                            let _ = this.update(cx, |this, cx| {
                                if this.saved_keys.get(&key_clear) == Some(&seq) {
                                    this.saved_keys.remove(&key_clear);
                                    cx.notify();
                                }
                            });
                        })
                        .detach();
                    }
                    Err(e) => {
                        if !latest_for_key {
                            if emit_close {
                                cx.emit(Close);
                            }
                            return;
                        }
                        let confirmed = this.confirmed_vals.get(&key).cloned();
                        if let (Some(prev), Some(p)) = (&confirmed, this.prefs.iter_mut().find(|p| p["key"] == key.as_str())) {
                            p["value"] = prev.clone();
                        }
                        if sent_text.is_some() {
                            let pt = confirmed.as_ref().and_then(Value::as_str).unwrap_or_default().to_string();
                            if let Some(inp) = this.texts.get(&key) {
                                inp.update(cx, |i, cx| {
                                    if sent_text.as_deref() == Some(i.text.as_str()) {
                                        i.set_text(pt.clone(), cx);
                                    }
                                });
                            }
                            this.last_saved_texts.insert(key.clone(), pt);
                        }
                        this.saved_keys.remove(&key);
                        this.status = e.into();
                    }
                }
                if emit_close {
                    cx.emit(Close);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn row(&self, p: &Value, cx: &mut Context<Self>) -> AnyElement {
        let key = p["key"].as_str().unwrap_or_default().to_string();
        let title = format_android_summary(p["title"].as_str().unwrap_or_default(), None);
        let kind = p["type"].as_str().unwrap_or_default();
        let enabled = p["enabled"].as_bool().unwrap_or(true);
        let is_saved = self.saved_keys.contains_key(&key);
        let strings = |k: &str| p[k].as_array().map(|a| a.iter().map(|v| v.as_str().unwrap_or_default().to_string()).collect::<Vec<_>>()).unwrap_or_default();
        let mut raw_summary = p["summary"].as_str().unwrap_or_default().to_string();
        if kind == "switch" {
            let alt = if p["value"].as_bool() == Some(true) { "summaryOn" } else { "summaryOff" };
            if let Some(s) = p[alt].as_str().filter(|s| !s.is_empty()) {
                raw_summary = s.to_string();
            }
        }
        // Single-pass Android formatting: unescapes `%%` -> `%` and fills `%s`/`%1$s` without corrupting `%%s`.
        let summary = if kind == "list" {
            let (entries, values) = (strings("entries"), strings("values"));
            let chosen = values.iter().position(|v| Some(v.as_str()) == p["value"].as_str()).and_then(|idx| entries.get(idx)).map(String::as_str);
            format_android_summary(&raw_summary, chosen)
        } else if kind == "text" {
            let is_secret = is_secret_pref(p) || self.secret_keys.contains(&key);
            let cur = if is_secret {
                p["value"].as_str().filter(|s| !s.is_empty()).map(|_| "••••••••")
            } else {
                p["value"].as_str()
            };
            format_android_summary(&raw_summary, cur)
        } else {
            format_android_summary(&raw_summary, None)
        };
        let control: AnyElement = match kind {
            "switch" => {
                let on = p["value"].as_bool().unwrap_or(false);
                let k = key.clone();
                ui::toggle_switch(SharedString::from(format!("sw-{key}")), on, None)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set(&k, json!(!on), cx);
                    }))
                    .into_any_element()
            }
            "seekbar" => {
                let min_v = p["min"].as_i64().unwrap_or(0);
                let max_v = p["max"].as_i64().unwrap_or(100).max(min_v);
                let step = p["increment"].as_i64().unwrap_or(1).max(1);
                let cur = p["value"].as_i64().unwrap_or(min_v).clamp(min_v, max_v);
                let k_dec = key.clone();
                let k_inc = key.clone();
                let k_drag = key.clone();
                let sid = self.sources.get(self.picked).map(|s| s.id.as_str()).unwrap_or("shared");
                let entity = cx.entity();
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(8.))
                    .child(
                        ui::action_button_compact(SharedString::from(format!("sb-dec-{key}")), "", ui::ButtonTone::Secondary)
                            .child(ui::minus_icon(10., theme::body()))
                            .tooltip(|_, cx| cx.new(|_| crate::Tip("Decrease".into())).into())
                            .when(cur <= min_v, |b| b.opacity(0.45))
                            .when(cur > min_v, |b| {
                                b.on_click(cx.listener(move |this, _, _, cx| {
                                    this.set(&k_dec, json!((cur - step).max(min_v)), cx);
                                }))
                            }),
                    )
                    .child(ui::range_slider(
                        SharedString::from(format!("sb-drag-{sid}-{key}")),
                        cur as f32,
                        min_v as f32,
                        max_v as f32,
                        step as f32,
                        180.,
                        move |next, _, cx| {
                            let next_i = next.round() as i64;
                            entity.update(cx, |this, cx| {
                                let live_cur = this
                                    .prefs
                                    .iter()
                                    .find(|p| p["key"].as_str() == Some(k_drag.as_str()))
                                    .and_then(|p| p["value"].as_i64())
                                    .unwrap_or(cur);
                                if next_i != live_cur {
                                    this.set(&k_drag, json!(next_i), cx);
                                }
                            });
                        },
                    ))
                    .child(
                        ui::action_button_compact(SharedString::from(format!("sb-inc-{key}")), "", ui::ButtonTone::Secondary)
                            .child(ui::plus_icon(10., theme::body()))
                            .tooltip(|_, cx| cx.new(|_| crate::Tip("Increase".into())).into())
                            .when(cur >= max_v, |b| b.opacity(0.45))
                            .when(cur < max_v, |b| {
                                b.on_click(cx.listener(move |this, _, _, cx| {
                                    this.set(&k_inc, json!((cur + step).min(max_v)), cx);
                                }))
                            }),
                    )
                    .child(
                        div()
                            .flex_none()
                            .min_w(u(40.))
                            .text_right()
                            .font_family(crate::fonts::mono())
                            .text_size(u(12.))
                            .text_color(rgb(theme::body()))
                            .child(format!("{cur}")),
                    )
                    .into_any_element()
            }
            "info" if p["clickable"].as_bool() == Some(true) => {
                let k = key.clone();
                ui::action_button_compact(SharedString::from(format!("info-btn-{key}")), "Open", ui::ButtonTone::Secondary)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set(&k, json!(true), cx);
                    }))
                    .into_any_element()
            }
            "list" | "multi" => {
                let (entries, values) = (strings("entries"), strings("values"));
                let chosen: Vec<String> = match &p["value"] {
                    Value::Array(a) => a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
                    v => v.as_str().map(|s| vec![s.to_string()]).unwrap_or_default(),
                };
                let multi = kind == "multi";
                div()
                    .flex()
                    .flex_wrap()
                    .gap(u(6.))
                    .children(entries.into_iter().zip(values).map(|(name, value)| {
                        let on = chosen.contains(&value);
                        let (k, chosen) = (key.clone(), chosen.clone());
                        chip(SharedString::from(format!("opt-{key}-{value}")), name, on).on_click(cx.listener(move |this, _, _, cx| {
                            if multi {
                                let mut set = chosen.clone();
                                if on {
                                    set.retain(|v| *v != value);
                                } else {
                                    set.push(value.clone());
                                }
                                this.set(&k, json!(set), cx)
                            } else if !on {
                                this.set(&k, json!(value), cx)
                            }
                        }))
                    }))
                    .into_any_element()
            }
            "text" => match self.texts.get(&key) {
                Some(input) if self.secret_keys.contains(&key) => {
                    let hidden = input.read(cx).secret;
                    let inp_toggle = input.clone();
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(u(6.))
                        .child(div().flex_1().min_w_0().child(input.clone()))
                        .child(
                            ui::icon_button(
                                SharedString::from(format!("ext-secret-eye-{key}")),
                                if hidden { "icons/eye.svg" } else { "icons/eye-off.svg" },
                                ui::ButtonTone::Secondary,
                                ui::ControlState::Normal,
                            )
                            .size(u(ui::CTRL_H))
                            .tooltip(move |_, cx| {
                                cx.new(|_| crate::Tip(if hidden { "Show value" } else { "Hide value" }.into())).into()
                            })
                            .on_click(cx.listener(move |_this, _, _, cx| {
                                inp_toggle.update(cx, |inp, cx| {
                                    inp.set_secret(!inp.secret);
                                    cx.notify();
                                });
                                cx.notify();
                            })),
                        )
                        .into_any_element()
                }
                Some(input) => input.clone().into_any_element(),
                None => div().into_any_element(),
            },
            _ => div().into_any_element(),
        };
        div()
            .py(u(14.))
            .flex()
            .flex_col()
            .gap(u(8.))
            .when(crate::design::resolved().edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                d.border_b_1().border_color(rgb(theme::rule()))
            })
            .when(!enabled, |d| d.opacity(0.5))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .child(div().min_w_0().font_weight(FontWeight::SEMIBOLD).child(title))
                    .when(is_saved, |d| d.child(ui::status_pill("Saved", ui::StatusTone::Ok))),
            )
            .when(!summary.is_empty(), |d| d.child(div().text_size(u(13.)).text_color(rgb(theme::muted())).child(summary)))
            .when_some(p["message"].as_str().filter(|_| kind == "text"), |d, m| {
                d.child(div().text_size(u(12.)).text_color(rgb(theme::faint())).child(format_android_summary(m, None)))
            })
            .when(!enabled, |d| d.child(div().text_size(u(12.)).text_color(rgb(theme::faint())).child("Not available yet. Another option may need to be on first, or browse the source once so the extension can load it.")))
            .when(enabled, |d| d.child(control))
            .into_any_element()
    }
}

impl Render for ExtSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let prefs = self.prefs.clone();
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut last_cat: Option<String> = None;
        for p in &prefs {
            let cat = p["category"].as_str().filter(|s| !s.trim().is_empty()).map(str::to_string);
            if let Some(ref c) = cat
                && last_cat.as_deref() != Some(c.as_str())
            {
                rows.push(
                    div()
                        .pt(u(16.))
                        .pb(u(2.))
                        .child(ui::section_label(c.clone(), None))
                        .into_any_element(),
                );
                last_cat = Some(c.clone());
            }
            rows.push(self.row(p, cx));
        }
        let status_tone = if self.status.is_empty() {
            None
        } else {
            Some(crate::settings::classify_note_tone(&self.status))
        };
        let pinned_banner = status_tone.and_then(|tone| {
            let toast_tone = match tone {
                crate::settings::NoteTone::Error => ui::ToastTone::Error,
                crate::settings::NoteTone::Warn => ui::ToastTone::Warn,
                _ => return None,
            };
            Some(
                div()
                    .mx(u(24.))
                    .mt(u(10.))
                    .child(ui::notice_banner(
                        self.status.clone(),
                        toast_tone,
                        "ext-settings-err-dismiss",
                        cx.listener(|this, _, _, cx| {
                            this.status = "".into();
                            cx.notify();
                        }),
                    )),
            )
        });
        let inline_info = matches!(status_tone, Some(crate::settings::NoteTone::Info));
        let name = self
            .source()
            .map(|s| if self.shared { site_of(&s.name) } else { s.name.clone() })
            .unwrap_or_default();
        let languages = (self.sources.len() > 1).then(|| {
            div().flex().flex_wrap().gap(u(6.)).pb(u(8.)).children(self.sources.iter().enumerate().map(|(i, s)| {
                chip(SharedString::from(format!("ext-lang-{}", s.id)), crate::registry::lang_label(&s.lang), i == self.picked).on_click(cx.listener(move |this, _, _, cx| {
                    if this.picked != i {
                        this.flush_dirty_texts(cx);
                        this.picked = i;
                        this.clear_fields();
                        this.status = "Loading…".into();
                        this.load(cx);
                        cx.notify();
                    }
                }))
            }))
        });
        let in_browse = (!self.shared && self.sources.len() > 1).then(|| {
            let lang = self.source().map(|s| s.lang).unwrap_or_default();
            let lang_lbl = crate::registry::lang_label(&lang);
            let on = self.shown.contains(&lang);
            let is_last_enabled = on && !self.sources.iter().any(|s| s.lang != lang && self.shown.contains(&s.lang));
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .pb(u(8.))
                .child(div().text_size(u(13.)).text_color(rgb(theme::muted())).child(format!("Show {lang_lbl} in Browse")))
                .child(
                    ui::disabled(ui::toggle_switch("in-browse", on, None), is_last_enabled)
                        .tooltip(move |_, cx| {
                            let tip = if is_last_enabled {
                                "At least one language must stay enabled in Browse."
                            } else if on {
                                "Hide this language in Browse"
                            } else {
                                "Show this language in Browse"
                            };
                            cx.new(|_| crate::Tip(tip.into())).into()
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if is_last_enabled {
                                return;
                            }
                            let mut langs = this.shown.clone();
                            if on {
                                langs.retain(|x| *x != lang);
                            } else {
                                langs.push(lang.clone());
                            }
                            // Keep at least one offered language enabled or the extension disappears from Browse.
                            if langs.iter().any(|l| this.sources.iter().any(|s| &s.lang == l)) && langs != this.shown {
                                this.shown = langs.clone();
                                this.changed = true;
                                let pkg = this.pkg.clone();
                                this.store.update(cx, |s, cx| s.set_languages(&pkg, langs, cx));
                                cx.notify();
                            }
                        })),
                )
        });
        let panel = ui::drawer_shell("ext-settings", 460.)
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .px(u(24.))
                    .pt(u(24.))
                    .pb(u(10.))
                    .border_b_1()
                    .border_color(rgb(theme::rule()))
                    .child(ui::modal_header(
                        format!("{name} settings"),
                        "ext-settings-close",
                        {
                            let ent = cx.entity();
                            move |_, _, cx| ent.update(cx, |this, cx| this.close_with_flush(cx))
                        },
                    )),
            )
            .when(!self.note.is_empty(), |d| {
                d.child(div().px(u(24.)).pt(u(10.)).pb(u(6.)).text_size(u(12.5)).text_color(rgb(theme::muted())).child(self.note.clone()))
            })
            .children(pinned_banner)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("ext-settings-scroll")
                            .track_scroll(&self.scroll)
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px(u(24.))
                            .pt(u(8.))
                            .pb(u(24.))
                            .children(languages)
                            .children(in_browse)
                            .when(inline_info, |d| {
                                d.child(div().py(u(10.)).text_size(u(13.)).text_color(rgb(theme::muted())).child(self.status.clone()))
                            })
                            .children(rows),
                    )
                    .child(crate::scrollbar("ext-settings-scroll", self.scroll.clone())),
            )
            .child(
                div()
                    .px(u(24.))
                    .py(u(12.))
                    .border_t_1()
                    .border_color(rgb(theme::rule()))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(u(8.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(u(12.))
                            .text_color(rgb(theme::muted()))
                            .child(if self.inflight_writes > 0 || self.closing {
                                "Saving…"
                            } else {
                                "Changes apply automatically"
                            }),
                    )
                    .child(
                        ui::action_button_compact("ext-settings-done", "Done", ui::ButtonTone::Secondary).on_click({
                            let ent = cx.entity();
                            move |_, _, cx| ent.update(cx, |this, cx| this.close_with_flush(cx))
                        }),
                    ),
            );
        div()
            .id("ext-settings-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .bg(theme::scrim(0x66))
            .flex()
            .justify_end()
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| this.close_with_flush(cx)))
            .on_mouse_down(gpui::MouseButton::Right, cx.listener(|this, _, _, cx| this.close_with_flush(cx)))
            .child(panel)
    }
}

/// Single-pass Android format-string substitution handling `%%`, `%s`, `%1$s`, and `%1$S`.
pub(crate) fn format_android_summary(template: &str, value: Option<&str>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut chars = template.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        match chars.peek().copied() {
            Some('%') => {
                chars.next();
                out.push('%');
            }
            Some(c @ ('s' | 'S')) => {
                chars.next();
                if let Some(v) = value {
                    out.push_str(v);
                } else {
                    out.push('%');
                    out.push(c);
                }
            }
            Some('1') => {
                let mut look = chars.clone();
                look.next();
                if look.next() == Some('$')
                    && let Some(c @ ('s' | 'S')) = look.next()
                {
                    chars.next();
                    chars.next();
                    chars.next();
                    if let Some(v) = value {
                        out.push_str(v);
                    } else {
                        out.push_str("%1$");
                        out.push(c);
                    }
                } else {
                    out.push('%');
                }
            }
            _ => out.push('%'),
        }
    }
    out
}

/// A saved option can switch others on or off, so take their new state from the host's reply.
fn apply_enabled(prefs: &mut [Value], reply: &Value) {
    let Some(flags) = reply["enabled"].as_object() else { return };
    for p in prefs {
        if let Some(on) = p["key"].as_str().and_then(|k| flags.get(k)) {
            p["enabled"] = on.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_option_updates_the_enabled_state_of_the_others() {
        let mut prefs = vec![json!({ "key": "merge", "value": true, "enabled": true }), json!({ "key": "official", "enabled": false })];
        apply_enabled(&mut prefs, &json!({ "enabled": { "merge": true, "official": true } }));
        assert_eq!(prefs[1]["enabled"], true);
        apply_enabled(&mut prefs, &json!(true));
        assert_eq!(prefs[1]["enabled"], true);
    }

    #[test]
    fn format_android_summary_handles_positional_and_escaped_percents() {
        assert_eq!(format_android_summary("Quality: %s", Some("High")), "Quality: High");
        assert_eq!(format_android_summary("Quality: %1$s (%1$S)", Some("High")), "Quality: High (High)");
        assert_eq!(format_android_summary("100%% of %s", Some("pages")), "100% of pages");
        assert_eq!(format_android_summary("Literal %%s stays", Some("High")), "Literal %s stays");
        assert_eq!(format_android_summary("Value: %1$s", Some("50%%")), "Value: 50%%");
        assert_eq!(format_android_summary("Unset: %1$s / %s", None), "Unset: %1$s / %s");
    }

    #[test]
    fn secret_pref_detection_masks_credentials_without_false_positives() {
        assert!(is_secret_pref(&json!({ "key": "custom", "title": "Misc", "secret": true })));
        assert!(is_secret_pref(&json!({ "key": "api_key", "title": "Key" })));
        assert!(is_secret_pref(&json!({ "key": "user_passwd", "title": "Login" })));
        assert!(is_secret_pref(&json!({ "key": "x", "title": "Session Cookie" })));
        assert!(is_secret_pref(&json!({ "key": "auth_token", "title": "Auth" })));
        assert!(!is_secret_pref(&json!({ "key": "image_quality", "title": "Image quality" })));
        assert!(!is_secret_pref(&json!({ "key": "mirror_url", "title": "Mirror domain" })));
        assert!(!is_secret_pref(&json!({ "key": "chapter_order", "title": "Bypass cache" })));
    }
}
