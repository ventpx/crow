//! 多个窗口共用语言服务器进程的测试：同一工作区只启动一个进程，诊断、应答和编辑请求交给对应的
//! 窗口；关闭窗口、停止服务器、关闭模块和退出时按使用情况关闭进程。

use crate::crow::{Crow, WindowKey};

use super::*;

/// 一个 Cargo 工作区及为每个打开的文档发布诊断的测试服务器。
struct Workspace {
    /// 工作区根目录，其中有 `short.rs` 和成员 `crates/core`。
    dir: PathBuf,
    /// 服务器收到的消息记录。
    trace: PathBuf,
    /// 配置中的服务器命令。
    command: String,
    /// 以工作区根目录为根的服务器。
    key: ServerKey,
}

/// 创建工作区 `name`：根目录的 `Cargo.toml` 声明成员 `crates/*`，成员 `core` 中有 `src/lib.rs`。
fn workspace(name: &str) -> Workspace {
    let dir = sample_folder(name);
    std::fs::write(
        dir.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/*\"]\n",
    )
    .unwrap();
    let member = dir.join("crates/core");
    std::fs::create_dir_all(member.join("src")).unwrap();
    std::fs::write(member.join("Cargo.toml"), "[package]\nname = \"core\"\n").unwrap();
    std::fs::write(member.join("src/lib.rs"), "fn member() {}\n").unwrap();
    let script = dir.join("fake-ls");
    let trace = dir.join("messages.jsonl");
    crow_backend::testing::write_script(&script, SERVER);
    let uri = crow_lsp::file_uri(&dir.join("short.rs")).unwrap();
    let command = format!(
        "\"{}\" \"{uri}\" \"{}\" every",
        script.display(),
        trace.display()
    );
    let key = ServerKey {
        root: dir.clone(),
        program: script,
        args: vec![uri.into(), trace.clone().into_os_string(), "every".into()],
        options: None,
        user_options: None,
        overrides: Vec::new(),
        plugin_env: false,
        project: None,
        env: Vec::new(),
    };
    Workspace {
        dir,
        trace,
        command,
        key,
    }
}

/// 加入一个开着目录 `folder` 和其中文件 `file` 的窗口，语言服务器模块开启并使用测试命令。
fn window(crow: &mut Crow, ws: &Workspace, folder: &Path, file: &Path) -> WindowKey {
    let key = crow.add_detached(blank_app(false));
    let app = crow.app(key);
    app.config.lsp_enabled = Some(true);
    (app.config.lsp_commands).insert("rust".into(), vec![ws.command.clone().into()]);
    app.open_path(folder);
    app.open_path(file);
    let id = app.editor.active().unwrap().id;
    app.probe_lsp(id, false);
    key
}

/// 交给各窗口协议事件，直到条件满足。
fn wait(crow: &mut Crow, mut done: impl FnMut(&mut Crow) -> bool) {
    let until = Instant::now() + TIMEOUT;
    loop {
        crow.poll_lsp_for_test();
        if done(crow) {
            return;
        }
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// 当前文档是否已收到测试服务器的两条诊断。
fn diagnosed(app: &App) -> bool {
    app.editor.active().unwrap().lsp_diagnostics(0..2).count() == 2
}

/// 停止全部服务器，等到进程退出后删除样本。
fn finish(mut crow: Crow, ws: Workspace) {
    for key in crow.keys() {
        crow.app(key).stop_all_lsp();
    }
    wait(&mut crow, |crow| !crow.lsp_running_for_test());
    drop(crow);
    std::fs::remove_dir_all(ws.dir).unwrap();
}

/// 返回服务器收到的打开和关闭通知中涉及 `uri` 的方法，按收到的顺序。
fn opened_and_closed(trace: &Path, uri: &str) -> Vec<String> {
    let frames = std::fs::read_to_string(trace).unwrap_or_default();
    let frames = frames.lines().filter(|line| line.contains(uri));
    let frames = frames.filter_map(|line| {
        let json = crow_config::Json::parse(line)?;
        Some(json.get("method")?.as_str()?.to_owned())
    });
    let open_close = |m: &String| m == "textDocument/didOpen" || m == "textDocument/didClose";
    frames.filter(open_close).collect()
}

#[test]
fn a_file_open_in_two_windows_is_served_in_one_and_handed_over_on_close() {
    let ws = workspace("lsp-windows-same-file");
    let mut crow = Crow::new(None, None);
    let file = ws.dir.join("short.rs");
    let a = window(&mut crow, &ws, &ws.dir, &file);
    crow.app(a).enable_lsp(ws.key.clone());
    wait(&mut crow, |crow| diagnosed(crow.app(a)));
    // 没有打开目录的窗口打开同一工作区中的同一文件。
    let b = crow.add_detached(blank_app(false));
    let app = crow.app(b);
    app.config.lsp_enabled = Some(true);
    (app.config.lsp_commands).insert("rust".into(), vec![ws.command.clone().into()]);
    app.open_path(&file);
    let id = app.editor.active().unwrap().id;
    app.probe_lsp(id, false);
    crow.settle_for_test();

    let uri = crow_lsp::file_uri(&file).unwrap();
    assert_eq!(opened_and_closed(&ws.trace, &uri), ["textDocument/didOpen"]);
    let app = crow.app(b);
    assert!(!app.editor.active().unwrap().lsp_attached());
    assert_eq!(
        app.lsp_status(),
        Some(t!("lsp-elsewhere-short", server = "fake-ls"))
    );
    assert_eq!(app.lsp_status_tip().as_deref(), Some(t!("lsp-elsewhere")));
    // 未向服务器打开该文件的窗口不能就地重命名，只提示无法重命名。
    app.show_lsp_rename();
    assert!(!app.lsp_renaming());
    let hint = (app.jumps.name_hint.as_ref()).map(|hint| hint.text.as_str());
    assert_eq!(hint, Some(t!("lsp-rename-unavailable")));

    // 第一个窗口关闭该文档后，第二个窗口中的文档以其当前文本重新打开。
    crow.app(b).run(crow_editor::Command::Insert("x".into()));
    let ida = crow.app(a).editor.active().unwrap().id;
    crow.app(a).close_documents(&[ida]);
    crow.settle_for_test();
    assert!(crow.app(b).editor.active().unwrap().lsp_attached());
    wait(&mut crow, |crow| diagnosed(crow.app(b)));
    let calls = opened_and_closed(&ws.trace, &uri);
    assert_eq!(
        calls,
        [
            "textDocument/didOpen",
            "textDocument/didClose",
            "textDocument/didOpen"
        ]
    );
    let frames = std::fs::read_to_string(&ws.trace).unwrap();
    assert!(frames.contains(r#""text":"xfn main()"#), "{frames}");
    finish(crow, ws);
}

#[test]
fn edits_to_files_open_in_another_window_are_refused_even_when_not_attached() {
    let ws = workspace("lsp-windows-unattached-edit");
    let mut crow = Crow::new(None, None);
    let file = ws.dir.join("short.rs");
    let a = window(&mut crow, &ws, &ws.dir, &file);
    crow.app(a).enable_lsp(ws.key.clone());
    wait(&mut crow, |crow| diagnosed(crow.app(a)));
    // 第二个窗口打开重命名会修改的文本文件：该文件不由语言服务器提供功能。
    let b = crow.add_detached(blank_app(false));
    let other = ws.dir.join("a.txt");
    crow.app(b).open_path(&other);
    crow.app(b).run(crow_editor::Command::Insert("x".into()));
    crow.settle_for_test();
    assert!(!crow.app(b).editor.active().unwrap().lsp_attached());

    let app = crow.app(a);
    app.jump_to(0, 5, 0);
    app.show_lsp_rename();
    wait(&mut crow, |crow| crow.app(a).lsp_renaming());
    crow.app(a)
        .run(crow_editor::Command::Insert("renamed".into()));
    crow.app(a).commit_lsp_rename();
    let failed = |app: &App| {
        (app.jumps.name_hint.as_ref()).is_some_and(|hint| hint.text == t!("lsp-edit-failed"))
    };
    wait(&mut crow, |crow| failed(crow.app(a)));
    let text = |app: &App| {
        app.editor
            .active()
            .unwrap()
            .text()
            .rope()
            .unwrap()
            .to_string()
    };
    assert!(text(crow.app(a)).starts_with("fn main("));
    assert_eq!(crow.app(a).editor.documents.len(), 1);
    assert!(text(crow.app(b)).starts_with("xfn main("));
    finish(crow, ws);
}

/// 已列出的导航位置在共用服务器重启后仍沿用同一项目，不为依赖目录启动进程。
#[test]
fn a_listed_definition_keeps_its_source_after_restart_in_another_window() {
    use crate::keymap::Action;

    let mut ws = workspace("lsp-definition-source-restarted");
    let project = sample_folder("lsp-definition-source-restarted-target");
    let path = project.join("short.rs");
    let uri = crow_lsp::file_uri(&path).unwrap();
    ws.key.args.push(uri.clone().into());
    ws.key.args.push("list".into());
    ws.command.push_str(&format!(" \"{uri}\" list"));

    let mut crow = Crow::new(None, None);
    let a = window(&mut crow, &ws, &ws.dir, &ws.dir.join("short.rs"));
    let b = window(&mut crow, &ws, &ws.dir, &ws.dir.join("src/main.rs"));
    crow.app(a).enable_lsp(ws.key.clone());
    wait(&mut crow, |crow| diagnosed(crow.app(a)));
    crow.app(b).sync_lsp_documents();
    wait(&mut crow, |crow| diagnosed(crow.app(b)));
    let app = crow.app(a);
    app.config.lsp_auto_start = Some(true);
    app.jump_to(0, 3, 0);
    app.go_to_definition();
    wait(&mut crow, |crow| {
        crow.app(a)
            .overlays
            .picker
            .places
            .as_ref()
            .is_some_and(|places| places.items.len() == 2)
    });
    crow.app(a).focus_changed(false);
    crow.app(b).focus_changed(true);
    assert!(crow.app(b).run_action(Action::LspRestart));
    wait(&mut crow, |_| {
        starts(&ws.trace) == 2 && opened_on(&ws.trace, &ws.dir, &ws.dir.join("short.rs"))
    });
    crow.app(b).focus_changed(false);
    crow.app(a).focus_changed(true);
    let app = crow.app(a);
    app.overlays.picker.selected = 0;
    app.places_accept();
    wait(&mut crow, |crow| {
        let doc = crow.app(a).editor.active().unwrap();
        doc.path.as_ref() == Some(&path) && opened_on(&ws.trace, &ws.dir, &path)
    });
    assert_eq!(starts(&ws.trace), 2);
    finish(crow, ws);
    std::fs::remove_dir_all(project).unwrap();
}

#[test]
fn an_initial_project_read_keeps_the_order_of_start_and_revocation() {
    use crate::app::input::context_menu::MenuCommand;
    use crate::app::lsp::ProjectStamp;

    let ws = workspace("lsp-project-read-revocation");
    let mut crow = Crow::new(None, None);
    let a = window(&mut crow, &ws, &ws.dir, &ws.dir.join("short.rs"));
    crow.app(a).enable_lsp(ws.key.clone());
    wait(&mut crow, |crow| diagnosed(crow.app(a)));

    let b = crow.add_detached(blank_app(false));
    let app = crow.app(b);
    app.config.lsp_enabled = Some(false);
    app.open_folder_now(&ws.dir);
    app.open_path(&ws.dir.join("src/main.rs"));
    app.config.lsp_enabled = Some(true);
    app.config
        .lsp_commands
        .insert("rust".into(), vec![ws.command.clone().into()]);
    let ticket = app.begin_lsp_project(&ws.dir);
    let waiting = app.editor.active().unwrap().id;
    app.run_lsp_command(MenuCommand::LspStart, waiting);

    let app = crow.app(a);
    let id = app.editor.active().unwrap().id;
    app.run_lsp_command(MenuCommand::LspRevoke, id);
    wait(&mut crow, |crow| !crow.lsp_running_for_test());
    let app = crow.app(b);
    assert!(app.accept_lsp_project(
        &ws.dir,
        &ticket,
        ProjectStamp::Missing,
        Some(Default::default())
    ));
    assert!(!app.lsp_running());
    assert_eq!(starts(&ws.trace), 1);

    app.run_lsp_command(MenuCommand::LspStart, waiting);
    wait(&mut crow, |crow| diagnosed(crow.app(b)));
    assert_eq!(starts(&ws.trace), 2);
    finish(crow, ws);
}

#[test]
fn a_waiting_start_does_not_follow_save_as_to_another_project() {
    use crate::app::input::context_menu::MenuCommand;
    use crate::app::lsp::ProjectStamp;

    let ws = workspace("lsp-start-before-save-as");
    let other = workspace("lsp-start-after-save-as");
    let file = other.dir.join("copied.rs");
    let mut crow = Crow::new(None, None);
    let key = crow.add_detached(blank_app(false));
    let app = crow.app(key);
    app.config.lsp_enabled = Some(false);
    app.open_folder_now(&ws.dir);
    app.open_path(&ws.dir.join("short.rs"));
    app.config.lsp_enabled = Some(true);
    app.config
        .lsp_commands
        .insert("rust".into(), vec![ws.command.clone().into()]);
    let ticket = app.begin_lsp_project(&ws.dir);
    let id = app.editor.active().unwrap().id;
    app.run_lsp_command(MenuCommand::LspStart, id);
    assert!(app.save_document(id, Some(file.clone())));
    assert!(app.accept_lsp_project(
        &ws.dir,
        &ticket,
        ProjectStamp::Missing,
        Some(Default::default())
    ));
    assert!(!app.lsp_running());
    assert!(app.state.lsp.approved.is_empty());

    app.run_lsp_command(MenuCommand::LspStart, id);
    wait(&mut crow, |_| opened_on(&ws.trace, &other.dir, &file));
    assert_eq!(starts(&ws.trace), 1);
    finish(crow, ws);
    std::fs::remove_dir_all(other.dir).unwrap();
}

#[test]
fn disabling_a_project_overrides_auto_start_in_other_windows() {
    use crate::app::input::context_menu::MenuCommand;
    use crow_config::State;

    let ws = workspace("lsp-windows-project-disabled");
    let state_path = ws.dir.join("state.json");
    let mut crow = Crow::new(None, None);
    let a = window(&mut crow, &ws, &ws.dir, &ws.dir.join("short.rs"));
    crow.app(a).store.state_path = Some(state_path.clone());
    crow.app(a).enable_lsp(ws.key.clone());
    wait(&mut crow, |crow| diagnosed(crow.app(a)));
    let previous = State::load_from(&state_path);
    let previous_ticket = crow.app(a).link.shared.lsp_policy.ticket();
    assert!(!previous.lsp.approved.is_empty());

    let b = window(&mut crow, &ws, &ws.dir, &ws.dir.join("src/main.rs"));
    wait(&mut crow, |crow| diagnosed(crow.app(b)));
    let app = crow.app(a);
    let id = app.editor.active().unwrap().id;
    app.run_lsp_command(MenuCommand::LspRevoke, id);
    crow.settle_for_test();
    wait(&mut crow, |crow| !crow.lsp_running_for_test());
    let disabled = State::load_from(&state_path);
    assert!(disabled.lsp.is_disabled(&ws.dir));
    assert!(disabled.lsp.approved.is_empty());

    let app = crow.app(b);
    app.store.state_path = Some(state_path.clone());
    app.config.lsp_auto_start = Some(true);
    // 已经发给另一个窗口的状态回执不能恢复项目授权。
    app.state_stored(app.store.state_requests, previous, Some(previous_ticket));
    app.forget_lsp_probes();
    let id = app.editor.active().unwrap().id;
    app.probe_lsp(id, false);
    assert!(!crow.lsp_running_for_test());
    assert_eq!(starts(&ws.trace), 1);

    crow.app(b).run_lsp_command(MenuCommand::LspStart, id);
    wait(&mut crow, |crow| diagnosed(crow.app(b)));
    assert_eq!(starts(&ws.trace), 2);
    let enabled = State::load_from(&state_path);
    assert!(!enabled.lsp.excludes(&ws.dir));
    assert!(!enabled.lsp.approved.is_empty());
    finish(crow, ws);
}

#[test]
fn reloading_state_stops_a_running_server_only_when_the_project_is_disabled() {
    use crow_config::State;

    let ws = workspace("lsp-reload-revocation");
    let state_path = ws.dir.join("state.json");
    let mut crow = Crow::new(None, None);
    let a = window(&mut crow, &ws, &ws.dir, &ws.dir.join("short.rs"));
    crow.app(a).store.state_path = Some(state_path.clone());
    crow.app(a).enable_lsp(ws.key.clone());
    wait(&mut crow, |crow| diagnosed(crow.app(a)));

    let (_, written) = State::update(&state_path, &State::default(), |state| {
        state.lsp.ignored.push(ws.dir.clone());
    });
    written.unwrap();
    crow.app(a).reload_state();
    crow.poll_lsp_for_test();
    assert!(crow.app(a).editor.active().unwrap().lsp_attached());
    assert!(!methods(&ws.trace).iter().any(|method| method == "shutdown"));

    let (_, written) = State::update(&state_path, &State::default(), |state| {
        state.lsp.approved.clear();
        state.lsp.ignored.clear();
        state.lsp.disabled.push(ws.dir.clone());
    });
    written.unwrap();

    crow.app(a).reload_state();
    wait(&mut crow, |crow| !crow.lsp_running_for_test());
    assert!(methods(&ws.trace).iter().any(|method| method == "shutdown"));
    let app = crow.app(a);
    assert!(!app.editor.active().unwrap().lsp_attached());
    app.config.lsp_auto_start = Some(true);
    app.forget_lsp_probes();
    let id = app.editor.active().unwrap().id;
    app.probe_lsp(id, false);
    assert!(!crow.lsp_running_for_test());
    assert_eq!(starts(&ws.trace), 1);
    finish(crow, ws);
}

#[test]
fn unrelated_failed_save_does_not_discard_a_successful_permission_reload() {
    use crow_config::State;

    let ws = workspace("lsp-revoke-before-failed-recents-save");
    let path = ws.dir.join("state.json");
    let mut crow = Crow::new(None, None);
    let key = window(&mut crow, &ws, &ws.dir, &ws.dir.join("short.rs"));
    crow.app(key).store.state_path = Some(path.clone());
    crow.app(key).enable_lsp(ws.key.clone());
    wait(&mut crow, |crow| diagnosed(crow.app(key)));
    let (_, result) = State::update(&path, &State::default(), |state| {
        state.lsp.approved.clear();
        state.lsp.disabled.push(ws.dir.clone());
    });
    result.unwrap();

    let app = crow.app(key);
    let reloaded = State::read(&path).unwrap().unwrap();
    let previous = app.state.clone();
    let ticket = app.link.shared.lsp_policy.ticket();
    app.store.state_requests += 2;
    let latest = app.store.state_requests;
    // 回读成功，但回执送达前已提交另一次普通状态写入，且该写入失败。
    app.state_stored(latest - 1, reloaded, Some(ticket));
    app.state_stored(latest, previous, None);

    wait(&mut crow, |crow| !crow.lsp_running_for_test());
    assert!(methods(&ws.trace).iter().any(|m| m == "shutdown"));
    finish(crow, ws);
}

#[test]
fn failed_project_state_write_does_not_block_another_projects_revocation() {
    use crate::app::input::context_menu::MenuCommand;
    use crow_config::State;

    let running = workspace("lsp-revoke-after-write-failure");
    let unrelated = workspace("lsp-project-write-failure");
    let path = running.dir.join("state.json");
    let mut crow = Crow::new(None, None);
    let a = window(
        &mut crow,
        &running,
        &running.dir,
        &running.dir.join("short.rs"),
    );
    crow.app(a).store.state_path = Some(path.clone());
    crow.app(a).enable_lsp(running.key.clone());
    wait(&mut crow, |crow| diagnosed(crow.app(a)));
    let old = std::fs::read(&path).unwrap();

    let b = window(
        &mut crow,
        &unrelated,
        &unrelated.dir,
        &unrelated.dir.join("short.rs"),
    );
    let app = crow.app(b);
    app.store.state_path = Some(path.clone());
    let id = app.editor.active().unwrap().id;
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    app.run_lsp_command(MenuCommand::LspSilence, id);
    std::fs::remove_dir(&path).unwrap();
    std::fs::write(&path, old).unwrap();
    let (_, written) = State::update(&path, &State::default(), |state| {
        state.lsp.approved.clear();
        state.lsp.disabled.push(running.dir.clone());
    });
    written.unwrap();

    crow.app(a).reload_state();
    wait(&mut crow, |crow| !crow.lsp_running_for_test());
    assert!(
        methods(&running.trace)
            .iter()
            .any(|method| method == "shutdown")
    );
    let app = crow.app(b);
    app.config.lsp_auto_start = Some(true);
    app.forget_lsp_probes();
    app.probe_lsp(id, false);
    assert!(!crow.lsp_running_for_test());
    finish(crow, running);
    std::fs::remove_dir_all(unrelated.dir).unwrap();
}

#[test]
fn a_new_local_lsp_choice_does_not_mask_a_read_for_another_project() {
    use crate::app::input::context_menu::MenuCommand;
    use crow_config::State;

    let a = workspace("lsp-permission-read-before-other-project-choice");
    let b = workspace("lsp-other-project-write-failure");
    let path = a.dir.join("state.json");
    let blocked = b.dir.join("state.json");
    std::fs::create_dir(&blocked).unwrap();
    let mut crow = Crow::new(None, None);
    let wa = window(&mut crow, &a, &a.dir, &a.dir.join("short.rs"));
    crow.app(wa).store.state_path = Some(path.clone());
    crow.app(wa).enable_lsp(a.key.clone());
    wait(&mut crow, |crow| diagnosed(crow.app(wa)));
    let wb = window(&mut crow, &b, &b.dir, &b.dir.join("short.rs"));
    let (_, written) = State::update(&path, &State::default(), |state| {
        state.lsp.approved.clear();
        state.lsp.disabled.push(a.dir.clone());
    });
    written.unwrap();
    let read = State::read(&path).unwrap().unwrap();
    let ticket = crow.app(wa).link.shared.lsp_policy.ticket();
    let app = crow.app(wb);
    app.store.state_path = Some(blocked);
    let id = app.editor.active().unwrap().id;
    app.run_lsp_command(MenuCommand::LspSilence, id);
    let app = crow.app(wa);
    app.state_stored(app.store.state_requests, read, Some(ticket));

    wait(&mut crow, |crow| !crow.lsp_running_for_test());
    assert!(methods(&a.trace).iter().any(|method| method == "shutdown"));
    let app = crow.app(wb);
    assert!(
        app.link
            .shared
            .lsp_policy(&app.state)
            .borrow()
            .excludes(&b.dir)
    );
    finish(crow, a);
    std::fs::remove_dir_all(b.dir).unwrap();
}

#[test]
fn idle_server_shuts_down_after_last_document_closes_and_restarts_on_demand() {
    use crate::app::lsp::IDLE_SHUTDOWN_AFTER;
    use crate::keymap::Action;
    use std::time::{Duration, Instant};

    let ws = workspace("lsp-idle-shutdown");
    let first = ws.dir.join("short.rs");
    let second = ws.dir.join("src/main.rs");
    let mut crow = Crow::new(None, None);
    let a = window(&mut crow, &ws, &ws.dir, &first);
    let b = window(&mut crow, &ws, &ws.dir, &second);
    crow.app(a).enable_lsp(ws.key.clone());
    wait(&mut crow, |crow| diagnosed(crow.app(a)));
    crow.app(b).sync_lsp_documents();
    wait(&mut crow, |crow| diagnosed(crow.app(b)));

    // 关闭窗口 A 的文档时，窗口 B 仍开着关联文档，服务器不进入空闲计时。
    assert!(crow.app(a).run_action(Action::CloseTab));
    let t0 = Instant::now();
    assert_eq!(crow.app(a).link.shared.lsp.borrow_mut().stop_idle(t0), None);
    assert!(crow.lsp_running_for_test());

    // 关闭窗口 B 的最后一个关联文档后开始空闲计时，到期前保持运行。
    assert!(crow.app(b).run_action(Action::CloseTab));
    assert_eq!(
        crow.app(a).link.shared.lsp.borrow_mut().stop_idle(t0),
        Some(t0 + IDLE_SHUTDOWN_AFTER)
    );
    assert!(crow.lsp_running_for_test());

    // 到期前重新打开文件，空闲计时清零且不关闭进程。
    crow.app(a).open_path(&first);
    wait(&mut crow, |crow| diagnosed(crow.app(a)));
    assert_eq!(
        crow.app(a)
            .link
            .shared
            .lsp
            .borrow_mut()
            .stop_idle(t0 + IDLE_SHUTDOWN_AFTER - Duration::from_secs(1)),
        None
    );
    assert_eq!(starts(&ws.trace), 1);

    // 再次关闭所有关联文档并超过空闲时间后，服务器优雅退出且不报错误。
    assert!(crow.app(a).run_action(Action::CloseTab));
    let t1 = t0 + IDLE_SHUTDOWN_AFTER;
    assert_eq!(
        crow.app(a).link.shared.lsp.borrow_mut().stop_idle(t1),
        Some(t1 + IDLE_SHUTDOWN_AFTER)
    );
    assert_eq!(
        crow.app(a)
            .link
            .shared
            .lsp
            .borrow_mut()
            .stop_idle(t1 + IDLE_SHUTDOWN_AFTER),
        None
    );
    wait(&mut crow, |crow| !crow.lsp_running_for_test());
    assert!(methods(&ws.trace).iter().any(|method| method == "shutdown"));
    assert!(
        crow.app(a)
            .notices
            .cards()
            .iter()
            .all(|n| n.kind != crate::app::NoticeKind::Error)
    );

    // 再次打开关联文件时按需自动重启并恢复诊断。
    crow.app(a).open_path(&first);
    let id = crow.app(a).editor.active().unwrap().id;
    crow.app(a).probe_lsp(id, false);
    wait(&mut crow, |crow| {
        starts(&ws.trace) == 2 && diagnosed(crow.app(a))
    });

    // 关闭目录（或在同一窗口切换目录）时，无其他窗口使用的语言服务器立即停止，不等空闲超时。
    assert!(crow.app(a).run_action(Action::CloseTab));
    crow.app(a).close_folder_now();
    crow.app(b).close_folder_now();
    wait(&mut crow, |crow| !crow.lsp_running_for_test());
    finish(crow, ws);
}
