# Releasing crow

Every merge into `main` is a release. It creates the annotated tag `v<version>`, explicitly
dispatches the Release workflow on that tag, builds six native targets, and assembles one
**draft** GitHub Release. A maintainer reviews and publishes the draft. No platform job uploads
directly to a Release.

Raise the version on `dev` before opening the pull request into `main`: its "Release version" check
fails while the version is already tagged, and a push to `main` with such a version fails instead
of releasing it again. To retry a failed build, rerun the Release workflow on the existing tag.

## Layout

| Path | Contents |
| --- | --- |
| `.github/workflows/release-tag.yml` | Tags each merge into `main` and starts the Release workflow |
| `.github/workflows/release.yml` | Entry point: prepare, the six platform builds, and the draft |
| `.github/workflows/release-arch-repo.yml` | Stages the signed Arch repository after a stable release is published |
| `.github/workflows/release-{prepare,macos,linux,windows}.yml` | Reusable jobs called by `release.yml` |
| `.github/actions/build-setup/` | Shared source check and toolchain setup; pins the release Rust version |
| `release/macos/` | `package.sh` (app, dmg, appcast), `verify.sh`, and Apple signing setup |
| `release/linux/` | `package.sh` (AppImage and deb), the glibc baseline (`baseline.*`), pinned packaging tools, desktop entry and AppRun |
| `release/linux/arch/` | Arch package recipe, repository staging and installer template |
| `release/windows/` | `package.ps1` (NSIS, MSI, portable zip), `sign.ps1`, `signpath.ps1`, `verify.ps1`, installer templates |
| `release/common/` | Shared by all platforms: version, build config, update signing, remote servers, asset staging, publication |

## Version and source

The release version is the single line of the `VERSION` file at the repository root. To prepare a
version, edit that file, commit it, then merge into `main`. The program reads the same file at
compile time through the `crow-version` crate.

The crates themselves carry no version: Cargo hashes a package's version into its build
artifacts, so a version in `Cargo.toml` would rebuild every crate from scratch on each release and
leave the old artifacts in `target`. `Cargo.lock` therefore does not change with the release
version. The Release workflow rejects a `Cargo.lock` that does not match `Cargo.toml`, a tag that
does not equal `v<version>`, a checkout that differs from the workflow's immutable commit, or a
tag that moved after the build began.

The Release workflow can also be dispatched manually. With `release_tag` set, a branch-context request
dispatches a new run on that existing tag. With no tag selected, a branch run builds downloadable
Actions artifacts and does not create a Release. The builds sign the update feed, so a branch run
needs that branch added to the `release` environment's deployment branches first. An existing
version tag is not recreated; rerun the Release workflow on that tag to retry a failed build.

## Signing configuration

Store the fork’s private values as **Secrets**
of the `release` environment (**Settings → Environments → release**), not as repository Secrets,
Variables or committed files. The environment admits only `v*` tags and needs a maintainer's
approval, so a workflow changed on a branch cannot read the keys. Each release run waits for that
approval before the platform builds start, and the Arch repository run waits again.

| Secrets | Purpose |
| --- | --- |
| `CROW_UPDATE_PRIVATE_KEY` | Required: contents of a current Sparkle exported key file, base64 encoding a 32-byte Ed25519 seed |
| `SIGN_AND_NOTARIZE_SCRIPT_URL`, `SIGN_AND_NOTARIZE_BASE_URL`, `SIGN_AND_NOTARIZE_API_TOKEN`, `SIGN_AND_NOTARIZE_HELPER_URL` | Optional external Apple signing provider; configure all four together |
| `SIGN_AND_NOTARIZE_HTTP_PROXY`, `SIGN_AND_NOTARIZE_HTTPS_PROXY` | Optional proxy URLs for downloading and running the external Apple signing script for both the app and DMG. Set either or both to override `HTTP_PROXY` and `HTTPS_PROXY` respectively, including their lowercase equivalents. |
| `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_ID`, `APPLE_PASSWORD` | Optional local Apple Developer ID provider; certificate is a base64-encoded P12 |
| `SIGNPATH_API_TOKEN` | Optional Windows Authenticode provider via [SignPath](https://signpath.io); pair with `release` environment Variables `SIGNPATH_ORGANIZATION_ID`, `SIGNPATH_PROJECT_SLUG`, and optional `SIGNPATH_SIGNING_POLICY` (defaults to `release-signing`) |
| `WINDOWS_CERTIFICATE`, `WINDOWS_CERTIFICATE_PASSWORD` | Optional local Windows Authenticode provider; certificate is a base64-encoded PFX |

The four external signing Secrets already configured for crow retain their original names and
meaning. A complete external provider takes priority over local Apple credentials, and a complete
SignPath configuration takes priority over a local Windows PFX certificate (signing `crow.exe` and
`crow-pty.exe` via the `crow-binaries` artifact configuration before packaging, then signing the
NSIS and MSI installers via `crow-installers`). Partial provider configuration fails; with no Apple
provider, packages are ad-hoc signed. Without a Windows signing provider, installers are unsigned.
Updater signatures remain mandatory on every platform.

`CROW_UPDATE_PRIVATE_KEY` is a **Sparkle seed** that signs every update package and appcast. Store
it in the `release` environment; it is never shared with other projects. With the pinned Sparkle
tools, generate a dedicated crow key and export it using
`generate_keys --account io.github.ventpx.crow`, followed by
`generate_keys --account io.github.ventpx.crow -x <private-key-file>`. Use the exported file's contents as
the Secret; do not commit it. Older 96-byte Sparkle exports are rejected.
Keep this key across releases: an installed application trusts the public key embedded in its build.

Set the fork’s release variables before running its packaging workflows.

| Variable | Purpose |
| --- | --- |
| `CROW_UPDATE_BASE_URL` | HTTPS base URL controlled by the publisher for stable signed appcasts and update packages. Prereleases use its `/beta` subdirectory. |
| `CROW_DEB_MAINTAINER` | Name and email used in the Debian package’s Maintainer field, in `Name <email>` format. |
| `CROW_RELEASE_NOTES_BASE_URL` | Optional HTTPS base URL serving localized Markdown release notes. The GitHub Releases link is available in every build. |

The build derives `CROW_UPDATE_PUBLIC_KEY` from the signing seed and `CROW_UPDATE_CHANNELS` from the base
URL and version. Custom builds may also set `CROW_WEBSITE_URL`, `CROW_COMMUNITY_URL` and
`CROW_SPONSOR_URL` to show their own HTTPS links in About.

## Artifacts and updates

| Platform | Release filenames, prefixed with `crow-<version>-` |
| --- | --- |
| macOS Apple silicon | `macos-arm64.dmg` |
| macOS Intel | `macos-x64.dmg` |
| Linux x86_64 | `linux-x64.AppImage`, `linux-x64.deb`, `linux-x64.rpm` |
| Linux ARM64 | `linux-arm64.AppImage`, `linux-arm64.deb`, `linux-arm64.rpm` |
| Windows x86_64 | `windows-x64-setup.exe`, `windows-x64.msi`, `windows-x64-portable.zip` |
| Windows ARM64 | `windows-arm64-setup.exe`, `windows-arm64.msi`, `windows-arm64-portable.zip` |

All packages include the terminal helper. macOS and Linux packages do not include the remote
servers, the programs Crow uploads to an SSH host; Windows packages bundle only the
matching-architecture Linux server (`crow-server-Linux-x86_64` or `crow-server-Linux-aarch64`)
so WSL workspaces work offline. The **Remote servers** jobs build them once for every host system, each
build records their sizes and SHA-256 (`CROW_REMOTE_SERVERS`, from `release/common/servers.mjs`),
and they become six release assets of their own, `crow-server-<version>-<system>`
(`Linux-x86_64`, `Linux-aarch64`, `Darwin-arm64`, `Darwin-x86_64`, `Windows-x86_64`,
`Windows-aarch64`). When a host lacks the current server, the app looks for it in its install
location (or `CROW_SERVER_DIR`, for a distribution that packages the servers itself), then in its
cache, and otherwise downloads that one from the fork’s GitHub Release for the exact version and checks it against the record.
macOS containers use the same final app and retain the
macOS 11 minimum. Linux programs are compiled in a manylinux_2_28 image (`release/linux/baseline.sh`),
so they need glibc 2.28 or newer whatever the runner has; `verify-baseline.sh` fails the build when
a program needs a newer one, and the deb declares the same version. Each architecture is compiled
and packaged on a runner of its own kind. The rpm wraps the same binaries in a Fedora container:
rpmbuild derives the glibc requirement, and the window system libraries loaded at run time are
required by soname, so it installs on Fedora 40 or newer, RHEL 8 or newer and openSUSE Tumbleweed;
it is installed into AlmaLinux 8, which has glibc 2.28, as part of the build. Debian and RPM
prerelease versions use `~` so the final release sorts after its betas.
Stable `X.Y.Z` releases also include `crow-<version>-1-x86_64.pkg.tar.zst` and
`crow-<version>-1-aarch64.pkg.tar.zst`, each built from the Linux binaries of its architecture.
Arch Linux ARM has no official container image, so the aarch64 package is built and verified in
one imported from its root filesystem, whose signature is checked against the fingerprint of its
build system key. The Arch packages use pacman for updates.

Each release also has six signed appcasts for the in-app updater: `appcast-macos-arm64.xml`,
`appcast-macos-x86_64.xml`, `appcast-linux.xml` (x86_64), `appcast-linux-arm64.xml`,
`appcast-windows.xml` (x86_64), and `appcast-windows-arm64.xml`. They list the dmg, the
AppImage, and the NSIS and MSI installers, each with its EdDSA signature; the deb, the rpm and the
portable zip are downloads only. Installs that cannot update themselves (deb, rpm, the Arch
package, the portable zip) still read their platform's appcast and only notify: the update button
opens the downloads page, or suggests `pacman -Syu` for the Arch package. `SHA256SUMS` covers the assets assembled before publication.

### Signed update channel

Set `CROW_UPDATE_BASE_URL` to the HTTPS directory the publisher controls. Stable builds fetch
`<base>/appcast-<platform>.xml`, while prereleases fetch it under `<base>/beta/`. Deploy the
signed appcasts and the files they list to their channel directories. Serve the signed appcasts as
generated. The build and package signing use the same URL from `release/common/config.mjs`.

Publish the six remote server files with the corresponding GitHub Release. Older crow builds
retrieve their own server from their release tag when needed for a new SSH host.

When `CROW_RELEASE_NOTES_BASE_URL` is configured, the app can display `en.md` and `zh-cn.md` from that
directory. Each version starts with a `## <version> · <date>` line. Complete release notes can also
be opened in GitHub Releases.

Windows NSIS installations are per-user; MSI installations are per-machine and use the fixed
UpgradeCode `0D027689-D729-590E-8002-7A62D5EC09A5`. Do not change it between releases. Each installer
writes `crow-installation` beside the executable. The updater selects the matching NSIS/MSI
enclosure, verifies its signature, waits for the app to exit, installs silently, and restarts only
when requested. MSI updates request elevation when required. Portable Windows and deb installations
continue to use manual or package-manager updates.

### Signed Arch repository

The **Release · Sign Arch repository** workflow stages `ventpx-crow` for stable published releases
when the publisher sets `CROW_ARCH_REPO_BASE_URL` to the chosen HTTPS directory. Configure these
secrets in the `release` environment.

| Name | Value |
| --- | --- |
| `CROW_ARCH_SIGNING_PRIVATE_KEY` | Passphrase-protected OpenPGP signing key exported with `gpg --armor --export-secret-keys <fingerprint>` |
| `CROW_ARCH_SIGNING_PASSPHRASE` | Passphrase for the Arch signing key |
| `CROW_ARCH_SIGNING_FINGERPRINT` | Full 40-digit uppercase fingerprint without spaces |

Download `crow-arch-repo-<tag>.zip` from the GitHub release and deploy its contents to the configured
directory. Deploy in version order. Upload the versioned packages and their signatures before
publishing the indexes and matching signatures together. Provide the generated `install-arch.sh`
and publish the full signing fingerprint when the repository is ready. The installer verifies
the signing fingerprint and supports x86_64 and aarch64 Arch environments.

For local signing, set `GH_REPO` to the release repository’s `owner/name`, set
`CROW_ARCH_REPO_BASE_URL` and the fingerprint, then run
`bash release/linux/arch/prepare-repo.sh --tag v1.2.3 --out target/crow-arch-v1.2.3` on an Arch
machine with the signing key and an authenticated GitHub CLI.

## Verification and publication

Before uploading, macOS checks both container contents, architectures, minimum system versions,
signatures and notarization where configured. Linux checks the newest glibc symbol the programs
need, the AppImage for bundled Wayland libraries, inspects the deb, installs the rpm in clean
containers, and installs the stable Arch packages in clean containers. Windows checks
signatures and exercises NSIS/MSI installation and the update launcher using paths containing spaces.

The single publication job requires all six verified target artifacts. It refuses missing,
duplicate or unexpected assets, multiple drafts for the tag, and replacing an already published
Release. Retrying a draft replaces the same expected asset names. Publishing remains a manual
action after reviewing the draft, release notes and checksums.
