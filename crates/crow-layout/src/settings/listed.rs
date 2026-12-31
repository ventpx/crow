//! 设置页中随状态列出的行。

use super::*;

/// 设置页中随状态列出的行：格式化页的各语言，Vim 分组下与快捷键冲突的键。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Listed {
    /// 本次查看设置时展开的高级分组，不写入偏好。
    pub advanced: Option<SettingsPage>,
    /// 「格式化工具」一组列出的语言 id。
    pub format: Vec<&'static str>,
    /// Some 表示有待导入的主题，值表示已有同名用户主题。
    pub theme_import: Option<bool>,
    /// 「修复工具」一组列出的语言 id。
    pub fix: Vec<&'static str>,
    /// 「服务器」一组列出的各行：（语言 id，该语言的第几个服务器）。语言包括配置了命令的、内置
    /// 服务器已安装的，以及在设置中加入的。
    pub lsp: Vec<(&'static str, usize)>,

    /// 「快捷键冲突」一组列出的键：与 `Ctrl` 组合、Vim 有命令、编辑区也有快捷键的字符。Vim
    /// 模式关闭时为空，不列出这一组。
    pub vim_keys: Vec<char>,
    /// 「生成提交信息」开关是否开启：关闭时隐藏提交信息提示词、AI 接口与请求头设置。
    pub ai_commit_enabled: bool,
    /// 「请求头」一组列出的请求头名称，即 `ai.headers` 中的各项，按名称排列。
    pub ai_headers: Vec<&'static str>,
    /// 打开的目录所在的远端主机（连接时输入的写法），在本机时为 `None`。为 `Some` 时远程页列出
    /// 这台主机的设置，格式化页和语言服务器页编辑这台主机的命令。
    pub remote_host: Option<&'static str>,
    /// 「默认环境变量」一组列出的变量名，即 `remote.env` 中的各项，按名称排列。
    pub remote_env: Vec<&'static str>,
    /// 「环境变量」一组列出的变量名，即 `remote_host` 的 `env` 中的各项，按名称排列。
    pub host_env: Vec<&'static str>,
    /// 已信任的 Git 仓库列表：（目录名，完整路径），用于 Git 设置页撤销单个或清除全部。
    pub git_trusted_repos: Vec<(String, String)>,
}

/// 设置项和组标题只保存 `&'static str`，[`kept`] 交出的文字记在这里，同一文字只保留一份。
static KEPT: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());

/// 返回与 `text` 相同、在程序运行期间一直有效的文字。用于随配置变化的名称（请求头、环境变量、
/// 主机），数量以用户填写过的文字为限。
pub fn kept(text: &str) -> &'static str {
    let mut known = KEPT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(&found) = known.iter().find(|&&found| found == text) {
        return found;
    }
    let found: &'static str = text.to_owned().leak();
    known.push(found);
    found
}
impl Listed {
    /// 返回设置项的说明，已信任仓库显示完整路径。
    pub fn description(&self, setting: Setting) -> Option<Cow<'_, str>> {
        match setting {
            Setting::GitTrustedRepo(i) => self
                .git_trusted_repos
                .get(i)
                .map(|(_, path)| Cow::Borrowed(path.as_str())),
            _ => setting.description(),
        }
    }
}
