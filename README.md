<div align="center">

<img src="./.github/readme-images/logo.png" alt="KuroYomi" width="128" />

# KuroYomi

**玄 · Dark. Native. Built for manga & manhwa.**

A fast desktop manga and manhwa reader built with **Rust**, **[GPUI](https://www.gpui.rs)**, and a lightweight **JVM extension host** for [Mihon](https://github.com/mihonapp/mihon) and Tachiyomi extensions.

<p>
  <a href="https://github.com/rahulpxl6/KuroYomi/releases/latest"><img src="https://img.shields.io/badge/Desktop-Windows%20·%20macOS%20·%20Linux-6b24d4?style=for-the-badge" alt="Desktop platforms" /></a>
  <a href="https://www.gpui.rs"><img src="https://img.shields.io/badge/Built%20with-Rust%20%2B%20GPUI-9d54f6?style=for-the-badge" alt="Rust + GPUI" /></a>
  <a href="./LICENSE"><img src="https://img.shields.io/badge/License-MPL--2.0-5c4a80?style=for-the-badge" alt="MPL-2.0 License" /></a>
  <a href="https://github.com/rahulpxl6/KuroYomi/issues"><img src="https://img.shields.io/badge/Issues-rahulpxl6%2FKuroYomi-2c1052?style=for-the-badge&logo=github&logoColor=white" alt="Issues" /></a>
</p>

[Features](#features) · [Download](#download) · [Building](#building) · [Contributing](./CONTRIBUTING.md) · [Issues](https://github.com/rahulpxl6/KuroYomi/issues)

</div>

> [!NOTE]
> **KuroYomi** is an independent fork of [SELECT-stupidity-FROM-discord/NanoYomi](https://github.com/SELECT-stupidity-FROM-discord/NanoYomi) under the **Mozilla Public License 2.0**. It uses distinct branding and its own data directory (`KuroYomi` on Windows/macOS, `kuroyomi` on Linux), and is **not** affiliated with or endorsed by upstream NanoYomi, Mihon, Komikku, or Tachiyomi. Existing `NanoYomiPlus` folders migrate automatically on first launch without touching an original `Nano` install.

---

## Features

* **KuroYomi Logo Studio (`Settings → Appearance`):** Live-customize the sidebar mark, About badge, App Lock screen, window titlebar, and Windows taskbar icon across **12 HD designs** (`Modern Brush`, `Obsidian Flat`, `Signature Rim`, `Neon Line Art`, `Manga Panel`, `Eclipse Mon`, `Glassmorphism`, `Modern Hanko`, `Cyber Tech`, `Page Peel`, `Violet Bloom`, `Glyph Only`), **24 kanji marks** (`玄 黒 墨 夜 冥 影 闇 月 画 巻 連 枠 話 冊 書 章 頁 文 典 栞 本 読 紙 夢`), and **4 surface modes** (`Auto`, `Obsidian`, `True Black`, `Crisp Pearl`) — with Signature Violet or live app-accent tinting.
* **Extensions:** Runs Mihon and Tachiyomi extensions from any repo you add. KuroYomi ships no repo and verifies extension signing keys before loading.
* **Library & Updates:** Categories, smart filters, duplicate detection & merge, bulk actions, grouped/card/compact Updates, universal Feed, and History (Series + Timeline).
* **Reader:** LTR, RTL, and vertical long-strip modes, single/double page, auto crop borders, split wide spreads, tints, OCR, bookmarks, and auto-scroll.
* **Downloads & Local Reading:** Parallel offline downloads as image folders or AES-256 encrypted CBZ archives, plus local `.cbz`/`.zip`/folder reading with `ComicInfo.xml`.
* **Sync & Trackers:** Mihon `.tachibk` and versioned KuroYomi `.json` backups (excluding secrets), [SyncYomi](https://github.com/syncyomi/syncyomi) sync, WebDAV / Google Drive backups, and 9 tracker integrations.
* **Privacy & Security:** Windows Hello (fingerprint/face/PIN) + PBKDF2 App Lock with exponential backoff, DPAPI secret encryption at rest, Incognito mode, and a built-in WebView engine for site checks.
* **Self-contained:** Bundled Java runtime for the extension host — nothing else to install.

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
