use std::path::PathBuf;
use std::process::Command;

fn resolve_version(kuroyomi: Option<&str>, nano: Option<&str>, pkg: Option<&str>) -> String {
    for candidate in [kuroyomi, nano, pkg] {
        if let Some(v) = candidate.map(str::trim).filter(|s| !s.is_empty()) {
            return v.to_owned();
        }
    }
    "0.0.0".into()
}

fn parse_version_quad(ver: &str) -> (u16, u16, u16, u16) {
    let core = ver.trim();
    let core = core.strip_prefix(['v', 'V']).unwrap_or(core);
    let core = core.split('+').next().unwrap_or(core);
    let mut parts = core.split(['.', '-']).filter_map(|p| p.parse::<u16>().ok());
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn escape_rc_string(s: &str, msvc: bool) -> String {
    let cleaned: String = s.chars().filter(|c| !matches!(c, '\r' | '\n' | '\0')).collect();
    if msvc {
        cleaned.replace('"', "\"\"")
    } else {
        cleaned.replace('\\', "\\\\").replace('"', "\\\"")
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=KUROYOMI_VERSION");
    println!("cargo:rerun-if-env-changed=NANO_VERSION");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest = match std::env::var("CARGO_MANIFEST_DIR") {
        Ok(dir) => PathBuf::from(dir),
        Err(e) => {
            println!("cargo:warning=build.rs missing CARGO_MANIFEST_DIR: {e}");
            return;
        }
    };
    let icon = manifest.join("..").join("packaging").join("kuro.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-changed=Cargo.toml");

    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let is_msvc = env == "msvc";

    let kuro_ver = std::env::var("KUROYOMI_VERSION").ok();
    let nano_ver = std::env::var("NANO_VERSION").ok();
    let pkg_ver = std::env::var("CARGO_PKG_VERSION").ok();
    let ver = resolve_version(kuro_ver.as_deref(), nano_ver.as_deref(), pkg_ver.as_deref());
    let (v0, v1, v2, v3) = parse_version_quad(&ver);
    let ver_escaped = escape_rc_string(&ver, is_msvc);

    let out_dir = match std::env::var("OUT_DIR") {
        Ok(dir) => PathBuf::from(dir),
        Err(e) => {
            println!("cargo:warning=build.rs missing OUT_DIR: {e}");
            return;
        }
    };
    let rc_path = out_dir.join("kuro_icon.rc");

    let mut rc = String::new();
    if icon.is_file() {
        let icon_posix = icon.canonicalize().unwrap_or(icon).display().to_string();
        let icon_posix = icon_posix.strip_prefix(r"\\?\").unwrap_or(&icon_posix).replace('\\', "/");
        let icon_escaped = escape_rc_string(&icon_posix, is_msvc);
        rc.push_str(&format!("1 ICON \"{icon_escaped}\"\n"));
    } else {
        println!(
            "cargo:warning=Windows icon not found at {} — binary will build without embedded icon",
            icon.display()
        );
    }
    // VS_VERSION_INFO gives Task Manager, Explorer, and SmartScreen the real app name "KuroYomi".
    rc.push_str(&format!(
        "1 VERSIONINFO\n\
         FILEVERSION {v0},{v1},{v2},{v3}\n\
         PRODUCTVERSION {v0},{v1},{v2},{v3}\n\
         FILEFLAGSMASK 0x3fL\n\
         FILEFLAGS 0x0L\n\
         FILEOS 0x40004L\n\
         FILETYPE 0x1L\n\
         FILESUBTYPE 0x0L\n\
         BEGIN\n\
           BLOCK \"StringFileInfo\"\n\
           BEGIN\n\
             BLOCK \"040904B0\"\n\
             BEGIN\n\
               VALUE \"CompanyName\", \"KuroYomi\"\n\
               VALUE \"FileDescription\", \"KuroYomi\"\n\
               VALUE \"FileVersion\", \"{ver_escaped}\"\n\
               VALUE \"InternalName\", \"KuroYomi\"\n\
               VALUE \"LegalCopyright\", \"MPL-2.0\"\n\
               VALUE \"OriginalFilename\", \"kuroyomi.exe\"\n\
               VALUE \"ProductName\", \"KuroYomi\"\n\
               VALUE \"ProductVersion\", \"{ver_escaped}\"\n\
             END\n\
           END\n\
           BLOCK \"VarFileInfo\"\n\
           BEGIN\n\
             VALUE \"Translation\", 0x0409, 1200\n\
           END\n\
         END\n"
    ));

    if let Err(e) = std::fs::write(&rc_path, rc) {
        println!(
            "cargo:warning=Failed to write Windows resource script {}: {e}",
            rc_path.display()
        );
        return;
    }
    if env == "gnu" {
        let obj = out_dir.join("kuro_icon.o");
        match Command::new("windres")
            .args(["-O", "coff"])
            .arg(&rc_path)
            .arg("-o")
            .arg(&obj)
            .status()
        {
            Ok(s) if s.success() => println!("cargo:rustc-link-arg-bins={}", obj.display()),
            Ok(s) => println!("cargo:warning=windres exited with {s}; kuroyomi.exe will lack icon/VERSIONINFO"),
            Err(e) => println!("cargo:warning=Failed to run windres: {e}; kuroyomi.exe will lack icon/VERSIONINFO"),
        }
    } else if is_msvc {
        let res = out_dir.join("kuro_icon.res");
        match Command::new("rc")
            .args(["/nologo", "/fo"])
            .arg(&res)
            .arg(&rc_path)
            .status()
        {
            Ok(s) if s.success() => println!("cargo:rustc-link-arg-bins={}", res.display()),
            Ok(s) => println!("cargo:warning=rc.exe exited with {s}; kuroyomi.exe will lack icon/VERSIONINFO"),
            Err(e) => println!("cargo:warning=Failed to run rc.exe: {e}; kuroyomi.exe will lack icon/VERSIONINFO"),
        }
    } else {
        println!("cargo:warning=Unsupported Windows CARGO_CFG_TARGET_ENV={env:?}; skipping icon/VERSIONINFO");
    }
}
