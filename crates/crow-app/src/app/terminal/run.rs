//! 终端内的临时命令（当前文件、调试、语言服务器安装），以及调试配置的后台读取。

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use crow_config::{
    ConfigProblem, RunConfig, create_debug_configs, load_debug_configs, run_configs_path,
};
use crow_i18n::t;
use crow_pty::protocol::ToHelper;

use super::TermTab;
use super::helper::{Integration, Launch, default_shell_applies, environment, launch, os_bytes};
use crate::app::NoticeKind;
use crate::app::debug::DebugEntry;
use crate::app::{App, UserEvent};

/// 传给辅助进程的环境变量，每项是（键，值）。
type Env = Vec<(Vec<u8>, Vec<u8>)>;

/// 一个临时命令和它所属的目录。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RunEntry {
    pub folder: PathBuf,
    pub config: RunConfig,
    /// 安装任务在内置服务器表中的下标，与同名项目命令区分。
    pub install: Option<u8>,

    /// 由调试器启动。
    pub debug: bool,
}

impl RunEntry {
    fn matches(&self, entry: &Self) -> bool {
        self.install == entry.install
            && self.debug == entry.debug
            && self.folder == entry.folder
            && self.config.name == entry.config.name
    }
}

/// 调试配置异步加载状态。
pub(crate) struct DebugConfigLoader {
    /// 向后台发出过几次读取；只采用最后一次的结果。
    loads: u64,
    /// 后台读好的配置的通道：发送端交给工作线程，接收端由界面线程轮询。
    results: (mpsc::Sender<Loaded>, mpsc::Receiver<Loaded>),
    /// 等配置读好后在界面线程上继续做的事（启动调试、打开菜单）。
    after: Vec<AfterLoad>,
}

impl Default for DebugConfigLoader {
    fn default() -> Self {
        Self {
            loads: 0,
            results: mpsc::channel(),
            after: Vec::new(),
        }
    }
}

/// 调试配置读好后在界面线程上继续做的事。
type AfterLoad = Box<dyn FnOnce(&mut App)>;

/// 后台读好的调试配置。
struct Loaded {
    /// 第几次读取，和读的是哪些目录的。
    load: u64,
    folders: Vec<PathBuf>,
    debug: Vec<DebugEntry>,
    /// 遇到的问题，每项是一条完整的提示。
    problems: Vec<ConfigProblem>,
    created: Option<(PathBuf, std::io::Result<bool>)>,
}

fn load_folders(folders: &[PathBuf]) -> (Vec<DebugEntry>, Vec<ConfigProblem>) {
    let mut debug = Vec::new();
    let mut messages = Vec::new();
    for folder in folders {
        let (debugs, problems) = load_debug_configs(folder);
        debug.extend(debugs.into_iter().map(|config| DebugEntry {
            folder: folder.clone(),
            config,
            file: false,
            target: None,
        }));
        messages.extend(problems);
    }
    messages.sort_by(|a, b| a.path.cmp(&b.path));
    (debug, messages)
}

/// 等辅助进程准备好、知道面板尺寸以后要启动的配置。
pub(super) struct RunStart {
    pub(super) entry: RunEntry,
    pub(super) launch: Launch,
    pub(super) env: Env,
    /// 写在输出之前的命令行。
    pub(super) banner: Vec<u8>,
    /// 标签上显示的名字。
    pub(super) label: String,
    /// 启动后替换的旧标签（编号）。
    pub(super) replaces: Option<u16>,
    /// 事先为标签保留的编号，没有时启动时再分配。
    pub(super) reserved: Option<u16>,
    /// 事先为标签保留的单调实例号，没有时启动时再分配。
    pub(super) instance: Option<u64>,
    /// 新标签放在后面，不切换面板正在看的标签。
    pub(super) quiet: bool,
}

impl RunStart {}

/// 运行命令行用的 shell 属于哪一类：决定启动参数和引号规则。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellKind {
    Posix,
    /// fish：单引号内的 `\` 和 `'` 前要加 `\`。
    Fish,
    /// Nushell：单引号内不能转义，参数写在双引号内。
    Nu,
    PowerShell,
    Cmd,
    /// `wsl.exe`：命令在发行版内由用户的 shell 执行。
    Wsl,
}

/// 按程序名判断 shell 的类别，不认识的按 POSIX shell 处理。
fn shell_kind(program: &[u8]) -> ShellKind {
    let program = String::from_utf8_lossy(program).to_ascii_lowercase();
    let name = program.rsplit(['/', '\\']).next().unwrap_or_default();
    match name.strip_suffix(".exe").unwrap_or(name) {
        "pwsh" | "powershell" => ShellKind::PowerShell,
        "cmd" => ShellKind::Cmd,
        "wsl" => ShellKind::Wsl,
        "fish" => ShellKind::Fish,
        "nu" => ShellKind::Nu,
        _ => ShellKind::Posix,
    }
}

/// 给参数加上 `kind` 对应的 shell 的引号，使它按原样传给程序。
///
/// PowerShell 中的参数一律写成单引号字符串：未加引号的 `,` 构成数组，`@` 开头是展开，`--%`
/// 之后不再解析。以 `=` 开头的参数也加引号，zsh 会把未加引号的 `=name` 换成程序的路径。
fn quote(arg: &str, kind: ShellKind) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_./=:@%+,".contains(c);
    if kind != ShellKind::PowerShell
        && !arg.is_empty()
        && !arg.starts_with('=')
        && arg.chars().all(plain)
    {
        return arg.to_owned();
    }
    match kind {
        ShellKind::Posix | ShellKind::Wsl => format!("'{}'", arg.replace('\'', r"'\''")),
        ShellKind::Fish => format!("'{}'", fish_single(arg)),
        ShellKind::Nu => format!("\"{}\"", nu_double(arg)),
        ShellKind::PowerShell => format!("'{}'", powershell_single(arg)),
        ShellKind::Cmd => format!("\"{}\"", msvcrt_quoted(arg)),
    }
}

/// 返回 cmd 双引号内表示 `text` 的写法。程序按 Microsoft C 运行库的规则拆分命令行：`"` 前的
/// 一串 `\` 要加倍才表示自身，包括结尾的右引号之前的那一串。`"` 本身写成 `""`。
fn msvcrt_quoted(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    let mut backslashes = 0;
    for c in text.chars() {
        match c {
            '\\' => {
                backslashes += 1;
                continue;
            }
            '"' => {
                quoted.extend(std::iter::repeat_n('\\', backslashes * 2));
                quoted.push_str("\"\"");
            }
            _ => {
                quoted.extend(std::iter::repeat_n('\\', backslashes));
                quoted.push(c);
            }
        }
        backslashes = 0;
    }
    quoted.extend(std::iter::repeat_n('\\', backslashes * 2));
    quoted
}

/// 返回 PowerShell 单引号内表示 `text` 的写法：PowerShell 把 `'` 与 U+2018 至 U+201B 都当作
/// 单引号，各自重复一次。
fn powershell_single(text: &str) -> String {
    let mut literal = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\'' | '\u{2018}'..='\u{201b}') {
            literal.push(c);
        }
        literal.push(c);
    }
    literal
}

/// 返回 fish 单引号内表示 `text` 的写法：`\` 和 `'` 前加 `\`。
fn fish_single(text: &str) -> String {
    text.replace('\\', r"\\").replace('\'', r"\'")
}

/// 返回 Nushell 双引号内表示 `text` 的写法：`\` 和 `"` 前加 `\`。
fn nu_double(text: &str) -> String {
    text.replace('\\', r"\\").replace('"', r#"\""#)
}

/// 拼出交给 shell 的命令行：命令加上加了引号的参数。
fn command_line(config: &RunConfig, kind: ShellKind) -> String {
    let mut line = config.command.clone();
    for arg in &config.args {
        line.push(' ');
        line.push_str(&quote(arg, kind));
    }
    line
}

/// 返回启动方式 `launch` 使用的 shell 的类别。
fn launch_kind(launch: &Launch, windows: bool) -> ShellKind {
    match &launch.program {
        Some(program) => shell_kind(program),
        None if windows => ShellKind::PowerShell,
        None => ShellKind::Posix,
    }
}

/// 返回写在输出之前的一行：淡色的命令行，工作目录不是打开的目录时写在后面。
///
/// 这一行带 shell 集成的命令边界标记（OSC 133 `A`、`B`，行尾 `C`），与终端里输入的命令一样
/// 成为一个命令块：滚动时命令行吸顶，程序退出后由辅助进程写入结束标记和退出码。配置来自项目
/// 仓库，控制字符换成空格，不能借此改写终端的内容。
fn banner(config: &RunConfig, kind: ShellKind) -> Vec<u8> {
    let mut line = format!("▶ {}", command_line(config, kind));
    if let Some(cwd) = config.cwd.as_deref().filter(|cwd| *cwd != ".") {
        line.push_str(&format!("  ({cwd})"));
    }
    let line: String = (line.chars())
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    format!("\x1b]133;A\x07\x1b]133;B\x07\x1b[2m{line}\x1b[0m\r\n\x1b]133;C\x07").into_bytes()
}

/// 返回运行 `config` 的启动方式和完整的环境变量；`env` 是继承的环境。
///
/// 命令由用户的 shell 执行，和在终端里输入一样可以使用别名、管道和配置文件设置的 `PATH`。环境变量
/// 不经 `wsl.exe` 传递，在发行版内的命令行中设置。`root` 在远端主机上时命令在那台主机上运行，
/// 环境变量也在那里设置（见 [`remote::remote_run`]），`env` 原样交给本机的 `ssh`。
///
fn run_launch_mode(
    config: &RunConfig,
    root: &Path,
    shell: Option<&str>,
    windows: bool,
    mut env: Env,
    terminal: bool,
) -> (Launch, Env) {
    if terminal && let Some(launch) = remote::remote_run(config, root) {
        return (launch, env);
    }
    let dir = run_working_directory(config, root);
    if let Some(at) = crow_backend::locate(&dir) {
        return (remote_run_launch(&at, config, terminal), env);
    }

    let dir = os_bytes(dir.as_os_str());
    // 默认 shell 是本机的命令：目录在 WSL 发行版中时命令在发行版内运行。
    let shell = shell.filter(|_| default_shell_applies(&dir, windows));
    let mut launch = launch(shell, dir, windows, Integration::Off);
    let kind = launch_kind(&launch, windows);
    let line = command_line(config, kind);
    let args: Vec<String> = match kind {
        ShellKind::Posix | ShellKind::Fish | ShellKind::Nu if terminal => {
            vec!["-i".into(), "-c".into(), line]
        }
        ShellKind::Posix | ShellKind::Fish | ShellKind::Nu => vec!["-c".into(), line],

        ShellKind::PowerShell => vec!["-NoLogo".into(), "-Command".into(), line],

        ShellKind::Cmd if windows => vec!["/S".into(), "/C".into(), format!("\"{line}\"")],
        ShellKind::Cmd => vec!["/C".into(), line],
        ShellKind::Wsl => {
            let script = if terminal {
                r#"command=$1; shift; exec env -- "$@" "${SHELL:-/bin/sh}" -lic "$command""#
            } else {
                r#"command=$1; shift; exec env -- "$@" "${SHELL:-/bin/sh}" -lc "$command""#
            };
            let (command, line) = { (line, None) };
            ["--exec", "sh", "-c", script, "sh"]
                .into_iter()
                .map(str::to_owned)
                .chain([command])
                .chain((config.env.iter()).map(|(key, value)| format!("{key}={value}")))
                .chain(line)
                .collect()
        }
    };
    launch.args.extend(args.into_iter().map(String::into_bytes));
    // cmd 不识别 `\"`，命令行原样传递，不按参数的规则加引号。
    if windows && kind == ShellKind::Cmd {
        let index = launch.args.len() - 1;
        launch
            .args
            .insert(index, crow_pty::protocol::RAW_CMD_TAIL.to_vec());
    }

    for (key, value) in config.env.iter().filter(|_| kind != ShellKind::Wsl) {
        env.retain(|(old, _)| {
            if windows {
                !old.eq_ignore_ascii_case(key.as_bytes())
            } else {
                old != key.as_bytes()
            }
        });
        env.push((key.clone().into_bytes(), value.clone().into_bytes()));
    }
    (launch, env)
}

fn run_working_directory(config: &RunConfig, root: &Path) -> PathBuf {
    config
        .cwd
        .as_ref()
        .map_or_else(|| root.to_path_buf(), |cwd| root.join(cwd))
}

impl App {
    /// 在后台重新读取各目录的调试配置；调试模块关着或没有打开目录时清空。
    pub(in crate::app) fn reload_debug_configs(&mut self) {
        self.reload_debug_configs_then(|_| {});
    }

    /// 同 [`App::reload_debug_configs`]，配置读好换上后在界面线程上调用 `after`；期间换了目录时
    /// 不调用。
    pub(in crate::app) fn reload_debug_configs_then(
        &mut self,
        after: impl FnOnce(&mut App) + 'static,
    ) {
        self.load_debug_configs_then(None, after);
    }

    /// 同 [`App::reload_debug_configs_then`]，给出 `create` 时先在后台为这个目录新建配置文件
    /// （[`create_debug_configs`]）再读取。目录可能在远端主机上，读写都不在界面线程上进行。
    fn load_debug_configs_then(
        &mut self,
        create: Option<PathBuf>,
        after: impl FnOnce(&mut App) + 'static,
    ) {
        self.debug_loader.loads += 1;
        self.debug_loader.after.push(Box::new(after));
        let load = self.debug_loader.loads;
        let folders = self.debug_folders();
        if folders.is_empty() && create.is_none() {
            self.debug_configs_loaded(Vec::new(), Vec::new());
            return;
        }
        let sender = self.debug_loader.results.0.clone();
        self.spawn_then(UserEvent::DebugConfigsLoaded, move || {
            let created = create.map(|folder| {
                let result = create_debug_configs(&folder);
                (folder, result)
            });
            let (debug, problems) = load_folders(&folders);
            let _ = sender.send(Loaded {
                load,
                folders,
                debug,
                problems,
                created,
            });
        });
    }

    /// 返回读取调试配置的目录：打开的目录在前，其后是附加的目录；调试模块关着时为空。
    pub(in crate::app) fn debug_folders(&self) -> Vec<PathBuf> {
        let workspace = self.editor.workspace.as_ref();
        let folders = workspace.filter(|_| self.debug_enabled()).into_iter();
        folders
            .flat_map(|ws| ws.folders().map(Path::to_path_buf))
            .collect()
    }

    /// 收取后台读好的调试配置：只采用最后一次读取的，期间换了目录的丢弃。新建配置文件的结果
    /// 总是处理（[`App::debug_configs_created`]）。
    pub(in crate::app) fn poll_debug_configs(&mut self) {
        while let Ok(loaded) = self.debug_loader.results.1.try_recv() {
            if let Some((folder, result)) = loaded.created {
                self.debug_configs_created(folder, result);
            }
            if loaded.load != self.debug_loader.loads {
                continue;
            }
            if self.debug_folders() == loaded.folders {
                self.debug_configs_loaded(loaded.debug, loaded.problems);
            } else {
                self.debug_loader.after.clear();
            }
        }
    }

    /// 换上读好的调试配置，报告其中新出现的问题，再做等着它的事。
    fn debug_configs_loaded(&mut self, entries: Vec<DebugEntry>, problems: Vec<ConfigProblem>) {
        let changed = self.debug.entries != entries;
        self.debug.entries = entries;
        self.update_config_notice(&problems, |p| p.path.ends_with(".crow/run.json"));
        if changed {
            self.relayout();
            self.request_redraw();
        }
        for after in std::mem::take(&mut self.debug_loader.after) {
            after(self);
        }
    }

    pub(in crate::app) fn switch_debug_configs(&mut self) {
        self.debug.entries.clear();
        self.debug_loader.after.clear();
        self.reload_debug_configs();
    }

    /// 一批文件变化里有某个目录的调试配置文件时重新读取。
    pub(in crate::app) fn debug_configs_changed(&mut self, rescan: bool, paths: &[PathBuf]) {
        if !self.debug_enabled() {
            return;
        }
        let Some(workspace) = &self.editor.workspace else {
            return;
        };
        let affected = |path: &PathBuf| {
            path.ends_with(".crow/run.json")
                && workspace
                    .folders()
                    .any(|folder| *path == run_configs_path(folder))
        };
        if rescan || paths.iter().any(affected) {
            self.reload_debug_configs();
        }
    }

    /// 配置 `entry` 的程序还在运行时返回（终端在第几栏，终端的编号），终端可以是拆分出的。
    fn running_config(&self, entry: &RunEntry) -> Option<(usize, u16)> {
        if self.terminal.crashed {
            return None;
        }
        let running = |tab: &TermTab| {
            tab.ended.is_none() && tab.run.as_ref().is_some_and(|run| run.matches(entry))
        };
        (0..self.terminal.group_count()).find_map(|at| {
            let mut panes = self.terminal.group_tabs(at).iter().flat_map(TermTab::panes);
            Some((at, panes.find(|tab| running(tab))?.id))
        })
    }

    /// 按用户的操作启动 `entry`，见 [`App::start_run_as`]。
    pub(in crate::app) fn start_run(&mut self, entry: RunEntry) {
        self.start_run_as(entry, true);
    }

    /// 启动 `entry`：还在运行时先停止，退出后再启动；已退出的标签被新标签替换。`asked` 为假时
    /// 不是用户刚刚要求的（停止之后重新启动），不切换编辑区的标签。
    pub(super) fn start_run_as(&mut self, entry: RunEntry, asked: bool) {
        if entry.install.is_some() && (!self.lsp_enabled() || !self.terminal_enabled()) {
            return;
        }

        // 辅助进程退出了：先恢复其他标签，调试配置的旧标签随之消失。
        if self.terminal.crashed {
            self.restart_terminal_tab();
        }
        // 这个配置的标签在别的栏里：改用那一栏，在原来的标签里重新运行。
        let folder = &entry.folder;
        let has = |tab: &TermTab| {
            tab.run.as_ref().is_some_and(|run| {
                if entry.install.is_some() {
                    run.install == entry.install && run.folder == *folder
                } else {
                    run.matches(&entry)
                }
            })
        };
        // 还在运行的优先于已退出的。
        let find = |running: bool| {
            (0..self.terminal.group_count()).find_map(|at| {
                (self.terminal.group_tabs(at).iter().flat_map(TermTab::panes))
                    .find(|pane| has(pane) && pane.ended.is_none() == running)
                    .map(|pane| (at, pane.id, running))
            })
        };
        let old = find(true).or_else(|| find(false));
        if let Some((at, ..)) = old
            && (asked || self.terminal.editor_at(at).is_none())
        {
            self.focus_terminal_group(at);
        }
        if let Some((_, id, true)) = old {
            if let Some(index) = self.terminal.index_of(id) {
                self.activate_terminal_tab(index);
            }
            if entry.install.is_some() {
                self.reveal_run_panel(Some(id), asked);
                return;
            }
            let t = &mut self.terminal;
            if let Some(tab) = t.by_id(id) {
                tab.rerun = true;
                // 退出后按这一次的配置启动：配置文件在运行期间可能已修改。
                tab.run = Some(entry);
            }
            if let Some(client) = &t.client {
                client.send(&ToHelper::Stop { tab: id });
            }
            self.drop_other_tab_state();
            self.reveal_run_panel(Some(id), asked);
            return;
        }
        // 临时命令不经过交互式 shell 的集成脚本，不涉及 Python 环境的加载。
        let prompt = self.config.terminal_prompt != Some(false);
        let base = crow_backend::local::environment();
        let env = environment(base, prompt, &super::python::TermPython::Found, false);
        // 安装时使用默认 shell，避免本机命令被转到配置的 WSL 发行版。
        let shell = self
            .config
            .terminal_shell
            .as_deref()
            .filter(|_| entry.install.is_none());
        let config = &entry.config;

        let (launch, env) = run_launch_mode(config, &entry.folder, shell, cfg!(windows), env, true);
        let shown = config;
        let kind = remote::host_kind(&entry.folder);
        let banner = banner(shown, kind.unwrap_or(launch_kind(&launch, cfg!(windows))));
        let label = entry.config.name.clone();
        let replaces = old.map(|(_, id, _)| id);
        self.terminal.run_queue.push(RunStart {
            entry,
            launch,
            env,
            banner,
            label,
            replaces,
            reserved: None,
            instance: None,
            quiet: false,
        });
        self.reveal_run_panel(replaces, asked);
    }

    /// 显示终端 `old` 所在的面板并启动辅助进程，`old` 不存在时显示默认面板，在编辑区中时切到它的
    /// 标签，不动面板。`switch` 为假时编辑区的标签也不动。面板中的终端不取得焦点，不打断正在进行
    /// 的编辑。
    fn reveal_run_panel(&mut self, old: Option<u16>, switch: bool) {
        let at = (old.and_then(|id| self.terminal.group_of(id)))
            .unwrap_or_else(|| self.ensure_terminal_panel_group());
        match self.terminal.editor_at(at) {
            Some(document) if switch && !self.terminal.group_shown(at) => {
                let focus = self.focus;
                self.focus_editor_terminal_document(document);
                self.set_focus(focus);
            }
            Some(_) => {}
            None => {
                let dock = self.terminal.group_dock(at);
                self.reveal_terminal_dock(dock);
                self.set_dock_open(dock, true);
                self.hide_aux_tab(dock);
            }
        }
        if self.terminal.height <= 0.0 {
            self.terminal.height = super::DEFAULT_HEIGHT;
        }
        self.start_terminal();
        self.terminal_activated();
        self.relayout();
        self.request_redraw();
    }

    fn stop_config(&mut self, entry: &RunEntry) {
        let Some((at, id)) = self.running_config(entry) else {
            return;
        };
        self.with_terminal_group(at, |app| {
            let t = &mut app.terminal;
            if let Some(tab) = t.by_id(id) {
                tab.rerun = false;
                tab.stopped = true;
            }
            if let Some(client) = &t.client {
                client.send(&ToHelper::Stop { tab: id });
            }
        });
    }

    /// 打开目录 `folder` 的配置文件。
    pub(in crate::app) fn edit_debug_configs_in(&mut self, folder: PathBuf) {
        self.load_debug_configs_then(Some(folder), |_| {});
    }

    fn debug_configs_created(&mut self, folder: PathBuf, result: std::io::Result<bool>) {
        match result {
            Ok(_) => {
                self.open_path(&run_configs_path(&folder));
            }
            Err(error) => {
                self.notify(
                    NoticeKind::Error,
                    t!("debug-create-failed", error = error.to_string()),
                );
            }
        }
    }

    pub(in crate::app) fn discard_lsp_installs(&mut self) {
        self.terminal
            .run_queue
            .retain(|start| start.entry.install.is_none());
    }

    /// 编号是 `id` 的临时命令标签的程序退出了：不在眼前时用标签上的小点提醒，失败时再提示一声。
    pub(super) fn run_tab_exited(&mut self, id: u16, code: i32) {
        self.debug_build_exited(id, code);
        let t = &mut self.terminal;
        let seen = t.group_shown(t.group_at) && t.index_of(id) == Some(t.active);
        let Some(tab) = t.by_id(id).filter(|tab| !tab.stopped) else {
            return;
        };
        let Some(run) = &tab.run else { return };
        if !seen {
            tab.unseen = Some(code != 0);
        }
        if let Some(index) = run.install {
            if self.config.lsp_enabled != Some(true) {
                return;
            }
            if code == 0 {
                let dir = run.folder.clone();
                self.recheck_lsp_install(index, dir);
                return;
            }
        } else if seen {
            return;
        }
        let name = tab.name.clone();
        if code != 0 {
            self.notify(
                NoticeKind::Error,
                t!("terminal-run-failed", name = name.as_str(), code = code),
            );
        }
    }

    /// 关闭已被新终端换下的旧终端 `replaced`。
    pub(super) fn retire_run_tabs(&mut self, replaced: Vec<u16>) {
        for old in replaced {
            if let Some(client) = &self.terminal.client {
                client.send(&ToHelper::Close { tab: old });
            }
            self.forget_terminal_tab(old);
        }
    }
}

#[cfg(test)]
impl super::TerminalPanel {
    /// 测试用：返回等待启动的临时命令列表。
    pub(crate) fn queued_run_configs(&self) -> Vec<&crow_config::RunConfig> {
        self.run_queue
            .iter()
            .map(|start| &start.entry.config)
            .collect()
    }
}

mod debug;
mod remote;
mod script;

#[cfg(test)]
mod tests;

use super::helper::{host_env, remote_command_launch};
use super::shells::program_path;
fn remote_shell(at: &crow_backend::Location) -> ShellKind {
    if crow_backend::remote::host(&at.target).is_some_and(|host| host.is_windows()) {
        ShellKind::PowerShell
    } else {
        ShellKind::Posix
    }
}
fn quoted(text: &str, kind: ShellKind) -> String {
    match kind {
        ShellKind::PowerShell => format!("'{}'", powershell_single(text)),
        ShellKind::Fish => format!("'{}'", fish_single(text)),
        ShellKind::Nu => format!("\"{}\"", nu_double(text)),
        _ => format!("'{}'", text.replace('\'', r"'\''")),
    }
}
fn printf_literal(script: &str) -> String {
    let mut literal = String::with_capacity(script.len());
    for byte in script.bytes() {
        if byte.is_ascii_alphanumeric() || b" _./:=,+-".contains(&byte) {
            literal.push(char::from(byte));
        } else {
            literal.push_str(&format!("\\{byte:03o}"));
        }
    }
    literal
}
const QUIET_PROGRESS: &str = "$ProgressPreference = 'SilentlyContinue'\n";

fn remote_run_launch(at: &crow_backend::Location, config: &RunConfig, terminal: bool) -> Launch {
    let host = crow_backend::remote::host(&at.target);
    let settings_shell = remote_shell(at) == ShellKind::PowerShell;
    let dir = host
        .filter(|host| host.is_windows())
        .and_then(|_| crow_backend::host_path::windows_text(&at.path))
        .unwrap_or_else(|| String::from_utf8_lossy(&at.path).into_owned());
    let line = if settings_shell {
        let kind = ShellKind::PowerShell;
        let mut script = format!(
            "{QUIET_PROGRESS}Set-Location -ErrorAction Stop -LiteralPath {}\n",
            quoted(&dir, kind)
        );
        let host_env = host_env::powershell_env(&at.target, &[]);
        if !host_env.is_empty() {
            script.push_str(host_env.trim_end());
            script.push('\n');
        }
        for (key, value) in &config.env {
            script.push_str(&format!(
                "[Environment]::SetEnvironmentVariable({}, {})\n",
                quoted(key, kind),
                quoted(value, kind)
            ));
        }
        script.push_str(&command_line(config, kind));
        script.push_str(
            "\nif ($null -ne $LASTEXITCODE) { exit $LASTEXITCODE }\nif (-not $?) { exit 1 }",
        );
        let script = crow_backend::remote::encode_powershell(&script);
        format!("powershell.exe -NoLogo -EncodedCommand {script}")
    } else {
        let kind = ShellKind::Posix;
        let mut run = format!("cd {} && exec env --", quoted(&dir, kind));
        // 用户为这台主机设置的变量在前，命令自己的变量在后，同名时后者生效。
        run.push_str(&host_env::posix_env_words(&at.target, &[]));
        for (key, value) in &config.env {
            run.push(' ');
            run.push_str(&quoted(&format!("{key}={value}"), kind));
        }
        let line = command_line(config, kind);
        let command = quoted(&line, kind);
        let flags = if terminal { "-lic" } else { "-lc" };
        // 为这台主机设置了 shell 时用它，否则用那里的 `$SHELL`。
        let own = crate::app::remote::hosts::shell(&at.target);
        let shell = (own.as_deref().and_then(program_path))
            .map_or(r#""${SHELL:-/bin/sh}""#.to_owned(), |shell| {
                quoted(&shell, kind)
            });
        run.push_str(&format!(" {shell} {flags} {command}"));
        format!(
            r#"exec /bin/sh -c 'eval "$(printf "{}")"'"#,
            printf_literal(&run)
        )
    };
    remote_command_launch(at, line, terminal)
}
