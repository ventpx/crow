//! 通过绘制的行命中区域检查改动列表的单击、双击和拖放。

use super::*;
use crate::app::snapshot::terminal::show_terminal;
use crate::app::terminal::shell_quote;
use winit::window::CursorIcon;

fn file_point(app: &App, target: CommitTarget) -> (f32, f32) {
    let row = app
        .hits
        .commit
        .iter()
        .find(|(_, t)| *t == target)
        .unwrap()
        .0;
    (row.x + row.w / 2.0, row.y + row.h / 2.0)
}

#[test]
fn double_clicking_a_change_skips_both_diff_views() {
    let Some((mut app, root)) = git_app("git-file-clicks", false) else {
        return;
    };
    app.run_action(Action::ShowCommit);
    let path = root.join("src/main.rs");
    for combined in [false, true] {
        app.config.git_combined_diff = Some(combined);
        paint(&mut app);
        let at = file_point(&app, CommitTarget::File(0));
        let tabs = app.editor.documents.len();
        let before = std::time::Instant::now();
        click(&mut app, at);
        assert!(app.commit_file_preview_tick(before).is_some());
        assert_eq!(app.editor.documents.len(), tabs);
        assert_eq!(app.git.commit.selected.as_ref(), Some(&path));
        assert!(!app.combined_active());
        assert!(app.editor.active().is_none_or(|d| d.diff.is_none()));
        // 在第二次按下之后经过期限、再松手，仍然只打开源文件。
        app.on_mouse_down(MouseButton::Left);
        settle_commit_click(&mut app);
        app.on_mouse_up(MouseButton::Left);
        settle_commit_click(&mut app);
        let doc = app.editor.active().unwrap();
        assert_eq!(doc.path.as_ref(), Some(&path));
        assert!(
            app.editor.documents.iter().all(|d| d.diff.is_none()) && app.combined_tab().is_none()
        );
        app.close_tab(app.editor.active.unwrap());
    }

    paint(&mut app);
    let at = file_point(&app, CommitTarget::File(0));
    click(&mut app, at);
    settle_commit_click(&mut app);
    assert!(app.combined_active());
}

#[test]
fn dragging_a_git_selection_types_quoted_paths_in_the_target_terminal_pane() {
    let Some((mut app, root)) = git_app("git-file-drag-terminal", false) else {
        return;
    };
    let main = root.join("src/main.rs");
    let spaced = root.join("src/two words.rs");
    std::fs::rename(root.join("src/new.rs"), &spaced).unwrap();
    app.git_refresh();
    show_terminal(&mut app, "$ ");
    let log = app.attach_recording_helper(&root.join(".git"));
    let left_id = app.terminal.tab().unwrap().id;
    app.run_action(Action::SplitTerminalRight);
    let right_id = app.terminal.tab().unwrap().id;
    assert_ne!(left_id, right_id);
    app.run_action(Action::ShowCommit);
    paint(&mut app);
    let tabs = app.editor.documents.len();
    let from = file_point(&app, CommitTarget::File(1));
    app.select_commit_files(vec![main.clone(), spaced.clone()]);
    app.on_mouse_move(from.0, from.1);
    app.on_mouse_down(MouseButton::Left);
    settle_commit_click(&mut app);
    assert_eq!(app.editor.documents.len(), tabs);
    let left = app.with_terminal_pane(0, |app| app.terminal_view());
    app.on_mouse_move(left.x + 5.0, left.y + 5.0);
    assert_eq!(app.dragged_commit_file(), Some((spaced.as_path(), 2)));
    assert_eq!(app.pointer.cursor_icon, CursorIcon::Copy);
    paint(&mut app);
    // 取鼠标右下方拖动卡片的左内边距，避开图标和文字。
    let card = (left.x + 26.0, left.y + 26.0);
    assert!(near(pixel(&app, card), app.palette.popup_bg));
    app.on_mouse_up(MouseButton::Left);
    settle_commit_click(&mut app);
    paint(&mut app);
    assert!(!near(pixel(&app, card), app.palette.popup_bg));

    let expected = format!("{} {} ", shell_quote(&main), shell_quote(&spaced));
    assert_eq!(app.input_sent_to(&log, left_id), expected.as_bytes());
    assert!(app.input_sent_to(&log, right_id).is_empty());
    assert_eq!(app.focus, Focus::Terminal);
    assert_eq!(app.editor.documents.len(), tabs);
    assert!(app.dragged_commit_file().is_none());
}

#[test]
fn another_repository_file_can_be_dropped_in_an_editor_terminal() {
    let Some((mut app, a, b)) = others::two_repositories("git-file-drag-other", false) else {
        return;
    };
    app.toggle_all_repositories();
    show_terminal(&mut app, "$ ");
    let log = app.attach_recording_helper(&a.join(".git"));
    let id = app.terminal.tab().unwrap().id;
    app.move_terminal_to_editor();
    app.run_action(Action::ShowCommit);
    paint(&mut app);
    let from = file_point(&app, CommitTarget::OtherFile(1, 0));
    let terminal = app.terminal_view();
    let drop_at = (terminal.x + 5.0, terminal.y + 5.0);
    click(&mut app, from);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(drop_at.0, drop_at.1);
    app.on_mouse_move(from.0, from.1);
    assert_eq!(app.pointer.cursor_icon, CursorIcon::NotAllowed);
    app.on_mouse_up(MouseButton::Left);
    settle_commit_click(&mut app);
    assert!(app.terminal_in_editor());
    assert!(app.input_sent_to(&log, id).is_empty());

    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(drop_at.0, drop_at.1);
    app.cursor_left();
    app.on_mouse_up(MouseButton::Left);
    assert!(app.input_sent_to(&log, id).is_empty());

    app.on_mouse_move(from.0, from.1);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(drop_at.0, drop_at.1);
    paint(&mut app);
    let card = (drop_at.0 + 21.0, drop_at.1 + 21.0);
    assert!(near(pixel(&app, card), app.palette.popup_bg));
    app.on_mouse_up(MouseButton::Left);
    settle_commit_click(&mut app);
    assert_eq!(
        app.input_sent_to(&log, id),
        format!("{} ", shell_quote(&b.join("src/main.rs"))).as_bytes()
    );
    assert_eq!(app.git.root.as_ref(), Some(&a));
    assert!(app.terminal_in_editor());
    assert!(app.editor.documents.iter().all(|d| d.diff.is_none()));
}
