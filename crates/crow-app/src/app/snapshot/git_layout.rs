//! Git 更改列表的跨平台显示模式测试，不依赖外部 Git 进程。

use super::*;
use crow_editor::git::{Change, Entry, Status};

#[test]
fn repository_picker_has_no_footer_but_worktrees_keep_the_new_button() {
    use crate::app::workspace::picker::picker_parts;

    let mut app = blank_app(true);
    let open = |app: &mut App, repositories| {
        app.open_places(repositories);
        app.git.repositories = vec!["alpha".into(), "beta".into()];
        app.git.root = Some(app.git.repositories[0].clone());
        app.location_picker_refreshed();
    };
    open(&mut app, true);
    shoot_if_asked(&mut app, "git-repository-picker");
    assert_eq!(app.overlays.picker.hits.len(), 2);
    assert_eq!(picker_parts(&app, app.layout.picker).footer.h, 0.0);

    open(&mut app, false);
    paint(&mut app);
    assert!(
        app.hits
            .picker_parts
            .iter()
            .any(|(_, part)| *part == PickerPart::NewWorktree)
    );
}

#[test]
fn narrow_commit_card_prioritizes_push() {
    use crate::app::input::context_menu::{MenuCommand, MenuEntry};
    let mut app = blank_app(true);
    let path = PathBuf::from("main.rs");
    app.git.status = Some(Status {
        entries: vec![Entry {
            path: path.clone(),
            from: None,
            staged: None,
            unstaged: Some(Change::Modified),
            is_dir: false,
        }],
        ..Status::default()
    });
    app.set_commit_checked(&[path], true);
    app.git.commit.message.set_text("change");
    app.git.commit.labels.button = 80.0;
    app.git.commit.labels.push = 70.0;
    app.track_commit_bars();
    app.layout.sidebar.w = 500.0;
    assert!(app.commit_parts().push.is_some());
    assert!(!app.commit_pushes());
    app.layout.sidebar.w = 190.0;
    assert!(app.commit_parts().push.is_none());
    assert!(app.commit_pushes());
    assert!(matches!(
        app.commit_button_menu().first(),
        Some(MenuEntry::Item(MenuCommand::CommitRun, true))
    ));
    app.press_commit(CommitTarget::Commit);
    assert!(app.overlays.alert.is_some());
    app.git.commit.amend = true;
    assert!(!app.commit_pushes());
}

/// 暂存区视图按暂存区和工作区分组；切换视图只改变分组，不改变仓库状态。
#[test]
fn staging_groups_partition_index_and_worktree_changes() {
    use crate::app::CommitGroup::{Changes, Conflicts, Staged, Untracked};

    let folder = sample_folder("git-staging-groups");
    let mut app = app_with(&folder, false);
    let root = app.editor.root().unwrap().to_path_buf();
    let status = Status {
        entries: [
            ("src/added.rs", Some(Change::Added), None),
            ("src/modified.rs", None, Some(Change::Modified)),
            (
                "src/partial.rs",
                Some(Change::Modified),
                Some(Change::Modified),
            ),
            ("src/untracked.rs", None, Some(Change::Untracked)),
            ("src/conflict.rs", None, Some(Change::Conflicted)),
        ]
        .into_iter()
        .map(|(path, staged, unstaged)| Entry {
            path: root.join(path),
            from: None,
            staged,
            unstaged,
            is_dir: false,
        })
        .collect(),
        ..Status::default()
    };
    app.git.root = Some(root);
    app.git.status = Some(status.clone());
    app.settings_toggle(Setting::GitStagingArea);

    let rows = app.commit_rows();
    assert_eq!(rows.group(Staged), [0, 2]);
    assert_eq!(rows.group(Changes), [1, 2, 3]);
    assert_eq!(rows.group(Conflicts), [4]);
    assert!(rows.group(Untracked).is_empty());

    // 显式切回勾选式会重新分组，但不能改动暂存区或工作区的状态。
    app.settings_toggle(Setting::GitStagingArea);
    let rows = app.commit_rows();
    assert!(rows.group(Staged).is_empty());
    assert_eq!(rows.group(Changes), [0, 1, 2]);
    assert_eq!(rows.group(Untracked), [3]);
    assert_eq!(app.git.status.as_ref(), Some(&status));

    std::fs::remove_dir_all(&folder).unwrap();
}
