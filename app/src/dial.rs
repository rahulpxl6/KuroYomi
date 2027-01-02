//! A category picker: the pill opens a drawer beside it with the options on a dial, and the one you pick flies back into the pill.

use crate::input::{TextInput, ime_hook};
use crate::{theme, u};
use gpui::prelude::FluentBuilder;
use gpui::{
    Animation, AnimationExt, AppContext, Context, Entity, EventEmitter, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render, ScrollDelta,
    ScrollEvent, SharedString, StatefulInteractiveElement, Styled, Subscription, Task, Window, deferred, div, ease_out_quint, rgb,
};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub struct Picked(pub usize);

enum Phase {
    Closed,
    Open,
    Leaving(Option<(SharedString, f32, f32)>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct DrawerPlacement {
    dx: f32,
    dy: f32,
    width: f32,
    max_rows: usize,
    flipped_left: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DialKeyAction {
    Forward,
    ClearQuery,
    Close,
    Pick,
    Turn(isize),
    PageUp,
    PageDown,
    First,
    Last,
    Ignore,
}

pub struct Dial {
    labels: Vec<SharedString>,
    selected: usize,
    phase: Phase,
    at: usize,
    from: f32,
    turn_at: Option<Instant>,
    moves: usize,
    /// Bumped on each open and close, kept apart from `moves` so turning doesn't replay the drawer's slide.
    opens: usize,
    spun: f32,
    query: String,
    typed: Entity<TextInput>,
    _typed: Subscription,
    focus: FocusHandle,
    closed_at: Option<Instant>,
    pill_origin: Rc<Cell<(f32, f32)>>,
    pill_w: Rc<Cell<f32>>,
    label_w: Rc<Cell<f32>>,
    drawer_x: f32,
    drawer_y: f32,
    drawer_w: f32,
    drawer_w_clamped: f32,
    max_rows: usize,
    flipped_left: bool,
    _leave: Option<Task<()>>,
}

impl EventEmitter<Picked> for Dial {}

const PAD: f32 = 6.;
const SEARCH_H: f32 = 36.;
const ARROW_H: f32 = 24.;
const ROW: f32 = 34.;
const DRAWER_GAP: f32 = 10.;
const VIEW_MARGIN: f32 = 12.;
const MAX_ROWS_CAP: usize = 7;

fn drawer_chrome_h() -> f32 {
    2. * PAD + SEARCH_H + 2. * ARROW_H
}

fn rows_shown(n: usize, max_rows: usize) -> usize {
    n.clamp(1, max_rows.max(1))
}

fn first_row(at: f32, n: usize, max_rows: usize) -> f32 {
    let shown = rows_shown(n, max_rows);
    let half = (shown - 1) as f32 / 2.;
    (at - half).clamp(0., (n.max(1) - shown) as f32)
}

fn place(r: f32, at: f32, n: usize, max_rows: usize) -> (f32, f32, f32) {
    let d = (r - at).abs().min(3.5);
    ((r - first_row(at, n, max_rows)) * ROW, 15. - d * 1.2, (1. - d * 0.20).max(0.45))
}

fn drawer_width_for(widest: f32) -> f32 {
    // Drawer padding (2*PAD) + row inset (2*ROW_INSET) + row px(14)*2 + dot gap/size (13) + 1px border*2.
    (widest + 2. * (PAD + ROW_INSET) + 28. + 13. + 2.).clamp(184., 340.)
}

fn pill_chevron_radians(flipped_left: bool) -> f32 {
    if flipped_left {
        std::f32::consts::FRAC_PI_2
    } else {
        -std::f32::consts::FRAC_PI_2
    }
}

fn clamp_drawer_rect(
    pill: (f32, f32, f32),
    drawer_w: f32,
    n_rows: usize,
    vp: (f32, f32),
    margin: f32,
) -> DrawerPlacement {
    let (pill_x, pill_y, pill_w) = pill;
    let vp_w = vp.0.max(1.);
    let vp_h = vp.1.max(1.);
    let m = margin.max(0.).min(vp_w * 0.08).min(vp_h * 0.08);
    let avail_w = (vp_w - 2. * m).max(1.);
    let width = drawer_w.max(1.).min(avail_w);
    let right_x = pill_x + pill_w + DRAWER_GAP;
    let left_x = pill_x - DRAWER_GAP - width;
    let min_x = m;
    let max_x = (vp_w - m - width).max(m);
    let (abs_x, flipped_left) = if right_x + width <= vp_w - m {
        (right_x.max(min_x), false)
    } else if left_x >= m {
        (left_x.min(max_x), true)
    } else {
        let right_clip = (right_x + width - (vp_w - m)).max(0.);
        let left_clip = (m - left_x).max(0.);
        if left_clip < right_clip {
            (left_x.clamp(min_x, max_x), true)
        } else {
            (right_x.clamp(min_x, max_x), false)
        }
    };
    let chrome = drawer_chrome_h();
    let avail_h = (vp_h - 2. * m).max(chrome + ROW);
    let fit_rows = ((avail_h - chrome) / ROW).floor().max(1.) as usize;
    let max_rows = fit_rows.min(MAX_ROWS_CAP);
    let shown = rows_shown(n_rows, max_rows);
    let drawer_h = chrome + shown as f32 * ROW;
    let min_y = m;
    let max_y = (vp_h - m - drawer_h).max(m);
    let abs_y = pill_y.clamp(min_y, max_y);
    DrawerPlacement {
        dx: abs_x - pill_x,
        dy: abs_y - pill_y,
        width,
        max_rows,
        flipped_left,
    }
}

fn dial_key_action(
    key: &str,
    control: bool,
    alt: bool,
    platform: bool,
    shift: bool,
    query_empty: bool,
    composing: bool,
) -> DialKeyAction {
    if composing {
        return DialKeyAction::Forward;
    }
    if cfg!(windows) && control && alt && !platform {
        return DialKeyAction::Ignore;
    }
    let cmd = platform || (control && !alt);
    match key {
        "escape" if !query_empty && !control && !alt && !platform => DialKeyAction::ClearQuery,
        "escape" if !control && !alt && !platform => DialKeyAction::Close,
        "enter" if !cmd && !alt => DialKeyAction::Pick,
        "up" if !cmd && !alt => DialKeyAction::Turn(-1),
        "down" if !cmd && !alt => DialKeyAction::Turn(1),
        "pageup" if !cmd && !alt => DialKeyAction::PageUp,
        "pagedown" if !cmd && !alt => DialKeyAction::PageDown,
        "home" if query_empty && !cmd && !alt && !shift => DialKeyAction::First,
        "end" if query_empty && !cmd && !alt && !shift => DialKeyAction::Last,
        "backspace" | "delete" | "left" | "right" | "home" | "end" if !alt => DialKeyAction::Forward,
        "a" | "c" | "x" | "v" | "z" | "y" | "insert" if cmd => DialKeyAction::Forward,
        "insert" if shift && !cmd && !alt => DialKeyAction::Forward,
        _ => DialKeyAction::Ignore,
    }
}

const ROW_INSET: f32 = 6.;
const LABEL_X: f32 = 16.;
const STEP: f32 = 30.;
const LEAVE: Duration = Duration::from_millis(320);

impl Dial {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let typed = cx.new(|cx| TextInput::unseen(focus.clone(), cx));
        let _typed = cx.observe(&typed, |this: &mut Self, typed, cx| {
            let query = typed.read(cx).text.clone();
            if query != this.query {
                this.query = query;
                (this.at, this.from) = (0, 0.);
                this.spun = 0.;
                this.moves += 1;
            }
            cx.notify();
        });
        Dial {
            labels: vec![],
            selected: 0,
            phase: Phase::Closed,
            at: 0,
            from: 0.,
            turn_at: None,
            moves: 0,
            opens: 0,
            spun: 0.,
            query: String::new(),
            typed,
            _typed,
            focus,
            closed_at: None,
            pill_origin: Rc::default(),
            pill_w: Rc::default(),
            label_w: Rc::default(),
            drawer_x: 0.,
            drawer_y: 0.,
            drawer_w: 0.,
            drawer_w_clamped: 184.,
            max_rows: MAX_ROWS_CAP,
            flipped_left: false,
            _leave: None,
        }
    }

    /// Only takes `at` when the options changed, so a pick still flying isn't undone.
    pub fn set(&mut self, labels: Vec<String>, at: usize) {
        if self.labels.len() != labels.len() || self.labels.iter().zip(&labels).any(|(a, b)| a != b) {
            self.labels = labels.into_iter().map(SharedString::from).collect();
            self.selected = at.min(self.labels.len().saturating_sub(1));
            let last = self.shown().len().saturating_sub(1);
            self.at = self.at.min(last);
            self.from = self.from.min(last as f32);
        }
    }

    fn shown(&self) -> Vec<usize> {
        let q = self.query.trim().to_lowercase();
        (0..self.labels.len()).filter(|&i| q.is_empty() || self.labels[i].to_lowercase().contains(&q)).collect()
    }

    pub fn is_open(&self) -> bool {
        matches!(self.phase, Phase::Open)
    }

    fn sync_placement(&mut self, window: &Window) {
        let zoom = crate::zoom().max(0.01);
        let vp = crate::titlebar::viewport(window);
        let (pill_x, pill_y) = self.pill_origin.get();
        let p = clamp_drawer_rect(
            (pill_x, pill_y, self.pill_w.get()),
            self.drawer_w,
            self.shown().len(),
            (f32::from(vp.width) / zoom, f32::from(vp.height) / zoom),
            VIEW_MARGIN,
        );
        self.drawer_x = p.dx;
        self.drawer_y = p.dy;
        self.drawer_w_clamped = p.width;
        self.max_rows = p.max_rows;
        self.flipped_left = p.flipped_left;
    }

    fn turn(&mut self, by: isize, cx: &mut Context<Self>) {
        if !matches!(self.phase, Phase::Open) {
            return;
        }
        let last = self.shown().len().saturating_sub(1) as isize;
        let to = (self.at as isize + by).clamp(0, last) as usize;
        if to != self.at {
            let now = Instant::now();
            // Interpolate from the live visual offset so rapid wheel ticks never snap backward.
            let visual_at = self.turn_at.map_or(self.at as f32, |started| {
                let raw = (now.duration_since(started).as_secs_f32() / 0.16).clamp(0., 1.);
                let eased = 1. - (1. - raw).powi(3);
                self.from + (self.at as f32 - self.from) * eased
            });
            self.from = visual_at;
            self.at = to;
            self.turn_at = Some(now);
            self.moves += 1;
            cx.notify();
        }
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.query.clear();
        self.typed.update(cx, |t, cx| t.clear(cx));
        self.at = self.selected;
        self.from = self.at as f32;
        self.turn_at = None;
        self.spun = 0.;
        self.phase = Phase::Open;
        self.opens += 1;
        let style = window.text_style();
        let widest = self.labels.iter().map(|l| {
            let run = gpui::TextRun { len: l.len(), font: style.font(), color: style.color, background_color: None, underline: None, strikethrough: None };
            f32::from(window.text_system().shape_line(l.clone(), u(15.), &[run], None).width) / crate::zoom().max(0.01)
        });
        self.drawer_w = drawer_width_for(widest.fold(0., f32::max));
        self.sync_placement(window);
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn leave(&mut self, row: Option<usize>, cx: &mut Context<Self>) {
        if !matches!(self.phase, Phase::Open) {
            return;
        }
        let shown = self.shown();
        let pick = row.and_then(|r| shown.get(r).map(|&i| (r, i)));
        let fly = pick.map(|(r, i)| {
            let (top, _, _) = place(r as f32, self.at as f32, shown.len(), self.max_rows);
            (self.labels[i].clone(), self.drawer_x + PAD + ROW_INSET, self.drawer_y + PAD + SEARCH_H + ARROW_H + top)
        });
        if let Some((_, i)) = pick {
            self.selected = i;
        }
        self.phase = Phase::Leaving(fly);
        self.opens += 1;
        self.closed_at = Some(Instant::now());
        self._leave = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LEAVE).await;
            let _ = this.update(cx, |this, cx| {
                this.phase = Phase::Closed;
                if let Some((_, i)) = pick {
                    cx.emit(Picked(i));
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.phase, Phase::Open) {
            return;
        }
        let k = &ev.keystroke;
        let action = dial_key_action(
            k.key.as_str(),
            k.modifiers.control,
            k.modifiers.alt,
            k.modifiers.platform,
            k.modifiers.shift,
            self.query.is_empty(),
            self.typed.read(cx).is_composing(),
        );
        match action {
            DialKeyAction::Forward => {
                self.typed.update(cx, |t, cx| t.on_key(ev, window, cx));
                return;
            }
            DialKeyAction::ClearQuery => self.typed.update(cx, |t, cx| t.clear(cx)),
            DialKeyAction::Close => self.leave(None, cx),
            DialKeyAction::Pick => self.leave(Some(self.at), cx),
            DialKeyAction::Turn(by) => self.turn(by, cx),
            DialKeyAction::PageUp => self.turn(-(self.max_rows as isize), cx),
            DialKeyAction::PageDown => self.turn(self.max_rows as isize, cx),
            DialKeyAction::First => {
                let by = -(self.at as isize);
                self.turn(by, cx);
            }
            DialKeyAction::Last => {
                let last = self.shown().len().saturating_sub(1) as isize;
                self.turn(last - self.at as isize, cx);
            }
            DialKeyAction::Ignore => return,
        }
        cx.stop_propagation();
    }

    fn drawer(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let interactive = matches!(self.phase, Phase::Open);
        let shown = self.shown();
        let last = shown.len().saturating_sub(1);
        let (from, to) = (self.from, self.at as f32);
        let rows: Vec<(usize, SharedString)> = shown.iter().map(|&i| (i, self.labels[i].clone())).collect();
        let selected = self.selected;
        let max_rows = self.max_rows;
        let listener = cx.listener(|this, row: &usize, _, cx| this.leave(Some(*row), cx));
        let pick = std::rc::Rc::new(listener);
        let n = rows.len();
        let visible_rows = rows_shown(n, max_rows);
        let wheel = div().id("dial-wheel").relative().h(u(visible_rows as f32 * ROW)).overflow_hidden()
            .when(rows.is_empty(), |d| {
                d.child(div().absolute().left_0().right_0().top_0().h(u(ROW)).flex().items_center().justify_center().text_size(u(13.)).text_color(rgb(theme::faint())).child("Nothing matches"))
            })
            .when(interactive, |d| {
                d.on_scroll(cx.listener(move |this, ev: &ScrollEvent, _, cx| {
                    this.spun += match ev.delta {
                        ScrollDelta::Lines(p) => p.y * STEP,
                        ScrollDelta::Pixels(p) => f32::from(p.y),
                        ScrollDelta::Pages(p) => p.y * visible_rows as f32 * ROW,
                    };
                    let steps = (this.spun / STEP).trunc();
                    if steps != 0. {
                        this.spun -= steps * STEP;
                        this.turn(-steps as isize, cx);
                    }
                    cx.stop_propagation();
                }))
            })
            .with_animation(("dial-turn", self.moves), Animation::new(Duration::from_millis(160)).with_easing(ease_out_quint()), move |d, t| {
                let at = from + (to - from) * t;
                let start = first_row(at, n, max_rows);
                let band = div().absolute().left(u(6.)).right(u(6.)).top(u((at - start) * ROW)).h(u(ROW)).rounded(u(crate::design::resolved().radii.ctrl)).bg(rgb(theme::hover()));
                d.when(n > 0, |d| d.child(band)).children(rows.iter().enumerate().filter(|(r, _)| *r as f32 > start - 1. && (*r as f32) < start + visible_rows as f32).map(|(r, (i, label))| {
                    let (top, size, alpha) = place(r as f32, at, n, max_rows);
                    let pick = pick.clone();
                    let middle = (r as f32 - at).abs() < 0.5;
                    div()
                        .id(("dial-row", r))
                        .absolute()
                        .left(u(ROW_INSET))
                        .right(u(ROW_INSET))
                        .top(u(top))
                        .h(u(ROW))
                        .px(u(14.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(u(8.))
                        .opacity(alpha)
                        .text_size(u(size))
                        .text_color(rgb(if middle { theme::text() } else { theme::body() }))
                        .when(interactive, |d| {
                            let tip = label.clone();
                            d.cursor_pointer()
                                .hover(|d| d.opacity(1.).text_color(rgb(theme::text())))
                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                                .on_click(move |_, window, cx| pick(&r, window, cx))
                        })
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(u(8.))
                                .child(div().min_w_0().truncate().child(label.clone()))
                                .when(*i == selected, |d| {
                                    d.child(div().flex_none().size(u(5.)).rounded(u(crate::design::resolved().radii.pill)).bg(rgb(theme::accent())))
                                }),
                        )
                }))
            });
        let arrow = |id: &'static str, up: bool, enabled: bool| {
            let tip: SharedString = if up { "Previous category" } else { "Next category" }.into();
            div()
                .id(id)
                .h(u(ARROW_H))
                .flex()
                .items_center()
                .justify_center()
                .rounded(u(crate::design::resolved().radii.btn))
                .when(enabled && interactive, |d| {
                    d.cursor_pointer()
                        .hover(|d| d.bg(rgb(theme::hover())))
                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into())
                })
                .child(
                    gpui::svg()
                        .path("icons/chevron.svg")
                        .size(u(12.))
                        .text_color(rgb(if enabled { theme::muted() } else { theme::line() }))
                        .when(up, |d| d.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI)))),
                )
        };
        let typed = self.typed.read(cx).composed();
        let hook = interactive.then(|| ime_hook(self.typed.clone()));
        let caret = |id_tag: &'static str, ml_px: f32| {
            div()
                .flex_none()
                .ml(u(ml_px))
                .w(u(1.5))
                .h(u(15.))
                .bg(rgb(theme::accent()))
                .with_animation(
                    (id_tag, self.opens),
                    Animation::new(Duration::from_millis(1060)).repeat(),
                    |d, t| d.opacity(if t < 0.5 { 1. } else { 0. }),
                )
        };
        let search = div()
            .h(u(SEARCH_H))
            .px(u(10.))
            .flex()
            .items_center()
            .gap(u(8.))
            .border_b_1()
            .border_color(rgb(theme::rule()))
            .child(gpui::svg().path("icons/search.svg").flex_none().size(u(13.)).text_color(rgb(theme::faint())))
            .child(div().relative().flex_1().min_w_0().overflow_hidden().children(hook).child(if self.query.is_empty() {
                div()
                    .flex()
                    .items_center()
                    .gap(u(2.))
                    .min_w_0()
                    .when(interactive, |d| d.child(caret("dial-caret-empty", 0.)))
                    .child(div().truncate().text_size(u(12.5)).text_color(rgb(theme::faint())).child("Type to search"))
            } else {
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .overflow_hidden()
                    .text_size(u(13.))
                    .text_color(rgb(theme::text()))
                    .child(typed)
                    .when(interactive, |d| d.child(caret("dial-caret", 1.)))
            }))
            .when(interactive && !self.query.is_empty(), |d| {
                d.child(
                    div()
                        .id("dial-clear")
                        .flex_none()
                        .size(u(20.))
                        .rounded(u(crate::design::resolved().radii.btn))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(theme::hover())))
                        .tooltip(|_, cx| cx.new(|_| crate::Tip("Clear search".into())).into())
                        .child(gpui::svg().path("icons/close.svg").size(u(11.)).text_color(rgb(theme::muted())))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.typed.update(cx, |t, cx| t.clear(cx));
                            cx.notify();
                        })),
                )
            });
        crate::ui::apply_overlay_rim_stateful(
            div()
                .id("dial-drawer")
                .track_focus(&self.focus)
                .when(interactive, |d| d.occlude().on_key_down(cx.listener(Self::on_key)))
                .w(u(self.drawer_w_clamped))
                .p(u(PAD))
                .rounded(u(crate::design::resolved().radii.card))
                .bg(rgb(theme::surface()))
                .shadow_lg()
                .overflow_hidden(),
            &crate::design::resolved(),
        )
            .child(search)
            .child(arrow("dial-up", true, self.at > 0).when(interactive, |d| d.on_click(cx.listener(|this, _, _, cx| this.turn(-1, cx)))))
            .child(wheel)
            .child(arrow("dial-down", false, self.at < last).when(interactive, |d| d.on_click(cx.listener(|this, _, _, cx| this.turn(1, cx)))))
            .when(interactive, |d| {
                d.on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    if matches!(this.phase, Phase::Open) {
                        this.leave(None, cx);
                    }
                }))
            })
    }
}

fn measure_bounds(origin: Rc<Cell<(f32, f32)>>, width: Rc<Cell<f32>>) -> impl IntoElement {
    gpui::canvas(
        move |bounds, window, _| {
            let z = crate::zoom().max(0.01);
            let tb = crate::titlebar::origin(window);
            origin.set((
                (f32::from(bounds.origin.x) - tb.0) / z,
                (f32::from(bounds.origin.y) - tb.1) / z,
            ));
            width.set(f32::from(bounds.size.width) / z);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full()
}

fn measure(into: Rc<Cell<f32>>) -> impl IntoElement {
    gpui::canvas(move |bounds, _, _| into.set(f32::from(bounds.size.width) / crate::zoom().max(0.01)), |_, _, _, _| {}).absolute().size_full()
}

impl Render for Dial {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if matches!(self.phase, Phase::Open) {
            self.sync_placement(window);
        }
        let flying = matches!(&self.phase, Phase::Leaving(Some(_)));
        let label = self.labels.get(self.selected).cloned().unwrap_or_default();
        let pill_tip = label.clone();
        let r_dial = crate::design::resolved();
        let pill = crate::ui::apply_overlay_rim_stateful(
            div()
                .id("dial")
                .relative()
                .h(u(40.))
                .max_w(u(240.))
                .pl(u(LABEL_X))
                .pr(u(12.))
                .rounded(u(r_dial.radii.pill)),
            &r_dial,
        )
            .flex()
            .items_center()
            .gap(u(8.))
            .cursor_pointer()
            .when(r_dial.edge_style == crate::design::EdgeStyle::SolidFill, |d| d.bg(crate::ui::solid_fill_control_bg()))
            .hover(|s| s.bg(rgb(theme::surface())))
            .when(matches!(self.phase, Phase::Open), |d| d.bg(rgb(theme::surface())))
            .tooltip(move |_, cx| cx.new(|_| crate::Tip(pill_tip.clone())).into())
            .child(div().relative().min_w_0().truncate().text_size(u(13.)).text_color(rgb(theme::body())).when(flying, |d| d.opacity(0.)).child(label).child(measure(self.label_w.clone())))
            .child(gpui::svg().path("icons/chevron.svg").flex_none().size(u(13.)).text_color(rgb(theme::muted())).with_transformation(gpui::Transformation::rotate(gpui::radians(pill_chevron_radians(self.flipped_left)))))
            .child(measure_bounds(self.pill_origin.clone(), self.pill_w.clone()))
            .on_click(cx.listener(|this, _, window, cx| {
                // The click that closes the drawer also lands here, so don't reopen it.
                let just_closed = this.closed_at.is_some_and(|t| t.elapsed() < Duration::from_millis(300));
                match this.phase {
                    Phase::Open => this.leave(None, cx),
                    Phase::Closed if !just_closed => this.open(window, cx),
                    _ => {}
                }
            }));
        let moves = self.opens;
        let (dx, dy) = (self.drawer_x, self.drawer_y);
        let slide = if self.flipped_left { 24. } else { -24. };
        let layer = match &self.phase {
            Phase::Closed => None,
            Phase::Open => Some(
                self.drawer(cx)
                    .absolute()
                    .top(u(dy))
                    .left(u(dx))
                    .with_animation(("dial-open", moves), Animation::new(Duration::from_millis(260)).with_easing(ease_out_quint()), move |d, t| {
                        d.opacity(t).left(u(dx + slide * (1. - t)))
                    })
                    .into_any_element(),
            ),
            Phase::Leaving(fly) => {
                let drawer = self.drawer(cx).absolute().top(u(dy)).left(u(dx)).with_animation(("dial-close", moves), Animation::new(LEAVE).with_easing(ease_out_quint()), move |d, t| {
                    d.opacity(1. - t).left(u(dx + slide * t))
                });
                let row_w = (self.drawer_w_clamped - 2. * (PAD + ROW_INSET)).max(40.);
                let measured = self.label_w.get();
                let end_w = if measured > 1. { measured } else { (240. - LABEL_X - 30.).max(40.) };
                let flier = fly.clone().map(|(label, x, y)| {
                    div()
                        .absolute()
                        .h(u(ROW))
                        .flex()
                        .items_center()
                        .justify_start()
                        .text_color(rgb(theme::text()))
                        .overflow_hidden()
                        .child(div().min_w_0().max_w_full().truncate().child(label))
                        .with_animation(
                            ("dial-fly", moves),
                            Animation::new(LEAVE).with_easing(ease_out_quint()),
                            move |d, t| {
                                d.left(u(x + (LABEL_X - x) * t))
                                    .top(u(y + (3. - y) * t))
                                    .w(u(row_w + (end_w - row_w) * t))
                                    .text_size(u(15. + (13. - 15.) * t))
                            },
                        )
                });
                Some(div().absolute().top_0().left_0().child(drawer).children(flier).into_any_element())
            }
        };
        div().flex_none().relative().child(pill).children(layer.map(|l| deferred(l).with_priority(1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_drawer_rect_flips_left_near_right_edge() {
        let p = clamp_drawer_rect((640., 100., 140.), 220., 5, (850., 600.), 12.);
        assert!(p.flipped_left);
        let abs_x = 640. + p.dx;
        assert!(abs_x >= 12. - 0.01);
        assert!(abs_x + p.width <= 850. - 12. + 0.01);
    }

    #[test]
    fn clamp_drawer_rect_reduces_rows_and_clamps_y_on_short_viewport() {
        let p = clamp_drawer_rect((100., 250., 120.), 200., 7, (800., 260.), 12.);
        assert!(p.max_rows < MAX_ROWS_CAP);
        assert!(p.max_rows >= 1);
        let abs_y = 250. + p.dy;
        let drawer_h = drawer_chrome_h() + rows_shown(7, p.max_rows) as f32 * ROW;
        assert!(abs_y >= 12. - 0.01);
        assert!(abs_y + drawer_h <= 260. - 12. + 0.01);
    }

    #[test]
    fn clamp_drawer_rect_clamps_width_on_tiny_viewport() {
        let p = clamp_drawer_rect((20., 20., 120.), 340., 3, (240., 400.), 12.);
        assert!((p.width - (240. - 24.)).abs() < 0.01);
        assert!(20. + p.dx >= 12. - 0.01);
    }

    #[test]
    fn dial_key_action_routes_edit_keys_and_nav_keys() {
        assert_eq!(dial_key_action("backspace", false, false, false, false, false, false), DialKeyAction::Forward);
        assert_eq!(dial_key_action("delete", false, false, false, false, false, false), DialKeyAction::Forward);
        assert_eq!(dial_key_action("left", true, false, false, false, false, false), DialKeyAction::Forward);
        assert_eq!(dial_key_action("right", false, false, false, true, false, false), DialKeyAction::Forward);
        assert_eq!(dial_key_action("a", true, false, false, false, false, false), DialKeyAction::Forward);
        assert_eq!(dial_key_action("z", true, false, false, true, false, false), DialKeyAction::Forward);
        assert_eq!(dial_key_action("home", false, false, false, false, false, false), DialKeyAction::Forward);
        assert_eq!(dial_key_action("end", false, false, false, true, true, false), DialKeyAction::Forward);
        assert_eq!(dial_key_action("home", false, false, false, false, true, false), DialKeyAction::First);
        assert_eq!(dial_key_action("end", false, false, false, false, true, false), DialKeyAction::Last);
        assert_eq!(dial_key_action("pageup", false, false, false, false, true, false), DialKeyAction::PageUp);
        assert_eq!(dial_key_action("pagedown", false, false, false, false, false, false), DialKeyAction::PageDown);
        assert_eq!(dial_key_action("escape", false, false, false, false, false, false), DialKeyAction::ClearQuery);
        assert_eq!(dial_key_action("escape", false, false, false, false, true, false), DialKeyAction::Close);
        assert_eq!(dial_key_action("escape", false, false, false, false, false, true), DialKeyAction::Forward);
        assert_eq!(dial_key_action("enter", false, false, false, false, true, false), DialKeyAction::Pick);
        assert_eq!(dial_key_action("up", true, false, false, false, true, false), DialKeyAction::Ignore);
        assert_eq!(dial_key_action("down", false, true, false, false, true, false), DialKeyAction::Ignore);
        assert_eq!(dial_key_action("enter", true, false, false, false, true, false), DialKeyAction::Ignore);
        assert_eq!(dial_key_action("escape", true, false, false, false, true, false), DialKeyAction::Ignore);
    }

    #[test]
    fn dial_alpha_floor_width_and_chevron_orientation() {
        for d in [0.0_f32, 1.0, 2.0, 3.0, 3.5, 6.0] {
            let (_, _, alpha) = place(d, 0.0, 9, 7);
            assert!((0.45..=1.0).contains(&alpha), "alpha {alpha} at d={d} out of [0.45, 1.0]");
        }
        assert!(drawer_width_for(0.0) >= 184.0, "empty label width must still clear Type to search");
        assert!(drawer_width_for(120.0) >= 187.0, "must include full drawer+row+dot+border chrome");
        assert_eq!(pill_chevron_radians(true), std::f32::consts::FRAC_PI_2);
        assert_eq!(pill_chevron_radians(false), -std::f32::consts::FRAC_PI_2);
    }
}
