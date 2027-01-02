//! A row of options where the highlight slides to the one you pick. Its owner keeps it and draws it.

use crate::{theme, u};
use gpui::{
    Animation, AnimationExt, App, AppContext, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, rgb,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

const MOVE: Duration = Duration::from_millis(200);

pub struct Segmented {
    labels: Vec<SharedString>,
    /// Drawn in place of labels, which become tooltips.
    icons: Vec<&'static str>,
    pub selected: usize,
    /// Each option's left edge and width, measured after layout.
    spots: Rc<RefCell<Vec<(f32, f32)>>>,
    /// Where the highlight starts its slide.
    from: Option<(f32, f32)>,
    /// Bumped on every change so the slide starts over.
    moves: usize,
    /// When the latest slide was first drawn.
    began: Cell<Option<Instant>>,
}

impl Segmented {
    pub fn new(labels: &[&str], selected: usize) -> Self {
        Segmented { labels: labels.iter().map(|l| SharedString::from(l.to_string())).collect(), icons: vec![], selected, spots: Default::default(), from: None, moves: 0, began: Cell::new(None) }
    }

    pub fn icons(labels: &[&str], icons: &[&'static str], selected: usize) -> Self {
        Segmented { icons: icons.to_vec(), ..Self::new(labels, selected) }
    }

    /// For owners whose options or choice can change from elsewhere.
    pub fn set(&mut self, labels: &[&str], selected: usize) {
        if self.labels.len() != labels.len() || self.labels.iter().zip(labels).any(|(a, b)| a != b) {
            self.labels = labels.iter().map(|l| SharedString::from(l.to_string())).collect();
            self.spots.borrow_mut().clear();
            self.from = None;
        }
        self.pick(selected);
    }

    pub fn pick(&mut self, i: usize) {
        if i != self.selected {
            self.from = self.spots.borrow().get(self.selected).copied();
            self.selected = i;
            self.moves += 1;
            self.began.set(None);
        }
    }

    /// `on_pick` gets the option's index, and should call `pick` with it.
    pub fn render(&self, id: &'static str, on_pick: impl Fn(&usize, &mut Window, &mut App) + 'static) -> impl IntoElement {
        let on_pick = Rc::new(on_pick);
        let spots = self.spots.borrow().clone();
        let measured = !spots.is_empty() && spots.len() == self.labels.len();
        let began = self.began.get().unwrap_or_else(Instant::now);
        self.began.set(Some(began));
        // Scrolling back into view restarts animations, so a finished slide has no starting point.
        let origin = self.from.filter(|_| began.elapsed() < MOVE);
        let d = crate::design::resolved();
        let style = crate::ui::segmented_style(&d);
        let indicator = measured.then(|| {
            let to = spots[self.selected.min(spots.len() - 1)];
            let from = origin.unwrap_or(to);
            div().absolute().top_0().bottom_0().rounded(u(style.inner_radius)).bg(rgb(style.active_bg)).with_animation(
                SharedString::from(format!("{id}-slide-{}", self.moves)),
                Animation::new(MOVE).with_easing(gpui::ease_out_quint()),
                move |d, t| d.left(px(from.0 + (to.0 - from.0) * t)).w(px(from.1 + (to.1 - from.1) * t)),
            )
        });
        // Where the highlight is at time t, for colouring the labels it passes under.
        let slide = measured.then(|| {
            let to = spots[self.selected.min(spots.len() - 1)];
            let from = origin.unwrap_or(to);
            move |t: f32| (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t)
        });
        let items = self.labels.iter().enumerate().map(|(i, label)| {
            let on = i == self.selected;
            let on_pick = on_pick.clone();
            let icon = self.icons.get(i).copied();
            let item_group = SharedString::from(format!("{id}-opt-g-{i}"));
            let item = div()
                .id(SharedString::from(format!("{id}-option-{i}")))
                .group(item_group.clone())
                .h(u(crate::ui::SEG_INNER_H))
                .px(u(if icon.is_some() { 10. } else { 12. }))
                .rounded(u(style.inner_radius))
                .flex()
                .items_center()
                .justify_center()
                .flex_none()
                .max_w_full()
                .font_family(crate::fonts::sans())
                .text_size(u(12.5))
                .cursor_pointer()
                .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
                // Until the first layout is measured, the chosen option paints its own highlight.
                .when(on && !measured, |d| d.bg(rgb(style.active_bg)).text_color(rgb(style.active_fg)))
                .when(!on, |d| d.text_color(rgb(theme::muted())).hover(|s| s.text_color(rgb(theme::text()))))
                .map(|d| match icon {
                    Some(path) => {
                        let tip = label.clone();
                        // GPUI `Svg::paint` only reads its own `style.text.color` (not parent text style).
                        let svg = gpui::svg()
                            .path(path)
                            .size(u(14.))
                            .text_color(rgb(if on { style.active_fg } else { theme::muted() }))
                            .when(!on, |s| s.group_hover(item_group.clone(), |st| st.text_color(rgb(theme::text()))));
                        d.child(svg).tooltip(move |_, cx| {
                            let t = tip.clone();
                            cx.new(|_| crate::Tip(t)).into()
                        })
                    }
                    None => {
                        let tip = label.clone();
                        d.child(div().min_w_0().truncate().child(label.clone())).tooltip(move |_, cx| {
                            let t = tip.clone();
                            cx.new(|_| crate::Tip(t)).into()
                        })
                    }
                })
                .when(!on, |d| d.on_click(move |_, window, cx| on_pick(&i, window, cx)));
            match (slide, spots.get(i).copied()) {
                (Some(slide), Some((x, w))) => item
                    .with_animation(SharedString::from(format!("{id}-label-{i}-{}", self.moves)), Animation::new(MOVE).with_easing(gpui::ease_out_quint()), move |d, t| {
                        let (left, width) = slide(t);
                        let middle = x + w / 2.;
                        if middle > left && middle < left + width {
                            d.text_color(rgb(style.active_fg))
                        } else if on {
                            d.text_color(rgb(theme::text()))
                        } else {
                            d
                        }
                    })
                    .into_any_element(),
                _ => item.into_any_element(),
            }
        });
        let store = self.spots.clone();
        let has_indicator = indicator.is_some();
        crate::ui::apply_surface_rim(
            div()
                .flex_none()
                .max_w_full()
                .p(u(4.))
                .rounded(u(style.outer_radius))
                .bg(rgb(style.track_bg)),
            &d,
            style.outer_radius,
        )
        .child(
            div()
                .relative()
                .min_w_0()
                .max_w_full()
                .overflow_hidden()
                .flex()
                .gap_1()
                .children(indicator)
                .children(items)
                .on_children_prepainted(move |bounds, window, _| {
                    let items = if has_indicator { &bounds[1..] } else { &bounds[..] };
                    let Some(first) = items.first() else { return };
                    let left = f32::from(first.origin.x);
                    let now: Vec<(f32, f32)> = items.iter().map(|b| (f32::from(b.origin.x) - left, f32::from(b.size.width))).collect();
                    // Redraw only when something moved, or this would loop.
                    if *store.borrow() != now {
                        *store.borrow_mut() = now;
                        // Refresh does nothing while the window is drawing, so ask on the next frame.
                        window.on_next_frame(|window, _| window.refresh());
                    }
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Segmented;

    #[test]
    fn pick_updates_selection_moves_and_ignores_noop() {
        let mut seg = Segmented::new(&["A", "B", "C"], 0);
        *seg.spots.borrow_mut() = vec![(0., 40.), (44., 40.), (88., 40.)];
        seg.pick(0);
        assert_eq!(seg.selected, 0);
        assert_eq!(seg.moves, 0);
        assert_eq!(seg.from, None);

        seg.pick(2);
        assert_eq!(seg.selected, 2);
        assert_eq!(seg.moves, 1);
        assert_eq!(seg.from, Some((0., 40.)));
    }

    #[test]
    fn set_resets_spots_only_when_labels_change() {
        let mut seg = Segmented::new(&["List", "Grid"], 0);
        *seg.spots.borrow_mut() = vec![(0., 50.), (54., 50.)];
        seg.set(&["List", "Grid"], 1);
        assert_eq!(seg.selected, 1);
        assert_eq!(seg.spots.borrow().len(), 2);
        assert_eq!(seg.from, Some((0., 50.)));

        seg.set(&["List", "Cards", "Grid"], 0);
        assert_eq!(seg.selected, 0);
        assert!(seg.spots.borrow().is_empty());
        assert_eq!(seg.from, None);
    }
}
