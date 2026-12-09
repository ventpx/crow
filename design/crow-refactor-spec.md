# Crow 重构规范

基线为 [`DEEIX-AI/Crow@582dcfd8`](https://github.com/DEEIX-AI/Crow/tree/582dcfd895fad86b38fa121b14ef4d1bbfa3e4e2)，版本 `0.2.441`。现有系统的状态归属、依赖和调用路径见 [Crow 架构分析](crow-architecture.md)。

目标是以 Crow 的桌面工作流、界面结构与交互作为产品基线，逐步替换窗口界面、渲染和内部实现。本文把全量功能对齐视为最终目标，把选型与上线顺序留作重构决策。文中「应」表示建议纳入验收的行为，「基线值」表示当前源码的参考数值，可经基准或产品设计决定调整。

## 1. 保留的产品约定

### 工作区、面板与浮层

| 区域 | 视觉及交互约定 | 基准位置 |
| --- | --- | --- |
| 窗口与顶栏 | 桌面主窗口由侧栏卡片和编辑卡片组成，平台窗控占位正确。顶栏承载标签及随内容出现的预览、运行等操作。支持滚动标签、活动、悬停、未保存、拖动与放置反馈。 | [窗口与布局](../crates/crow-app/src/app/lifecycle/window.rs)、[顶栏](../crates/crow-app/src/view/workspace/top_bar.rs) |
| 侧栏 | 文件树、项目搜索及满足条件时的 Git 提交视图。可收起、拖宽，宽度受窗口约束。折叠树、筛选、选中、溢出与拖放有可区分状态。可选大纲按当前偏好放置。 | [侧栏布局](../crates/crow-app/src/layout/workspace/sidebar.rs)、[文件树](../crates/crow-app/src/view/workspace/panel/tree.rs) |
| 编辑卡片 | 标签栏下是视图内容。编辑器同时处理行号、标记栏、选区与光标。可选迷你地图、滚动条、折叠、置顶作用域等随当前文档变化。分屏叶子各自拥有活动标签及视图，边缘拖放可新建拆分。 | [编辑入口](../crates/crow-app/src/view/editor.rs)、[窗格回归测试](../crates/crow-app/src/app/snapshot/workspace/panes.rs) |
| 内容模式 | 文本、差异、日志、终端标签、预览等使用各自的内容和工具。Markdown 等按基线支持源文、预览、分栏和相应导航。切换文档时避免残留上一个文档的上下文。 | [文档模式](../crates/crow-editor/src/document.rs)、[绘制分派](../crates/crow-app/src/view.rs) |
| Git 与终端面板 | 根据功能启用及当前位置展示或隐藏，占用区域参与布局。终端面板、多个组及终端标签之间的焦点和运行会话身份稳定。面板最大化覆盖下层时，遮住的控件失去交互。 | [Git 面板](../crates/crow-app/src/view/git/panel.rs)、[终端绘制](../crates/crow-app/src/view/terminal.rs) |
| 状态栏 | 按文档与模块上下文给出可用字段及入口，例如行列、选区、语言、格式、编码、缩进、换行与 Git。允许隐藏。Vim 命令行需要时可临时占用底部。 | [状态栏](../crates/crow-app/src/view/status.rs)、[布局](../crates/crow-app/src/app/lifecycle/window.rs) |
| 快捷浮层 | 文件内查找靠编辑区域右上，常规快速打开按窗口水平居中，跳转、补全、菜单、提示与配置面板按各自锚点及层级定位。窗口缩小仍可操作。打开后按语境转移键盘焦点，Esc 关闭最高优先级的相应层。 | [基础布局](../crates/crow-app/src/layout.rs)、[浮层定位](../crates/crow-app/src/app/lifecycle/window.rs)、[键盘路由](../crates/crow-app/src/app/input/keyboard.rs) |
| 开始页与设置 | 保留开始页、最近项目、首次运行配置入口和设置分类。关闭功能模块后，其入口、面板和后台任务遵循同一能力状态。主题、字号、界面缩放和语言及时同步到受影响窗口。 | [开始页](../crates/crow-app/src/view/workspace/start.rs)、[设置分类](../crates/crow-app/src/layout/settings/pages.rs)、[外观切换](../crates/crow-app/src/app/lifecycle/appearance.rs) |

逻辑像素基线为默认窗口 1280 × 820、最小窗口 640 × 420，外边距和卡片间距 6，顶栏 40、标签高 26、状态栏预留 26、默认侧栏宽 300，侧栏最小宽 230，标签宽 80–180。UI 字号 13，编辑区默认字号常量 12。位置和尺寸随用户配置、缩放、窗口约束、平台和具体布局变化。截图时须记录这些条件。语义色至少覆盖背景、文字、边框、焦点、悬停、活动、选区、警告、增删改、诊断和终端色板。依据 [主题与尺寸](../crates/crow-app/src/theme.rs)、[窗口尺寸](../crates/crow-app/src/app/lifecycle/placement.rs)、[主题列表](../crates/crow-app/src/theme/list.rs)。

装饰及字形细节可按产品公差评审。几何回归优先检查对齐、裁剪、触点与目标位置、层叠顺序和焦点反馈。记录 light/dark、en-US/zh-CN、系统窗控和系统字体差异。现有原生可访问性实现至少包括 macOS 选中文字及范围的通告，可在重写时增加明确的角色、名称、动作和键盘焦点桥接。依据 [原生选区通告](../crates/crow-app/src/macos/accessibility.rs)。

### 文档、命令与服务

- **编辑。** 选区保持方向和主光标身份。一次多光标修改对应一个可撤销操作，撤销应恢复与该事务匹配的选区。普通按键、菜单、命令面板、快捷键、Vim 和触摸最终落到可验证的编辑或 UI 命令。只读文档允许适用的移动、查找或复制。以 [编辑命令](../crates/crow-editor/src/editing/command.rs)、[多选区行为](../crates/crow-app/src/app/snapshot/editor/cursors.rs) 为参照。
- **输入。** 有独立的 key-down、文本提交、IME composition 更新和结束事件。组合文本在提交前不写入文档。候选锚点取当前活动视图的布局。通过测试覆盖 Windows/macOS 快捷键、Vim 焦点、触摸取消、长按及平台合成鼠标去重。以 [IME](../crates/crow-app/src/app/input/keyboard/ime.rs)、[触摸回归](../crates/crow-app/src/app/snapshot/input/touch.rs)、[命令 ID](../crates/crow-app/src/keymap/action/list.rs) 为参照。
- **文件。** 大小、编码、换行和二进制类型先确定，再走对应内容能力。打开、保存、另存、覆盖、外部变化、权限制约、恢复备份和退出均有显式结果。写完旧修订时仍需保留此后产生的未保存修改。兼容远端断开及重试。以 [Disk](../crates/crow-editor/src/document/disk.rs)、[SaveJob](../crates/crow-editor/src/document/disk/save_job.rs) 为参照。
- **查找与语义。** 文件内与跨文件的搜索语义对齐。用相同语料验证忽略规则、正则、大小写、词边界、多编码、折叠及超长行。自动补全、格式化、诊断、导航和重命名按当前目标及修订回填。保留内置语法高亮和导航的独立能力。以 [搜索](../crates/crow-search/src/lib.rs)、[LSP 位置](../crates/crow-lsp/src/position.rs)、[文档 LSP](../crates/crow-editor/src/document/lsp.rs) 为参照。
- **Git。** 先对齐仓库选择、文件状态及文本差异，再迁移暂存、按块和按行操作、提交历史、blame、日志和远端交互。依赖 CLI 的行为以临时真实仓库为测试入口，保留信任确认、凭据处理和错误反馈。以 [Git 基础](../crates/crow-editor/src/git.rs)、[提交选区](../crates/crow-app/src/app/snapshot/git/commit_selection.rs) 为参照。
- **预览。** 先覆盖图片和 Markdown 源文、预览切换，再补分栏同步、源位置映射、文本选取、缩放、查找和可编辑预览。表格、PDF、Docx、EPUB、LaTeX 等格式按源码能力及当前平台建立独立用例。以 [解析](../crates/crow-preview/src/lib.rs)、[排版](../crates/crow-typeset/src/lib.rs)、[预览测试](../crates/crow-app/src/app/snapshot/preview) 为参照。
- **终端与远端。** 保留网格宽度、shell 输入输出、粘贴、回滚、调整尺寸、助进程退出反馈以及运行中的程序提示。SSH/WSL 工作区的路径和运行环境由连接能力标识。Git、搜索、格式化、监视应落在正确的主机和目录。以 [PTY 测试](../crates/crow-pty/tests)、[远端测试](../crates/crow-server/tests) 为参照。
- **兼容入口。** 覆盖 `crow .`、`-a`、`file:line:col`、`--wait`、标准输入和单实例转发。用户配置、项目配置、运行配置、会话、未保存备份和平台数据目录应有显式兼容策略。用用户授权的副本验证导入，迁移失败仍能用原数据恢复。以 [CLI](../crates/crow-app/src/cli.rs)、[配置](../crates/crow-config/src/lib.rs)、[现场](../crates/crow-config/src/state.rs) 为参照。

## 2. 目标架构与可替换接口

下列名字表达职责，可随实现语言调整。平台、渲染器和具体存储的类型保留在适配层。

```mermaid
flowchart LR
    Host["PlatformHost"] --> Input["InputEvent"]
    Input --> Controller["WorkspaceController"]
    Controller --> Domain["Document / Pane / Workspace 状态"]
    Controller --> Effects["ServiceRequest / ServiceResult"]
    Effects --> Services["FS / Git / LSP / PTY / Preview"]
    Domain --> Layout["Layout + TextLayout"]
    Layout --> Frame["FrameSnapshot"]
    Frame --> Renderer["Renderer / Presenter"]
    Frame --> Hit["HitTest / IME / Accessibility"]
    Hit --> Input
    Services --> Controller
```

| 边界 | 最小输入和输出 | 不变量 |
| --- | --- | --- |
| `PlatformHost` | 输入、窗口尺寸、DPI、焦点、剪贴板、窗口事件。输出呈现目标、重绘请求、IME 和系统交互。 | 系统坐标转换在边界发生。相同逻辑事件可在离屏夹具中回放。原生对话框、系统菜单及窗口按钮有单独适配。 |
| `WorkspaceController` | `InputEvent → Action → StateChange + Effect`。后台结果作为事件进入。 | 命令执行依赖焦点和能力，按稳定 ID 分发。状态改变有可观测结果。视图构建及绘制无业务写入。 |
| `TextBuffer` / 文档模型 | 位置及行访问、范围读取、编辑事务、只读快照、撤销、编码和磁盘版本接口。 | 文档 ID、修订号和范围单位固定。实现可用 Rope、piece tree 或其他结构。大文件视口可有界访问。 |
| `PaneView` | `WindowId + PaneId + ViewId + DocumentId`，持有活动标签、滚动、线折叠、焦点和视图身份。 | 产品允许的共享状态明确由文档持有。逐窗格状态明确按视图存储。例如分屏时，一个视图的 Markdown 预览位置不应串到另一个视图。 |
| `TextLayout` | 字体、字号、方向、逻辑宽度、文本样式、换行和 Tab 规则。输出字簇、advance、基线、行高、源范围与命中映射。 | 画字、点击选区、键盘光标、滚动定位、IME 和无障碍使用同一几何。终端网格与比例字体预览可以走不同策略，坐标映射仍可测试。 |
| `FrameSnapshot` | 带布局代次、缩放、可视区域、绘制批次、裁剪栈、命中区域和语义节点。 | 每帧几何、命中、遮挡和焦点来自同一代。成功呈现后让该代成为鼠标命中的当前快照。Resize、DPI 变更和触摸开始时要保证使用适用的视口几何。 |
| `Renderer / Presenter` | 逻辑几何、文字显示数据、位图、主题资源、可选损伤，输出离屏图像或呈现结果。 | 渲染后端不拥有文档。明确色彩空间、透明度、缓存寿命、像素对齐和 surface 失效的重建。丢帧或窗口遮挡时输入与持久状态仍正确。 |
| 服务层 | 请求携带资源身份、必要的修订或序列号及取消标记。结果区分成功、取消、过期、冲突、权限错误和断开。 | 长任务离开界面线程。查询结果采用最新有效请求。写入、Git 和终端进程等有副作用的操作按资源串行或通过前置版本检查协调。 |
| `SessionStore` | 读写版本化配置、窗口/窗格/标签现场、恢复记录和备份索引。 | 偏好、会话和恢复记录有独立生命周期。写入中断后可恢复，旧格式通过版本兼容测试。 |

首个接口设计应把 `ByteOffset`、`CharOffset`、`SourceLine`、`VisualRow`、`VisualCell`、逻辑坐标、物理坐标和 LSP 位置建成有明确含义的值。建议保留明确的双向转换，在构造或转换处处理 CRLF 边界、Tab、合字、CJK、emoji、组合字符和双向文本。将光标落点、回退规则和边界行为写入夹具，并和基线逐项对照。把错误结果作为正常事件处理，尤其是窗口已关闭、远端连接丢失和保存时磁盘版本变化。

### 渲染路线选择

| 候选 | 可以快速证明的能力 | 选型时应验证的代价 |
| --- | --- | --- |
| 保留现有窗口壳，加自有绘制接口与 CPU 参考实现 | 同一布局和服务下并行比较新旧渲染，调试字体和命中迁移 | 对 CPUI 的 `Frame/FontSystem/Capture` 调用需要收口，Markdown 排版也是迁移面 |
| 原生窗口壳接 GPU 画布 | 文本和图层可批处理，沿用低层窗口、IME 与输入接口 | 字形 atlas、混合、DPI、显存和首帧成本，窗口拖拽和 surface 恢复行为 |
| 通用桌面 UI 框架 + 专用编辑视口 | 常规控件、设置、无障碍与菜单可复用框架能力 | 编辑区与框架焦点/IME/缩放相接，需要同时解决像素几何和文本位置同步 |
| WebView 壳 + 原生服务或编辑视口 | 内部工具及常规 UI 开发速度、可回放的视觉测试 | WebView 初始化及内存、长文件虚拟化、输入法和剪贴板、原生窗控与本地/远端 I/O 桥接 |

本分支以独立检出的上游 CPU 版本为视觉参照，产品和离屏测试均要求硬件 GPU。页面与命中数据先共用一份布局，使用同一份字体、输入序列和样本文件。对比工作区首帧、连续输入、行映射、双窗格、中文 IME、缩放、内存和掉帧后再确定产品后端。Rust、CPUI、winit 以及核心 crate 复用都作为阶段工具或技术选择，最终可逐个替换。

## 3. 实施顺序与退出条件

| 阶段 | 交付内容 | 退出条件 |
| --- | --- | --- |
| 0. 固定参考 | 以提交、平台、字体、区域设置及窗口尺寸记录基线。保存裁剪后的测试截图、布局/命中输出、输入序列、文件系统与 Git 期望结果及基准样本。 | 参考构建可复现。至少开始页、普通编辑区、双窗格、搜索、设置、差异、终端与预览能重复采集。 |
| 1. 编辑垂直切片 | 窗口壳、侧栏/标签/状态栏骨架，单文档视口。打通打开、滚动、普通输入、中文 IME、选择、撤销与保存。可临时接旧编辑模型。 | 对同一 fixture 比较文本、光标、选区、磁盘字节、命中及帧指标。通过后冻结第一版 `TextLayout / FrameSnapshot` 合同。 |
| 2. 并行渲染 | 自有几何与文本布局，参考及候选后端，离屏快照。将视口、状态栏、覆盖层、字体缓存和绘制结果迁入。 | 同一输入在两个后端通过坐标和行为验收。候选在缩放、IME、窗口生命周期和性能试验通过，才作为默认。 |
| 3. 工作区与文本内核 | 分屏、多窗口、会话，后台文件、搜索、折叠和大文件。以相同事务和磁盘夹具替换文本存储。 | 跨窗与跨窗格状态隔离，能恢复旧会话，外部文件变化及中断写入回归通过。大文件内存及帧时间可对比。 |
| 4. 服务和专用视图 | Git、预览、Vim、LSP、运行配置、终端、SSH/WSL，按功能切片切换。 | 每个模块通过重放或真实进程集成用例。用户切换、断线、失败和退出恢复能独立验证。 |
| 5. 切换与交付 | 清点 CLI、主题、语言、系统菜单、打包、配置和发布资产，移除旧绘制入口，记录可回滚提交。 | 完成跨平台矩阵、导入和回退演练、性能复测及功能清单核签。 |

从第一阶段起，建议按数据格式和行为约定记录兼容决策。每次只替换一个主要边界。迁移期间用独立状态目录或导入副本运行两套程序，浏览实际文件时让写操作明确落到被测实例，避免相互影响。

## 4. 验收矩阵

| 用例 | 可观测的通过条件 |
| --- | --- |
| UI-01 布局与图层 | 给定主题、字体、尺寸、DPI，主要卡片边框、面板占位、标签和状态栏位置符合基线。浮层遮盖后底层不接收输入。相比截图，自动断言优先比较矩形、命中目标及动作。 |
| UI-02 多窗格 / 多窗口 | 边缘拖放、切换焦点、调整比例、关闭最后标签及保存会话后重启。窗口、活动页、各窗格滚动和预览位置符合产品约定。 |
| UI-03 输入与缩放 | 以键盘、鼠标、触摸和 IME 重放；点击、双击选词、触摸长按、取消与滚动各产生预期动作。至少覆盖 1×、1.25×、2×，验证编辑光标、候选窗和菜单锚点。 |
| ED-01 Unicode 编辑 | 使用中英混排、组合字符、ZWJ emoji、Tab、双向文本与 LF/CRLF/CR。字符、字簇、视觉列和字节映射在目标边界往返，删除和撤销后核对磁盘字节与全部选区。 |
| ED-02 多光标与导航 | 方向键、列选择、多光标插入/粘贴、合并选区、撤销重做、折叠和跨文件跳转的选区和可见位置按顺序一致。 |
| FS-01 大文件 | 跨过 16 MiB 分界，打开大于 100 MB 的样本并跳到首、中、尾，另覆盖接近 4 GiB 和超长行。验证首帧、驻留内存、可访问范围、搜索和只读反馈，观察热路径的物化范围。 |
| FS-02 写入与外部变更 | 保存与继续编辑竞态、外部改写、权限失败、另存、取消退出和备份恢复。更新较旧的保存成功状态时不能丢掉新的修改。远端断开时保留可恢复内容。 |
| SR-01 查找和语法 | 更改查询后让旧结果迟到；只展示当前查询。用相同夹具比较本地与远端编码、行列、忽略规则和匹配。滚动后高亮最终到达正确跨行状态。 |
| LSP-01 协议版本 | 覆盖现有 UTF-16/UTF-32 位置转换、未声明时的 UTF-16 回退及文档多次改动后的诊断，确认晚到诊断、补全和重命名不会覆盖更新后的视图或文本。 |
| GIT-01 Git 工作流 | 在临时仓库验证未跟踪、已暂存、未暂存、部分补丁、提交、历史和仓库信任。对比 index、worktree、HEAD 与 UI 状态。 |
| TERM-01 终端 | 回放 VT 样本及启动真实 shell。检查网格、宽字符、滚动、粘贴、调整大小、进程退出及恢复。 |
| REM-01 远端 | SSH/WSL 环境中打开、搜索、改写、重连并触发监视。结果来源主机、路径和工作目录与当前工作区一致。 |
| PV-01 预览 | Markdown 源文/预览切换、分栏同步、预览定位及切回。图片、SVG/PDF 缩放验证指针锚定，表格和文档格式分别验证加载、失败及返回状态。 |
| MIG-01 入口与配置 | 从旧配置/会话副本启动，恢复预期的窗口、窗格、标签与最近记录。通过 CLI 路径、行列、stdin、`--wait` 及单实例测试。 |
| PLAT-01 平台 | macOS、Windows、Linux 分别验证系统 IME、剪贴板、窗口按钮和 DPI。Linux 区分 Wayland/X11，Windows 检查 ConPTY 和 WSL 适用场景。截图、性能和平台验证分别归档。 |

复用离屏测试中的输入夹具、文档种子和命中断言。PNG 可审阅光学差异，行为比较应输出稳定命令 ID、选区、矩形、状态转换和 I/O 结果。代码中已有 `CROW_SNAPSHOT_DIR` 导出入口。以下是基线采集入口，运行前按仓库的 `rust-toolchain.toml` 准备 Rust。引用 [离屏夹具](../crates/crow-app/src/app/snapshot/mod.rs)、[截图用例](../crates/crow-app/src/app/snapshot/shots.rs)、[CI](../.github/workflows/ci.yml)。

```sh
cargo test --locked -p crow-app --lib app::snapshot
CROW_SNAPSHOT_DIR=/tmp/crow-reference-582dcfd8 cargo test --locked -p crow-app --lib app::snapshot::shots -- --ignored
cargo xtask test --all
cargo xtask bench
```

`cargo xtask test --all` 用于 macOS/Linux。Windows 走 `cargo test --workspace --locked --no-fail-fast`。纯离屏渲染可以覆盖几何和输入回放，系统 IME、原生窗口交互、呈现延迟、X11/Wayland 和真实增量资源使用仍需对应环境验证。

### 性能闸门

| 当前 `xtask` 预算 | 数值及口径 |
| --- | --- |
| 启动 | 从外部启动进程到呈现样本文件首帧，场景中位数 ≤ 200 ms |
| 空载物理内存 | ≤ 50 MB，沿用原脚本统计口径 |
| 编辑区滚动 | 帧绘制耗时 p95 ≤ 2 ms |
| Vim 按键及编辑输入 | 基准记录的按键处理 + 出帧耗时 p95 ≤ 4 ms |
| Markdown 预览滚动 | 帧绘制耗时 p95 ≤ 3 ms |

以上是源码中预算，来源是 [`xtask/src/bench.rs`](../xtask/src/bench.rs)。README 的展示数字是另一组报告值。选型比较用同机同样本、相同构建优化、相同 DPI 和刷新率，分开记启动、CPU 准备和呈现、GPU 提交/完成、物理内存及 GPU 资源。GPU 异步提交耗时不能单独代表出帧时间，应再观测呈现延迟和连续输入掉帧。测试前登记 p50/p95 和样本，必要时按平台重标，沿用可解释的口径。

## 5. 上线前需明确的兼容决策

| 决策 | 默认建议 | 需要记录的证据 |
| --- | --- | --- |
| UI 对齐范围 | 优先对齐区域、流程、焦点、输入及可见语义。用字体与主题基线验收像素差异。 | 代表截图与行为 fixture，平台差异及容差。 |
| 配置与会话 | 提供旧数据只读导入和独立的新版状态目录，对格式迁移保存可恢复副本。 | 样本及回退记录，用户可验证的字段映射。 |
| Worker 与协议 | 前期保持旧辅助进程可用或同时升级双端，优先迁移可替换边界。 | LSP 编码、PTY 帧、SSH 握手和兼容版本的结果表。 |
| Git 与服务错误 | 维持现有授权与错误语义，服务副作用可追踪、可取消时支持取消。 | 真实临时仓库和子进程夹具中观察到的输出与状态。 |
| 代码与资产来源 | 记录每项原代码、适配代码、独立实现、图标、字体和品牌素材的来源及许可。 | 当前源码标注 GPL-3.0-or-later，CPUI 为 Apache-2.0，第三方素材有独立声明。按发布计划核对 [Cargo.toml](../Cargo.toml)、[LICENSE](../LICENSE)、[NOTICE](../NOTICE)。 |

本规范是源码导出的第一版。原运行环境已有的 Crow 应用版本为 `0.2.145`，与本次提交不一致。宿主未找到可用的 Cargo/Rust，临时下载工具链的引导程序超时。本次没有生成该提交的窗口截图、运行测试或实测性能，阶段 0 应补齐这些材料。当前可复核的依据是固定源码、现有的测试及基准定义、以及校验过的 CPUI 发布源包。
