//! 竖向终端标签的布局、滚动与拖动，及终端内容区域的隔离。

use super::*;
use crate::app::terminal::HeaderHit;
use crow_editor::panes::Axis;

/// 打开第一个目录时只替换没有输入过内容的终端，用过的保留。
#[test]
fn opening_the_first_folder_keeps_used_terminals() {
    let dir = sample_folder("terminal-first-folder");
    for typed in [false, true] {
        let mut app = blank_app(false);
        show_terminal(&mut app, "");
        let id = app.terminal.tabs[0].id;
        app.terminal.tabs[0].typed = typed;
        app.open_path(&dir);
        let kept = app.terminal.all_tabs().any(|tab| tab.id == id);
        assert_eq!(kept, typed, "typed = {typed}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 多文件夹工作区中新建终端时，优先使用当前活动文件所属工作区文件夹的根目录；
/// 未命名文档或不属于任何工作区文件夹的外部文件回退到主目录。
#[test]
fn new_terminal_uses_active_file_workspace_folder() {
    use crow_pty::protocol::ToHelper;

    let dir_a = sample_folder("terminal-multi-a");
    let dir_b = sample_folder("terminal-multi-b");
    let outside = sample_folder("terminal-multi-outside");
    let nested = dir_b.join("sub");
    std::fs::create_dir_all(&nested).unwrap();
    let nested_file = nested.join("main.rs");
    std::fs::write(&nested_file, "fn main() {}\n").unwrap();
    let outside_file = outside.join("other.rs");
    std::fs::write(&outside_file, "fn other() {}\n").unwrap();

    let mut app = app_with(&dir_a.join("short.rs"), false);
    app.config.terminal_enabled = Some(true);
    app.add_folder(&dir_b);
    app.relayout();
    let log = app.attach_recording_helper(&dir_a);

    let root_a = app.editor.root().unwrap().to_path_buf();
    let root_b = app
        .editor
        .workspace
        .as_ref()
        .unwrap()
        .extra_folders()
        .first()
        .unwrap()
        .clone();

    let last_spawn_cwd = |app: &App| {
        app.sent_to_helper(&log)
            .into_iter()
            .rev()
            .find_map(|msg| match msg {
                ToHelper::Spawn { cwd, .. } => Some(cwd),
                _ => None,
            })
            .expect("应该发了 Spawn")
    };

    // 活动文件在附加目录的子目录里：新终端应进入附加目录的根目录。
    app.open_path(&nested_file);
    app.new_terminal_tab();
    app.relayout();
    assert_eq!(last_spawn_cwd(&app), root_b.to_str().unwrap().as_bytes());

    // 未命名文档：回退到主目录。
    app.new_file();
    app.new_terminal_tab();
    app.relayout();
    assert_eq!(last_spawn_cwd(&app), root_a.to_str().unwrap().as_bytes());

    // 外部文件：回退到主目录。
    app.open_path(&outside_file);
    app.new_terminal_tab();
    app.relayout();
    assert_eq!(last_spawn_cwd(&app), root_a.to_str().unwrap().as_bytes());

    let _ = std::fs::remove_dir_all(&dir_a);
    let _ = std::fs::remove_dir_all(&dir_b);
    let _ = std::fs::remove_dir_all(&outside);
}

#[test]
fn a_split_terminal_tab_shows_its_terminals_side_by_side() {
    let dir = sample_folder("terminal-split");
    let mut app = app_with(&dir.join("short.rs"), false);
    let _term = show_terminal(&mut app, "left\r\n");
    let whole = app.terminal_content_card();
    let first = app.terminal.tab().unwrap().id;

    // 标签和终端里的右键菜单都能拆分：新终端排进这个标签。
    for target in [
        MenuTarget::TerminalTab(first, false),
        MenuTarget::Terminal(first, None),
    ] {
        app.open_context_menu(target, (whole.x + 20.0, whole.y + 20.0));
        for axis in [Axis::Row, Axis::Column] {
            assert!(menu_commands(&app).contains(&(MenuCommand::SplitTerminal(Some(axis)), true)));
        }
        app.overlays.context_menu = None;
    }
    app.open_context_menu(MenuTarget::TerminalTab(first, false), (whole.x, whole.y));
    let wanted = app.terminal.want.len();
    app.run_menu_command(MenuCommand::SplitTerminal(Some(Axis::Row)));
    // 再拆一次：两个请求各记着要加进的标签。
    app.run_action(crow_keymap::Action::SplitTerminal);
    assert_eq!(app.terminal.want.len(), wanted + 2);
    assert_eq!(
        app.terminal.want_into[wanted..],
        [Some((first, Some(Axis::Row))), Some((first, None))]
    );
    // 测试里没有辅助进程建它们：撤掉这两个请求，下面自己放一个终端。
    app.terminal.want.truncate(wanted);
    app.terminal.want_shells.truncate(wanted);
    app.terminal.want_into.truncate(wanted);

    let size = app.terminal_size();
    app.terminal.tabs[0].insert_pane(TermTab::new(99, size), None);
    app.relayout();
    paint(&mut app);
    assert_eq!(app.terminal.tabs.len(), 1);
    let card = app.terminal_content_card();
    assert!(
        card.x > whole.x && card.w <= whole.w / 2.0 + 1.0,
        "{card:?} {whole:?}"
    );
    assert_eq!(app.terminal_pane_dividers().len(), 1);
    // 各终端按自己的宽度：前台那个的列数是整块的一半左右。
    assert!(app.terminal_size().cols <= size.cols / 2 + 1);

    click(&mut app, (whole.x + 30.0, card.bottom() - 30.0));
    assert_eq!(app.terminal.tab().unwrap().id, first);
    app.run_action(crow_keymap::Action::NextTerminalPane);
    assert_eq!(app.terminal.tab().unwrap().id, 99);

    app.save_session();
    let root = app.editor.root().unwrap().to_path_buf();
    let session = app.state.session_for(&root).cloned().unwrap();
    assert_eq!(session.terminal.unwrap().tabs.len(), 2);

    // ⌘W 只关前台的那个终端，标签留着。
    app.run_action(crow_keymap::Action::CloseTerminal);
    let tab = app.terminal.tab().unwrap();
    assert_eq!((tab.id, tab.pane_count()), (first, 1));

    // 标签上的 × 只关掉标签正显示的终端，另一个留在标签里。
    app.terminal.tabs[0].insert_pane(TermTab::new(98, size), None);
    app.terminal.tabs[0].rotate_pane(0);
    paint(&mut app);
    let close = (app.hits.terminal.iter())
        .find(|(_, hit)| *hit == HeaderHit::Close(0))
        .unwrap()
        .0;
    click(&mut app, (close.x + close.w / 2.0, close.y + close.h / 2.0));
    let tab = app.terminal.tab().unwrap();
    assert_eq!((tab.id, tab.pane_count()), (98, 1));
    let _ = std::fs::remove_dir_all(&dir);
}
