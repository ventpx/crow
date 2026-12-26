//! 工具命令和运行平台。
use std::{borrow::Cow, path::Path};
fn program_name(program: &str, windows: bool) -> &str {
    if windows {
        let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
        match name.as_bytes() {
            [drive, b':', ..] if name == program && drive.is_ascii_alphabetic() => &name[2..],
            _ => name,
        }
    } else {
        program.rsplit('/').next().unwrap_or(program)
    }
}
/// 按 Windows 规则补全程序名，纯数字后缀视为版本号的一部分。
pub fn windows_program(program: &str) -> Cow<'_, str> {
    let name = program_name(program, true);
    if Path::new(name).extension().is_some_and(|suffix| {
        suffix
            .as_encoded_bytes()
            .iter()
            .any(|byte| !byte.is_ascii_digit())
    }) {
        Cow::Borrowed(program)
    } else {
        Cow::Owned(format!("{}.exe", program.trim_end_matches(['.', ' '])))
    }
}
/// 工具所在的操作系统。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Platform {
    /// macOS。
    Macos = 1,
    /// Linux（含 WSL）。
    Linux = 2,
    /// Windows。
    Windows = 4,
}

impl Platform {
    /// 本机操作系统。
    pub const LOCAL: Self = if cfg!(windows) {
        Self::Windows
    } else if cfg!(target_os = "macos") {
        Self::Macos
    } else {
        Self::Linux
    };

    /// 返回清单中使用的系统名称，也是 `${host:os}` 的取值。
    pub fn key(self) -> &'static str {
        match self {
            Self::Macos => "macos",
            Self::Linux => "linux",
            Self::Windows => "windows",
        }
    }

    /// 返回界面中使用的系统名称。
    pub fn name(self) -> &'static str {
        match self {
            Self::Macos => "macOS",
            Self::Linux => "Linux",
            Self::Windows => "Windows",
        }
    }
}
/// 校验语言标识：非空，只含小写字母、数字、`.`、`-` 与 `_`，不以点号结尾。
pub(crate) fn valid_language_id(id: &str) -> bool {
    !id.is_empty()
        && !id.ends_with('.')
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".-_".contains(&b))
}
