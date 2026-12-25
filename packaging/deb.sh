#!/usr/bin/env bash
# Packs dist/kuroyomi as a .deb. Run it on the Linux it was built on.
# Usage: packaging/deb.sh linux-x64 v1.2.3
set -euo pipefail
cd "$(dirname "$0")/.."
file="kuroyomi-$1.deb"
version="${2#v}"
root=dist/deb/root
app=$root/usr/lib/kuroyomi
rm -rf dist/deb "$file"
mkdir -p "$app" "$root/usr/bin" "$root/DEBIAN" dist/deb/debian
cp -a dist/kuroyomi/. "$app/"
ln -s ../lib/kuroyomi/kuroyomi "$root/usr/bin/kuroyomi"
install -Dm644 packaging/io.github.rahulpxl6.kuroyomi.desktop "$root/usr/share/applications/io.github.rahulpxl6.kuroyomi.desktop"
install -Dm644 packaging/io.github.rahulpxl6.kuroyomi.metainfo.xml "$root/usr/share/metainfo/io.github.rahulpxl6.kuroyomi.metainfo.xml"
install -Dm644 packaging/kuro.svg "$root/usr/share/icons/hicolor/scalable/apps/io.github.rahulpxl6.kuroyomi.svg"
install -Dm644 LICENSE "$root/usr/share/doc/kuroyomi/copyright"
install -Dm644 OFL.txt "$root/usr/share/doc/kuroyomi/OFL.txt"
install -Dm644 THIRD_PARTY_NOTICES "$root/usr/share/doc/kuroyomi/THIRD_PARTY_NOTICES"
# dpkg-shlibdeps won't run without a source control file
printf 'Source: kuroyomi\n\nPackage: kuroyomi\nArchitecture: any\n' > dist/deb/debian/control
depends=$(cd dist/deb && dpkg-shlibdeps -O root/usr/lib/kuroyomi/kuroyomi | sed -n 's/^shlibs:Depends=//p')
[ -n "$depends" ]
# A tilde sorts a prerelease before its release
cat > "$root/DEBIAN/control" <<EOF
Package: kuroyomi
Version: ${version//-/\~}
Architecture: $(dpkg --print-architecture)
Maintainer: rahulpxl6 <93830379+rahulpxl6@users.noreply.github.com>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: $depends
Recommends: libvulkan1, mesa-vulkan-drivers
Section: graphics
Priority: optional
Homepage: https://github.com/rahulpxl6/KuroYomi
Description: Manga & manhwa reader with Mihon extensions (KuroYomi, forked from NanoYomi)
EOF
chmod -R u=rwX,go=rX "$root"
# Older Debian can't unpack Ubuntu's default compression
dpkg-deb --root-owner-group -Zxz -b "$root" "$file"
ls -lh "$file"
