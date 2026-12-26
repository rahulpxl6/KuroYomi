//! Consistent atomic SQLite snapshot backups (`VACUUM INTO` + `PRAGMA quick_check`).

use super::Res;
use rusqlite::{Connection, params};
use std::path::Path;
use std::time::Duration;

/// Copies the library to `to` as a consistent snapshot, atomically replacing the last one only once the new one checks out.
pub fn backup(from: &Path, to: &Path) -> Res<()> {
    if !from.is_file() {
        return Err(format!("backup source does not exist: {}", from.display()).into());
    }
    let tmp = to.with_extension("bak.new");
    let _ = std::fs::remove_file(&tmp);
    let result = (|| -> Res<()> {
        let src = Connection::open_with_flags(from, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        src.busy_timeout(Duration::from_millis(5000))?;
        src.execute("VACUUM INTO ?1", params![tmp.to_string_lossy()])?;
        drop(src);
        let check = Connection::open(&tmp)?;
        let verdict: String = check.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        drop(check);
        if verdict != "ok" {
            return Err(format!("the copy failed its check: {verdict}").into());
        }
        // Rename replaces `to` atomically without deleting the last good backup first.
        crate::fs_util::rename_retry(&tmp, to)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}
