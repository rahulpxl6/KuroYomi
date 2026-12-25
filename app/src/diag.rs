//! In-memory ring-buffer session logger with configurable level and redacted diagnostic zip export.

use std::collections::VecDeque;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{LazyLock, Mutex};

const MAX_LINES: usize = 500;
const MAX_LINE_BYTES: usize = 2048;
static LEVEL: AtomicU8 = AtomicU8::new(2); // 0=error, 1=warn, 2=info, 3=debug
static LOGS: LazyLock<Mutex<VecDeque<String>>> = LazyLock::new(|| Mutex::new(VecDeque::with_capacity(128)));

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
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())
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
}
