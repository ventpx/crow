//! 终端面板的测试：与编辑区分配空间、焦点、拖动改高度、终端里生效的快捷键、多个标签、翻回滚、
//! 选字和复制、查找、绘制结果，以及（手动运行的）连上真实的辅助进程执行命令。

mod attachments;
mod editor;
mod groups;
mod outputs;
mod run;
mod split;
mod tabs;

use super::*;
use crate::app::terminal::{self, TermTab};
use crow_pty::protocol::FromHelper;

/// 本地仿真按开启 shell 集成处理时，集成脚本在 OSC 133 标记中带回的随机数。
///
/// 取 16 位十六进制字符：协议要求命令行带回集成脚本启动时收到的值，长度不影响解析，用固定值即可。
const NONCE: &str = "0123456789abcdef";

/// 打开终端面板，屏幕内容是本地终端仿真读入 `bytes` 之后的结果（不启动辅助进程）。
pub(super) fn show_terminal(app: &mut App, bytes: &str) -> crow_pty::Terminal {
    app.config.terminal_enabled = Some(true);
    app.terminal.primary.open = true;
    app.terminal.height = terminal::DEFAULT_HEIGHT;
    app.relayout();
    let term = add_tab(app, "zsh", bytes);
    app.focus = Focus::Terminal;
    term
}

/// 新开一个本地仿真的标签并切换到它，返回该仿真。
///
/// 测试用返回的仿真响应取历史行的请求，见 [`serve`]。
pub(super) fn add_tab(app: &mut App, process: &str, bytes: &str) -> crow_pty::Terminal {
    let size = app.terminal_size();
    let mut term = crow_pty::Terminal::new(usize::from(size.cols), usize::from(size.rows), 1000);
    term.resize(size);
    term.set_nonce(NONCE.into());
    term.feed(bytes.as_bytes());
    let id = app.terminal.tabs.len() as u16 + 1;
    let mut tab = TermTab::new(id, size);
    for event in term.take_events() {
        if let crow_pty::protocol::Event::Graphics(gfx) = event {
            tab.images.apply(gfx);
        }
    }
    tab.apply(term.take_frame().unwrap());
    tab.process = process.into();
    app.terminal.tabs.push(tab);
    app.terminal.active = app.terminal.tabs.len() - 1;
    term
}

pub(super) use super::click;

/// 回归：远端主机的集成脚本和 shell 列表尚未准备完时恢复终端标签。
#[cfg(unix)]
#[test]
fn restored_remote_tabs_wait_for_the_shell_setup() {
    use super::remote::{loopback_connection, remote_test};
    use crate::app::remote;
    use crow_pty::protocol::ToHelper;
    use std::os::unix::ffi::OsStrExt;
    use std::time::Duration;
    let _connections = remote_test();
    let dir = sample_folder("terminal-remote-setup");
    let mut app = app_with(&dir.join("short.rs"), true);
    app.config.terminal_enabled = Some(true);
    app.terminal.primary.open = true;
    app.terminal.height = terminal::DEFAULT_HEIGHT;
    let log = app.attach_recording_helper(&dir);
    let started = |app: &App| -> Vec<String> {
        let sent = app.sent_to_helper(&log);
        let commands = sent.iter().filter_map(|m| match m {
            ToHelper::Spawn { args, .. } => args.last(),
            _ => None,
        });
        commands
            .map(|command| String::from_utf8_lossy(command).into_owned())
            .collect()
    };
    let restore = |app: &mut App, target: &crow_backend::Target, shell: &str| {
        let folder = crow_backend::virtual_path(target, b"/srv");
        app.terminal
            .want
            .push(folder.as_os_str().as_bytes().to_vec());
        app.terminal.want_shells = vec![Some(shell.to_owned())];
        let setup = remote::Setup::begin(target, None);
        app.relayout();
        setup
    };

    // 关闭集成时只探测 shell。开启后首次新建终端才写脚本。
    let host = crow_backend::Target::new("me@setup-host").unwrap();
    let root = dir.join("custom server");
    let (tx, rx) = std::sync::mpsc::channel();
    let done = Box::new(move || tx.send(()).unwrap());
    remote::Setup::begin(&host, Some(done)).start(
        loopback_connection(),
        root.to_str().unwrap().into(),
        false,
    );
    rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(!root.exists());
    let shell = remote::shells(&host)
        .into_iter()
        .next()
        .expect("检测到登录 shell")
        .command;
    let setup = restore(&mut app, &host, &shell);
    assert!(started(&app).is_empty());
    assert_eq!(app.terminal_awaited_host().as_ref(), Some(&host));
    drop(setup);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while remote::shell_pending(&host) && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(app.terminal_awaited_host().is_none());
    assert!(root.join("shell/wsl.sh").is_file());
    app.relayout();
    let commands = started(&app);
    assert_eq!(commands.len(), 1);
    assert!(
        commands[0].contains(root.join("shell").to_str().unwrap()),
        "{commands:?}"
    );
    assert!(commands[0].contains(&shell), "{commands:?}");
    assert_eq!(app.terminal.tab().unwrap().shell.as_ref(), Some(&shell));
    crow_backend::remote::disconnect(&host);

    let failed = crow_backend::Target::new("me@setup-failed").unwrap();
    let setup = restore(&mut app, &failed, &shell);
    assert_eq!(started(&app).len(), 1);
    drop(setup);
    app.relayout();
    assert_eq!(started(&app)[1], "cd '/srv' && exec $SHELL -l");
    drop(app);
    std::fs::remove_dir_all(dir).unwrap();
}

pub(super) fn cell_center(app: &App, row: usize, col: usize) -> (f32, f32) {
    let grid = app.terminal_grid();
    (
        grid.x + (col as f32 + 0.5) * app.metrics.terminal_cell,
        grid.y + (row as f32 + 0.5) * app.fonts.terminal_line_height,
    )
}

#[test]
#[ignore = "需先构建 crow-pty，并将 CROW_PTY 指向辅助进程"]
fn terminal_runs_a_command_in_the_login_shell() {
    let dir = sample_folder("terminal-live");
    let mut app = app_with(&dir.join("short.rs"), false);
    app.config.terminal_enabled = Some(true);
    app.toggle_terminal();
    assert!(app.terminal.error.is_none(), "{:?}", app.terminal.error);

    let screen = |app: &App| {
        app.terminal.tab().map_or_else(String::new, |tab| {
            let lines: Vec<&str> = tab.rows.iter().map(crow_pty::Line::trimmed).collect();
            lines.join("\n")
        })
    };
    let wait = |app: &mut App, done: &dyn Fn(&App) -> bool| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while !done(app) {
            assert!(
                std::time::Instant::now() < deadline,
                "等太久了，屏幕上是：\n{}",
                screen(app)
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
            // 测试里没有事件循环：自行收取消息、绘制一帧、分配时间额度。
            app.poll_terminal();
            paint(app);
            app.after_terminal_frame();
        }
    };
    wait(&mut app, &|app| app.terminal.tab().is_some());
    app.terminal_input(b"echo crow-$((6*7))\r".to_vec());
    wait(&mut app, &|app| screen(app).contains("crow-42"));
    // shell 集成（登录 shell 是 zsh、bash、fish 时注入）：这条命令成了一个成功结束的块。
    let shell = std::env::var("SHELL").unwrap_or_default();
    if ["zsh", "bash", "fish"].iter().any(|s| shell.ends_with(s)) {
        wait(&mut app, &|app| {
            app.terminal
                .tab()
                .unwrap()
                .blocks
                .iter()
                .any(|b| b.text == "echo crow-$((6*7))" && b.exit == Some(0))
        });
    }
    // 刷出一屏以上的输出后往上翻：缺的历史行向辅助进程请求，返回后即可见。
    app.terminal_input(b"seq 1 300\r".to_vec());
    // 等单独一行的 300（命令本身也带着「300」）：回显不算，输出到了才往上翻。
    wait(&mut app, &|app| screen(app).lines().any(|l| l == "300"));
    app.scroll_terminal(150);
    wait(&mut app, &|app| {
        let tab = app.terminal.tab().unwrap();
        (0..tab.rows.len() as u64).all(|r| tab.line(tab.top() + r).is_some())
    });
    let tab = app.terminal.tab().unwrap();
    let top: u32 = tab.line(tab.top()).unwrap().trimmed().parse().unwrap();
    assert!(top < 300 - tab.rows.len() as u32, "{top}");

    // 第二个标签：新的 shell，切回第一个还在。
    app.new_terminal_tab();
    wait(&mut app, &|app| app.terminal.tabs.len() == 2);
    app.terminal_input(b"echo second-$((1+1))\r".to_vec());
    wait(&mut app, &|app| screen(app).contains("second-2"));
    // 新窗格中的真实 PTY 收到该窗格的行列数，原标签中的 shell 仍然可用。
    let second = app.terminal.tab().unwrap().id;
    let whole = app.terminal_size();
    app.run_action(crate::keymap::Action::SplitTerminalDown);
    wait(&mut app, &|app| {
        app.terminal.tab().is_some_and(|tab| {
            tab.pane_count() == 2 && tab.rows.len() == usize::from(app.terminal_size().rows)
        })
    });
    let size = app.terminal_size();
    let expected = format!("{} {}", size.rows, size.cols);
    app.terminal_input(b"stty size\r".to_vec());
    wait(&mut app, &|app| {
        screen(app).lines().any(|line| line == expected)
    });
    app.terminal_input(b"exit\r".to_vec());
    wait(&mut app, &|app| {
        app.terminal
            .tab()
            .is_some_and(|tab| tab.id == second && tab.pane_count() == 1)
    });
    assert_eq!(app.terminal_size(), whole);

    app.activate_terminal_tab(0);
    app.terminal_input(b"exit\r".to_vec());
    wait(&mut app, &|app| {
        app.terminal.tabs.len() == 1 && app.terminal.tabs[0].id == second
    });

    std::fs::remove_dir_all(&dir).unwrap();
}

pub(super) fn settle_terminal_size(app: &mut App) {
    // 先同步一次，记下按面板算出的最新尺寸。
    app.sync_terminal();
    let settle = crate::app::terminal::RESIZE_SETTLE;
    let mut backdate = |tab: &mut terminal::TermTab| {
        if let Some((_, at)) = &mut tab.settling {
            *at = at.checked_sub(settle).unwrap_or(*at);
        }
    };
    let groups = app.terminal.groups.iter_mut().map(|group| &mut group.tabs);
    for tabs in std::iter::once(&mut app.terminal.tabs).chain(groups) {
        for tab in tabs {
            backdate(tab);
            if let Some(split) = &mut tab.split {
                split.others.iter_mut().for_each(&mut backdate);
            }
        }
    }
    app.sync_terminal();
}
