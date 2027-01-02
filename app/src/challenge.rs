//! Site checks and sign-ins in a web view inside the main window, with its cookies handed to the extension host.

use crate::host::Host;
use crate::store::Store;
use crate::{theme, u, ui};
use futures::channel::oneshot;
use gpui::{
    App, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, Render, Size,
    StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window, WindowHandle, div, prelude::FluentBuilder, px, rgb,
};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::Duration;

static HOST_LOCKS: LazyLock<Mutex<HashMap<String, Weak<async_lock::Mutex<()>>>>> = LazyLock::new(Mutex::default);
static CHECK_UI_LOCK: LazyLock<Arc<async_lock::Mutex<()>>> = LazyLock::new(|| Arc::new(async_lock::Mutex::new(())));

/// Normalizes a URL into a lowercase host key (IPv6-safe) for per-host challenge locking.
pub fn host_key_from_url(url: &str) -> String {
    let trimmed = url.trim();
    let rest = trimmed.split_once("://").map_or(trimmed, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let hostport = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
    if let Some(after) = hostport.strip_prefix('[')
        && let Some((v6, tail)) = after.split_once(']')
        && !v6.is_empty()
        && (tail.is_empty() || tail.starts_with(':'))
    {
        return format!("[{}]", v6.to_ascii_lowercase());
    }
    let host = hostport.split_once(':').map_or(hostport, |(h, _)| h).trim().trim_end_matches('.');
    if host.is_empty() {
        trimmed.to_ascii_lowercase()
    } else {
        host.to_ascii_lowercase()
    }
}

/// Returns a per-host async mutex so different sites can solve challenges concurrently without racing the same site.
pub fn host_lock(host_key: &str) -> Arc<async_lock::Mutex<()>> {
    let mut map = HOST_LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    if map.len() > 64 {
        map.retain(|_, w| w.strong_count() > 0);
    }
    if let Some(existing) = map.get(host_key).and_then(Weak::upgrade) {
        return existing;
    }
    let next = Arc::new(async_lock::Mutex::new(()));
    map.insert(host_key.to_string(), Arc::downgrade(&next));
    next
}

fn registrable_domain(host: &str) -> String {
    let clean = host.trim().trim_start_matches('.').trim_end_matches('.').to_ascii_lowercase();
    if clean.is_empty() || clean.contains(':') || clean.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return clean;
    }
    let labels: Vec<&str> = clean.split('.').filter(|l| !l.is_empty()).collect();
    if labels.len() <= 2 {
        return labels.join(".");
    }
    const MULTI_SUFFIX_3: &[&str] = &["s3.amazonaws.com"];
    if labels.len() >= 4 {
        let tail3 = format!("{}.{}.{}", labels[labels.len() - 3], labels[labels.len() - 2], labels[labels.len() - 1]);
        if MULTI_SUFFIX_3.contains(&tail3.as_str()) {
            return labels[labels.len() - 4..].join(".");
        }
    }
    let tail2 = format!("{}.{}", labels[labels.len() - 2], labels[labels.len() - 1]);
    const MULTI_TLD: &[&str] = &[
        "co.uk", "org.uk", "ac.uk", "gov.uk", "com.au", "net.au", "org.au", "gov.au", "edu.au",
        "co.jp", "ne.jp", "or.jp", "ac.jp", "go.jp", "lg.jp", "ed.jp",
        "com.br", "com.mx", "co.kr", "co.in", "com.tw", "com.hk", "co.nz", "co.za",
        "co.id", "com.sg", "com.ar", "com.tr", "com.vn", "co.th", "com.ph", "com.my",
        "com.pe", "com.co", "com.ua", "org.ua", "net.ua", "com.pl", "net.pl", "org.pl",
        "eu.org", "pages.dev", "github.io", "workers.dev", "netlify.app", "vercel.app",
        "blogspot.com", "wordpress.com",
    ];
    if MULTI_TLD.contains(&tail2.as_str()) && labels.len() >= 3 {
        labels[labels.len() - 3..].join(".")
    } else {
        tail2
    }
}

fn is_tracker_or_ad_base(base: &str) -> bool {
    matches!(
        base,
        "cloudflare.com"
            | "challenges.cloudflare.com"
            | "doubleclick.net"
            | "googlesyndication.com"
            | "google-analytics.com"
            | "googletagmanager.com"
            | "googleadservices.com"
            | "facebook.net"
            | "scorecardresearch.com"
            | "taboola.com"
            | "outbrain.com"
            | "criteo.com"
            | "adnxs.com"
    )
}

fn is_sso_redirect_url(url: &str, host: &str) -> bool {
    let sub_match = ["login.", "auth.", "sso.", "oauth.", "accounts.", "signin."]
        .iter()
        .any(|p| host.starts_with(p));
    if sub_match {
        return true;
    }
    let path = url
        .split_once("://")
        .map_or(url, |(_, r)| r)
        .split_once('/')
        .map_or("", |(_, p)| p)
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    ["oauth", "auth", "login", "sso", "signin"]
        .iter()
        .any(|seg| path.split('/').any(|s| s == *seg))
}

fn url_scheme_and_host(url: &str) -> Option<(String, String)> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let scheme_l = scheme.to_ascii_lowercase();
    if scheme_l != "http" && scheme_l != "https" {
        return None;
    }
    let auth = rest.split(['/', '?', '#']).next()?;
    let hostport = auth.rsplit_once('@').map_or(auth, |(_, hp)| hp);
    let host = if let Some(after) = hostport.strip_prefix('[') {
        let (v6, tail) = after.split_once(']')?;
        if v6.is_empty() || !(tail.is_empty() || tail.starts_with(':')) {
            return None;
        }
        v6.to_ascii_lowercase()
    } else {
        let h = hostport.split_once(':').map_or(hostport, |(h, _)| h).trim().trim_end_matches('.');
        if h.is_empty() { return None; }
        h.to_ascii_lowercase()
    };
    Some((scheme_l, host))
}

fn filter_site_cookies(cookies: &[wry::cookie::Cookie<'static>], target_url: &str, visited_urls: &[String]) -> Vec<(String, Vec<String>)> {
    let mut allowed_bases: HashSet<String> = HashSet::new();
    let mut default_scheme = "https".to_string();
    let mut target_base = String::new();
    if let Some((scheme, host)) = url_scheme_and_host(target_url) {
        default_scheme = scheme;
        target_base = registrable_domain(&host);
        if !target_base.is_empty() {
            allowed_bases.insert(target_base.clone());
        }
    }
    // Only allow visited redirect bases when they are first-party or look like an SSO/auth hop (never ads/trackers).
    for u in visited_urls {
        if let Some((_, host)) = url_scheme_and_host(u) {
            let base = registrable_domain(&host);
            if !is_tracker_or_ad_base(&base) && (base == target_base || is_sso_redirect_url(u, &host)) {
                allowed_bases.insert(base);
            }
        }
    }
    let mut grouped: HashMap<String, Vec<String>> = HashMap::new();
    for c in cookies {
        let domain = c
            .domain()
            .map(|d| d.trim().trim_start_matches('.').trim_end_matches('.').to_ascii_lowercase())
            .filter(|d| !d.is_empty())
            .or_else(|| url_scheme_and_host(target_url).map(|(_, h)| h))
            .unwrap_or_default();
        if domain.is_empty() {
            continue;
        }
        let base = registrable_domain(&domain);
        if !allowed_bases.contains(&base) {
            continue;
        }
        let scheme = if c.secure() == Some(true) { "https" } else { default_scheme.as_str() };
        let host_fmt = if domain.contains(':') && !domain.starts_with('[') {
            format!("[{domain}]")
        } else {
            domain
        };
        let path = c.path().unwrap_or("/");
        let path_fmt = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
        let cookie_url = format!("{scheme}://{host_fmt}{path_fmt}");
        grouped.entry(cookie_url).or_default().push(c.to_string());
    }
    let mut out: Vec<(String, Vec<String>)> = grouped.into_iter().collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

const PAGE_STATE_JS: &str = r#"(() => {
  const title = (document.title || '').toLowerCase();
  const text = (document.body?.innerText || '').trim();
  const textLow = text.slice(0, 1200).toLowerCase();
  const challenge = /just a moment|attention required|un instant|checking your browser|ddos-guard|access denied|verifying you are human|please verify|error 10(15|20)|sucuri website firewall|incapsula incident/.test(title)
    || /checking your browser before accessing|verify you are human|enable javascript and cookies to continue|ddos protection by|ray id:|error code 1020|error code 1015/.test(textLow)
    || !!document.querySelector('#challenge-form, #challenge-running, #challenge-stage, #cf-challenge-running, #cf-please-wait, #cf-error-details, .cf-browser-verification, [name="cf-turnstile-response"], .g-recaptcha, .h-captcha, #ddos-guard, [data-sitekey]');
  if (challenge) return 'challenge';
  if (document.readyState === 'complete' && text.length > 0) return 'passed';
  return 'loading';
})()"#;

/// The checkbox as [left, top, width, height], or [] once it's solved.
const WIDGET_JS: &str = r#"(() => {
  const input = document.querySelector('[name="cf-turnstile-response"]');
  if (input?.value) return [];
  const box = input?.parentElement;
  if (!box) return null;
  let r = box.getBoundingClientRect();
  if (r.width < 100 || r.height < 60) return null;
  if (r.top < 0 || r.left < 0 || r.bottom > innerHeight || r.right > innerWidth) {
    box.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
    r = box.getBoundingClientRect();
  }
  // Its frame is hidden from us, so trim a wide box to size.
  const style = getComputedStyle(box);
  const centred = /center|end|right/.test(style.justifyContent + ' ' + style.textAlign);
  const compact = r.height > 100;
  const width = centred ? r.width : Math.min(r.width, compact ? 150 : 300);
  const height = centred ? r.height : Math.min(r.height, compact ? 140 : 65);
  return [r.left, r.top, width, height].map(Math.round);
})()"#;

/// The checkbox alone is small enough to miss, so checks are zoomed in.
const ZOOM: f32 = 1.5;

const TIMEOUT: Duration = Duration::from_secs(120);
/// Most checks pass on their own by now. After this the window shows so you can click.
const SHOW_AFTER: Duration = Duration::from_secs(12);
/// Quick checks pass before this, so the pill only shows for slower ones.
const PILL_AFTER: Duration = Duration::from_secs(2);

/// A check closes itself when passed, a sign-in waits for you to close it.
enum Mode {
    Check(oneshot::Sender<Result<bool, String>>),
    SignIn(oneshot::Sender<()>),
    /// An extension's own view, borrowed while it wants a tap.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    Extension,
}

type SignInSnapshot = (String, Arc<Mutex<Vec<wry::cookie::Cookie<'static>>>>, Arc<Mutex<Vec<String>>>);

pub struct Check {
    // Dropped before the view, so it can put the view back first.
    #[cfg(not(target_os = "linux"))]
    crop: Option<crate::webviews::native::Crop>,
    webview: Rc<wry::WebView>,
    extension: bool,
    sign_in: bool,
    incognito: bool,
    muted: bool,
    url: String,
    load_error: Option<String>,
    title: &'static str,
    shown: bool,
    waiting: bool,
    site: String,
    started: std::time::Instant,
    last_theme_bg: std::cell::Cell<u32>,
    root: WeakEntity<crate::Root>,
    store: Entity<Store>,
    /// Set when the user closes the panel's own window.
    #[cfg(target_os = "linux")]
    closed: Arc<std::sync::atomic::AtomicBool>,
    /// The checkbox as last drawn. Its web view stays offscreen.
    #[cfg(target_os = "linux")]
    picture: Option<Arc<gpui::RenderImage>>,
    /// The checkbox to crop to, once the page has one.
    widget: Option<[f32; 4]>,
    /// Ticked, so it hides while the page finishes.
    solved: bool,
    /// Suppressed while App Lock is active so native child HWNDs never paint above the lock screen.
    locked_hidden: bool,
    /// Bottom offset coordinated by `Root::bottom_overlay_layout` so `check-pill` never collides.
    banner_bottom: std::cell::Cell<Option<f32>>,
    /// Shared final-snapshot slot for `SignIn` so closing between ticks keeps latest cookies.
    sign_in_snapshot: Option<SignInSnapshot>,
    /// Keeps per-host / single-slot UI locks alive until the panel finishes closing.
    _locks: Vec<async_lock::MutexGuardArc<()>>,
    _sub: Subscription,
}

impl Drop for Check {
    fn drop(&mut self) {
        if !self.incognito
            && let Some((ref target_url, ref last_arc, ref visited_arc)) = self.sign_in_snapshot
        {
            let visited = visited_arc.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let snap = collect_scoped_cookies(&self.webview, target_url, &visited);
            if !snap.is_empty() {
                *last_arc.lock().unwrap_or_else(|e| e.into_inner()) = snap;
            }
        }
        crate::webviews::native::clear_isolated_world(&self.webview);
        // Tear down non-extension pages immediately so embedded iframes (like YouTube) stop and free memory.
        if !self.extension {
            crate::webviews::native::stop(&self.webview);
            #[cfg(not(target_os = "linux"))]
            let _ = self.webview.load_url("about:blank");
        }
        #[cfg(target_os = "linux")]
        if !self.extension {
            crate::webviews::native::close(&self.webview);
        }
        // Destroying a view that has the keyboard leaves macOS delivering each unused key up to three times
        #[cfg(not(target_os = "linux"))]
        let _ = self.webview.focus_parent();
        // A borrowed view goes back the way it came.
        if self.extension {
            let _ = self.webview.zoom(1.);
        }
    }
}

pub fn live_webview(cx: &App) -> Option<Rc<wry::WebView>> {
    let main = main_window(cx)?;
    main.read_with(cx, |root, cx| root.check.as_ref().map(|c| c.read(cx).webview.clone())).ok().flatten()
}

pub fn browser_user_agent(_extension_agent: String) -> String {
    if cfg!(target_os = "macos") {
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.2 Safari/605.1.15".into()
    } else {
        String::new()
    }
}

fn main_window(cx: &App) -> Option<WindowHandle<crate::Root>> {
    cx.windows().into_iter().find_map(|w| w.downcast::<crate::Root>())
}

/// Resolves `Ok(true)` once the clearance cookie reaches the host, or `Err(reason)` if unavailable/cancelled/timed out.
pub fn solve(cx: &mut App, host: Arc<Host>, url: String, user_agent: String) -> oneshot::Receiver<Result<bool, String>> {
    let (tx, rx) = oneshot::channel();
    cx.spawn(async move |cx| {
        let ui_guard = CHECK_UI_LOCK.lock_arc().await;
        let create_guard = crate::webviews::create_lock().lock_arc().await;
        cx.update(|cx| open(cx, host, url, user_agent, "Verify to continue", Mode::Check(tx), vec![ui_guard]));
        drop(create_guard);
    })
    .detach();
    rx
}

/// Opens the site to sign in under the same per-host & UI locks as `solve()`. Resolves once closed and cookies are flushed.
pub fn browse(cx: &mut App, source: &crate::Source) -> oneshot::Receiver<()> {
    let (tx, rx) = oneshot::channel();
    let (host, url) = (source.host.clone(), source.base_url.clone());
    let hlock = host_lock(&host_key_from_url(&url));
    cx.spawn(async move |cx| {
        let host_guard = hlock.lock_arc().await;
        let ui_guard = CHECK_UI_LOCK.lock_arc().await;
        let create_guard = crate::webviews::create_lock().lock_arc().await;
        cx.update(|cx| {
            open(
                cx,
                host,
                url,
                browser_user_agent(String::new()),
                "Sign in, then close this",
                Mode::SignIn(tx),
                vec![host_guard, ui_guard],
            );
        });
        drop(create_guard);
    })
    .detach();
    rx
}

fn open(
    cx: &mut App,
    host: Arc<Host>,
    url: String,
    user_agent: String,
    title: &'static str,
    mode: Mode,
    locks: Vec<async_lock::MutexGuardArc<()>>,
) {
    let Some(main) = main_window(cx) else {
        tracing::warn!(target: "challenge", "main window unavailable for verification");
        match mode {
            Mode::Check(tx) => {
                let _ = tx.send(Err("Main window is not available for verification.".into()));
            }
            Mode::SignIn(_done) => {
                // Drop `done` without sending so callers (`browse.rs`/`manga.rs`) don't reload after open failure.
            }
            Mode::Extension => {}
        }
        return;
    };
    let _ = main.update(cx, |root, window, cx| {
        if !matches!(mode, Mode::Extension) && !crate::webviews::is_allowed_webview_url(&url) {
            tracing::warn!(target: "challenge", "blocked disallowed url scheme for verification");
            match mode {
                Mode::Check(tx) => {
                    let _ = tx.send(Err("Only HTTP and HTTPS site URLs can be opened.".into()));
                }
                Mode::SignIn(_done) => {
                    root.show_toast("Couldn't open site: only HTTP/HTTPS links are allowed.".into(), true, cx);
                }
                Mode::Extension => {}
            }
            return;
        }
        let incognito = root.store.read(cx).prefs().incognito;
        if incognito && matches!(mode, Mode::Check(_)) {
            if let Mode::Check(tx) = mode {
                let _ = tx.send(Err("Verification cookies aren't saved in Incognito mode. Turn off Incognito to verify this site.".into()));
            }
            return;
        }
        let init_bounds = if root.locked {
            bounds(-10000., 0., 1., 1.)
        } else {
            rect(crate::titlebar::viewport(window))
        };
        let built = crate::webviews::with_context(|context| {
            let mut builder = crate::webviews::harden_builder(crate::webviews::builder(context))
                .with_incognito(incognito)
                .with_url(&url)
                .with_bounds(init_bounds);
            if !user_agent.is_empty() {
                builder = builder.with_user_agent(&user_agent);
            }
            // Linux can't embed WebKitGTK in gpui's window, so the panel's view lives in its own window.
            #[cfg(target_os = "linux")]
            let built = crate::webviews::native::build(builder, 600., 724.);
            #[cfg(not(target_os = "linux"))]
            let built = builder.build_as_child(window);
            built
        });
        let webview = match built {
            Ok(wv) => wv,
            Err(e) => {
                tracing::warn!(target: "challenge", "system webview unavailable: {e}");
                match mode {
                    Mode::Check(tx) => {
                        let _ = tx.send(Err(format!("System WebView is unavailable: {e}")));
                    }
                    Mode::SignIn(_done) => {
                        root.show_toast(format!("Couldn't open sign-in window: {e}"), true, cx);
                    }
                    Mode::Extension => {}
                }
                return;
            }
        };
        let root_weak = cx.weak_entity();
        let store = root.store.clone();
        let err_slot: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let err_cb = err_slot.clone();
        crate::webviews::native::attach_error_handlers(&webview, move |msg, _fatal| {
            *err_cb.lock().unwrap_or_else(|e| e.into_inner()) = Some(msg);
        });
        let check = cx.new(|cx| Check::new(Rc::new(webview), host, url, user_agent, title, mode, incognito, err_slot, root_weak, store, locks, window, cx));
        if root.locked {
            check.update(cx, |c, _| c.set_locked_hidden(true));
        }
        if let Some((_, ec, _)) = root.ext_check.as_ref() {
            ec.update(cx, |c, _| c.set_locked_hidden(true));
        }
        root.check_sub = Some(cx.observe(&check, |_, _, cx| cx.notify()));
        root.check = Some(check);
        cx.notify();
    });
}

/// Shows the extension view that wants a tap, or takes it down.
#[cfg(not(target_os = "linux"))]
pub fn sync_extension(cx: &mut App, shown: Option<(i64, Rc<wry::WebView>, Arc<Host>, bool)>) {
    let Some(main) = main_window(cx) else { return };
    let _ = main.update(cx, |root, window, cx| {
        if root.ext_check.as_ref().map(|c| c.0) == shown.as_ref().map(|s| s.0) {
            return;
        }
        let suppress = root.locked || root.check.is_some();
        root.ext_check = shown.map(|(id, webview, host, incog)| {
            let (root_weak, store) = (cx.weak_entity(), root.store.clone());
            let err_slot = Arc::new(Mutex::new(None));
            let check = cx.new(|cx| Check::new(webview, host, String::new(), String::new(), "Verify to continue", Mode::Extension, incog, err_slot, root_weak, store, Vec::new(), window, cx));
            if suppress {
                check.update(cx, |c, _| c.set_locked_hidden(true));
            }
            let sub = cx.observe(&check, |_, _, cx| cx.notify());
            (id, check, sub)
        });
        cx.notify();
    });
}

impl Check {
    pub fn is_open(&self) -> bool {
        self.shown && !self.solved
    }

    #[allow(clippy::too_many_arguments)]
    fn new(
        webview: Rc<wry::WebView>,
        host: Arc<Host>,
        url: String,
        user_agent: String,
        title: &'static str,
        mode: Mode,
        incognito: bool,
        err_slot: Arc<Mutex<Option<String>>>,
        root: WeakEntity<crate::Root>,
        store: Entity<Store>,
        locks: Vec<async_lock::MutexGuardArc<()>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Kept drawn off to the side so the page runs at full speed (explicitly muted even for borrowed Extension views).
        crate::webviews::native::keep_running_hidden(&webview);
        crate::webviews::native::set_muted(&webview, true);
        #[cfg(not(target_os = "linux"))]
        let crop = crate::webviews::native::Crop::new(&webview, window);
        let sign_in = matches!(mode, Mode::SignIn(_));
        let extension = matches!(mode, Mode::Extension);
        #[cfg(target_os = "linux")]
        let can_crop = true;
        #[cfg(not(target_os = "linux"))]
        let can_crop = crop.is_some();
        if !sign_in && can_crop {
            let _ = webview.zoom(ZOOM.into());
        }
        let site = host_key_from_url(&url);
        let close_root = root.clone();
        #[cfg(target_os = "linux")]
        let closed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        #[cfg(target_os = "linux")]
        let watch_closed = closed.clone();

        let visited_shared = Arc::new(Mutex::new(vec![url.clone()]));
        let last_shared = Arc::new(Mutex::new(Vec::<wry::cookie::Cookie<'static>>::new()));
        let sign_in_snapshot = (sign_in && !incognito).then(|| (url.clone(), last_shared.clone(), visited_shared.clone()));
        let check_url = url.clone();

        // An extension watches its own page, so there are no cookies to wait for.
        let visited_task = visited_shared.clone();
        let last_task = last_shared.clone();
        let cookies = cx.spawn_in(window, async move |this, cx| {
            if extension {
                return;
            }
            let (mut tx, signed_in) = match mode {
                Mode::Check(tx) => (Some(tx), None),
                Mode::SignIn(done) => (None, Some(done)),
                Mode::Extension => (None, None),
            };
            // Record pre-existing cf_clearance values for the target site only (shared cookie store holds all sites).
            let target_base = url_scheme_and_host(&url).map(|(_, h)| registrable_domain(&h)).unwrap_or_default();
            let mut stale: Option<Vec<String>> = None;
            let mut deleted_stale = false;
            let mut challenge_ticks = 0u32;
            let started = std::time::Instant::now();
            // Single in-flight page-state eval prevents out-of-order races and unbounded pending queues.
            let state_code = Arc::new(std::sync::atomic::AtomicU8::new(0)); // 0=none, 1=loading, 2=passed, 3=challenge
            let state_in_flight = Arc::new(AtomicBool::new(false));
            let agent = Arc::new(Mutex::new(user_agent.clone()));
            let mut clear_ticks = 0;
            let mut shown = sign_in;
            let mut sign_in_tick = 0u32;
            if sign_in {
                let _ = this.update(cx, |this: &mut Check, cx| {
                    this.shown = true;
                    cx.notify();
                });
            }
            let finish = |cx: &mut gpui::AsyncWindowContext| {
                let _ = close_root.update(cx, |r: &mut crate::Root, cx| {
                    r.check = None;
                    cx.notify();
                });
            };
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                #[cfg(target_os = "linux")]
                if watch_closed.load(Ordering::Relaxed) {
                    finish(cx);
                    if sign_in {
                        break;
                    }
                    if let Some(tx) = tx.take() {
                        let _ = tx.send(Err("Verification was canceled".into()));
                    }
                    return;
                }
                if !sign_in && !shown && started.elapsed() > PILL_AFTER {
                    let _ = this.update(cx, |this: &mut Check, cx| {
                        this.waiting = true;
                        cx.notify();
                    });
                }
                if !shown && started.elapsed() > SHOW_AFTER {
                    shown = true;
                    let _ = this.update(cx, |this: &mut Check, cx| {
                        this.shown = true;
                        cx.notify();
                    });
                }
                // Give up eventually, or every queued page waits behind it.
                if !sign_in && started.elapsed() > TIMEOUT {
                    finish(cx);
                    if let Some(tx) = tx.take() {
                        let _ = tx.send(Err("Verification timed out".into()));
                    }
                    return;
                }
                if let Some(err) = err_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    let _ = this.update(cx, |this: &mut Check, cx| {
                        this.load_error = Some(err);
                        if !this.solved {
                            this.shown = true;
                        }
                        cx.notify();
                    });
                }
                // Clone the Rc out of Check so cookies_for_url runs without holding a GPUI Entity borrow.
                let Ok((wv_rc, current_url)) = this.update(cx, |this: &mut Check, _| {
                    (this.webview.clone(), this.webview.url().ok())
                }) else {
                    break;
                };
                if let Some(cur) = current_url
                    && crate::webviews::url_has_http_scheme(&cur)
                {
                    let mut v = visited_task.lock().unwrap_or_else(|e| e.into_inner());
                    if !v.iter().any(|u| u == &cur) && v.len() < 16 {
                        v.push(cur);
                    }
                }
                let visited_urls = visited_task.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if sign_in {
                    if !incognito {
                        sign_in_tick = sign_in_tick.wrapping_add(1);
                        if sign_in_tick == 1 || sign_in_tick.is_multiple_of(3) {
                            let snap = collect_scoped_cookies(&wv_rc, &url, &visited_urls);
                            *last_task.lock().unwrap_or_else(|e| e.into_inner()) = snap;
                        }
                        if agent.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
                            let agent_cb = agent.clone();
                            crate::webviews::read_page(&wv_rc, "navigator.userAgent", move |r| {
                                if let Ok(ua) = serde_json::from_str::<String>(&r)
                                    && !ua.is_empty()
                                {
                                    *agent_cb.lock().unwrap_or_else(|e| e.into_inner()) = ua;
                                }
                            });
                        }
                    }
                    continue;
                }
                let all_cookies = collect_scoped_cookies(&wv_rc, &url, &[]);
                let url_cookies = all_cookies
                    .iter()
                    .filter(|c| {
                        c.name() == "cf_clearance"
                            && c.domain()
                                .map(|d| registrable_domain(d) == target_base)
                                .unwrap_or(false)
                    })
                    .map(|c| c.value().to_string())
                    .collect::<Vec<_>>();
                let stale_list = stale.get_or_insert_with(|| url_cookies.clone());
                match state_code.swap(0, Ordering::Relaxed) {
                    2 => {
                        clear_ticks += 1;
                        challenge_ticks = 0;
                    }
                    3 => {
                        clear_ticks = 0;
                        challenge_ticks += 1;
                    }
                    1 => {
                        clear_ticks = 0;
                    }
                    _ => {}
                }
                // Only clear this site's stale cf_clearance if an actual challenge page stays stuck for 4+ seconds.
                if !deleted_stale && challenge_ticks >= 4 && !url_cookies.is_empty() && url_cookies.iter().all(|v| stale_list.contains(v)) {
                    deleted_stale = true;
                    for c in all_cookies.iter().filter(|c| {
                        c.name() == "cf_clearance"
                            && c.domain()
                                .map(|d| registrable_domain(d) == target_base)
                                .unwrap_or(false)
                    }) {
                        let _ = wv_rc.delete_cookie(c);
                    }
                    let _ = wv_rc.load_url(&url);
                    continue;
                }
                let needs_agent = agent.lock().unwrap_or_else(|e| e.into_inner()).is_empty();
                if let Some(a) = needs_agent.then(|| agent.clone()) {
                    crate::webviews::read_page(&wv_rc, "navigator.userAgent", move |r| {
                        if let Ok(ua) = serde_json::from_str::<String>(&r)
                            && !ua.is_empty()
                        {
                            *a.lock().unwrap_or_else(|e| e.into_inner()) = ua;
                        }
                    });
                }
                if !state_in_flight.swap(true, Ordering::AcqRel) {
                    let st = state_code.clone();
                    let fl = state_in_flight.clone();
                    crate::webviews::read_page(&wv_rc, PAGE_STATE_JS, move |r| {
                        let code = match r.trim().trim_matches('"') {
                            "passed" => 2,
                            "challenge" => 3,
                            _ => 1,
                        };
                        st.store(code, Ordering::Relaxed);
                        fl.store(false, Ordering::Release);
                    });
                }
                if !url_cookies.iter().any(|v| !stale_list.contains(v)) && clear_ticks < 2 {
                    continue;
                }
                let passed_agent = agent.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if passed_agent.is_empty() {
                    continue;
                }
                // Automated challenges only export cookies for the target site itself (no ad/tracker redirects).
                let groups = filter_site_cookies(&all_cookies, &url, &[]);
                let mut ok = true;
                for (cookie_url, header_values) in groups {
                    if host.set_cookies(&cookie_url, header_values).await.is_err() {
                        ok = false;
                    }
                }
                if ok {
                    ok = host.call("setUserAgent", serde_json::json!({ "url": url, "userAgent": passed_agent })).await.is_ok();
                }
                finish(cx);
                if let Some(tx) = tx.take() {
                    let _ = tx.send(Ok(ok));
                }
                return;
            }
            if let Some(tx) = tx.take() {
                let _ = tx.send(Err("Verification was canceled".into()));
            }
            // Closing the panel ends a sign-in, so hand over its final snapshot (never in Incognito).
            if !incognito {
                let final_cookies = last_task.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let final_visited = visited_task.lock().unwrap_or_else(|e| e.into_inner()).clone();
                for (cookie_url, header_values) in filter_site_cookies(&final_cookies, &url, &final_visited) {
                    let _ = host.set_cookies(&cookie_url, header_values).await;
                }
                let signed_in_agent = agent.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if !signed_in_agent.is_empty() {
                    let _ = host.call("setUserAgent", serde_json::json!({ "url": url, "userAgent": signed_in_agent })).await;
                }
            }
            if let Some(done) = signed_in {
                let _ = done.send(());
            }
        });
        cookies.detach();

        if !sign_in {
            Self::watch_widget(window, cx);
            #[cfg(target_os = "linux")]
            Self::draw_widget(crate::webviews::native::watch_drawing(&webview), window, cx);
        }

        let sub = cx.observe(&store, |_, _, cx| cx.notify());
        Check {
            webview,
            extension,
            sign_in,
            incognito,
            muted: true,
            url: check_url,
            load_error: None,
            title,
            shown: sign_in,
            waiting: false,
            site,
            started: std::time::Instant::now(),
            last_theme_bg: std::cell::Cell::new(crate::theme::bg()),
            root,
            store,
            #[cfg(target_os = "linux")]
            closed,
            #[cfg(not(target_os = "linux"))]
            crop,
            #[cfg(target_os = "linux")]
            picture: None,
            widget: None,
            solved: false,
            locked_hidden: false,
            banner_bottom: std::cell::Cell::new(None),
            sign_in_snapshot,
            _locks: locks,
            _sub: sub,
        }
    }

    /// Copies the checkbox into the app's window whenever it changes.
    #[cfg(target_os = "linux")]
    fn draw_widget(drawn: Rc<std::cell::Cell<bool>>, window: &mut Window, cx: &mut Context<Self>) {
        cx.on_release(|this, cx| crate::drop_images(cx, None, this.picture.take().into_iter().collect())).detach();
        cx.spawn_in(window, async move |this, cx| {
            let mut last = None;
            loop {
                cx.background_executor().timer(Duration::from_millis(33)).await;
                let open = this.update_in(cx, |this: &mut Check, window, cx| {
                    let Some(widget) = this.widget.filter(|_| this.shown && !this.solved) else { return };
                    if !drawn.replace(false) && last == Some(widget) {
                        return;
                    }
                    // None while the page has its own window.
                    let Some(picture) = crate::webviews::native::picture(&this.webview, widget) else {
                        drawn.set(true);
                        return;
                    };
                    last = Some(widget);
                    let old = this.picture.replace(picture);
                    crate::drop_images(cx, Some(window), old.into_iter().collect());
                    cx.notify();
                });
                if open.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// The checkbox's picture, which passes the mouse on to the page.
    #[cfg(target_os = "linux")]
    fn drawn_widget(&self, at: (f32, f32), origin: (f32, f32), [ax, ay, aw, ah]: [f32; 4], cx: &mut Context<Self>) -> impl IntoElement {
        let send = move |this: &Self, action: i64, p: gpui::Point<Pixels>| {
            let (x, y) = (f32::from(p.x) - at.0 + ax, f32::from(p.y) - at.1 + ay);
            crate::webviews::native::touch(&this.webview, action, x.into(), y.into());
        };
        div()
            .id("check-widget")
            .occlude()
            .absolute()
            .left(px(at.0 - origin.0))
            .top(px(at.1 - origin.1))
            .w(px(aw))
            .h(px(ah))
            .cursor_pointer()
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                send(this, 0, e.position);
            }))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(move |this, e: &gpui::MouseUpEvent, _, _| send(this, 1, e.position)))
            .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(move |this, e: &gpui::MouseUpEvent, _, _| send(this, 1, e.position)))
            .on_mouse_move(cx.listener(move |this, e: &gpui::MouseMoveEvent, _, _| send(this, if e.dragging() { 2 } else { 3 }, e.position)))
            .children(self.picture.clone().map(|p| gpui::img(p).size_full()))
    }

    fn watch_widget(window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let answer = Arc::new(Mutex::new(None::<Option<Vec<f32>>>));
            let in_flight = Arc::new(AtomicBool::new(false));
            let started = std::time::Instant::now();
            loop {
                cx.background_executor().timer(Duration::from_millis(250)).await;
                let open = this.update(cx, |this: &mut Check, cx| {
                    if let Some(found) = answer.lock().unwrap_or_else(|e| e.into_inner()).take() {
                        this.found(found, cx);
                    }
                    // Stop polling once the challenge widget is solved.
                    if this.solved {
                        return false;
                    }
                    // Waits a moment for the checkbox before falling back to the whole page.
                    if this.extension && !this.shown && (this.widget.is_some() || started.elapsed() > Duration::from_secs(2)) {
                        this.shown = true;
                        cx.notify();
                    }
                    if !in_flight.swap(true, Ordering::AcqRel) {
                        let answer = answer.clone();
                        let flag = in_flight.clone();
                        crate::webviews::read_page(&this.webview, WIDGET_JS, move |r| {
                            *answer.lock().unwrap_or_else(|e| e.into_inner()) = Some(serde_json::from_str(&r).ok().flatten());
                            flag.store(false, Ordering::Release);
                        });
                    }
                    true
                });
                if !matches!(open, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn found(&mut self, found: Option<Vec<f32>>, cx: &mut Context<Self>) {
        // The page answers in its own pixels, before the zoom.
        let widget = found.as_deref().and_then(|f| <[f32; 4]>::try_from(f).ok()).map(|r| r.map(|v| v * ZOOM));
        // It drops out of the page while Cloudflare verifies, so the crop stays where it was.
        let widget = widget.or(self.widget);
        // No widget at all means the page is reloading, so a solved one stays solved.
        let solved = found.map_or(self.solved, |f| f.is_empty());
        if (widget, solved) == (self.widget, self.solved) {
            return;
        }
        #[cfg(not(target_os = "linux"))]
        if solved && !self.solved
            && let Some(crop) = &self.crop
        {
            crop.give_keys_back();
        }
        (self.widget, self.solved) = (widget, solved);
        cx.notify();
    }

    /// The checkbox to show on its own, if cropping works here.
    fn cropped(&self) -> Option<[f32; 4]> {
        #[cfg(not(target_os = "linux"))]
        self.crop.as_ref()?;
        self.widget
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        #[cfg(not(target_os = "linux"))]
        if self.extension {
            cx.defer(crate::webviews::cancel_shown);
            return;
        }
        let _ = self.root.update(cx, |r, cx| {
            r.check = None;
            cx.notify();
        });
    }

    pub(crate) fn set_banner_bottom(&self, bottom_px: f32) {
        self.banner_bottom.set(Some(bottom_px));
    }

    pub(crate) fn pill_visible(&self) -> bool {
        (!self.shown || self.solved) && self.waiting && !self.solved
    }

    pub(crate) fn set_locked_hidden(&mut self, hidden: bool) {
        if self.locked_hidden == hidden {
            return;
        }
        self.locked_hidden = hidden;
        if hidden {
            #[cfg(target_os = "linux")]
            crate::webviews::native::hide_window(&self.webview);
            #[cfg(not(target_os = "linux"))]
            if let Some(crop) = &self.crop {
                crop.set_visible(false);
            } else {
                let _ = self.webview.set_bounds(bounds(-10000., 0., 1., 1.));
            }
        } else if self.shown && !self.solved {
            #[cfg(not(target_os = "linux"))]
            if let Some(crop) = &self.crop {
                crop.set_visible(true);
            }
        }
    }

    /// Shows `frame` of the window, with the page's top left `offset` points above and left of it.
    fn place(&self, frame: [f32; 4], offset: (f32, f32), page: (f32, f32)) {
        let [x, y, w, h] = frame;
        #[cfg(not(target_os = "linux"))]
        if let Some(crop) = &self.crop {
            crop.place(&self.webview, frame, offset, page);
            return;
        }
        let _ = (w, h, offset);
        let _ = self.webview.set_bounds(bounds(x, y, page.0, page.1));
    }
}

/// The panel's rectangle, centred.
fn panel(viewport: Size<Pixels>) -> (f32, f32, f32, f32) {
    let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
    let w = f32::from(u(600.)).min(vw - f32::from(u(48.)));
    let h = f32::from(u(780.)).min(vh - f32::from(u(48.)));
    ((vw - w) / 2., (vh - h) / 2., w, h)
}

fn display_domain(url: &str, fallback_site: &str) -> (String, bool) {
    let trimmed = url.trim();
    if let Some((scheme, host)) = url_scheme_and_host(trimmed) {
        let is_https = scheme.eq_ignore_ascii_case("https");
        let label = if host.is_empty() { fallback_site.to_string() } else { host };
        return (label, is_https);
    }
    (fallback_site.to_string(), false)
}

fn format_elapsed(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

impl Render for Check {
    #[allow(refining_impl_trait)]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let cur_bg = crate::theme::bg();
        if self.last_theme_bg.get() != cur_bg {
            self.last_theme_bg.set(cur_bg);
            let _ = self.webview.set_background_color(crate::webviews::theme_bg_rgba());
        }
        let (x, y, w, h) = panel(crate::titlebar::viewport(window));
        let (left, top) = crate::titlebar::origin(window);
        let (domain_label, is_https) = display_domain(&self.url, &self.site);
        let show_domain_bar = !domain_label.is_empty();
        let head = f32::from(u(if show_domain_bar { 94. } else { 56. }));
        let err_msg = self.load_error.clone();
        let err_h = if err_msg.is_some() { f32::from(u(40.)) } else { 0. };
        let page = (w, (h - head - err_h).max(1.));
        let app_suppressed = self
            .root
            .read_with(cx, |r, _| r.locked || (self.extension && r.check.is_some()))
            .unwrap_or(false);
        if app_suppressed {
            self.set_locked_hidden(true);
            self.place([-10000., 0., w, (h - head - err_h).max(1.)], (0., 0.), page);
            return div().into_any_element();
        }
        if self.locked_hidden {
            self.set_locked_hidden(false);
        }
        // Without a checkbox it still needs a window.
        #[cfg(target_os = "linux")]
        if !self.shown || self.solved || self.widget.is_some() {
            crate::webviews::native::hide_window(&self.webview);
        } else {
            let closed = self.closed.clone();
            crate::webviews::native::present(&self.webview, self.title, move || closed.store(true, Ordering::Relaxed));
        }
        let cropped = self.cropped();
        if self.shown && !self.solved {
            match cropped {
                Some([ax, ay, aw, ah]) => {
                    let view = crate::titlebar::viewport(window);
                    let bar_h = f32::from(u(92.));
                    let bar_gap = f32::from(u(10.));
                    let min_top = f32::from(u(16.));
                    let box_x = left + (f32::from(view.width) - aw) / 2.;
                    let centered_y = top + (f32::from(view.height) - ah) / 2.;
                    let max_y = (top + f32::from(view.height) - ah - f32::from(u(8.))).max(top + min_top + bar_h + bar_gap);
                    let box_y = centered_y.max(top + min_top + bar_h + bar_gap).min(max_y);
                    self.place([box_x.round(), box_y.round(), aw, ah], (ax, ay), page);
                    let tip_top = (box_y - top - bar_h - bar_gap).max(min_top);
                    let card_w = aw.max(f32::from(u(420.))).min((f32::from(view.width) - f32::from(u(32.))).max(f32::from(u(240.))));
                    let tip_left = ((f32::from(view.width) - card_w) / 2.).max(min_top);
                    let host_display = if domain_label.is_empty() { self.site.clone() } else { domain_label.clone() };
                    // Dim behind the cropped widget with compact 2-row guidance so title, domain & buttons never overlap.
                    let outside = div()
                        .id("check-outside")
                        .occlude()
                        .absolute()
                        .inset_0()
                        .bg(theme::scrim(0xCC))
                        .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
                        .child(
                            crate::ui::apply_overlay_rim_stateful(
                                div()
                                    .id("check-crop-bar")
                                    .absolute()
                                    .left(px(tip_left))
                                    .top(px(tip_top))
                                    .w(px(card_w))
                                    .px(u(12.))
                                    .py(u(8.))
                                    .rounded(u(crate::design::resolved().radii.card))
                                    .bg(rgb(theme::surface()))
                                    .flex()
                                    .flex_col()
                                    .gap(u(4.))
                                    .on_click(|_, _, cx| cx.stop_propagation()),
                                &crate::design::resolved(),
                            )
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(u(8.))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .items_center()
                                                .gap(u(6.))
                                                .child({
                                                    let t_tip: gpui::SharedString = self.title.into();
                                                    div()
                                                        .id("check-crop-title")
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(u(12.5))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(rgb(theme::text()))
                                                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(t_tip.clone())).into())
                                                        .child(self.title)
                                                })
                                                .when(!host_display.is_empty(), |d| {
                                                    let h_tip: gpui::SharedString = host_display.clone().into();
                                                    d.child(
                                                        div()
                                                            .id("check-crop-host")
                                                            .flex_none()
                                                            .flex()
                                                            .items_center()
                                                            .gap(u(3.))
                                                            .px(u(6.))
                                                            .py(u(2.))
                                                            .rounded(u(crate::design::resolved().radii.badge))
                                                            .bg(rgb(theme::bg()))
                                                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(h_tip.clone())).into())
                                                            .child(
                                                                gpui::svg()
                                                                    .path(if is_https { "icons/lock.svg" } else { "icons/globe.svg" })
                                                                    .size(u(10.))
                                                                    .text_color(rgb(if is_https { theme::success() } else { theme::warning() })),
                                                            )
                                                            .child(
                                                                div()
                                                                    .max_w(u(140.))
                                                                    .truncate()
                                                                    .font_family(crate::fonts::mono())
                                                                    .text_size(u(10.5))
                                                                    .text_color(rgb(theme::muted()))
                                                                    .child(host_display),
                                                            ),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .flex_none()
                                                .flex()
                                                .items_center()
                                                .gap(u(6.))
                                                .when(err_msg.is_some() && !self.url.is_empty(), |bar| {
                                                    bar.child(
                                                        ui::action_button_compact("check-crop-retry", "Retry", ui::ButtonTone::Secondary)
                                                            .tooltip(|_, cx| cx.new(|_| crate::Tip("Reload verification page".into())).into())
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                if crate::webviews::is_allowed_webview_url(&this.url) {
                                                                    this.load_error = None;
                                                                    let _ = this.webview.load_url(&this.url);
                                                                    cx.notify();
                                                                }
                                                            })),
                                                    )
                                                })
                                                .child(if ui::modal_uses_esc_cap(&crate::design::resolved()) {
                                                    div()
                                                        .id("check-crop-close")
                                                        .flex_none()
                                                        .cursor_pointer()
                                                        .tooltip(|_, cx| cx.new(|_| crate::Tip("Close (Esc)".into())).into())
                                                        .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
                                                        .child(ui::kbd("Esc"))
                                                        .into_any_element()
                                                } else {
                                                    ui::icon_button_compact("check-crop-close", "icons/close.svg", ui::ButtonTone::Ghost, ui::ControlState::Normal)
                                                        .tooltip(|_, cx| cx.new(|_| crate::Tip("Close (Esc)".into())).into())
                                                        .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
                                                        .into_any_element()
                                                }),
                                        ),
                                )
                                .child({
                                    let hint_txt: gpui::SharedString = err_msg.clone().unwrap_or_else(|| {
                                        "Complete the verification above · Esc or click outside to close".into()
                                    }).into();
                                    let err_tip = err_msg.clone().map(gpui::SharedString::from);
                                    div()
                                        .id("check-crop-msg")
                                        .w_full()
                                        .text_size(u(11.))
                                        .text_color(rgb(if err_msg.is_some() { theme::danger_text() } else { theme::muted() }))
                                        .line_clamp(2)
                                        .text_ellipsis()
                                        .when_some(err_tip, |d, t| d.tooltip(move |_, cx| cx.new(|_| crate::Tip(t.clone())).into()))
                                        .child(hint_txt)
                                }),
                        );
                    #[cfg(target_os = "linux")]
                    let outside = outside.child(self.drawn_widget((box_x.round(), box_y.round()), (left, top), [ax, ay, aw, ah], cx));
                    return outside.into_any_element();
                }
                None => self.place([left + x, top + y + head + err_h, w, (h - head - err_h).max(1.)], (0., 0.), page),
            }
        } else {
            // Off to the side at full size so the page lays out normally.
            self.place([-10000., 0., w, (h - head - err_h).max(1.)], (0., 0.), page);
            if !self.waiting || self.solved {
                return div().into_any_element();
            }
            let r_ck = crate::design::resolved();
            let bottom_px = self.banner_bottom.get().unwrap_or(if crate::update::pending(self.store.read(cx)).is_some() { 20. + 52. } else { 20. });
            let elapsed_lbl = format_elapsed(self.started.elapsed().as_secs());
            let vp_w = f32::from(crate::titlebar::viewport(window).width);
            let pill_max_w = (vp_w - f32::from(u(40.))).max(0.).min(f32::from(u(460.)));
            let site_tip: gpui::SharedString = format!("Checking {}…", self.site).into();
            return crate::ui::apply_overlay_rim_stateful(
                div()
                    .id("check-pill")
                    .occlude()
                    .absolute()
                    .bottom(u(bottom_px))
                    .right(u(20.))
                    .max_w(px(pill_max_w))
                    .h(u(40.))
                    .pl(u(10.))
                    .pr(u(8.))
                    .gap(u(6.))
                    .flex()
                    .items_center()
                    .rounded(u(r_ck.radii.ctrl))
                    .bg(rgb(theme::surface()))
                    .shadow_lg(),
                &r_ck,
            )
                .text_size(u(13.))
                .text_color(rgb(theme::muted()))
                .child(
                    div()
                        .id("check-pill-site")
                        .min_w_0()
                        .truncate()
                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(site_tip.clone())).into())
                        .child(format!("Checking {}…", self.site)),
                )
                .child(
                    div()
                        .flex_none()
                        .font_family(crate::fonts::mono())
                        .text_size(u(11.5))
                        .text_color(rgb(theme::faint()))
                        .child(elapsed_lbl),
                )
                .child(
                    ui::action_button_compact("check-show", "Show now", ui::ButtonTone::Secondary)
                        .flex_none()
                        .tooltip(|_, cx| cx.new(|_| crate::Tip("Open verification window".into())).into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.shown = true;
                            cx.notify();
                        })),
                )
                .child(
                    ui::action_button_compact("check-pill-cancel", "Cancel", ui::ButtonTone::Ghost)
                        .flex_none()
                        .tooltip(|_, cx| cx.new(|_| crate::Tip("Cancel verification".into())).into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close(cx);
                        })),
                )
                .into_any_element();
        }
        let muted_now = self.muted;
        let show_mute = self.sign_in;
        let show_incog = self.incognito;
        let r_card = crate::design::resolved();
        let scrim_alpha = if r_card.families.modals == crate::design::Variant::B { 0x40 } else { 0x8C };
        div()
            .id("check-scrim")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme::scrim(scrim_alpha))
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
            .child(
                crate::ui::apply_overlay_rim_stateful(
                    div()
                        .id("check-card")
                        .w(px(w))
                        .h(px(h))
                        .flex()
                        .flex_col()
                        .bg(rgb(theme::surface()))
                        .rounded(u(r_card.radii.card))
                        .shadow_lg()
                        .overflow_hidden()
                        .on_click(|_, _, cx| cx.stop_propagation()),
                    &r_card,
                )
                    .when(r_card.edge_style == crate::design::EdgeStyle::TopSpecular, |d| {
                        d.relative().child(ui::top_specular_bar_inset(&r_card, theme::is_light(), r_card.radii.card))
                    })
                    .child(
                        div()
                            .h(px(head))
                            .flex_none()
                            .px(u(20.))
                            .flex()
                            .flex_col()
                            .justify_center()
                            .gap(u(8.))
                            .border_b_1()
                            .border_color(rgb(theme::rule()))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap(u(8.))
                                    .child({
                                        let card_title_tip: gpui::SharedString = self.title.into();
                                        div()
                                            .id("check-card-title")
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(u(16.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme::text()))
                                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(card_title_tip.clone())).into())
                                            .child(self.title)
                                    })
                                    .when(show_incog, |d| d.child(ui::status_pill("Incognito · session only", ui::StatusTone::Neutral)))
                                    .when(show_mute, |d| {
                                        d.child(
                                            ui::action_button_compact(
                                                "check-mute",
                                                if muted_now { "Unmute" } else { "Mute" },
                                                ui::ButtonTone::Secondary,
                                            )
                                            .tooltip(move |_, cx| cx.new(|_| crate::Tip(if muted_now { "Unmute browser audio" } else { "Mute browser audio" }.into())).into())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.muted = !this.muted;
                                                crate::webviews::native::set_muted(&this.webview, this.muted);
                                                cx.notify();
                                            })),
                                        )
                                    })
                                    .child(if ui::modal_uses_esc_cap(&r_card) {
                                        div()
                                            .id("check-close")
                                            .flex_none()
                                            .cursor_pointer()
                                            .tooltip(|_, cx| cx.new(|_| crate::Tip("Close (Esc)".into())).into())
                                            .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
                                            .child(ui::kbd("Esc"))
                                            .into_any_element()
                                    } else {
                                        ui::icon_button_compact("check-close", "icons/close.svg", ui::ButtonTone::Ghost, ui::ControlState::Normal)
                                            .tooltip(|_, cx| cx.new(|_| crate::Tip("Close (Esc)".into())).into())
                                            .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
                                            .into_any_element()
                                    }),
                            )
                            .when(show_domain_bar, |d| {
                                let full_url: gpui::SharedString = if self.url.is_empty() { domain_label.clone() } else { self.url.clone() }.into();
                                let tls_tip: gpui::SharedString = if is_https {
                                    "HTTPS — encrypted connection"
                                } else {
                                    "HTTP — unencrypted connection"
                                }
                                .into();
                                d.child(
                                    div()
                                        .id("check-domain-bar")
                                        .w_full()
                                        .h(u(28.))
                                        .px(u(10.))
                                        .rounded(u(crate::design::resolved().radii.btn))
                                        .bg(rgb(theme::bg()))
                                        .when(r_card.edge_style != crate::design::EdgeStyle::SolidFill, |d| {
                                            d.border_1().border_color(ui::control_border_color(&r_card))
                                        })
                                        .flex()
                                        .items_center()
                                        .gap(u(7.))
                                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(full_url.clone())).into())
                                        .child(
                                            div()
                                                .id("check-tls-lock")
                                                .flex_none()
                                                .flex()
                                                .items_center()
                                                .tooltip(move |_, cx| cx.new(|_| crate::Tip(tls_tip.clone())).into())
                                                .child(
                                                    gpui::svg()
                                                        .path(if is_https { "icons/lock.svg" } else { "icons/globe.svg" })
                                                        .size(u(12.))
                                                        .text_color(rgb(if is_https { theme::success() } else { theme::warning() })),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .font_family(crate::fonts::mono())
                                                .text_size(u(11.5))
                                                .text_color(rgb(theme::muted()))
                                                .child(domain_label.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex_none()
                                                .font_family(crate::fonts::mono())
                                                .text_size(u(10.5))
                                                .text_color(rgb(if is_https { theme::success() } else { theme::warning() }))
                                                .child(if is_https { "HTTPS" } else { "HTTP" }),
                                        ),
                                )
                            }),
                    )
                    .when_some(err_msg, |d, msg| {
                        let msg_tip: gpui::SharedString = msg.clone().into();
                        d.child(
                            div()
                                .h(px(err_h))
                                .flex_none()
                                .px(u(20.))
                                .bg(rgb(theme::danger_wash()))
                                .when(
                                    r_card.edge_style != crate::design::EdgeStyle::SolidFill
                                        && r_card.allows_colored_outer_ring,
                                    |d| d.border_b_1().border_color(theme::with_alpha(theme::danger(), 0x55)),
                                )
                                .flex()
                                .items_center()
                                .gap(u(10.))
                                .child(
                                    div()
                                        .id("check-card-err")
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(u(12.5))
                                        .text_color(rgb(theme::danger_text()))
                                        .tooltip(move |_, cx| cx.new(|_| crate::Tip(msg_tip.clone())).into())
                                        .child(msg),
                                )
                                .when(!self.url.is_empty(), |r| {
                                    r.child(
                                        ui::action_button_compact("check-retry", "Retry", ui::ButtonTone::Secondary)
                                            .tooltip(|_, cx| cx.new(|_| crate::Tip("Reload verification page".into())).into())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if crate::webviews::is_allowed_webview_url(&this.url) {
                                                    this.load_error = None;
                                                    let _ = this.webview.load_url(&this.url);
                                                    cx.notify();
                                                }
                                            })),
                                    )
                                }),
                        )
                    }),
            )
            .into_any_element()
    }
}

fn bounds(x: f32, y: f32, w: f32, h: f32) -> wry::Rect {
    wry::Rect {
        position: wry::dpi::LogicalPosition::new(f64::from(x), f64::from(y)).into(),
        size: wry::dpi::LogicalSize::new(f64::from(w), f64::from(h)).into(),
    }
}

fn collect_scoped_cookies(wv: &wry::WebView, target_url: &str, visited_urls: &[String]) -> Vec<wry::cookie::Cookie<'static>> {
    let target_base = url_scheme_and_host(target_url).map(|(_, h)| registrable_domain(&h)).unwrap_or_default();
    let mut query_urls: Vec<(String, String)> = Vec::new();
    let mut seen_urls: HashSet<String> = HashSet::new();
    let mut add_url_and_base = |u: &str, is_target: bool| {
        if let Some((scheme, host)) = url_scheme_and_host(u) {
            let base = registrable_domain(&host);
            if is_tracker_or_ad_base(&base) {
                return;
            }
            if !is_target && base != target_base && !is_sso_redirect_url(u, &host) {
                return;
            }
            let h_fmt = if host.contains(':') && !host.starts_with('[') { format!("[{host}]") } else { host.clone() };
            let exact = u.to_string();
            if seen_urls.insert(exact.clone()) {
                query_urls.push((exact, host.clone()));
            }
            let origin = format!("{scheme}://{h_fmt}/");
            if seen_urls.insert(origin.clone()) {
                query_urls.push((origin, host.clone()));
            }
            if !base.is_empty() && base != h_fmt {
                let base_url = format!("{scheme}://{base}/");
                if seen_urls.insert(base_url.clone()) {
                    query_urls.push((base_url, base));
                }
            }
        }
    };
    add_url_and_base(target_url, true);
    for u in visited_urls {
        add_url_and_base(u, false);
    }
    let mut seen: HashSet<(String, String, String)> = HashSet::new();
    let mut out = Vec::new();
    for (u, fallback_host) in query_urls {
        if let Ok(list) = wv.cookies_for_url(&u) {
            for c in list {
                let dom = c
                    .domain()
                    .filter(|d| !d.trim().is_empty())
                    .unwrap_or(&fallback_host)
                    .trim()
                    .trim_start_matches('.')
                    .to_ascii_lowercase();
                let key = (c.name().to_string(), dom, c.path().unwrap_or("/").to_string());
                if seen.insert(key) {
                    out.push(c);
                }
            }
        }
    }
    out
}

fn rect(s: Size<Pixels>) -> wry::Rect {
    bounds(0., 0., f32::from(s.width), f32::from(s.height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_key_handles_ipv6_userinfo_and_case() {
        assert_eq!(host_key_from_url("https://User:Pw@Example.COM:443/manga"), "example.com");
        assert_eq!(host_key_from_url("http://[::1]:8080/test"), "[::1]");
        assert_eq!(host_key_from_url("https://site.org./"), "site.org");
    }

    #[test]
    fn per_host_locks_are_distinct_per_host_and_shared_for_same_host() {
        let a1 = host_lock("a.test");
        let a2 = host_lock("a.test");
        let b = host_lock("b.test");
        assert!(Arc::ptr_eq(&a1, &a2));
        assert!(!Arc::ptr_eq(&a1, &b));
    }

    #[test]
    fn site_cookie_filter_includes_sso_subdomains_and_groups_by_origin() {
        let c_main = wry::cookie::Cookie::build(("cf_clearance", "ok")).domain(".example.co.uk").path("/").secure(true).build();
        let c_sso = wry::cookie::Cookie::build(("session", "s1")).domain("auth.example.co.uk").path("/").secure(true).build();
        let c_other_uk = wry::cookie::Cookie::build(("track", "no")).domain("evil.co.uk").path("/").secure(true).build();
        let c_redir = wry::cookie::Cookie::build(("sso", "r1")).domain("login.partner.org").path("/").secure(true).build();
        let c_cf = wry::cookie::Cookie::build(("__cf_bm", "skip")).domain(".cloudflare.com").path("/").secure(true).build();
        let visited = vec!["https://www.example.co.uk/".into(), "https://login.partner.org/auth".into(), "https://challenges.cloudflare.com/".into()];
        let groups = filter_site_cookies(&[c_main, c_sso, c_other_uk, c_redir, c_cf], "https://www.example.co.uk/manga", &visited);
        let urls: Vec<&str> = groups.iter().map(|(u, _)| u.as_str()).collect();
        assert!(urls.contains(&"https://example.co.uk/"));
        assert!(urls.contains(&"https://auth.example.co.uk/"));
        assert!(urls.contains(&"https://login.partner.org/"));
        assert!(!urls.contains(&"https://evil.co.uk/"));
        assert!(!urls.contains(&"https://cloudflare.com/"));
    }

    #[test]
    fn registrable_domain_covers_extended_multi_tlds_and_s3() {
        assert_eq!(registrable_domain("sub.example.com.ua"), "example.com.ua");
        assert_eq!(registrable_domain("cdn.site.com.pl"), "site.com.pl");
        assert_eq!(registrable_domain("lib.u-tokyo.ac.jp"), "u-tokyo.ac.jp");
        assert_eq!(registrable_domain("portal.example.gov.au"), "example.gov.au");
        assert_eq!(registrable_domain("reader.demo.eu.org"), "demo.eu.org");
        assert_eq!(registrable_domain("bucket.s3.amazonaws.com"), "bucket.s3.amazonaws.com");
    }

    #[test]
    fn site_cookie_filter_blocks_non_sso_and_tracker_redirects() {
        let c_ad = wry::cookie::Cookie::build(("uid", "1")).domain("doubleclick.net").path("/").secure(true).build();
        let c_random = wry::cookie::Cookie::build(("ad", "2")).domain("tracker.randomads.xyz").path("/").secure(true).build();
        let c_id = wry::cookie::Cookie::build(("loc", "3")).domain("id.randomads.org").path("/").secure(true).build();
        let c_cb = wry::cookie::Cookie::build(("px", "4")).domain("pixel.randomads.org").path("/").secure(true).build();
        let c_sso = wry::cookie::Cookie::build(("sid", "5")).domain("accounts.example-auth.org").path("/").secure(true).build();
        let c_target = wry::cookie::Cookie::build(("cf_clearance", "ok")).domain("example.com").path("/").secure(true).build();
        let visited = vec![
            "https://ads.doubleclick.net/pixel".into(),
            "https://tracker.randomads.xyz/redir".into(),
            "https://id.randomads.org/manga".into(),
            "https://pixel.randomads.org/callback".into(),
            "https://accounts.example-auth.org/signin".into(),
        ];
        let groups = filter_site_cookies(
            &[c_ad, c_random, c_id, c_cb, c_sso, c_target],
            "https://example.com/ch1",
            &visited,
        );
        let urls: Vec<&str> = groups.iter().map(|(u, _)| u.as_str()).collect();
        assert!(urls.contains(&"https://example.com/"));
        assert!(urls.contains(&"https://accounts.example-auth.org/"));
        assert!(!urls.contains(&"https://doubleclick.net/"));
        assert!(!urls.contains(&"https://randomads.xyz/"));
        assert!(!urls.contains(&"https://randomads.org/"));
    }

    #[test]
    fn display_domain_and_elapsed_format_cleanly() {
        assert_eq!(display_domain("https://asuracomic.net/series/123", "fallback"), ("asuracomic.net".into(), true));
        assert_eq!(display_domain("http://127.0.0.1:8080/login", "fallback"), ("127.0.0.1".into(), false));
        assert_eq!(display_domain("", "mangadex.org"), ("mangadex.org".into(), false));
        assert_eq!(format_elapsed(4), "4s");
        assert_eq!(format_elapsed(65), "1:05");
        assert_eq!(format_elapsed(120), "2:00");
    }
}
