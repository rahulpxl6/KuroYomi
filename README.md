# KuroYomi

A work-in-progress desktop manga and manhwa reader built with Rust, GPUI, and a JVM extension host for Mihon/Tachiyomi extensions.

Fork of [NanoYomi](https://github.com/SELECT-stupidity-FROM-discord/NanoYomi) (MPL-2.0). Currently undergoing a layer-by-layer cleanup and rebuild, so releases and full documentation are paused until that work finishes.

## Current features

- Library, categories, Updates, Feed, History, and Statistics
- Long-strip, LTR, RTL, and double-page reader with local `.cbz`/`.zip`/folder support
- Offline downloads (folders or encrypted CBZ) and Mihon `.tachibk` / JSON backups
- SyncYomi, WebDAV, Google Drive, and tracker integrations
- Themes, customizable kanji app icons, App Lock (PIN / Windows Hello), and Incognito mode
- Built-in WebView engine for site checks (no extensions or repos are bundled)

## Building from source

Requires Rust (2024 edition), JDK 17+ (JDK 25 LTS recommended; bytecode targets JVM 17), and [NASM](https://www.nasm.us) (x86-64).

```sh
cd host && ./gradlew installDist
cd ../app && cargo run --release
```

Set `KUROYOMI_DATA` (or legacy `NANO_DATA`) to use a separate data directory. On first launch, existing `NanoYomiPlus` data migrates to `KuroYomi` (`kuroyomi` on Linux) without touching an original `Nano` install.

## Issues & Contributing

Report KuroYomi issues in [rahulpxl6/KuroYomi/issues](https://github.com/rahulpxl6/KuroYomi/issues), not upstream NanoYomi. See [CONTRIBUTING.md](./CONTRIBUTING.md).

## License

Licensed under the [Mozilla Public License 2.0](./LICENSE), preserving upstream NanoYomi's license and notices. Bundled fonts, icons, and third-party dependencies remain under their own licenses. Not affiliated with NanoYomi, Mihon, Komikku, Tachiyomi, or any extension repository.
