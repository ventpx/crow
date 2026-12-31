//! Git 更改列表的跨平台显示模式测试，不依赖外部 Git 进程。

use super::*;
use crow_editor::git::{Change, Entry, Status};

#[test]
fn commit_directory_preferences_survive_refresh_and_skip_bulk_selection() {
    use crate::app::CommitGroup::{Changes, Untracked};
    use crate::app::input::context_menu::MenuCommand::*;

    let mut app = blank_app(true);
    let root = PathBuf::from("repo");
    let docs = PathBuf::from("docs");
    let status = Status {
        entries: [
            ("docs/local/a.md", Change::Modified),
            ("docs/local/b.md", Change::Untracked),
            ("docs-site/public.md", Change::Untracked),
        ]
        .into_iter()
        .map(|(path, change)| Entry {
            is_submodule: false,
            path: root.join(path),
            from: None,
            staged: None,
            unstaged: Some(change),
            is_dir: false,
        })
        .collect(),
        ..Status::default()
    };
    app.git.root = Some(root.clone());
    app.git.status = Some(status.clone());
    app.git.commit.set_flat(false);
    app.git.commit.set_compact(false);
    app.set_sidebar(true);
    app.set_sidebar_view(SidebarView::Commit);
    paint(&mut app);
    let row = |app: &App| {
        app.commit_rows()
            .iter()
            .position(|r| matches!(r, CommitRow::Dir {group: Untracked, dir, ..} if dir == &docs))
            .unwrap()
    };
    let target = CommitTarget::Dir(row(&app));
    let band = app
        .hits
        .commit
        .iter()
        .find(|(_, t)| *t == target)
        .unwrap()
        .0;
    right_click(&mut app, (band.x + band.w * 0.6, band.y + band.h / 2.0));
    assert_eq!(app.menu_check(CommitFoldByDefault), Some(false));
    app.run_menu_command(CommitFoldByDefault);
    assert!(app.git.commit.dir_collapsed(Changes, &docs));
    assert!(app.git.commit.dir_collapsed(Untracked, &docs));
    assert!(app.git.commit.checked(&status.entries[0]));
    app.git.commit.set_compact(true);
    shoot_if_asked(&mut app, "git-folded-directory");
    app.press_commit(CommitTarget::Dir(row(&app)));
    app.git.generation += 1;
    paint(&mut app);
    assert!(!app.git.commit.dir_collapsed(Untracked, &docs));
    app.set_sidebar_view(SidebarView::Files);
    app.set_sidebar_view(SidebarView::Commit);
    assert!(app.git.commit.dir_collapsed(Untracked, &docs));
    app.run_commit_more_command(CommitExpandAll);
    assert!(app.git.commit.dir_collapsed(Untracked, &docs));

    app.toggle_commit_directory(root.clone(), docs.clone(), CommitExcludeByDefault);
    app.run_commit_more_command(CommitCheckAll(true));
    let checked = |app: &App, i: usize| app.git.commit.checked(&status.entries[i]);
    assert!(!checked(&app, 0) && !checked(&app, 1) && checked(&app, 2));
    app.set_commit_checked(std::slice::from_ref(&status.entries[1].path), true);
    assert!(checked(&app, 1));
    app.run_commit_more_command(CommitCheckAll(false));
    app.press_commit(CommitTarget::GroupCheck(Untracked));
    assert!(!checked(&app, 1) && checked(&app, 2));
    app.press_commit(CommitTarget::GroupCheck(Untracked));
    assert!(!checked(&app, 2));
    assert_eq!(app.git.status.as_ref(), Some(&status));
    let saved = crow_config::State::parse(&app.state.to_json());
    let prefs = &saved.changelists[&root];
    assert_eq!(prefs.folded_dirs, std::slice::from_ref(&docs));
    assert_eq!(prefs.excluded_dirs, std::slice::from_ref(&docs));
    app.git.commit.set_staging(true);
    assert_eq!(app.commit_scope(), Some(CommitScope::All(1)));
    app.git.commit.set_staging(false);
    assert!(!app.git.commit.fold_by_default(Path::new("another"), &docs));
    app.toggle_commit_directory(root.clone(), docs.clone(), CommitFoldByDefault);
    assert!(!app.git.commit.dir_collapsed(Untracked, &docs));
    app.toggle_commit_directory(root, docs, CommitExcludeByDefault);
    assert!(checked(&app, 0));
}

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
fn commit_action_depends_on_remote_and_branch_not_sidebar_width() {
    use crate::app::input::context_menu::{MenuCommand, MenuEntry};
    let mut app = blank_app(true);
    let path = PathBuf::from("main.rs");
    app.git.status = Some(Status {
        entries: vec![Entry {
            is_submodule: false,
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
    app.git.status.as_mut().unwrap().head = Some(crow_editor::git::Head::Branch("topic".into()));
    app.track_commit_bars();
    assert!(!app.commit_pushes());
    assert!(!app.commit_button_menu().iter().any(|e| matches!(
        e,
        MenuEntry::Item(
            MenuCommand::CommitPush | MenuCommand::CommitReview | MenuCommand::CommitSync,
            _
        )
    )));
    app.git.remotes.push("origin".into());
    for width in [190.0, 230.0, 300.0, 500.0] {
        app.layout.sidebar.w = width;
        let parts = app.commit_parts();
        assert_eq!(parts.commit.right(), parts.commit_menu.x);
        assert!(parts.commit_menu.right() <= parts.card.unwrap().right());
        assert!(app.commit_pushes());
        assert!(matches!(
            app.commit_button_menu().first(),
            Some(MenuEntry::Item(MenuCommand::CommitRun, true))
        ));
    }
    app.config.git_confirm_push = Some(true);
    app.press_commit(CommitTarget::Commit);
    assert!(app.overlays.alert.is_some());
    app.git.status.as_mut().unwrap().head = Some(crow_editor::git::Head::Detached("abc".into()));
    assert!(!app.commit_pushes());
    app.git.status.as_mut().unwrap().head = Some(crow_editor::git::Head::Branch("topic".into()));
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
            is_submodule: false,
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
