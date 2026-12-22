#!/usr/bin/env bash
# Packs dist/nano as a .deb. Run it on the Linux it was built on.
# Usage: packaging/deb.sh linux-x64 v1.2.3
set -euo pipefail
cd "$(dirname "$0")/.."
file="nano-$1.deb"
version="${2#v}"
root=dist/deb/root
app=$root/usr/lib/nano-reader
rm -rf dist/deb "$file"
mkdir -p "$app" "$root/usr/bin" "$root/DEBIAN" dist/deb/debian
cp -a dist/nano/. "$app/"
ln -s ../lib/nano-reader/nano-reader "$root/usr/bin/nano-reader"
install -Dm644 packaging/io.github.rahulpxl6.nanoyomi-plus.desktop "$root/usr/share/applications/io.github.rahulpxl6.nanoyomi-plus.desktop"
install -Dm644 packaging/nano.svg "$root/usr/share/icons/hicolor/scalable/apps/io.github.rahulpxl6.nanoyomi-plus.svg"
install -Dm644 LICENSE "$root/usr/share/doc/nano-reader/copyright"
# dpkg-shlibdeps won't run without a source control file
printf 'Source: nano-reader\n\nPackage: nano-reader\nArchitecture: any\n' > dist/deb/debian/control
depends=$(cd dist/deb && dpkg-shlibdeps -O root/usr/lib/nano-reader/nano-reader | sed -n 's/^shlibs:Depends=//p')
[ -n "$depends" ]
# A tilde sorts a prerelease before its release
cat > "$root/DEBIAN/control" <<EOF
Package: nano-reader
Version: ${version//-/\~}
Architecture: $(dpkg --print-architecture)
Maintainer: rahulpxl6 <93830379+rahulpxl6@users.noreply.github.com>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: $depends
Recommends: libvulkan1, mesa-vulkan-drivers
Section: graphics
Priority: optional
Homepage: https://github.com/rahulpxl6/NanoYomi
Description: Manga reader with Mihon extensions (NanoYomi+ fork)
EOF
chmod -R u=rwX,go=rX "$root"
# Older Debian can't unpack Ubuntu's default compression
dpkg-deb --root-owner-group -Zxz -b "$root" "$file"
ls -lh "$file"
