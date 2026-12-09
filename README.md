<p align="center">
  <img src="./crates/crow-app/assets/icon.svg" alt="crow" width="128" />
</p>

<h1 align="center">Crow</h1>

<p align="center">
  A lighter, faster, more comfortable desktop editor.
</p>

<p align="center">
  English | <a href="./README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  <a href="https://crow.si"><img alt="Website" src="https://img.shields.io/badge/Website-crow.si-black" /></a>
  <a href="https://crow.si/sponsor"><img alt="Sponsor" src="https://img.shields.io/badge/Sponsor-%E2%9D%A4-ea4aaa" /></a>
  <a href="./LICENSE"><img alt="License" src="https://img.shields.io/badge/License-GPL--3.0--or--later-blue" /></a>
  <a href="https://github.com/DEEIX-AI/cpui"><img alt="Built with CPUI" src="https://img.shields.io/badge/Built%20with-CPUI-6e40c9" /></a>
  <img alt="Rust" src="https://img.shields.io/badge/Rust-2024-b7410e" />
  <img alt="Platforms" src="https://img.shields.io/badge/Platforms-macOS%20%7C%20Linux%20%7C%20Windows-555" />
</p>

<p align="center">
  <a href="https://crow.si/downloads"><img alt="Download Crow" src="./.github/assets/download-en.svg" /></a>
</p>

## Overview

crow is a desktop editor built with Rust and [CPUI](https://github.com/DEEIX-AI/cpui), our own UI toolkit. It edits large files using viewport-based drawing and handles keyboard and pointer input in its native window.

Crow is pronounced /wɪŋk/, like *wink*. 

The upstream macOS measurements below are the reference for this renderer migration.

| Measure | Result |
| --- | --- |
| Cold start to first frame | 95 ms |
| Memory with a 100 MB file open | 35 MB |
| Opening a 3.9 GB file with 41 million lines | 154 ms |
| Keystroke to frame | 1.0 ms |
| Frame time while scrolling | 0.6 ms |

Use `cargo xtask bench` to measure the GPU build on your hardware.

## Features

| Area | Capabilities |
| --- | --- |
| Editing | Multiple cursors, find and replace, split panes, native input methods, smooth scrolling in gigabyte-sized files, and a Vim mode that also works in previews, the file tree, and Git logs |
| Syntax | Highlighting for common programming, markup, data, and configuration languages, with lightweight go-to-definition and find usages that need no language server |
| Formatting | Whole-file formatting through rustfmt, Prettier, Black, Ruff, gofmt, and other external tools |
| Preview | Markdown with math and Mermaid diagrams, images, SVG, PDF and LaTeX (macOS and Windows, and PDF on Linux with poppler-utils), Word documents, and spreadsheets, with the source one click away |
| Git | Side-by-side diffs with word-level highlights, all uncommitted changes in one tab, staging by hunk, committing selected lines, push, a commit graph, and blame |
| Project | A file tree, quick open, and project search that follows `.gitignore`, in the sidebar or a dialog, with results as a list or a tree |
| Terminal | An integrated terminal with split panes and tab groups that loads project Python environments automatically; save run configurations in `.crow/run.json`, or run the current Python or shell script in the terminal |
| Remote | SSH remote: edit, search, format, use Git, and open terminals in folders on Linux, macOS and Windows hosts; on Windows, open folders in WSL distributions |
| Interface | Sixteen built-in light and dark themes, your own themes from JSON files, and a complete interface in English and Simplified Chinese |
| Modules | Git, the terminal, and SSH remote can each be turned off; the start page sets up appearance, theme, language, and modules on first launch |
| Updates | Signed in-app updates on all three platforms, with the release notes shown after each update |

On touchscreens, tap to press buttons and place the caret, double-tap to select a word, swipe to scroll, drag scrollbars and dividers, and hold for 500 ms to open the context menu. On Windows, the title bar and window edges also respond to touch, with the same snapping as the mouse.

Image, SVG, and PDF previews zoom with Ctrl (⌘ on macOS) and the wheel, a pinch, or Ctrl/⌘ with `+`, `-`, and `0`, keeping the point under the pointer in place. Scroll or drag to pan, and double-click to fit the window again.

## Platforms

| Platform | Requirements | Package |
| --- | --- | --- |
| macOS | macOS 11 or later, Apple silicon or Intel | Disk image, Homebrew |
| Linux | x86_64 or ARM64, glibc 2.28 or later, X11 or Wayland | AppImage, deb, rpm, Arch repository |
| Windows | Windows 10 1809 or later, x86_64 or ARM64 | NSIS, MSI, portable ZIP, winget, Scoop |

Download crow from [crow.si](https://crow.si/downloads); every version is on [GitHub Releases](https://github.com/DEEIX-AI/Crow/releases). crow is developed and tested mainly on macOS.

On macOS, crow is also available through Homebrew, and Homebrew installs update in the app.

```sh
brew install --cask crow
```

On Windows, crow is also available through winget and Scoop. winget installs update in the app; Scoop installs update with `scoop update crow`.

```powershell
winget install DEEIX-AI.Crow
scoop bucket add extras; scoop install extras/crow
```

On Arch Linux and Arch-based distributions such as CachyOS and Omarchy (x86_64), install crow from the official repository; it then updates with `sudo pacman -Syu`.

```bash
sudo pacman -S crow
```

To use the signed crow repository instead, which also serves Arch Linux ARM (aarch64), run this command. It adds the repository ahead of the others so that pacman installs and updates crow from it; running it again reorders an earlier setup.

```bash
curl --proto '=https' --tlsv1.2 -fLO https://crow.si/releases/arch/install-arch.sh && sudo bash install-arch.sh
```

The portable ZIP keeps settings and state in the `data` folder beside `crow.exe`. Without that folder, they are kept in the user profile.

## Command Line

```bash
crow .                  # open the current folder
crow -a .               # add the current folder to the current window
crow file.rs:12:5       # open a file at a line and column
crow --wait file        # wait until the tab closes, for example as the Git editor
cargo build 2>&1 | crow -   # read standard input
```

Homebrew, the Windows installers, winget, Scoop, and the deb, rpm, and Arch packages put `crow` on `PATH`; the portable ZIP does not. On macOS, choose **Crow → Install crow Command…** in the menu bar or run **Shell Command: Install crow Command** from the command palette; for the AppImage, use the command palette.

On macOS the app is launched by the system and does not inherit the environment of your shell. Run `crow --new-instance` to keep it.

## Building from Source

crow builds with Rust 1.99.1; `rust-toolchain.toml` selects the toolchain automatically.

```bash
cargo run --release                 # build and run
cargo run --release -- <path>       # open a file or folder
```

For versioning, signing configuration and release workflows, see [Releasing crow](release/README.md).

## Development

```bash
cargo xtask test                    # test the crates changed since HEAD on macOS and Linux
cargo xtask test --all              # test the whole workspace on macOS and Linux
cargo clippy --workspace --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
cargo xtask bench                   # measure startup, memory, and scrolling against budgets
```

On Windows, use `cargo test --workspace --locked --no-fail-fast` to test the whole workspace.

Crow uses winit for native windows and a project-local GPU renderer for drawing and compositing. Running the editor and its rendering tests requires a hardware GPU with Metal on macOS, Direct3D 12 on Windows, or Vulkan on Linux. See the [renderer design and verification guide](design/crow-gpu-rendering.md).

The workspace is split into crates by responsibility:

| Crate | Responsibility |
| --- | --- |
| `crow-core` | Text, editing, undo, and diffing, independent of the interface |
| `crow-syntax` | Syntax highlighting: language definitions compiled ahead of time into DFA tables |
| `crow-editor` | Editor logic: documents, file tree, search, Git, and formatting |
| `crow-vim` | Vim mode without the interface: key notation, the command table, parsing, and evaluation |
| `crow-backend` | File system access for local paths and for paths on remote hosts |
| `crow-server` | The server process that runs on a remote host and serves file operations over SSH |
| `crow-watch` | Watches folders on the machine that holds them (WSL distributions, remote hosts) |
| `crow-preview` | Previews for images, SVG, Markdown, PDF, Word documents, and spreadsheets |
| `crow-typeset` | Layout for the Markdown preview |
| `crow-pty` | Terminal emulation and the pseudo-terminal helper process |
| `crow-config` | Configuration and state files |
| `crow-i18n` | Interface strings (Fluent bundles) |
| `crow-version` | The product version, read from the `VERSION` file |
| `crow-app` | The application: windows, events, and views |
| `crow` | The executable's entry point, which only calls into `crow-app` |
| `xtask` | Development automation: tests, benchmarks, and packaging |

## Contributing

Contributions are welcome. Please read [CONTRIBUTING.md](.github/CONTRIBUTING.md) before you open a pull request, and open it against the `dev` branch. All contributors sign the [Contributor License Agreement](.github/CLA.md) and follow the [Code of Conduct](.github/CODE_OF_CONDUCT.md). To report a vulnerability, see [SECURITY.md](.github/SECURITY.md).

## Sponsorship

Crow is free and open source. Thank you to every sponsor: your support goes into developing and maintaining Crow.

- **Individuals:** monthly on Afdian, or once with WeChat Pay
- **Companies:** open to sponsorship and partnerships; please say what you have in mind when you write
- **Infrastructure:** CI runners, servers and other resources

To sponsor as an individual, visit [crow.si/sponsor](https://crow.si/sponsor), or:

<details>
<summary>Afdian and WeChat Pay</summary>
<br>

Afdian: [afdian.com/a/chenyme](https://afdian.com/a/chenyme)

<img src="https://crow.si/sponsor/wechat.jpg" alt="WeChat Pay QR code" width="220">

</details>

For company or infrastructure sponsorship, write to [support@deeix.com](mailto:support@deeix.com) or [chenyme03@gmail.com](mailto:chenyme03@gmail.com).

Want to be listed as a sponsor? Email [support@deeix.com](mailto:support@deeix.com) your name, and a message if you like.

## Contact

- Website: [crow.si](https://crow.si)
- Email: [support@deeix.com](mailto:support@deeix.com)
- Telegram: [t.me/deeix_chat](https://t.me/deeix_chat)
- QQ group: 260867503
- X: [@DEEIX_AI](https://x.com/DEEIX_AI)

<img src="./.github/assets/qq-group.jpg" alt="QR code for QQ group 260867503" width="200" />

## Links

- [CPUI](https://github.com/DEEIX-AI/cpui)
- [Rust](https://www.rust-lang.org)
- [DEEIX AI](https://deeix.com)
- [LINUX DO](https://linux.do)

## License

crow is licensed under the [GNU General Public License, version 3](LICENSE) or (at your option) any later version. Versions before 0.2.0 were released under the Apache License, Version 2.0. See [NOTICE](NOTICE).
