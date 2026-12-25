#!/usr/bin/env bash
# Packs an assembled build as a portable download. Run it after dist/kuroyomi is made, and dist/KuroYomi.app on macOS.
set -euo pipefail
cd "$(dirname "$0")/.."
name="kuroyomi-$1-portable"
rm -rf dist/portable "$name".*
mkdir -p dist/portable/KuroYomi
case "$(uname)" in
  Darwin)
    cp -R dist/KuroYomi.app dist/portable/KuroYomi/
    cp packaging/portable.txt dist/portable/KuroYomi/KuroYomi.app/Contents/Resources/
    cp LICENSE OFL.txt THIRD_PARTY_NOTICES dist/portable/KuroYomi/KuroYomi.app/Contents/Resources/
    cp LICENSE OFL.txt THIRD_PARTY_NOTICES dist/portable/KuroYomi/
    cp packaging/portable-macos.txt dist/portable/KuroYomi/README.txt
    # Adding a file breaks the signature, so the copy is signed again
    codesign --force --deep -s - dist/portable/KuroYomi/KuroYomi.app
    ditto -c -k --keepParent dist/portable/KuroYomi "$name.zip" ;;
  MINGW* | MSYS*)
    cp -R dist/kuroyomi/. dist/portable/KuroYomi/
    cp packaging/portable.txt dist/portable/KuroYomi/
    cp LICENSE OFL.txt THIRD_PARTY_NOTICES dist/portable/KuroYomi/
    # Notepad is happiest with Windows line endings
    sed 's/\r*$/\r/' packaging/portable-windows.txt > dist/portable/KuroYomi/README.txt
    (cd dist/portable && 7z a -bso0 "../../$name.zip" KuroYomi) ;;
  *)
    cp -a dist/kuroyomi/. dist/portable/KuroYomi/
    cp packaging/portable.txt dist/portable/KuroYomi/
    cp LICENSE OFL.txt THIRD_PARTY_NOTICES dist/portable/KuroYomi/
    cp packaging/portable-linux.txt dist/portable/KuroYomi/README.txt
    tar -C dist/portable -czf "$name.tar.gz" KuroYomi ;;
esac
ls -lh "$name".*
