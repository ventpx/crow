//! 提交视图多选的测试：⌘ 单击与 ⇧ 单击选择改动，以及一起勾选、复制路径与回滚。

use winit::keyboard::ModifiersState;

use crate::app::input::context_menu::MenuCommand;

use super::*;

#[test]
fn command_and_shift_clicks_select_several_changes_for_one_check_and_rollback() {
    let dir = search_folder("git-commit-multi");
    if !make_repo(&dir) {
        return;
    }
    git_in(&dir, &["add", "src/new.rs"]);
    // 再修改两个已跟踪的文件：共三个改动，一个已暂存的新文件（`src/new.rs`）。
    std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
    std::fs::write(dir.join("src/config.rs"), "\n").unwrap();
    let mut app = app_with(&dir, false);
    app.trash = delete_for_test;
    app.settings_toggle(Setting::GitModule);
    if git_unusable(&app) {
        return;
    }
    app.run_action(Action::ShowCommit);
    paint(&mut app);

    let files = app.commit_files();
    assert_eq!(files.len(), 4);
    let click_file = |app: &mut App, path: &Path, modifiers: ModifiersState| {
        let status = app.git.status.as_ref().unwrap();
        let index = status.entries.iter().position(|e| e.path == path).unwrap();
        let row = app
            .hits
            .commit
            .iter()
            .find(|(_, t)| *t == CommitTarget::File(index))
            .unwrap()
            .0;
        app.pointer.modifiers = modifiers;
        click(app, (row.x + row.w / 2.0, row.y + 4.0));
        app.pointer.modifiers = ModifiersState::empty();
        paint(app);
    };

    // ⌘ 单击追加选择：只改选区，右侧预览不换。
    click_file(&mut app, &files[0], ModifiersState::empty());
    settle_commit_click(&mut app);
    let preview = app.editor.active().unwrap().title.clone();
    click_file(&mut app, &files[2], command_modifiers());
    assert_eq!(app.commit_selection(), [files[0].clone(), files[2].clone()]);
    assert_eq!(app.editor.active().unwrap().title, preview);

    // ⇧ 单击从上一次 ⌘ 单击的文件选到这一个。
    click_file(&mut app, &files[3], ModifiersState::SHIFT);
    assert_eq!(app.commit_selection(), files[2..]);

    // 空格：选中的文件一起切换勾选（新文件默认也勾着）：都勾着时一起取消，再按一起勾上。
    let checked = |app: &App, path: &Path| {
        let status = app.git.status.as_ref().unwrap();
        app.git
            .commit
            .checked(status.entries.iter().find(|e| e.path == path).unwrap())
    };
    assert!(checked(&app, &files[2]) && checked(&app, &files[3]));
    app.commit_list_key(&Key::Named(NamedKey::Space));
    assert!(!checked(&app, &files[2]) && !checked(&app, &files[3]));
    app.commit_list_key(&Key::Named(NamedKey::Space));
    assert!(checked(&app, &files[2]) && checked(&app, &files[3]));
    app.commit_list_key(&Key::Named(NamedKey::Space));
    assert!(!checked(&app, &files[2]) && !checked(&app, &files[3]));

    // 右键点在选区里：菜单作用于两个文件；复制路径一行一个，回滚一次作用于两个。
    let status = app.git.status.as_ref().unwrap();
    let index = status
        .entries
        .iter()
        .position(|e| e.path == files[2])
        .unwrap();
    let row = app
        .hits
        .commit
        .iter()
        .find(|(_, t)| *t == CommitTarget::File(index))
        .unwrap()
        .0;
    right_click(&mut app, (row.x + 120.0, row.y + row.h / 2.0));
    assert_eq!(app.commit_selection(), files[2..]);
    let commands: Vec<MenuCommand> = menu_commands(&app).into_iter().map(|(c, _)| c).collect();
    assert_eq!(
        commands,
        [
            MenuCommand::GitOpenFile,
            MenuCommand::CommitCheck(true),
            MenuCommand::CommitCheck(false),
            MenuCommand::CommitChangelistNew,
            MenuCommand::GitRollbackFile,
            MenuCommand::GitStashFiles,
            MenuCommand::CopyPath,
            MenuCommand::CopyRelativePath,
            MenuCommand::CopyFileName,
        ]
    );
    // 菜单里的勾选、取消勾选作用于选中的两个，没选中的不动。
    let others = |app: &App| [checked(app, &files[0]), checked(app, &files[1])];
    let before = others(&app);
    app.run_menu_command(MenuCommand::CommitCheck(true));
    assert!(checked(&app, &files[2]) && checked(&app, &files[3]));
    assert_eq!(others(&app), before);
    right_click(&mut app, (row.x + 120.0, row.y + row.h / 2.0));
    app.run_menu_command(MenuCommand::CommitCheck(false));
    assert!(!checked(&app, &files[2]) && !checked(&app, &files[3]));
    right_click(&mut app, (row.x + 120.0, row.y + row.h / 2.0));
    app.run_menu_command(MenuCommand::CopyRelativePath);
    let relative: Vec<String> = files[2..]
        .iter()
        .map(|p| {
            p.strip_prefix(app.editor.root().unwrap())
                .unwrap()
                .display()
                .to_string()
        })
        .collect();
    assert_eq!(
        app.clipboard.copied.as_deref(),
        Some(relative.join("\n").as_str())
    );
    // 文件名同样一行一个。
    right_click(&mut app, (row.x + 120.0, row.y + row.h / 2.0));
    app.run_menu_command(MenuCommand::CopyFileName);
    let names: Vec<String> = files[2..]
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        app.clipboard.copied.as_deref(),
        Some(names.join("\n").as_str())
    );

    // 回滚后已跟踪的文件恢复原内容，未跟踪的文件被移除；未选中的两个文件保持不变。
    let edited: Vec<(PathBuf, Option<String>)> = files
        .iter()
        .map(|p| (p.clone(), std::fs::read_to_string(p).ok()))
        .collect();
    let rolled_back =
        |path: &Path, before: &Option<String>| std::fs::read_to_string(path).ok() != *before;
    right_click(&mut app, (row.x + 120.0, row.y + row.h / 2.0));
    app.run_menu_command(MenuCommand::GitRollbackFile);
    for _ in 0..200 {
        app.poll_commit();
        if edited[2..].iter().all(|(p, before)| rolled_back(p, before)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    for (path, before) in &edited[2..] {
        assert!(rolled_back(path, before), "{}", path.display());
    }
    for (path, before) in &edited[..2] {
        assert!(!rolled_back(path, before), "{}", path.display());
    }

    let _ = std::fs::remove_dir_all(&dir);
}
