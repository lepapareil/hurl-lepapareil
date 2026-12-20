#!/bin/bash
set -Eeuo pipefail

target=packages/hurlui/target
binary="$target/release/hurlui"
version=$("$binary" --version)
version=${version#hurlui }
toolchain=$(bin/release/get_active_toolchain.sh)
name="hurlui-$version-$toolchain"
stage=$(mktemp -d "$target/package.XXXXXXXX")
trap 'rm -r "$stage"' EXIT
mkdir -p "$target/upload" "$stage/$name/bin"
cp "$binary" "$stage/$name/bin/"
cp LICENSE "$stage/$name/"
tar -czf "$target/upload/$name.tar.gz" -C "$stage" "$name"

if [[ $(uname -s) != Linux ]]; then
    exit 0
fi

arch=$(dpkg --print-architecture)
deb="$stage/debian"
mkdir -p "$deb/DEBIAN" "$deb/usr/bin" "$deb/usr/share/applications" "$deb/usr/share/doc/hurlui"
cp "$binary" "$deb/usr/bin/"
cat > "$deb/usr/share/doc/hurlui/copyright" <<END
Files: *
Copyright: 2023 Hurl
           2026 Orange
License: Apache-2.0
 On Debian systems, the full license text is available in
 /usr/share/common-licenses/Apache-2.0.
END
gzip -9 -n --stdout CHANGELOG.md > "$deb/usr/share/doc/hurlui/changelog.gz"
for size in 32x32 128x128; do
    icons="$deb/usr/share/icons/hicolor/$size/apps"
    mkdir -p "$icons"
    cp "packages/hurlui/icons/$size.png" "$icons/hurlui.png"
done
cat > "$deb/usr/share/applications/hurlui.desktop" <<END
[Desktop Entry]
Type=Application
Name=Hurl UI
Comment=Desktop client for Hurl
Exec=hurlui
Icon=hurlui
StartupWMClass=hurlui
Terminal=false
Categories=Development;
END
cat > "$deb/DEBIAN/control" <<END
Package: hurlui
Version: $version
Section: web
Architecture: $arch
Priority: optional
Maintainer: Fabrice Reix <fabrice.reix@orange.com>
Depends: libc6, libgcc-s1, libxcb1, libxkbcommon0, libxkbcommon-x11-0
Recommends: hurl (>= $version), libfontconfig1, libwayland-client0, libvulkan1, libegl1, xdg-desktop-portal, zenity | kdialog | yad, adwaita-icon-theme-full | adwaita-icon-theme (>= 43) | dmz-cursor-theme
Description: Desktop client for Hurl
 Edit and run HTTP requests in Hurl files and inspect the responses.
 The hurl package provides the hurl and hurlfmt executables.
END
dpkg-deb --root-owner-group --build "$deb" "$target/upload/hurlui_${version}_${arch}.deb"
