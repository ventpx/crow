//! 改动列表各行行尾的按钮：同一套顺序、目录的回滚，以及其他仓库的行就地操作、不切换仓库。

use super::others::two_repositories;
use super::*;

/// 返回 `git -C repo args` 的标准输出（去掉末尾的换行）。
fn git_output(repo: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim_end().to_owned()
}

/// 放弃已勾选的更改：整个勾上的文件回滚，只勾上一处改动的文件只放弃这一处，没有勾上的文件不动。
#[test]
fn discarding_the_checked_changes_keeps_the_unchecked_ones() {
    let dir = search_folder("git-discard-checked");
    if !long_repo(&dir) {
        return;
    }
    crow_backend::fs::write(dir.join("src/config.rs"), "\n").unwrap();
    let Some((mut app, root)) = open_git_app(&dir, false) else {
        return;
    };
    let file = root.join("src/main.rs");
    app.git_preview_changes(&file);
    paint(&mut app);
    // 勾掉第二处改动（删掉 `value_50`），只放弃第一处（`value_5` 的修改）。
    app.press_diff(DiffTarget::Include(1));

    choose_in_branch_menu(&mut app, MenuCommand::CommitDiscardChecked);
    git_wait(&mut app, |app| !app.git.commit.busy);

    assert_eq!(
        git_output(&root, &["status", "--porcelain"]),
        " M src/main.rs\n?? src/new.rs"
    );
    let disk = std::fs::read_to_string(&file).unwrap();
    assert!(disk.contains("let value_5 = 5;\n") && !disk.contains("value_50"));
    // 留下的只有勾掉的那处改动：文件不再勾上。
    let status = app.git.status.clone().unwrap();
    let entry = status.entries.iter().find(|e| e.path == file).unwrap();
    assert_eq!(app.git.commit.file_state(entry), None);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn other_repository_rows_act_in_place() {
    let Some((mut app, a, b)) = two_repositories("git-other-in-place", false) else {
        return;
    };
    app.run_action(Action::ShowCommit);
    if !app.commit_shows_others() {
        app.run_commit_more_command(MenuCommand::CommitAllRepositories);
    }
    app.git_read_summaries();
    app.poll_git();
    paint(&mut app);
    let main = other_entry(&app, 1, &b.join("src/main.rs"));
    let row = hit(&app, CommitTarget::OtherFile(1, main)).unwrap();
    app.on_mouse_move(row.x + 60.0, row.y + row.h / 2.0);
    paint(&mut app);
    let revert = hit(&app, CommitTarget::OtherRevert(1, main)).unwrap();
    let open = hit(&app, CommitTarget::OtherOpen(1, main)).unwrap();
    assert!(revert.right() <= open.x);

    // 选中 `b` 的文件，按 `⌫`：回滚的是 `b` 的文件，当前仓库仍是 `a`。
    click_commit_target(&mut app, CommitTarget::OtherFile(1, main));
    assert_eq!(app.git.root.as_ref(), Some(&a));
    app.commit_list_key(&Key::Named(NamedKey::Backspace));
    app.poll_commit();
    app.poll_git();
    assert_eq!(git_output(&b, &["status", "--porcelain"]), "?? src/new.rs");
    assert_eq!(
        git_output(&a, &["status", "--porcelain"]).lines().count(),
        2
    );

    // 打开 `b` 中的文件、回滚 `b` 的「未跟踪的文件」一组：都不切换仓库。
    app.git_read_summaries();
    app.poll_git();
    let new = other_entry(&app, 1, &b.join("src/new.rs"));
    app.press_commit(CommitTarget::OtherOpen(1, new));
    let opened = app.editor.active().and_then(|d| d.path.clone());
    assert_eq!(
        opened,
        Some(crow_editor::canonical_path(&b.join("src/new.rs")))
    );
    app.press_commit(CommitTarget::OtherGroupRevert(1, OtherGroup::Untracked));
    app.poll_commit();
    assert_eq!(git_output(&b, &["status", "--porcelain"]), "");
    assert_eq!(app.git.root.as_ref(), Some(&a));
    let _ = std::fs::remove_dir_all(a.parent().unwrap());
}

fn hit(app: &App, target: CommitTarget) -> Option<Rect> {
    let found = app.hits.commit.iter().find(|(_, t)| *t == target);
    found.map(|(rect, _)| *rect)
}
fn other_entry(app: &App, repo: usize, path: &Path) -> usize {
    let find = |_: &Path, status: &crow_editor::git::Status| {
        status.entries.iter().position(|e| e.path == path)
    };
    app.other_status(repo, find).flatten().unwrap()
}
