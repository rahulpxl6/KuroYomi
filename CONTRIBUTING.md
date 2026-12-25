# Contributing to KuroYomi

Thanks for wanting to help. Bug reports, fixes, features and testing on your platform are all welcome.

> This is the independent **KuroYomi** fork ([rahulpxl6/KuroYomi](https://github.com/rahulpxl6/KuroYomi)), originally forked from `SELECT-stupidity-FROM-discord/NanoYomi`. Please file KuroYomi issues and PRs here, not on the upstream repo or Discord.

Please read the [Code of Conduct](./CODE_OF_CONDUCT.md) before taking part.

## Questions and bug reports

Open a GitHub issue in [rahulpxl6/KuroYomi/issues](https://github.com/rahulpxl6/KuroYomi/issues) using the bug or feature template.

* Search the open issues first, and keep to one problem per issue.
* For a bug, give your OS and version, KuroYomi's version or commit, the extension and series involved, and the steps that reproduce it.
* Requests for a new source go to the extension repo that hosts it, not here. KuroYomi only runs extensions.

## Getting set up

You need Rust (2024 edition) and JDK 17+ (JDK 25 LTS recommended; bytecode targets JVM 17). On an x86-64 machine you also need [NASM](https://www.nasm.us), which builds the AVIF decoder.

### Windows PowerShell setup

```powershell
# Extension host (use Microsoft OpenJDK 25 LTS or JDK 17+)
cd host
.\gradlew.bat test installDist --no-daemon '-Pkotlin.compiler.execution.strategy=in-process'

# Rust app (if building without fxc.exe, set GPUI_SHADERS_DIR to precompiled .cso shaders; or set GPUI_FXC_PATH)
cd ..\app
$env:CARGO_HTTP_MULTIPLEXING = 'false'
cargo test
cargo clippy --all-targets
```

```sh
# The extension host
cd host && ./gradlew installDist

# The app, which finds the host build next to it
cd ../app && cargo run
```

Point `KUROYOMI_DATA` (or `NANO_DATA`) at a scratch folder while you work so your real library stays untouched.

## Before you open the pull request

```sh
cd app && cargo test && cargo clippy --all-targets
cd ../host && ./gradlew test
```

* Keep each pull request to one change and preserve existing database/backup compatibility.
* Match the style of the surrounding code (do not run `cargo fmt` over whole files).
* Use plain-sentence commit messages without `feat:`/`fix:` prefixes.

## License

By contributing, you agree that your contributions are licensed under the [Mozilla Public License 2.0](./LICENSE), preserving upstream NanoYomi's license and notices.
