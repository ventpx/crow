<p align="center">
  <img src="./crates/crow-app/assets/icon.svg" alt="crow" width="128" />
</p>

<h1 align="center">crow</h1>

<p align="center">
  更轻、更快、更顺手的桌面编辑器。
</p>

<p align="center">
  <a href="./README.md">English</a> | 简体中文
</p>

<p align="center">
  <a href="./LICENSE"><img alt="License" src="https://img.shields.io/badge/License-GPL--3.0--or--later-blue" /></a>
  <a href="https://github.com/DEEIX-AI/cpui"><img alt="Built with CPUI" src="https://img.shields.io/badge/Built%20with-CPUI-6e40c9" /></a>
  <img alt="Rust" src="https://img.shields.io/badge/Rust-2024-b7410e" />
  <img alt="Platforms" src="https://img.shields.io/badge/Platforms-macOS%20%7C%20Linux%20%7C%20Windows-555" />
</p>

## 概述

crow 是使用 Rust 开发的桌面编辑器，使用项目内的 GPU 渲染器，按视口绘制大文件，在原生窗口中处理键盘和指针输入。

下表是上游版本在 macOS 上的测量结果，作为本次渲染迁移的性能参照。

| 指标 | 结果 |
| --- | --- |
| 冷启动到第一帧 | 95 ms |
| 打开 100 MB 文件时的内存占用 | 35 MB |
| 打开 3.9 GB、4100 万行的文件 | 154 ms |
| 按键到画面更新 | 1.0 ms |
| 滚动时每帧耗时 | 0.6 ms |

可运行 `cargo xtask bench` 测量 GPU 版本在本机的性能。

## 功能

| 方面 | 能力 |
| --- | --- |
| 编辑 | 多光标、查找替换、拆分窗格、系统输入法、GB 级文件中流畅滚动、交互式颜色选择器，以及可用于预览、文件树和 Git 日志的 Vim 模式 |
| 语法 | 常见编程语言、标记语言、数据和配置格式的高亮，以及不依赖语言服务器的跳转定义和查找用法 |
| LSP | 语言服务器协议支持：补全、悬停提示、诊断、内联提示、跳转定义、查找引用、重命名和代码操作，支持内置及项目级自定义服务器 |
| 格式化 | 在设置中为语言选择 rustfmt、Prettier、Black、Ruff、gofmt 等工具后即可格式化 |
| 预览 | 支持实时编辑、大纲、公式和 Mermaid 图的 Markdown 预览，以及图片、SVG、PDF 和 LaTeX（macOS 和 Windows；Linux 上预览 PDF 需安装 poppler-utils）、Word 文档、表格，随时切回源代码 |
| Git | 多仓库与工作树支持、并排差异（词级高亮）、在一个标签页中查看全部未提交的更改、暂存区或勾选提交、按块暂存、推送、含分支树与工作区对比的提交图、逐行追溯 |
| 项目 | 文件树、快速打开、遵循 `.gitignore` 与 `files.exclude` 的项目搜索，可在侧栏或对话框中使用，结果以列表或树形显示 |
| 终端 | 内置终端，支持拆分窗格、标签页组、独立浅/深色主题，自动加载项目内的 Python 虚拟环境；在 `.crow/run.json` 中保存运行配置，或在终端中直接运行当前的 Python、shell 脚本 |
| 远程 | SSH 远程：在 Linux、macOS 和 Windows 主机的目录中编辑、搜索、格式化、使用 Git 和终端；Windows 上可打开 WSL 发行版中的目录 |
| 插件 | 可扩展插件系统，支持自定义命令、主题、语言和语言服务器 |
| 界面 | 多套内置浅色和深色主题，支持用 JSON 文件自定义主题，完整的英文、简体中文和繁体中文界面 |
| 模块 | Git、终端、SSH 远程、LSP 和插件均可单独关闭；首次启动时在开始页设置外观、主题、语言和模块 |
| 更新 | 三个平台都有签名的应用内更新，更新后可在应用内查看更新日志 |

触摸屏上可点按按钮和定位光标、双击选词、滑动滚动、拖动滚动条和分隔条，长按 500 毫秒打开右键菜单。Windows 上的标题栏和窗口边缘也支持触摸操作，吸附效果与鼠标一致。

图片、SVG 和 PDF 预览可按住 Ctrl（macOS 为 ⌘）滚动、双指捏合，或按 Ctrl/⌘ 加 `+`、`-`、`0` 缩放，鼠标所指的位置保持不动。放大后滚动或拖动查看，双击恢复适应窗口。

要让某个项目的 Python 文件使用 Pyright，可在该目录的 `.crow/config.json` 中写入 `{"lsp":{"select":{"python":"pyright-langserver"}}}`。程序名从该语言已配置的命令中选，未配置命令时可选内置服务器。要使用项目自己环境中安装的服务器（`.venv`、`node_modules/.bin` 等），可将值写为 `"environment"`。首次启动选中的服务器时，Crow 会请你确认。名称无法识别时，Crow 自动改用默认服务器并显示警告。

在「设置 › 插件 › 浏览」中从 Winc 官方获取插件列表。安装时，Crow 从 GitHub 下载列表指定的提交，校验所选插件的文件，仅安装这个插件。通过列表安装的插件按收录版本检查更新。

手动安装时，在「添加插件」中选择 Git 地址、文件夹或 ZIP 压缩包。仓库中的插件位于 `plugins/<目录>/plugin.json`，可以选择仓库根目录、其中的 `plugins/` 目录或单个插件目录，也支持 GitHub 源码 ZIP。来源包含多个插件时，可选择需要安装的插件。从 Git 地址安装的插件按仓库默认分支检查更新，文件夹和 ZIP 安装通过重新安装新副本更新。

## 平台

| 平台 | 要求 | 安装包 |
| --- | --- | --- |
| macOS | macOS 11 及以上，Apple 芯片或 Intel | 磁盘映像 |
| Linux | x86_64 或 ARM64，glibc 2.28 及以上，X11 或 Wayland | AppImage、deb、rpm、Arch 软件源 |
| Windows | Windows 10 1809 及以上，x86_64 或 ARM64 | NSIS、MSI、便携 ZIP |

便携 ZIP 把设置和状态保存在 `crow.exe` 旁边的 `data` 目录中，没有该目录时保存在用户目录中。

## 命令行

```bash
crow .                  # 打开当前目录
crow -a .               # 将当前目录添加到当前窗口
crow file.rs:12:5       # 打开文件并跳到指定的行和列
crow file.rs 12 5       # 行列号也可分开写，与已有文件或目录同名时优先按路径打开
crow --wait file        # 等标签页关闭后再退出，例如作为 Git 的编辑器
cargo build 2>&1 | crow -   # 读取标准输入
```

macOS 可从应用菜单安装 `crow` 命令；AppImage 可从命令面板安装。

macOS 上的应用由系统启动，不继承 shell 的环境变量；需要保留时使用 `crow --new-instance`。

## 从源代码构建

需要 Rust 1.99.1，`rust-toolchain.toml` 会自动选用工具链。

```bash
cargo build --release --locked -p crow -p crow-pty
./target/release/crow .
```

Windows 上运行 `.\target\release\crow.exe .`。

版本同步、签名配置和发布流程见[发布说明](release/README.md)。

## 开发

```bash
cargo xtask test                    # 在 macOS 和 Linux 上只测和 HEAD 相比改动涉及的 crate
cargo xtask test --all              # 在 macOS 和 Linux 上测试整个 workspace
cargo clippy --workspace --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
cargo xtask bench                   # 测启动、内存、滚动，对照性能预算
```

在 Windows 上，运行 `cargo test --workspace --locked --no-fail-fast` 测试整个 workspace。

窗口由 winit 管理，绘制和合成由仓库内的 GPU 渲染器执行。运行编辑器和渲染测试需要硬件 GPU，macOS 使用 Metal，Windows 使用 Direct3D 12，Linux 使用 Vulkan。见 [渲染设计与验证规范](design/crow-gpu-rendering.md)。

代码按 crate 分层：

| crate | 职责 |
| --- | --- |
| `crow-core` | 文本、编辑、撤销、差异等与界面无关的基础 |
| `crow-syntax` | 语法高亮：内置 `limn` 语法与运行时混合 DFA 语言定义 |
| `crow-search` | 项目搜索、`.gitignore` 与 `files.exclude` 过滤、后台搜索工作线程 |
| `crow-lsp` | 语言服务器协议客户端、服务生命周期与协议类型 |
| `crow-editor` | 文档、文件树、Git、格式化等编辑器逻辑 |
| `crow-emoji` | Emoji 元数据与查找表 |
| `crow-vim` | Vim 模式的无界面部分：按键记法、命令表、命令的解析与求值 |
| `crow-backend` | 文件系统的访问入口，区分本机路径与远端主机上的路径 |
| `crow-server` | 运行在远端主机上的服务进程，经 SSH 为本机执行文件操作 |
| `crow-watch` | 在文件所在的机器上监视目录（WSL 发行版内、远端主机上） |
| `crow-preview` | 图片、SVG、Markdown、PDF、Word 文档、表格预览 |
| `crow-typeset` | Markdown 预览的排版 |
| `crow-pty` | 终端仿真和伪终端的辅助进程 |
| `crow-config` | 配置和状态文件 |
| `crow-i18n` | 界面文案（Fluent 语言包） |
| `crow-version` | 产品版本号，取自 `VERSION` 文件 |
| `crow-app` | 应用本体：窗口、事件、各个界面 |
| `crow` | 可执行文件的入口，只调用 `crow-app` |
| `xtask` | 开发自动化：测试、基准、打包 |

## 参与贡献

欢迎贡献。提交合并请求前请阅读 [CONTRIBUTING.md](.github/CONTRIBUTING.md)，合并请求请提到 `dev` 分支。所有贡献者都要签署[贡献者许可协议](.github/CLA.md)，并遵守[行为准则](.github/CODE_OF_CONDUCT.md)。报告安全漏洞见 [SECURITY.md](.github/SECURITY.md)。

## 许可证

crow 以 [GNU General Public License v3.0 or later](LICENSE)（GPL-3.0-or-later）授权；0.2.0 之前的版本以 Apache License 2.0 授权。另见 [NOTICE](NOTICE)。
