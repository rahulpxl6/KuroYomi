<p align="center"><img src="./.github/readme-images/logo.png" alt="NanoYomi+" width="128"></p>

<h1 align="center">NanoYomi+</h1>

<p align="center">
  <img src="https://img.shields.io/badge/macOS%20·%20Windows%20·%20Linux-desktop-e85a3c" alt="macOS · Windows · Linux">
  <a href="https://www.gpui.rs"><img src="https://img.shields.io/badge/Rust-GPUI-e85a3c" alt="Rust + GPUI"></a>
  <img src="https://img.shields.io/badge/Mihon-extensions-e85a3c" alt="Mihon extensions">
</p>

<p align="center">
  <a href="https://github.com/rahulpxl6/NanoYomi/issues"><img src="https://img.shields.io/badge/Issues-rahulpxl6%2FNanoYomi-3b9eff?logo=github&logoColor=white" alt="Issues"></a>
</p>

NanoYomi+ (shown in-app as **Nano+**) is an independent fork of [NanoYomi](https://github.com/SELECT-stupidity-FROM-discord/NanoYomi) with expanded Komikku and Mihon UI/UX features and runtime theming. It runs the same extensions as [Mihon](https://github.com/mihonapp/mihon) and Tachiyomi, so the sources you use on your phone work on your computer too. The app is native (Rust and [GPUI](https://www.gpui.rs), the UI framework behind Zed), and extensions run in a small JVM host beside it.

> **Upstream credit:** NanoYomi+ is based on [SELECT-stupidity-FROM-discord/NanoYomi](https://github.com/SELECT-stupidity-FROM-discord/NanoYomi) and is licensed under the Mozilla Public License 2.0. It is maintained independently and is not affiliated with upstream NanoYomi, Mihon, or Tachiyomi. It uses its own data directory (`NanoYomiPlus` / `nanoyomi-plus`) so it won't touch an existing Nano install (export/import a `.tachibk` backup or set `NANO_DATA` to migrate a library).

<p align="center"><img src="./.github/readme-images/library.jpg" alt="NanoYomi+ Library"></p>

<table>
  <tr>
    <th>Feed</th>
    <th>Series</th>
  </tr>
  <tr>
    <td><img src="./.github/readme-images/feed.jpg" alt="NanoYomi+ Universal Feed"></td>
    <td><img src="./.github/readme-images/series.jpg" alt="NanoYomi+ Series panel"></td>
  </tr>
  <tr>
    <th>Updates (Grouped)</th>
    <th>Statistics</th>
  </tr>
  <tr>
    <td><img src="./.github/readme-images/updates.jpg" alt="NanoYomi+ Grouped Updates"></td>
    <td><img src="./.github/readme-images/stats.jpg" alt="NanoYomi+ Reading Statistics"></td>
  </tr>
  <tr>
    <th>Extensions</th>
    <th>Themes &amp; Settings</th>
  </tr>
  <tr>
    <td><img src="./.github/readme-images/extensions.jpg" alt="NanoYomi+ Extensions grid"></td>
    <td><img src="./.github/readme-images/settings.jpg" alt="NanoYomi+ Appearance Settings"></td>
  </tr>
</table>

## Features

* Runs Mihon and Tachiyomi extensions from any repo you add. NanoYomi+ ships no repo, and only runs a repo's extensions if they're signed with the key it saved when you added it. You can also install a jar from your computer at your own risk.
* A library with unread counts, the latest chapters and your history.
* Left to right, right to left and vertical reading, one page or two side by side, with a page scrubber and chapter list.
* Chapter downloads for reading offline, as image folders or CBZ.
* Per-series scanlator filters and migration to another source.
* Cloudflare checks passed in a built-in web engine.
* Mihon `.tachibk` backup and restore, [SyncYomi](https://github.com/syncyomi/syncyomi) sync, and MyAnimeList, AniList, Kitsu, MangaUpdates and MangaBaka tracking.
* Bounded memory use, and a bundled Java runtime so there is nothing else to install.
* **Added in NanoYomi+:**
  * **Themes & Customization:** 9 built-in palettes in a 3×3 grid (Nano, AMOLED, Paper, Catppuccin Mocha/Latte, Nord, Mihon, Green Apple, Strawberry), 8 balanced accent presets, cover-adaptive series accents, and a Custom Theme Creator with JSON import/export.
  * **Library & Updates:** Display modes (Comfortable, Compact, Cover only, List), card sizes, 9 filters, 6 sorts, duplicate detector with compare/keep-best/merge modal, inline search, Random picker, manual & scheduled smart refresh, bulk actions (including Download, Update, and Mass Migrate), category scope tabs, default/hidden/renameable categories with optional Privacy PIN, and independent cover badges (Unread, Language, Status, Source, Downloads). Updates adds Compact (default), Cards, and Grouped views with `{new} NEW · {unread} UNREAD` counts and quick Mark read / Download actions.
  * **Reader:** Translucent bottom-right tabbed popover (Layout, Colour, Controls + tap-zone preview), per-series overrides, auto crop borders, split wide double pages (RTL/LTR), webtoon side padding, page preload, mark-read threshold, zoom start/keep zoom, disable vertical zoom, skip read chapters, variable warm tint, brightness dimming, Grayscale/Invert filters, auto-scroll (`A`), searchable chapter list, bookmarks (`M`), corner HUD (`H`), tap zones (Standard, Kindle, Off), vertical loading spinner + retry, and `F11` fullscreen.
  * **Series, Discovery & Local Reading:** Local Source for `.cbz`/`.zip`/image folders with `ComicInfo.xml` metadata and natural sorting; per-series metadata/notes editor; AniList similar series shelf; scanlator display modes; optional auto-link tracker prompt; Copy title; Browse quick-add/remove button, Saved searches/filter presets, and Global Search recent history; collapsible Extension Updates.
  * **Stats, History, Downloads & Backups:** Reading Statistics view (KPIs with completion %, 32-week Monday-aligned heatmap with hover tooltips, streaks, status/category/source/genre breakdowns), merged History with Series & Timeline views, parallel downloads (1–4) with auto-delete read chapters (keeping bookmarked optional), Saved storage actions (`Folder`, `Delete read`, `Delete all`), stacked disk usage breakdown with Refresh, actionable empty states, live cross-page Settings search, and scheduled automatic `.tachibk` backups.
  * **Shortcuts & Navigation:** Harmonized Browse hub (`Sources`, `Extensions`, `Migrate` with entry multi-select and Shift+click range selection), Downloads hub (`Queue`, `Downloaded`), standardized five-control UI (segmented switchers, scope tabs, filter chips, action buttons, toggle switches), visible Feed (`Ctrl+9` / `Cmd+9`), Global search, and Statistics sidebar entries, responsive Extensions installed grid, expanded Command Palette, `Ctrl+/` keyboard shortcuts modal, mouse Back button support, and cross-platform shortcuts (`Cmd` on macOS, `Ctrl` on Windows/Linux) for `1`–`9`, `Shift+F`, palette, settings, sidebar, and zoom (cleanly exiting the Reader).

## Download

Get NanoYomi+ for macOS, Windows and Linux (x64 and ARM64) from the [latest release](https://github.com/rahulpxl6/NanoYomi/releases/latest) (or see [upstream releases](https://github.com/SELECT-stupidity-FROM-discord/NanoYomi/releases/latest) for original NanoYomi). Each one includes the extension host and a small Java runtime, so you don't need to install Java.

| Platform | File |
|-------|-------|
| macOS | `.dmg` (drag NanoYomi+ to Applications) |
| Windows | `.msi` (installs for your user without admin rights, with a Start menu entry and a desktop shortcut) |
| Linux | `.flatpak` (`flatpak install nano-linux-x64.flatpak`, or `arm64`) |
| Ubuntu 24.04+, Debian 13+ | `.deb` (`sudo apt install ./nano-linux-x64.deb`, or `arm64`) |

The macOS app isn't signed yet. The first time, right-click it and choose Open, or run `xattr -cr /Applications/NanoYomi+.app`.

### DEB on Ubuntu and Debian

The `.deb` doesn't update itself, so download the new one when NanoYomi+ says there's an update. It shares its library with the Flatpak (`io.github.rahulpxl6.nanoyomi-plus`). If you have the Flatpak, remove it first with `flatpak uninstall io.github.rahulpxl6.nanoyomi-plus`, since an older one can replace a library it can't read. Your library stays.

### Portable

Each platform also has a portable download (`nano-<platform>-portable.zip`, or `.tar.gz` on Linux). Unpack it anywhere, such as a USB drive. Your library, settings, extensions and downloads stay in a `data` folder inside it, so the whole folder can be moved. To update, move your `data` folder into the new copy.

* The `data` folder holds your sync key and tracker sign-ins, so look after the drive.
* A download only runs on the platform it was built for. The `data` folder can be moved between them.
* On macOS, run `xattr -cr` on the unpacked folder before the first launch. macOS keeps the built-in browser's site data on the computer, so you may need to pass site checks again on another Mac.
* On Linux, the portable build uses the system's WebKitGTK 4.1 and GTK 3, and needs a distribution as new as Ubuntu 24.04. The drive must allow running programs.
* On Windows it needs the WebView2 runtime, which Windows 10 and 11 normally include.

## Building

NanoYomi+ needs Rust (2024 edition) and JDK 17 or newer, plus [NASM](https://www.nasm.us) on an x86-64 machine. Linux also needs the packages in the "Linux packages" step of `.github/workflows/build.yml`.

```sh
# The extension host
cd host && ./gradlew installDist

# The app (finds the host build next to it)
cd ../app && cargo run --release
```

Environment variables:
* `NANO_HOST`: path to the extension host launcher, if it isn't the dev build in `host/`.
* `NANO_DATA`: override where NanoYomi+ keeps its library, extensions and caches (defaults to `NanoYomiPlus` on Windows/macOS and `nanoyomi-plus` on Linux, separate from upstream Nano).

A build with a `portable.txt` file beside the binary (in `Contents/Resources` for a macOS app) keeps them in a `data` folder instead.

The built-in web engine (WebKit on macOS, WebView2 on Windows, WebKitGTK on Linux) handles Cloudflare checks and extensions that use a hidden WebView. On Linux, sign-ins and checks without a checkbox open in their own window.

## Issues, Feature Requests and Contributing

Please report NanoYomi+ bugs and feature requests in [rahulpxl6/NanoYomi/issues](https://github.com/rahulpxl6/NanoYomi/issues) — do **not** send fork-specific reports to upstream NanoYomi's issue tracker or Discord. To contribute to this fork, start with the [contributing guide](./CONTRIBUTING.md).

<details><summary>Issues</summary>

Check the open issues before filing a new one. One issue per problem, please.

</details>

<details><summary>Bugs</summary>

Include your OS, the extension and series involved, and the steps that reproduce it. Logs from a terminal run (`cargo run`) help a lot.

</details>

<details><summary>Feature Requests</summary>

Describe what you want to do and why. Source requests belong in the extension repo that hosts the source, not here.

</details>

## Disclaimer

NanoYomi+ is an independent fork of [SELECT-stupidity-FROM-discord/NanoYomi](https://github.com/SELECT-stupidity-FROM-discord/NanoYomi) and isn't affiliated with or endorsed by upstream NanoYomi, Mihon, Tachiyomi, or any extension repo. It doesn't host any content; extensions fetch it from third-party sites.

## License

NanoYomi+ is licensed under the [Mozilla Public License 2.0](./LICENSE), preserving upstream NanoYomi's license and notices. Bundled fonts (`app/fonts/`), icons, and runtime components (such as the bundled JRE in release builds) remain under their respective licenses.
