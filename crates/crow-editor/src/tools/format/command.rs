//! 格式化命令的拆分和占位符展开：命令不经过 shell，按空白拆成参数。

use std::ffi::{OsStr, OsString};
use std::path::Path;

use super::{Language, Preset, Survey, Task};

pub(in crate::tools) use crow_config::split_tool_command as split;

/// 占位符：被格式化文件的完整路径。
pub(super) const FILE: &str = "{file}";
/// 占位符：交给工具就地改写的临时文件，工具的结果从该文件读回。
pub(super) const TEMP_FILE: &str = "{temp-file}";
/// 占位符：文件所属 crate 的 Rust 版次（`edition`）。
pub(super) const RUST_EDITION: &str = "{rust-edition}";

/// 展开 `arg` 中的占位符 [`FILE`]、[`TEMP_FILE`] 和 [`RUST_EDITION`]，结果仍是同一个参数。
///
/// 文件路径按 `OsStr` 原样放入（非 UTF-8 的路径也不改变），其中的空格等字符不会把参数拆开。
/// `edition` 为 `None` 时，`{rust-edition}` 展开为 `2021`；`temp` 为 `None` 时 `{temp-file}`
/// 原样保留。
pub(super) fn expand(
    arg: &str,
    file: &Path,
    temp: Option<&Path>,
    edition: Option<&str>,
) -> OsString {
    let mut out = OsString::new();
    let mut rest = arg;

    loop {
        let next = [FILE, TEMP_FILE, RUST_EDITION]
            .into_iter()
            .filter_map(|p| rest.find(p).map(|at| (at, p)))
            .min();
        let Some((at, placeholder)) = next else {
            out.push(rest);
            return out;
        };

        out.push(&rest[..at]);
        match placeholder {
            FILE => out.push(file),
            TEMP_FILE => out.push(temp.map_or(OsStr::new(TEMP_FILE), Path::as_os_str)),
            _ => out.push(edition.unwrap_or("2021")),
        }
        rest = &rest[at + placeholder.len()..];
    }
}

/// 预设向工具传递文档语言的方式。自定义命令和自动修复始终使用原路径。
#[derive(Debug, Clone, Copy)]
pub(super) enum Hint {
    Original,
    BiomeJsonc,
    Extension(&'static str),
    Prettier(&'static str),
}

/// 按实际选中的预设确定参数。尚未确定工具的计划在选定后重新构建。
pub(super) fn preset_hint(
    file: &Path,
    language: &Language,
    preset: &Preset,
    survey: Option<&mut Survey>,
) -> Hint {
    let program = preset.program();
    if preset.task != Task::Format
        || !matches!(
            program,
            "prettier" | "biome" | "oxfmt" | "clang-format" | "fantomas"
        )
    {
        return Hint::Original;
    }
    let native = crow_backend::native_lossy(file);
    let path = Path::new(native.as_ref());
    let ext = path.extension().unwrap_or_default();
    let known = language.matches_builtin_path(&native);
    let extensions = language.extensions;
    let language = language.id;
    // Biome 按文件名识别 tsconfig 和 VS Code 配置。只有其余的 .json 文件需要显式启用 JSONC。
    if program == "biome" && language == "jsonc" && ext.eq_ignore_ascii_case("json") {
        let builtin = known
            && !path.ends_with(".eslintrc.json")
            && !path.parent().is_some_and(|dir| dir.ends_with(".crow"));
        let dir = file.parent().unwrap_or(Path::new("/"));
        return if builtin || survey.is_some_and(|s| s.biome_sets_parser(dir)) {
            Hint::Original
        } else {
            Hint::BiomeJsonc
        };
    }
    // 工具看不到编辑器内的文件类型关联，也不一定认识 Crow 内置的配置文件名。
    let needs_hint = !known
        || match language {
            "jsonc" => ext.eq_ignore_ascii_case("crow-project"),
            "json" if program == "biome" => ext.is_empty() || ext.eq_ignore_ascii_case("geojson"),
            "json" => path.ends_with(".eslintrc"),
            "yaml" => path.ends_with(".yamllint"),
            _ => false,
        };
    if program == "prettier" {
        let parser = match language {
            "javascript" => "babel",
            "tsx" => "typescript",
            id => id,
        };
        return if needs_hint {
            Hint::Prettier(parser)
        } else {
            Hint::Original
        };
    }
    if !needs_hint {
        return Hint::Original;
    }
    extensions
        .first()
        .map_or(Hint::Original, |&ext| Hint::Extension(ext))
}

impl Hint {
    pub(super) fn path(self, file: &Path) -> std::borrow::Cow<'_, Path> {
        if let Self::Extension(ext) = self {
            let mut name = file.as_os_str().to_owned();
            name.push(".");
            name.push(ext);
            std::borrow::Cow::Owned(name.into())
        } else {
            std::borrow::Cow::Borrowed(file)
        }
    }

    pub(super) fn append(self, args: &mut Vec<OsString>) {
        match self {
            Self::BiomeJsonc => {
                args.push("--json-parse-allow-comments=true".into());
                args.push("--json-parse-allow-trailing-commas=true".into());
            }
            Self::Prettier(parser) => {
                args.push("--config-precedence=file-override".into());
                args.push(format!("--parser={parser}").into());
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
