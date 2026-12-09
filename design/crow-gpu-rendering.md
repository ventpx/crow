# crow 风格约定与 GPU 迁移规范

界面基线为 `3263a7cb`、crow `0.2.719`、CPUI Render `0.1.4`。前一版更完整的源码调查和迁移建议仍可用于理解模块职责，其提交基线为 `582dcfd8`。参见 [架构分析](crow-architecture.md) 和 [重构规范](crow-refactor-spec.md)。

## 风格与架构

- crow 的桌面构图由侧栏、编辑卡片、标签、状态栏和按场景显示的面板组成。默认窗口参考尺寸为 1280 × 820 逻辑像素，并受显示器工作区裁限。外边距和卡片间距均为 6，顶栏高 40，标签高 26，状态栏预留 26，默认侧栏宽 300。内置主题、用户主题与系统设置决定实际外观。来源为 [主题](../crates/crow-app/src/theme.rs)、[布局](../crates/crow-app/src/layout.rs) 和 [窗口初始尺寸](../crates/crow-app/src/app/lifecycle/placement.rs)。
- winit 交付窗口和输入事件，`Crow` 路由到每窗口的 `App`。 `App` 管焦点、布局、后台结果、文档和重绘。 `view::draw` 使用 CPUI 的 `Frame` 绘制并生成 `Hits`，命中数据与实际可见层次绑定。见 [帧入口](../crates/crow-app/src/app/lifecycle/window.rs)、[绘制顺序](../crates/crow-app/src/view.rs) 和 [命中数据](../crates/crow-app/src/app/hits.rs)。
- 编辑区按可见行绘制。字形、鼠标选择、软换行、选区与 IME 共享文本度量及逻辑坐标。Markdown 由独立排版层生成绘制项。终端使用自己的网格与显示宽度。见 [编辑区域](../crates/crow-app/src/view/editor/area.rs)、[Markdown 排版](../crates/crow-typeset/src/lib.rs) 和 [终端网格](../crates/crow-app/src/view/terminal/grid.rs)。
- 编辑、文件、查找、Git、LSP 与远端服务拥有独立的数据和命令入口。后端变化应保留它们与 UI 的交互结果。见 [编辑器](../crates/crow-editor/src/lib.rs) 和 [本地及远端文件访问](../crates/crow-backend/src/lib.rs)。

## 实现边界

参考 GPUI Kit 将控件表现、交互基础和 GPU 渲染分层的做法。GPU 后端在 crow 项目内实现，依赖只引入实际使用的基础渲染能力，GPUI Kit 保持为参考资料。crow 自有窗口循环与绘图原语，渲染层须保留图元语义。当前 CPUI 0.1.4 使用 HarfRust、Skrifa 和 Zeno，它们为既有字体度量和字形路径提供基线。来源为 [GPUI Kit 架构](https://github.com/longbridge/gpui-kit#framework-architecture) 和 [crow 依赖锁](../Cargo.lock)。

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

现有行为测试可用 `cargo test --locked -p crow-app --lib app::snapshot`。截图可用 `CROW_SNAPSHOT_DIR` 指定导出位置，运行 `cargo test --locked -p crow-app --lib app::snapshot::shots -- --ignored`。见 [离屏测试](../crates/crow-app/src/app/snapshot/mod.rs)。

## 当前实现与复测入口

`view::draw` 将窗口的逻辑几何、样式和文字记录为有序的绘制命令。CPU 准备字形轮廓、路径边和分块索引，WGSL 着色器计算像素覆盖度、采样图像并按绘制顺序合成。字形覆盖度缓存在有大小上限的 GPU 图集中。动画捕获和恢复使用设备上的缓冲区。窗口呈现直接读取设备端的帧结果；生成截图或导出图像时才读取像素。见 [场景与着色器](../vendor/cpui-render/src/gpu)、[原生窗口与设备](../vendor/crow-gpu-platform/src) 和 [离屏入口](../vendor/cpui-render/src/renderer/gpu_image.rs)。

SVG 的形状、渐变、图案、蒙版与滤镜也在 GPU 上执行。位图文件解码、字体整形、文档解析和原生 PDF 页面提取仍由各自的输入模块负责。预览层把生成的资源交给绘制层。见 [SVG](../crates/crow-preview/src/svg)、[位图解码](../crates/crow-preview/src/image.rs) 和 [PDF](../crates/crow-preview/src/pdf)。

像素回归使用独立编译的上游 `3263a7cb` 应用测试程序。两个版本须使用相同的平台、字体、主题和缩放。以下命令验证硬件绘制标记并严格比较导出的 PNG，差异会令命令返回失败。

```sh
python3 xtask/scripts/check-renderer-parity.py \
  --reference-binary /path/to/original/app_test \
  --reference-env-prefix "$cpu_env_prefix"
```

`cpu_env_prefix` 取参照版本的截图变量名前缀，即 `_SNAPSHOT_DIR` 前面的部分。

回滚按 Git 提交进行。保留原版工作树或原版测试程序可重复生成参照图。

## 迁移验证记录

基准程序是上游 `3263a7cb` 的独立构建。macOS 的真实窗口日志记录了 Metal 适配器 Apple M6 和首次呈现。窗口测试覆盖隐藏启动、零尺寸暂停和重新配置。测试进程可以读取 GPU 离屏结果；宿主的系统截图接口未能捕获原生窗口。

| 检查 | 结果 |
| --- | --- |
| 界面快照 | 在字形修正 `10fad500` 后，浅色和深色编辑器、设置、起始页、缩放等 32 张快照共 128,707,200 个像素，99.6550% 的像素与上游完全相同。32 张均有抗锯齿差异。最大单通道差为 43/255，其中 234 个像素有通道差超过 25。 |
| 像素差异定位 | 系统字体的交叉笔画需要按覆盖区域合并。修复前，超过 25 的像素有 7,793 个，最大通道差为 99。保留独立上游对照和严格失败条件，便于继续定位边缘。 |
| 窗口资源 | 帧捕获与恢复、圆角裁剪、透明离屏图、壁纸四种映射及六档透明度均有硬件像素断言。 |
| 原生发布版性能对照 | 同机、同一份 33,000 行 Rust 样本，两版本各 4 次。CPU 基准启动中位数 92.52 ms，GPU 阶段 `913c3270` 为 98.15 ms。滚动 p95 分别为 0.25 ms 和 9.32 ms。窗口帧耗时包含 FIFO 获取交换链图像时的等待；滚动结果超过 2 ms 的原始预算。 |
| 跨平台 | Windows x86_64 MSVC 和 Linux x86_64 GNU 的可执行目标通过交叉编译。两平台仍需要分别在物理 GPU 上验证呈现、窗口生命周期、IME 及像素输出。 |

PDF 页面资源沿用上游文档后端。macOS 在 CoreGraphics 位图上下文中绘制页面，Windows 使用 Windows.Data.Pdf，Linux 调用 Poppler；这些页面之后作为图像由 crow 的 GPU 绘制到窗口。保留上述后端可继续阅读原支持的 PDF 类型，PDF 内容本身的光栅化仍取决于平台。见 [PDF 页面入口](../crates/crow-preview/src/pdf.rs)。

### 发布构建复测

在 `c2b9d70c` 的渲染实现上，macOS 工作区 3,406 项测试通过、52 项忽略，独立运行的 vendored 渲染器测试 165 项通过。另行执行 8192 × 8192 SVG 导出测试，验证了 256 MiB RGBA 输出。无滤镜的大图可以在较小的 GPU 上分块；有跨块采样的滤镜需要整层能放入设备，超限时返回错误。测试模块位置调整后，`94b348aa` 通过格式和全工作区 Clippy 检查。

最终 macOS arm64 发布包的 `xtask bench 3` 实测如下。帧耗时含交换链等待。完整基准返回了预算超限。

| 场景 | 实测 | 项目预算 |
| --- | ---: | ---: |
| 大型 Rust 文件启动，中位数 | 111.0 ms | 200 ms |
| 大型 Rust 文件滚动，p95 | 9.4 ms | 2 ms |
| 普通输入到出帧，p95 | 9.0 ms | 4 ms |
| Markdown 预览滚动，p95 | 9.1 ms | 3 ms |
| 四个文件空载物理内存 | 50–61 MB | 50 MB |

### 大文件视口与 GPU 提交

打开文件时，后台线程识别编码，读取或索引内容，构建文档并预热起始视口的语法缓存。界面线程按请求编号安装结果。大文件在支持写时复制的卷上通过私有文件快照建立只读内存映射，外部程序截断原路径不会破坏映射。其他卷使用分块定位读取。修改、换行和编码仍由文档层管理。见 [大文件存储](../crates/crow-editor/src/document/large.rs) 和 [映射生命周期](../crates/crow-editor/src/document/large/mapping.rs)。

每个编辑窗格根据有效字号、换行和可用尺寸计算可见行，缓存上下各 24 行。连续滚动未编辑的大文件时，每个文档最多保留一个预取任务，按滚动方向在后台计算词法窗口。编辑使预取结果失效，缺少的可见行沿用原有词法规则补齐。折叠动画直接定位折叠前后的可见片段。小地图按自己的可见范围取样。视口裁剪共用原有的布局坐标和字形度量，以保证选区、命中测试和光标位置一致。见 [视口缓存](../crates/crow-app/src/app/editor/viewport.rs)。

GPU 在普通窗口帧复用三槽上传缓冲区，将场景数据合并写入，并复用已缓存的字形。无需截取中间图层的窗口帧在片段着色器中直接合成到交换链；需要捕获中间像素的特效及离屏输出使用 GPU 计算管线。两条路径共用同一套裁剪、混色和字形覆盖规则。文件总行数不决定上传量；窗口面积、屏内内容、字形缓存缺失和图片资源会影响实际字节数。测量时分别记录后台准备、界面安装、GPU 执行和含呈现等待的帧时间。实现见 [上传缓冲区](../vendor/cpui-render/src/gpu/upload.rs)。窗口实测、样本和复现步骤见 [视口与 GPU 实测](viewport-gpu-bench.md)。
