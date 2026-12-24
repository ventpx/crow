#!/usr/bin/env bash
# RPM package built from the same Linux binaries as the deb, then installed into a clean Fedora and
# into AlmaLinux 8, whose glibc is the oldest supported one, to check that its dependencies resolve
# and the program runs.
set -euo pipefail
target="${1:?a Rust target triple is required}"
cd "$(dirname "$0")/../../.."
source release/linux/target.sh
version="$(node release/common/version.mjs)"
# RPM versions cannot contain `-`; `~` sorts prereleases before the final release, as in the deb.
rpm_version="$(printf '%s' "$version" | tr '-' '~')"
release_dir="target/$target/release"
workdir="$(mktemp -d)"
trap 'rm -rf -- "$workdir"' EXIT
files="$workdir/files"
mkdir -p "$files"
install -m755 "$release_dir/crow" "$release_dir/crow-pty" -t "$files"
install -m644 release/linux/crow.desktop release/linux/crow-url-handler.desktop release/linux/crow.xml \
  crates/crow-app/assets/file-icons/project.svg "$release_dir/bundle/icons/crow.png" LICENSE NOTICE \
  -t "$files"
install -m644 release/linux/file-manager/* -t "$files"
install -m644 release/linux/rpm/crow.spec -t "$workdir"

# Fedora's base image has no rpmbuild; it is installed in a throwaway container that only packages
# the files above. The build tree stays in the container; only the RPM is handed back, owned by the
# runner's user.
image=fedora:42
package="crow-$version-$platform.rpm"
docker run --rm --volume "$workdir:/work" "$image" bash -euc '
  dnf -y -q install rpm-build >/dev/null
  rpmbuild -bb --define "_topdir /tmp/rpmbuild" --define "crow_version $1" \
    --define "crow_files /work/files" /work/crow.spec
  built=(/tmp/rpmbuild/RPMS/"$4"/crow-*.rpm)
  ((${#built[@]} == 1)) || { echo "expected one RPM, found ${#built[@]}" >&2; exit 1; }
  cp "${built[0]}" "/work/$3"
  chown "$2" "/work/$3"
' bash "$rpm_version" "$(id -u):$(id -g)" "$package" "$machine"

for system in "$image" almalinux:8; do
  docker run --rm --volume "$workdir:/work:ro" "$system" bash -euc '
    dnf -y -q install "/work/$1" >/dev/null
    test "$(rpm -q --qf "%{VERSION}" crow)" = "$2"
    test "$(crow --version)" = "crow $3"
    test -x /usr/bin/crow-pty
    test -f /usr/share/kio/servicemenus/crow-open-folder.desktop
    grep -qx "MimeType=x-scheme-handler/crow;" /usr/share/applications/crow-url-handler.desktop
    test -f /usr/share/mime/packages/crow.xml
    test -f /usr/share/icons/hicolor/scalable/mimetypes/application-x-crow-project.svg
    test -f /usr/share/nemo/actions/crow-open-current-folder.nemo_action
    test -f /usr/share/licenses/crow/LICENSE
  ' bash "$package" "$rpm_version" "$version"
done

install -Dm644 "$workdir/$package" "$release_dir/bundle/rpm/$package"
