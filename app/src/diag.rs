//! Redacted ring-buffer + rotating file logger wired to `tracing`, plus panic hook & fatal error dialogs.

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{LazyLock, Mutex};

const MAX_LINES: usize = 500;
const MAX_LINE_BYTES: usize = 2048;
const MAX_LOG_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_LOG_BACKUPS: usize = 2;

static LEVEL: AtomicU8 = AtomicU8::new(2); // 0=error, 1=warn, 2=info, 3=debug
static LOGS: LazyLock<Mutex<VecDeque<String>>> = LazyLock::new(|| Mutex::new(VecDeque::with_capacity(128)));
static LOG_DIR: LazyLock<Mutex<Option<PathBuf>>> = LazyLock::new(|| Mutex::new(None));
static LOG_SINK: LazyLock<Mutex<Option<RotatingSink>>> = LazyLock::new(|| Mutex::new(None));

struct RotatingSink {
    dir: PathBuf,
    size: u64,
    file: File,
}

impl RotatingSink {
    fn open(dir: PathBuf) -> std::io::Result<Self> {
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("kuroyomi.log");
        let size = std::fs::metadata(&path).map_or(0, |m| m.len());
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        Ok(Self { dir, size, file })
    }

    fn rotate(&mut self) -> std::io::Result<()> {
        let _ = self.file.flush();
        for idx in (1..=MAX_LOG_BACKUPS).rev() {
            let dst = self.dir.join(format!("kuroyomi.log.{idx}"));
            let src = if idx == 1 {
                self.dir.join("kuroyomi.log")
            } else {
                self.dir.join(format!("kuroyomi.log.{}", idx - 1))
            };
            if src.exists() {
                let _ = std::fs::remove_file(&dst);
                let _ = crate::fs_util::rename_retry(&src, &dst);
            }
        }
        let path = self.dir.join("kuroyomi.log");
        self.file = OpenOptions::new().create(true).truncate(true).write(true).open(&path)?;
        self.size = 0;
        Ok(())
    }

    fn write_line(&mut self, line: &str) {
        let bytes = line.as_bytes();
        let need = bytes.len() as u64 + 1;
        if self.size > 0 && self.size.saturating_add(need) > MAX_LOG_FILE_BYTES {
            let _ = self.rotate();
        }
        if self.file.write_all(bytes).is_ok() && self.file.write_all(b"\n").is_ok() {
            self.size = self.size.saturating_add(need);
            let _ = self.file.flush();
        }
    }
}

struct MessageVisitor {
    message: String,
    fields: Vec<String>,
}

impl MessageVisitor {
    fn new() -> Self {
        Self { message: String::new(), fields: Vec::new() }
    }

    fn finish(self) -> String {
        if self.fields.is_empty() {
            self.message
        } else if self.message.is_empty() {
            self.fields.join(" ")
        } else {
            format!("{} {}", self.message, self.fields.join(" "))
        }
    }
}

impl tracing::field::Visit for MessageVisitor {
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        if field.name() == "message" {
            self.message = value.to_owned();
        } else {
            self.fields.push(format!("{}={value}", field.name()));
        }
    }

    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.message = format!("{value:?}");
        } else {
            self.fields.push(format!("{}={value:?}", field.name()));
        }
    }
}

struct KuroSubscriber;

impl tracing::Subscriber for KuroSubscriber {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        tracing_level_to_u8(*metadata.level()) <= LEVEL.load(Ordering::Relaxed)
    }

    fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let meta = event.metadata();
        let lvl = tracing_level_to_u8(*meta.level());
        if lvl > LEVEL.load(Ordering::Relaxed) {
            return;
        }
        let mut vis = MessageVisitor::new();
        event.record(&mut vis);
        let target = meta.target().strip_prefix("kuroyomi::").unwrap_or(meta.target());
        record(lvl, target, &vis.finish());
    }

    fn enter(&self, _span: &tracing::span::Id) {}

    fn exit(&self, _span: &tracing::span::Id) {}
}

fn tracing_level_to_u8(level: tracing::Level) -> u8 {
    match level {
        tracing::Level::ERROR => 0,
        tracing::Level::WARN => 1,
        tracing::Level::INFO => 2,
        tracing::Level::DEBUG | tracing::Level::TRACE => 3,
    }
}

/// Initializes the rotating file logger under `log_dir`, flushes any pre-init lines, and installs the global `tracing` subscriber.
pub fn init_logging(log_dir: &Path) {
    if let Ok(mut d) = LOG_DIR.lock() {
        *d = Some(log_dir.to_path_buf());
    }
    if let Ok(mut sink) = RotatingSink::open(log_dir.to_path_buf()) {
        if let Ok(buf) = LOGS.lock() {
            for line in buf.iter() {
                sink.write_line(line);
            }
        }
        if let Ok(mut slot) = LOG_SINK.lock() {
            *slot = Some(sink);
        }
    }
    let _ = tracing::subscriber::set_global_default(KuroSubscriber);
}

/// Installs a global panic hook that writes a redacted crash report and shows a native error dialog.
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        thread_local! {
            static IN_THREAD_PANIC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        }
        let reentrant = IN_THREAD_PANIC.with(|f| {
            let prev = f.get();
            f.set(true);
            prev
        });
        if reentrant {
            return;
        }
        let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_owned()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "unknown panic payload".to_owned()
        };
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown location".to_owned());
        let bt = std::backtrace::Backtrace::force_capture();
        let ts = format_iso_utc(crate::store::now_ms());
        let raw = format!("KuroYomi crash report ({ts})\nLocation: {loc}\nError: {payload}\n\nBacktrace:\n{bt}\n");
        let redacted = crate::webdav::redact_sensitive(&raw);
        record_nonblocking(0, "panic", &format!("{loc}: {payload}"));
        let crash_path = write_crash_file(&redacted);
        let dialog_msg = match crash_path {
            Some(p) => format!("KuroYomi ran into a fatal error and has to close.\n\n{payload}\n({loc})\n\nCrash report saved to:\n{}", p.display()),
            None => format!("KuroYomi ran into a fatal error and has to close.\n\n{payload}\n({loc})"),
        };
        show_error_dialog("KuroYomi crashed", &dialog_msg);
        IN_THREAD_PANIC.with(|f| f.set(false));
    }));
}

pub fn write_crash_file(body: &str) -> Option<PathBuf> {
    let dir = LOG_DIR
        .try_lock()
        .ok()
        .and_then(|d| d.clone())
        .unwrap_or_else(std::env::temp_dir);
    let _ = std::fs::create_dir_all(&dir);
    let stamp = format_iso_utc(crate::store::now_ms()).replace([':', '-'], "");
    let path = dir.join(format!("crash-{stamp}-{}.txt", std::process::id()));
    let mut f = File::create(&path).ok()?;
    f.write_all(body.as_bytes()).ok()?;
    let _ = f.sync_all();
    Some(path)
}

/// Shows a native fatal error dialog on Windows (`windows_subsystem = "windows"` hides stderr).
pub fn show_error_dialog(title: &str, msg: &str) {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        use windows::core::PCWSTR;
        let w_title: Vec<u16> = OsStr::new(title).encode_wide().chain(std::iter::once(0)).collect();
        let w_msg: Vec<u16> = OsStr::new(msg).encode_wide().chain(std::iter::once(0)).collect();
        unsafe {
            MessageBoxW(None, PCWSTR(w_msg.as_ptr()), PCWSTR(w_title.as_ptr()), MB_OK | MB_ICONERROR);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = writeln!(std::io::stderr(), "{title}: {msg}");
    }
}

fn format_iso_utc(ms: i64) -> String {
    let total_secs = ms.div_euclid(1000);
    let days = total_secs.div_euclid(86_400);
    let sod = total_secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", sod / 3600, (sod % 3600) / 60, sod % 60)
}

fn cap_line(s: &str) -> String {
    if s.len() <= MAX_LINE_BYTES {
        return s.to_owned();
    }
    let mut end = MAX_LINE_BYTES;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…[truncated]", &s[..end])
}

pub const LEVELS: [(&str, &str); 4] = [
    ("error", "Error"),
    ("warn", "Warn"),
    ("info", "Info"),
    ("debug", "Debug"),
];

pub fn set_level(pref: &str) {
    let n = match pref {
        "error" => 0,
        "warn" => 1,
        "debug" => 3,
        _ => 2,
    };
    LEVEL.store(n, Ordering::Relaxed);
}

pub fn record(level: u8, tag: &str, msg: &str) {
    record_inner(level, tag, msg, false);
}

fn record_nonblocking(level: u8, tag: &str, msg: &str) {
    record_inner(level, tag, msg, true);
}

fn record_inner(level: u8, tag: &str, msg: &str, nonblocking: bool) {
    if level > LEVEL.load(Ordering::Relaxed) {
        return;
    }
    let lvl = match level {
        0 => "ERROR",
        1 => "WARN",
        2 => "INFO",
        _ => "DEBUG",
    };
    let safe = crate::webdav::redact_sensitive(&cap_line(msg));
    let ts = format_iso_utc(crate::store::now_ms());
    let line = format!("[{ts}] {lvl} {tag}: {safe}");
    if nonblocking {
        if let Ok(mut buf) = LOGS.try_lock() {
            if buf.len() >= MAX_LINES {
                buf.pop_front();
            }
            buf.push_back(line.clone());
        }
        if let Ok(mut sink) = LOG_SINK.try_lock()
            && let Some(s) = sink.as_mut()
        {
            s.write_line(&line);
        }
        return;
    }
    if let Ok(mut buf) = LOGS.lock() {
        if buf.len() >= MAX_LINES {
            buf.pop_front();
        }
        buf.push_back(line.clone());
    }
    if let Ok(mut sink) = LOG_SINK.lock()
        && let Some(s) = sink.as_mut()
    {
        s.write_line(&line);
    }
}

pub fn snapshot_text() -> String {
    LOGS.lock()
        .map(|b| b.iter().cloned().collect::<Vec<_>>().join("\n"))
        .unwrap_or_default()
}

/// Writes a redacted diagnostic zip atomically (`system.json`, `settings-redacted.json`, `session.log`).
pub fn export_bundle(path: &Path, system_json: &str, settings_json: &str) -> Result<(), String> {
    let tmp = path.with_extension(format!("zip.{}.{}.tmp", std::process::id(), crate::store::now_ms()));
    let result = (|| -> Result<(), String> {
        let f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("system.json", opts).map_err(|e| e.to_string())?;
        zip.write_all(crate::webdav::redact_sensitive(system_json).as_bytes()).map_err(|e| e.to_string())?;
        zip.start_file("settings-redacted.json", opts).map_err(|e| e.to_string())?;
        zip.write_all(crate::webdav::redact_sensitive(settings_json).as_bytes()).map_err(|e| e.to_string())?;
        zip.start_file("session.log", opts).map_err(|e| e.to_string())?;
        // Re-redact on export in case lines were recorded before stricter rules or contain multi-part secrets.
        let log_text = crate::webdav::redact_sensitive(&snapshot_text());
        zip.write_all(log_text.as_bytes()).map_err(|e| e.to_string())?;
        let file = zip.finish().map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        crate::fs_util::rename_retry(&tmp, path).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn records_redacted_logs_and_exports_zip_bundle() {
        assert_eq!(format_iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_iso_utc(1_766_684_772_000), "2025-12-25T17:46:12Z");
        set_level("debug");
        let long_msg = format!("https://u:p@h.example/?token=tok_xyz {}", "a".repeat(3000));
        record(2, "test", &long_msg);
        record(2, "test", "Authorization: Bearer super_secret_token");
        // Inject a raw unredacted line to prove export re-redacts it.
        LOGS.lock().unwrap().push_back("[2026-01-01T00:00:00Z] INFO raw: https://x.test/?api_key=raw_key_leak".into());
        let text = snapshot_text();
        assert!(!text.contains("super_secret_token"));
        assert!(!text.contains("tok_xyz"));
        assert!(text.contains("…[truncated]"));
        let p = std::env::temp_dir().join(format!("kuro-diag-{}.zip", std::process::id()));
        let _ = std::fs::remove_file(&p);
        export_bundle(&p, r#"{"os":"windows"}"#, r#"{"theme":"kuro","access_token":"s1"}"#).unwrap();
        let mut z = zip::ZipArchive::new(std::fs::File::open(&p).unwrap()).unwrap();
        assert_eq!(z.len(), 3);
        let mut log_in_zip = String::new();
        z.by_name("session.log").unwrap().read_to_string(&mut log_in_zip).unwrap();
        assert!(!log_in_zip.contains("raw_key_leak"));
        let mut settings_in_zip = String::new();
        z.by_name("settings-redacted.json").unwrap().read_to_string(&mut settings_in_zip).unwrap();
        assert!(!settings_in_zip.contains("s1"));
        drop(z);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn rotating_sink_rotates_and_tracing_captures_events() {
        let dir = std::env::temp_dir().join(format!("kuro-log-rot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut sink = RotatingSink::open(dir.clone()).unwrap();
        let chunk = "x".repeat(64 * 1024);
        for _ in 0..40 {
            sink.write_line(&chunk);
        }
        assert!(dir.join("kuroyomi.log").exists());
        assert!(dir.join("kuroyomi.log.1").exists());
        drop(sink);
        let _ = std::fs::remove_dir_all(&dir);

        let _ = tracing::subscriber::set_global_default(KuroSubscriber);
        set_level("debug");
        tracing::warn!(target: "diag_test", "Bearer trace_secret_99");
        let text = snapshot_text();
        assert!(text.contains("diag_test"));
        assert!(!text.contains("trace_secret_99"));
    }
}
