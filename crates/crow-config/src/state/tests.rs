//! [`State`] 的测试：多进程读改写、容错读入、徽章颜色、现场与工具选择的记录。

use super::*;

#[test]
fn several_windows_keep_each_others_changes() {
    let dir = std::env::temp_dir().join(format!("crow-state-merge-{}", std::process::id()));
    let path = dir.join("state.json");
    let (x, y) = (Path::new("/p/x"), Path::new("/p/y"));

    // 模拟两个进程先后读改写同一个文件：第一个记下 X 的现场与书签，第二个打开 Y。
    let (_, ok) = State::update(&path, &State::default(), |s| s.remember(x));
    ok.unwrap();
    let (_, ok) = State::update(&path, &State::default(), |s| {
        s.set_session(Session {
            folder: x.to_path_buf(),
            bookmarks: vec![(x.join("a.rs"), vec![3])],
            ..Session::default()
        });
    });
    ok.unwrap();
    let (_, ok) = State::update(&path, &State::default(), |s| {
        s.remember(y);
        s.last = Some(y.to_path_buf());
    });
    ok.unwrap();

    // 每次写入前重新读取，因此两次修改都保留在文件中。
    let state = State::load_from(&path);
    assert_eq!(state.recent, [y, x]);
    assert_eq!(state.session_for(x).unwrap().bookmarks.len(), 1);
    assert_eq!(state.last.as_deref(), Some(y));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 状态文件读不出来时不写回空状态；内容损坏时留一份副本，在内存中的状态上重建。
#[test]
fn an_unreadable_or_damaged_file_is_not_overwritten_with_an_empty_state() {
    let dir = std::env::temp_dir().join(format!("crow-state-damaged-{}", std::process::id()));
    let path = dir.join("state.json");
    let (x, y) = (Path::new("/p/x"), Path::new("/p/y"));
    let mut current = State::default();
    current.remember(x);

    // 路径上是一个目录：读取失败（不是「不存在」），不写回，返回在内存状态上修改的结果。
    std::fs::create_dir_all(&path).unwrap();
    assert!(State::read(&path).is_err());
    let (state, result) = State::update(&path, &current, |s| s.remember(y));
    assert!(result.is_err());
    assert_eq!(state.recent, [y, x]);
    assert!(path.is_dir());
    std::fs::remove_dir(&path).unwrap();

    // 没有文件、空文件：从空状态开始。
    assert_eq!(State::read(&path).unwrap(), None);
    std::fs::write(&path, "\n").unwrap();
    assert_eq!(State::read(&path).unwrap(), None);

    // 内容损坏：原文件留作副本，写入的是内存中的状态加上这次修改。
    std::fs::write(&path, "{\"recent\": [\"/p/old\"").unwrap();
    let invalid = State::read(&path).unwrap_err();
    assert_eq!(invalid.kind(), std::io::ErrorKind::InvalidData);
    let (state, result) = State::update(&path, &current, |s| s.remember(y));
    result.unwrap();
    assert_eq!(state.recent, [y, x]);
    assert_eq!(State::read(&path).unwrap().unwrap().recent, [y, x]);
    let kept = std::fs::read_to_string(path.with_extension("damaged")).unwrap();
    assert!(kept.contains("/p/old"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn editor_placement_is_optional_and_bad_placement_keeps_the_shells() {
    let parse = |placement: &str| {
        let text = format!(
            r#"{{"session":{{"folder":"/p","files":[],"terminal":{{
            "tabs":["/p","/p/src"],"names":["one","two"],"shells":["/bin/sh","/bin/bash"],
            "groups":[{{"tabs":1,"share":0.5,"editor":{placement}}},{{"tabs":1,"share":1}}]
        }}}}}}"#
        );
        State::parse(&text)
            .session_for(Path::new("/p"))
            .unwrap()
            .terminal
            .clone()
            .unwrap()
    };
    let expected = TerminalEditor {
        pane: 1,
        tab: 2,
        active: false,
    };
    assert_eq!(
        parse(r#"{"pane":1,"tab":2}"#).groups[0].editor,
        Some(expected)
    );
    for bad in [
        r#"{"pane":-1,"tab":0}"#,
        r#"{"pane":1.5,"tab":0}"#,
        r#"{"pane":0,"tab":-1}"#,
        r#"{"pane":0,"tab":0.5}"#,
        r#"{"pane":1e100,"tab":0}"#,
        r#"{"pane":0}"#,
        r#"{"pane":0,"tab":0,"active":"yes"}"#,
        "null",
    ] {
        let terminal = parse(bad);
        assert_eq!(
            terminal.tabs,
            [PathBuf::from("/p"), PathBuf::from("/p/src")]
        );
        assert_eq!(terminal.names, ["one", "two"]);
        assert_eq!(terminal.shells, ["/bin/sh", "/bin/bash"]);
        assert_eq!(terminal.groups.len(), 2);
        assert_eq!(terminal.groups[0].editor, None, "{bad}");
    }
}

#[test]
fn branch_cleanup_defaults_only_prefill_unsaved_repositories() {
    let mut state = State::default();
    state.save_cleanup_rule("/off".into(), BranchCleanup::default());
    let rule = BranchCleanup {
        targets: vec!["origin/dev".into()],
        require_all: true,
        automatic: true,
        automatic_worktrees: true,
    };
    state.save_cleanup_rule("/active".into(), rule.clone());
    let mut restored = State::parse(&state.to_json());
    assert_eq!(restored.cleanup_form_rule(Path::new("/active")), rule);
    assert_eq!(
        restored.cleanup_form_rule(Path::new("/off")),
        BranchCleanup::default()
    );
    let new = Path::new("/new");
    assert_eq!(
        restored.cleanup_form_rule(new),
        BranchCleanup {
            targets: vec![],
            ..rule
        }
    );
    assert!(!restored.branch_cleanup.contains_key(new));
    restored.save_cleanup_rule(new.into(), BranchCleanup::default());
    assert_eq!(
        State::parse(&restored.to_json()).cleanup_form_rule(Path::new("/next")),
        BranchCleanup::default()
    );
}

#[test]
fn branch_cleanup_round_trip_and_invalid_rules_stay_off() {
    let mut state = State::default();
    let rule = BranchCleanup {
        targets: vec![
            "origin/main".into(),
            "origin/refeact/pad".into(),
            "origin/release/1".into(),
        ],
        require_all: true,
        automatic: true,
        automatic_worktrees: true,
    };
    state.branch_cleanup.insert("/project".into(), rule);
    assert_eq!(
        State::parse(&state.to_json()).branch_cleanup,
        state.branch_cleanup
    );
    let broken = r#"{"branchCleanup":{"repo":{"targets":["origin/main",0],"automatic":true,"automaticWorktrees":true,"requireAll":true}}}"#;
    assert!(State::parse(broken).branch_cleanup.is_empty());
    assert!(!BranchCleanup::default().automatic);
}

#[test]
fn favorite_branches_round_trip_per_repository() {
    let mut state = State::default();
    state.favorite_branches.insert(
        PathBuf::from("/work/repo-a"),
        vec![
            (false, "main".to_owned()),
            (true, "origin/release/v1".to_owned()),
        ],
    );
    let parsed = State::parse(&state.to_json());
    assert_eq!(parsed.favorite_branches, state.favorite_branches);
}

#[test]
fn older_settings_survive_a_session_update() {
    let mut state = State::parse(
        r#"{"developmentPlugins":{"dev":42},"pluginInputs":{"x":"saved"},"sessions":[{"folder":"project","files":["source.rs"],"sections":[1],"pageTabs":{"0":"data"}}]}"#,
    );
    state.set_session(Session {
        folder: "project".into(),
        ..Default::default()
    });
    let json = Json::parse(&state.to_json()).unwrap();
    assert_eq!(
        json.get("developmentPlugins").unwrap().get("dev"),
        Some(&Json::Number(42.))
    );
    assert_eq!(
        json.get("pluginInputs").unwrap().get("x").unwrap().as_str(),
        Some("saved")
    );
    let saved = &json.get("sessions").unwrap().as_array().unwrap()[0];
    assert_eq!(
        saved.get("pageTabs").unwrap().get("0").unwrap().as_str(),
        Some("data")
    );
    assert_eq!(saved.get("sections").unwrap().as_array().unwrap().len(), 1);
}
