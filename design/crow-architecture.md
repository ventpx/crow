# Crow 架构分析

分析基线为 `dev` 的 [`582dcfd8`](https://github.com/DEEIX-AI/Crow/tree/582dcfd895fad86b38fa121b14ef4d1bbfa3e4e2)，仓库版本 `0.2.441`。本文记录该上游版本的实现及关键设计取舍。本分支的硬件 GPU 后端、预览资源和验收入口见 [当前渲染架构](crow-gpu-rendering.md)。后续改造的行为、接口和验收约定见 [Crow 重构规范](crow-refactor-spec.md)。

## 1. 设计取舍

- **首帧尽早可用。** 入口完成 CLI 分流、读取最初所需的配置和文档，再建窗口。普通运行时，切换到待读标签会异步读取。短暂保留上一帧，等待较长时展示进度。测量模式隔离会话、最近记录和备份 I/O。依据 [入口](../crates/crow-app/src/lib.rs)、[运行时加载](../crates/crow-app/src/app/workspace/loading.rs)。
- **交互成本跟随视口。** 文本绘制从可见显示行反查源文件片段。折叠、软换行、行号栏、字形整形和高亮分别计算。大文件使用磁盘原文和片段表，避免把全文变成内存里的 Rope。高亮、括号和查找使用预算或时间片。依据 [文本区绘制](../crates/crow-app/src/view/editor/area.rs)、[大文件](../crates/crow-editor/src/document/large.rs)、[帧调度](../crates/crow-app/src/app/lifecycle/window.rs)。
- **界面线程统一处理交互。** 窗口、编辑及焦点状态在事件循环里推进，任务按需进入后台线程池或独立阻塞线程，结果经带窗口目标的事件返回。较旧任务用票据或版本检查丢弃。少数本地保存路径为了立即拿到结果仍走同步逻辑。依据 [窗口路由](../crates/crow-app/src/crow.rs)、[工作线程池](../crates/crow-editor/src/background.rs)、[结果票据](../crates/crow-app/src/app/tickets.rs)、[保存路径](../crates/crow-app/src/app/workspace/background_save.rs)。
- **复用系统工具和平台接口。** Git 通过系统 `git` 保留 hooks、凭据和配置的行为，并对仓库信任做检查。远端通过 SSH 启动服务。终端使用独立 PTY 进程。窗口在共同事件层之外保留原生菜单、输入法、窗口装饰与交互差异。依据 [Git](../crates/crow-editor/src/git.rs)、[远端](../crates/crow-backend/src/remote.rs)、[终端](../crates/crow-pty/src/lib.rs)、[平台窗口](../crates/crow-app/src/app/lifecycle/events.rs)。
- **应用绘制组件并管理命中。** 标签、列表、边栏、状态栏和菜单由应用用几何、主题和文本绘制。布局和局部组件绘图产生可交互区域。一次换皮可以只改视觉值，替换绘制栈则会触及文字测量、坐标和输入路由。依据 [绘制入口](../crates/crow-app/src/view.rs)、[命中数据](../crates/crow-app/src/app/hits.rs)、[命中优先级](../crates/crow-app/src/app/input/mouse/target.rs)。

## 2. 依赖与状态所有权

图中箭头表示主要调用或数据依赖。每个 crate 的完整直接依赖可查对应的 `Cargo.toml`。

```mermaid
flowchart TD
    Bin["crow 可执行文件"] --> Crow["Crow 进程与多窗口路由"]
    Crow --> App["每窗口 App"]
    App --> UI["layout / view / theme / keymap"]
    UI --> CPUI["cpui-render 与 cpui-icons"]
    App --> Editor["Editor / Document / Panes"]
    App --> Typeset["crow-typeset"]
    Typeset --> Preview["crow-preview"]
    Typeset --> CPUI
    Editor --> Preview
    Editor --> Core["crow-core"]
    Editor --> Syntax["crow-syntax"]
    Editor --> Search["crow-search"]
    Editor --> Config["crow-config"]
    Editor --> FS["crow-backend"]
    App --> Vim["crow-vim"]
    Vim --> Core
    App --> LSP["Crow.Shared LSP Hub / crow-lsp"]
    LSP --> LS["外部语言服务器"]
    App --> PTY["crow-pty 客户端与辅助进程"]
    PTY --> Shell["本地、SSH 或 WSL shell"]
    FS --> Server["SSH 远端 crow-server"]
    Server --> Watch["crow-watch"]
    Server --> Search
```

| crate | 当前职责与迁移边界 |
| --- | --- |
| [`crow`](../crates/crow/src/main.rs) | 桌面可执行入口，委托 `crow_app::run`。 |
| [`crow-app`](../crates/crow-app/src/lib.rs) | 启动和进程联动、窗口、焦点、输入、绘制、面板、功能编排、系统接入。依赖渲染器具体类型最多。 |
| [`crow-editor`](../crates/crow-editor/src/lib.rs) | 无绘制的编辑器状态和命令，含文档装载、磁盘协调、窗格树、文件树、查找、导航、Git、格式化。它也持有部分视图状态，例如文档滚动、折叠和预览模式。重写时可用适配器迁移，需逐项核对这些状态。 |
| [`crow-core`](../crates/crow-core/src/lib.rs) | 文本接口、字符位置、显示列、字素移动、选区、编辑事务和撤销、逐行差分。 |
| [`crow-syntax`](../crates/crow-syntax/src/lib.rs)、[`crow-search`](../crates/crow-search/src/lib.rs) | 逐行词法分析与跨行状态。文件内和项目搜索共用文本检测、编码、分行与匹配规则。 |
| [`crow-lsp`](../crates/crow-lsp/src/lib.rs)、[`crow-vim`](../crates/crow-vim/src/lib.rs) | LSP 进程与协议、位置编码。Vim 解析命令并通过 `Host` 读写宿主文本。窗口管理 LSP UI 及 Vim 对功能区的适配。 |
| [`crow-preview`](../crates/crow-preview/src/lib.rs)、[`crow-typeset`](../crates/crow-typeset/src/lib.rs) | 预览解析和部分格式光栅化。Markdown 逐块排版与源位置映射，排版层直接依赖 CPUI 的字体和 Frame。 |
| [`crow-backend`](../crates/crow-backend/src/lib.rs)、[`crow-server`](../crates/crow-server/src/main.rs)、[`crow-watch`](../crates/crow-watch/src/lib.rs) | 本地和远端文件访问。远端服务接请求并提供搜索、文件变化等入口。辅助监视进程适配需要在文件所在主机运行的场景。 |
| [`crow-pty`](../crates/crow-pty/src/lib.rs) | VT 解析、终端网格、回滚、宽度、键入编码及客户端与辅助进程的二进制协议。 |
| [`crow-config`](../crates/crow-config/src/lib.rs)、[`crow-i18n`](../crates/crow-i18n/src/lib.rs) | 用户及项目配置、状态文件、版本兼容读写。Fluent 本地化消息和语言选择。 |
| [`crow-emoji`](../crates/crow-emoji/src/lib.rs)、[`crow-version`](../crates/crow-version/src/lib.rs)、[`xtask`](../xtask/src/main.rs) | Emoji 数据与字体宽度相关判断、产品版本、测试、基准、资源处理和发布维护。 |

**进程层。** `Crow` 管窗口生命周期和全局事件，每个 `WindowKey` 对应一个 `App`。后台事件通过 `WindowProxy` 封成 `Envelope`，目标窗口不存在时结果被丢弃。 `Shared` 持有跨窗口 LSP Hub、剪贴板协调、窗口目录索引和更新状态。配置、主题和最近记录由窗口各持副本并由 `Crow` 同步，Vim 则有单独的共享状态。事件循环在无工作时用 `Wait`，需要后续唤醒时用 `WaitUntil`。见 [进程协调](../crates/crow-app/src/crow.rs)、[Vim 模型](../crates/crow-vim/src/lib.rs)。

**窗口层。** `App` 持有 `Editor`、焦点、指针、布局、帧、缓存和各功能面板。当前窗格是前台，布局及部分预览状态保存在当前窗口槽位。绘制、滚动或命中后台窗格时通过 `with_pane` 临时切换再恢复。持久状态由 `State` 和 `Session` 表达。见 [App](../crates/crow-app/src/app.rs)、[窗格切换](../crates/crow-app/src/app/workspace/panes.rs)、[会话模型](../crates/crow-config/src/state.rs)。

**文档层。** `Editor` 管理 `DocumentId`、打开的 `Document`、主动文档及工作区。 `Panes` 用叶窗格和带比例的分割节点表达窗格树，叶子维护标签和活动项。文档文本、修订号、撤销、存盘格式及外部更改状态有独立生命周期。可见的标签集合、文档集合和视图状态都有各自含义。见 [Editor](../crates/crow-editor/src/lib.rs)、[Panes](../crates/crow-editor/src/panes.rs)、[Document](../crates/crow-editor/src/document.rs)。

## 3. 从事件到画面的真实路径

| 路径 | 源码中的顺序和关键约束 |
| --- | --- |
| 启动 | `main → crow_app::run`。先处理辅助模式、CLI、配置、编码提示、单实例接管与会话，建立 `Crow` 事件循环，`resumed` 建窗口及渲染器。首启、显式 CLI 目标、会话恢复走不同分支。见 [入口](../crates/crow-app/src/lib.rs)、[创建窗口](../crates/crow-app/src/app/lifecycle/events.rs)。 |
| 鼠标与触摸 | `Crow::window_event → App::window_event → on_mouse_move / on_touch → target_at` 等。物理坐标转换为逻辑坐标，结合 `Layout`、绘制留下的 `Hits`、当前窗格与浮层优先级。遮挡、取消触摸和合成鼠标事件会改变路由。见 [窗口输入](../crates/crow-app/src/app/lifecycle/events.rs)、[命中](../crates/crow-app/src/app/input/mouse/target.rs)。 |
| 键盘与 IME | `on_key` 根据模态、焦点、键位和上下文路由，编辑命令进入 `App::run`。IME 走 `on_ime`，临时组合文本放在窗口状态中，提交后才进入当前目标。候选窗口锚点在绘制后同步。见 [键盘](../crates/crow-app/src/app/input/keyboard.rs)、[IME](../crates/crow-app/src/app/input/keyboard/ime.rs)。 |
| 编辑 | `App::run → Document::execute_with_auto_pairs → Command / Transaction / History`。移动更新选区，修改更新文本及修订。有多选区时按文档规则应用，编辑完同步可见光标、行号栏、闪烁、LSP 等后续链路。见 [应用编辑入口](../crates/crow-app/src/app/editor/editing.rs)、[文档命令](../crates/crow-editor/src/editing/command.rs)、[事务](../crates/crow-core/src/editing/edit.rs)。 |
| 后台结果 | `App::spawn_then / spawn_blocking_then → worker → WindowProxy → Crow → App::handle_event`。文档、搜索、预览等按各自 ID、票据或版本接纳结果。阻塞远端调用由 backend 对界面线程做约束。见 [任务入口](../crates/crow-app/src/app.rs)、[事件分派](../crates/crow-app/src/app/lifecycle/events.rs)、[远端阻塞约束](../crates/crow-backend/src/remote.rs)。 |
| 绘制与呈现 | `RedrawRequested → redraw → prepare_frame → relayout → draw_scrolled → Renderer::draw → view::draw`。成功呈现后刷新 hover、原生输入区与 IME 位置，再安排下一帧。获取呈现缓冲失败时重试，窗口不可见时跳过。见 [帧生命周期](../crates/crow-app/src/app/lifecycle/window.rs)。 |

### 文字、布局和合成的分工

1. `Layout::compute` 给窗口、侧栏、顶栏、编辑区、状态栏和浮层基础矩形。 `App::relayout` 接着修正终端、Git、Outline、窗格、预览和平台按钮的位置，处理焦点导致的浮层收起。局部组件还会测量文本后计算自己的矩形。见 [基础布局](../crates/crow-app/src/layout.rs)、[二次布局](../crates/crow-app/src/app/lifecycle/window.rs)。
2. `view::draw` 依次画底色、侧栏及窗格、面板、状态栏和浮层。前台窗格最后绘制，模态和设置可以覆盖底层，并抑制不该出现的提示。许多绘图函数同步更新 `Hits`，里面是作用于当前帧的矩形及动作。见 [帧绘制顺序](../crates/crow-app/src/view.rs)、[Hits](../crates/crow-app/src/app/hits.rs)。
3. 编辑区按行高和滚动位置取可见显示行，折叠映射产生实际文件行范围。字形、选区、诊断、光标等以共享坐标规则绘制。等宽复杂文本按字簇在显示列中落位，Markdown 等比例字体预览另走排版路径，终端采用专用的网格宽度规则。见 [编辑区可见段](../crates/crow-app/src/view/editor/area.rs)、[复杂整形](../crates/crow-app/src/view/shaped.rs)、[Markdown 排版](../crates/crow-typeset/src/lib.rs)、[终端网格](../crates/crow-app/src/view/terminal/grid.rs)。
4. `cpui-render 0.1.2` 承担字体载入与共享字形缓存、Swash 整形光栅化、CPU 像素合成及呈现。macOS 用 `IOSurface` 和 `CALayer`，Windows/Linux 桌面用 `softbuffer`。CPUI 支持损伤区域及轮转缓冲历史。Crow 自己控制重绘时机，并利用帧捕获实现部分动画和设置页复用。核对了与 `Cargo.lock` 校验和相符的发布源包。见 [锁定版本](../Cargo.lock)、[CPUI 发布源码](https://docs.rs/crate/cpui-render/0.1.2/source/src/)、[Crow 帧控制](../crates/crow-app/src/app/lifecycle/window.rs)。

### 文本与界面的坐标单位

| 单位 | 代码中的用途 |
| --- | --- |
| 字节偏移 | 磁盘、编码、UTF-8 切片、部分文本 token 与协议转换。 |
| Unicode 标量偏移 | 文档编辑范围与选区的 `char` 索引，从 0 起。面向用户移动及删除还需服从对应的字素边界。 |
| 源行、显示行、显示列 | 源行由 LF、CRLF、CR 分隔。折叠和软换行将源行映射到显示行。Tab、宽字符及对齐影响显示列。 |
| 逻辑像素、物理像素 | 布局、命中用逻辑像素，呈现按比例转换并对齐。 |
| LSP 列 | 当前客户端协商 UTF-32 或 UTF-16，未声明时使用 UTF-16。换行不计入列。 |

依据 [Lines](../crates/crow-core/src/text/lines.rs)、[编辑器坐标转换](../crates/crow-app/src/app/editor/editing.rs)、[LSP 位置转换](../crates/crow-lsp/src/position.rs)。

## 4. 数据路径和边界

| 子系统 | 对重写有约束的实现 |
| --- | --- |
| 打开文件与大文件 | `Content::Rope` 处理常规文本。`Content::Large` 用磁盘原文、稀疏行索引、追加缓冲和 piece table，按段读取。搜索与打开共享二进制探测及编码判定。基线的共用阈值为 16 MiB、打开上限 4 GiB，超长行另有限制。保持编辑、滚动和搜索只物化有界内容。见 [Content](../crates/crow-editor/src/document/content.rs)、[读取与转码](../crates/crow-editor/src/document/disk.rs)、[阈值](../crates/crow-search/src/file.rs)。 |
| 保存、外部变更和恢复 | 普通保存可以后台化。保存任务携带文本版本与磁盘来源，写入后与最新编辑状态对账。外部变化根据磁盘状态以及文档是否修改决定重读、保留或冲突处理。关闭和退出需要确认，备份与正式保存分开。底层保存另处理链接与文件身份等情形。见 [SaveJob](../crates/crow-editor/src/document/disk/save_job.rs)、[后台保存](../crates/crow-app/src/app/workspace/background_save.rs)、[磁盘](../crates/crow-editor/src/document/disk.rs)、[底层写入](../crates/crow-backend/src/fs/save.rs)、[关闭](../crates/crow-app/src/app/lifecycle/closing.rs)。 |
| 工作区和搜索 | 工作区文件树、文件索引、项目搜索、文件监视分模块。选项包含忽略规则，远端搜索在文件所在主机运行，匹配行列与编辑器打开一致。后台结果可能先于或晚于查询切换。见 [Workspace](../crates/crow-editor/src/workspace.rs)、[搜索](../crates/crow-search/src/lib.rs)、[应用监视编排](../crates/crow-app/src/app/workspace/watch.rs)。 |
| 语法、导航与 LSP | 编译期生成 DFA 规则，运行时按行查表，跨行保存 `LineState`，编辑后失效并从需要的位置重算。内置导航与语言服务器是两条能力路径。LSP 在后台处理进程和消息，跨窗 Hub 再按文档 URI、请求归属或使用窗口分发。见 [Syntax](../crates/crow-syntax/src/lib.rs)、[应用 LSP Hub](../crates/crow-app/src/app/lsp/hub.rs)、[文档 LSP](../crates/crow-editor/src/document/lsp.rs)。 |
| Git、差异与合并 | `crow-editor::git` 调用 CLI。`crow-app` 管理仓库选择、工作树、历史、审查、提交 UI。`crow-core::diff` 提供基础差分，`diff_view` 管对齐和展示数据。信任按仓库配置及 hooks 风险指纹，变化后需要重审。见 [Git](../crates/crow-editor/src/git.rs)、[信任](../crates/crow-editor/src/git/trust.rs)、[DiffView](../crates/crow-editor/src/diff_view.rs)。 |
| 终端 | 应用管理窗口布局、组、快捷键、选取和文本链路。`crow-pty` 读 PTY 输出、维护 VT 网格并回传帧和事件。尺寸、文字宽度、回滚、输入模式和进程生命周期跨越前端与辅助进程。见 [终端协议和网格](../crates/crow-pty/src/lib.rs)、[应用终端接入](../crates/crow-app/src/app/terminal/helper.rs)。 |
| SSH 与 WSL | SSH 文件被表示为虚拟路径，backend 才拆成连接目标和远端路径。SSH 服务通过标准输入输出使用有请求 ID 的二进制帧，分块可交错，文件搜索、监视、Git 和运行在对应环境工作。WSL 的路径和工具接入需独立验证。见 [虚拟路径](../crates/crow-backend/src/lib.rs)、[协议](../crates/crow-backend/src/remote/wire.rs)、[远端入口](../crates/crow-server/src/main.rs)、[WSL 工具](../crates/crow-editor/src/tools/wsl.rs)。 |
| 预览 | 解析层产出 Markdown 块、图片像素、表格单元等。排版层把 Markdown 变为逻辑坐标下的文字、图片、链接和绘制项。应用另管理缓存、布局、缩放、并排预览及源位置同步。见 [预览解析](../crates/crow-preview/src/lib.rs)、[排版](../crates/crow-typeset/src/lib.rs)、[Markdown 应用层](../crates/crow-app/src/app/preview/markdown.rs)。 |
| 配置与现场 | `Config` 和 `State` 分别表达用户意图与运行现场，项目另有 `.crow/config.json`、`.crow/run.json`、`.crow-project` 等入口。配置和状态有容错解析及专门的写入流程。会话包含路径、活动标签、分窗和恢复所需信息。见 [配置](../crates/crow-config/src/lib.rs)、[状态](../crates/crow-config/src/state.rs)、[项目](../crates/crow-config/src/project.rs)、[运行配置](../crates/crow-config/src/run.rs)。 |

## 5. 平台接入

| 场景 | 共同层与平台差异 |
| --- | --- |
| macOS | winit 管事件及窗口生命周期。AppKit 接原生菜单、系统选区、部分 IME 输入和窗口外观，呈现接 Core Animation。终端辅助进程及启动器走平台发现与打包路径。见 [macOS 接口](../crates/crow-app/src/macos.rs)、[窗口事件](../crates/crow-app/src/app/lifecycle/events.rs)。 |
| Windows | 图形子系统入口从 CLI 启动时附接已有控制台。窗口装饰、DPI、文件对话、IME 和触摸标题栏有平台适配。终端依赖 Windows 的伪控制台及对应版本的助进程。见 [Windows 接口](../crates/crow-app/src/windows.rs)、[PTY 平台测试](../crates/crow-pty/tests/windows.rs)。 |
| Linux | winit 接 X11 / Wayland，窗口或合成器协议影响激活、主题、剪贴板和呈现节奏。文件选择、主题、回收站等还涉及桌面服务适配。见 [Wayland](../crates/crow-app/src/wayland.rs)、[X11](../crates/crow-app/src/x11.rs)、[Portal](../crates/crow-app/src/portal.rs)。 |
| 安装包 | 主程序、运行时资源及辅助工具通过平台发布流程构建和打包。源码启动覆盖编辑路径，验证升级及用户数据时要用对应的安装形态。见 [发布流程](../release/README.md)。 |

## 6. 改造的耦合与优先级

| 现有耦合 | 直接更换会影响 | 迁移方向 |
| --- | --- | --- |
| 具体 `cpui_render::Rect / Color / Frame / Font / FontSystem / Capture` 跨多个模块，`crow-typeset` 也直接使用 | 布局、皮肤、文字、模式、动画、离屏夹具 | 先定义上层自有的几何、文本度量和绘制语义，CPUI 可作为对照适配器。 |
| 绘图同时产生 `Hits`，`relayout` 同时处理焦点与状态变化 | 重绘频率变化时，容易出现新画面与旧命中混用，或浮层关闭顺序变化 | 先形成带代次的布局和交互快照，绘制读取同一份结果。 |
| 临时换入后台窗格到当前文档、几何及预览状态 | 跨窗格更新、缓存、选区、滚动和预览互相串扰 | 拆成共享文档及显式的逐窗格视图，按文档、窗口和窗格 ID 路由。 |
| 文档、异步任务与 I/O 一起更新 UI | 旧搜索、诊断、读盘、保存结果覆写较新状态，关闭时资源复活 | 领域结果携带目标与版本，完成、取消和失效分别表达。 |
| 原生窗口与输入前端紧耦合 | IME 候选窗口、触摸去重、窗口控制、DPI 和剪贴板回归 | 保留独立平台适配层，真机验证关键交互。 |

设计推断以这份源码的实现为依据，适用范围是当前基线。后续重写入口、字体映射和服务实现可独立替换，前提是满足 [重构规范](crow-refactor-spec.md) 中的行为验证。
