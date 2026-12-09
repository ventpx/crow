# 视口与 GPU 实测

## 条件和口径

测试机为 Apple M6，12 核 Metal GPU，24 GiB 内存，macOS 27.2.1。主显示器为 2560 × 1440、144 Hz，测量窗口为 1280 × 820 物理像素。基线为改造前的 `87eadb9c`，改造后的测量使用包含滚动预取的发布构建 `348b1e76`，最终发布后续整理了差异视图代码。两版使用同一台机器、同一份样本和相同的显示设置。

- **启动**测量启动新进程到文件内容首次呈现的时长。先读入测试样本以控制系统文件缓存，进程、字形图集和 GPU 资源在每次启动时重新建立。
- **连续滚动**每次采集 300 帧。应用耗时从绘制流程开始计时，包含交换链取帧、CPU 记录、命令编码、提交和呈现调用。之前的事件处理、动画准备和布局更新在帧准备阶段执行。该耗时与 GPU 执行耗时分别统计。
- **GPU 执行**用 Xcode Metal System Trace 附加到正常启动的进程，从 `metal-gpu-intervals` 表筛选该 PID 的顶层 `Active` 区间，按 GPU 帧号分组。统计有计算、顶点和片段阶段记录的完整帧。活动时间取区间并集，执行跨度从最早 GPU 区间开始到最后一个 GPU 区间结束。两种口径均排除交换链取帧与 CPU 工作。
- **上传字节**统计当帧从 CPU 暂存的场景数据和窗口合成参数，包含对齐填充。已缓存的壁纸与 GPU 内部拷贝不计入。预热后的统计取最后 260 个有效样本。旧版上传计数另用独立构建 `05ff7cc7` 采集，硬件执行时间以 Metal System Trace 的结果为准。
- **平台范围**以下运行数据来自 macOS Metal。Windows 和 Linux 的编译检查与各自的运行性能需要分别记录。

## 结果

两份合成 Rust 样本交替重复 `fn a() {}` 与 `fn ba() {}`，前 10 万行内容一致。使用默认配置，未启用小地图。下表为显示器保持唤醒时各跑一次的结果。帧耗时与上传的暖态样本都来自同一视口。

| 样本 | 字节数 / 行数 | 暖态上传 p50，旧版 → 新版 | 首帧上传，旧版 → 新版 | 滚动与呈现 p95，旧版 → 新版 |
| --- | ---: | ---: | ---: | ---: |
| 短合成 Rust | 1,050,000 / 100,000 | 166,208 → 107,812 B | 158,488 → 160,272 B | 9.30 → 9.26 ms |
| 长合成 Rust | 105,000,000 / 10,000,000 | 160,152 → 107,268 B | 153,212 → 155,076 B | 9.18 → 8.57 ms |
| 多样 Rust `huge.rs` | 138,161,269 / 4,000,005 | 377,708 → 157,048 B | 301,292 → 302,952 B | 8.71 → 8.58 ms |

合成文件长度相差 100 倍，暖态上传中位数仅相差 544 B（约 0.5%）。长合成文件的 CPU 场景记录、编码、提交及呈现调用总和 p95 为 **0.406 ms**，其中提交 p95 为 **0.038 ms**。交换链取帧 p95 为 **8.035 ms**。未固定显示器唤醒状态的批次里，同一旧版程序也曾出现约 0.6–1.1 ms 的滚动 p95，比较时应保持同一批次的显示设置与状态。

| 新版打开文件 | 后台读取 | 后台准备与预热 | UI 安装 |
| --- | ---: | ---: | ---: |
| 10 万行合成 Rust | 0.404 ms | 0.086 ms | 0.022 ms |
| 1,000 万行合成 Rust | 93.336 ms | 0.172 ms | 0.038 ms |
| 约 400 万行多样 Rust | 91.301 ms | 0.249 ms | 0.049 ms |

同一批次中，长合成文件进程的峰值内存足迹为 115.2 → 106.9 MiB，最大常驻集为 98.3 → 195.0 MiB。多样 Rust 样本的峰值内存足迹为 114.1 → 113.0 MiB，最大常驻集为 102.0 → 232.2 MiB。常驻集包含已访问的映射页，两个指标分别报告。启动批次曾出现系统等待数十秒的异常值，表中只列工作线程和 UI 安装本身观测到的耗时。

显示器保持唤醒时，`large.rs`（3,394,024 B、100,006 行）的真实窗口 Metal 跟踪分别取得旧版 157 帧、新版 142 帧暖态完整样本。

| 真实窗口 GPU 阶段 | p50，旧版 → 新版 | p95，旧版 → 新版 |
| --- | ---: | ---: |
| 计算光栅化 | 0.545 → 0.418 ms | 0.650 → 0.427 ms |
| 应用 GPU 活动区间并集，含上传、计算和窗口合成 | 0.623 → 0.488 ms | 0.872 → 0.543 ms |
| 从首项到末项应用 GPU 工作的执行跨度 | 0.643 → 0.506 ms | 0.872 → 0.572 ms |

计算光栅化 p95 已低于 0.5 ms，整帧 GPU 执行跨度 p95 仍高于 0.5 ms。早期 `ef87b226` 的 49 帧定点跟踪曾测得整帧跨度 p95 为 0.497 ms，说明较小样本会落在预算边缘。现以覆盖更多帧的同批对照为准。

同一新版用 1,000 万行合成文件滚动时，151 帧暖态完整样本的计算光栅化 p95 为 **0.395 ms**，活动 GPU 时间 p95 为 **0.521 ms**，整帧 GPU 执行跨度 p95 为 **0.551 ms**。

## 窗口直接合成

发布构建 `6244de71` 将普通窗口帧直接合成到交换链表面。需要帧捕获的场景沿用原有的计算光栅化和窗口合成顺序。以下为直接合成实际执行的暖态样本，`large.rs` 合并 3 次成功采集。

| 样本 | 有效帧 | 片段合成 p95 | GPU 活动 p95 | 整帧 GPU 跨度 p50 / p95 / 最大值 |
| --- | ---: | ---: | ---: | ---: |
| `large.rs` | 172 | 0.509 ms | 0.533 ms | 0.466 / 0.564 / 1.305 ms |
| 1,000 万行合成 Rust | 152 | 0.467 ms | 0.480 ms | 0.430 / 0.498 / 0.872 ms |

多样 Rust 样本的整帧 GPU 跨度 p95 从 0.572 降到 0.564 ms，仍高于 0.5 ms。长合成样本从 0.551 降到 0.498 ms，达到该样本的 p95 预算。另一组 300 帧诊断中，直接合成后两份等前缀文件的暖态上传中位数仍为 107,812 B 和 107,268 B，1,000 万行样本的滚动与呈现 p95 为 9.18 ms。

对 `large.rs` 交替执行各 3 次新进程启动。直接合成前后的首次内容呈现中位数为 147 → 158 ms，峰值内存足迹中位数为 106.3 → 100.0 MiB。此组使用已经预读的文件，关闭了诊断日志。

基线及直接合成版本在 Apple M6 上均实际渲染了 6 个截图用例，32 张 PNG 逐字节一致。直接合成路径还有独立的 GPU 纹理读回测试，RGBA8 和 BGRA8 的像素均与原计算管线逐字节一致。

## 复测

先运行 `cargo xtask samples`。两次构建可以交替运行，普通应用耗时使用关闭 GPU 诊断的运行，分别执行启动和滚动。查看 CPU 分段与上传启用 `CROW_GPU_TIMING`。macOS 可用 `caffeinate -du -t 180` 在测量期间保持显示器唤醒。

```sh
python3 - <<'PY'
from pathlib import Path

sample_dir = Path("target/samples")
block = b"fn a() {}\nfn ba() {}\n" * 50_000
for name, blocks in (("hundred-thousand.rs", 1), ("ten-million.rs", 100)):
    with (sample_dir / name).open("wb") as output:
        for _ in range(blocks):
            output.write(block)
PY
wc -lc target/samples/hundred-thousand.rs target/samples/ten-million.rs
```

```sh
CROW_BENCH=startup target/release/crow --new-instance target/samples/huge.rs
CROW_BENCH=scroll target/release/crow --new-instance target/samples/huge.rs
CROW_BENCH=scroll CROW_GPU_TIMING=1 target/release/crow --new-instance target/samples/huge.rs
```

`CROW gpu_frame` 行中的 `acquire_us`、`record_us`、`encode_us`、`submit_us` 和 `present_us` 分别报告软件观测到的阶段耗时。Apple M6 上 wgpu 抽样返回无效值，因此 macOS 的进程内日志只用于 CPU 阶段和上传数据。评价正常滚动耗时时关闭诊断。

```sh
CROW_BENCH=scroll target/release/crow --new-instance target/samples/large.rs &
app_pid=$!
xcrun xctrace record --template 'Metal System Trace' --attach "$app_pid" --output scroll.trace
xcrun xctrace export --input scroll.trace \
  --xpath "/trace-toc/run[@number='1']/data/table[@schema='metal-gpu-intervals']" \
  --output scroll-gpu.xml
```
