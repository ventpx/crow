#!/usr/bin/env bash
# Native Rust packages: an AppImage with bundled libraries, and a system-managed deb.
set -euo pipefail
target="${1:?a Rust target triple is required}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"
source release/linux/target.sh
source release/linux/baseline.env
version="$(node release/common/version.mjs)"
deb_version="$(printf '%s' "$version" | tr '-' '~')"
release="$root/target/$target/release"
bundle="$release/bundle"
tools="$root/target/release-tools"
stem="crow-$version-$platform"
: "${CROW_DEB_MAINTAINER:?CROW_DEB_MAINTAINER is required for Debian packaging}"
[[ $CROW_DEB_MAINTAINER != *$'\n'* && $CROW_DEB_MAINTAINER != *$'\r'* ]] ||
  { echo 'CROW_DEB_MAINTAINER must fit on one line' >&2; exit 1; }
workdir="$(mktemp -d)"
trap 'rm -rf "$workdir"' EXIT
appdir="$workdir/crow.AppDir"
mkdir -p "$appdir/usr/bin" "$appdir/usr/share/applications" "$appdir/usr/share/icons/hicolor/256x256/apps"
install -m755 "$release/crow" "$release/crow-pty" "$appdir/usr/bin/"
install -m644 "$bundle/icons/crow.png" "$appdir/usr/share/icons/hicolor/256x256/apps/crow.png"
install -m644 release/linux/crow.desktop "$appdir/usr/share/applications/crow.desktop"
desktop-file-validate "$appdir/usr/share/applications/crow.desktop"

# Keep the deb independent of AppImage's patched RPATHs and bundled libraries.
deb="$workdir/deb"
mkdir -p "$deb/DEBIAN" "$deb/usr/share/doc/crow" "$bundle/deb" "$bundle/appimage"
cp -a "$appdir/usr" "$deb/"
# File manager context menus and the crow:// link handler belong to the installed package only: the
# AppImage installs nothing.
install -m644 release/linux/crow-url-handler.desktop "$deb/usr/share/applications/"
# The .crow-project type; the shared-mime-info trigger updates the database.
install -Dm644 release/linux/crow.xml "$deb/usr/share/mime/packages/crow.xml"
install -Dm644 crates/crow-app/assets/file-icons/project.svg \
  "$deb/usr/share/icons/hicolor/scalable/mimetypes/application-x-crow-project.svg"
desktop-file-validate "$deb/usr/share/applications/crow-url-handler.desktop"
install -Dm644 release/linux/file-manager/crow-open-file.desktop release/linux/file-manager/crow-open-folder.desktop \
  -t "$deb/usr/share/kio/servicemenus"
install -Dm644 release/linux/file-manager/*.nemo_action -t "$deb/usr/share/nemo/actions"
install -m644 LICENSE NOTICE "$deb/usr/share/doc/crow/"
cat > "$deb/DEBIAN/control" <<EOF
Package: crow
Version: $deb_version
Section: editors
Priority: optional
Architecture: $deb_arch
Maintainer: $CROW_DEB_MAINTAINER
Homepage: https://github.com/ventpx/crow
Depends: libc6 (>= $GLIBC_FLOOR), libgcc-s1, fontconfig, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6, libxrandr2, libwayland-client0
Recommends: fonts-dejavu-core, poppler-utils
Description: A lighter, faster desktop code editor
 A native Rust editor with its own rendering engine, Git integration and terminal.
EOF
dpkg-deb --root-owner-group --build "$deb" "$bundle/deb/$stem.deb"

APPIMAGE_EXTRACT_AND_RUN=1 "$tools/linuxdeploy.AppImage" --appimage-extract-and-run \
  --appdir "$appdir" --executable "$appdir/usr/bin/crow" --executable "$appdir/usr/bin/crow-pty" \
  --desktop-file "$appdir/usr/share/applications/crow.desktop" \
  --icon-file "$appdir/usr/share/icons/hicolor/256x256/apps/crow.png" \
  --exclude-library 'libwayland-*' 2>&1 | tee "${LINUXDEPLOY_DEBUG_LOG:-$workdir/linuxdeploy.log}"
rm -f "$appdir/AppRun"
install -m755 release/linux/AppRun "$appdir/AppRun"
# The architecture of the AppImage is named rather than inferred from the files in the AppDir.
ARCH="$machine" APPIMAGE_EXTRACT_AND_RUN=1 "$tools/appimagetool.AppImage" --appimage-extract-and-run \
  --runtime-file "$tools/runtime" "$appdir" "$bundle/appimage/$stem.AppImage"
