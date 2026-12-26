/// 工具栏按钮的位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonLocation {
    /// 标签栏右端。
    TabBar,
    /// 状态栏。
    StatusBar,
    /// 标签栏下方的工具栏工具栏。
    Toolbar,
}
