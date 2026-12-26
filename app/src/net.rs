//! Centralized HTTP client (`crate::net`): pooled `ureq` profiles, unified User-Agent,
//! capped body reading, 429/5xx exponential backoff with `Retry-After`, RFC 8484 DoH resolver,
//! HTTP/SOCKS proxy support, optional OS root certs (`rustls-native-certs`), unified log redaction,
//! and remote HTTPS enforcement.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ureq::config::IpFamily;
use ureq::http::Uri;
use ureq::tls::{Certificate, RootCerts, TlsConfig};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::{Agent, Body, Proxy, ProxyProtocol};

pub const DEFAULT_BODY_LIMIT: u64 = 16 * 1024 * 1024;
pub const MAX_RETRY_WAIT: Duration = Duration::from_secs(30);
const RETRY_BASE_MS: u64 = 400;
const DNS_CACHE_MAX: usize = 256;
const DNS_TTL_MIN_SECS: u32 = 30;
const DNS_TTL_MAX_SECS: u32 = 3600;

/// Built-in HTTP client timeout/policy profiles sharing the active TLS, DoH, and proxy config.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// General calls (30s global, 15s connect, HTTP allowed when explicitly validated by caller).
    Default,
    /// HTTPS-only calls (30s global, 15s connect) for trackers, Drive, AniList, fonts.
    HttpsStrict,
    /// SyncYomi calls (45s global, 15s connect).
    Sync,
    /// FlareSolverr / Byparr (120s global, `http_status_as_error = false`).
    Solver,
    /// Extension index & `.jar` fetches (60s global, 15s connect, HTTPS-only).
    Extension,
    /// Extension HTTP icons (20s global, 10s connect, HTTP allowed).
    IconHttp,
    /// Self-updater downloads & release checks (120s global, 15s connect, HTTPS-only).
    Update,
    /// Localhost companion checks such as AnkiConnect (800ms global, bypasses DoH & proxy).
    LocalFast,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetConfig {
    pub doh_url: String,
    pub proxy_url: String,
    pub use_native_certs: bool,
    pub allow_insecure_http: bool,
    pub custom_user_agent: String,
}

struct AgentSet {
    default: OnceLock<Agent>,
    https_strict: OnceLock<Agent>,
    sync: OnceLock<Agent>,
    solver: OnceLock<Agent>,
    extension: OnceLock<Agent>,
    icon_http: OnceLock<Agent>,
    update: OnceLock<Agent>,
    local_fast: OnceLock<Agent>,
}

impl AgentSet {
    fn new() -> Self {
        Self {
            default: OnceLock::new(),
            https_strict: OnceLock::new(),
            sync: OnceLock::new(),
            solver: OnceLock::new(),
            extension: OnceLock::new(),
            icon_http: OnceLock::new(),
            update: OnceLock::new(),
            local_fast: OnceLock::new(),
        }
    }
}

struct NetState {
    cfg: NetConfig,
    proxy: Option<Proxy>,
    proxy_err: Option<String>,
    agents: Arc<AgentSet>,
}

static STATE: OnceLock<RwLock<NetState>> = OnceLock::new();
static REDACT_LOGS: AtomicBool = AtomicBool::new(true);
static NATIVE_ROOTS: OnceLock<Option<Arc<Vec<Certificate<'static>>>>> = OnceLock::new();
static DNS_CACHE: OnceLock<Mutex<HashMap<String, DnsCacheEntry>>> = OnceLock::new();
static DOH_BOOTSTRAP: OnceLock<RwLock<(String, Option<Proxy>, Agent)>> = OnceLock::new();

#[derive(Clone)]
struct DnsCacheEntry {
    addrs: Vec<IpAddr>,
    expires_at: Instant,
}

fn state() -> &'static RwLock<NetState> {
    STATE.get_or_init(|| {
        RwLock::new(NetState {
            cfg: NetConfig::default(),
            proxy: None,
            proxy_err: None,
            agents: Arc::new(AgentSet::new()),
        })
    })
}

/// Maps a DoH provider key (`cloudflare`, `google`, `quad9`, `adguard`, `custom`) to its RFC 8484 URL.
pub fn doh_url_for_provider(provider: &str, custom: &str) -> String {
    match provider {
        "cloudflare" => "https://cloudflare-dns.com/dns-query".into(),
        "google" => "https://dns.google/dns-query".into(),
        "quad9" => "https://dns.quad9.net/dns-query".into(),
        "adguard" => "https://dns.adguard-dns.com/dns-query".into(),
        "custom" => {
            let trimmed = custom.trim();
            if trimmed.eq_ignore_ascii_case("https://dns.google/resolve") {
                "https://dns.google/dns-query".into()
            } else {
                trimmed.to_string()
            }
        }
        _ => String::new(),
    }
}

/// Maps a DoH provider key to the JSON-capable endpoint expected by the JVM extension host.
pub fn doh_url_for_host(provider: &str, custom: &str) -> String {
    match provider {
        "cloudflare" => "https://cloudflare-dns.com/dns-query".into(),
        "google" => "https://dns.google/resolve".into(),
        "quad9" => "https://dns.quad9.net:5053/dns-query".into(),
        "adguard" => "https://dns.adguard-dns.com/dns-query".into(),
        "custom" => custom.trim().to_string(),
        _ => String::new(),
    }
}

/// Updates the shared Rust HTTP configuration; rebuilds pooled agents only when settings change.
pub fn configure(
    doh_provider: &str,
    doh_custom_url: &str,
    proxy_url: &str,
    use_native_certs: bool,
    allow_insecure_http: bool,
    custom_user_agent: &str,
) {
    let doh_url = doh_url_for_provider(doh_provider, doh_custom_url);
    let next = NetConfig {
        doh_url: doh_url.trim().to_string(),
        proxy_url: proxy_url.trim().to_string(),
        use_native_certs,
        allow_insecure_http,
        custom_user_agent: custom_user_agent.trim().to_string(),
    };
    let mut guard = state().write().unwrap_or_else(|e| e.into_inner());
    if guard.cfg == next {
        return;
    }
    let (proxy, proxy_err) = match parse_proxy(&next.proxy_url, next.allow_insecure_http) {
        Ok(p) => (p, None),
        Err(e) => {
            tracing::warn!(target: "net", "Ignoring invalid proxy URL: {}", redact_log(&e));
            (None, Some(e))
        }
    };
    if guard.cfg.doh_url != next.doh_url
        && let Some(cache) = DNS_CACHE.get()
    {
        cache.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
    guard.cfg = next;
    guard.proxy = proxy;
    guard.proxy_err = proxy_err;
    guard.agents = Arc::new(AgentSet::new());
}

pub fn set_custom_user_agent(ua: &str) {
    let trimmed = ua.trim().to_owned();
    let mut guard = state().write().unwrap_or_else(|e| e.into_inner());
    if guard.cfg.custom_user_agent == trimmed {
        return;
    }
    guard.cfg.custom_user_agent = trimmed;
    guard.agents = Arc::new(AgentSet::new());
}

pub fn custom_user_agent() -> Option<String> {
    let guard = state().read().unwrap_or_else(|e| e.into_inner());
    (!guard.cfg.custom_user_agent.is_empty()).then(|| guard.cfg.custom_user_agent.clone())
}

pub fn user_agent(default: &str) -> String {
    custom_user_agent().unwrap_or_else(|| default.to_owned())
}

pub fn allow_insecure_http() -> bool {
    state().read().unwrap_or_else(|e| e.into_inner()).cfg.allow_insecure_http
}

pub fn proxy_error() -> Option<String> {
    state().read().unwrap_or_else(|e| e.into_inner()).proxy_err.clone()
}

pub fn set_redact_logs(redact: bool) {
    REDACT_LOGS.store(redact, Ordering::Relaxed);
}

pub fn redact_enabled() -> bool {
    REDACT_LOGS.load(Ordering::Relaxed)
}

pub fn redact_log(input: &str) -> String {
    if redact_enabled() {
        redact_sensitive(input)
    } else {
        input.to_owned()
    }
}

/// Returns a pooled `ureq::Agent` for the requested profile.
pub fn agent(profile: Profile) -> Agent {
    let (cfg, proxy, agents) = {
        let g = state().read().unwrap_or_else(|e| e.into_inner());
        (g.cfg.clone(), g.proxy.clone(), g.agents.clone())
    };
    let slot = match profile {
        Profile::Default => &agents.default,
        Profile::HttpsStrict => &agents.https_strict,
        Profile::Sync => &agents.sync,
        Profile::Solver => &agents.solver,
        Profile::Extension => &agents.extension,
        Profile::IconHttp => &agents.icon_http,
        Profile::Update => &agents.update,
        Profile::LocalFast => &agents.local_fast,
    };
    slot.get_or_init(|| build_agent(profile, &cfg, proxy)).clone()
}

fn load_native_roots() -> Option<Arc<Vec<Certificate<'static>>>> {
    NATIVE_ROOTS
        .get_or_init(|| {
            let mut certs = Vec::new();
            let native = rustls_native_certs::load_native_certs();
            if !native.errors.is_empty() {
                for err in &native.errors {
                    tracing::warn!(target: "net", "OS root cert load error: {err}");
                }
            }
            for c in native.certs {
                certs.push(Certificate::from_der(c.as_ref()).to_owned());
            }
            if certs.is_empty() {
                tracing::warn!(target: "net", "OS root store returned 0 certificates; falling back to bundled WebPki roots");
                return None;
            }
            tracing::info!(target: "net", "Loaded {} OS root certificates", certs.len());
            Some(Arc::new(certs))
        })
        .clone()
}

fn tls_config(use_native_certs: bool) -> TlsConfig {
    let mut b = TlsConfig::builder();
    if use_native_certs && let Some(roots) = load_native_roots() {
        b = b.root_certs(RootCerts::Specific(roots));
    } else {
        b = b.root_certs(RootCerts::WebPki);
    }
    b.build()
}

fn build_agent(profile: Profile, cfg: &NetConfig, proxy: Option<Proxy>) -> Agent {
    let (connect_timeout, global_timeout, https_only, status_as_error, max_redirects, use_net_extras) =
        match profile {
            Profile::Default => (Duration::from_secs(15), Duration::from_secs(30), false, true, 10, true),
            Profile::HttpsStrict => (Duration::from_secs(15), Duration::from_secs(30), true, true, 10, true),
            Profile::Sync => (Duration::from_secs(15), Duration::from_secs(45), false, true, 10, true),
            Profile::Solver => (Duration::from_secs(15), Duration::from_secs(120), false, false, 10, true),
            Profile::Extension => (Duration::from_secs(15), Duration::from_secs(60), true, true, 10, true),
            Profile::IconHttp => (Duration::from_secs(10), Duration::from_secs(20), false, true, 5, true),
            Profile::Update => (Duration::from_secs(15), Duration::from_secs(120), true, true, 10, true),
            Profile::LocalFast => (Duration::from_millis(400), Duration::from_millis(800), false, true, 2, false),
        };
    let mut b = Agent::config_builder()
        .https_only(https_only)
        .http_status_as_error(status_as_error)
        .max_redirects(max_redirects)
        .timeout_connect(Some(connect_timeout))
        .timeout_global(Some(global_timeout))
        .tls_config(tls_config(cfg.use_native_certs));
    if !cfg.custom_user_agent.is_empty() {
        b = b.user_agent(cfg.custom_user_agent.clone());
    } else {
        b = b.user_agent("KuroYomi");
    }
    if use_net_extras {
        if let Some(p) = proxy.clone() {
            b = b.proxy(Some(p));
        } else if let Some(env_p) = Proxy::try_from_env() {
            b = b.proxy(Some(env_p));
        }
        if !cfg.doh_url.is_empty() && cfg.doh_url.len() >= 8 && cfg.doh_url[..8].eq_ignore_ascii_case("https://") {
            let resolver = DohResolver {
                endpoint: cfg.doh_url.clone(),
                use_native_certs: cfg.use_native_certs,
                proxy,
            };
            return Agent::with_parts(b.build(), DefaultConnector::default(), resolver);
        }
    } else {
        b = b.proxy(None);
    }
    Agent::new_with_config(b.build())
}

// ============================================================================
// URL, HTTPS opt-in & proxy validation (L1.2.2 / L1.2.3)
// ============================================================================

/// Returns the lowercased authority host of an `http://` or `https://` URL (brackets stripped for IPv6).
fn extract_url_host(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let rest = if trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case("https://") {
        &trimmed[8..]
    } else if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("http://") {
        &trimmed[7..]
    } else {
        return None;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
    let host = if let Some(after) = host_port.strip_prefix('[') {
        after.split(']').next()?
    } else {
        host_port.split(':').next()?
    };
    if host.is_empty() {
        return None;
    }
    Some(host.to_ascii_lowercase())
}

pub fn url_has_userinfo(raw: &str) -> bool {
    let trimmed = raw.trim();
    let Some((_, rest)) = trimmed.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    authority.contains('@')
}

pub fn is_loopback_host(host: &str) -> bool {
    let h = host.trim().trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
    if h == "localhost" || h.ends_with(".localhost") || h == "::1" {
        return true;
    }
    if let Ok(ip) = h.parse::<IpAddr>() {
        return ip.is_loopback();
    }
    false
}

/// True when `raw` uses plain `http://` targeting a non-loopback host.
pub fn is_insecure_remote_http(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.len() < 7 || !trimmed[..7].eq_ignore_ascii_case("http://") {
        return false;
    }
    let Some(host) = extract_url_host(trimmed) else {
        return false;
    };
    !is_loopback_host(&host)
}

/// Enforces HTTPS for remote credentialed requests unless the user explicitly opts in.
pub fn check_remote_https(
    label: &str,
    raw_url: &str,
    has_credentials: bool,
    allow_insecure_http: bool,
) -> Result<(), String> {
    if has_credentials && is_insecure_remote_http(raw_url) && !allow_insecure_http {
        return Err(format!(
            "{label}: refusing to send credentials over plain http:// outside localhost. Use https:// or enable 'Allow plain http:// for remote servers' in Settings → Advanced → Network."
        ));
    }
    Ok(())
}

fn check_proxy_err_for(proxy_err: Option<&str>, target_url: &str) -> Result<(), String> {
    if extract_url_host(target_url).is_some_and(|h| is_loopback_host(&h)) {
        return Ok(());
    }
    if let Some(err) = proxy_err {
        return Err(err.to_owned());
    }
    Ok(())
}

/// Returns an error when the user configured a proxy URL that failed validation and `target_url`
/// is not loopback (so traffic is never silently leaked directly around a rejected/malformed proxy).
pub fn ensure_proxy_valid_for(target_url: &str) -> Result<(), String> {
    let err = proxy_error();
    check_proxy_err_for(err.as_deref(), target_url)
}

/// Returns `Err(ureq::Error::InvalidProxyUrl)` when the user configured a proxy URL that failed validation
/// (so traffic is never silently leaked directly around a rejected/malformed proxy).
pub fn ensure_proxy_valid_remote() -> Result<(), String> {
    if let Some(err) = proxy_error() {
        return Err(err);
    }
    Ok(())
}

fn check_active_proxy(target_url: Option<&str>) -> Result<(), ureq::Error> {
    let err = state().read().unwrap_or_else(|e| e.into_inner()).proxy_err.clone();
    if let Some(url) = target_url {
        check_proxy_err_for(err.as_deref(), url).map_err(|_| ureq::Error::InvalidProxyUrl)
    } else if err.is_some() {
        Err(ureq::Error::InvalidProxyUrl)
    } else {
        Ok(())
    }
}

/// Validates and parses an HTTP/HTTPS/SOCKS4/SOCKS4a/SOCKS5/SOCKS5h proxy URL with loopback bypass.
pub fn parse_proxy(raw: &str, allow_insecure_http: bool) -> Result<Option<Proxy>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let uri: Uri = with_scheme
        .parse()
        .map_err(|e| format!("Invalid proxy URL: {e}"))?;
    let scheme = uri.scheme_str().unwrap_or("http").to_ascii_lowercase();
    let proto = match scheme.as_str() {
        "http" => ProxyProtocol::Http,
        "https" => ProxyProtocol::Https,
        "socks4" => ProxyProtocol::Socks4,
        "socks4a" => ProxyProtocol::Socks4A,
        "socks5" | "socks" => ProxyProtocol::Socks5,
        "socks5h" => ProxyProtocol::Socks5h,
        other => return Err(format!("Unsupported proxy protocol: {other}")),
    };
    let authority = uri.authority().ok_or("Proxy URL is missing a host")?;
    let host_bare = authority.host().trim_matches(|c| c == '[' || c == ']');
    if host_bare.is_empty() {
        return Err("Proxy URL is missing a host".into());
    }
    let mut user: Option<String> = None;
    let mut pass: Option<String> = None;
    if let Some((userinfo, _)) = authority.as_str().rsplit_once('@') {
        if proto == ProxyProtocol::Http && !is_loopback_host(host_bare) && !allow_insecure_http {
            return Err(
                "Proxy: refusing to send proxy credentials over plain http:// outside localhost. Use https://, socks5h://, or enable 'Allow plain http:// for remote servers'."
                    .into(),
            );
        }
        let (u, p) = match userinfo.split_once(':') {
            Some((u, p)) => (u, Some(p)),
            None => (userinfo, None),
        };
        if !u.is_empty() {
            user = Some(percent_decode(u));
        }
        if let Some(p) = p {
            pass = Some(percent_decode(p));
        }
    }
    let host_for_builder = if host_bare.contains(':') {
        format!("[{host_bare}]")
    } else {
        host_bare.to_string()
    };
    let mut b = Proxy::builder(proto)
        .host(&host_for_builder)
        .no_proxy("localhost")
        .no_proxy(".localhost")
        .no_proxy("127.0.0.1")
        .no_proxy("::1");
    if let Some(port) = authority.port_u16() {
        b = b.port(port);
    }
    if let Some(u) = user.as_deref() {
        b = b.username(u);
    }
    if let Some(p) = pass.as_deref() {
        b = b.password(p);
    }
    b.build().map(Some).map_err(|e| format!("Invalid proxy URL: {e}"))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((h << 4) | l);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

// ============================================================================
// Capped body reading & 429/5xx retry with Retry-After (L1.2.1)
// ============================================================================

pub fn read_bytes_capped(res: ureq::http::Response<Body>, limit: u64) -> Result<Vec<u8>, String> {
    res.into_body()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(|e| redact_log(&e.to_string()))
}

pub fn read_string_capped(res: ureq::http::Response<Body>, limit: u64) -> Result<String, String> {
    res.into_body()
        .with_config()
        .limit(limit)
        .read_to_string()
        .map_err(|e| redact_log(&e.to_string()))
}

/// Parses an HTTP `Retry-After` header value (delta seconds or IMF-fixdate HTTP date), clamped to `MAX_RETRY_WAIT`.
pub fn parse_retry_after(raw: &str, now_epoch_secs: u64) -> Option<Duration> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(secs) = s.parse::<u64>() {
        return Some(Duration::from_secs(secs).min(MAX_RETRY_WAIT));
    }
    // IMF-fixdate: "Wed, 21 Oct 2015 07:28:00 GMT"
    let date_part = s.split_once(',').map_or(s, |(_, rest)| rest.trim());
    let mut parts = date_part.split_whitespace();
    let day: u64 = parts.next()?.parse().ok()?;
    let mon = match parts.next()? {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let year: i64 = parts.next()?.parse().ok()?;
    let time = parts.next()?;
    let mut hms = time.split(':');
    let hour: u64 = hms.next()?.parse().ok()?;
    let min: u64 = hms.next()?.parse().ok()?;
    let sec: u64 = hms.next()?.parse().ok()?;
    let tz = parts.next()?;
    if !tz.eq_ignore_ascii_case("GMT") || hour >= 24 || min >= 60 || sec >= 60 || !(1..=31).contains(&day) {
        return None;
    }
    let days = days_from_civil(year, mon, day as u32);
    if days < 0 {
        return None;
    }
    let target = (days as u64)
        .checked_mul(86_400)?
        .checked_add(hour * 3600 + min * 60 + sec)?;
    Some(Duration::from_secs(target.saturating_sub(now_epoch_secs)).min(MAX_RETRY_WAIT))
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(m);
    let d = i64::from(d);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn backoff_delay(attempt: usize, retry_after: Option<Duration>) -> Duration {
    if let Some(d) = retry_after {
        return d.min(MAX_RETRY_WAIT);
    }
    let shift = attempt.min(6) as u32;
    Duration::from_millis(RETRY_BASE_MS.saturating_mul(1u64 << shift)).min(MAX_RETRY_WAIT)
}

fn is_retryable_status(code: u16, retry_500: bool) -> bool {
    matches!(code, 429 | 502 | 503 | 504) || (retry_500 && code == 500)
}

/// Runs a request closure configured with `http_status_as_error(false)`, retrying 429/5xx responses
/// with exponential backoff and honoring `Retry-After`.
pub fn execute_with_retry<F>(
    max_retries: usize,
    retry_500: bool,
    status_as_error: bool,
    make_call: F,
) -> Result<ureq::http::Response<Body>, ureq::Error>
where
    F: FnMut() -> Result<ureq::http::Response<Body>, ureq::Error>,
{
    execute_with_retry_inner(None, max_retries, retry_500, status_as_error, make_call)
}

/// Same as `execute_with_retry`, but allows loopback targets even when a remote proxy URL failed validation.
pub fn execute_with_retry_for<F>(
    target_url: &str,
    max_retries: usize,
    retry_500: bool,
    status_as_error: bool,
    make_call: F,
) -> Result<ureq::http::Response<Body>, ureq::Error>
where
    F: FnMut() -> Result<ureq::http::Response<Body>, ureq::Error>,
{
    execute_with_retry_inner(Some(target_url), max_retries, retry_500, status_as_error, make_call)
}

fn execute_with_retry_inner<F>(
    target_url: Option<&str>,
    max_retries: usize,
    retry_500: bool,
    status_as_error: bool,
    mut make_call: F,
) -> Result<ureq::http::Response<Body>, ureq::Error>
where
    F: FnMut() -> Result<ureq::http::Response<Body>, ureq::Error>,
{
    check_active_proxy(target_url)?;
    let mut attempt = 0usize;
    loop {
        let res = make_call()?;
        let code = res.status().as_u16();
        if attempt < max_retries && is_retryable_status(code, retry_500) {
            let now_secs = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let retry_after = res
                .headers()
                .get("Retry-After")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| parse_retry_after(s, now_secs));
            let wait = backoff_delay(attempt, retry_after);
            tracing::debug!(target: "net", "HTTP {code}, retrying in {}ms (attempt {}/{})", wait.as_millis(), attempt + 1, max_retries);
            drop(res);
            std::thread::sleep(wait);
            attempt += 1;
            continue;
        }
        if status_as_error && !(200..400).contains(&code) {
            return Err(ureq::Error::StatusCode(code));
        }
        return Ok(res);
    }
}

// ============================================================================
// RFC 8484 DNS-over-HTTPS resolver (L1.2.2)
// ============================================================================

#[derive(Debug)]
struct DohResolver {
    endpoint: String,
    use_native_certs: bool,
    proxy: Option<Proxy>,
}

fn bootstrap_agent(use_native_certs: bool, proxy: &Option<Proxy>) -> Agent {
    let key = if use_native_certs { "native" } else { "webpki" }.to_string();
    let lock = DOH_BOOTSTRAP.get_or_init(|| {
        let ag = build_doh_bootstrap(use_native_certs, proxy);
        RwLock::new((key.clone(), proxy.clone(), ag))
    });
    {
        let r = lock.read().unwrap_or_else(|e| e.into_inner());
        if r.0 == key && r.1 == *proxy {
            return r.2.clone();
        }
    }
    let ag = build_doh_bootstrap(use_native_certs, proxy);
    let mut w = lock.write().unwrap_or_else(|e| e.into_inner());
    *w = (key, proxy.clone(), ag.clone());
    ag
}

fn build_doh_bootstrap(use_native_certs: bool, proxy: &Option<Proxy>) -> Agent {
    let mut b = Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(4)))
        .timeout_global(Some(Duration::from_secs(5)))
        .max_redirects(3)
        .tls_config(tls_config(use_native_certs));
    if let Some(p) = proxy.clone() {
        b = b.proxy(Some(p));
    } else if let Some(env_p) = Proxy::try_from_env() {
        b = b.proxy(Some(env_p));
    }
    Agent::with_parts(b.build(), DefaultConnector::default(), DefaultResolver::default())
}

/// Encodes an RFC 1035 DNS query wire message for `qtype` (1 = A, 28 = AAAA).
pub fn encode_dns_query(host: &str, qtype: u16) -> Option<Vec<u8>> {
    let trimmed = host.trim().trim_end_matches('.');
    if trimmed.is_empty() || trimmed.len() > 253 {
        return None;
    }
    let mut buf = Vec::with_capacity(12 + trimmed.len() + 6);
    // Header: ID=0 (RFC 8484 recommendation), RD=1, QDCOUNT=1.
    buf.extend_from_slice(&[0x00, 0x00, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    for label in trimmed.split('.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        buf.push(label.len() as u8);
        buf.extend_from_slice(label.as_bytes());
    }
    buf.push(0x00);
    buf.extend_from_slice(&qtype.to_be_bytes());
    buf.extend_from_slice(&1u16.to_be_bytes()); // IN
    Some(buf)
}

fn skip_dns_name(msg: &[u8], mut offset: usize) -> Option<usize> {
    let mut steps = 0usize;
    while offset < msg.len() && steps < 128 {
        let len = msg[offset];
        if len == 0 {
            return Some(offset + 1);
        }
        if (len & 0xC0) == 0xC0 {
            if offset + 1 >= msg.len() {
                return None;
            }
            return Some(offset + 2);
        }
        if (len & 0xC0) != 0 {
            return None;
        }
        offset = offset.checked_add(1 + len as usize)?;
        steps += 1;
    }
    None
}

/// Parses A / AAAA records and minimum TTL from an RFC 1035 DNS wire response.
pub fn parse_dns_response(msg: &[u8]) -> Option<(Vec<IpAddr>, u32)> {
    if msg.len() < 12 {
        return None;
    }
    let flags = u16::from_be_bytes([msg[2], msg[3]]);
    let rcode = flags & 0x000F;
    if rcode != 0 {
        return None;
    }
    let qdcount = u16::from_be_bytes([msg[4], msg[5]]) as usize;
    let ancount = u16::from_be_bytes([msg[6], msg[7]]) as usize;
    let mut offset = 12usize;
    for _ in 0..qdcount {
        offset = skip_dns_name(msg, offset)?;
        offset = offset.checked_add(4)?;
        if offset > msg.len() {
            return None;
        }
    }
    let mut addrs = Vec::new();
    let mut min_ttl = DNS_TTL_MAX_SECS;
    for _ in 0..ancount {
        offset = skip_dns_name(msg, offset)?;
        if offset + 10 > msg.len() {
            return None;
        }
        let rtype = u16::from_be_bytes([msg[offset], msg[offset + 1]]);
        let rclass = u16::from_be_bytes([msg[offset + 2], msg[offset + 3]]);
        let ttl = u32::from_be_bytes([msg[offset + 4], msg[offset + 5], msg[offset + 6], msg[offset + 7]]);
        let rdlen = u16::from_be_bytes([msg[offset + 8], msg[offset + 9]]) as usize;
        offset += 10;
        if offset + rdlen > msg.len() {
            return None;
        }
        if rclass == 1 {
            if rtype == 1 && rdlen == 4 {
                addrs.push(IpAddr::V4(Ipv4Addr::new(
                    msg[offset],
                    msg[offset + 1],
                    msg[offset + 2],
                    msg[offset + 3],
                )));
                min_ttl = min_ttl.min(ttl.clamp(DNS_TTL_MIN_SECS, DNS_TTL_MAX_SECS));
            } else if rtype == 28 && rdlen == 16 {
                let mut octets = [0u8; 16];
                octets.copy_from_slice(&msg[offset..offset + 16]);
                addrs.push(IpAddr::V6(Ipv6Addr::from(octets)));
                min_ttl = min_ttl.min(ttl.clamp(DNS_TTL_MIN_SECS, DNS_TTL_MAX_SECS));
            }
        }
        offset += rdlen;
    }
    (!addrs.is_empty()).then_some((addrs, min_ttl))
}

impl DohResolver {
    fn query_qtype(&self, host: &str, qtype: u16) -> Option<(Vec<IpAddr>, u32)> {
        let wire = encode_dns_query(host, qtype)?;
        let ag = bootstrap_agent(self.use_native_certs, &self.proxy);
        let res = ag
            .post(&self.endpoint)
            .header("Content-Type", "application/dns-message")
            .header("Accept", "application/dns-message")
            .send(&wire[..])
            .ok()?;
        let body = read_bytes_capped(res, 64 * 1024).ok()?;
        parse_dns_response(&body)
    }

    fn lookup_cached(&self, key: &str) -> Option<Vec<IpAddr>> {
        let cache = DNS_CACHE.get()?;
        let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if let Some(entry) = guard.get(key) {
            if entry.expires_at > now {
                return Some(entry.addrs.clone());
            }
            guard.remove(key);
        }
        None
    }

    fn store_cached(&self, key: String, addrs: Vec<IpAddr>, ttl_secs: u32) {
        let cache = DNS_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() >= DNS_CACHE_MAX {
            let now = Instant::now();
            guard.retain(|_, v| v.expires_at > now);
            if guard.len() >= DNS_CACHE_MAX
                && let Some(first) = guard.keys().next().cloned()
            {
                guard.remove(&first);
            }
        }
        guard.insert(
            key,
            DnsCacheEntry {
                addrs,
                expires_at: Instant::now() + Duration::from_secs(ttl_secs as u64),
            },
        );
    }
}

impl Resolver for DohResolver {
    fn resolve(
        &self,
        uri: &Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let Some(authority) = uri.authority() else {
            return DefaultResolver::default().resolve(uri, config, timeout);
        };
        let host = authority.host().trim_matches(|c| c == '[' || c == ']');
        let port = authority
            .port_u16()
            .or_else(|| match uri.scheme_str() {
                Some("https") => Some(443),
                Some("http") => Some(80),
                Some("socks4" | "socks4a" | "socks5" | "socks5h") => Some(1080),
                _ => None,
            })
            .unwrap_or(443);

        // IP literals, loopback, `.local`, and the DoH host itself never go through DoH.
        let doh_host = extract_url_host(&self.endpoint).unwrap_or_default();
        if let Ok(ip) = host.parse::<IpAddr>() {
            let mut out = self.empty();
            out.push(SocketAddr::new(ip, port));
            return Ok(out);
        }
        let lower = host.to_ascii_lowercase();
        if is_loopback_host(&lower) || lower.ends_with(".local") || (!doh_host.is_empty() && lower == doh_host) {
            return DefaultResolver::default().resolve(uri, config, timeout);
        }

        let family = config.ip_family();
        let cache_key = format!("{}|{lower}|{family:?}", self.endpoint);
        let ips = if let Some(cached) = self.lookup_cached(&cache_key) {
            cached
        } else {
            let mut collected = Vec::new();
            let mut min_ttl = DNS_TTL_MAX_SECS;
            let want_v4 = matches!(family, IpFamily::Any | IpFamily::Ipv4Only);
            let want_v6 = matches!(family, IpFamily::Any | IpFamily::Ipv6Only);
            if want_v4
                && let Some((a, ttl)) = self.query_qtype(host, 1)
            {
                collected.extend(a);
                min_ttl = min_ttl.min(ttl);
            }
            if want_v6
                && let Some((aaaa, ttl)) = self.query_qtype(host, 28)
            {
                collected.extend(aaaa);
                min_ttl = min_ttl.min(ttl);
            }
            if !collected.is_empty() {
                self.store_cached(cache_key, collected.clone(), min_ttl);
            }
            collected
        };

        if ips.is_empty() {
            tracing::debug!(target: "net", "DoH lookup failed for {host}; falling back to system DNS");
            return DefaultResolver::default().resolve(uri, config, timeout);
        }
        let mut out = self.empty();
        for ip in ips.into_iter().take(16) {
            out.push(SocketAddr::new(ip, port));
        }
        Ok(out)
    }
}

// ============================================================================
// Unified sensitive-data redaction (L1.2.1)
// ============================================================================

fn redact_url_userinfo(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(scheme_end) = rest.find("://") {
        let after = &rest[scheme_end + 3..];
        let auth_end = after
            .find(['/', '?', '#', ' ', '\t', '"', '\'', '>', ')'])
            .unwrap_or(after.len());
        let auth = &after[..auth_end];
        out.push_str(&rest[..scheme_end + 3]);
        if let Some(at) = auth.rfind('@') {
            out.push_str("[redacted]@");
            out.push_str(&after[at + 1..auth_end]);
        } else {
            out.push_str(auth);
        }
        rest = &after[auth_end..];
    }
    out.push_str(rest);
    out
}

fn redact_auth_schemes(line: &str) -> String {
    const SCHEMES: [&str; 4] = ["bearer ", "basic ", "token ", "digest "];
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    let bytes = line.as_bytes();
    while i < bytes.len() {
        let boundary = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if boundary {
            let lower_rem = line[i..].to_ascii_lowercase();
            if let Some(scheme) = SCHEMES.iter().find(|s| lower_rem.starts_with(**s)) {
                let name = &line[i..i + scheme.len()];
                let val_start = i + scheme.len();
                let val_end = if *scheme == "digest " {
                    digest_tail_end(line, val_start)
                } else {
                    line[val_start..]
                        .find(|c: char| {
                            c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | '}' | ']' | ')' | '>')
                        })
                        .map_or(line.len(), |off| val_start + off)
                };
                if val_end > val_start {
                    out.push_str(name);
                    out.push_str("[redacted]");
                    i = val_end;
                    continue;
                }
            }
        }
        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_query_and_kv_secrets(line: &str) -> String {
    const QUERY_KEYS: &[&str] = &[
        "access_token",
        "refresh_token",
        "id_token",
        "auth_token",
        "client_secret",
        "api_key",
        "apikey",
        "password",
        "signature",
        "secret",
        "token",
        "auth",
        "pass",
        "key",
        "sig",
    ];
    const PLAIN_KEYS: &[&str] = &[
        "access_token",
        "refresh_token",
        "id_token",
        "auth_token",
        "client_secret",
        "api_key",
        "apikey",
        "password",
        "secret",
        "token",
    ];
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    let bytes = line.as_bytes();
    while i < bytes.len() {
        let prev = if i == 0 { None } else { Some(bytes[i - 1]) };
        let is_query = matches!(prev, Some(b'?' | b'&'));
        let is_boundary = prev.is_none_or(|b| !b.is_ascii_alphanumeric() && b != b'_');
        if is_query || is_boundary {
            let keys = if is_query { QUERY_KEYS } else { PLAIN_KEYS };
            let rem_lower = line[i..].to_ascii_lowercase();
            let matched = keys.iter().find(|k| {
                rem_lower.starts_with(**k) && rem_lower.as_bytes().get(k.len()) == Some(&b'=')
            });
            if let Some(k) = matched {
                let eq_end = i + k.len() + 1;
                out.push_str(&line[i..eq_end]);
                let val_end = line[eq_end..]
                    .find(|c: char| {
                        c.is_whitespace()
                            || matches!(c, '&' | '#' | '"' | '\'' | ',' | ';' | ')' | '>' | '}' | ']')
                    })
                    .map_or(line.len(), |off| eq_end + off);
                out.push_str("[redacted]");
                i = val_end;
                continue;
            }
        }
        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_json_secrets(line: &str) -> String {
    const JSON_KEYS: &[&str] = &[
        "access_token",
        "refresh_token",
        "id_token",
        "auth_token",
        "client_secret",
        "api_key",
        "apikey",
        "token",
        "password",
        "pass",
        "secret",
        "webdav_pass",
        "gdrive_token",
        "self_hosted_key",
        "cbz_password",
        "mangadex_refresh_token",
        "mangadex_access_token",
        "privacy_pin_hash",
        "sync_key",
        "proxy_url",
    ];
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < line.len() {
        let ch = line[i..].chars().next().unwrap();
        if ch == '"'
            && let Some(key_end_rel) = line[i + 1..].find('"')
        {
            let key_end = i + 1 + key_end_rel;
            let key_lower = line[i + 1..key_end].to_ascii_lowercase();
            if JSON_KEYS.iter().any(|k| *k == key_lower) {
                let mut cur = key_end + 1;
                while cur < line.len() && line.as_bytes()[cur].is_ascii_whitespace() {
                    cur += 1;
                }
                if cur < line.len() && line.as_bytes()[cur] == b':' {
                    cur += 1;
                    while cur < line.len() && line.as_bytes()[cur].is_ascii_whitespace() {
                        cur += 1;
                    }
                    if cur < line.len() && line.as_bytes()[cur] == b'"' {
                        let mut end = cur + 1;
                        let mut escaped = false;
                        while end < line.len() {
                            let b = line.as_bytes()[end];
                            if escaped {
                                escaped = false;
                            } else if b == b'\\' {
                                escaped = true;
                            } else if b == b'"' {
                                end += 1;
                                break;
                            }
                            end += 1;
                        }
                        out.push_str(&line[i..cur + 1]);
                        if end > cur + 2 {
                            out.push_str("[redacted]");
                        }
                        if end > cur + 1 && line.as_bytes().get(end - 1) == Some(&b'"') {
                            out.push('"');
                        }
                        i = end;
                        continue;
                    }
                }
            }
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn digest_tail_end(line: &str, start: usize) -> usize {
    let bytes = line.as_bytes();
    let mut i = start;
    let mut saw_param = false;
    loop {
        while i < bytes.len() && bytes[i] == b' ' {
            i += 1;
        }
        let key_start = i;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'-') {
            i += 1;
        }
        if i == key_start || i >= bytes.len() || bytes[i] != b'=' {
            if !saw_param {
                return line[start..]
                    .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | '}' | ']' | ')' | '>'))
                    .map_or(line.len(), |off| start + off);
            }
            return key_start;
        }
        saw_param = true;
        i += 1;
        if i < bytes.len() && bytes[i] == b'"' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
        } else {
            while i < bytes.len() && !matches!(bytes[i], b',' | b';' | b' ' | b'\t' | b'}' | b']' | b')' | b'>') {
                i += 1;
            }
        }
        let after_val = i;
        while i < bytes.len() && bytes[i] == b' ' {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b',' {
            i += 1;
            continue;
        }
        return after_val;
    }
}

/// Scrubs OS usernames in local home-directory paths (Windows `C:\Users\<user>`, macOS `/Users/<user>`,
/// Linux `/home/<user>`) without touching URLs such as `https://example.com/users/alice`.
fn redact_local_paths(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // Windows: <Drive>:\Users\<name> or <Drive>:/Users/<name>
        if i + 9 <= bytes.len()
            && bytes[i].is_ascii_alphabetic()
            && bytes[i + 1] == b':'
            && matches!(bytes[i + 2], b'\\' | b'/')
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && line[i + 3..].len() >= 6
            && line[i + 3..i + 9].eq_ignore_ascii_case("users\\")
                || (i + 9 <= bytes.len()
                    && bytes[i].is_ascii_alphabetic()
                    && bytes[i + 1] == b':'
                    && matches!(bytes[i + 2], b'\\' | b'/')
                    && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
                    && line[i + 3..].len() >= 6
                    && line[i + 3..i + 9].eq_ignore_ascii_case("users/"))
        {
            out.push_str(&line[i..i + 9]);
            let user_start = i + 9;
            let user_end = line[user_start..]
                .find(|c: char| matches!(c, '\\' | '/' | '"' | '\'' | ',' | ';' | ')' | ']' | '}') || c.is_whitespace())
                .map_or(line.len(), |off| user_start + off);
            if user_end > user_start {
                out.push_str("[redacted]");
                i = user_end;
                continue;
            }
        }
        // POSIX: /home/<name> or /Users/<name> (not preceded by URL/path word chars)
        let boundary = i == 0 || matches!(bytes[i - 1], b' ' | b'\t' | b'"' | b'\'' | b'(' | b'[' | b'=' | b':' | b';' | b',');
        if boundary {
            let prefix = if line[i..].starts_with("/home/") {
                Some("/home/")
            } else if line[i..].starts_with("/Users/") {
                Some("/Users/")
            } else {
                None
            };
            if let Some(p) = prefix {
                let user_start = i + p.len();
                let user_end = line[user_start..]
                    .find(|c: char| matches!(c, '/' | '\\' | '"' | '\'' | ',' | ';' | ')' | ']' | '}') || c.is_whitespace())
                    .map_or(line.len(), |off| user_start + off);
                if user_end > user_start {
                    out.push_str(p);
                    out.push_str("[redacted]");
                    i = user_end;
                    continue;
                }
            }
        }
        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Redacts auth headers/schemes, URL credentials, query secrets, JSON tokens, and local usernames before logging/export.
pub fn redact_sensitive(input: &str) -> String {
    let mut out = Vec::new();
    for line in input.lines() {
        let lower = line.to_ascii_lowercase();
        let masked = [
            "authorization:",
            "proxy-authorization:",
            "cookie:",
            "cookie2:",
            "set-cookie:",
            "set-cookie2:",
            "x-api-key:",
            "x-api-token:",
            "x-access-token:",
            "x-auth-token:",
        ]
        .iter()
        .any(|k| lower.trim_start().starts_with(k));
        if masked
            && let Some((name, _)) = line.split_once(':')
        {
            out.push(format!("{name}: [redacted]"));
            continue;
        }
        let clean = redact_url_userinfo(line);
        let clean = redact_auth_schemes(&clean);
        let clean = redact_json_secrets(&clean);
        let clean = redact_query_and_kv_secrets(&clean);
        let clean = redact_local_paths(&clean);
        out.push(clean);
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn encodes_and_parses_rfc8484_dns_messages() {
        let q = encode_dns_query("api.example.com", 1).unwrap();
        assert_eq!(&q[2..6], &[0x01, 0x00, 0x00, 0x01]);
        assert!(q.ends_with(&[0x00, 0x00, 0x01, 0x00, 0x01]));
        assert!(encode_dns_query("", 1).is_none());
        assert!(encode_dns_query("a..b", 1).is_none());

        // Minimal response mirroring query + compressed pointer answer A 93.184.216.34 (TTL 120) + AAAA 2001:db8::1 (TTL 60).
        let mut resp = q.clone();
        resp[2] = 0x81;
        resp[3] = 0x80;
        resp[7] = 0x02; // ANCOUNT = 2
        // Answer 1 (A)
        resp.extend_from_slice(&[0xC0, 0x0C, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 120, 0x00, 0x04, 93, 184, 216, 34]);
        // Answer 2 (AAAA)
        resp.extend_from_slice(&[0xC0, 0x0C, 0x00, 0x1C, 0x00, 0x01, 0x00, 0x00, 0x00, 60, 0x00, 0x10]);
        resp.extend_from_slice(&Ipv6Addr::new(0x2001, 0x0db8, 0, 0, 0, 0, 0, 1).octets());
        let (addrs, ttl) = parse_dns_response(&resp).unwrap();
        assert_eq!(addrs, vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)), IpAddr::V6(Ipv6Addr::new(0x2001, 0x0db8, 0, 0, 0, 0, 0, 1))]);
        assert_eq!(ttl, 60);

        // NXDOMAIN (RCODE=3) rejected cleanly
        let mut nx = resp.clone();
        nx[3] = 0x83;
        assert!(parse_dns_response(&nx).is_none());
    }

    #[test]
    fn enforces_https_outside_loopback_and_validates_proxies() {
        assert!(is_insecure_remote_http("http://example.com:8282"));
        assert!(is_insecure_remote_http("HTTP://192.168.1.5/dav"));
        assert!(is_insecure_remote_http("http://localhost.evil.com/dav"));
        assert!(!is_insecure_remote_http("https://example.com"));
        assert!(!is_insecure_remote_http("http://localhost:8282"));
        assert!(!is_insecure_remote_http("http://127.0.0.1:8080"));
        assert!(!is_insecure_remote_http("http://127.0.0.2:8080"));
        assert!(!is_insecure_remote_http("http://[::1]:8080"));
        assert!(!is_insecure_remote_http("http://sub.localhost:8080"));
        assert!(!is_insecure_remote_http(""));

        assert!(check_remote_https("SyncYomi", "http://sync.example.com", true, false).is_err());
        assert!(check_remote_https("SyncYomi", "http://sync.example.com", true, true).is_ok());
        assert!(check_remote_https("SyncYomi", "http://sync.example.com", false, false).is_ok());
        assert!(check_remote_https("SyncYomi", "http://127.0.0.1:8282", true, false).is_ok());
        assert!(check_remote_https("SyncYomi", "https://sync.example.com", true, false).is_ok());

        assert!(parse_proxy("", false).unwrap().is_none());
        assert!(parse_proxy("http://127.0.0.1:8080", false).unwrap().is_some());
        assert!(parse_proxy("http://[::1]:8080", false).unwrap().is_some());
        assert!(parse_proxy("socks5h://[::1]:1080", false).unwrap().is_some());
        assert!(parse_proxy("socks5://127.0.0.1:1080", false).unwrap().is_some());
        assert!(parse_proxy("socks5h://user:p%40ss@proxy.example.com:1080", false).unwrap().is_some());
        assert!(parse_proxy("http://user:pass@proxy.example.com:8080", false).is_err());
        assert!(parse_proxy("http://user:pass@proxy.example.com:8080", true).unwrap().is_some());
        assert!(parse_proxy("ftp://bad:21", false).is_err());

        assert_eq!(doh_url_for_provider("google", ""), "https://dns.google/dns-query");
        assert_eq!(doh_url_for_provider("custom", "https://dns.google/resolve"), "https://dns.google/dns-query");
    }

    #[test]
    fn enforces_proxy_error_check_with_loopback_bypass() {
        assert!(check_proxy_err_for(Some("Invalid proxy URL"), "http://127.0.0.1:8191/v1").is_ok());
        assert!(check_proxy_err_for(Some("Invalid proxy URL"), "http://[::1]:8080/api").is_ok());
        assert!(check_proxy_err_for(Some("Invalid proxy URL"), "https://api.example.com/v1").is_err());
        assert!(check_proxy_err_for(None, "https://api.example.com/v1").is_ok());
    }

    #[test]
    fn parses_retry_after_and_retries_429_then_succeeds() {
        assert_eq!(parse_retry_after("3", 100), Some(Duration::from_secs(3)));
        assert_eq!(parse_retry_after("999", 100), Some(MAX_RETRY_WAIT));
        assert_eq!(parse_retry_after("Wed, 21 Oct 2015 07:28:00 GMT", 1_445_412_475), Some(Duration::from_secs(5)));
        assert_eq!(parse_retry_after("not-a-date", 100), None);
        assert_eq!(backoff_delay(0, None), Duration::from_millis(400));
        assert_eq!(backoff_delay(1, None), Duration::from_millis(800));
        assert_eq!(backoff_delay(2, Some(Duration::from_secs(2))), Duration::from_secs(2));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = hits.clone();
        let handle = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf);
                let n = hits_srv.fetch_add(1, Ordering::SeqCst);
                let resp = if n == 0 {
                    "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 0\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                } else {
                    "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"
                };
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        let url = format!("http://{addr}/test");
        let ag = agent(Profile::LocalFast);
        let res = execute_with_retry(2, false, true, || {
            ag.get(&url).config().http_status_as_error(false).build().call()
        })
        .unwrap();
        assert_eq!(res.status().as_u16(), 200);
        assert_eq!(read_string_capped(res, 1024).unwrap(), "ok");
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        handle.join().unwrap();
    }

    #[test]
    fn redacts_inline_digest_and_local_usernames_without_mangling_urls() {
        let line = r#"warn Digest username="alice", realm="r", response="secret123" next"#;
        assert_eq!(redact_sensitive(line), "warn Digest [redacted] next");
        let win = r#"migrated C:\Users\alice\AppData\Roaming\KuroYomi from C:/Users/bob/old"#;
        assert_eq!(
            redact_sensitive(win),
            r"migrated C:\Users\[redacted]\AppData\Roaming\KuroYomi from C:/Users/[redacted]/old"
        );
        let posix = "path=/home/alice/.local/share/kuroyomi dir=/Users/bob/Library url=https://example.com/users/carol";
        assert_eq!(
            redact_sensitive(posix),
            "path=/home/[redacted]/.local/share/kuroyomi dir=/Users/[redacted]/Library url=https://example.com/users/carol"
        );
        let url_only = "https://example.com/home/dave";
        assert_eq!(redact_sensitive(url_only), url_only);
    }
}
