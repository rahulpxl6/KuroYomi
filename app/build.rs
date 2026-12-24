use std::path::PathBuf;
use std::process::Command;

fn parse_version_quad(ver: &str) -> (u16, u16, u16, u16) {
    let mut parts = ver.split(['.', '-']).filter_map(|p| p.parse::<u16>().ok());
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let icon = manifest.join("..").join("packaging").join("nano.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-changed=Cargo.toml");

    let ver = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let (v0, v1, v2, v3) = parse_version_quad(&ver);

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc_path = out_dir.join("nano_icon.rc");

    let mut rc = String::new();
    if icon.is_file() {
        let icon_posix = icon.canonicalize().unwrap_or(icon).display().to_string();
        let icon_posix = icon_posix.strip_prefix(r"\\?\").unwrap_or(&icon_posix).replace('\\', "/");
        rc.push_str(&format!("1 ICON \"{icon_posix}\"\n"));
    }
    // VS_VERSION_INFO gives Task Manager, Explorer, and SmartScreen the real app name "NanoYomi+".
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
               VALUE \"CompanyName\", \"NanoYomi+\"\n\
               VALUE \"FileDescription\", \"NanoYomi+\"\n\
               VALUE \"FileVersion\", \"{ver}\"\n\
               VALUE \"InternalName\", \"NanoYomi+\"\n\
               VALUE \"LegalCopyright\", \"MPL-2.0\"\n\
               VALUE \"OriginalFilename\", \"nano-reader.exe\"\n\
               VALUE \"ProductName\", \"NanoYomi+\"\n\
               VALUE \"ProductVersion\", \"{ver}\"\n\
             END\n\
           END\n\
           BLOCK \"VarFileInfo\"\n\
           BEGIN\n\
             VALUE \"Translation\", 0x0409, 1200\n\
           END\n\
         END\n"
    ));

    if std::fs::write(&rc_path, rc).is_err() {
        return;
    }
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if env == "gnu" {
        let obj = out_dir.join("nano_icon.o");
        let ok = Command::new("windres")
            .args(["-O", "coff"])
            .arg(&rc_path)
            .arg("-o")
            .arg(&obj)
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            println!("cargo:rustc-link-arg-bins={}", obj.display());
        }
    } else if env == "msvc" {
        let res = out_dir.join("nano_icon.res");
        let ok = Command::new("rc")
            .args(["/nologo", "/fo"])
            .arg(&res)
            .arg(&rc_path)
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            println!("cargo:rustc-link-arg-bins={}", res.display());
        }
    }
}
