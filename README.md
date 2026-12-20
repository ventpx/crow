<p align="center">
  <img src="./crates/crow-app/assets/icon.svg" alt="crow" width="128" />
</p>

<h1 align="center">crow</h1>

<p align="center">
  A lighter, faster, more comfortable desktop editor.
</p>

<p align="center">
  English | <a href="./README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  <a href="./LICENSE"><img alt="License" src="https://img.shields.io/badge/License-GPL--3.0--or--later-blue" /></a>
  <a href="https://github.com/DEEIX-AI/cpui"><img alt="Built with CPUI" src="https://img.shields.io/badge/Built%20with-CPUI-6e40c9" /></a>
  <img alt="Rust" src="https://img.shields.io/badge/Rust-2024-b7410e" />
  <img alt="Platforms" src="https://img.shields.io/badge/Platforms-macOS%20%7C%20Linux%20%7C%20Windows-555" />
</p>

## Overview

crow is a desktop editor written in Rust with a project-local GPU renderer. It edits large files using viewport-based drawing and handles keyboard and pointer input in its native window.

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
| Editing | Multiple cursors, find and replace, split panes, native input methods, smooth scrolling in gigabyte-sized files, interactive color picker, and a Vim mode that also works in previews, the file tree, and Git logs |
| Syntax | Highlighting for common programming, markup, data, and configuration languages, with lightweight go-to-definition and find usages that need no language server |
| LSP | Language Server Protocol support with completions, hover, diagnostics, inlay hints, go-to-definition, find references, rename, and code actions, using built-in or project-selected servers |
| Formatting | Choose a formatter per language in Settings to use rustfmt, Prettier, Black, Ruff, gofmt, and other external tools |
| Preview | Live-editable Markdown with outline, math, and Mermaid diagrams, plus images, SVG, PDF and LaTeX (macOS and Windows, and PDF on Linux with poppler-utils), Word documents, and spreadsheets, with the source one click away |
| Git | Multi-repository support, worktrees, side-by-side diffs with word-level highlights, all uncommitted changes in one tab, staging area or checkbox commits, hunk staging, push, commit graph with branch tree and working-tree comparison, and blame |
| Project | A file tree, quick open, and project search that follows `.gitignore` and `files.exclude`, in the sidebar or a dialog, with results as a list or a tree |
| Terminal | An integrated terminal with split panes, tab groups, independent light/dark theme, and automatic project Python environments; save run configurations in `.crow/run.json`, or run the current Python or shell script in the terminal |
| Remote | SSH remote: edit, search, format, use Git, and open terminals in folders on Linux, macOS and Windows hosts; on Windows, open folders in WSL distributions |
| Plugins | Extensible plugin system for custom commands, themes, languages, and language servers |
| Interface | Built-in light and dark themes, custom themes from JSON files, and a complete interface in English, Simplified Chinese, and Traditional Chinese |
| Modules | Git, the terminal, SSH remote, LSP, and plugins can each be turned off; the start page sets up appearance, theme, language, and modules on first launch |
| Updates | Signed in-app updates on all three platforms, with the release notes shown after each update |

On touchscreens, tap to press buttons and place the caret, double-tap to select a word, swipe to scroll, drag scrollbars and dividers, and hold for 500 ms to open the context menu. On Windows, the title bar and window edges also respond to touch, with the same snapping as the mouse.

Image, SVG, and PDF previews zoom with Ctrl (⌘ on macOS) and the wheel, a pinch, or Ctrl/⌘ with `+`, `-`, and `0`, keeping the point under the pointer in place. Scroll or drag to pan, and double-click to fit the window again.

To use Pyright for Python in one project, put `{"lsp":{"select":{"python":"pyright-langserver"}}}` in that folder’s `.crow/config.json`. Choose a program name from the language’s configured commands, or from its built-in servers if no commands are configured. To use the server installed in the project’s own environment (`.venv`, `node_modules/.bin`, and similar), use `"environment"` as the value. Crow asks for confirmation before starting the selected server. If the name isn’t recognised, Crow falls back to the default server and shows a warning.

Open **Settings › Plugins › Browse** to get the official Winc plugin list. Crow downloads the listed commit from GitHub, verifies the selected plugin’s files, and installs only that plugin. Updates follow the versions in the list.

For manual installation, choose **Add Plugin** and select a Git URL, a folder or a ZIP archive. A repository keeps its plugins in `plugins/<directory>/plugin.json`. You can select the repository, its `plugins/` folder or an individual plugin folder. GitHub source ZIPs are also supported. When a source contains several plugins, choose which ones to install. Plugins installed from a Git URL check for updates on the repository’s default branch. Folder and ZIP installations are updated by installing a new copy.

## Platforms

| Platform | Requirements | Package |
| --- | --- | --- |
| macOS | macOS 11 or later, Apple silicon or Intel | Disk image |
| Linux | x86_64 or ARM64, glibc 2.28 or later, X11 or Wayland | AppImage, deb, rpm, Arch repository |
| Windows | Windows 10 1809 or later, x86_64 or ARM64 | NSIS, MSI, portable ZIP |

The portable ZIP keeps settings and state in the `data` folder beside `crow.exe`. Without that folder, they are kept in the user profile.

## Command Line

```bash
crow .                  # open the current folder
crow -a .               # add the current folder to the current window
crow file.rs:12:5       # open a file at a line and column
crow file.rs 12 5       # line and column as separate arguments (existing paths take priority)
crow --wait file        # wait until the tab closes, for example as the Git editor
cargo build 2>&1 | crow -   # read standard input
```

On macOS, install the `crow` command from the application menu. For AppImage, use the command palette.

On macOS the app is launched by the system and does not inherit the environment of your shell. Run `crow --new-instance` to keep it.

## Building from Source

crow builds with Rust 1.99.1; `rust-toolchain.toml` selects the toolchain automatically.

```bash
cargo build --release --locked -p crow -p crow-pty
./target/release/crow .
```

On Windows, run `.\target\release\crow.exe .`.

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

crow uses winit for native windows and a project-local GPU renderer for drawing and compositing. Running the editor and its rendering tests requires a hardware GPU with Metal on macOS, Direct3D 12 on Windows, or Vulkan on Linux. See the [renderer design and verification guide](design/crow-gpu-rendering.md).

The workspace is split into crates by responsibility:

| Crate | Responsibility |
| --- | --- |
| `crow-core` | Text, editing, undo, and diffing, independent of the interface |
| `crow-syntax` | Syntax highlighting: built-in `limn` grammars and runtime hybrid-DFA language definitions |
| `crow-search` | Project search, `.gitignore` and `files.exclude` filtering, and background search workers |
| `crow-lsp` | Language Server Protocol client, server lifecycle, and protocol types |
| `crow-editor` | Editor logic: documents, file tree, Git, and formatting |
| `crow-emoji` | Emoji metadata and lookup tables |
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

## License

crow is licensed under the [GNU General Public License, version 3](LICENSE) or (at your option) any later version. Versions before 0.2.0 were released under the Apache License, Version 2.0. See [NOTICE](NOTICE).
