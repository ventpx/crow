# Crow 内置文件图标替换计划与可行性

## 结论

可直接内置。Crow 的文件树、打开的编辑器、标签、快速打开、搜索、Git 文件和拖动预览共用 `view::draw_file_icon`。菜单另有入口，需要一起接入。沿用现有图标槽和 SVG 渲染器，资源编译进应用，离线可用。无需安装插件，也不受单份插件清单 64 项的限制。文件夹、应用标志和操作系统文件关联图标保持原样。

## 来源与取舍

|来源|上游规则|适配方式|
|---|---|---|
|[Symbols](https://github.com/miguelsolorio/vscode-symbols/tree/a405d32cca082d838ad7739b6d0044dea9dbbb79) · MIT|445 个扩展名，797 个完整文件名|主库。优先采用简洁彩色图形，覆盖语言、框架、工具配置和媒体。将 Vue、PHP 等依赖 VS Code 语言标识的规则转成扩展名。|
|[Simple Icons](https://github.com/sjml/vscode-simple-icons/tree/c793ea00bf212087a1b4e2e474181b2b4cd9c961) · 图标 CC0，代码 MIT|228 个扩展名，141 个完整文件名|补充 Cargo 清单和锁文件、Office 文档、动态库等。筛除依赖字体、动画或在小尺寸下难以辨认的图标。|

## 实施与验收

1. 合并两套规则，同键优先 Symbols。为常见工程补上 pubspec.yaml 等精确名称。保留来源许可和最终映射，构建过程无需访问 GitHub。
2. 先尊重用户已经启用的图标覆盖，再匹配内置完整文件名、最长复合扩展名、普通扩展名。内置匹配忽略 ASCII 大小写。没有匹配或渲染失败时使用原有主题图标。
3. 统一视图和菜单的选择逻辑，按显示比例栅格化并缓存，避免逐帧解析 SVG。检查浅色和深色背景下的对比度。
4. 验证 Cargo.toml、README.md、Dockerfile、.gitignore、组件、声明文件和未知类型。使用 Crow 渲染器逐个验证常规和高分屏尺寸的实际像素。回退时撤下内置匹配入口即可，原图标和用户配置均保留。

## 替换清单与示例

最终采用 259 个 SVG，其中 Symbols 227 个，Simple Icons 32 个。合并后有 811 条完整文件名规则和 497 条扩展名规则。每个图标可以对应多条规则，详见[完整映射表](../crates/crow-app/assets/document-icons/index.rs)。

|工程文件|语言与框架|文档与工具|
|---|---|---|
|<img src="../crates/crow-app/assets/document-icons/simple-file-toml-rust.svg" width="18"> Cargo.toml|<img src="../crates/crow-app/assets/document-icons/rust.svg" width="18"> main.rs|<img src="../crates/crow-app/assets/document-icons/readme.svg" width="18"> README.md|
|<img src="../crates/crow-app/assets/document-icons/simple-lock-rust.svg" width="18"> Cargo.lock|<img src="../crates/crow-app/assets/document-icons/vue.svg" width="18"> App.vue|<img src="../crates/crow-app/assets/document-icons/simple-msoffice-word.svg" width="18"> report.docx|
|<img src="../crates/crow-app/assets/document-icons/node.svg" width="18"> package.json|<img src="../crates/crow-app/assets/document-icons/react-ts.svg" width="18"> view.tsx|<img src="../crates/crow-app/assets/document-icons/simple-msoffice-excel.svg" width="18"> sheet.xlsx|
|<img src="../crates/crow-app/assets/document-icons/dart.svg" width="18"> pubspec.yaml|<img src="../crates/crow-app/assets/document-icons/ts-types.svg" width="18"> types.d.ts|<img src="../crates/crow-app/assets/document-icons/simple-msoffice-powerpoint.svg" width="18"> deck.pptx|
|<img src="../crates/crow-app/assets/document-icons/git.svg" width="18"> .gitignore|<img src="../crates/crow-app/assets/document-icons/ts-test.svg" width="18"> user.test.ts|<img src="../crates/crow-app/assets/document-icons/docker.svg" width="18"> Dockerfile|

Excel 文件优先使用 Simple Icons 的表格图标，避免与 CSV 混淆。Office 字母已改成路径，消除了系统字体依赖。较大的 Rsbuild、Rslib、Rspack、Kubb 和 Expressive Code 配置图标统一使用齿轮，Hugo 构建锁使用锁图标。CircleCI、Crystal、Babel、Yumma CSS、Node.js 和 Cargo 调整了明暗对比。

图标按 15 个逻辑像素绘制。首次命中时按需解析，在后台生成当前缩放比例的位图，完成后请求重绘。此期间可能短暂显示旧图标。每个窗口复用有容量上限的位图缓存。关闭插件不会关闭内置库。

## 更新和验证

从仓库根目录运行以下命令。仅更新资源时需要 Node.js 和上表指定版本的两个源码目录。正常编译直接使用已生成的 SVG 和索引。更新后检查未引用文件和根目录 NOTICE 中的署名。

```powershell
node xtask/document-icons.mjs target/ref-symbols target/ref-simple
$env:CROW_SNAPSHOT_DIR = "$PWD/target/document-icons-preview"
cargo test -p crow-app --lib -- document_icons plugin_icons_limit compound_extensions_are_accepted --test-threads=1
```

离屏测试使用 Crow 的 GPU 渲染器，需要可用的图形设备。设置截图目录后，可查看 `icons-light.png` 和 `icons-dark.png` 中的文件树及标签栏。
