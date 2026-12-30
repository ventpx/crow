//! 终端临时命令使用的参数。

use crow_i18n::t;

use crate::json::Json;
use crate::problem::Problems;

/// 由语言服务器安装或当前文件生成的临时命令。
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
