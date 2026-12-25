<p align="center"><img src="./.github/readme-images/logo.png" alt="KuroYomi" width="128"></p>

<h1 align="center">KuroYomi</h1>

<p align="center">
  <img src="https://img.shields.io/badge/macOS%20·%20Windows%20·%20Linux-desktop-7c3aed" alt="macOS · Windows · Linux">
  <a href="https://www.gpui.rs"><img src="https://img.shields.io/badge/Rust-GPUI-7c3aed" alt="Rust + GPUI"></a>
  <img src="https://img.shields.io/badge/Mihon-extensions-7c3aed" alt="Mihon extensions">
</p>

<p align="center">
  <a href="https://github.com/rahulpxl6/KuroYomi/issues"><img src="https://img.shields.io/badge/Issues-rahulpxl6%2FKuroYomi-9d54f6?logo=github&logoColor=white" alt="Issues"></a>
</p>

**KuroYomi** (`玄`) is an independent desktop manga and manhwa reader built in Rust + [GPUI](https://www.gpui.rs), with a JVM extension host that runs [Mihon](https://github.com/mihonapp/mihon) and Tachiyomi extensions.

> **Upstream credit:** KuroYomi is independently forked from [SELECT-stupidity-FROM-discord/NanoYomi](https://github.com/SELECT-stupidity-FROM-discord/NanoYomi) and licensed under the Mozilla Public License 2.0. It uses distinct branding and its own data directory (`KuroYomi` on Windows/macOS, `kuroyomi` on Linux) and is **not** affiliated with or endorsed by upstream NanoYomi, Mihon, Komikku, or Tachiyomi. Existing `NanoYomiPlus` folders are automatically migrated on first launch without touching an original `Nano` install.

<p align="center"><img src="./.github/readme-images/library.jpg" alt="KuroYomi Library"></p>

<table>
  <tr>
    <th>Feed</th>
    <th>Series</th>
  </tr>
  <tr>
    <td><img src="./.github/readme-images/feed.jpg" alt="KuroYomi Universal Feed"></td>
    <td><img src="./.github/readme-images/series.jpg" alt="KuroYomi Series panel"></td>
  </tr>
  <tr>
    <th>Updates (Grouped)</th>
    <th>Statistics</th>
  </tr>
  <tr>
    <td><img src="./.github/readme-images/updates.jpg" alt="KuroYomi Grouped Updates"></td>
    <td><img src="./.github/readme-images/stats.jpg" alt="KuroYomi Reading Statistics"></td>
  </tr>
  <tr>
    <th>Extensions</th>
    <th>Themes &amp; Settings</th>
  </tr>
  <tr>
    <td><img src="./.github/readme-images/extensions.jpg" alt="KuroYomi Extensions grid"></td>
    <td><img src="./.github/readme-images/settings.jpg" alt="KuroYomi Appearance Settings"></td>
  </tr>
</table>

## Features

* **KuroYomi Logo Studio (`Settings → Appearance`):** Customize your sidebar mark, About badge, App Lock screen, title bar, and live Windows taskbar icon across **12 HD designs** (`Modern Brush`, `Obsidian Flat`, `Signature Rim`, `Neon Line Art`, `Manga Panel`, `Eclipse Mon`, `Glassmorphism`, `Modern Hanko`, `Cyber Tech`, `Page Peel`, `Violet Bloom`, `Glyph Only`), **24 curated kanji marks** (`玄 黒 墨 夜 冥 影 闇 月 画 巻 連 枠 話 冊 書 章 頁 文 典 栞 本 読 紙 夢`), and **4 surface modes** (`Auto`, `Obsidian`, `True Black`, `Crisp Pearl`) — with Signature Electric Violet or live app-accent tinting.
* Runs Mihon and Tachiyomi extensions from any repo you add. KuroYomi ships no repo, and only runs a repo's extensions if they're signed with the key it saved when you added it. You can also install a jar from your computer at your own risk.
* A library with unread counts, categories, duplicates detector, filters, sorts, bulk actions, and history (Series + Timeline).
* Left-to-right, right-to-left, and vertical long-strip reading, single/double page, auto crop borders, split wide spreads, tints, OCR, bookmarks, and auto-scroll.
* Chapter downloads for offline reading as image folders or AES-256 encrypted CBZ archives, plus local `.cbz`/`.zip`/folder reading with `ComicInfo.xml`.
* Per-series scanlator filters, series metadata overrides, AniList recommendations, and migration to another source.
* Built-in WebView engine for Cloudflare checks and extension WebViews.
* Mihon `.tachibk` and versioned KuroYomi `.json` backups (excluding secrets), [SyncYomi](https://github.com/syncyomi/syncyomi) sync, WebDAV / Google Drive backups, and 9 tracker integrations.
* Windows Hello (fingerprint/face/Windows PIN) + PBKDF2 App Lock, DPAPI secret encryption at rest, Incognito mode, and a bundled Java runtime.

## Download

Get KuroYomi from the [latest release](https://github.com/rahulpxl6/KuroYomi/releases/latest) (or see [upstream releases](https://github.com/SELECT-stupidity-FROM-discord/NanoYomi/releases/latest) for original NanoYomi).

| Platform | File |
|-------|-------|
| Windows | `.msi` (per-user install, no admin rights) or `kuroyomi-windows-x64-portable.zip` |
| macOS | `.dmg` (drag KuroYomi to Applications) |
| Linux | `.flatpak` (`io.github.rahulpxl6.kuroyomi`) or `.deb` |

## Building

KuroYomi needs Rust (2024 edition) and JDK 17 or newer, plus [NASM](https://www.nasm.us) on x86-64.

```sh
# The extension host
cd host && ./gradlew installDist

# The app (finds the host build next to it)
cd ../app && cargo run --release
```

Environment variables:
* `KUROYOMI_DATA` (or legacy `NANO_DATA`): override where KuroYomi keeps its library, extensions, and caches (defaults to `KuroYomi` on Windows/macOS and `kuroyomi` on Linux).
* `NANO_HOST`: override extension host launcher path (debug/test builds only).

A build with a `portable.txt` file beside the binary keeps data in a `data` folder next to the executable.

## Issues, Feature Requests and Contributing

Please report KuroYomi bugs and feature requests in [rahulpxl6/KuroYomi/issues](https://github.com/rahulpxl6/KuroYomi/issues) — do **not** send fork-specific reports to upstream NanoYomi's issue tracker or Discord. See [CONTRIBUTING.md](./CONTRIBUTING.md).

## Disclaimer

KuroYomi is an independent fork of [SELECT-stupidity-FROM-discord/NanoYomi](https://github.com/SELECT-stupidity-FROM-discord/NanoYomi) and is not affiliated with or endorsed by upstream NanoYomi, Mihon, Komikku, Tachiyomi, or any extension repo. It does not host any content; extensions fetch it from third-party sites.

## License

KuroYomi is licensed under the [Mozilla Public License 2.0](./LICENSE), preserving upstream NanoYomi's license and notices. Bundled fonts (`app/fonts/`), icons, and runtime components remain under their respective licenses.
