//! 粘贴到终端：把剪贴板里的内容变成程序读得到的文字。
//!
//! 终端与程序之间只有字节流，无法传递剪贴板里的图片和复制的文件。各个命令行程序读取剪贴板图片
//! 的按键各不相同，程序在远端主机或 WSL 中时也读不到本机的剪贴板，但都接受粘贴进来的文件路径。
//! 因此文字原样粘贴，图片和文件换成程序所在的文件系统中的路径再粘贴。
//!
//! | 程序所在的位置 | 复制的文件 | 只有图片 |
//! |---|---|---|
//! | 本机 | 文件的路径 | 存为 PNG 文件，粘贴其路径（`local_paste`） |
//! | WSL | 按文字粘贴 | 存入该发行版的用户缓存，粘贴 Linux 路径 |
//! | 远端主机 | 传到该主机，粘贴那里的路径（`upload`） | 同左 |
//! | 无法访问本机文件 | 按文字粘贴 | 按文字粘贴 |

use crow_backend::Target;

use super::editor::path_text;
use super::*;

/// 标签中的程序所在的位置，决定剪贴板里的文件和图片怎样交给它。
enum Destination {
    /// 本机：程序能打开本机的文件。
    Local,
    /// WSL 发行版中的工作目录。
    Wsl(String),
    /// 远端主机：文件需要先传到该主机。
    Remote(Target),
    /// 无法访问本机的文件，例如在标签里又 `ssh` 到了其他主机。
    Unreachable,
}

impl Destination {
    /// 返回当前目录为 `cwd` 的标签中的程序所在的位置。
    fn of(cwd: &[u8], distro: Option<&str>) -> Destination {
        let path = bytes_path(cwd);
        if let Some(at) = crow_backend::locate(&path) {
            return Destination::Remote(at.target);
        }
        if let Some(distro) = distro {
            return Destination::Wsl(distro.to_owned());
        }
        if let Some(place) = crow_editor::wsl::locate_here(&path) {
            return Destination::Wsl(place.distro);
        }
        // OSC 7 的 file:///C:/... 会保留盘符前的斜杠。
        let drive =
            matches!(cwd, [b'/', letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic());
        if cfg!(windows) && cwd.starts_with(b"/") && !drive {
            return Destination::Unreachable;
        }
        Destination::Local
    }
}

/// WSL 工作区也使用远端路径，终端绑定的目标优先于程序上报的目录。
fn terminal_destination(tab: &TermTab) -> Destination {
    let destination = match &tab.remote_target {
        Some(target) => Destination::Remote(target.clone()),
        None => Destination::of(&tab.cwd, tab.wsl_distro.as_deref()),
    };
    match destination {
        Destination::Remote(target) => match target.distro() {
            Some(name) => Destination::Wsl(name.to_owned()),
            None => Destination::Remote(target),
        },
        other => other,
    }
}

pub(super) fn can_preview_native_paste(tab: &TermTab) -> bool {
    matches!(
        terminal_destination(tab),
        Destination::Local | Destination::Wsl(_)
    )
}

impl App {
    /// Codex 和 Claude Code 在 WSL 中不一定能读取 Windows 剪贴板。只在有图片时接管 Alt+V。
    #[cfg(windows)]
    pub(in crate::app) fn terminal_alt_v_image(&mut self) -> bool {
        let Some(tab) = self.terminal.tab() else {
            return false;
        };
        if tab.ended.is_some() || self.terminal.crashed || self.terminal_at_prompt() {
            return false;
        }
        // ConPTY 不报告前台进程。没有命令信息时只给开启括号粘贴的程序发送路径。
        let command = tab.busy().unwrap_or(&tab.process);
        let program = command.split_whitespace().next().unwrap_or_default();
        let name = std::path::Path::new(program)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let unknown = name.is_empty() || name.eq_ignore_ascii_case("wsl");
        if !(name.eq_ignore_ascii_case("codex")
            || name.eq_ignore_ascii_case("claude")
            || unknown && tab.modes.has(Modes::BRACKETED_PASTE))
        {
            return false;
        }
        let distro = match terminal_destination(tab) {
            Destination::Local => None,
            Destination::Wsl(name) => Some(name),
            Destination::Remote(_) | Destination::Unreachable => return false,
        };
        self.save_clipboard_image(tab.id, distro)
    }

    /// 粘贴到标签 `id`（当前目录为 `cwd`）时，剪贴板里有复制的文件、或没有文字（`text_empty` 为
    /// 真）而有图片时，换成程序所在位置的路径粘贴（见模块文档）。返回是否这样处理了；否则按文字
    /// 粘贴。
    ///
    /// 文件先于文字：从文件管理器复制文件时，剪贴板里同时有文件名的文字。
    pub(super) fn paste_files_or_image(&mut self, id: u16, cwd: &[u8], text_empty: bool) -> bool {
        let distro = self
            .terminal
            .tab()
            .and_then(|tab| tab.wsl_distro.as_deref());
        match Destination::of(cwd, distro) {
            Destination::Remote(target) => self.upload_paste(id, target, text_empty),
            Destination::Local => self.paste_local(id, text_empty),
            Destination::Wsl(distro) => text_empty && self.save_clipboard_image(id, Some(distro)),
            Destination::Unreachable => false,
        }
    }

    /// 在本机的标签 `id` 中粘贴复制的文件的路径（包括目录），没有文件而有图片时存为文件后粘贴
    /// 其路径（[`App::save_clipboard_image`]）。返回是否这样处理了。
    fn paste_local(&mut self, id: u16, text_empty: bool) -> bool {
        let files = self.clipboard.files();
        if !files.is_empty() {
            let paths: Vec<String> = files.iter().map(|file| path_text(file)).collect();
            self.confirmed_terminal_paste(id, paths.join(" "));
            return true;
        }
        text_empty && self.save_clipboard_image(id, None)
    }
}

#[cfg(windows)]
#[test]
fn wsl_paste_requires_a_known_distribution_for_unix_paths() {
    let launch = helper::launch(
        Some("wsl.exe -d Ubuntu"),
        Vec::new(),
        true,
        Integration::Off,
    );
    let distro = launch.wsl_distro();
    assert!(matches!(
        Destination::of(b"/home/me", distro.as_deref()),
        Destination::Wsl(name) if name == "Ubuntu"
    ));
    assert!(matches!(
        Destination::of(b"/home/me", None),
        Destination::Unreachable
    ));
}
