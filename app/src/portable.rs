//! A portable copy ships with portable.txt and keeps what it saves in a data folder beside the app.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The folder a portable copy lives in, or None for an installed one
pub fn root() -> Option<&'static Path> {
    static ROOT: OnceLock<Option<PathBuf>> = OnceLock::new();
    ROOT.get_or_init(|| root_of(&std::env::current_exe().ok()?)).as_deref()
}

pub fn data() -> Option<PathBuf> {
    Some(root()?.join("data"))
}

fn root_of(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    // A macOS bundle keeps the marker in Resources, and its data goes beside the .app so the signature stays valid
    if dir.ends_with("Contents/MacOS") {
        let contents = dir.parent()?;
        return contents.join("Resources/portable.txt").is_file().then(|| contents.parent()?.parent().map(Path::to_path_buf))?;
    }
    dir.join("portable.txt").is_file().then(|| dir.to_path_buf())
}

/// A folder inside a portable copy is saved relative to it, so it still works after the drive moves
pub fn stored(path: &Path) -> String {
    stored_in(root(), path)
}

fn strip_verbatim_prefix(p: &Path) -> std::borrow::Cow<'_, Path> {
    let raw = p.as_os_str().to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        std::borrow::Cow::Owned(PathBuf::from(format!(r"\\{rest}")))
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        std::borrow::Cow::Owned(PathBuf::from(rest))
    } else {
        std::borrow::Cow::Borrowed(p)
    }
}

fn is_windows_drive_relative(s: &str) -> bool {
    let b = s.as_bytes();
    // `C:foo` (drive letter + colon, not followed by `\` or `/`), `\foo` (not UNC `\\`), or `/foo` (not `//`).
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && !matches!(b.get(2), Some(b'\\' | b'/')))
        || (b.first() == Some(&b'\\') && b.get(1) != Some(&b'\\'))
        || (b.first() == Some(&b'/') && b.get(1) != Some(&b'/'))
}

fn strip_prefix_portable(path: &Path, root: &Path) -> Option<Vec<String>> {
    use std::path::Component;
    let p_norm = strip_verbatim_prefix(path);
    let r_norm = strip_verbatim_prefix(root);
    let mut p_it = p_norm.components();
    for rc in r_norm.components() {
        let pc = p_it.next()?;
        let matched = match (pc, rc) {
            (Component::Prefix(a), Component::Prefix(b)) => a.as_os_str().to_string_lossy().eq_ignore_ascii_case(&b.as_os_str().to_string_lossy()),
            (Component::RootDir, Component::RootDir) | (Component::CurDir, Component::CurDir) | (Component::ParentDir, Component::ParentDir) => true,
            (Component::Normal(a), Component::Normal(b)) if cfg!(windows) => a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()),
            (Component::Normal(a), Component::Normal(b)) => a == b,
            _ => false,
        };
        if !matched {
            return None;
        }
    }
    Some(p_it.map(|c| c.as_os_str().to_string_lossy().into_owned()).collect())
}

fn stored_in(root: Option<&Path>, path: &Path) -> String {
    match root.and_then(|r| strip_prefix_portable(path, r)) {
        Some(rest) if rest.is_empty() => ".".into(),
        // Forward slashes work everywhere, so the data folder can move between systems
        Some(rest) => rest.join("/"),
        None => path.display().to_string(),
    }
}

/// Turns a saved folder back into a path. Empty, drive-relative (`C:foo`), and root-relative (`\foo`) paths resolve safely.
pub fn resolve(saved: &str) -> PathBuf {
    resolve_in(root(), saved)
}

fn resolve_in(root: Option<&Path>, saved: &str) -> PathBuf {
    let trimmed = saved.trim();
    if trimmed.is_empty() {
        return PathBuf::new();
    }
    if cfg!(windows) && is_windows_drive_relative(trimmed) {
        return PathBuf::new();
    }
    let p = Path::new(trimmed);
    if p.is_absolute() {
        return p.to_path_buf();
    }
    root.map_or_else(|| p.to_path_buf(), |r| r.join(p))
}

fn looks_like_temp_dir(path: &Path) -> bool {
    if strip_prefix_portable(path, &std::env::temp_dir()).is_some() {
        return true;
    }
    let norm = strip_verbatim_prefix(path).to_string_lossy().to_ascii_lowercase().replace('\\', "/");
    let trimmed = norm.trim_end_matches('/');
    trimmed.ends_with("/appdata/local/temp")
        || trimmed.contains("/appdata/local/temp/")
        || trimmed.ends_with("/windows/temp")
        || trimmed.contains("/windows/temp/")
        || trimmed == "/tmp"
        || trimmed.starts_with("/tmp/")
}

fn is_dir_writable(dir: &Path) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(format!(".kuroyomi-write-check-{}", std::process::id()));
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// Guards against read-only translocation (macOS) and temp/read-only extraction folders (Windows).
pub fn check() {
    if cfg!(target_os = "macos") && root().is_some_and(|r| r.to_string_lossy().contains("/AppTranslocation/")) {
        let alert = r#"display alert "KuroYomi can't save here yet" message "macOS is running this download from a temporary copy. In Terminal, type xattr -cr followed by a space, drag the KuroYomi folder onto the window, press Return, then open KuroYomi again.""#;
        tracing::warn!(target: "portable", "running from a translocated copy");
        let _ = std::process::Command::new("osascript").args(["-e", alert]).status();
        std::process::exit(1);
    }
    #[cfg(windows)]
    if let Some(r) = root() {
        if looks_like_temp_dir(r) {
            crate::diag::show_error_dialog(
                "KuroYomi portable location warning",
                &format!(
                    "KuroYomi appears to be running from a temporary folder:\n{}\n\nWindows may delete this folder later. Extract the full zip into a permanent folder (for example, C:\\Apps\\KuroYomi) to keep your library safe.",
                    r.display()
                ),
            );
        }
        let data_dir = r.join("data");
        if !is_dir_writable(&data_dir) {
            crate::diag::show_error_dialog(
                "KuroYomi portable folder is read-only",
                &format!(
                    "KuroYomi cannot write to:\n{}\n\nMove the portable folder somewhere you can write to (not Program Files or inside a zip file) and try again.",
                    data_dir.display()
                ),
            );
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marker_decides_where_a_copy_keeps_its_data() {
        let dir = std::env::temp_dir().join(format!("nano-portable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let bundle = dir.join("KuroYomi.app/Contents");
        std::fs::create_dir_all(bundle.join("Resources")).unwrap();
        let (plain, bundled) = (dir.join("kuroyomi"), bundle.join("MacOS/kuroyomi"));
        assert_eq!((root_of(&plain), root_of(&bundled)), (None, None));
        std::fs::write(dir.join("portable.txt"), "").unwrap();
        std::fs::write(bundle.join("Resources/portable.txt"), "").unwrap();
        assert_eq!((root_of(&plain), root_of(&bundled)), (Some(dir.clone()), Some(dir.clone())));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn folders_inside_the_copy_are_saved_relative_to_it() {
        let root = Path::new("/drive/Nano");
        assert_eq!(stored_in(Some(root), &root.join("data").join("manga")), "data/manga");
        assert_eq!(stored_in(Some(root), root), ".");
        assert_eq!(stored_in(Some(root), Path::new("/home/me/manga")), "/home/me/manga");
        assert_eq!(stored_in(None, &root.join("manga")), root.join("manga").display().to_string());
        assert_eq!(Path::new("/other/Nano").join("data/manga"), Path::new("/other/Nano/data/manga"));
    }

    #[test]
    fn windows_verbatim_case_and_relative_drive_paths_behave_safely() {
        assert_eq!(resolve_in(Some(Path::new("/drive/Kuro")), ""), PathBuf::new());
        assert_eq!(resolve_in(Some(Path::new("/drive/Kuro")), "data/manga"), PathBuf::from("/drive/Kuro").join("data/manga"));
        assert!(is_windows_drive_relative("C:foo"));
        assert!(is_windows_drive_relative(r"\foo"));
        assert!(is_windows_drive_relative("/foo"));
        assert!(!is_windows_drive_relative(r"C:\foo"));
        assert!(!is_windows_drive_relative(r"\\server\share"));
        #[cfg(windows)]
        {
            let r = Path::new(r"C:\Apps\KuroYomi");
            let p = Path::new(r"\\?\c:\apps\kuroyomi\data\manga");
            assert_eq!(stored_in(Some(r), p), "data/manga");
            assert_eq!(resolve_in(Some(r), "C:foo"), PathBuf::new());
            assert_eq!(resolve_in(Some(r), r"\foo"), PathBuf::new());
            assert_eq!(resolve_in(Some(r), "/foo"), PathBuf::new());
        }
        assert!(looks_like_temp_dir(Path::new(r"C:\Users\me\AppData\Local\Temp\extract\KuroYomi")));
        assert!(looks_like_temp_dir(Path::new(r"C:\Users\me\AppData\Local\Temp")));
        assert!(looks_like_temp_dir(&std::env::temp_dir().join("extract")));
        assert!(!looks_like_temp_dir(Path::new(r"C:\Apps\KuroYomi")));
    }
}
