# Winc 风格约定与 GPU 迁移规范

界面基线为 `3263a7cb`、Winc `0.2.719`、CPUI Render `0.1.4`。前一版更完整的源码调查和迁移建议仍可用于理解模块职责，其提交基线为 `582dcfd8`。参见 [架构分析](winc-architecture.md) 和 [重构规范](winc-refactor-spec.md)。

## 风格与架构

- Winc 的桌面构图由侧栏、编辑卡片、标签、状态栏和按场景显示的面板组成。默认窗口参考尺寸为 1280 × 820 逻辑像素，并受显示器工作区裁限。外边距和卡片间距均为 6，顶栏高 40，标签高 26，状态栏预留 26，默认侧栏宽 300。内置主题、用户主题与系统设置决定实际外观。来源为 [主题](../crates/winc-app/src/theme.rs)、[布局](../crates/winc-app/src/layout.rs) 和 [窗口初始尺寸](../crates/winc-app/src/app/lifecycle/placement.rs)。
- winit 交付窗口和输入事件，`Winc` 路由到每窗口的 `App`。 `App` 管焦点、布局、后台结果、文档和重绘。 `view::draw` 使用 CPUI 的 `Frame` 绘制并生成 `Hits`，命中数据与实际可见层次绑定。见 [帧入口](../crates/winc-app/src/app/lifecycle/window.rs)、[绘制顺序](../crates/winc-app/src/view.rs) 和 [命中数据](../crates/winc-app/src/app/hits.rs)。
- 编辑区按可见行绘制。字形、鼠标选择、软换行、选区与 IME 共享文本度量及逻辑坐标。Markdown 由独立排版层生成绘制项。终端使用自己的网格与显示宽度。见 [编辑区域](../crates/winc-app/src/view/editor/area.rs)、[Markdown 排版](../crates/winc-typeset/src/lib.rs) 和 [终端网格](../crates/winc-app/src/view/terminal/grid.rs)。
- 编辑、文件、查找、Git、LSP 与远端服务拥有独立的数据和命令入口。后端变化应保留它们与 UI 的交互结果。见 [编辑器](../crates/winc-editor/src/lib.rs) 和 [本地及远端文件访问](../crates/winc-backend/src/lib.rs)。

## 实现边界

参考 GPUI Kit 将控件表现、交互基础和 GPU 渲染分层的做法。GPU 后端在 Winc 项目内实现，依赖只引入实际使用的基础渲染能力，GPUI Kit 保持为参考资料。Winc 自有窗口循环与绘图原语，渲染层须保留图元语义。当前 CPUI 0.1.4 使用 HarfRust、Skrifa 和 Zeno，它们为既有字体度量和字形路径提供基线。来源为 [GPUI Kit 架构](https://github.com/longbridge/gpui-kit#framework-architecture) 和 [Winc 依赖锁](../Cargo.lock)。

| 边界 | 实现要求 |
| --- | --- |
| 应用和布局 | 保留现有 `Frame` 级绘制入口、语义顺序、滚动原点和实际命中几何。 |
| 文字 | 保留字体选择、基线、字簇、字符宽度、Tab 和舍入。CPU 负责整形与轮廓准备，GPU 从轮廓生成覆盖度并缓存到图集。分别验证覆盖度与最终合成。 |
| 场景 | GPU 执行源图形、字形及图像的混合或光栅操作。裁剪、颜色空间、透明度、绘制顺序及捕获坐标与参考后端对齐。 |
| 呈现 | 明确设备初始化、帧成功语义、窗口大小和比例变化、遮挡、慢帧、surface 失效及恢复。只上传 CPU 成品帧属于 GPU 呈现，未替换场景渲染。 |
| 离屏与错误处理 | 窗口、截图和离屏测试使用同一 GPU 渲染器。设备不可用时报告错误。像素基准从迁移前的独立 Git 检出生成。 |

## 交付与验收

1. **冻结基准。** 使用同一提交、平台、窗口尺寸、字体、主题和缩放创建对照。保留事件、布局与命中断言。
2. **接入 GPU 绘制。** 优先验证重叠图元、文字和图像的真实 GPU 混合，并覆盖剪裁、色彩顺序、四角、遮挡、浮层和帧捕获。避免将 GPU 同步读回放进普通出帧路径。
3. **覆盖编辑与平台。** 检查中英及 emoji、选区、多光标、IME、工具提示、搜索、侧栏、设置和分屏。验证 macOS、Windows 与 Linux 上的系统窗口行为。模拟设备不可用和呈现失败，检查错误上报及可恢复的 surface 重建。
4. **对照性能。** 运行 `cargo xtask bench`，同时报告 GPU 提交和完成耗时及资源用量。源码预算包括首帧 200 ms、空闲物理内存 50 MB、编辑滚动 p95 2 ms、按键出帧 p95 4 ms、预览滚动 p95 3 ms。报告是否达标及测试平台。见 [基准源码](../xtask/src/bench.rs)。
5. **交付前核查。** 发布包只包含 GPU 渲染链。逐项追踪窗口与离屏入口、文本、图元、图像、裁剪、图层和捕获，检查设备失败时是否仍可进入软件绘制，并在真实设备记录结果。

现有行为测试可用 `cargo test --locked -p winc-app --lib app::snapshot`。截图可用 `WINC_SNAPSHOT_DIR` 指定导出位置，运行 `cargo test --locked -p winc-app --lib app::snapshot::shots -- --ignored`。见 [离屏测试](../crates/winc-app/src/app/snapshot/mod.rs)。

## 历史验证点（提交 5d5c887c）

macOS 可用 `WINC_RENDERER=metal cargo run --release -- --new-instance` 显式启用 Metal 字形混合。首次成功提交会输出 `winc: Metal completed its first glyph composition batch`。源码保留了 CPUI 0.1.4 的许可、度量及字形掩码生成，Metal 以原顺序混合覆盖率、次像素和 RGBA 字形，并沿用 CPUI 的整数舍入。参见 [Metal 批次](../vendor/cpui-render/src/draw/frame/metal.rs) 和 [计算内核](../vendor/cpui-render/src/draw/frame/glyph_masks.metal)。

该提交的范围是 macOS 不透明画布上的字形批次。其他图元、窗口呈现、透明画布和设备不可用时的绘制走 CPU。混合批次含区域复制和同步回写，保留 CPU 默认路径，以便对照和性能测量。该提交仅供迁移过程中核对字形合成结果。

### 字形阶段的验证

- macOS arm64 上，原版 CPU、候选 CPU 及候选 Metal 导出的 32 张 PNG 逐字节相同。场景含开始页、状态栏、编辑器置顶滚动、设置和缩放，含浅色及深色。Metal 运行日志确认完成了真实批次。
- CPU 和 Metal 模式各有 1121 项应用离屏测试通过，35 项忽略。原生窗口启动也同时观测到首次呈现和 Metal 成功标记。
- 同机调试版使用同一个 33,000 行 Rust 样本，每个后端运行 3 次、每次 300 帧，三次的滚动 p95 中位数为 CPU 0.70 ms、Metal 7.11 ms。区域复制和同步等待位于绘制热路径。默认启用前应先验证常驻 GPU 渲染目标，再执行发布版基准。
- 复测可对相同夹具分别运行 `WINC_RENDERER=cpu` 和 `WINC_RENDERER=metal`，用不同的 `WINC_SNAPSHOT_DIR` 导出并比较 PNG。两次运行使用相同字体、窗口参数、区域设置和构建配置，Metal 日志必须出现成功标记。像素对照覆盖本次测试场景，系统 IME、其他平台及发布模式性能仍需各自验证。
