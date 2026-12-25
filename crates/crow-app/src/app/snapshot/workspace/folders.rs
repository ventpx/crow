//! 附加目录的测试：添加和移除、文件树的顶层行、菜单、相对路径、随会话恢复。

use super::*;

#[cfg(windows)]
#[test]
#[ignore = "CROW_TEST_WSL_DIR 指向已安装发行版中的 UNC 目录"]
fn saved_wsl_folder_stays_deferred_until_the_remote_connection() {
    use crate::cli::{Args, Target};

    let folder = PathBuf::from(std::env::var_os("CROW_TEST_WSL_DIR").unwrap());
    let args = Args {
        targets: vec![Target::path(folder.clone())],
        ..Default::default()
    };
    let mut state = crow_config::State::default();
    state.set_session(crow_config::Session {
        folder: crow_editor::given_path(&folder),
        ..Default::default()
    });
    let mut editor = Editor::default();
    let opened = crate::open_targets(&mut editor, &args);
    assert_eq!(opened.project, Some(folder));
    assert!(editor.root().is_none());
    assert!(crate::launch_home(&state, &args).is_none());
}

/// 回归：不带参数启动时恢复上次打开的目录，现场中附加的目录同样加回来；退出时记下的现场仍有这些
/// 目录，不会在下一次启动后丢失。
#[test]
fn added_folders_come_back_when_the_last_folder_is_restored_at_launch() {
    let main = sample_folder("folders-launch-main");
    let other = sample_folder("folders-launch-other");
    let (main, other) = (
        crow_config::files::canonicalize(&main).unwrap(),
        crow_config::files::canonicalize(&other).unwrap(),
    );
    let mut state = crow_config::State::default();
    state.set_session(crow_config::Session {
        folder: main.clone(),
        folders: vec![other.clone()],
        ..crow_config::Session::default()
    });
    state.last = Some(main.clone());

    // 与启动时相同：事件循环建立之前打开目录、恢复标签，再建窗口的 `App`。
    let mut editor = Editor::default();
    let session = state.last_session().unwrap();
    assert!(crate::open_session_folder(&mut editor, session));
    crate::app::restore_at_launch(&mut editor, Some(session), None);
    let mut app = App::for_test(editor, Config::default());
    app.state = state;
    app.restore_launch_group();
    assert_eq!(app.editor.root(), Some(main.as_path()));
    assert_eq!(app.extra_folders(), std::slice::from_ref(&other));

    app.remember_session();
    let saved = app.state.session_for(&main).unwrap();
    assert_eq!(saved.folders, std::slice::from_ref(&other));

    let _ = std::fs::remove_dir_all(&main);
    let _ = std::fs::remove_dir_all(&other);
}

#[test]
fn a_relative_folder_restores_its_session_only_when_opened_alone() {
    use crate::cli::{Args, Diff, Target};

    let mut args = Args {
        targets: vec![Target::path(".".into())],
        ..Default::default()
    };
    let mut editor = Editor::default();
    crate::open_targets(&mut editor, &args);
    let folder = editor.root().unwrap().to_owned();
    let mut state = crow_config::State::default();
    state.set_session(crow_config::Session {
        folder: folder.clone(),
        ..Default::default()
    });
    assert_eq!(crate::launch_home(&state, &args), Some(folder.clone()));
    args.targets[0].path = folder;
    args.diffs.push(Diff {
        left: "a".into(),
        right: "b".into(),
    });
    assert!(crate::launch_home(&state, &args).is_none());
}
