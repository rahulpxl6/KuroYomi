//! Looks for a newer KuroYomi release on GitHub and shows a banner linking to it.

use crate::store::{Store, now_ms};
use crate::{fonts, pill, theme, titlebar, u};
use gpui::{
    AnyElement, App, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, Window, div, prelude::FluentBuilder, rgb,
};
use semver::Version;
use serde::Deserialize;
use std::time::Duration;

const LATEST: &str = "https://api.github.com/repos/rahulpxl6/KuroYomi/releases/latest";
const RELEASES: &str = "https://github.com/rahulpxl6/KuroYomi/";
const RELEASES_DOWNLOAD: &str = "https://github.com/rahulpxl6/KuroYomi/releases/download/";
const EVERY_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Clone, Debug, PartialEq)]
pub enum InstallOutcome {
    /// Installer or swap script was launched and expects the app to exit now.
    StagedRestart(String),
    /// Archive was downloaded only; keep the app running.
    #[cfg_attr(windows, allow(dead_code))]
    DownloadedOnly(String),
}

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
    option_env!("KUROYOMI_VERSION")
        .or(option_env!("NANO_VERSION"))
        .and_then(parse)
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

/// The release, when it's newer than this build and already has a download for this machine and install mode.
fn newer(release: &Release, current: &Version, platform: &str) -> Option<Update> {
    newer_for(release, current, platform, std::env::consts::OS, crate::portable::root().is_some())
}

fn asset_matches(name: &str, platform: &str, os: &str, portable: bool) -> bool {
    let lower = name.to_ascii_lowercase();
    for base in ["kuroyomi", "kuro-yomi", "kuro"] {
        if portable {
            let p = format!("{base}-{platform}-portable.");
            if lower.starts_with(&p) && (lower.ends_with(".zip") || lower.ends_with(".tar.gz")) {
                return true;
            }
        } else {
            let p = format!("{base}-{platform}.");
            if lower.starts_with(&p) {
                if os == "windows" {
                    if lower.ends_with(".msi") || lower.ends_with(".zip") || lower.ends_with(".exe") {
                        return true;
                    }
                } else if lower.ends_with(".dmg") || lower.ends_with(".appimage") || lower.ends_with(".deb") || lower.ends_with(".tar.gz") {
                    return true;
                }
            }
        }
    }
    false
}

fn is_allowed_url(url: &str, prefix: &str) -> bool {
    url.starts_with(prefix)
        && !url.contains('@')
        && !url.contains('\\')
        && !url.contains("..")
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn sanitize_asset_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains(['/', '\\', ':', '"', '\0'])
        || trimmed.contains("..")
        || trimmed.chars().any(char::is_control)
        || std::path::Path::new(trimmed).file_name().and_then(|f| f.to_str()) != Some(trimmed)
    {
        return Err("Refusing update asset with an unsafe filename.".into());
    }
    Ok(trimmed.to_string())
}

fn validate_asset_for_mode(name: &str, os: &str, portable: bool) -> Result<(), String> {
    let lower = name.to_ascii_lowercase();
    if portable && lower.ends_with(".msi") {
        return Err("Cannot install an .msi update over a portable copy — download the portable archive instead.".into());
    }
    if portable && !lower.contains("-portable.") {
        return Err("Cannot install a non-portable package over a portable copy — download the portable archive instead.".into());
    }
    if !portable && lower.contains("-portable.") {
        return Err("Cannot install a portable archive over an installed copy.".into());
    }
    if os == "windows" && !(lower.ends_with(".msi") || lower.ends_with(".zip") || lower.ends_with(".exe")) {
        return Err(format!("Unsupported Windows update package: {name}"));
    }
    Ok(())
}

fn newer_for(release: &Release, current: &Version, platform: &str, os: &str, portable: bool) -> Option<Update> {
    let latest = parse(&release.tag_name)?;
    if latest <= *current || !is_allowed_url(&release.html_url, RELEASES) {
        return None;
    }
    let matching: Vec<&Asset> = release.assets.iter().filter(|a| asset_matches(&a.name, platform, os, portable)).collect();
    if matching.is_empty() {
        return None;
    }
    // Prefer native installer (.msi) for installed Windows copies over raw archives.
    let asset = if os == "windows" && !portable {
        matching.iter().find(|a| a.name.to_ascii_lowercase().ends_with(".msi")).copied().unwrap_or(matching[0])
    } else {
        matching[0]
    };
    let asset_url = (!asset.browser_download_url.is_empty() && is_allowed_url(&asset.browser_download_url, RELEASES_DOWNLOAD))
        .then(|| asset.browser_download_url.clone());
    Some(Update {
        version: latest.to_string(),
        url: release.html_url.clone(),
        asset_url,
        asset_name: Some(asset.name.clone()),
    })
}

fn create_stage_dir(version: &str) -> Result<std::path::PathBuf, String> {
    let safe_ver: String = version.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')).take(32).collect();
    let safe_ver = if safe_ver.is_empty() { "unknown" } else { &safe_ver };
    let mut rand = [0u8; 16];
    getrandom::fill(&mut rand).map_err(|e| format!("Failed to generate temp directory name: {e}"))?;
    let suffix: String = rand.iter().map(|b| format!("{b:02x}")).collect();
    let stage = std::env::temp_dir().join(format!("kuroyomi-update-{safe_ver}-{suffix}"));
    std::fs::create_dir(&stage).map_err(|e| e.to_string())?;
    Ok(stage)
}

#[cfg(any(windows, test))]
fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

#[cfg(any(windows, test))]
fn build_windows_script(
    pid: u32,
    file_path: &std::path::Path,
    stage: &std::path::Path,
    exe: &std::path::Path,
    exe_dir: &std::path::Path,
    kind: &str,
    portable: bool,
) -> Result<String, String> {
    let wait_block = format!(
        concat!(
            "$exeDir = {exe_dir}\n",
            "$exeDirPrefix = $exeDir.TrimEnd('\\', '/') + '\\'\n",
            "$exe = {exe}\n",
            "$stage = {stage}\n",
            "$pkg = {pkg}\n",
            "Wait-Process -Id {pid} -ErrorAction SilentlyContinue\n",
            "$deadline = (Get-Date).AddSeconds(20)\n",
            "while ((Get-Date) -lt $deadline) {{\n",
            "    $children = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object {{\n",
            "        $_.ProcessId -ne $PID -and (\n",
            "            $_.ParentProcessId -eq {pid} -or\n",
            "            ($_.ExecutablePath -and $_.ExecutablePath.StartsWith($exeDirPrefix, [StringComparison]::OrdinalIgnoreCase))\n",
            "        )\n",
            "    }})\n",
            "    if ($children.Count -eq 0) {{ break }}\n",
            "    Start-Sleep -Milliseconds 250\n",
            "}}\n",
        ),
        exe_dir = ps_quote(&exe_dir.display().to_string()),
        exe = ps_quote(&exe.display().to_string()),
        stage = ps_quote(&stage.display().to_string()),
        pkg = ps_quote(&file_path.display().to_string()),
        pid = pid,
    );
    let body = match kind {
        "msi" => format!(
            concat!(
                "{wait}",
                "$p = Start-Process -FilePath 'msiexec.exe' -ArgumentList ('/i \"' + $pkg + '\" /qb /norestart') -Wait -PassThru\n",
                "if ($p -and ($p.ExitCode -eq 0 -or $p.ExitCode -eq 3010) -and (Test-Path -LiteralPath $exe)) {{\n",
                "    Start-Process -FilePath $exe\n",
                "}}\n",
                "Remove-Item -LiteralPath $pkg -Force -ErrorAction SilentlyContinue\n",
            ),
            wait = wait_block,
        ),
        "zip" => format!(
            concat!(
                "{wait}",
                "$isPortable = {is_portable}\n",
                "$unpacked = Join-Path $stage 'unpacked'\n",
                "Expand-Archive -LiteralPath $pkg -DestinationPath $unpacked -Force\n",
                "$src = $unpacked\n",
                "$entries = @(Get-ChildItem -LiteralPath $unpacked -Force)\n",
                "if ($entries.Count -eq 1 -and $entries[0].PSIsContainer -and ((Test-Path -LiteralPath (Join-Path $entries[0].FullName 'kuroyomi.exe')) -or (Test-Path -LiteralPath (Join-Path $entries[0].FullName 'nano-reader.exe')))) {{\n",
                "    $src = $entries[0].FullName\n",
                "}}\n",
                "if ((Test-Path -LiteralPath (Join-Path $src 'kuroyomi.exe')) -or (Test-Path -LiteralPath (Join-Path $src 'nano-reader.exe'))) {{\n",
                "    Get-ChildItem -LiteralPath $src -Recurse -Force | ForEach-Object {{\n",
                "        $rel = $_.FullName.Substring($src.Length).TrimStart('\\', '/')\n",
                "        if (-not $isPortable -and $rel -ieq 'portable.txt') {{ return }}\n",
                "        $dest = Join-Path $exeDir $rel\n",
                "        if ($_.PSIsContainer) {{\n",
                "            New-Item -ItemType Directory -Path $dest -Force | Out-Null\n",
                "        }} else {{\n",
                "            New-Item -ItemType Directory -Path (Split-Path -Parent $dest) -Force | Out-Null\n",
                "            Copy-Item -LiteralPath $_.FullName -Destination $dest -Force\n",
                "        }}\n",
                "    }}\n",
                "}}\n",
                "if (Test-Path -LiteralPath $exe) {{ Start-Process -FilePath $exe }}\n",
                "Remove-Item -LiteralPath $unpacked -Recurse -Force -ErrorAction SilentlyContinue\n",
                "Remove-Item -LiteralPath $pkg -Force -ErrorAction SilentlyContinue\n",
            ),
            wait = wait_block,
            is_portable = if portable { "$true" } else { "$false" },
        ),
        "exe" => format!(
            concat!(
                "{wait}",
                "Copy-Item -LiteralPath $pkg -Destination $exe -Force\n",
                "if (Test-Path -LiteralPath $exe) {{ Start-Process -FilePath $exe }}\n",
                "Remove-Item -LiteralPath $pkg -Force -ErrorAction SilentlyContinue\n",
            ),
            wait = wait_block,
        ),
        other => return Err(format!("Unsupported Windows update kind: {other}")),
    };
    Ok(body)
}

/// Downloads a release package, verifies optional SHA-256 checksum, and stages a safe swap script on Windows.
pub fn install_update(update: &Update) -> Result<InstallOutcome, String> {
    install_update_for(update, std::env::consts::OS, crate::portable::root().is_some())
}

fn install_update_for(update: &Update, os: &str, portable: bool) -> Result<InstallOutcome, String> {
    let asset_url = update.asset_url.as_deref().ok_or("No direct download URL attached to this release.")?;
    let raw_name = update.asset_name.as_deref().ok_or("Missing release asset name.")?;
    let name = sanitize_asset_name(raw_name)?;
    validate_asset_for_mode(&name, os, portable)?;
    if !is_allowed_url(asset_url, RELEASES_DOWNLOAD) {
        return Err("Refusing to download update outside rahulpxl6/KuroYomi releases.".into());
    }
    let stage = create_stage_dir(&update.version)?;
    let cleanup = |err: String| {
        let _ = std::fs::remove_dir_all(&stage);
        err
    };
    let agent = crate::net::agent(crate::net::Profile::Update);
    let ua = crate::net::user_agent("kuroyomi");
    let res = crate::net::execute_with_retry(2, true, true, || {
        agent.get(asset_url).config().http_status_as_error(false).build().header("User-Agent", &ua).call()
    })
    .map_err(|e| cleanup(crate::net::redact_log(&e.to_string())))?;
    let bytes = crate::net::read_bytes_capped(res, 256 * 1024 * 1024).map_err(&cleanup)?;
    let file_path = stage.join(&name);
    crate::fs_util::atomic_write(&file_path, &bytes).map_err(|e| cleanup(e.to_string()))?;

    // Verify SHA-256 when `<asset>.sha256` exists on the release.
    let sha_url = format!("{asset_url}.sha256");
    if let Ok(sr) = crate::net::execute_with_retry(1, true, true, || {
        agent.get(&sha_url).config().http_status_as_error(false).build().header("User-Agent", &ua).call()
    }) {
        let text = crate::net::read_string_capped(sr, 4096).map_err(&cleanup)?;
        let expected = text
            .split_whitespace()
            .next()
            .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| cleanup("Update checksum file is malformed — download discarded.".into()))?;
        use sha2::{Digest, Sha256};
        let actual: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(cleanup("Update checksum mismatch — download discarded.".into()));
        }
    }

    #[cfg(windows)]
    {
        let lower = name.to_ascii_lowercase();
        let kind = if lower.ends_with(".msi") {
            "msi"
        } else if lower.ends_with(".zip") {
            "zip"
        } else if lower.ends_with(".exe") {
            "exe"
        } else {
            return Err(cleanup(format!("Unsupported Windows update package: {name}")));
        };
        let exe = std::env::current_exe().map_err(|e| cleanup(e.to_string()))?;
        let exe_dir = exe.parent().ok_or_else(|| cleanup("Cannot determine executable directory".into()))?;
        let ps = build_windows_script(std::process::id(), &file_path, &stage, &exe, exe_dir, kind, portable).map_err(cleanup)?;
        let script = stage.join("apply.ps1");
        crate::fs_util::atomic_write(&script, ps).map_err(|e| cleanup(e.to_string()))?;
        let mut cmd = std::process::Command::new("powershell");
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(&script);
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
        cmd.spawn().map_err(|e| cleanup(e.to_string()))?;
        Ok(InstallOutcome::StagedRestart("Update staged — restarting KuroYomi to finish installing.".into()))
    }
    #[cfg(not(windows))]
    {
        Ok(InstallOutcome::DownloadedOnly(format!("Downloaded update to {}", file_path.display())))
    }
}

fn fetch() -> Result<Release, String> {
    let agent = crate::net::agent(crate::net::Profile::HttpsStrict);
    let ua = crate::net::user_agent("kuroyomi");
    let res = crate::net::execute_with_retry(2, true, true, || {
        agent
            .get(LATEST)
            .config()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(15)))
            .build()
            .header("User-Agent", &ua)
            .header("Accept", "application/vnd.github+json")
            .call()
    })
    .map_err(|e| crate::net::redact_log(&e.to_string()))?;
    let text = crate::net::read_string_capped(res, 4 * 1024 * 1024)?;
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
                    tracing::warn!(target: "update", "update check: {e}");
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
    bottom_px: std::cell::Cell<f32>,
    hidden: std::cell::Cell<bool>,
    installing: bool,
    install_error: Option<String>,
    _sub: Subscription,
}

impl Banner {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&store, |_, _, cx| cx.notify());
        Banner {
            store,
            bottom_px: std::cell::Cell::new(24.),
            hidden: std::cell::Cell::new(false),
            installing: false,
            install_error: None,
            _sub: sub,
        }
    }

    pub(crate) fn set_layout(&self, bottom_px: f32, hidden: bool) {
        self.bottom_px.set(bottom_px);
        self.hidden.set(hidden);
    }
}

impl Render for Banner {
    #[allow(refining_impl_trait)]
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.hidden.get() {
            return div().into_any_element();
        }
        let s = self.store.read(cx);
        let Some(update) = pending(s) else { return div().into_any_element() };
        let (version, url) = (update.version.clone(), update.url.clone());
        let has_asset = update.asset_url.is_some();
        let store = self.store.clone();
        let r_ub = crate::design::resolved();
        let busy = self.installing;
        let btn_lbl = if busy {
            "Installing…"
        } else if has_asset {
            "Install"
        } else {
            "Download"
        };
        let msg_text = if let Some(err) = self.install_error.as_deref() {
            format!("Update failed: {err}")
        } else {
            format!("{} {version} is available", crate::ui::APP_NAME)
        };
        let is_err = self.install_error.is_some();
        crate::ui::apply_overlay_rim_stateful(
            div()
                .id("update-banner")
                .occlude()
                .absolute()
                .bottom(u(self.bottom_px.get()))
                .right(u(20.))
                .max_w(u(420.))
                .min_h(u(40.))
                .pl(u(14.))
                .pr(u(8.))
                .py(u(6.))
                .gap(u(10.))
                .flex()
                .items_center()
                .rounded(u(r_ub.radii.ctrl))
                .bg(rgb(theme::surface()))
                .shadow_lg(),
            &r_ub,
        )
            .text_size(u(13.))
            .text_color(rgb(theme::muted()))
            .child(div().flex_none().size(u(8.)).rounded(u(r_ub.radii.pill)).bg(rgb(if is_err { theme::danger() } else { theme::accent() })))
            .child(
                div()
                    .id("update-banner-msg")
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(if is_err { theme::danger_text() } else { theme::text() }))
                    .tooltip({
                        let tip: gpui::SharedString = msg_text.clone().into();
                        move |_, cx| cx.new(|_| crate::Tip(tip.clone())).into()
                    })
                    .child(msg_text),
            )
            .child(
                crate::ui::action_button_compact(
                    "update-download",
                    btn_lbl,
                    if busy { crate::ui::ButtonTone::Secondary } else { crate::ui::ButtonTone::AccentText },
                )
                .flex_none()
                .when(busy, |b| b.opacity(0.6).cursor_default())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.installing {
                        return;
                    }
                    if has_asset {
                        this.installing = true;
                        this.install_error = None;
                        cx.notify();
                        let up = update.clone();
                        let url_fb = url.clone();
                        cx.spawn(async move |this, cx| {
                            let res = cx.background_executor().spawn(async move { install_update(&up) }).await;
                            match res {
                                Ok(InstallOutcome::StagedRestart(msg)) => {
                                    crate::diag::record(2, "update", &msg);
                                    cx.update(|cx| cx.quit());
                                }
                                Ok(InstallOutcome::DownloadedOnly(msg)) => {
                                    crate::diag::record(2, "update", &msg);
                                    let _ = this.update(cx, |this, cx| {
                                        this.installing = false;
                                        cx.notify();
                                    });
                                }
                                Err(e) => {
                                    crate::diag::record(0, "update", &e);
                                    let _ = this.update(cx, |this, cx| {
                                        this.installing = false;
                                        this.install_error = Some(e);
                                        cx.notify();
                                    });
                                    cx.update(|cx| cx.open_url(&url_fb));
                                }
                            }
                        }).detach();
                    } else {
                        cx.open_url(&url);
                    }
                })),
            )
            .child(
                div()
                    .id("update-hide")
                    .group("update-hide-g")
                    .flex_none()
                    .size(u(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(u(r_ub.radii.pill))
                    .text_color(rgb(theme::faint()))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::hover())).text_color(rgb(theme::text())))
                    .child(
                        gpui::svg()
                            .path("icons/close.svg")
                            .size(u(12.))
                            .text_color(rgb(theme::faint()))
                            .group_hover("update-hide-g", |s| s.text_color(rgb(theme::text()))),
                    )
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
            .map(|mut d| {
                d.text_style().font_fallbacks = Some(fonts::fallbacks());
                d
            })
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
        newer_for(&release(tag, files), &Version::parse(current).unwrap(), "macos-arm64", "macos", false).is_some()
    }

    #[test]
    fn compares_versions_as_numbers() {
        let dmg = ["kuroyomi-macos-arm64.dmg"];
        assert!(found("v0.10.0", "0.9.0", &dmg));
        assert!(found("v1.0.0", "0.99.9", &dmg));
        assert!(!found("v0.2.1", "0.2.1", &dmg));
        assert!(!found("v0.2.0", "0.2.1", &dmg));
    }

    #[test]
    fn ignores_tags_that_are_not_versions() {
        let dmg = ["kuroyomi-macos-arm64.dmg"];
        assert!(!found("nightly", "0.2.1", &dmg));
        assert!(!found("v0.3", "0.2.1", &dmg));
    }

    #[test]
    fn prereleases_rank_below_their_release() {
        let dmg = ["kuroyomi-macos-arm64.dmg"];
        assert!(!found("v0.3.0-beta.1", "0.3.0", &dmg));
        assert!(found("v0.3.0", "0.3.0-beta.1", &dmg));
    }

    #[test]
    fn waits_for_this_machines_download() {
        assert!(!found("v0.3.0", "0.2.1", &[]));
        assert!(!found("v0.3.0", "0.2.1", &["kuroyomi-windows-x64.zip"]));
        assert!(found("v0.3.0", "0.2.1", &["kuroyomi-windows-x64.zip", "kuroyomi-macos-arm64.dmg"]));
    }

    #[test]
    fn only_trusts_links_to_this_repo() {
        let mut r = release("v0.3.0", &["kuroyomi-macos-arm64.dmg"]);
        r.html_url = "https://example.com/nano".into();
        assert!(newer_for(&r, &Version::parse("0.2.1").unwrap(), "macos-arm64", "macos", false).is_none());
        assert!(!is_allowed_url("https://github.com/rahulpxl6/KuroYomi/releases/download/v1/../x", RELEASES_DOWNLOAD));
        assert!(!is_allowed_url("https://github.com/rahulpxl6/KuroYomi@evil.com/x", RELEASES));
    }

    #[test]
    fn separates_installed_msi_and_portable_zip() {
        let r = release("v0.4.0", &["kuroyomi-windows-x64-portable.zip", "kuroyomi-windows-x64.msi"]);
        let cur = Version::parse("0.3.1").unwrap();
        let inst = newer_for(&r, &cur, "windows-x64", "windows", false).unwrap();
        assert_eq!(inst.asset_name.as_deref(), Some("kuroyomi-windows-x64.msi"));
        let port = newer_for(&r, &cur, "windows-x64", "windows", true).unwrap();
        assert_eq!(port.asset_name.as_deref(), Some("kuroyomi-windows-x64-portable.zip"));

        let msi_only = release("v0.4.0", &["kuroyomi-windows-x64.msi"]);
        assert!(newer_for(&msi_only, &cur, "windows-x64", "windows", true).is_none());
        let port_only = release("v0.4.0", &["kuroyomi-windows-x64-portable.zip"]);
        assert!(newer_for(&port_only, &cur, "windows-x64", "windows", false).is_none());

        assert!(validate_asset_for_mode("kuroyomi-windows-x64.msi", "windows", true).is_err());
        assert!(validate_asset_for_mode("kuroyomi-windows-x64.zip", "windows", true).is_err());
        assert!(validate_asset_for_mode("kuroyomi-windows-x64.exe", "windows", true).is_err());
        assert!(validate_asset_for_mode("kuroyomi-windows-x64-portable.zip", "windows", false).is_err());
        assert!(validate_asset_for_mode("kuroyomi-windows-x64.msi", "windows", false).is_ok());
        assert!(validate_asset_for_mode("kuroyomi-windows-x64-portable.zip", "windows", true).is_ok());
        assert!(validate_asset_for_mode("evil.bat", "windows", false).is_err());
    }

    #[test]
    fn sanitizes_asset_names_and_quotes_powershell_paths() {
        assert!(sanitize_asset_name("../evil.msi").is_err());
        assert!(sanitize_asset_name("sub/file.zip").is_err());
        assert!(sanitize_asset_name("C:evil.msi").is_err());
        assert_eq!(sanitize_asset_name("kuroyomi-windows-x64.msi").unwrap(), "kuroyomi-windows-x64.msi");

        let p = std::path::Path::new(r"C:\Users\O'Brien\App\kuroyomi-windows-x64.msi");
        let s = build_windows_script(42, p, std::path::Path::new(r"C:\tmp\s"), std::path::Path::new(r"C:\Users\O'Brien\App\kuroyomi.exe"), std::path::Path::new(r"C:\Users\O'Brien\App"), "msi", false).unwrap();
        assert!(s.contains("'C:\\Users\\O''Brien\\App\\kuroyomi-windows-x64.msi'"));
        assert!(s.contains("msiexec.exe"));
        assert!(!s.contains("Copy-Item"));

        let z = build_windows_script(42, p, std::path::Path::new(r"C:\tmp\s"), std::path::Path::new(r"C:\App\kuroyomi.exe"), std::path::Path::new(r"C:\App"), "zip", false).unwrap();
        assert!(z.contains("portable.txt"));
        assert!(z.contains("$entries.Count -eq 1"));
    }

    #[test]
    fn stage_dirs_are_random_and_distinct() {
        let a = create_stage_dir("0.4.0/../../bad").unwrap();
        let b = create_stage_dir("0.4.0").unwrap();
        assert_ne!(a, b);
        assert!(a.file_name().unwrap().to_string_lossy().starts_with("kuroyomi-update-"));
        let _ = std::fs::remove_dir_all(a);
        let _ = std::fs::remove_dir_all(b);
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
