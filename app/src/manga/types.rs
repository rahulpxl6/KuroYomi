//! Shared types, constants, enums, and small layout helpers for the series detail view.

use super::*;

pub(super) const DATE_W: f32 = 96.;
pub(super) const PAD: f32 = crate::ui::PANEL_PAD;
/// Tags shown before the rest are folded away.
pub(super) const TAGS_SHOWN: usize = 6;
/// A description longer than this is folded to DESC_FOLD_H until opened, and can be folded again.
pub(super) const DESC_FOLD_CHARS: usize = 240;
pub(super) const DESC_FOLD_H: f32 = 84.;
/// The series panel's base width beside the grid (runtime width comes from `design::resolved()`).
#[allow(dead_code)]
pub const PANEL: f32 = 440.;

pub(super) const ZOOM_IN: std::time::Duration = std::time::Duration::from_millis(340);
pub(super) const ZOOM_OUT: std::time::Duration = std::time::Duration::from_millis(280);

/// Snapshot for 8-second undo after bulk or older-chapter read/unread marks.
pub(super) struct ChapterUndo {
    pub(super) label: String,
    pub(super) marks: std::collections::BTreeMap<String, bool>,
    pub(super) chapter_progress: std::collections::BTreeMap<String, ChapterProgress>,
    pub(super) progress: Option<crate::store::Progress>,
    pub(super) seq: u64,
}

/// The cover opened large.
pub(super) struct Zoom {
    pub(super) image: Arc<gpui::RenderImage>,
    /// The large copy is loaded, and is ours to free.
    pub(super) full: bool,
    pub(super) closing: bool,
}

pub enum MangaEvent {
    Back,
    ToggleExpand,
    Read { chapters: Arc<Vec<Value>>, index: usize, page: usize },
    Migrate,
    SearchQuery(String),
    SourceSettings(String),
    OpenTrackingSettings,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ChapterFilter {
    All,
    Unread,
    Read,
    Bookmarked,
    Downloaded,
}

impl ChapterFilter {
    pub(super) const ALL: [ChapterFilter; 5] = [
        ChapterFilter::All,
        ChapterFilter::Unread,
        ChapterFilter::Read,
        ChapterFilter::Bookmarked,
        ChapterFilter::Downloaded,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            ChapterFilter::All => "All",
            ChapterFilter::Unread => "Unread",
            ChapterFilter::Read => "Read",
            ChapterFilter::Bookmarked => "Bookmarked",
            ChapterFilter::Downloaded => "Downloaded",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Item {
    Hero,
    Bar,
    Header,
    Row(usize),
    Empty,
}


#[derive(Clone, Copy)]
pub(super) enum DownloadSet {
    Next(usize),
    Unread,
    Bookmarked,
    All,
}

impl DownloadSet {
    // Apply the limit after excluding queued and saved chapters, queuing oldest first.
    pub(super) fn select(self, len: usize, oldest_first: bool, available: impl Fn(usize) -> Option<(bool, bool)>) -> Vec<usize> {
        let limit = if let Self::Next(n) = self { n } else { usize::MAX };
        let indices: Vec<usize> = if oldest_first { (0..len).collect() } else { (0..len).rev().collect() };
        indices.into_iter().filter(|&i| available(i).is_some_and(|(read, bookmarked)| match self {
            Self::Next(_) | Self::Unread => !read,
            Self::Bookmarked => bookmarked,
            Self::All => true,
        })).take(limit).collect()
    }
}

/// Hangs a menu under a button at `offset_y`, lined up with its right edge and kept inside the window.
pub(super) fn below_button(menu: impl IntoElement, offset_y: f32, priority: usize) -> impl IntoElement {
    let menu = gpui::anchored().anchor(gpui::Anchor::TopRight).snap_to_window_with_margin(u(8.)).child(menu);
    div().absolute().top(u(offset_y)).right_0().child(gpui::deferred(menu).with_priority(priority))
}

/// Hangs a menu under a left-aligned button at `offset_y` so it opens rightward instead of covering the rail edge.
pub(super) fn below_button_left(menu: impl IntoElement, offset_y: f32, priority: usize) -> impl IntoElement {
    let menu = gpui::anchored().anchor(gpui::Anchor::TopLeft).snap_to_window_with_margin(u(8.)).child(menu);
    div().absolute().top(u(offset_y)).left_0().child(gpui::deferred(menu).with_priority(priority))
}

pub(super) const FILL: std::time::Duration = std::time::Duration::from_millis(550);

/// One icon's colour on its way up or back down
#[derive(Clone, Copy)]
pub(super) struct Fill {
    pub(super) over: bool,
    /// Counts hover changes, so each one starts its own animation
    pub(super) moves: usize,
    pub(super) from: f32,
    pub(super) since: std::time::Instant,
}

impl Fill {
    pub(super) fn target(self) -> f32 {
        if self.over { 1. } else { 0. }
    }

    /// Where the fill is, so turning back midway carries on from there
    pub(super) fn now(self) -> f32 {
        let t = (self.since.elapsed().as_secs_f32() / FILL.as_secs_f32()).min(1.);
        self.from + (self.target() - self.from) * gpui::ease_in_out(t)
    }
}

/// The colour logo seeping in from all four edges, `fill` of the way to the middle, with a faint wet edge ahead
pub(super) fn ink(logo: &'static str, fill: f32) -> impl IntoElement {
    const SIZE: f32 = 20.;
    let frame = |depth: f32, strength: f32| {
        let side = SIZE - 2. * depth;
        [(0., 0., SIZE, depth), (0., SIZE - depth, SIZE, depth), (0., depth, depth, side), (SIZE - depth, depth, depth, side)].map(|(x, y, w, h)| {
            // Each strip is a window onto the whole logo, so the strips line up
            div().absolute().left(u(x)).top(u(y)).w(u(w)).h(u(h.max(0.))).overflow_hidden().opacity(strength).child(img(logo).absolute().left(u(-x)).top(u(-y)).size(u(SIZE)).rounded(u(crate::design::resolved().radii.ctrl)))
        })
    };
    let depth = fill * SIZE / 2.;
    let wet = (depth + 3. * (fill * 4.).min(1.)).min(SIZE / 2.);
    div().size_full().relative().when(fill > 0., |d| d.children(frame(wet, 0.35)).children(frame(depth, 1.)))
}

pub(super) fn measure(into: std::rc::Rc<std::cell::Cell<f32>>) -> impl IntoElement {
    canvas(move |bounds, _, _| into.set(f32::from(bounds.size.height) / crate::zoom()), |_, _, _, _| {}).absolute().size_full()
}

pub(super) fn mono(d: gpui::Div) -> gpui::Div {
    d.font_family(crate::fonts::mono()).text_size(u(12.))
}

