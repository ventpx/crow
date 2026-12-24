//! 终端分栏：标签移到新的一栏，各栏有自己的标签栏和标签，点哪一栏用哪一栏，标签拖到别的栏或
//! 拖到一栏的边上拆出新的一栏，分隔线调整大小，随现场保存。

use super::*;
use crate::app::input::context_menu::{MenuCommand, MenuEntry};
use crate::app::terminal::HeaderHit;
use crow_pty::protocol::ToHelper;

/// 面板开着、接着记录消息的辅助进程，有两个标签（编号 1、2），看着第 2 个；返回应用、目录和
/// 记录的文件。
fn grouped(name: &str) -> (App, std::path::PathBuf, std::path::PathBuf) {
    let dir = sample_folder(name);
    let mut app = app_with(&dir.join("short.rs"), false);
    let _term = show_terminal(&mut app, "left\r\n");
    let _ = add_tab(&mut app, "cargo", "right\r\n");
    let log = app.attach_recording_helper(&dir);
    paint(&mut app);
    (app, dir, log)
}

/// 把正在看的标签移到新的一栏，再画一帧。
fn move_to_group(app: &mut App) {
    app.move_terminal_to_new_group();
    paint(app);
}

/// 各栏的标签编号，按排列顺序。
fn tab_ids(app: &App) -> Vec<Vec<u16>> {
    let t = &app.terminal;
    (0..t.group_count())
        .map(|at| t.group_tabs(at).iter().map(|tab| tab.id).collect())
        .collect()
}

/// 不在用的一栏里的 shell 退出了：在那一栏关掉它，那一栏空了就去掉，正在用的一栏不变。
#[test]
fn a_shell_exiting_in_another_group_closes_it_there() {
    let (mut app, dir, _log) = grouped("terminal-groups-exit");
    move_to_group(&mut app);
    app.focus_terminal_group(0);
    app.terminal_message(FromHelper::Exited {
        tab: 2,
        code: 0,
        signal: None,
    });
    assert_eq!(tab_ids(&app), [vec![1]]);
    assert_eq!(app.terminal.tab().map(|t| t.id), Some(1));
    assert!(app.terminal.primary.open);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 用户已交互过的 shell（如执行失败命令或空配置下按 Ctrl+D）非零退出时关闭标签；
/// 尚未输入就非零退出（启动崩溃/配置错误）的标签保留以显示退出码。
#[test]
fn typed_shell_closes_on_nonzero_exit_while_untyped_crash_stays_open() {
    let (mut app, dir, _log) = grouped("terminal-nonzero-exit");
    app.terminal.tabs[1].typed = true;
    app.terminal_message(FromHelper::Exited {
        tab: 2,
        code: 1,
        signal: None,
    });
    assert_eq!(tab_ids(&app), [vec![1]]);

    app.terminal.tabs[0].typed = false;
    app.terminal_message(FromHelper::Exited {
        tab: 1,
        code: 1,
        signal: None,
    });
    assert_eq!(tab_ids(&app), [vec![1]]);
    assert_eq!(
        app.terminal.tabs[0].ended,
        Some(crate::app::terminal::TabEnd::Exited(1))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn moving_a_tab_to_a_new_group_keeps_the_terminal() {
    let (mut app, dir, log) = grouped("terminal-groups-move");
    let whole = app.terminal_size();
    // 右键点在第一个标签上：移走的是它，不是正在看的那个。
    let tab = group_hit(&app, 0, HeaderHit::Tab(0)).unwrap();
    assert_eq!(
        move_item(&mut app, (tab.x + 10.0, tab.y + tab.h / 2.0)),
        Some(true)
    );
    app.run_menu_command(MenuCommand::MoveTerminalRight);
    paint(&mut app);
    assert_eq!(tab_ids(&app), [vec![2], vec![1]]);
    assert_eq!(app.terminal.group_at, 1);
    let cards = app.terminal_group_cards();
    assert!(cards[1].x > cards[0].right(), "{cards:?}");

    // 两栏各有自己的标签；收起面板等按钮只在最后一栏，拆分每栏都有。
    assert!(group_hit(&app, 0, HeaderHit::Tab(0)).is_some());
    assert!(group_hit(&app, 1, HeaderHit::Tab(0)).is_some());
    assert!(group_hit(&app, 0, HeaderHit::Hide).is_none());
    assert!(group_hit(&app, 1, HeaderHit::Hide).is_some());
    assert!(group_hit(&app, 0, HeaderHit::Split(crow_editor::panes::Axis::Row)).is_some());

    // 没有新开终端；大小稳定后两个终端都按自己那一栏变窄，告诉了辅助进程。
    settle_terminal_size(&mut app);
    let sent = app.sent_to_helper(&log);
    assert!(
        !sent.iter().any(|m| matches!(m, ToHelper::Spawn { .. })),
        "{sent:?}"
    );
    for id in [1, 2] {
        let resized = sent.iter().any(
            |m| matches!(m, ToHelper::Resize { tab, size } if *tab == id && size.cols < whole.cols),
        );
        assert!(resized, "{id} {sent:?}");
    }

    // 点第一栏的标签：改用第一栏。
    let tab = group_hit(&app, 0, HeaderHit::Tab(0)).unwrap();
    click(&mut app, (tab.x + 10.0, tab.y + tab.h / 2.0));
    assert_eq!(app.terminal.group_at, 0);
    assert_eq!(app.terminal.tab().map(|t| t.id), Some(2));

    // 关掉第二栏唯一的标签：第二栏去掉，面板还开着。
    app.focus_terminal_group(1);
    app.close_terminal_pane();
    assert_eq!(tab_ids(&app), [vec![2]]);
    assert!(app.terminal.primary.open);
    assert!(app.terminal.groups.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_next_pane_continues_into_the_next_group() {
    let (mut app, dir, _log) = grouped("terminal-groups-cycle");
    move_to_group(&mut app);
    app.focus_terminal_group(0);
    let size = app.terminal_size();
    app.terminal.tabs[0].insert_pane(TermTab::new(99, size), None);
    app.focus_terminal_pane(0);
    let here = |app: &App| (app.terminal.group_at, app.terminal.tab().map(|t| t.id));
    assert_eq!(here(&app), (0, Some(1)));
    app.cycle_terminal_pane(true);
    assert_eq!(here(&app), (0, Some(99)));
    app.cycle_terminal_pane(true);
    assert_eq!(here(&app), (1, Some(2)));
    app.cycle_terminal_pane(true);
    assert_eq!(here(&app), (0, Some(1)));
    // 往回：进上一栏（绕到最后一栏），再回到第一栏时从它最后一个终端开始。
    app.cycle_terminal_pane(false);
    assert_eq!(here(&app), (1, Some(2)));
    app.cycle_terminal_pane(false);
    assert_eq!(here(&app), (0, Some(99)));
    let _ = std::fs::remove_dir_all(&dir);
}

fn group_hit(app: &App, at: usize, hit: HeaderHit) -> Option<Rect> {
    let hits = &app.hits.terminal_groups[at];
    hits.iter().find(|(_, h)| *h == hit).map(|(rect, _)| *rect)
}
fn move_item(app: &mut App, (x, y): (f32, f32)) -> Option<bool> {
    app.on_mouse_move(x, y);
    app.on_mouse_down(MouseButton::Right);
    app.on_mouse_up(MouseButton::Right);
    let menu = app.overlays.context_menu.as_ref()?;
    menu.entries.iter().find_map(|e| match e {
        MenuEntry::Item(MenuCommand::MoveTerminalRight, on) => Some(*on),
        _ => None,
    })
}
