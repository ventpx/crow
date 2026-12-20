//! 「显示全部仓库」的测试：文件选择和操作不改变当前仓库。

use super::*;
use crate::app::input::context_menu::MenuEntry;
use crow_editor::git::Change;

/// 建一个放着两个仓库 `a`、`b` 的目录并打开，各有一个改过的文件和一个未跟踪的文件。
pub(super) fn two_repositories(name: &str, dark: bool) -> Option<(App, PathBuf, PathBuf)> {
    let dir = search_folder(name);
    for repo in ["a", "b"] {
        let repo = dir.join(repo);
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::write(repo.join("src/main.rs"), "fn main() { }\n").unwrap();
        if !make_repo(&repo) {
            return None;
        }
    }
    let mut app = app_with(&dir, dark);
    app.config.repository_scan_depth = Some(1);
    app.settings_toggle(Setting::GitModule);
    if git_unusable(&app) {
        return None;
    }
    let dir = app.editor.root().unwrap().to_path_buf();
    Some((app, dir.join("a"), dir.join("b")))
}

/// 勾选式下其他仓库的文件有勾选框，默认不勾；勾上的文件随当前仓库的一起提交，各自提交到所在
/// 的仓库，用同一条提交信息。点勾选框不切换仓库。
#[test]
fn checked_files_of_other_repositories_are_committed_alongside() {
    let Some((mut app, a, b)) = two_repositories("git-commit-other-repositories", false) else {
        return;
    };
    app.run_action(Action::ShowCommit);
    app.toggle_all_repositories();
    paint(&mut app);
    assert_eq!(app.other_group_state(1, None), None);
    assert_eq!(app.other_checked_count(), 0);
    let before = last_subject(&b);

    // 勾上另一个仓库改过的文件：仓库的勾选框成为部分勾选，当前仓库不变，按钮的文件数加一。
    let hit = |app: &App, t: CommitTarget| app.hits.commit.iter().find(|(_, h)| *h == t).unwrap().0;
    let own = app.commit_scope();
    let check = hit(&app, CommitTarget::OtherCheck(1, 0));
    click(&mut app, (check.x + 8.0, check.y + 8.0));
    assert_eq!(app.git.root.as_ref(), Some(&a));
    assert_eq!(app.other_group_state(1, None), Some(false));
    assert_eq!(app.other_checked_count(), 1);
    assert_ne!(app.commit_scope(), own);
    // 「提交并推送」的确认框写明另外推送哪个仓库。
    assert_eq!(app.other_commit_names(), ["b"]);

    // 仓库标题行的勾选框：全部勾上，再点一次全部取消。
    paint(&mut app);
    let group = hit(&app, CommitTarget::OtherGroupCheck(1));
    click(&mut app, (group.x + 8.0, group.y + 8.0));
    assert_eq!(app.other_group_state(1, None), Some(true));
    click(&mut app, (group.x + 8.0, group.y + 8.0));
    assert_eq!(app.other_group_state(1, None), None);
    app.press_commit(CommitTarget::OtherCheck(1, 0));

    app.git.commit.message.set_text("两个仓库一起提交");
    app.git_commit();
    assert_eq!(last_subject(&a), "两个仓库一起提交");
    assert_eq!(last_subject(&b), "两个仓库一起提交");
    assert_ne!(before, last_subject(&b));
    assert_eq!(app.other_checked_count(), 0);

    // 没勾的文件留在另一个仓库里，没有被提交。
    assert!(b.join("src/new.rs").exists());
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(&b)
        .args(["status", "--porcelain"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "?? src/new.rs");
    let _ = std::fs::remove_dir_all(a.parent().unwrap());
}

/// 文件树不只标记当前仓库：其他仓库的文件夹和其中有变化的文件也显示状态，移除仓库后标记消失。
#[test]
fn the_tree_marks_changes_in_repositories_other_than_the_current_one() {
    let Some((mut app, a, b)) = two_repositories("git-tree-marks-others", false) else {
        return;
    };
    app.git_refresh();
    app.git_read_summaries();
    app.poll_git();
    assert_eq!(app.git.root.as_ref(), Some(&a));
    assert_eq!(app.git.change_of(&a.join("src")), Some(Change::Modified));
    let untracked = b.join("src/new.rs");
    assert_eq!(app.git.change_of(&untracked), Some(Change::Untracked));
    assert!(app.git.change_of(&b).is_some(), "仓库的文件夹本身也标记");
    assert!(app.git.change_of(&a).is_some(), "当前仓库的文件夹也一样");

    // 即使当前仓库仍在 a，打开 b 中已修改的文件同样能在行号栏显示改动标记。
    app.run_action(Action::ShowCommit);
    app.open_path(&b.join("src/main.rs"));
    let index = app.editor.active.unwrap();
    let id = app.editor.documents[index].id;
    app.update_line_changes(index);
    app.poll_git();
    app.fresh_line_changes();
    assert_eq!(app.git.root.as_ref(), Some(&a));
    assert!(!app.git.changes.hunks(id).is_empty());

    app.remove_repository(&b);
    assert_eq!(app.git.change_of(&untracked), None);
    let _ = std::fs::remove_dir_all(a.parent().unwrap());
}

/// 两个仓库的文件相对路径完全相同，菜单只能暂存被选中仓库的文件。
#[test]
fn staging_a_selection_in_another_repository_keeps_the_current_index() {
    let Some((mut app, a, b)) = two_repositories("git-other-selection", false) else {
        return;
    };
    app.state.commit_all_repositories = Some(true);
    app.git.commit.set_staging(true);
    app.run_action(Action::ShowCommit);
    paint(&mut app);
    let point = |t| {
        let r = app.hits.commit.iter().find(|(_, hit)| *hit == t).unwrap().0;
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    };
    let current = point(CommitTarget::File(0));
    let first = point(CommitTarget::OtherFile(1, 0));
    let last = point(CommitTarget::OtherFile(1, 1));
    click(&mut app, current);
    app.pointer.modifiers = command_modifiers();
    click(&mut app, first);
    click(&mut app, last);
    assert_eq!(
        app.commit_selection(),
        [b.join("src/main.rs"), b.join("src/new.rs")]
    );
    click(&mut app, last);
    app.pointer.modifiers = winit::keyboard::ModifiersState::SHIFT;
    click(&mut app, first);
    app.pointer.modifiers = Default::default();
    right_click(&mut app, last);
    app.run_menu_command(MenuCommand::CommitCheck(true));
    git_wait(&mut app, |app| !app.git.commit.other_staging_active());
    let staged = |root: &Path| {
        let output = Command::new(git_program())
            .arg("-C")
            .arg(root)
            .args(["diff", "--cached", "--name-only"])
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    };
    assert_eq!(
        staged(&b).lines().collect::<Vec<_>>(),
        ["src/main.rs", "src/new.rs"]
    );
    assert!(staged(&a).is_empty());
    assert_eq!(app.git.root.as_ref(), Some(&a));
    std::fs::remove_dir_all(a.parent().unwrap()).unwrap();
}

fn last_subject(repo: &Path) -> String {
    let log = Command::new("git")
        .current_dir(repo)
        .args(["log", "-1", "--format=%s"])
        .output()
        .unwrap();
    assert!(log.status.success());
    String::from_utf8(log.stdout).unwrap().trim_end().to_owned()
}

#[test]
fn repository_picker_switches_the_commit_scope_and_keeps_the_chosen_repository() {
    let Some((mut app, a, b)) = two_repositories("git-repository-scope", true) else {
        return;
    };
    app.run_action(Action::ShowCommit);
    paint(&mut app);
    let center = |r: Rect| (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let open_picker = |app: &mut App| {
        let location = app
            .hits
            .commit
            .iter()
            .find(|(_, t)| *t == CommitTarget::Location)
            .unwrap()
            .0;
        click(app, center(location));
        paint(app);
        assert!(app.picker_lists_repositories());
    };
    let toggle_scope = |app: &mut App| {
        let toggle = app
            .hits
            .picker_parts
            .iter()
            .find(|(_, p)| *p == PickerPart::ShowAllRepositories)
            .unwrap()
            .0;
        click(app, center(toggle));
        paint(app);
        assert!(!app.overlays.picker.open);
    };
    assert_eq!(app.git.root.as_ref(), Some(&a));
    assert!(app.commit_other_rows().is_empty());
    open_picker(&mut app);
    shoot_if_asked(&mut app, "git-repository-scope-picker");
    app.edit_field(|field| field.insert("b"));
    app.picker_accept();
    assert_eq!(app.git.root.as_ref(), Some(&b));

    // 在文件树中查看 a 的文件后返回，面板仍停留在 b。
    app.show_files();
    app.open_path(&a.join("src/main.rs"));
    app.git_follow_active();
    assert_eq!(app.git.root.as_ref(), Some(&a));
    app.run_action(Action::ShowCommit);
    assert_eq!(app.git.root.as_ref(), Some(&b));
    shoot_if_asked(&mut app, "git-repository-scope-single");
    assert!(app.commit_other_rows().is_empty());

    open_picker(&mut app);
    toggle_scope(&mut app);
    assert!(app.menu_checked(MenuCommand::CommitAllRepositories));
    assert!(app.commit_other_rows().contains(&OtherRow::Repository(0)));
    assert_eq!(app.state.commit_all_repositories, Some(true));
    shoot_if_asked(&mut app, "git-repository-scope-all");
    click_commit_target(&mut app, CommitTarget::OtherFile(0, 0));
    assert!(app.commit_selection_root() == Some(a.as_path()));
    paint(&mut app);
    open_picker(&mut app);
    toggle_scope(&mut app);
    assert_eq!(app.git.root.as_ref(), Some(&b));
    assert_eq!(app.state.commit_all_repositories, Some(false));
    assert!(app.commit_selection_root() == Some(b.as_path()));
    assert!(app.commit_other_rows().is_empty());

    // 即便两个仓库都暂存了文件，单仓库面板的提交也只写入 b。
    app.toggle_staging_area();
    assert!(!app.commit_all_repositories());
    for repo in [&a, &b] {
        git_in(repo, &["add", "src/main.rs"]);
    }
    app.git_refresh();
    app.git_read_summaries();
    app.poll_git();
    app.git.commit.message.set_text("only b");
    app.git_commit();
    app.poll_commit();
    assert_eq!(last_subject(&b), "only b");
    assert_eq!(last_subject(&a), "first");
    let _ = std::fs::remove_dir_all(a.parent().unwrap());
}

#[test]
fn switching_repositories_keeps_checks_and_the_message() {
    let Some((mut app, a, b)) = two_repositories("git-commit-switch-keeps", false) else {
        return;
    };
    app.run_action(Action::ShowCommit);
    app.toggle_all_repositories();
    paint(&mut app);
    // 当前仓库 `a`：改过的文件默认勾上，未跟踪的不勾；`b` 的文件默认都不勾，这里只勾一个。
    app.git.commit.message.set_text("一起提交");
    app.press_commit(CommitTarget::OtherCheck(1, 0));
    let a_state = app.current_check_state();
    assert_eq!(a_state, Some(false));

    // 点 `b` 的标题行：换到 `b`，勾选和提交信息不变。
    app.press_commit(CommitTarget::OtherRepository(1));
    assert_eq!(app.git.root.as_ref(), Some(&b));
    assert_eq!(app.git.commit.message.text(), "一起提交");
    assert_eq!(app.current_check_state(), Some(false));
    assert_eq!(app.other_group_state(0, None), a_state);
    assert_eq!(app.other_checked_count(), 1);

    // 换回 `a`：仍然。
    app.press_commit(CommitTarget::OtherRepository(0));
    assert_eq!(app.git.root.as_ref(), Some(&a));
    assert_eq!(app.current_check_state(), a_state);
    assert_eq!(app.other_group_state(1, None), Some(false));
    assert_eq!(app.git.commit.message.text(), "一起提交");

    // 关掉「显示全部仓库」、当前仓库一个都不勾：只剩看不到的勾选时提交按钮不可用。
    // 部分勾选时先全部勾上，再点一次全部取消。
    app.press_commit(CommitTarget::CurrentCheck);
    app.press_commit(CommitTarget::CurrentCheck);
    assert_eq!(app.current_check_state(), None);
    let status = app.git.status.clone().unwrap();
    assert!(app.commit_blocker(&status).is_none());
    app.run_commit_more_command(MenuCommand::CommitAllRepositories);
    assert!(app.commit_blocker(&status).is_some());
    app.run_commit_more_command(MenuCommand::CommitAllRepositories);

    // 修改上一次提交：只改当前仓库，`b` 勾上的文件不提交，勾选留着。
    app.press_commit(CommitTarget::CurrentCheck);
    app.git.commit.amend = true;
    app.git.commit.message.set_text("改过的说明");
    app.git_commit();
    assert_eq!(app.other_checked_count(), 1);
    let _ = std::fs::remove_dir_all(a.parent().unwrap());
}

#[test]
fn a_clean_current_repository_commits_the_checked_files_of_others() {
    let Some((mut app, a, b)) = two_repositories("git-clean-current-commit", false) else {
        return;
    };
    git_in(&a, &["add", "-A"]);
    git_in(&a, &["commit", "-q", "-m", "clean"]);
    app.run_action(Action::ShowCommit);
    app.toggle_all_repositories();
    app.git_refresh();
    app.git_read_summaries();
    app.poll_git();
    paint(&mut app);
    assert_eq!(app.git.root.as_ref(), Some(&a));
    assert!(app.git.status.as_ref().unwrap().entries.is_empty());
    assert!(app.commit_compose_shown() && app.commit_parts().card.is_some());
    app.press_commit(CommitTarget::OtherCheck(1, 0));
    app.git.commit.message.set_text("only the other repository");
    let status = app.git.status.clone().unwrap();
    assert_eq!(app.commit_blocker(&status), None);
    app.git_commit();
    app.poll_commit();
    assert_eq!(last_subject(&b), "only the other repository");
    assert_eq!(last_subject(&a), "clean");
    let _ = std::fs::remove_dir_all(a.parent().unwrap());
}

#[test]
fn repository_rows_offer_the_folder_menu_for_their_own_root() {
    use crate::app::input::context_menu::repository_menu;

    let Some((mut app, a, b)) = two_repositories("git-repository-menu", false) else {
        return;
    };
    app.run_action(Action::ShowCommit);
    app.toggle_all_repositories();
    paint(&mut app);
    assert_eq!(app.git.root.as_ref(), Some(&a));
    let hit = |app: &App, t: CommitTarget| app.hits.commit.iter().find(|(_, h)| *h == t).unwrap().0;
    let all = vec![
        (MenuCommand::GitPull, true),
        (MenuCommand::GitFetch, true),
        (MenuCommand::GitPush, true),
        (MenuCommand::GitAction(Action::GitShowLog), true),
        (MenuCommand::CompareWithBranch, true),
        (MenuCommand::Reveal, true),
        (MenuCommand::OpenInTerminal, true),
        (MenuCommand::CopyPath, true),
        (MenuCommand::CopyRelativePath, true),
    ];

    let current = hit(&app, CommitTarget::CurrentRepository);
    right_click(&mut app, (current.x + 60.0, current.y + 4.0));
    assert_eq!(menu_commands(&app), all);
    app.run_menu_command(MenuCommand::CopyRelativePath);
    assert_eq!(app.clipboard.copied.as_deref(), Some("a"));

    // 另一个仓库：终端从它的根目录打开，当前仓库不变。
    let header = hit(&app, CommitTarget::OtherRepository(1));
    right_click(&mut app, (header.x + 60.0, header.y + 4.0));
    assert_eq!(menu_commands(&app), all);
    app.run_menu_command(MenuCommand::OpenInTerminal);
    assert_eq!(app.opened_terminal.as_deref(), Some(b.as_path()));
    assert_eq!(app.git.root.as_ref(), Some(&a));

    // 没有更改的仓库收在「没有更改的仓库」一组里，展开后右键其中的一行。
    git_in(&b, &["checkout", "-q", "--", "."]);
    std::fs::remove_file(b.join("src/new.rs")).unwrap();
    app.git_refresh();
    app.poll_git();
    app.git_read_summaries();
    app.poll_git();
    app.press_commit(CommitTarget::QuietRepositories);
    app.git.commit.fold_motion = None;
    assert_eq!(app.commit_other_rows().last(), Some(&OtherRow::Quiet(1)));
    paint(&mut app);
    let quiet = hit(&app, CommitTarget::OtherRepository(1));
    right_click(&mut app, (quiet.x + 60.0, quiet.y + 4.0));
    assert_eq!(menu_commands(&app), all);
    app.run_menu_command(MenuCommand::CopyPath);
    assert_eq!(app.clipboard.copied.as_deref(), b.to_str());
    assert_eq!(app.git.root.as_ref(), Some(&a));

    let root = repository_menu(false);
    assert!(!root.contains(&MenuEntry::Item(MenuCommand::CopyRelativePath, true)));
    let _ = std::fs::remove_dir_all(a.parent().unwrap());
}
