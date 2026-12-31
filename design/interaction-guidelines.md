# Crow 交互设计规范

**能自动确定的，不让用户选择。能一步完成的，不让用户多走一步。只有存在风险时，才打断用户。**

本文将 Apple Human Interface Guidelines 的桌面交互建议落实为 Crow 的产品约定。具体 Git 默认值、操作范围与快捷键由 Crow 定义。

## 如何判断是否需要弹窗

1. 当前对象、用户显式选择和已配置的目标能唯一确定意图时，直接执行。有多个候选且结果不同，才让用户补足缺失信息。
2. 可在原处完成的选择用菜单或行内控件。需要专注完成的一组输入才使用表单。避免在打开网页前重复询问网页已提供的字段。参见 [Modality](https://developer.apple.com/design/human-interface-guidelines/modality)。
3. 会丢失数据、覆盖共享历史或隐式扩大范围时，列清对象和后果，提供取消以及写明动作的按钮。保留用户主动开启的预览。参见 [Alerts](https://developer.apple.com/design/human-interface-guidelines/alerts)。

## 八项检查

| 检查项 | Crow 的验收标准 | Apple HIG |
| --- | --- | --- |
| 上下文 | 默认只处理当前对象。明确多选后显示数量，允许退出。对象失效时停止。 | [Context menus](https://developer.apple.com/design/human-interface-guidelines/context-menus) |
| 操作数量 | 每个任务只突出一个主操作。按钮写明实际结果，宽度变化不改变动作。 | [Buttons](https://developer.apple.com/design/human-interface-guidelines/buttons) |
| 合理默认值 | 优先使用当前上下文，尊重显式偏好。不为每次流程优化新增开关。有歧义的写入目标由用户选择。 | [Designing for macOS](https://developer.apple.com/design/human-interface-guidelines/designing-for-macos) |
| 渐进展示 | 高频动作在工具栏或操作对象旁可见，其他动作收入菜单。需要补充输入的菜单项使用省略号。 | [Toolbars](https://developer.apple.com/design/human-interface-guidelines/toolbars)、[Menus](https://developer.apple.com/design/human-interface-guidelines/menus) |
| 减少打断 | 不重复确认同一选择，不用模态框报告常规成功。 | [Modality](https://developer.apple.com/design/human-interface-guidelines/modality) |
| 即时反馈 | 操作中显示进度并防止重复执行。成功就地反馈，通知留给有用的下一步。失败说明原因并提供恢复入口。 | [Feedback](https://developer.apple.com/design/human-interface-guidelines/feedback) |
| 安全 | 高风险操作标出对象和后果，不自动重试写入。批量执行先检查全部目标，失败时说明实际结果。 | [Alerts](https://developer.apple.com/design/human-interface-guidelines/alerts) |
| 一致性 | 同名操作在不同入口具有相同范围。保留平台快捷键和退出方式。状态同时使用文字或图标表达。 | [Accessibility](https://developer.apple.com/design/human-interface-guidelines/accessibility) |

## 桌面布局与可读性

沿用 Crow 的共享字体、语义颜色和按钮组件。新页面浅色默认背景使用主题中的 `#F8F8F8`，保留暗色、用户主题与缩放。窄栏优先保留动词和影响范围，先截短路径等次要信息。参见 [Layout](https://developer.apple.com/design/human-interface-guidelines/layout)、[Typography](https://developer.apple.com/design/human-interface-guidelines/typography) 和 [Color](https://developer.apple.com/design/human-interface-guidelines/color)。

普通文字对比度目标至少 4.5∶1。按 [Crow 默认主题](../crates/crow-theme/src/crow.rs) 的不透明色值计算，使用下表作为静态基线。验收时另查悬停、选中、缩放及其他主题。

| 主题 | 卡片正文 | 卡片次要文字 | 主按钮文字 |
| --- | --- | --- | --- |
| Crow 夜航 | 11.68∶1 | 6.04∶1 | 4.92∶1 |
| Crow 晴昼 | 14.46∶1 | 5.85∶1 | 5.34∶1 |

## Git 示例

| 场景 | 操作与边界 |
| --- | --- |
| 当前仓库 | 从当前分支及其上游推导获取、拉取、发布或推送。打开多个项目不构成批量授权。 |
| 多选仓库 | 工具栏写明「推送 2 个仓库」。只处理显式选择，退出后恢复单仓库。仓库选择与提交文件勾选相互独立。 |
| 提交 | 主按钮明示是否推送。仅提交始终可达。没有可用远程或正在修改上次提交时，保留本地提交。 |
| 评审 | GitLab 同项目网页创建直接打开预填页面。普通推送仅提供入口，用户在网页或原生表单确认创建。 |
| 例外 | 强制推送、丢弃修改、跨仓库组合提交等保留保护。远端拒绝推送时不自动改写历史。 |
