# Git 交互优化执行计划

执行依据为 [Crow 交互设计规范](interaction-guidelines.md)。范围覆盖提交侧栏、文件树和仓库菜单、同步、推送与评审入口。沿用现有 Git 命令和安全检查。

| 阶段 | 工作 | 验收方式 |
| --- | --- | --- |
| [x] 1. 设计基线 | 写入项目约定与设计规范，核对默认操作、显式偏好和危险操作。 | 检查文档入口、HIG 依据及仓库跟踪规则。 |
| [x] 2. 操作范围 | 单仓库直接执行。显式多选时展示范围，工具栏与右键菜单共用同一批量操作。保留主动开启的预览。 | 在本地临时仓库验证只推送选中项、取消选择、失效目标、预览与失败。 |
| [x] 3. 提交与反馈 | 提交卡片统一主操作和下拉菜单。成功就地反馈，保留评审和错误恢复入口。 | 验证宽窄布局、仅提交、无远程、修改上次提交、快捷键和评审目标。 |
| [x] 4. 回归 | 核对多语言、进度、保护性确认和使用说明。 | 运行 Windows 可执行的 Git、界面、本地化测试和构建，检查差异与离屏截图。 |

常用路径以点击次数验收。已确定目标时，发布、推送、显式多选后的推送、打开同项目 GitLab 创建网页各一次。创建请求、解决冲突与有风险的写入保留必要步骤。

## 回归记录

Windows 定向测试通过 65 项，含应用与界面 47 项、Git 同步与网页目标 16 项、本地化 2 项。用临时本地仓库和裸仓库验证了操作范围、预览失效和拒绝推送后的获取。离屏检查了提交卡片和仓库选区。评审使用模拟接口和 URL 断言，未在线上创建请求。仅限 Unix 的用例未在 Windows 运行。

```powershell
cargo test --locked -p crow-app --lib -- git:: snapshot::git notification_positions_stack_inward_and_buttons_follow input::context_menu --test-threads=2
cargo test --locked -p crow-editor --lib -- git::web::tests git::sync::tests
cargo test --locked -p crow-i18n --lib
cargo build --locked -p crow
```
