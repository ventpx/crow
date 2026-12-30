//! 终端现场的测试：混合标签位置、原始栏份额和连续的 shell 启动条目。

use super::*;
use crow_editor::Editor;

#[test]
fn mixed_positions_skip_ephemeral_tabs_and_shell_entries_stay_grouped() {
    let mut editor = Editor::default();
    let a = editor.open_pending(std::path::Path::new("/p/a.rs"));
    let a = editor.documents[a].id;
    editor.show_output("temporary", "output");
    let first = editor.new_terminal("first");
    let first = editor.documents[first].id;
    editor.show_output("unpersisted", "output");
    let b = editor.open_pending(std::path::Path::new("/p/b.rs"));
    let b = editor.documents[b].id;
    let second = editor.new_terminal("second");
    let second = editor.documents[second].id;
    let mut app = App::for_test(editor, crow_config::Config::default());
    let mut second_group = groups::TermGroup::empty(0.4);
    second_group.editor = Some(second);
    let mut first_group = groups::TermGroup::empty(0.7);
    first_group.editor = Some(first);
    app.terminal.groups = vec![second_group, first_group];
    app.terminal.want = vec![
        b"/p/first-one".to_vec(),
        b"/p/second".to_vec(),
        b"/p/first-two".to_vec(),
    ];
    app.terminal.want_groups = vec![1, 0, 1];
    app.terminal.want_names = vec!["one".into(), "second".into(), "two".into()];
    app.terminal.want_shells = vec![Some("sh".into()), None, Some("bash".into())];

    let saved = app.terminal_session_with_tabs(&[(a, 0), (b, 1)]).unwrap();
    assert_eq!(
        saved.tabs,
        ["/p/second", "/p/first-one", "/p/first-two"].map(PathBuf::from)
    );
    assert_eq!(saved.names, ["second", "one", "two"]);
    assert_eq!(saved.shells, ["", "sh", "bash"]);
    assert_eq!(saved.groups[0].tabs, 1);
    assert_eq!(saved.groups[1].tabs, 2);
    assert_eq!(saved.groups[0].share, 0.4);
    assert_eq!(saved.groups[1].share, 0.7);
    assert_eq!(
        saved.groups[0].editor,
        Some(TerminalEditor {
            pane: 0,
            tab: 3,
            active: true
        })
    );
    assert_eq!(
        saved.groups[1].editor,
        Some(TerminalEditor {
            pane: 0,
            tab: 1,
            active: false
        })
    );
    assert!(!saved.open);
}

fn nested_session() -> TerminalSession {
    let mut app = App::for_test(Editor::default(), crow_config::Config::default());
    let shell = |id, name: &str| {
        let mut tab = TermTab::new(id, Default::default());
        tab.name = name.into();
        tab.process = name.into();
        tab.cwd = os_bytes(std::env::temp_dir().as_os_str());
        tab
    };
    let mut root = shell(10, "codex");
    root.insert_pane(shell(11, "claude"), Some(Axis::Row));
    root.insert_pane(shell(12, "agy"), Some(Axis::Column));
    root.rotate_pane(1);
    if let PaneLayout::Split { children, .. } = &mut root.split.as_mut().unwrap().layout {
        children[0].0 = 0.625;
        children[1].0 = 0.375;
    }
    app.terminal.tabs = vec![root, shell(13, "bash")];
    let mut state = crow_config::State::default();
    state.set_session(Session {
        folder: std::env::temp_dir(),
        terminal: app.terminal_session_with_tabs(&[]),
        ..Session::default()
    });
    crow_config::State::parse(&state.to_json())
        .session_for(&std::env::temp_dir())
        .unwrap()
        .terminal
        .clone()
        .unwrap()
}

#[test]
fn nested_split_round_trip_preserves_weights_focus_and_each_resume() {
    let saved = nested_session();
    assert_eq!(saved.active, 1);
    assert_eq!(saved.names, ["codex", "claude", "agy", "bash"]);
    let mut app = App::for_test(Editor::default(), crow_config::Config::default());
    app.config.terminal_enabled = Some(true);
    app.restore_terminal(&saved);
    let pending = app.terminal_session_with_tabs(&[]).unwrap();
    assert_eq!(pending.panes, saved.panes);
    let meta = &pending.panes;
    assert!(is_child(&meta[1]) && is_child(&meta[2]) && !is_child(&meta[3]));
    let mut tabs: Vec<_> = (20..23)
        .map(|id| TermTab::new(id, Default::default()))
        .collect();
    let last = tabs.pop().unwrap();
    assert!(join_panes(&mut tabs, &meta[0]).is_none());
    assert_eq!(tabs.len(), 2);
    tabs.push(last);
    let tab = join_panes(&mut tabs, &meta[0]).unwrap();
    assert_eq!(tab.id, 21);
    assert_eq!(
        tab.split.as_ref().unwrap().layout,
        PaneLayout::Split {
            axis: Some(Axis::Row),
            children: vec![
                (0.625, PaneLayout::Pane(20)),
                (
                    0.375,
                    PaneLayout::Split {
                        axis: Some(Axis::Column),
                        children: vec![(1.0, PaneLayout::Pane(21)), (1.0, PaneLayout::Pane(22))]
                    }
                )
            ]
        }
    );
    assert_eq!(
        meta.iter().filter_map(resume_input).collect::<Vec<_>>(),
        [
            b"codex resume".to_vec(),
            b"claude --resume".to_vec(),
            b"agy --continue".to_vec()
        ]
    );
}

#[test]
fn resume_keeps_only_explicit_ids_and_rejects_injected_input() {
    let id = "019abcde-1234-5678-90ab-0123456789ab";
    for (command, prefix) in [
        ("codex resume", "codex resume"),
        ("claude -r", "claude --resume"),
        ("agy --conversation", "agy --conversation"),
    ] {
        let saved = resume_command(&format!("{command} {id} --other")).unwrap();
        assert_eq!(saved, format!("{prefix} {id}"));
        assert_eq!(
            resume_input(&Json::object([("resume", Json::String(saved.clone()))])),
            Some(saved.into_bytes())
        );
    }
    for text in [
        "codex resume\r",
        "agy --continue; echo x",
        "claude --resume\n",
        "echo codex",
    ] {
        assert!(resume_input(&Json::object([("resume", Json::String(text.into()))])).is_none());
    }
    for text in [
        "codex exec test",
        "claude -p test",
        "agy --print test",
        "bash",
    ] {
        assert!(resume_command(text).is_none());
    }
}

#[cfg(windows)]
#[test]
#[ignore = "requires CROW_PTY pointing to the built helper"]
fn windows_split_restore_with_live_shells() {
    let mut app = crate::app::snapshot::blank_app(false);
    app.config.terminal_enabled = Some(true);
    app.config.terminal_shell = Some("cmd.exe /d".into());
    let mut saved = nested_session();
    saved.open = true;
    app.restore_terminal(&saved);
    app.terminal.primary.motion = None;
    app.relayout();
    let start = std::time::Instant::now();
    loop {
        app.poll_terminal();
        app.sync_terminal();
        if let Some(client) = &app.terminal.client {
            for tab in &mut app.terminal.tabs {
                send_credit(client, tab);
            }
        }
        let screen: Vec<_> = app
            .terminal
            .tabs
            .iter()
            .flat_map(|t| t.split_order())
            .map(|p| p.rows.iter().map(|l| l.text.as_str()).collect::<String>())
            .collect();
        if screen.len() == 4
            && screen[0].contains("codex resume")
            && screen[1].contains("claude --resume")
            && screen[2].contains("agy --continue")
        {
            break;
        }
        assert!(
            start.elapsed().as_secs() < 8,
            "{:?} {:?} {:?}",
            app.terminal.error,
            app.terminal.ready,
            screen
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(app.terminal.tabs.len(), 2);
    assert_eq!(app.terminal.tab().unwrap().name, "claude");
    app.stop_terminal();
}
