//! In-memory ring-buffer session logger with configurable level and redacted diagnostic zip export.

use std::collections::VecDeque;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{LazyLock, Mutex};

const MAX_LINES: usize = 500;
static LEVEL: AtomicU8 = AtomicU8::new(2); // 0=error, 1=warn, 2=info, 3=debug
static LOGS: LazyLock<Mutex<VecDeque<String>>> = LazyLock::new(|| Mutex::new(VecDeque::with_capacity(128)));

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
    if level > LEVEL.load(Ordering::Relaxed) {
        return;
    }
    let lvl = match level {
        0 => "ERROR",
        1 => "WARN",
        2 => "INFO",
        _ => "DEBUG",
    };
    let safe = crate::webdav::redact_sensitive(msg);
    let ts = crate::store::now_ms() / 1000;
    let line = format!("[{ts}] {lvl} {tag}: {safe}");
    if let Ok(mut buf) = LOGS.lock() {
        if buf.len() >= MAX_LINES {
            buf.pop_front();
        }
        buf.push_back(line);
    }
}

pub fn snapshot_text() -> String {
    LOGS.lock()
        .map(|b| b.iter().cloned().collect::<Vec<_>>().join("\n"))
        .unwrap_or_default()
}

/// Writes a redacted diagnostic zip (`system.json`, `settings-redacted.json`, `session.log`).
pub fn export_bundle(path: &Path, system_json: &str, settings_json: &str) -> Result<(), String> {
    let f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipWriter::new(f);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("system.json", opts).map_err(|e| e.to_string())?;
    zip.write_all(crate::webdav::redact_sensitive(system_json).as_bytes()).map_err(|e| e.to_string())?;
    zip.start_file("settings-redacted.json", opts).map_err(|e| e.to_string())?;
    zip.write_all(crate::webdav::redact_sensitive(settings_json).as_bytes()).map_err(|e| e.to_string())?;
    zip.start_file("session.log", opts).map_err(|e| e.to_string())?;
    let log_text = snapshot_text();
    zip.write_all(log_text.as_bytes()).map_err(|e| e.to_string())?;
    zip.finish().map(drop).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_redacted_logs_and_exports_zip_bundle() {
        set_level("debug");
        record(2, "test", "Authorization: Bearer super_secret_token");
        let text = snapshot_text();
        assert!(!text.contains("super_secret_token"));
        let p = std::env::temp_dir().join(format!("nano-diag-{}.zip", std::process::id()));
        let _ = std::fs::remove_file(&p);
        export_bundle(&p, r#"{"os":"windows"}"#, r#"{"theme":"nano"}"#).unwrap();
        let z = zip::ZipArchive::new(std::fs::File::open(&p).unwrap()).unwrap();
        assert_eq!(z.len(), 3);
        let _ = std::fs::remove_file(&p);
    }
}
