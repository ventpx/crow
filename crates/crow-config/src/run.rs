//! 项目的调试配置和终端临时命令使用的参数。

use std::path::{Path, PathBuf};

use crow_i18n::t;

use crate::json::Json;
use crate::{
    ConfigProblem,
    problem::{self, Problems},
};

mod debug;
mod draft;

pub use debug::DebugConfig;
use debug::debug_config;
pub(crate) use debug::{DEBUG, DEBUG_FIELDS};
pub use draft::{DebugDraft, add_debug_config, debug_draft, drafts_debug};

/// 由调试器、语言服务器安装或当前文件生成的临时命令。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunConfig {
    /// 名字，在同一个文件中唯一。
    pub name: String,
    /// 交给 shell 执行的命令行。
    pub command: String,
    /// 追加在命令行之后的参数，每项按原样传给程序。
    pub args: Vec<String>,
    /// 工作目录，相对路径相对于打开的目录；`None` 表示打开的目录。
    pub cwd: Option<String>,
    /// 额外的环境变量，每项是（键，值），按键排序。
    pub env: Vec<(String, String)>,
}

/// 返回调试配置文件的路径。
pub fn run_configs_path(root: &Path) -> PathBuf {
    root.join(".crow").join("run.json")
}

/// 文件中可用的调试配置和遇到的问题。
pub type LoadedConfigs = (Vec<DebugConfig>, Vec<ConfigProblem>);

/// 读取项目调试配置。
///
/// 文件不存在时各项都为空。单项无效时跳过该项，其余仍可使用。`root` 可以在远端主机上，这时读取
/// 那台主机上的文件，要等待网络。
pub fn load_debug_configs(root: &Path) -> LoadedConfigs {
    let path = run_configs_path(root);
    match crow_backend::fs::read_to_string(&path) {
        Ok(text) => parse_debug_configs(&path, &text),
        Err(e) if crow_backend::fs::is_absent(&e) => LoadedConfigs::default(),
        Err(e) => {
            let problem = t!("config-run-read-failed", error = e.to_string());
            let problems = vec![ConfigProblem::file(&path, problem)];
            (Vec::new(), problems)
        }
    }
}

/// 仅在调试面板请求编辑时创建文件，已有文件保持不变。
///
/// `root` 在远端主机上时在那台主机上新建，要等待网络：文件由那台主机以不覆盖的方式创建，期间
/// 有别处建好同名文件时同样不改动。
///
/// # Errors
///
/// 无法创建目录或写入文件时返回对应的 `std::io::Error`。`root` 在远端主机上时还有连接的错误。
pub fn create_debug_configs(root: &Path) -> std::io::Result<bool> {
    create(root, "{\n  \"debug\": []\n}\n")
}

/// 以内容 `text` 新建 `root` 的配置文件，返回是否新建了文件，见 [`create_debug_configs`]。
fn create(root: &Path, text: &str) -> std::io::Result<bool> {
    let path = run_configs_path(root);
    if let Some(dir) = path.parent() {
        crow_backend::fs::create_dir_all(dir)?;
    }
    match crow_backend::fs::create_new(&path, text.as_bytes()) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e),
    }
}

/// 旧版项目的 configurations 段只保留在文件中，不再解析或执行。
pub fn parse_debug_configs(path: &Path, source: &str) -> LoadedConfigs {
    let root = match problem::root(path, source) {
        Ok(root) => root,
        Err(problems) => return (Vec::new(), problems),
    };
    let mut pending = problem::Pending::default();
    let mut problems = pending.root();
    let mut debug: Vec<DebugConfig> = Vec::new();
    for (key, value) in root.as_object().into_iter().flatten() {
        let problems = &mut problems.key(key);
        if key == "configurations" {
            continue;
        }
        if key != DEBUG {
            problems.unknown(
                key,
                [DEBUG],
                t!("config-run-unsupported-key", key = key.as_str()),
            );
            continue;
        }
        let Some(items) = value.as_array() else {
            problems.push(t!("config-not-array", name = key.as_str()));
            continue;
        };
        for (index, item) in items.iter().enumerate() {
            let problems = &mut problems.index(index);
            let Some(config) = debug_config(item, problems) else {
                continue;
            };
            if debug.iter().any(|c| c.name == config.name) {
                problems
                    .key("name")
                    .with_value(t!("config-run-duplicate-name", name = config.name));
            } else {
                debug.push(config);
            }
        }
    }
    (debug, pending.finish(path, source))
}

fn required(item: &Json, key: &str, problems: &mut Problems) -> Option<String> {
    let problems = &mut problems.key(key);
    let Some(value) = item.get(key) else {
        problems.on_key(t!("config-missing-field", key = key));
        return None;
    };
    let result = text(value).filter(|s| !s.trim().is_empty());
    if result.is_none() {
        problems.push(t!("config-run-required", name = key))
    }
    result
}

pub(crate) const SERVER_FIELDS: &[&str] = &["command", "args", "env"];
type CommandFields = (String, Vec<String>, Vec<(String, String)>);

/// 读取语言服务器的命令、参数和环境变量。
pub(crate) fn command_fields(
    item: &Json,
    fields: &'static [&'static str],
    problems: &mut Problems,
) -> Option<CommandFields> {
    let object = item.as_object()?;
    let command = required(item, "command", problems);
    let mut args = Vec::new();
    let mut env = Vec::new();
    let mut valid = true;
    for (key, value) in object {
        let problems = &mut problems.key(key);
        match key.as_str() {
            "command" => {}
            "args" => {
                let Some(values) = value.as_array() else {
                    problems.push(t!("config-not-array", name = "args"));
                    valid = false;
                    continue;
                };
                for (index, arg) in values.iter().enumerate() {
                    if let Some(arg) = text(arg) {
                        args.push(arg)
                    } else {
                        problems
                            .index(index)
                            .push(t!("config-run-string", name = "args"));
                        valid = false
                    }
                }
            }
            "env" => {
                let Some(values) = value.as_object() else {
                    problems.push(t!("config-not-object", name = "env"));
                    valid = false;
                    continue;
                };
                for (name, value) in values {
                    let problems = &mut problems.key(name);
                    if name.is_empty() || name.contains(['=', '\0']) {
                        problems.on_key(t!("config-env-name-invalid", name = name.as_str()));
                        valid = false;
                    } else if let Some(value) = text(value) {
                        env.push((name.clone(), value));
                    } else {
                        problems.push(t!("config-run-string", name = name.as_str()));
                        valid = false
                    }
                }
            }
            name if fields.contains(&name) => {}
            _ => problems.unknown(
                key,
                fields.iter().copied(),
                t!("config-run-unsupported-key", key = key.as_str()),
            ),
        }
    }
    valid.then_some((command?, args, env))
}

/// 返回字符串的内容；不是字符串或含 NUL（无法传给操作系统）时返回 `None`。
pub(crate) fn text(value: &Json) -> Option<String> {
    value
        .as_str()
        .filter(|s| !s.contains('\0'))
        .map(str::to_owned)
}

mod command;
pub use command::split_tool_command;

#[cfg(test)]
mod tests;
