//! A source's search filters, drawn as a side panel in Browse and Migrate.
//! The host sends them as JSON and the same JSON goes back with each search.

use crate::design::Variant;
use crate::input::TextInput;
use crate::{theme, u};
use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, div, rgb,
};
use serde_json::{Value, json};
use std::collections::HashMap;

/// A top-level index, and an index inside its group.
pub type Path = (usize, Option<usize>);

/// A page with a filters drawer.
pub trait Filtered: Sized + 'static {
    fn set_filter(&mut self, p: Path, value: usize, cx: &mut Context<Self>);
    fn set_filter_state(&mut self, p: Path, state: Value, cx: &mut Context<Self>);
    fn apply_filters(&mut self, cx: &mut Context<Self>);
    fn reset_filters(&mut self, cx: &mut Context<Self>);
    fn close_filters(&mut self, cx: &mut Context<Self>);
    fn retry_filters(&mut self, _cx: &mut Context<Self>) {}
}

pub fn get_mut(filters: &mut [Value], (i, j): Path) -> Option<&mut Value> {
    let f = filters.get_mut(i)?;
    match j {
        Some(j) => f["filters"].get_mut(j),
        None => Some(f),
    }
}

pub fn paths(filters: &[Value]) -> Vec<(Path, &Value)> {
    filters
        .iter()
        .enumerate()
        .flat_map(|(i, f)| {
            std::iter::once(((i, None), f))
                .chain(f["filters"].as_array().into_iter().flatten().enumerate().map(move |(j, c)| ((i, Some(j)), c)))
        })
        .collect()
}

pub fn text_inputs<V: 'static>(filters: &[Value], cx: &mut Context<V>) -> (HashMap<Path, Entity<TextInput>>, Vec<gpui::Subscription>) {
    let mut map = HashMap::new();
    let mut subs = Vec::new();
    for (p, f) in paths(filters) {
        if f["type"] == "text" {
            let name = f["name"].as_str().unwrap_or("").to_string();
            let state = f["state"].as_str().unwrap_or("").to_string();
            let input = cx.new(|cx| {
                let mut t = TextInput::new(name, cx);
                t.icon = false;
                t.set_text(state, cx);
                t
            });
            subs.push(cx.observe(&input, |_, _, cx| cx.notify()));
            map.insert(p, input);
        } else if f["type"] == "group"
            && let Some(children) = f["filters"].as_array()
            && children.len() >= 12
            && children.iter().all(|c| matches!(c["type"].as_str(), Some("checkbox" | "tristate")))
        {
            let gname = f["name"].as_str().unwrap_or("items").to_lowercase();
            let input = cx.new(|cx| {
                let mut t = TextInput::new(format!("Filter {gname}…"), cx);
                t.compact = true;
                t
            });
            subs.push(cx.observe(&input, |_, _, cx| cx.notify()));
            map.insert(p, input);
        }
    }
    (map, subs)
}

#[cfg(test)]
pub fn changed(filters: &[Value], defaults: &[Value]) -> usize {
    changed_with_inputs(filters, defaults, &HashMap::new())
}

/// Like `changed`, but peeks live `TextInput` strings without mutating `filters` during render.
pub fn changed_with_inputs(filters: &[Value], defaults: &[Value], live_texts: &HashMap<Path, String>) -> usize {
    let is_structural = |v: &Value| matches!(v["type"].as_str(), Some("group" | "header" | "separator"));
    let a = paths(filters);
    let b: HashMap<Path, &Value> = paths(defaults).into_iter().collect();
    let mut n = 0usize;
    for (p, x) in &a {
        if is_structural(x) {
            continue;
        }
        let live_val;
        let x_state = if x["type"] == "text"
            && let Some(t) = live_texts.get(p)
        {
            live_val = json!(t);
            &live_val
        } else {
            &x["state"]
        };
        match b.get(p) {
            Some(y) if !is_structural(y) => {
                let differs = if x["type"] != y["type"] {
                    true
                } else if x["type"] == "text" {
                    x_state.as_str().unwrap_or("") != y["state"].as_str().unwrap_or("")
                } else {
                    x_state != &y["state"]
                };
                if differs {
                    n += 1;
                }
            }
            Some(_) => {}
            None => n += 1,
        }
    }
    let a_paths: std::collections::HashSet<Path> = a.iter().map(|(p, _)| *p).collect();
    for (p, y) in b {
        if !is_structural(y) && !a_paths.contains(&p) {
            n += 1;
        }
    }
    n
}

/// `value` is the chip's option, for select and sort.
pub fn next_state(f: &Value, value: usize) -> Value {
    match f["type"].as_str() {
        Some("checkbox") => json!(!f["state"].as_bool().unwrap_or(false)),
        Some("tristate") => json!((f["state"].as_u64().unwrap_or(0) + 1) % 3),
        Some("select") => json!(value),
        // Picking the current sort flips it. Another sort starts descending, like Mihon.
        Some("sort") => match f["state"]["index"].as_u64() {
            Some(i) if i as usize == value => json!({ "index": value, "ascending": !f["state"]["ascending"].as_bool().unwrap_or(false) }),
            _ => json!({ "index": value, "ascending": false }),
        },
        _ => f["state"].clone(),
    }
}

use gpui::prelude::FluentBuilder;

fn filter_chip_radius(r: &crate::design::ResolvedDesign) -> f32 {
    if r.families.filters == Variant::C { r.radii.ctrl } else { r.radii.pill }
}

fn filter_chip_height(r: &crate::design::ResolvedDesign) -> f32 {
    if r.families.filters == Variant::B { crate::ui::CHIP_H + 2. } else { crate::ui::CHIP_H }
}

fn filter_chip_px(r: &crate::design::ResolvedDesign) -> f32 {
    match r.families.filters {
        Variant::B => 14.,
        Variant::C => 11.,
        _ => 12.,
    }
}

fn filter_chip_gap(r: &crate::design::ResolvedDesign) -> f32 {
    if r.families.filters == Variant::B { 8. } else { 6. }
}

fn v1_pill_chip(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, on: bool, solid: bool, check_icon: bool) -> gpui::Stateful<gpui::Div> {
    let r = crate::design::resolved();
    let text = label.into();
    let tip = text.clone();
    let base = div()
        .id(id)
        .flex_none()
        .max_w_full()
        .h(u(filter_chip_height(&r)))
        .px(u(filter_chip_px(&r)))
        .rounded(u(filter_chip_radius(&r)))
        .flex()
        .items_center()
        .gap(u(6.))
        .font_family(crate::fonts::sans())
        .text_size(u(12.5))
        .cursor_pointer()
        .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into());
    let base = if on && solid {
        let fill = theme::accent();
        base.bg(rgb(fill))
            .text_color(rgb(theme::on(fill)))
            .font_weight(FontWeight::MEDIUM)
            .when(check_icon, |d| d.child(crate::check(12., theme::on(fill))))
    } else if on {
        let fill = if r.edge_style == crate::design::EdgeStyle::SolidFill {
            rgb(theme::wash())
        } else {
            theme::wash_rgba(theme::accent())
        };
        base.bg(fill)
            .text_color(rgb(theme::accent_text()))
            .font_weight(FontWeight::MEDIUM)
            .when(check_icon, |d| d.child(crate::check(12., theme::accent_text())))
    } else {
        let show_border = r.edge_style != crate::design::EdgeStyle::SolidFill;
        base.bg(theme::with_alpha(theme::text(), 0x0C))
            .when(show_border, |d| {
                d.border_1().border_color(theme::with_alpha(theme::text(), 0x26))
            })
            .text_color(rgb(theme::muted()))
            .hover(move |s| {
                let s = s.bg(rgb(theme::hover())).text_color(rgb(theme::text()));
                if show_border {
                    s.border_color(theme::with_alpha(theme::text(), 0x42))
                } else {
                    s
                }
            })
    };
    base.child(div().min_w_0().truncate().child(text))
}

fn exclude_pill_chip(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>) -> gpui::Stateful<gpui::Div> {
    let r = crate::design::resolved();
    let text = label.into();
    let tip: SharedString = format!("Excluded: {text} (click to clear)").into();
    div()
        .id(id)
        .flex_none()
        .max_w_full()
        .h(u(filter_chip_height(&r)))
        .px(u(filter_chip_px(&r)))
        .rounded(u(filter_chip_radius(&r)))
        .flex()
        .items_center()
        .gap(u(6.))
        .bg(if r.edge_style == crate::design::EdgeStyle::SolidFill {
            rgb(theme::danger_wash())
        } else {
            theme::wash_rgba(theme::danger())
        })
        .text_color(rgb(theme::danger_text()))
        .font_family(crate::fonts::sans())
        .text_size(u(12.5))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
        .child(gpui::svg().path("icons/close.svg").flex_none().size(u(11.)).text_color(rgb(theme::danger_text())))
        .child(
            div()
                .min_w_0()
                .truncate()
                .when(r.drawer_genre_exclude_strikethrough, |d| d.line_through())
                .child(text),
        )
}

fn switcher_row<V: Filtered>(
    p: Path,
    name: &str,
    active_val: u64,
    opts: &[(u64, &'static str)],
    on_pick: impl Fn(u64, &mut V, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> gpui::Div {
    let r = crate::design::resolved();
    let e = cx.entity().downgrade();
    let track_r = if r.families.filters == Variant::B { r.radii.pill } else { r.radii.ctrl };
    let seg_r = if r.families.filters == Variant::B { r.radii.pill } else { r.radii.btn };
    let on_pick = std::rc::Rc::new(on_pick);
    let track = div()
        .flex_none()
        .p(u(3.))
        .rounded(u(track_r))
        .bg(theme::with_alpha(theme::text(), 0x0A))
        .flex()
        .items_center()
        .gap(u(2.))
        .children(opts.iter().map(|&(val, lbl)| {
            let active = active_val == val;
            let e = e.clone();
            let on_pick = on_pick.clone();
            div()
                .id(id(p, val as usize))
                .h(u(24.))
                .px(u(10.))
                .rounded(u(seg_r))
                .flex()
                .items_center()
                .justify_center()
                .font_family(crate::fonts::sans())
                .text_size(u(12.))
                .cursor_pointer()
                .when(active && val == 0, |d| {
                    d.bg(rgb(theme::surface()))
                        .when(r.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                            d.border_1().border_color(crate::ui::control_border_color(&r))
                        })
                        .text_color(rgb(theme::text()))
                        .font_weight(FontWeight::MEDIUM)
                })
                .when(active && val == 1, |d| {
                    if r.drawer_genre_include_solid {
                        let fill = theme::accent();
                        d.bg(rgb(fill))
                            .text_color(rgb(theme::on(fill)))
                            .font_weight(FontWeight::MEDIUM)
                    } else {
                        d.bg(if r.edge_style == crate::design::EdgeStyle::SolidFill {
                            rgb(theme::wash())
                        } else {
                            theme::wash_rgba(theme::accent())
                        })
                        .text_color(rgb(theme::accent_text()))
                        .font_weight(FontWeight::MEDIUM)
                    }
                })
                .when(active && val == 2, |d| {
                    d.bg(if r.edge_style == crate::design::EdgeStyle::SolidFill {
                        rgb(theme::danger_wash())
                    } else {
                        theme::wash_rgba(theme::danger())
                    })
                    .text_color(rgb(theme::danger_text()))
                    .font_weight(FontWeight::MEDIUM)
                })
                .when(!active, |d| {
                    d.text_color(rgb(theme::muted()))
                        .hover(|s| s.text_color(rgb(theme::text())))
                })
                .child(lbl)
                .on_click(move |_: &gpui::ClickEvent, _: &mut gpui::Window, cx: &mut gpui::App| {
                    let on_pick = on_pick.clone();
                    let _ = e.update(cx, |this, cx| on_pick(val, this, cx));
                })
        }));
    let tip: SharedString = name.to_string().into();
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(u(12.))
        .child(
            div()
                .id(id(p, 99))
                .min_w_0()
                .truncate()
                .text_size(u(13.))
                .text_color(rgb(theme::body()))
                .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                .child(name.to_string()),
        )
        .child(track)
}

fn tri_switcher<V: Filtered>(p: Path, name: &str, state: u64, cx: &mut Context<V>) -> gpui::Div {
    let clamped = if state <= 2 { state } else { 0 };
    switcher_row(
        p,
        name,
        clamped,
        &[(0, "Any"), (1, "In"), (2, "Out")],
        move |val, this, cx| this.set_filter_state(p, json!(val), cx),
        cx,
    )
}

/// Standalone boolean `Filter.CheckBox` uses an honest 2-state `Off / On` `8px` switcher
/// because Mihon's `Filter.CheckBox` host protocol only accepts `true`/`false`.
fn bool_switcher<V: Filtered>(p: Path, name: &str, on: bool, cx: &mut Context<V>) -> gpui::Div {
    switcher_row(
        p,
        name,
        u64::from(on),
        &[(0, "Off"), (1, "On")],
        move |val, this, cx| this.set_filter_state(p, json!(val == 1), cx),
        cx,
    )
}

fn title(name: &str) -> impl IntoElement {
    div().text_size(u(13.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::text())).child(name.to_string())
}

fn id(p: Path, k: usize) -> SharedString {
    format!("f{}-{}-{k}", p.0, p.1.map_or(-1, |j| j as i64)).into()
}

fn control<V: Filtered>(p: Path, f: &Value, inputs: &HashMap<Path, Entity<TextInput>>, in_chip_group: bool, cx: &mut Context<V>) -> AnyElement {
    let name = f["name"].as_str().unwrap_or("");
    let e = cx.entity().downgrade();
    let set = |k: usize, _: &mut Context<V>| {
        let e = e.clone();
        move |_: &gpui::ClickEvent, _: &mut gpui::Window, cx: &mut gpui::App| {
            let _ = e.update(cx, |this, cx| this.set_filter(p, k, cx));
        }
    };
    let options = |f: &Value| f["values"].as_array().cloned().unwrap_or_default();
    match f["type"].as_str().unwrap_or("") {
        "header" => div().pt(u(6.)).child(crate::ui::section_label(name.to_string(), None)).into_any_element(),
        "separator" => div()
            .h(u(1.))
            .bg(if crate::design::resolved().edge_style == crate::design::EdgeStyle::SolidFill {
                gpui::rgba(0x00000000)
            } else {
                rgb(theme::rule())
            })
            .into_any_element(),
        "text" => div()
            .flex()
            .flex_col()
            .gap(u(8.))
            .child(title(name))
            .children(inputs.get(&p).cloned())
            .into_any_element(),
        "checkbox" => {
            let r = crate::design::resolved();
            let on = f["state"].as_bool().unwrap_or(false);
            if !in_chip_group {
                return bool_switcher(p, name, on, cx).into_any_element();
            }
            v1_pill_chip(id(p, 0), name.to_string(), on, r.drawer_genre_include_solid, true).on_click(set(0, cx)).into_any_element()
        }
        "tristate" => {
            let r = crate::design::resolved();
            let state = f["state"].as_u64().unwrap_or(0);
            if !in_chip_group {
                return tri_switcher(p, name, state, cx).into_any_element();
            }
            let c = match state {
                1 => v1_pill_chip(id(p, 0), name.to_string(), true, r.drawer_genre_include_solid, true),
                2 => exclude_pill_chip(id(p, 0), name.to_string()),
                _ => v1_pill_chip(id(p, 0), name.to_string(), false, false, false),
            };
            c.on_click(set(0, cx)).into_any_element()
        }
        kind @ ("select" | "sort") => {
            let values = options(f);
            let (current, ascending) = match kind {
                "select" => (f["state"].as_u64().map(|v| v as usize), false),
                _ => (f["state"]["index"].as_u64().map(|v| v as usize), f["state"]["ascending"].as_bool().unwrap_or(false)),
            };
            let mut seen_opts = std::collections::HashSet::new();
            let chips: Vec<_> = values
                .iter()
                .enumerate()
                .filter_map(|(k, v)| {
                    let label = v.as_str().unwrap_or("").to_string();
                    let norm = label.trim().to_ascii_lowercase();
                    if !norm.is_empty() && !seen_opts.insert(norm) && current != Some(k) {
                        return None;
                    }
                    let on = current == Some(k);
                    let chip = v1_pill_chip(id(p, k), label, on, false, false)
                        .when(kind == "sort" && on, |d| {
                            d.child(crate::ui::chevron_icon(
                                10.,
                                theme::accent_text(),
                                if ascending { crate::ui::ChevronDir::Up } else { crate::ui::ChevronDir::Down },
                            ))
                        })
                        .on_click(set(k, cx));
                    Some(chip)
                })
                .collect();
            let r = crate::design::resolved();
            div().flex().flex_col().gap(u(8.)).child(title(name)).child(div().flex().flex_wrap().gap(u(filter_chip_gap(&r))).children(chips)).into_any_element()
        }
        "group" => {
            let r = crate::design::resolved();
            let children: Vec<Value> = f["filters"].as_array().cloned().unwrap_or_default();
            // Groups of checkboxes/tristates (genres, tags) read best as one cloud of V1 pills.
            let chips = children.iter().all(|c| matches!(c["type"].as_str(), Some("checkbox" | "tristate")));
            let group_search = (chips && children.len() >= 12).then(|| inputs.get(&p).cloned()).flatten();
            let needle = group_search
                .as_ref()
                .map(|inp| crate::text_norm::fold_for_search(inp.read(cx).text.trim()))
                .unwrap_or_default();
            let mut seen_names = std::collections::HashSet::new();
            let items: Vec<_> = children
                .iter()
                .enumerate()
                .filter_map(|(j, c)| {
                    if chips {
                        let raw_name = c["name"].as_str().unwrap_or("");
                        let norm = raw_name.trim().to_ascii_lowercase();
                        let active = match c["type"].as_str() {
                            Some("checkbox") => c["state"].as_bool().unwrap_or(false),
                            Some("tristate") => c["state"].as_u64().unwrap_or(0) != 0,
                            _ => false,
                        };
                        let fresh = seen_names.insert(norm.clone());
                        if !norm.is_empty() && !fresh && !active {
                            return None;
                        }
                        if !needle.is_empty() && !active && !crate::text_norm::fold_for_search(raw_name).contains(&needle) {
                            return None;
                        }
                    }
                    Some(control((p.0, Some(j)), c, inputs, chips, cx))
                })
                .collect();
            let no_hits = chips && !needle.is_empty() && items.is_empty();
            let has_search = group_search.is_some();
            div()
                .flex()
                .flex_col()
                .gap(u(8.))
                .child(title(name))
                .children(group_search)
                .child(if chips {
                    if no_hits {
                        div().text_size(u(12.)).text_color(rgb(theme::muted())).child("No matching options.").into_any_element()
                    } else {
                        div()
                            .id(("flt-grp-chips", p.0))
                            .flex()
                            .flex_wrap()
                            .gap(u(filter_chip_gap(&r)))
                            .when(has_search, |d| d.max_h(u(260.)).overflow_y_scroll())
                            .children(items)
                            .into_any_element()
                    }
                } else {
                    div().flex().flex_col().gap(u(12.)).children(items).into_any_element()
                })
                .into_any_element()
        }
        _ => div().into_any_element(),
    }
}

/// Active Summary bar rendered at the top of the Filters drawer (`#19 D`).
pub fn summary_bar(active: usize, on_reset: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static) -> Option<gpui::Div> {
    let r = crate::design::resolved();
    if active == 0 || !r.overrides.show_filter_summary {
        return None;
    }
    let noun = if active == 1 { "filter" } else { "filters" };
    let label = format!("{active} active {noun}");
    let reset_btn = crate::ui::action_button_compact("filters-summary-reset", "Reset", crate::ui::ButtonTone::Secondary)
        .on_click(on_reset);
    let base = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(u(8.));
    let bar = match r.families.filters {
        Variant::Current => base
            .py(u(4.))
            .border_b_1()
            .border_color(rgb(theme::rule()))
            .child(
                div()
                    .font_family(crate::fonts::mono())
                    .text_size(u(12.))
                    .text_color(rgb(theme::muted()))
                    .child(label),
            )
            .child(reset_btn),
        Variant::C => crate::ui::apply_surface_rim(
            base.px(u(12.))
                .py(u(8.))
                .rounded(u(r.radii.ctrl))
                .bg(rgb(theme::surface())),
            &r,
            r.radii.ctrl,
        )
        .child(
            div()
                .font_family(crate::fonts::mono())
                .text_size(u(12.))
                .text_color(rgb(theme::accent_text()))
                .child(label),
        )
        .child(reset_btn),
        Variant::D => base
            .px(u(12.))
            .py(u(8.))
            .rounded(u(r.radii.ctrl))
            .bg(if r.edge_style == crate::design::EdgeStyle::SolidFill {
                rgb(theme::wash())
            } else {
                theme::wash_rgba(theme::accent())
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .child(crate::ui::badge_count(active.to_string(), true))
                    .child(
                        div()
                            .font_family(crate::fonts::mono())
                            .text_size(u(12.))
                            .text_color(rgb(theme::accent_text()))
                            .child(format!("active {noun}")),
                    ),
            )
            .child(reset_btn),
        Variant::A | Variant::B => base
            .px(u(12.))
            .py(u(8.))
            .rounded(u(if r.families.filters == Variant::B { r.radii.pill } else { r.radii.ctrl }))
            .bg(if r.edge_style == crate::design::EdgeStyle::SolidFill {
                rgb(theme::wash())
            } else {
                theme::wash_rgba(theme::accent())
            })
            .child(
                div()
                    .font_family(crate::fonts::mono())
                    .text_size(u(12.))
                    .text_color(rgb(theme::accent_text()))
                    .child(label),
            )
            .child(reset_btn),
    };
    Some(bar)
}

/// Copies live `TextInput` strings back into `filters` before search or preset saving.
pub fn sync_texts(filters: &mut [Value], inputs: &HashMap<Path, Entity<TextInput>>, cx: &gpui::App) {
    for (p, input) in inputs {
        if let Some(f) = get_mut(filters, *p)
            && f["type"] == "text"
        {
            f["state"] = json!(input.read(cx).text);
        }
    }
}

pub fn list<V: Filtered>(filters: &[Value], inputs: &HashMap<Path, Entity<TextInput>>, cx: &mut Context<V>) -> AnyElement {
    div().flex().flex_col().gap(u(16.)).children(filters.iter().enumerate().map(|(i, f)| control((i, None), f, inputs, false, cx))).into_any_element()
}

/// Shared right-edge filters drawer with backdrop, `#19 D` summary bar, focus-scoped Enter apply,
/// optional top header extra element (e.g. Browse `Hide in library`), error retry state, and Reset/Apply footer.
#[allow(clippy::too_many_arguments)]
pub fn drawer_ex<V: Filtered>(
    scrollbar_id: &'static str,
    title: String,
    note: SharedString,
    apply: &'static str,
    filters: &[Value],
    inputs: &HashMap<Path, Entity<TextInput>>,
    scroll: &gpui::ScrollHandle,
    active_filters: usize,
    top_extra: Option<AnyElement>,
    retry_error: Option<&str>,
    cx: &mut Context<V>,
) -> AnyElement {
    let e_reset = cx.entity().downgrade();
    let summary = (!filters.is_empty()).then(|| {
        summary_bar(active_filters, move |_, _, cx| {
            let _ = e_reset.update(cx, |this, cx| this.reset_filters(cx));
        })
    }).flatten();
    let has_summary = summary.is_some();
    let body = list(filters, inputs, cx);
    let fields: Vec<_> = paths(filters)
        .into_iter()
        .filter(|(_, f)| f["type"] == "text")
        .filter_map(|(p, _)| inputs.get(&p).cloned())
        .collect();
    let has_filters = !filters.is_empty();
    let r_dr = crate::design::resolved();
    let error_box = retry_error.map(|err| {
        div()
            .py(u(20.))
            .flex()
            .flex_col()
            .items_center()
            .gap(u(10.))
            .child(div().text_size(u(13.)).text_color(rgb(theme::danger_text())).child(err.to_string()))
            .child(
                crate::ui::action_button_compact("filters-retry", "Try again", crate::ui::ButtonTone::Secondary)
                    .on_click(cx.listener(|this, _, _, cx| this.retry_filters(cx))),
            )
    });
    let panel = crate::ui::drawer_shell("filters-panel", 400.)
        .capture_key_down(cx.listener(move |this, ev: &gpui::KeyDownEvent, window, cx| {
            if has_filters
                && ev.keystroke.key == "enter"
                && !ev.keystroke.modifiers.modified()
                && fields.iter().any(|i| {
                    let inp = i.read(cx);
                    inp.is_focused(window) && !inp.is_composing()
                })
            {
                this.apply_filters(cx);
                cx.stop_propagation();
            }
        }))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .px(u(24.))
                .pt(u(24.))
                .pb(u(12.))
                .flex()
                .flex_col()
                .gap(u(4.))
                .child(crate::ui::modal_header(
                    title,
                    "filters-close",
                    cx.listener(|this, _, _, cx| this.close_filters(cx)),
                ))
                .when(!note.is_empty() && has_filters, |d| d.child(div().text_size(u(12.5)).text_color(rgb(theme::muted())).child(note.clone()))),
        )
        .when_some(top_extra, |d, el| d.child(div().px(u(24.)).pb(u(12.)).child(el)))
        .when_some(summary, |d, bar| d.child(div().px(u(24.)).pb(u(12.)).child(bar)))
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("filters-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(scroll)
                        .pl(u(24.))
                        .pr(u(14. + crate::ui::dynamic_scroll_gutter(f32::from(scroll.max_offset().y))))
                        .pb(u(24.))
                        .child(if let Some(eb) = error_box {
                            eb.into_any_element()
                        } else if !has_filters && !note.is_empty() {
                            div()
                                .pt(u(32.))
                                .flex()
                                .justify_center()
                                .text_size(u(13.))
                                .text_color(rgb(theme::muted()))
                                .child(note)
                                .into_any_element()
                        } else {
                            body
                        }),
                )
                .child(crate::scrollbar(scrollbar_id, scroll.clone())),
        )
        .when(has_filters, |d| {
            d.child(
                div()
                    .px(u(24.))
                    .py(u(16.))
                    .when(r_dr.edge_style != crate::design::EdgeStyle::SolidFill, |f| {
                        f.border_t_1().border_color(rgb(theme::rule()))
                    })
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(u(10.))
                    .when(!has_summary, |f| {
                        f.child(
                            crate::ui::action_button_compact("filters-reset", "Reset", crate::ui::ButtonTone::Secondary)
                                .on_click(cx.listener(|this, _, _, cx| this.reset_filters(cx))),
                        )
                    })
                    .child(
                        crate::ui::action_button_compact("filters-apply", apply, crate::ui::ButtonTone::Primary)
                            .on_click(cx.listener(|this, _, _, cx| this.apply_filters(cx))),
                    ),
            )
        });
    div()
        .id("filters-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .bg(theme::scrim(0x66))
        .flex()
        .justify_end()
        .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| this.close_filters(cx)))
        .on_mouse_down(gpui::MouseButton::Right, cx.listener(|this, _, _, cx| this.close_filters(cx)))
        .child(panel)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_cycle_and_paths_reach_groups() {
        assert_eq!(next_state(&json!({"type":"tristate","state":2}), 0), json!(0));
        assert_eq!(next_state(&json!({"type":"checkbox","state":false}), 0), json!(true));
        let sort = json!({"type":"sort","state":{"index":1,"ascending":false}});
        assert_eq!(next_state(&sort, 1), json!({"index":1,"ascending":true}));
        assert_eq!(next_state(&sort, 0), json!({"index":0,"ascending":false}));
        let mut fs = vec![json!({"type":"header"}), json!({"type":"group","filters":[{"type":"checkbox","state":false}]})];
        let defaults = fs.clone();
        *get_mut(&mut fs, (1, Some(0))).unwrap().get_mut("state").unwrap() = json!(true);
        assert_eq!(paths(&fs).len(), 3);
        assert_eq!(changed(&fs, &defaults), 1);
    }

    #[test]
    fn changed_counts_length_mismatches_and_ignores_groups() {
        let defaults = vec![json!({"type":"checkbox","state":false})];
        let mut live = HashMap::new();
        live.insert((0, None), String::new());
        let null_text = vec![json!({"type":"text","state":null})];
        assert_eq!(changed_with_inputs(&null_text, &null_text, &live), 0);
        let missing_text = vec![json!({"type":"text"})];
        assert_eq!(changed_with_inputs(&missing_text, &missing_text, &live), 0);
        let longer = vec![
            json!({"type":"checkbox","state":false}),
            json!({"type":"tristate","state":1}),
            json!({"type":"group","filters":[]}),
        ];
        assert_eq!(changed(&longer, &defaults), 1);
        assert_eq!(changed(&defaults, &longer), 1);
        let group_only_extra = vec![
            json!({"type":"checkbox","state":false}),
            json!({"type":"group","filters":[]}),
            json!({"type":"header","name":"Section"}),
            json!({"type":"separator"}),
        ];
        assert_eq!(changed(&group_only_extra, &defaults), 0);
        assert_eq!(changed(&defaults, &group_only_extra), 0);
    }

    #[test]
    fn changed_with_inputs_counts_live_text_edits() {
        let defaults = vec![json!({"type":"text","name":"Author","state":""})];
        let mut live = HashMap::new();
        live.insert((0, None), "Urasawa".to_string());
        assert_eq!(changed_with_inputs(&defaults, &defaults, &live), 1);
        live.insert((0, None), String::new());
        assert_eq!(changed_with_inputs(&defaults, &defaults, &live), 0);
    }
}
