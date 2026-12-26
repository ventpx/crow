//! 用户改过的快捷键：按命令整组替换方案中的键，写在配置文件的 `keyboard.shortcuts` 中。
//!
//! 一个命令的键写成一个数组，空数组表示该命令不设快捷键；没写的命令沿用方案中的键。改过的键
//! 在其生效范围内取代其他命令的同一个键。

use std::collections::BTreeMap;

use crow_i18n::t;

use super::*;

/// 一条绑定的按键：第一段和组合键的第二段。
pub type Keys = (Stroke, Option<Stroke>);

/// 用户改过的快捷键，按命令在 [`ACTIONS`] 中的顺序排列。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Custom {
    entries: Vec<(Action, Vec<Keys>)>,
    /// 保留无法识别的带命名空间的命令，写回时沿用原值。
    retained: BTreeMap<String, Vec<String>>,
}

/// 快捷键错误及其所属的命令和按键序号。
#[derive(Debug)]
pub struct ShortcutProblem {
    command: String,
    index: Option<usize>,
    message: String,
}

impl std::fmt::Display for ShortcutProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// 按原文定位快捷键问题并合并到配置问题列表中。
pub fn locate_shortcuts(
    path: &std::path::Path,
    text: &str,
    problems: &mut Vec<crow_config::ConfigProblem>,
    errors: Vec<ShortcutProblem>,
) {
    if errors.is_empty() {
        return;
    }
    problems.extend(crow_config::ConfigProblem::shortcuts(
        path,
        text,
        errors.into_iter().map(|e| (e.command, e.index, e.message)),
    ));
    problems.sort_by_key(|p| (p.line, p.column));
}

impl Custom {
    /// 重置内置命令的快捷键，保留未知配置项。
    pub fn reset_all(&mut self) {
        self.entries.clear();
    }
    /// 读入配置文件中的 `shortcuts`（命令名 → 按键写法），返回改过的键和读入时的问题。
    ///
    /// 保留旧版本的命名空间条目，其余未知命令和无效按键记入问题。
    pub fn from_config(map: &BTreeMap<String, Vec<String>>) -> (Custom, Vec<ShortcutProblem>) {
        let mut custom = Custom::default();
        let mut problems = Vec::new();
        for (id, specs) in map {
            let problem = |index, message| ShortcutProblem {
                command: id.clone(),
                index,
                message,
            };
            let Some(action) = Action::from_id(id) else {
                if id.contains(['.', ':']) {
                    custom.retained.insert(id.clone(), specs.clone());
                } else {
                    problems.push(problem(
                        None,
                        t!("config-shortcut-unknown-command", name = id.as_str()),
                    ));
                }
                continue;
            };
            let mut keys = Vec::new();
            for (index, spec) in specs.iter().enumerate() {
                match parse_spec(spec) {
                    Some(parsed) if !keys.contains(&parsed) => keys.push(parsed),
                    Some(_) => {}
                    None => problems.push(problem(
                        Some(index),
                        t!(
                            "config-shortcut-invalid-key",
                            name = id.as_str(),
                            key = spec.as_str()
                        ),
                    )),
                }
            }
            custom.set(action, keys);
        }
        (custom, problems)
    }

    /// 返回写入配置文件的内容：命令名 → `os` 上的按键写法。
    pub fn to_config(&self, os: Os) -> BTreeMap<String, Vec<String>> {
        let mut map: BTreeMap<String, Vec<String>> = (self.entries.iter())
            .map(|(action, keys)| (action.id(), specs(keys, os)))
            .collect();
        map.extend(self.retained.clone());
        map
    }

    /// 把命令 `action` 的键改为 `keys`，空表示不设快捷键。
    pub fn set(&mut self, action: Action, keys: Vec<Keys>) {
        match self.entries.iter_mut().find(|(a, _)| *a == action) {
            Some(entry) => entry.1 = keys,
            None => {
                self.entries.push((action, keys));
                let order = |a: &Action| ACTIONS.iter().position(|x| x == a);
                self.entries.sort_by_key(|(a, _)| order(a));
            }
        }
    }

    /// 恢复命令 `action` 在方案中的键。
    pub fn reset(&mut self, action: Action) {
        self.entries.retain(|(a, _)| *a != action);
    }

    /// 从命令 `action` 改过的键中去掉与 `keys` 抢同一个键的；没改过该命令时不变。
    pub fn release(&mut self, action: Action, keys: Keys) {
        if let Some((_, list)) = self.entries.iter_mut().find(|(a, _)| *a == action) {
            list.retain(|&other| !clashes(other, keys));
        }
    }

    /// 返回方案 `preset` 在 `os` 上的绑定表合入改过的键之后的结果，生效范围小的绑定在前。
    ///
    /// 改过的命令在方案中的各生效范围内使用新键；方案中没有该命令时取另一套方案中的范围，
    /// 都没有时使用该命令的默认范围。方案中会挡住新键的同一个键（见 [`Binding::yields_to`]），
    /// 包括与新键的第一段相同的单键或组合键，都从其他命令上去掉。两个改过的命令用同一个键时，
    /// 互相挡住的由排在后面的命令得到该键；终端专用的绑定与其他范围的绑定互不挡住，两者都保留。
    pub fn apply(&self, preset: Preset, os: Os) -> Vec<Binding> {
        let base = preset.bindings(os);
        let mut others: Option<Vec<Vec<Binding>>> = None;
        let mut table = base.clone();
        let mut added: Vec<Binding> = Vec::new();
        for (action, keys) in &self.entries {
            let scopes = scopes(*action, &base, || {
                others.get_or_insert_with(|| Preset::ALL.map(|p| p.bindings(os)).to_vec())
            });
            table.retain(|b| b.action != *action);
            for &(first, second) in keys {
                for &when in &scopes {
                    let new = Binding {
                        action: *action,
                        first,
                        second,
                        when,
                    };
                    table.retain(|b| !b.yields_to(&new));
                    added.retain(|b| b.action == *action || !b.yields_to(&new));
                    added.push(new);
                }
            }
        }
        added.append(&mut table);
        added.sort_by_key(|b| b.when.breadth());
        added
    }
}

/// 按配置 `config` 中的键位方案和改过的快捷键安装键位表（见 [`install`]），返回读入时的问题。
pub fn install_from(config: &crow_config::Config) -> Vec<ShortcutProblem> {
    let preset = (config.keymap.as_deref())
        .and_then(Preset::from_key)
        .unwrap_or_default();
    let (custom, problems) = Custom::from_config(&config.shortcuts);
    install(preset, &custom);
    problems
}

/// 返回按键 `keys` 在 `os` 上的写法。
fn specs(keys: &[Keys], os: Os) -> Vec<String> {
    keys.iter().map(|&(a, b)| binding_spec(a, b, os)).collect()
}

/// 按键 `a` 与 `b` 是否抢同一个键：按键相同，或者一方是单键、另一方是以它开头的组合键。
pub fn clashes(a: Keys, b: Keys) -> bool {
    a.0 == b.0 && (a.1 == b.1 || a.1.is_none() || b.1.is_none())
}

/// 返回命令 `action` 在方案 `preset`（及系统 `os`）下的生效范围；当前方案未绑定时回退到其他方案，
/// 都没有时使用 [`Action::unbound_scope`]。
pub fn action_scopes(action: Action, preset: Preset, os: Os) -> Vec<When> {
    let base = preset.bindings(os);
    let mut others: Option<Vec<Vec<Binding>>> = None;
    scopes(action, &base, || {
        others.get_or_insert_with(|| Preset::ALL.map(|p| p.bindings(os)).to_vec())
    })
}

/// 返回命令 `action` 的生效范围：取自 `table`，其中没有时取自 `presets` 返回的各方案的表，
/// 都没有时使用该命令的默认范围。
fn scopes<'a>(
    action: Action,
    table: &[Binding],
    presets: impl FnOnce() -> &'a mut Vec<Vec<Binding>>,
) -> Vec<When> {
    let collect = |table: &[Binding]| {
        let mut scopes: Vec<When> = Vec::new();
        for b in table.iter().filter(|b| b.action == action) {
            if !scopes.contains(&b.when) {
                scopes.push(b.when);
            }
        }
        scopes
    };
    let own = collect(table);
    if !own.is_empty() {
        return own;
    }
    (presets().iter())
        .map(|table| collect(table))
        .find(|scopes| !scopes.is_empty())
        .unwrap_or_else(|| vec![action.unbound_scope()])
}
