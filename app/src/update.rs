//! Looks for a newer Nano release on GitHub and shows a banner linking to it.

use crate::store::{Store, now_ms};
use crate::{fonts, pill, theme, titlebar, u};
use gpui::{
    AnyElement, App, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, Window, div, px, rgb,
};
use semver::Version;
use serde::Deserialize;
use std::time::Duration;

const LATEST: &str = "https://api.github.com/repos/rahulpxl6/NanoYomi/releases/latest";
const RELEASES: &str = "https://github.com/rahulpxl6/NanoYomi/";
const EVERY_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Clone)]
pub struct Update {
    pub version: String,
    pub url: String,
    pub asset_url: Option<String>,
    pub asset_name: Option<String>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    #[serde(default)]
    browser_download_url: String,
}

/// Only release builds know their version, so local builds never check.
pub fn current() -> Option<Version> {
    option_env!("NANO_VERSION").and_then(parse)
}

fn parse(tag: &str) -> Option<Version> {
    Version::parse(tag.trim().trim_start_matches('v')).ok()
}

/// Matches the file names the release workflow uploads.
fn platform() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "macos-arm64",
        ("macos", _) => "macos-x64",
        ("windows", "aarch64") => "windows-arm64",
        ("windows", _) => "windows-x64",
        (_, "aarch64") => "linux-arm64",
        _ => "linux-x64",
    }
}

/// The release, when it's newer than this build and already has a download for this machine.
fn newer(release: &Release, current: &Version, platform: &str) -> Option<Update> {
    let latest = parse(&release.tag_name)?;
    let prefixes = [format!("nano-{platform}."), format!("nanoyomi-plus-{platform}."), format!("nanoyomi-{platform}.")];
    let asset = release.assets.iter().find(|a| prefixes.iter().any(|p| a.name.starts_with(p)))?;
    (latest > *current && release.html_url.starts_with(RELEASES)).then(|| Update {
        version: latest.to_string(),
        url: release.html_url.clone(),
        asset_url: (!asset.browser_download_url.is_empty()).then(|| asset.browser_download_url.clone()),
        asset_name: Some(asset.name.clone()),
    })
}

/// Downloads a Windows release zip/exe, verifies optional SHA-256 checksum, and stages a safe swap script.
pub fn install_update(update: &Update) -> Result<String, String> {
    let asset_url = update.asset_url.as_deref().ok_or("No direct download URL attached to this release.")?;
    let name = update.asset_name.as_deref().unwrap_or("update.zip");
    if !asset_url.starts_with("https://github.com/rahulpxl6/NanoYomi/") {
        return Err("Refusing to download update outside rahulpxl6/NanoYomi releases.".into());
    }
    let stage = std::env::temp_dir().join(format!("nanoyomi-update-{}", update.version));
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(120))).build());
    let ua = crate::custom_user_agent().unwrap_or_else(|| "nanoyomi-plus".into());
    let mut res = agent.get(asset_url).header("User-Agent", &ua).call().map_err(|e| e.to_string())?;
    let bytes = res.body_mut().with_config().limit(256 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())?;
    let file_path = stage.join(name);
    std::fs::write(&file_path, &bytes).map_err(|e| e.to_string())?;

    // Best-effort SHA-256 verification when `<asset>.sha256` exists.
    let sha_url = format!("{asset_url}.sha256");
    if let Ok(mut sr) = agent.get(&sha_url).header("User-Agent", &ua).call()
        && let Ok(text) = sr.body_mut().read_to_string()
        && let Some(expected) = text.split_whitespace().next()
        && expected.len() == 64
    {
        use sha2::{Digest, Sha256};
        let actual: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        if !actual.eq_ignore_ascii_case(expected) {
            let _ = std::fs::remove_dir_all(&stage);
            return Err("Update checksum mismatch — download discarded.".into());
        }
    }

    #[cfg(windows)]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe_dir = exe.parent().ok_or("Cannot determine executable directory")?;
        let pid = std::process::id();
        let script = stage.join("apply.ps1");
        let ps = if name.ends_with(".zip") {
            format!(
                "Wait-Process -Id {pid} -ErrorAction SilentlyContinue; Expand-Archive -Path '{}' -DestinationPath '{}' -Force; Copy-Item -Path '{}/*' -Destination '{}' -Recurse -Force; Start-Process -FilePath '{}'",
                file_path.display(),
                stage.join("unpacked").display(),
                stage.join("unpacked").display(),
                exe_dir.display(),
                exe.display()
            )
        } else {
            format!(
                "Wait-Process -Id {pid} -ErrorAction SilentlyContinue; Copy-Item -Path '{}' -Destination '{}' -Force; Start-Process -FilePath '{}'",
                file_path.display(),
                exe.display(),
                exe.display()
            )
        };
        std::fs::write(&script, ps).map_err(|e| e.to_string())?;
        let mut cmd = std::process::Command::new("powershell");
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(&script);
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
        cmd.spawn().map_err(|e| e.to_string())?;
        Ok("Update staged — restart Nano+ to finish installing.".into())
    }
    #[cfg(not(windows))]
    {
        Ok(format!("Downloaded update to {}", file_path.display()))
    }
}

fn fetch() -> Result<Release, String> {
    let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).build());
    let ua = crate::custom_user_agent().unwrap_or_else(|| "nanoyomi-plus".into());
    let mut res = agent.get(LATEST).header("User-Agent", ua).header("Accept", "application/vnd.github+json").call().map_err(|e| e.to_string())?;
    let text = res.body_mut().read_to_string().map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

/// Checks now when asked to, otherwise once a day and only when it's switched on.
pub fn check(store: Entity<Store>, force: bool, cx: &mut App) {
    let Some(current) = current() else { return };
    let (off, last) = {
        let p = store.read(cx).prefs();
        (p.updates_off, p.last_update_check)
    };
    if !force && (off || now_ms() - last < EVERY_MS) {
        return;
    }
    store.update(cx, |s, cx| {
        s.update_note = "Checking…";
        cx.notify();
    });
    cx.spawn(async move |cx| {
        let result = cx.background_executor().spawn(async move { fetch().map(|r| newer(&r, &current, platform())) }).await;
        store.update(cx, |s, cx| {
            match result {
                Ok(found) => {
                    s.update_note = if found.is_some() { "" } else { "You’re up to date." };
                    s.update = found;
                    s.edit_prefs(cx, |p| p.last_update_check = now_ms());
                }
                Err(e) => {
                    eprintln!("update check: {e}");
                    s.update_note = "Couldn’t check. Try again later.";
                    cx.notify();
                }
            };
        });
    })
    .detach();
}

pub fn pending(s: &Store) -> Option<Update> {
    s.update.clone().filter(|u| u.version != s.prefs().dismissed_update)
}

/// The pill over the window's corner while a newer release waits.
pub struct Banner {
    store: Entity<Store>,
    _sub: Subscription,
}

impl Banner {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&store, |_, _, cx| cx.notify());
        Banner { store, _sub: sub }
    }
}

impl Render for Banner {
    #[allow(refining_impl_trait)]
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let s = self.store.read(cx);
        let Some(update) = pending(s) else { return div().into_any_element() };
        let (version, url) = (update.version.clone(), update.url.clone());
        let store = self.store.clone();
        div()
            .id("update-banner")
            .occlude()
            .absolute()
            .bottom(u(24.))
            .right(u(24.))
            .h(u(40.))
            .pl(u(16.))
            .pr(u(5.))
            .gap(u(14.))
            .flex()
            .items_center()
            .rounded(u(20.))
            .bg(rgb(theme::surface()))
            .border_1()
            .border_color(rgb(theme::line()))
            .text_size(u(13.))
            .text_color(rgb(theme::muted()))
            .child(div().size(u(8.)).rounded_full().bg(rgb(theme::accent())))
            .child(div().flex().gap(u(4.)).child(crate::ui::APP_NAME).child(div().font_weight(FontWeight::MEDIUM).text_color(rgb(theme::text())).child(version.clone())).child("is available"))
            .child(
                div()
                    .id("update-download")
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::accent_text()))
                    .cursor_pointer()
                    .hover(|s| s.underline())
                    .child(if update.asset_url.is_some() { "Install" } else { "Download" })
                    .on_click(move |_, _, cx| {
                        if update.asset_url.is_some() {
                            let up = update.clone();
                            let url_fb = url.clone();
                            cx.spawn(async move |cx| {
                                let res = cx.background_executor().spawn(async move { install_update(&up) }).await;
                                match res {
                                    Ok(msg) => {
                                        crate::diag::record(2, "update", &msg);
                                        let _ = cx.update(|cx| cx.quit());
                                    }
                                    Err(e) => {
                                        crate::diag::record(0, "update", &e);
                                        let _ = cx.update(|cx| cx.open_url(&url_fb));
                                    }
                                }
                            }).detach();
                        } else {
                            cx.open_url(&url);
                        }
                    }),
            )
            .child(
                div()
                    .id("update-hide")
                    .ml(px(-6.))
                    .size(u(30.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .text_size(u(18.))
                    .text_color(rgb(theme::faint()))
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(theme::text())))
                    .child("×")
                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.edit_prefs(cx, |p| p.dismissed_update = version.clone()))),
            )
            .into_any_element()
    }
}

/// Stands in for the whole app when a newer Nano wrote the library.
pub struct TooOld;

impl Render for TooOld {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        window.set_rem_size(u(16.));
        let page = div()
            .size_full()
            .p(u(32.))
            .flex()
            .flex_col()
            .justify_center()
            .gap(u(16.))
            .bg(rgb(theme::bg()))
            .text_color(rgb(theme::text()))
            .font_family(fonts::sans())
            .text_size(u(14.))
            .child(div().font_family(fonts::display()).font_weight(FontWeight::EXTRA_BOLD).text_size(u(28.)).child(format!("UPDATE {} TO OPEN YOUR LIBRARY", crate::ui::APP_NAME_UPPER)))
            .child(div().text_color(rgb(theme::muted())).child(format!("A newer version of {} has used this library, and this one can't read it. Nothing in it was changed.", crate::ui::APP_NAME)))
            .child(
                div()
                    .flex()
                    .gap(u(12.))
                    .child(pill("too-old-update", "Get the update", true).on_click(|_, _, cx| cx.open_url(&format!("{RELEASES}releases/latest"))))
                    .child(pill("too-old-quit", "Quit", false).on_click(|_, _, cx| cx.quit())),
            );
        titlebar::wrap(page, window)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, files: &[&str]) -> Release {
        Release {
            tag_name: tag.into(),
            html_url: format!("{RELEASES}releases/tag/{tag}"),
            assets: files.iter().map(|f| Asset { name: (*f).into(), browser_download_url: String::new() }).collect(),
        }
    }

    fn found(tag: &str, current: &str, files: &[&str]) -> bool {
        newer(&release(tag, files), &Version::parse(current).unwrap(), "macos-arm64").is_some()
    }

    #[test]
    fn compares_versions_as_numbers() {
        let dmg = ["nano-macos-arm64.dmg"];
        assert!(found("v0.10.0", "0.9.0", &dmg));
        assert!(found("v1.0.0", "0.99.9", &dmg));
        assert!(!found("v0.2.1", "0.2.1", &dmg));
        assert!(!found("v0.2.0", "0.2.1", &dmg));
    }

    #[test]
    fn ignores_tags_that_are_not_versions() {
        let dmg = ["nano-macos-arm64.dmg"];
        assert!(!found("nightly", "0.2.1", &dmg));
        assert!(!found("v0.3", "0.2.1", &dmg));
    }

    #[test]
    fn prereleases_rank_below_their_release() {
        let dmg = ["nano-macos-arm64.dmg"];
        assert!(!found("v0.3.0-beta.1", "0.3.0", &dmg));
        assert!(found("v0.3.0", "0.3.0-beta.1", &dmg));
    }

    #[test]
    fn waits_for_this_machines_download() {
        assert!(!found("v0.3.0", "0.2.1", &[]));
        assert!(!found("v0.3.0", "0.2.1", &["nano-windows-x64.zip"]));
        assert!(found("v0.3.0", "0.2.1", &["nano-windows-x64.zip", "nano-macos-arm64.dmg"]));
    }

    #[test]
    fn only_trusts_links_to_this_repo() {
        let mut r = release("v0.3.0", &["nano-macos-arm64.dmg"]);
        r.html_url = "https://example.com/nano".into();
        assert!(newer(&r, &Version::parse("0.2.1").unwrap(), "macos-arm64").is_none());
    }

    /// Hits GitHub. Run with `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn reads_the_live_latest_release() {
        let release = fetch().unwrap();
        let update = newer(&release, &Version::parse("0.1.0").unwrap(), platform()).expect("a newer release with a file for this machine");
        println!("{} {}", update.version, update.url);
        assert!(newer(&release, &parse(&release.tag_name).unwrap(), platform()).is_none());
    }
}
