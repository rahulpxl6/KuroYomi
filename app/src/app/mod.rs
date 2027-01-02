//! Application shell, global UI helpers, IPC update deduplication, and `Root` state.

pub(super) mod startup;
mod actions;
pub(crate) mod lock;
mod shell;
mod shortcuts;
mod timers;

use crate::{
    app_icon, browse, catalog, challenge, cache_db, covers, design, diag, discord, downloads,
    ext_settings, extensions, feed, fonts, glide, global, host, input, library, local,
    menu, migrate, net, page_cache, palette, portable, saved,
    security, segmented, settings, sidebar, solver, sources, stats, store, sync, theme,
    titlebar, track, ui, update, webdav, webviews,
};
pub use shortcuts::{ZoomIn, ZoomOut, ZoomReset};
pub(crate) use shortcuts::{ShowBrowse, ShowExtensions, ShowSettings};
use shortcuts::{
    ApplyNetwork, ClearHostCookies, LockApp, Quit, Search, ShowDownloads,
    ShowFeed, ShowGlobalSearch, ShowHistory, ShowLibrary, ShowSaved,
    ShowShortcuts, ShowStats, ShowUpdates, ToggleSidebar,
};
pub(crate) use timers::note_activity;
use timers::{elapsed_since_ms, is_window_minimized};
use lock::can_lock_app;
pub(crate) use lock::lock_backoff_secs;

use crate::browse::{Browse, OpenManga};
use crate::catalog::Catalog;
use crate::history::History;
use crate::library::{GoBrowse, Library, Resume};
use crate::registry::Registry;
use crate::store::Store;
use gpui::{
    AnyElement, App, AppContext, AsyncApp, Bounds, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, RenderImage, SharedString, StatefulInteractiveElement, Styled, Subscription,
    Window, WindowBounds, WindowOptions, div, prelude::FluentBuilder, px, rgb, size,
};
use crate::host::{Host, HostError};
use crate::images::ImageCache;
use crate::manga::{MangaEvent, MangaView};
use crate::reader::{Reader, ReaderEvent};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, LazyLock, Mutex};


/// UI zoom. Every UI size goes through `u`. Reader pages use real pixels and don't zoom.
static ZOOM: AtomicU32 = AtomicU32::new(1f32.to_bits());
/// Window display DPI scale factor, updated when rendering so background cover decoding scales sharply.
static SCALE_FACTOR: AtomicU32 = AtomicU32::new(1f32.to_bits());

pub fn zoom() -> f32 {
    f32::from_bits(ZOOM.load(Ordering::Relaxed))
}

pub fn scale_factor() -> f32 {
    f32::from_bits(SCALE_FACTOR.load(Ordering::Relaxed))
}

pub(super) fn set_scale_factor(s: f32) {
    let s = if s.is_finite() { s.clamp(1.0, 4.0) } else { 1.0 };
    SCALE_FACTOR.store(s.to_bits(), Ordering::Relaxed);
}

pub(crate) fn set_zoom(z: f32) {
    let z = if z.is_finite() { z } else { 1.0 };
    ZOOM.store(((z * 10.).round() / 10.).clamp(0.7, 2.0).to_bits(), Ordering::Relaxed);
}

pub fn u(v: f32) -> gpui::Pixels {
    px(v * zoom())
}

static SIDEBAR: AtomicU32 = AtomicU32::new(sidebar::WIDE.to_bits());

pub(crate) fn set_sidebar_width(w: f32) {
    SIDEBAR.store(w.to_bits(), Ordering::Relaxed);
}

/// The series panel's width right now, updated synchronously before child screens render.
static PANEL: AtomicU32 = AtomicU32::new(0);
/// The series panel's settled target width for the current open/close/expand transition.
static PANEL_TARGET: AtomicU32 = AtomicU32::new(0);

/// The window's width minus the sidebar and the series panel, as they are this frame, for sizing grids.
pub fn content_width(window: &Window) -> f32 {
    let taken = f32::from_bits(SIDEBAR.load(Ordering::Relaxed)) + f32::from_bits(PANEL.load(Ordering::Relaxed));
    f32::from(titlebar::viewport(window).width) - taken * zoom()
}

/// The window's width minus the sidebar and the series panel's settled target width.
pub fn content_width_target(window: &Window) -> f32 {
    let taken = f32::from_bits(SIDEBAR.load(Ordering::Relaxed)) + f32::from_bits(PANEL_TARGET.load(Ordering::Relaxed));
    f32::from(titlebar::viewport(window).width) - taken * zoom()
}

/// True while the series panel is actively sliding open, closed, or expanding.
pub fn panel_is_animating() -> bool {
    let cur = f32::from_bits(PANEL.load(Ordering::Relaxed));
    let tgt = f32::from_bits(PANEL_TARGET.load(Ordering::Relaxed));
    (cur - tgt).abs() > 0.5
}

/// How long the sidebar takes to slide.
pub const SLIDE: std::time::Duration = std::time::Duration::from_millis(240);
/// How long the series panel takes to glide open/close/expand (`D5 #8 Var B`).
pub const PANEL_SLIDE: std::time::Duration = std::time::Duration::from_millis(290);

struct Assets;

const ICONS: [(&str, &[u8]); 90] = [
    ("icons/backspace.svg", include_bytes!("../../assets/icons/backspace.svg")),
    ("icons/grid.svg", include_bytes!("../../assets/icons/grid.svg")),
    ("icons/rows.svg", include_bytes!("../../assets/icons/rows.svg")),
    ("icons/panorama.svg", include_bytes!("../../assets/icons/panorama.svg")),
    ("icons/icon-folder.svg", include_bytes!("../../assets/icons/icon-folder.svg")),
    ("icons/archive.svg", include_bytes!("../../assets/icons/archive.svg")),
    ("icons/pause.svg", include_bytes!("../../assets/icons/pause.svg")),
    ("icons/upload.svg", include_bytes!("../../assets/icons/upload.svg")),
    ("icons/eye.svg", include_bytes!("../../assets/icons/eye.svg")),
    ("icons/eye-off.svg", include_bytes!("../../assets/icons/eye-off.svg")),
    ("icons/close.svg", include_bytes!("../../assets/icons/close.svg")),
    ("icons/circle.svg", include_bytes!("../../assets/icons/circle.svg")),
    ("icons/grip.svg", include_bytes!("../../assets/icons/grip.svg")),
    ("icons/more.svg", include_bytes!("../../assets/icons/more.svg")),
    ("icons/copy.svg", include_bytes!("../../assets/icons/copy.svg")),
    ("icons/external-link.svg", include_bytes!("../../assets/icons/external-link.svg")),
    ("icons/play.svg", include_bytes!("../../assets/icons/play.svg")),
    ("icons/sparkle.svg", include_bytes!("../../assets/icons/sparkle.svg")),
    ("icons/star.svg", include_bytes!("../../assets/icons/star.svg")),
    ("icons/tracker-anilist-color.svg", include_bytes!("../../assets/icons/tracker-anilist-color.svg")),
    ("icons/tracker-bangumi-color.svg", include_bytes!("../../assets/icons/tracker-bangumi-color.svg")),
    ("icons/tracker-comick-color.svg", include_bytes!("../../assets/icons/tracker-comick-color.svg")),
    ("icons/tracker-hikka-color.svg", include_bytes!("../../assets/icons/tracker-hikka-color.svg")),
    ("icons/tracker-kitsu-color.svg", include_bytes!("../../assets/icons/tracker-kitsu-color.svg")),
    ("icons/tracker-mangabaka-color.svg", include_bytes!("../../assets/icons/tracker-mangabaka-color.svg")),
    ("icons/tracker-mangaupdates-color.svg", include_bytes!("../../assets/icons/tracker-mangaupdates-color.svg")),
    ("icons/tracker-myanimelist-color.svg", include_bytes!("../../assets/icons/tracker-myanimelist-color.svg")),
    ("icons/tracker-shikimori-color.svg", include_bytes!("../../assets/icons/tracker-shikimori-color.svg")),
    ("icons/tracker-anilist.svg", include_bytes!("../../assets/icons/tracker-anilist.svg")),
    ("icons/tracker-bangumi.svg", include_bytes!("../../assets/icons/tracker-bangumi.svg")),
    ("icons/tracker-comick.svg", include_bytes!("../../assets/icons/tracker-comick.svg")),
    ("icons/tracker-hikka.svg", include_bytes!("../../assets/icons/tracker-hikka.svg")),
    ("icons/tracker-kitsu.svg", include_bytes!("../../assets/icons/tracker-kitsu.svg")),
    ("icons/tracker-mangabaka.svg", include_bytes!("../../assets/icons/tracker-mangabaka.svg")),
    ("icons/tracker-mangaupdates.svg", include_bytes!("../../assets/icons/tracker-mangaupdates.svg")),
    ("icons/tracker-myanimelist.svg", include_bytes!("../../assets/icons/tracker-myanimelist.svg")),
    ("icons/tracker-shikimori.svg", include_bytes!("../../assets/icons/tracker-shikimori.svg")),
    ("icons/pin.svg", include_bytes!("../../assets/icons/pin.svg")),
    ("icons/refresh.svg", include_bytes!("../../assets/icons/refresh.svg")),
    ("icons/layout.svg", include_bytes!("../../assets/icons/layout.svg")),
    ("icons/search.svg", include_bytes!("../../assets/icons/search.svg")),
    ("icons/chevron.svg", include_bytes!("../../assets/icons/chevron.svg")),
    ("icons/bookmark.svg", include_bytes!("../../assets/icons/bookmark.svg")),
    ("icons/downloaded.svg", include_bytes!("../../assets/icons/downloaded.svg")),
    ("icons/check.svg", include_bytes!("../../assets/icons/check.svg")),
    ("icons/sidebar.svg", include_bytes!("../../assets/icons/sidebar.svg")),
    ("icons/download.svg", include_bytes!("../../assets/icons/download.svg")),
    ("icons/warning.svg", include_bytes!("../../assets/icons/warning.svg")),
    ("icons/spy-hat.svg", include_bytes!("../../assets/icons/spy-hat.svg")),
    ("icons/spy-glasses.svg", include_bytes!("../../assets/icons/spy-glasses.svg")),
    ("icons/spy-lenses.svg", include_bytes!("../../assets/icons/spy-lenses.svg")),
    ("icons/win-min.svg", include_bytes!("../../assets/icons/win-min.svg")),
    ("icons/win-max.svg", include_bytes!("../../assets/icons/win-max.svg")),
    ("icons/win-restore.svg", include_bytes!("../../assets/icons/win-restore.svg")),
    ("icons/win-close.svg", include_bytes!("../../assets/icons/win-close.svg")),
    ("icons/book-open.svg", include_bytes!("../../assets/icons/book-open.svg")),
    ("icons/calendar.svg", include_bytes!("../../assets/icons/calendar.svg")),
    ("icons/clock.svg", include_bytes!("../../assets/icons/clock.svg")),
    ("icons/columns.svg", include_bytes!("../../assets/icons/columns.svg")),
    ("icons/crop.svg", include_bytes!("../../assets/icons/crop.svg")),
    ("icons/file-text.svg", include_bytes!("../../assets/icons/file-text.svg")),
    ("icons/filter.svg", include_bytes!("../../assets/icons/filter.svg")),
    ("icons/gauge.svg", include_bytes!("../../assets/icons/gauge.svg")),
    ("icons/globe.svg", include_bytes!("../../assets/icons/globe.svg")),
    ("icons/hash.svg", include_bytes!("../../assets/icons/hash.svg")),
    ("icons/home.svg", include_bytes!("../../assets/icons/home.svg")),
    ("icons/key.svg", include_bytes!("../../assets/icons/key.svg")),
    ("icons/keyboard.svg", include_bytes!("../../assets/icons/keyboard.svg")),
    ("icons/languages.svg", include_bytes!("../../assets/icons/languages.svg")),
    ("icons/layers.svg", include_bytes!("../../assets/icons/layers.svg")),
    ("icons/link.svg", include_bytes!("../../assets/icons/link.svg")),
    ("icons/lock.svg", include_bytes!("../../assets/icons/lock.svg")),
    ("icons/maximize.svg", include_bytes!("../../assets/icons/maximize.svg")),
    ("icons/minimize.svg", include_bytes!("../../assets/icons/minimize.svg")),
    ("icons/moon.svg", include_bytes!("../../assets/icons/moon.svg")),
    ("icons/move-vertical.svg", include_bytes!("../../assets/icons/move-vertical.svg")),
    ("icons/palette.svg", include_bytes!("../../assets/icons/palette.svg")),
    ("icons/rotate-cw.svg", include_bytes!("../../assets/icons/rotate-cw.svg")),
    ("icons/server.svg", include_bytes!("../../assets/icons/server.svg")),
    ("icons/shield.svg", include_bytes!("../../assets/icons/shield.svg")),
    ("icons/sliders-horizontal.svg", include_bytes!("../../assets/icons/sliders-horizontal.svg")),
    ("icons/sun.svg", include_bytes!("../../assets/icons/sun.svg")),
    ("icons/swap.svg", include_bytes!("../../assets/icons/swap.svg")),
    ("icons/tag.svg", include_bytes!("../../assets/icons/tag.svg")),
    ("icons/trash.svg", include_bytes!("../../assets/icons/trash.svg")),
    ("icons/type.svg", include_bytes!("../../assets/icons/type.svg")),
    ("icons/wrench.svg", include_bytes!("../../assets/icons/wrench.svg")),
    ("icons/zap.svg", include_bytes!("../../assets/icons/zap.svg")),
    ("icons/zoom-in.svg", include_bytes!("../../assets/icons/zoom-in.svg")),
    ("icons/zoom-out.svg", include_bytes!("../../assets/icons/zoom-out.svg")),
];

impl gpui::AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        Ok(ICONS.iter().find(|(p, _)| *p == path).map(|(_, b)| (*b).into()))
    }
    fn list(&self, _: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(vec![])
    }
}

pub fn search_icon() -> impl IntoElement {
    gpui::svg().path("icons/search.svg").flex_none().size(u(16.)).text_color(rgb(theme::faint()))
}

/// The ✓ glyph falls back to a font where it looks like √, so draw it.
pub fn check(size: f32, color: u32) -> impl IntoElement {
    gpui::svg().path("icons/check.svg").flex_none().size(u(size)).text_color(rgb(color))
}

pub(super) fn load_fonts(cx: &App) {
    let fonts = [
        &include_bytes!("../../fonts/BigShouldersDisplay-ExtraBold.ttf")[..],
        include_bytes!("../../fonts/BigShouldersDisplay-Black.ttf"),
        include_bytes!("../../fonts/IBMPlexSans-Regular.ttf"),
        include_bytes!("../../fonts/IBMPlexSans-Medium.ttf"),
        include_bytes!("../../fonts/IBMPlexSans-SemiBold.ttf"),
        include_bytes!("../../fonts/IBMPlexMono-Regular.ttf"),
        include_bytes!("../../fonts/IBMPlexMono-Medium.ttf"),
    ];
    if let Err(e) = cx.text_system().add_fonts(fonts.into_iter().map(std::borrow::Cow::Borrowed).collect()) {
        tracing::warn!(target: "fonts", "{e}");
    }
}

pub fn pill(id: &'static str, label: impl Into<SharedString>, primary: bool) -> gpui::Stateful<gpui::Div> {
    ui::pill(id, label, primary)
}

pub(crate) struct Tip(pub SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        ui::tooltip_box(self.0.clone())
    }
}

/// Hover-revealed button that clears a series' reading progress from History and Continue reading.
pub(crate) fn remove_history_button(
    id: impl Into<gpui::ElementId>,
    group: impl Into<SharedString>,
    overlay: bool,
) -> gpui::Stateful<gpui::Div> {
    let grp: SharedString = group.into();
    let rm_grp: SharedString = SharedString::from(format!("rm-{grp}"));
    div()
        .id(id)
        .group(rm_grp.clone())
        .flex_none()
        .size(u(24.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        // Over a cover it needs its own backing to show on bright art
        .when(overlay, |d| d.absolute().top(u(6.)).right(u(6.)).size(u(26.)).rounded(u(design::resolved().radii.pill)).bg(theme::scrim(0xB8)).hover(|s| s.bg(theme::scrim(0xE0))))
        .opacity(0.0)
        .group_hover(grp, |s| s.opacity(1.0))
        .tooltip(|_, cx| cx.new(|_| Tip("Remove from history".into())).into())
        .child(
            gpui::svg()
                .path("icons/win-close.svg")
                .flex_none()
                .size(u(12.))
                .text_color(rgb(if overlay { crate::ui::COVER_SCRIM_TEXT } else { theme::muted() }))
                .group_hover(rm_grp, |s| s.size(u(15.)).text_color(rgb(if overlay { crate::ui::COVER_SCRIM_TEXT } else { theme::text() }))),
        )
}

/// Shared banner offering Undo after removing items from History or Continue reading.
pub(crate) fn history_undo_banner(
    id_prefix: &'static str,
    store: Entity<Store>,
    series_count: usize,
    event_count: usize,
    seq: u64,
) -> gpui::AnyElement {
    let message = match (series_count, event_count) {
        (0, 1) => "Removed 1 entry from history.".into(),
        (0, e) => format!("Cleared {e} entries from history."),
        (1, 0) => "Removed 1 series from history.".into(),
        (s, 0) => format!("Cleared {s} series from history."),
        (s, e) => {
            let e_unit = if e == 1 { "entry" } else { "entries" };
            format!("Cleared {s} series and {e} {e_unit} from history.")
        }
    };
    let r = design::resolved();
    let show_cd = matches!(r.families.bulk_undo, design::Variant::B | design::Variant::C | design::Variant::D);
    let countdown = show_cd.then(|| (SharedString::from(format!("{id_prefix}-undo-cd-{seq}")), store::UNDO_FOR));
    let undo_store = store.clone();
    let undo_btn = ui::action_button_compact(
        format!("{id_prefix}-undo"),
        "Undo",
        ui::ButtonTone::AccentText,
    )
    .on_click(move |_, _, cx| {
        undo_store.update(cx, |s, cx| s.undo_history(cx));
    })
    .into_any_element();
    let dismiss_btn = ui::icon_button_compact(
        format!("{id_prefix}-dismiss"),
        "icons/close.svg",
        ui::ButtonTone::Ghost,
        ui::ControlState::Normal,
    )
    .tooltip(|_, cx| cx.new(|_| Tip("Dismiss".into())).into())
    .on_click(move |_, _, cx| {
        store.update(cx, |s, cx| s.dismiss_history_undo(cx));
    })
    .into_any_element();
    ui::undo_banner(id_prefix, message, countdown, undo_btn, dismiss_btn).into_any_element()
}

#[derive(Clone)]
pub struct Source {
    pub host: Arc<Host>,
    pub id: String,
    pub name: String,
    /// Empty when the extension was removed.
    pub lang: String,
    pub base_url: String,
    /// False for a saved series whose extension was removed.
    pub installed: bool,
}

impl Source {
    pub async fn call(&self, cx: &mut AsyncApp, op: &str, mut params: Value) -> Result<Value, String> {
        params["source"] = self.id.clone().into();
        call(&self.host, cx, op, params).await
    }

    /// Resolves a merged chapter's originating source when `_sourceId` is attached.
    pub fn for_chapter(&self, ch: &Value) -> Source {
        let Some(id) = ch["_sourceId"].as_str().filter(|id| !id.is_empty() && *id != self.id) else {
            return self.clone();
        };
        Source {
            host: self.host.clone(),
            id: id.to_owned(),
            name: ch["_sourceName"].as_str().unwrap_or(&self.name).to_owned(),
            lang: self.lang.clone(),
            base_url: String::new(),
            installed: self.installed,
        }
    }
}

// Per-host challenge locks live in `challenge::host_lock` so different sites solve concurrently.

pub fn set_custom_user_agent(ua: &str) {
    net::set_custom_user_agent(ua);
}

/// Calls the host, and on a Cloudflare check solves it (with the user's solver if one is set) and retries once.
pub async fn call(host: &Arc<Host>, cx: &mut AsyncApp, op: &str, params: Value) -> Result<Value, String> {
    call_raw(host, cx, op, params)
        .await
        .map(|shared| Arc::try_unwrap(shared).unwrap_or_else(|a| (*a).clone()))
        .map_err(|e| readable(&e))
}

/// Shown when a site wants a sign-in or its own check. Browse and the series page offer to open the site.
pub const NEEDS_SITE: &str = "The site wants you signed in or checked first. Open it, finish there, then try again.";
pub const RATE_LIMITED: &str = "The site is limiting requests right now. Wait a minute, then try again.";

/// Host errors arrive as Java exceptions with a stack trace. Keep the message.
pub(super) fn readable(e: &str) -> String {
    let line = e.lines().next().unwrap_or("").trim();
    if line.contains("HTTP error 401") || line.contains("Open in WebView") {
        return NEEDS_SITE.into();
    }
    if line.contains("HTTP error 429") {
        return RATE_LIMITED.into();
    }
    if line.contains("HTTP error 503") {
        return "HTTP error 503".into();
    }
    // The host joins every cause with arrows, and the first says enough.
    let line = line.split(" <- ").next().unwrap_or(line);
    const GENERIC_ERR: &str = "The source ran into an unexpected error. Try again or check for an extension update.";
    let is_java_class = |s: &str| {
        !s.contains(' ')
            && s.contains('.')
            && (s.ends_with("Exception") || s.ends_with("Error"))
    };
    match line.split_once(": ") {
        Some((class, msg)) if is_java_class(class) => {
            let trimmed = msg.trim();
            if trimmed.is_empty()
                || class.ends_with("NullPointerException")
                || trimmed.starts_with("Cannot invoke ")
                || trimmed.starts_with("Attempt to invoke ")
            {
                GENERIC_ERR.into()
            } else {
                trimmed.into()
            }
        }
        None if is_java_class(line) => GENERIC_ERR.into(),
        _ => line.into(),
    }
}

#[derive(Hash, PartialEq, Eq, Clone, Debug)]
struct UpdateKey {
    source: String,
    url: String,
    needs_details: bool,
    needs_chapters: bool,
    chapters_hash: u64,
}

fn fnv1a_value(v: &Value) -> u64 {
    const OFFSET: u64 = 0xcbf29ce484222325;
    const PRIME: u64 = 0x100000001b3;
    let bytes = serde_json::to_vec(v).unwrap_or_default();
    let mut hash = OFFSET;
    for b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

fn update_key(op: &str, params: &Value) -> Option<UpdateKey> {
    if op != "update" {
        return None;
    }
    let chapters_hash = match params["chapters"].as_array() {
        Some(a) if !a.is_empty() => fnv1a_value(&params["chapters"]),
        _ => 0,
    };
    Some(UpdateKey {
        source: params["source"].as_str()?.to_string(),
        url: params["manga"]["url"].as_str()?.to_string(),
        needs_details: params["needsDetails"].as_bool().unwrap_or(true),
        needs_chapters: params["needsChapters"].as_bool().unwrap_or(true),
        chapters_hash,
    })
}

type UpdateResult = Result<Arc<Value>, String>;
type UpdateWaiters = HashMap<UpdateKey, Vec<futures::channel::oneshot::Sender<UpdateResult>>>;

static INFLIGHT_UPDATES: LazyLock<Mutex<UpdateWaiters>> = LazyLock::new(Mutex::default);

struct UpdateGuard(Option<UpdateKey>);

impl Drop for UpdateGuard {
    fn drop(&mut self) {
        if let Some(key) = self.0.take()
            && let Some(waiters) = INFLIGHT_UPDATES.lock().unwrap_or_else(|e| e.into_inner()).remove(&key)
        {
            for tx in waiters {
                let _ = tx.send(Err("Series update was interrupted".into()));
            }
        }
    }
}

async fn call_raw(host: &Arc<Host>, cx: &mut AsyncApp, op: &str, params: Value) -> UpdateResult {
    let Some(key) = update_key(op, &params) else {
        return call_raw_inner(host, cx, op, params).await.map(Arc::new);
    };
    let rx = {
        let mut map = INFLIGHT_UPDATES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(waiters) = map.get_mut(&key) {
            let (tx, rx) = futures::channel::oneshot::channel();
            waiters.push(tx);
            Some(rx)
        } else {
            map.insert(key.clone(), Vec::new());
            None
        }
    };
    if let Some(rx) = rx {
        return match rx.await {
            Ok(res) => res,
            Err(_) => Err("Series update was interrupted".into()),
        };
    }
    let mut guard = UpdateGuard(Some(key.clone()));
    let res = call_raw_inner(host, cx, op, params).await;
    guard.0 = None;
    let waiters = INFLIGHT_UPDATES.lock().unwrap_or_else(|e| e.into_inner()).remove(&key).unwrap_or_default();
    match res {
        Ok(val) => {
            let shared = Arc::new(val);
            for tx in waiters {
                let _ = tx.send(Ok(Arc::clone(&shared)));
            }
            Ok(shared)
        }
        Err(err) => {
            for tx in waiters {
                let _ = tx.send(Err(err.clone()));
            }
            Err(err)
        }
    }
}

async fn call_raw_inner(host: &Arc<Host>, cx: &mut AsyncApp, op: &str, params: Value) -> Result<Value, String> {
    // Per-source serialization lives in Host.kt (withSourceLock); no 30s polling needed here.
    match host.call(op, params.clone()).await {
        Err(HostError::Challenge { url: first_url, .. }) => {
            let hlock = challenge::host_lock(&challenge::host_key_from_url(&first_url));
            let _solving = hlock.lock_arc().await;
            // Another request to this same host may have solved it while we waited.
            let (url, user_agent) = match host.call(op, params.clone()).await {
                Err(HostError::Challenge { url, user_agent }) => (url, user_agent),
                other => return other.map_err(|e| e.to_string()),
            };
            let attempt = match solver::url() {
                Some(base) => {
                    let url = url.clone();
                    cx.background_executor().spawn(async move { solver::running(&base).then(|| solver::solve(&base, &url)) }).await
                }
                None => None,
            };
            match attempt {
                Some(Ok(solved)) => {
                    let _ = host.set_cookies(&url, solved.cookies).await;
                    let _ = host.call("setUserAgent", serde_json::json!({ "url": url, "userAgent": solved.user_agent })).await;
                    match host.call(op, params.clone()).await {
                        Err(HostError::Challenge { .. }) => tracing::info!(target: "solver", "The solver's cookies didn't pass {url}, trying the webview"),
                        other => return other.map_err(|e| e.to_string()),
                    }
                }
                Some(Err(e)) => tracing::warn!(target: "solver", "{e}, trying the webview"),
                None => {}
            }
            let custom_ua = net::custom_user_agent();
            let effective_ua = custom_ua.unwrap_or_else(|| challenge::browser_user_agent(user_agent));
            let solved = cx.update(|cx| challenge::solve(cx, host.clone(), url.clone(), effective_ua));
            match solved.await {
                Ok(Ok(true)) => match host.call(op, params.clone()).await {
                    Err(HostError::Challenge { .. }) => {
                        let _ = host.call("browserOnly", serde_json::json!({ "url": url })).await;
                        host.call(op, params).await.map_err(|e| e.to_string())
                    }
                    other => other.map_err(|e| e.to_string()),
                },
                Ok(Ok(false)) => Err("Verification could not apply site cookies or user agent".into()),
                Ok(Err(msg)) => Err(msg),
                Err(_) => Err("Verification was canceled".into()),
            }
        }
        other => other.map_err(|e| e.to_string()),
    }
}


/// NANO_DEMO=<n> opens the nth popular series and pages through it (memory check).
#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn errors_read_like_sentences() {
        assert_eq!(super::readable("eu.kanade.tachiyomi.network.HttpException: HTTP error 503\n\tat x"), "HTTP error 503");
        assert!(super::readable("eu.kanade.tachiyomi.network.HttpException: HTTP error 429").starts_with("The site is limiting"));
        assert_eq!(super::readable("Verification was canceled"), "Verification was canceled");
        assert_eq!(super::readable("java.io.IOException: no luck <- java.io.IOException: no luck"), "no luck");
        assert!(super::readable("java.lang.NullPointerException").starts_with("The source ran into"));
        assert!(super::readable("java.lang.NullPointerException: Cannot invoke foo()").starts_with("The source ran into"));
        assert!(super::readable("java.lang.NoSuchMethodError").starts_with("The source ran into"));
    }

    #[test]
    fn update_key_matches_equivalent_requests_only() {
        let req = |details: Option<bool>, chs: Vec<&str>| {
            let mut v = json!({
                "source": "7537715367149829912",
                "manga": { "url": "/m/1" },
                "chapters": chs.into_iter().map(|u| json!({ "url": u })).collect::<Vec<_>>(),
            });
            if let Some(d) = details {
                v["needsDetails"] = json!(d);
            }
            v
        };
        assert!(super::update_key("pages", &req(None, vec![])).is_none());
        let a = super::update_key("update", &req(None, vec!["/c1"])).unwrap();
        let b = super::update_key("update", &req(Some(true), vec!["/c1"])).unwrap();
        let diff_chs = super::update_key("update", &req(Some(true), vec!["/c1", "/c2"])).unwrap();
        let c = super::update_key("update", &req(Some(false), vec!["/c1"])).unwrap();
        let d = super::update_key("update", &req(Some(true), vec![])).unwrap();
        assert_eq!(a, b);
        assert_ne!(a, diff_chs);
        assert_ne!(a, c);
        assert_ne!(a, d);
        assert_eq!(d.chapters_hash, 0);
    }

    #[test]
    fn app_lock_helpers_require_method_and_backoff_exponentially() {
        assert!(!super::lock::can_lock_app("", false));
        assert!(super::lock::can_lock_app("pbkdf2-v1$...", false));
        assert!(super::lock::can_lock_app("", true));
        assert_eq!(super::lock::lock_backoff_secs(1), 0);
        assert_eq!(super::lock::lock_backoff_secs(3), 0);
        assert_eq!(super::lock::lock_backoff_secs(4), 5);
        assert_eq!(super::lock::lock_backoff_secs(5), 10);
        assert_eq!(super::lock::lock_backoff_secs(6), 20);
        assert_eq!(super::lock::lock_backoff_secs(20), 300);
    }

    #[test]
    fn legacy_data_dir_migrates_once_without_overwriting_new_dir() {
        let base = std::env::temp_dir().join(format!("kuroyomi-migrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let old = base.join("NanoYomiPlus");
        let new = base.join("KuroYomi");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("marker.txt"), "ok").unwrap();

        let picked = super::startup::resolve_data_dir(new.clone(), old.clone());
        assert_eq!(picked, new);
        assert!(new.join("marker.txt").is_file());
        assert!(!old.exists());

        // When both exist, keep the new folder untouched.
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("legacy.txt"), "stay").unwrap();
        let picked2 = super::startup::resolve_data_dir(new.clone(), old.clone());
        assert_eq!(picked2, new);
        assert!(old.join("legacy.txt").is_file());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn elapsed_since_ms_handles_backward_clock_jumps() {
        assert_eq!(super::timers::elapsed_since_ms(1_000, 400), Some(600));
        assert_eq!(super::timers::elapsed_since_ms(1_000, 1_000), Some(0));
        assert_eq!(super::timers::elapsed_since_ms(900, 1_000), None);
    }
}


/// FNV-1a, for file names that must stay the same across Rust versions (DefaultHasher can change).
pub fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

pub fn demo() -> Option<usize> {
    #[cfg(debug_assertions)]
    {
        std::env::var("NANO_DEMO").ok().map(|v| v.parse().unwrap_or(0))
    }
    #[cfg(not(debug_assertions))]
    {
        None
    }
}

/// NANO_DEMO_MODE picks a screen state for testing (debug builds only).
pub fn demo_mode() -> String {
    #[cfg(debug_assertions)]
    {
        std::env::var("NANO_DEMO_MODE").unwrap_or_default()
    }
    #[cfg(not(debug_assertions))]
    {
        String::new()
    }
}

static PENDING_IMAGE_DROPS: LazyLock<Mutex<Vec<Arc<RenderImage>>>> = LazyLock::new(Mutex::default);

/// Queues GPU textures to be freed on the next UI render pass when dropped without `&mut App` (e.g. `Reader::drop`).
pub fn queue_drop_images(images: Vec<Arc<RenderImage>>) {
    if images.is_empty() {
        return;
    }
    PENDING_IMAGE_DROPS.lock().unwrap_or_else(|e| e.into_inner()).extend(images);
}

fn drain_pending_image_drops(window: &mut Window, cx: &mut App) {
    let batch = {
        let mut q = PENDING_IMAGE_DROPS.lock().unwrap_or_else(|e| e.into_inner());
        if q.is_empty() {
            return;
        }
        std::mem::take(&mut *q)
    };
    drop_images(cx, Some(window), batch);
}

/// Frees the GPU copies. Pass the window if you're inside one, since GPUI can't reach it while it's borrowed.
pub fn drop_images(cx: &mut App, mut window: Option<&mut Window>, images: Vec<Arc<RenderImage>>) {
    for image in images {
        cx.drop_image(image, window.as_deref_mut());
    }
}


#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Tab {
    Library,
    Updates,
    Feed,
    Search,
    Downloads,
    Saved,
    Browse,
    Extensions,
    History,
    Stats,
    Settings,
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Tab::Library => "Library",
            Tab::Updates => "Updates",
            Tab::Feed => "Feed",
            Tab::Search => "Global Search",
            Tab::Downloads => "Downloads",
            Tab::Saved => "Offline",
            Tab::Browse => "Browse",
            Tab::Extensions => "Extensions",
            Tab::History => "History",
            Tab::Stats => "Statistics",
            Tab::Settings => "Settings",
        }
    }
}

pub(crate) fn open_folder(path: &std::path::Path) {
    let target = path.to_path_buf();
    std::thread::Builder::new()
        .name("open-folder".into())
        .spawn(move || {
            if let Err(e) = std::fs::create_dir_all(crate::fs_util::long_path(&target)) {
                tracing::warn!(target: "fs", "create_dir_all {}: {e}", target.display());
            }
            #[cfg(target_os = "windows")]
            let res = std::process::Command::new("explorer").arg(&target).spawn();
            #[cfg(target_os = "macos")]
            let res = std::process::Command::new("open").arg(&target).spawn();
            #[cfg(all(unix, not(target_os = "macos")))]
            let res = std::process::Command::new("xdg-open").arg(&target).spawn();
            if let Err(e) = res {
                tracing::warn!(target: "fs", "open_folder {}: {e}", target.display());
            }
        })
        .ok();
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BrowseSub {
    Sources,
    Extensions,
    Migrate,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DownloadsSub {
    Queue,
    Downloaded,
}

pub(crate) struct Root {
    pub(crate) cache: Entity<ImageCache>,
    pub(crate) store: Entity<Store>,
    pub(crate) registry: Entity<Registry>,
    pub(crate) tab: Tab,
    pub(crate) browse_sub: BrowseSub,
    pub(crate) browse_in_source: bool,
    downloads_sub: DownloadsSub,
    pub(crate) browse_tabs: segmented::Segmented,
    downloads_tabs: segmented::Segmented,
    pub(crate) library: Entity<Library>,
    pub(crate) browse: Entity<Browse>,
    pub(crate) sources_view: Entity<sources::SourcesView>,
    pub(crate) global: Entity<global::GlobalSearch>,
    catalog: Option<Entity<Catalog>>,
    history: Option<Entity<History>>,
    feed: Option<Entity<feed::Feed>>,
    stats: Option<Entity<stats::StatsView>>,
    saved: Option<Entity<saved::Saved>>,
    pub(crate) settings: Option<Entity<settings::Settings>>,
    manga: Option<(Entity<MangaView>, Subscription)>,
    pub(crate) migrate: Option<(Entity<migrate::Migrate>, Subscription)>,
    reader: Option<(Entity<Reader>, Subscription)>,
    menu: Entity<menu::SeriesMenu>,
    pub(crate) palette: Option<palette::Palette>,
    shortcuts_open: bool,
    shortcuts_scroll: gpui::ScrollHandle,
    /// A site check or sign-in shown over the window.
    pub(crate) check: Option<Entity<challenge::Check>>,
    pub(crate) check_sub: Option<Subscription>,
    /// An extension's view that wants a tap, by its view id.
    pub(crate) ext_check: Option<(i64, Entity<challenge::Check>, Subscription)>,
    ext_settings: Option<(Entity<ext_settings::ExtSettings>, Subscription)>,
    banner: Entity<update::Banner>,
    /// The series panel that's sliding shut, kept until it's out of sight.
    closing: Option<Entity<MangaView>>,
    /// Bumped each time the panel opens or closes, or the sidebar folds, so their slides start over.
    panel_moves: usize,
    panel_expanded: bool,
    panel_width: Option<f32>,
    panel_drag: Option<(f32, f32)>,
    panel_last_w: f32,
    panel_anim_start: Option<(std::time::Instant, f32)>,
    pub(crate) sidebar_moves: usize,
    /// The extension whose sidebar row was right-clicked, and where
    pub(crate) pin_menu: Option<(String, String, gpui::Point<gpui::Pixels>)>,
    pub(crate) side_moves: sidebar::Reflow,
    pub(crate) side_scroll: gpui::ScrollHandle,
    pub(crate) side_short: bool,
    /// Extension icons shown in the sidebar.
    pub(crate) icons: covers::Covers,
    pub(crate) palette_covers: covers::Covers,
    /// App Lock state (launch + optional idle auto-lock with PIN / Windows Hello).
    pub(crate) locked: bool,
    last_activity: std::time::Instant,
    lock_pin: Entity<input::TextInput>,
    lock_scroll: gpui::ScrollHandle,
    lock_err: String,
    lock_busy: bool,
    lock_hello_waiting: bool,
    lock_show_pin_a: bool,
    lock_failures: u32,
    lock_retry_at: Option<std::time::Instant>,
    lock_backoff_task: Option<gpui::Task<()>>,
    pending_lock_focus: bool,
    stealth_chrome_applied: Option<bool>,
    legacy_data_notice: Option<String>,
    toasts: std::collections::VecDeque<ToastEntry>,
    toast_seq: u64,
    clearing_cookies: bool,
    host_handle: Arc<Host>,
    data_dir: PathBuf,
    root_hwnd: Option<isize>,
    _scheduler_task: gpui::Task<()>,
    lock_timer_task: Option<gpui::Task<()>>,
    lock_timer_on: bool,
    pub(crate) focus: gpui::FocusHandle,
    _subs: Vec<Subscription>,
}

#[derive(Clone, Debug)]
pub(super) struct ToastEntry {
    pub(super) msg: String,
    pub(super) tone: ui::ToastTone,
    pub(super) seq: u64,
}

pub(super) const MAX_VISIBLE_TOASTS: usize = 3;

/// Inserts `entry` into `queue` capped at `max_len`, evicting the oldest non-error toast first
/// so unread error notifications are never dropped (`Lab v2` Tab 19 `ca-bn-A`).
pub(super) fn push_toast_bounded(queue: &mut std::collections::VecDeque<ToastEntry>, entry: ToastEntry, max_len: usize) {
    if max_len == 0 {
        return;
    }
    while queue.len() >= max_len {
        if let Some(pos) = queue.iter().position(|t| t.tone != ui::ToastTone::Error) {
            queue.remove(pos);
        } else {
            queue.pop_front();
        }
    }
    queue.push_back(entry);
}

#[cfg(test)]
mod toast_tests {
    use super::*;

    #[test]
    fn push_toast_bounded_evicts_oldest_non_error_first() {
        let mut q = std::collections::VecDeque::new();
        push_toast_bounded(&mut q, ToastEntry { msg: "err1".into(), tone: ui::ToastTone::Error, seq: 1 }, 3);
        push_toast_bounded(&mut q, ToastEntry { msg: "info2".into(), tone: ui::ToastTone::Info, seq: 2 }, 3);
        push_toast_bounded(&mut q, ToastEntry { msg: "ok3".into(), tone: ui::ToastTone::Ok, seq: 3 }, 3);
        push_toast_bounded(&mut q, ToastEntry { msg: "info4".into(), tone: ui::ToastTone::Info, seq: 4 }, 3);
        let seqs: Vec<u64> = q.iter().map(|t| t.seq).collect();
        assert_eq!(seqs, vec![1, 3, 4], "unread error toast 1 must survive eviction");
    }
}

pub(super) struct BottomOverlays {
    pub(super) hide_for_drawer: bool,
    pub(super) show_app_banner: bool,
    pub(super) app_banner_bottom: f32,
    pub(super) show_lib_pill: bool,
    pub(super) lib_pill_bottom: f32,
    pub(super) show_undo: bool,
    pub(super) undo_bottom: f32,
    pub(super) show_ext_banner: bool,
    pub(super) ext_banner_bottom: f32,
    pub(super) show_check_pill: bool,
    pub(super) check_pill_bottom: f32,
    pub(super) toast_bottom: f32,
}


pub(crate) fn apply_network_prefs(host: &Arc<Host>, prefs: &store::Prefs, cx: &mut App) {
    net::configure(
        &prefs.doh_provider,
        &prefs.doh_url,
        &prefs.proxy_url,
        prefs.use_native_certs,
        prefs.allow_insecure_http,
        &prefs.custom_user_agent,
    );
    let doh = net::doh_url_for_host(&prefs.doh_provider, &prefs.doh_url);
    let enabled = prefs.data_saver;
    let quality = if prefs.data_saver_quality == 0 { 65 } else { prefs.data_saver_quality.clamp(40, 90) };
    let proxy = prefs.data_saver_proxy.clone();
    let allow_http = prefs.allow_insecure_http;
    let md_access = prefs.mangadex_access_token.clone();
    let md_expires = prefs.mangadex_token_expires_at;
    let host = host.clone();
    cx.spawn(async move |_| {
        if let Err(e) = host.set_doh(&doh).await {
            let msg = format!("Host DoH apply failed: {e}");
            tracing::warn!(target: "network", "{msg}");
            diag::record(1, "network", &msg);
        }
        if let Err(e) = host.set_data_saver(enabled, quality, &proxy, allow_http).await {
            let msg = format!("Host Data Saver apply failed: {e}");
            tracing::warn!(target: "network", "{msg}");
            diag::record(1, "network", &msg);
        }
        if let Err(e) = host.set_mangadex_auth(&md_access, md_expires).await {
            let msg = format!("Host MangaDex auth apply failed: {e}");
            tracing::warn!(target: "network", "{msg}");
            diag::record(1, "network", &msg);
        }
    })
    .detach();
}

