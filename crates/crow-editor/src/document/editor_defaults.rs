/// 语言为一种语言给出的编辑器默认值，未给出的项为 `None`。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorDefaults {
    /// 制表符的显示宽度（`tabWidth`）。
    pub tab_width: Option<usize>,
    /// 语言没有指定缩进单位时，缩进是否使用空格（`insertSpaces`）。
    pub insert_spaces: Option<bool>,
    /// 是否自动换行（`wordWrap`）。
    pub word_wrap: Option<bool>,
    /// 长行参考线所在的列，严格递增（`rulers`）。
    pub rulers: Option<Vec<usize>>,
    /// 保存时是否先格式化（`formatOnSave`）。
    pub format_on_save: Option<bool>,
    /// 识别导入声明的正则表达式，匹配整行（`folding.imports`）。
    pub fold_imports: Option<String>,
}
