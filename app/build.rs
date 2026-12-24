use std::path::PathBuf;
use std::process::Command;

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let icon = manifest.join("..").join("packaging").join("nano.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    if !icon.is_file() {
        return;
    }
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc_path = out_dir.join("nano_icon.rc");
    let icon_posix = icon.canonicalize().unwrap_or(icon).display().to_string();
    let icon_posix = icon_posix.strip_prefix(r"\\?\").unwrap_or(&icon_posix).replace('\\', "/");
    if std::fs::write(&rc_path, format!("1 ICON \"{icon_posix}\"\n")).is_err() {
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
