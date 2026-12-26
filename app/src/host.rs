//! Talks to the JVM extension host over JSON lines on stdin and stdout.

use futures::channel::oneshot;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fmt;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub enum HostError {
    /// Cloudflare wants a check. Solve it in a webview with exactly this user agent.
    Challenge { url: String, user_agent: String },
    Failed(String),
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            HostError::Challenge { url, .. } => write!(f, "Cloudflare challenge at {url}"),
            HostError::Failed(e) => f.write_str(e),
        }
    }
}

type Reply = Result<Value, HostError>;
type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Reply>>>>;
type Watched = Arc<Mutex<HashMap<u64, Arc<AtomicU8>>>>;

pub struct Host {
    stdin: Mutex<ChildStdin>,
    /// Requests from extensions that drive a WebView.
    webview_requests: Mutex<Option<futures::channel::mpsc::UnboundedReceiver<Value>>>,
    pending: Pending,
    /// Where each download's percent goes.
    watched: Watched,
    next_id: AtomicU64,
    child: Mutex<Child>,
    shutting_down: AtomicBool,
}

impl Host {
    pub fn spawn(bin: &Path, data_dir: &Path, heap_mb: u32) -> std::io::Result<Arc<Host>> {
        let mut cmd = Command::new(bin);
        // A packaged build carries its own trimmed Java runtime beside bin/, so users needn't install Java.
        if let Some(jre) = bin.parent().and_then(Path::parent).map(|d| d.join("jre")).filter(|j| j.exists()) {
            cmd.env("JAVA_HOME", jre);
        }
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
        let mut child = cmd
            .arg(data_dir)
            // The launcher adds these after its own defaults, so this -Xmx beats the built-in 64m.
            .env("YOMI_HOST_OPTS", format!("-Xmx{heap_mb}m"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // Piped, not inherited: with no console of its own on Windows, the host's errors would go nowhere.
            .stderr(Stdio::piped())
            .spawn()?;
        let stderr = child.stderr.take().expect("piped stderr");
        std::thread::spawn(move || {
            // Bytes, since Java on Windows may not write UTF-8, and stopping early would leave the host blocked on a full pipe.
            let (mut r, mut line) = (BufReader::new(stderr), Vec::new());
            while r.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
                let text = String::from_utf8_lossy(&line);
                let trimmed = text.trim_end();
                if !trimmed.is_empty() {
                    tracing::warn!(target: "host", "{trimmed}");
                }
                line.clear();
            }
        });
        let stdout = child.stdout.take().expect("piped stdout");
        let stdin = child.stdin.take().expect("piped stdin");
        let pending: Pending = Arc::default();
        let watched: Watched = Arc::default();

        let reader_pending = pending.clone();
        let reader_watched = watched.clone();
        let (wv_tx, wv_rx) = futures::channel::mpsc::unbounded();
        std::thread::spawn(move || {
            read_stdout_loop(stdout, wv_tx, reader_pending.clone(), reader_watched);
            tracing::warn!(target: "host", "Extension host stopped. Anything it printed is above.");
            // The host died, so fail whatever's still waiting.
            for (_, tx) in reader_pending.lock().unwrap_or_else(|e| e.into_inner()).drain() {
                let _ = tx.send(Err(HostError::Failed("extension host exited".into())));
            }
        });

        Ok(Arc::new(Host {
            stdin: Mutex::new(stdin),
            webview_requests: Mutex::new(Some(wv_rx)),
            pending,
            watched,
            next_id: AtomicU64::new(1),
            child: Mutex::new(child),
            shutting_down: AtomicBool::new(false),
        }))
    }

    /// Sends a request and waits for its reply. Safe to call from several places at once.
    pub async fn call(&self, op: &str, mut params: Value) -> Reply {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        params["id"] = id.into();
        params["op"] = op.into();
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).insert(id, tx);
        let written = {
            let mut w = self.stdin.lock().unwrap_or_else(|e| e.into_inner());
            writeln!(w, "{params}").and_then(|_| w.flush())
        };
        if let Err(e) = written {
            self.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            return Err(HostError::Failed(format!("extension host is not running: {e}")));
        }
        rx.await.unwrap_or_else(|_| Err(HostError::Failed("extension host dropped the request".into())))
    }

    /// Send the token as the request's "progress" to get its download's percent in `slot`.
    pub fn watch(&self, slot: Arc<AtomicU8>) -> u64 {
        let token = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.watched.lock().unwrap_or_else(|e| e.into_inner()).insert(token, slot);
        token
    }

    pub fn unwatch(&self, token: u64) {
        self.watched.lock().unwrap_or_else(|e| e.into_inner()).remove(&token);
    }

    /// Only the first caller gets the stream.
    pub fn take_webview_requests(&self) -> Option<futures::channel::mpsc::UnboundedReceiver<Value>> {
        self.webview_requests.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    pub fn notify(&self, event: &Value) {
        let mut w = self.stdin.lock().unwrap_or_else(|e| e.into_inner());
        let _ = writeln!(w, "{event}").and_then(|_| w.flush());
    }

    pub async fn set_cookies(&self, url: &str, cookies: Vec<String>) -> Reply {
        self.call("setCookies", json!({ "url": url, "cookies": cookies })).await
    }

    pub async fn clear_cookies(&self) -> Reply {
        self.call("clearCookies", json!({})).await
    }

    pub async fn set_doh(&self, url: &str) -> Reply {
        self.call("setDoh", json!({ "url": url })).await
    }

    pub async fn set_data_saver(&self, enabled: bool, quality: u32, proxy: &str, allow_http: bool) -> Reply {
        self.call("setDataSaver", json!({ "enabled": enabled, "quality": quality, "proxy": proxy, "allowHttp": allow_http })).await
    }

    pub async fn set_mangadex_auth(&self, access_token: &str, expires_at: i64) -> Reply {
        self.call("setMangaDexAuth", json!({ "accessToken": access_token, "expiresAt": expires_at })).await
    }

    /// Sends `shutdown` so the JVM flushes cookies/prefs and exits cleanly; force-kills only after 3.5s
    /// (matching `Main.kt`'s 3.0s coroutine drain window).
    pub fn shutdown(&self) {
        if self.shutting_down.swap(true, Ordering::SeqCst) {
            return;
        }
        {
            let mut w = self.stdin.lock().unwrap_or_else(|e| e.into_inner());
            let _ = writeln!(w, "{{\"id\":0,\"op\":\"shutdown\"}}").and_then(|_| w.flush());
        }
        let mut child = self.child.lock().unwrap_or_else(|e| e.into_inner());
        for _ in 0..70 {
            if matches!(child.try_wait(), Ok(Some(_)) | Err(_)) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn read_stdout_loop<R: std::io::Read>(
    stdout: R,
    wv_tx: futures::channel::mpsc::UnboundedSender<Value>,
    reader_pending: Pending,
    reader_watched: Watched,
) {
    let mut r = BufReader::new(stdout);
    let mut buf = Vec::new();
    while r.read_until(b'\n', &mut buf).is_ok_and(|n| n > 0) {
        let line = String::from_utf8_lossy(&buf);
        if let Ok(msg) = serde_json::from_str::<Value>(&line) {
            if msg.get("wv").is_some_and(|v| !v.is_null()) {
                let _ = wv_tx.unbounded_send(msg);
            } else if let Some(token) = msg["progress"].as_u64() {
                if let Some(slot) = reader_watched.lock().unwrap_or_else(|e| e.into_inner()).get(&token) {
                    slot.store(msg["pct"].as_u64().unwrap_or(0).min(100) as u8, Ordering::Relaxed);
                }
            } else if let Some(id) = msg["id"].as_u64()
                && let Some(tx) = reader_pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id)
            {
                let _ = tx.send(parse_reply(msg));
            }
        }
        buf.clear();
    }
}

fn parse_reply(msg: Value) -> Reply {
    if let Some(c) = msg.get("challenge").filter(|v| !v.is_null()) {
        return Err(HostError::Challenge {
            url: c["url"].as_str().unwrap_or_default().into(),
            user_agent: c["userAgent"].as_str().unwrap_or_default().into(),
        });
    }
    match msg.get("error").filter(|v| !v.is_null()) {
        Some(e) => Err(HostError::Failed(e.as_str().unwrap_or("unknown host error").into())),
        None => Ok(msg["result"].clone()),
    }
}

/// Settings uses this to say when a change needs a restart.
pub static LAUNCH_HEAP_MB: std::sync::OnceLock<u32> = std::sync::OnceLock::new();

pub const HEAP_CHOICES_MB: [u32; 4] = [64, 128, 256, 512];

/// About 1/128 of the machine's memory, kept between 64 and 256 MB.
pub fn auto_heap_mb() -> u32 {
    static CACHED: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *CACHED.get_or_init(|| match sysinfo::System::new() {
        Ok(mut sys) => {
            sys.refresh_memory();
            heap_for(sys.total_memory())
        }
        Err(e) => {
            tracing::warn!(target: "host", "failed to query system memory: {e}");
            128
        }
    })
}

fn heap_for(total_bytes: u64) -> u32 {
    ((total_bytes / 128 / 1024 / 1024) as u32).clamp(64, 256)
}

#[cfg(test)]
#[test]
fn heap_scales_with_memory() {
    let gb = 1024 * 1024 * 1024;
    assert_eq!(heap_for(4 * gb), 64);
    assert_eq!(heap_for(16 * gb), 128);
    assert_eq!(heap_for(64 * gb), 256);
}

/// $NANO_HOST (debug/test builds only), then a `host` folder beside the app (a packaged build), then the dev build next to this crate.
pub fn host_bin() -> PathBuf {
    let name = if cfg!(windows) { "yomi-host.bat" } else { "yomi-host" };
    if let Some(p) = std::env::var_os("NANO_HOST") {
        if cfg!(debug_assertions) || cfg!(test) {
            return p.into();
        }
        crate::diag::record(1, "host", "Ignoring NANO_HOST override in release build.");
    }
    let packaged = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join("host/bin").join(name)));
    packaged.filter(|p| p.exists()).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../host/build/install/yomi-host/bin").join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_are_parsed() {
        assert_eq!(parse_reply(json!({"id":1,"result":[1,2]})).unwrap(), json!([1, 2]));
        assert_eq!(parse_reply(json!({"id":1,"result":true,"error":null,"challenge":null})).unwrap(), json!(true));
        assert!(matches!(parse_reply(json!({"id":1,"error":"boom"})), Err(HostError::Failed(e)) if e == "boom"));
        assert!(matches!(
            parse_reply(json!({"id":1,"error":"x","challenge":{"url":"https://a/","userAgent":"UA"}})),
            Err(HostError::Challenge { url, user_agent }) if url == "https://a/" && user_agent == "UA"
        ));
    }

    #[test]
    fn stdout_loop_survives_invalid_utf8_and_routes_following_reply() {
        let mut raw = Vec::new();
        raw.extend_from_slice(b"\xff\xfe garbage line\n");
        raw.extend_from_slice(b"{\"id\":7,\"result\":\"bad\xffbyte\"}\n");
        raw.extend_from_slice(b"{\"id\":8,\"result\":{\"ok\":true}}\n");

        let pending: Pending = Arc::default();
        let watched: Watched = Arc::default();
        let (tx7, rx7) = oneshot::channel();
        let (tx8, rx8) = oneshot::channel();
        pending.lock().unwrap().insert(7, tx7);
        pending.lock().unwrap().insert(8, tx8);
        let (wv_tx, _wv_rx) = futures::channel::mpsc::unbounded();

        read_stdout_loop(std::io::Cursor::new(raw), wv_tx, pending, watched);

        let r7 = futures::executor::block_on(rx7).unwrap().unwrap();
        assert_eq!(r7, json!("bad\u{fffd}byte"));
        let r8 = futures::executor::block_on(rx8).unwrap().unwrap();
        assert_eq!(r8, json!({"ok": true}));
    }

    #[test]
    fn round_trip_with_real_host() {
        let bin = host_bin();
        if !bin.exists() {
            tracing::info!(target: "host", "skipping: {} not built", bin.display());
            return;
        }
        let dir = std::env::temp_dir().join(format!("yomi-host-test-{}", std::process::id()));
        let host = Host::spawn(&bin, &dir, 64).unwrap();
        let ok = futures::executor::block_on(host.set_cookies("https://example.com/", vec!["a=1; Path=/".into()]));
        assert_eq!(ok.unwrap(), json!(true));
        let bad = futures::executor::block_on(host.call("nope", json!({})));
        assert!(matches!(bad, Err(HostError::Failed(e)) if e.contains("unknown op")));
        let _ = std::fs::remove_dir_all(dir);
    }
}
