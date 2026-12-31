//! OAuth 2.0 PKCE loopback flow, password/token sign-in, token refresh deduplication, and revocation.

use super::*;
use super::anilist::ANILIST_CLIENT;
use super::bangumi::BANGUMI_API;
use super::comick::COMICK_API;
use super::hikka::HIKKA_API;
use super::kitsu::{KITSU_CLIENT, KITSU_SECRET, KITSU_TOKEN};
use super::mal::{MAL_CLIENT, mal_get};
use super::mangabaka::{MANGABAKA_API, MANGABAKA_CLIENT, MANGABAKA_OAUTH, MANGABAKA_SCOPES, mb_get};
use super::mu::MU;
use super::shikimori::SHIKIMORI_API;

/// Where both sites send you after sign-in. Registered with each, so don't change it.
const PORT: u16 = 47621;

pub(super) fn state_matches(expected: &str, actual: &str) -> bool {
    if expected.is_empty() || expected.len() != actual.len() {
        return false;
    }
    expected
        .bytes()
        .zip(actual.bytes())
        .fold(0u8, |acc, (a, b)| acc | (a ^ b))
        == 0
}

/// Accepts only loopback HTTP `Host` headers matching the listener port to block DNS-rebinding callbacks.
pub(super) fn is_allowed_loopback_host(raw: &str, expected_port: u16) -> bool {
    let host_hdr = raw.trim();
    if host_hdr.is_empty() || host_hdr.contains('@') || host_hdr.contains('/') || host_hdr.chars().any(char::is_whitespace) {
        return false;
    }
    let (host, port) = if let Some(after) = host_hdr.strip_prefix('[') {
        let Some((ip, rest)) = after.split_once(']') else { return false };
        if ip != "::1" {
            return false;
        }
        let port = if rest.is_empty() {
            None
        } else if let Some(p) = rest.strip_prefix(':') {
            let Ok(num) = p.parse::<u16>() else { return false };
            Some(num)
        } else {
            return false;
        };
        ("[::1]", port)
    } else if let Some((h, p)) = host_hdr.rsplit_once(':') {
        if h.contains(':') {
            return false;
        }
        let Ok(num) = p.parse::<u16>() else { return false };
        (h, Some(num))
    } else {
        (host_hdr, None)
    };
    if !host.eq_ignore_ascii_case("localhost") && host != "127.0.0.1" && host != "[::1]" {
        return false;
    }
    match port {
        Some(p) => p == expected_port,
        None => expected_port == 80,
    }
}



fn random_hex(bytes: usize) -> Result<String, String> {
    let mut b = vec![0u8; bytes];
    getrandom::fill(&mut b).map_err(|e| e.to_string())?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}


pub(super) fn redirect(tracker: i64) -> String {
    match tracker {
        MAL => format!("http://localhost:{PORT}/mal"),
        MANGABAKA => format!("http://127.0.0.1:{PORT}/mangabaka"),
        _ => format!("http://localhost:{PORT}/anilist"),
    }
}

/// Where to send the browser. Pass the result's state and verifier to `finish_login`.
pub fn login_url(tracker: i64) -> Result<(String, String, String), String> {
    let (state, verifier) = (random_hex(16)?, random_hex(48)?);
    let url = if tracker == MAL {
        // PKCE "plain", the only kind MyAnimeList takes.
        format!(
            "https://myanimelist.net/v1/oauth2/authorize?response_type=code&client_id={MAL_CLIENT}&code_challenge={verifier}&code_challenge_method=plain&state={state}&redirect_uri={}",
            encode(&redirect(MAL))
        )
    } else if tracker == MANGABAKA {
        let challenge = pkce_s256(&verifier);
        format!(
            "{MANGABAKA_OAUTH}/authorize?response_type=code&client_id={MANGABAKA_CLIENT}&code_challenge={challenge}&code_challenge_method=S256&scope={}&state={state}&redirect_uri={}",
            encode(MANGABAKA_SCOPES),
            encode(&redirect(MANGABAKA))
        )
    } else {
        format!(
            "https://anilist.co/api/v2/oauth/authorize?client_id={ANILIST_CLIENT}&response_type=token&state={state}"
        )
    };
    Ok((url, state, verifier))
}

/// Blocks until the browser comes back or `cancel` turns true, then swaps what it brought for a login.
pub fn finish_login_cancellable(tracker: i64, state: &str, verifier: &str, cancel: &AtomicBool) -> Result<Login, String> {
    let params = wait_for_redirect_cancellable(tracker, cancel)?;
    let get = |k: &str| params.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone()).unwrap_or_default();
    if !get("error").is_empty() {
        return Err(if get("error") == "access_denied" { "Signing in was canceled.".into() } else { format!("{} said: {}", name(tracker), get("error")) });
    }
    if !state_matches(state, &get("state")) {
        return Err("The sign-in reply didn't match. Try again.".into());
    }
    if tracker == MAL {
        let code = get("code");
        if code.is_empty() {
            return Err("MyAnimeList sent no authorization code. Try again.".into());
        }
        let v = http::form("https://myanimelist.net/v1/oauth2/token", &[
            ("client_id", MAL_CLIENT),
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("code_verifier", verifier),
            ("redirect_uri", &redirect(MAL)),
        ])?;
        let mut login = tokens(&v)?;
        let me = mal_get(&login, "https://api.myanimelist.net/v2/users/@me", &[])?;
        login.user = me["name"].as_str().unwrap_or_default().to_string();
        login.user_id = me["id"].as_i64().unwrap_or(0);
        Ok(login)
    } else if tracker == MANGABAKA {
        let code = get("code");
        if code.is_empty() {
            return Err("MangaBaka sent no authorization code. Try again.".into());
        }
        let v = http::form(&format!("{MANGABAKA_OAUTH}/token"), &[
            ("client_id", MANGABAKA_CLIENT),
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("code_verifier", verifier),
            ("code_challenge_method", "S256"),
            ("redirect_uri", &redirect(MANGABAKA)),
            ("scope", MANGABAKA_SCOPES),
        ])?;
        let mut login = tokens(&v)?;
        let me = mb_get(Some(&login), &format!("{MANGABAKA_API}/my/profile"), &[])?;
        let d = &me["data"];
        login.user = d["nickname"]
            .as_str()
            .or_else(|| d["preferred_username"].as_str())
            .or_else(|| d["id"].as_str())
            .unwrap_or_default()
            .to_string();
        if login.user.is_empty() {
            return Err("MangaBaka returned no account profile. Try again.".into());
        }
        login.score_format = d["rating_steps"].as_i64().map(|n| n.to_string()).unwrap_or_default();
        Ok(login)
    } else {
        let mut login = Login { access: get("access_token"), ..Login::default() };
        if login.access.is_empty() {
            return Err("AniList sent no token. Try again.".into());
        }
        let me = http::graphql(ANILIST_GRAPHQL, &login, "query { Viewer { id name mediaListOptions { scoreFormat } } }", json!({}))?;
        login.user = me["Viewer"]["name"].as_str().unwrap_or_default().to_string();
        login.user_id = me["Viewer"]["id"].as_i64().unwrap_or(0);
        login.score_format = me["Viewer"]["mediaListOptions"]["scoreFormat"].as_str().unwrap_or_default().to_string();
        Ok(login)
    }
}

/// Serves the redirect page for up to five minutes on both loopback addresses, stopping immediately when `cancel` is set.
fn wait_for_redirect_cancellable(tracker: i64, cancel: &AtomicBool) -> Result<Vec<(String, String)>, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Signing in was canceled.".into());
    }
    let mut listeners: Vec<TcpListener> = Vec::new();
    for attempt in 0..7 {
        if cancel.load(Ordering::Acquire) {
            return Err("Signing in was canceled.".into());
        }
        listeners = ["127.0.0.1", "[::1]"].iter().filter_map(|h| TcpListener::bind(format!("{h}:{PORT}")).ok()).collect();
        if !listeners.is_empty() {
            break;
        }
        if attempt < 6 {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    if listeners.is_empty() {
        return Err(format!("Port {PORT} is busy, so the sign-in can't finish. Close whatever is using it and try again."));
    }
    for l in &listeners {
        l.set_nonblocking(true).map_err(|e| e.to_string())?;
    }
    let deadline = Instant::now() + Duration::from_secs(300);
    while Instant::now() < deadline {
        if cancel.load(Ordering::Acquire) {
            return Err("Signing in was canceled.".into());
        }
        for l in &listeners {
            let Ok((stream, _)) = l.accept() else { continue };
            if let Some(params) = answer(stream, tracker, PORT) {
                return Ok(params);
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err("Signing in timed out.".into())
}

pub(super) fn read_http_head(stream: &mut TcpStream) -> Option<String> {
    let mut buf = Vec::with_capacity(1024);
    let mut tmp = [0u8; 1024];
    loop {
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 {
            break;
        }
        let remain = 8192usize.saturating_sub(buf.len());
        if remain == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n.min(remain)]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    if buf.is_empty() {
        return None;
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
}

pub(super) fn extract_validated_host(head: &str, expected_port: u16) -> bool {
    let mut seen: Option<&str> = None;
    for line in head.lines().skip(1) {
        if line.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("host")
        {
            if seen.is_some() {
                return false;
            }
            seen = Some(v.trim());
        }
    }
    seen.is_some_and(|h| is_allowed_loopback_host(h, expected_port))
}

/// Answers one browser request. AniList's token sits after a #, which servers never see, so the first visit bounces it back as a query.
pub(super) fn answer(mut stream: TcpStream, tracker: i64, expected_port: u16) -> Option<Vec<(String, String)>> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let head = read_http_head(&mut stream)?;
    let mut req_line = head.lines().next()?.split_whitespace();
    let method = req_line.next()?;
    let target = req_line.next().unwrap_or("/");
    if !extract_validated_host(&head, expected_port) {
        let _ = stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return None;
    }
    if method != "GET" {
        let _ = stream.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return None;
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let page = |body: &str| format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    let done = "<!doctype html><title>KuroYomi</title><body style=\"font:16px system-ui;padding:40px\">Signed in. You can close this tab and go back to KuroYomi.</body>";
    if tracker == ANILIST && path == "/anilist" {
        let hop = "<!doctype html><title>KuroYomi</title><script>var q=location.hash.length>1?location.hash.slice(1):(location.search.length>1?location.search.slice(1):'');location.replace('/anilist/token?'+q)</script>";
        let _ = stream.write_all(page(hop).as_bytes());
        return None;
    }
    let wanted = match tracker {
        MAL => "/mal",
        MANGABAKA => "/mangabaka",
        _ => "/anilist/token",
    };
    if path != wanted {
        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return None;
    }
    let cancelled = "<!doctype html><title>KuroYomi</title><body style=\"font:16px system-ui;padding:40px\">Not signed in. You can close this tab and try again from KuroYomi.</body>";
    let has_error = query.split('&').any(|kv| kv.starts_with("error="));
    let _ = stream.write_all(page(if has_error { cancelled } else { done }).as_bytes());
    fn pct_decode(raw: &str) -> String {
        let mut out = Vec::with_capacity(raw.len());
        let bytes = raw.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%'
                && i + 2 < bytes.len()
                && let (Some(hi), Some(lo)) = ((bytes[i + 1] as char).to_digit(16), (bytes[i + 2] as char).to_digit(16))
            {
                out.push(((hi << 4) | lo) as u8);
                i += 3;
                continue;
            }
            out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }
    Some(query.split('&').filter_map(|kv| kv.split_once('=')).map(|(k, v)| (pct_decode(k), pct_decode(v))).collect())
}

/// Signs in to Kitsu or MangaUpdates with what was typed in Settings.
pub fn password_login(tracker: i64, user: &str, password: &str) -> Result<Login, String> {
    let refused = |e: ureq::Error| match e {
        ureq::Error::StatusCode(400 | 401) if tracker == KITSU => "Kitsu didn't accept that email and password.".to_string(),
        ureq::Error::StatusCode(400 | 401) => format!("{} didn't accept that username and password.", name(tracker)),
        e => crate::net::redact_log(&e.to_string()),
    };
    if tracker == KITSU {
        let fields = [("grant_type", "password"), ("username", user), ("password", password), ("client_id", KITSU_CLIENT), ("client_secret", KITSU_SECRET)];
        let res = http::try_agent()?.post(KITSU_TOKEN).config().http_status_as_error(false).build().send_form(fields).map_err(refused)?;
        if matches!(res.status().as_u16(), 400 | 401) {
            return Err("Kitsu didn't accept that email and password.".into());
        }
        let mut login = tokens(&http::read_response(Ok(res))?)?;
        let me = http::graphql(KITSU_GRAPHQL, &login, "query { currentAccount { id ratingSystem profile { name } } }", json!({}))?;
        login.user = me["currentAccount"]["profile"]["name"].as_str().unwrap_or(user).to_string();
        login.user_id = me["currentAccount"]["id"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0);
        login.score_format = me["currentAccount"]["ratingSystem"].as_str().unwrap_or_default().to_lowercase();
        Ok(login)
    } else {
        let body = json!({ "username": user, "password": password }).to_string();
        let res = http::try_agent()?.put(format!("{MU}/account/login")).config().http_status_as_error(false).build().header("Content-Type", "application/json").send(body).map_err(refused)?;
        if matches!(res.status().as_u16(), 400 | 401) {
            return Err(format!("{} didn't accept that username and password.", name(tracker)));
        }
        let v = http::read_response(Ok(res))?;
        let mut login = Login { access: v["context"]["session_token"].as_str().ok_or("MangaUpdates sent no session")?.to_string(), ..Login::default() };
        login.user_id = v["context"]["uid"].as_i64().unwrap_or(0);
        login.user = http::call(&login, "GET", &format!("{MU}/account/profile"), None)?["username"].as_str().unwrap_or(user).to_string();
        Ok(login)
    }
}

pub(super) fn tokens(v: &Value) -> Result<Login, TrackErr> {
    let access = v["access_token"].as_str().ok_or_else(|| TrackErr::permanent("No token in the reply"))?.to_string();
    let expires = match v["expires_in"].as_i64() {
        Some(s) if s > 0 => now_ms().saturating_add(s.saturating_mul(1000)),
        _ => v["expires_at"].as_i64().map_or(0, normalize_expires_at),
    };
    Ok(Login {
        access,
        refresh: v["refresh_token"].as_str().unwrap_or_default().to_string(),
        expires,
        ..Login::default()
    })
}

pub(super) struct CachedRefresh {
    pub(super) old_refresh: String,
    pub(super) old_access: String,
    pub(super) fresh: Login,
}

fn refresh_cache() -> &'static Mutex<HashMap<i64, CachedRefresh>> {
    static CACHE: OnceLock<Mutex<HashMap<i64, CachedRefresh>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn refresh_flight_lock(tracker: i64) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<i64, Arc<Mutex<()>>>>> = OnceLock::new();
    let mut locks = LOCKS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    locks.entry(tracker).or_default().clone()
}

/// Refreshes a token without holding the global `CACHE` mutex across HTTP I/O, while serializing
/// per-tracker refreshes so rotating refresh tokens (MangaBaka) are never reused concurrently.
pub(super) fn refresh_inner(
    tracker: i64,
    login: &mut Login,
    force: bool,
    cache: &Mutex<HashMap<i64, CachedRefresh>>,
    flight: &Mutex<()>,
    mut do_refresh: impl FnMut(i64, &str) -> Result<Login, TrackErr>,
) -> Result<bool, TrackErr> {
    if !matches!(tracker, MAL | KITSU | MANGABAKA) {
        return Ok(false);
    }
    if !force && (login.expires == 0 || login.expires > now_ms().saturating_add(60_000)) {
        return Ok(false);
    }
    let _flight = flight.lock().unwrap_or_else(|e| e.into_inner());
    {
        let guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.get(&tracker) {
            let fresh_valid = entry.fresh.expires == 0 || entry.fresh.expires > now_ms().saturating_add(60_000);
            let refresh_hit = !login.refresh.is_empty() && entry.old_refresh == login.refresh;
            let access_hit = force && !login.access.is_empty() && entry.old_access == login.access && entry.fresh.access != login.access;
            if fresh_valid && (refresh_hit || access_hit) {
                login.access = entry.fresh.access.clone();
                login.refresh = entry.fresh.refresh.clone();
                login.expires = entry.fresh.expires;
                return Ok(true);
            }
        }
    }
    if login.refresh.is_empty() {
        return Err(TrackErr::unauthorized(format!("{} signed you out. Sign in again in Settings.", name(tracker))));
    }
    let old_refresh = login.refresh.clone();
    let old_access = login.access.clone();
    let fresh = do_refresh(tracker, &old_refresh).map_err(|e| match e.kind {
        TrackErrKind::Transient | TrackErrKind::RateLimited => e,
        _ => TrackErr::unauthorized(format!("{} signed you out. Sign in again in Settings.", name(tracker))),
    })?;
    login.access = fresh.access;
    if !fresh.refresh.is_empty() {
        login.refresh = fresh.refresh;
    }
    login.expires = fresh.expires;
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    guard.insert(tracker, CachedRefresh { old_refresh, old_access, fresh: login.clone() });
    Ok(true)
}

fn fetch_refreshed_token(tracker: i64, refresh_token: &str) -> Result<Login, TrackErr> {
    let v = match tracker {
        MAL => http::form("https://myanimelist.net/v1/oauth2/token", &[("client_id", MAL_CLIENT), ("grant_type", "refresh_token"), ("refresh_token", refresh_token)]),
        MANGABAKA => http::form(&format!("{MANGABAKA_OAUTH}/token"), &[
            ("client_id", MANGABAKA_CLIENT),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("redirect_uri", &redirect(MANGABAKA)),
        ]),
        _ => http::form(KITSU_TOKEN, &[("client_id", KITSU_CLIENT), ("client_secret", KITSU_SECRET), ("grant_type", "refresh_token"), ("refresh_token", refresh_token)]),
    }?;
    tokens(&v)
}

/// Clears cached token-rotation state for a tracker on sign-out or account switch.
pub fn clear_refresh_cache(tracker: i64) {
    if let Ok(mut guard) = refresh_cache().lock() {
        guard.remove(&tracker);
    }
}

/// Refreshes a token that's about to expire (or when `force` is true after HTTP 401).
fn refresh_with_mode(tracker: i64, login: &mut Login, force: bool) -> Result<bool, TrackErr> {
    let lock = refresh_flight_lock(tracker);
    refresh_inner(tracker, login, force, refresh_cache(), &lock, fetch_refreshed_token)
}

/// Runs `f` with a fresh sign-in, auto-refreshing once on HTTP 401 for refreshable trackers,
/// and hands back any updated tokens even when `f` fails.
pub fn signed_in<T>(tracker: i64, mut login: Login, mut f: impl FnMut(&Login) -> Result<T, TrackErr>) -> (Option<Login>, Result<T, TrackErr>) {
    let mut refreshed = match refresh_with_mode(tracker, &mut login, false) {
        Err(e) => return (None, Err(e)),
        Ok(r) => r,
    };
    let out = f(&login);
    if !refreshed
        && matches!(&out, Err(e) if e.kind == TrackErrKind::Unauthorized)
        && matches!(tracker, MAL | KITSU | MANGABAKA)
        && !login.refresh.is_empty()
    {
        match refresh_with_mode(tracker, &mut login, true) {
            Ok(true) => {
                refreshed = true;
                let retry_out = f(&login);
                return (refreshed.then_some(login), retry_out);
            }
            Ok(false) => return (refreshed.then_some(login), out),
            Err(refresh_err) => return (refreshed.then_some(login), Err(refresh_err)),
        }
    }
    (refreshed.then_some(login), out)
}

/// Runs a track push while returning `t` even on error so newly assigned `library_id`s (Kitsu) are persisted before retry.
pub fn signed_in_push(tracker: i64, login: Login, mut t: Track, opts: PushOpts) -> (Option<Login>, Track, Result<(), TrackErr>) {
    let (fresh, res) = signed_in(tracker, login, |l| push_with_opts(l, &mut t, opts));
    (fresh, t, res)
}

/// Runs `bind` while returning any partially created `Track` (e.g. Kitsu `library_id`) if a follow-up update fails.
pub fn signed_in_bind(tracker: i64, login: Login, found: &Found, read: f32) -> (Option<Login>, Option<Track>, Result<Track, TrackErr>) {
    let mut partial: Option<Track> = None;
    let (fresh, res) = signed_in(tracker, login, |l| {
        let mut t = partial.take().unwrap_or_else(|| Track {
            tracker,
            media_id: found.id,
            url: found.url.clone(),
            title: found.title.clone(),
            total: found.chapters,
            ..Track::default()
        });
        let r = bind_into(l, &mut t, read);
        if r.is_err() && t.library_id > 0 {
            partial = Some(t.clone());
        }
        r.map(|()| t)
    });
    (fresh, partial, res)
}

/// Best-effort revocation when signing out; logs and returns any remote error so callers can inform the user.
pub fn revoke(tracker: i64, login: &Login) -> Result<(), TrackErr> {
    let ag = http::agent();
    revoke_at_with_agent(&ag, &format!("{MANGABAKA_OAUTH}/revoke"), tracker, login)
}

pub(crate) fn revoke_at_with_agent(ag: &ureq::Agent, endpoint: &str, tracker: i64, login: &Login) -> Result<(), TrackErr> {
    if tracker != MANGABAKA || MANGABAKA_CLIENT.is_empty() {
        return Ok(());
    }
    let (token, hint) = if !login.refresh.trim().is_empty() {
        (login.refresh.trim(), "refresh_token")
    } else if !login.access.trim().is_empty() {
        (login.access.trim(), "access_token")
    } else {
        return Ok(());
    };
    if token.bytes().any(|b| b <= b' ' || b == 0x7f) {
        return Err(TrackErr::permanent("Invalid session token characters."));
    }
    let scrub = |raw: &str| {
        let mut s = raw.replace(token, "[redacted]");
        let acc = login.access.trim();
        if !acc.is_empty() {
            s = s.replace(acc, "[redacted]");
        }
        let rt = login.refresh.trim();
        if !rt.is_empty() {
            s = s.replace(rt, "[redacted]");
        }
        crate::net::redact_log(&s)
    };
    let res = http::read_response(crate::net::execute_with_retry_for(endpoint, 2, false, false, || {
        ag.post(endpoint)
            .config()
            .http_status_as_error(false)
            .build()
            .send_form([
                ("token", token),
                ("token_type_hint", hint),
                ("client_id", MANGABAKA_CLIENT),
            ])
    }));
    if let Err(ref e) = res {
        let safe = scrub(&e.message);
        tracing::warn!(target: "track", "MangaBaka revoke failed: {safe}");
        crate::diag::record(1, "track", &format!("MangaBaka revoke failed: {safe}"));
    }
    res.map(|_| ()).map_err(|e| TrackErr {
        kind: e.kind,
        message: scrub(&e.message),
        retry_after_ms: e.retry_after_ms,
    })
}

/// Fetches `rereads` / `notes` metadata alongside `Track` fields for trackers that support them.
pub fn signed_in_fetch_extra(tracker: i64, login: Login, mut t: Track) -> (Option<Login>, Track, Result<Option<TrackExtra>, TrackErr>) {
    let (fresh, res) = signed_in(tracker, login, |l| fetch_progress_and_extra(l, &mut t));
    (fresh, t, res)
}

/// Updates tracker-remote `rereads` and/or `notes` without clobbering unrelated fields.
pub fn signed_in_push_extra(tracker: i64, login: Login, mut t: Track, patch: TrackExtraPatch) -> (Option<Login>, Track, Result<(), TrackErr>) {
    let (fresh, res) = signed_in(tracker, login, |l| push_extra(l, &mut t, &patch));
    (fresh, t, res)
}

/// Deletes a linked entry from the remote tracker list (treating HTTP 404 as already removed).
pub fn signed_in_delete(tracker: i64, login: Login, t: Track) -> (Option<Login>, Result<(), TrackErr>) {
    signed_in(tracker, login, |l| delete_entry(l, &t))
}


pub(super) fn pkce_s256(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}


/// Validates and stores a user-supplied Bearer token for Shikimori, Bangumi, Hikka, or Comick.
pub fn token_login(tracker: i64, raw_token: &str) -> Result<Login, String> {
    let trimmed = raw_token.trim();
    let token = if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("bearer ") {
        trimmed[7..].trim()
    } else {
        trimmed
    };
    if token.is_empty() {
        return Err("Paste a valid access token first.".into());
    }
    let mut login = Login { access: token.to_string(), ..Login::default() };
    match tracker {
        SHIKIMORI => {
            let me = http::graphql_ua(&format!("{SHIKIMORI_API}/graphql"), &login, "query { currentUser { id nickname } }", json!({}))?;
            let u = &me["currentUser"];
            login.user = u["nickname"].as_str().unwrap_or_default().to_string();
            login.user_id = u["id"].as_str().and_then(|s| s.parse().ok()).or_else(|| u["id"].as_i64()).unwrap_or(0);
            if login.user.is_empty() && login.user_id == 0 {
                return Err("Shikimori didn't accept that token.".into());
            }
        }
        BANGUMI => {
            let me = http::call_ua(&login, "GET", &format!("{BANGUMI_API}/v0/me"), None)?;
            login.user = me["username"].as_str().or_else(|| me["nickname"].as_str()).unwrap_or_default().to_string();
            login.user_id = me["id"].as_i64().unwrap_or(0);
            if login.user.is_empty() {
                return Err("Bangumi didn't accept that token.".into());
            }
        }
        HIKKA => {
            let me = http::call_ua(&login, "GET", &format!("{HIKKA_API}/user/me"), None)?;
            login.user = me["username"].as_str().unwrap_or_default().to_string();
            if login.user.is_empty() {
                return Err("Hikka didn't accept that token.".into());
            }
        }
        COMICK => {
            let me = http::call_ua(&login, "GET", &format!("{COMICK_API}/me"), None)?;
            login.user = me["username"].as_str().or_else(|| me["id"].as_str()).unwrap_or_default().to_string();
            if login.user.is_empty() {
                return Err("Comick didn't accept that token.".into());
            }
        }
        _ => return Err("This tracker doesn't use token sign-in.".into()),
    }
    Ok(login)
}

