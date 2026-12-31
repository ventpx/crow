//! 日常交互的跨平台回归测试，不启动真实终端或修改用户项目。
use super::*;
use crate::app::terminal::TermTab;

#[test]
fn new_tab_inherits_cwd_and_explicit_folder_wins() {
    let mut app = blank_app(true);
    let mut tab = TermTab::new(1, app.terminal_size());
    tab.cwd = b"project/src".to_vec();
    app.terminal.tabs.push(tab);
    app.set_focus(Focus::Terminal);
    app.new_terminal_tab();
    assert_eq!(app.terminal.want.last().unwrap(), b"project/src");
    app.new_terminal_tab_in(b"other".to_vec());
    assert_eq!(app.terminal.want.last().unwrap(), b"other");
}

#[test]
fn quick_switch_does_not_flash_and_holding_reveals() {
    let mut app = blank_app(true);
    app.new_file();
    app.switch_tab(true);
    assert!(app.tab_switch.list.is_none());
    app.new_file();
    let active = app.editor.active().unwrap().id;
    app.pointer.modifiers = winit::keyboard::ModifiersState::CONTROL;
    app.switch_tab(true);
    assert!(app.tab_switch.list.as_ref().unwrap().reveal_at.is_some());
    app.pointer.modifiers = Default::default();
    app.tab_switch_modifiers();
    assert_ne!(app.editor.active().unwrap().id, active);
    app.pointer.modifiers = winit::keyboard::ModifiersState::CONTROL;
    app.switch_tab(true);
    let due = app.tab_switch.list.as_ref().unwrap().reveal_at.unwrap();
    assert!(app.tab_switch_tick(due).is_none());
    assert!(app.tab_switch.list.as_ref().unwrap().reveal_at.is_none());
    app.close_tab_switch();
    assert_ne!(app.editor.active().unwrap().id, active);
}

#[test]
fn replacing_preserves_directory_and_filters() {
    let dir = sample_folder("replace-preserve-dir");
    let mut app = app_with(&dir, true);
    app.open_search_dialog_in_dir(dir.join("src"));
    let d = &mut app.search_dialog;
    d.query.set_text("fn");
    d.mask_on = true;
    d.mask.set_text("*.rs");
    d.exclude.set_text("test.rs");
    d.case_sensitive = true;
    d.whole_word = true;
    app.search_dialog_changed(true);
    app.search_dialog.engine.wait();
    app.poll_search_dialog(Instant::now());
    let button = app.search_dialog_parts().replace;
    assert_eq!(
        app.search_dialog_part_at(button.x + 5., button.y + 5.),
        Some(crate::app::workspace::search_dialog::DialogPart::Replace)
    );
    shoot_if_asked(&mut app, "interaction-find");
    click(&mut app, (button.x + 5., button.y + 5.));
    assert!(!app.search_dialog.open);
    assert_eq!(app.focus, Focus::GlobalReplace);
    let g = &mut app.panels.global;
    assert_eq!(g.directory, Some(dir.join("src")));
    assert!(g.whole_word && g.case_sensitive && g.replace_open);
    assert_eq!(g.include.text(), "*.rs");
    assert_eq!(g.exclude.text(), "test.rs");
    g.engine.wait();
    assert!(g.engine.total() > 0);
    assert!(g.selected.is_some());
    assert!(
        g.engine
            .results
            .iter()
            .all(|r| r.path.starts_with(dir.join("src")))
    );
    app.open_search_dialog_from_panel();
    assert_eq!(app.search_dialog.dir, Some(dir.join("src")));
    assert_eq!(app.search_dialog.mask.text(), "*.rs");
}

#[test]
fn hidden_status_does_not_turn_success_into_a_notice() {
    let mut app = blank_app(false);
    app.config.status_bar = Some(false);
    app.routine_status("saved");
    assert!(app.notices.is_empty());
    app.flash("failed");
    assert_eq!(app.notices.text(), Some("failed"));
}

#[test]
fn folder_preference_keeps_boolean_compatibility_and_explicit_ask() {
    use crow_config::WorktreeOpen::*;
    assert_eq!(Config::default().open_folder_location(), NewWindow);
    for (value, expected) in [
        ("false", CurrentWindow),
        ("true", NewWindow),
        ("\"ask\"", Ask),
    ] {
        let json = format!(r#"{{"editor":{{"openFolderInNewWindow":{value}}}}}"#);
        let (config, problems) = Config::parse(&json);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(config.open_folder_location(), expected);
        assert_eq!(
            Config::parse(&config.to_json()).0.open_folder_location(),
            expected
        );
    }
}

#[test]
fn tree_move_and_trash_can_be_undone_in_place() {
    let dir = sample_folder("undo-tree-move");
    let mut app = app_with(&dir, false);
    let root = app.editor.root().unwrap().to_owned();
    let path = root.join("src/main.rs");
    let to = root.join("main.rs");
    let data = std::fs::read(&path).unwrap();
    app.open_path(&path);
    app.drop_entries(vec![path.clone()], root.clone(), false);
    assert!(to.exists() && !path.exists());
    assert_eq!(app.editor.active().unwrap().path.as_ref(), Some(&to));
    app.run_notice_action(app.notices.top().unwrap().id);
    assert!(path.exists() && !to.exists());
    assert_eq!(app.editor.active().unwrap().path.as_ref(), Some(&path));
    app.trash = |p| std::fs::rename(p, p.with_extension("trashed"));
    app.ask_delete_all(vec![path.clone()], false);
    assert!(!path.exists());
    assert!(
        app.notices
            .history()
            .iter()
            .all(|n| !matches!(n.action, Some(NoticeAction::UndoFile(_))))
    );
    app.run_notice_action(app.notices.top().unwrap().id);
    assert_eq!(std::fs::read(&path).unwrap(), data);
    app.open_path(&path);
    app.run(crow_editor::Command::Insert("dirty".into()));
    assert!(!app.reversible_path(&path, None));
    assert!(!app.reversible_path(&root, None));
}

#[test]
fn closing_collects_tasks_and_cancel_preserves_work() {
    let mut app = blank_app(true);
    app.new_file();
    app.run(crow_editor::Command::Insert("pending".into()));
    for (id, name) in [(1, "cargo test"), (2, "pnpm dev"), (3, "bash")] {
        let mut tab = TermTab::new(id, app.terminal_size());
        tab.process = name.to_owned();
        app.terminal.tabs.push(tab);
    }
    let mut pane = TermTab::new(4, app.terminal_size());
    pane.process = "vite".into();
    app.terminal.tabs[0].insert_pane(pane, None);
    app.request_quit();
    let (_, tasks) = app.closing.tasks.as_ref().unwrap();
    assert_eq!(tasks.len(), 3);
    let detail = App::terminal_task_summary(tasks);
    assert!(
        detail.contains("cargo test") && detail.contains("pnpm dev") && detail.contains("vite")
    );
    assert!(app.closing.prompt.is_some());
    app.answer_save_prompt(SaveChoice::Cancel);
    assert!(!app.closing.quit_requested && app.closing.tasks.is_none());
    assert!(app.editor.active().unwrap().is_dirty());
    assert_eq!(app.terminal.tabs.len(), 3);
    app.close_terminal_panes(&[(1, Some("changed".into())), (2, Some("pnpm dev".into()))]);
    assert_eq!(app.terminal.tabs.len(), 3);
    app.config.terminal_confirm_close = Some(false);
    assert!(app.terminal_tasks(&CloseRequest::Quit).is_empty());
    app.close_other_terminal_tabs(1);
    assert_eq!(app.terminal.tabs.len(), 1);
    assert_eq!(app.terminal.tabs[0].pane_count(), 2);
}

#[test]
fn advanced_settings_are_searchable_and_enter_never_toggles_a_switch() {
    let mut app = blank_app(false);
    app.frame.renderer = Some(offscreen(&app, (860.0, 620.0), SCALE));
    app.relayout();
    app.open_settings();
    app.settings_show_page(SettingsPage::Files);
    app.settings_scroll_by(-10000.0);
    let layout = app.settings_layout();
    assert!(layout.row(Setting::CopyRelativePathSeparator).is_none());
    let row = layout.advanced.unwrap();
    let at = (row.x + 10.0, row.y + row.h * 0.5);
    assert_eq!(
        app.settings_part_at(at.0, at.1),
        Some(SettingsPart::Advanced)
    );
    click(&mut app, at);
    assert!(
        app.settings_layout()
            .row(Setting::CopyRelativePathSeparator)
            .is_some()
    );
    shoot_if_asked(&mut app, "interaction-advanced");
    app.settings.listed.advanced = None;
    app.focus_settings_search();
    app.settings
        .search
        .set_text("tree.copyRelativePathSeparator");
    app.settings_search_changed();
    assert!(
        app.settings_layout()
            .row(Setting::CopyRelativePathSeparator)
            .is_some()
    );
    let before = app.config.clone();
    app.settings.search.set_text("tree.confirmDragAndDrop");
    app.settings_search_changed();
    app.settings_enter_results(true);
    assert_eq!(app.config, before);
    assert_eq!(app.settings.selected, Setting::ConfirmDragAndDrop);
    app.focus_settings_search();
    app.settings.search.set_text("ui.font");
    app.settings_search_changed();
    app.settings_enter_results(false);
    assert!(app.settings.editing.is_none());
    app.focus_settings_search();
    app.settings.search.set_text("editor.openFolderInNewWindow");
    app.settings_search_changed();
    app.settings_enter_results(true);
    assert!(
        menu_commands(&app)
            .iter()
            .any(|(cmd, _)| matches!(cmd, MenuCommand::OpenFolderIn(_)))
    );
    assert_eq!(app.config, before);
}

#[test]
fn python_skip_is_scoped_persistent_and_never_trusts_a_repository() {
    let path = Path::new("sample/.venv");
    let mut state = crow_config::State::default();
    state.skip_python(path, true);
    let mut restored = crow_config::State::parse(&state.to_json());
    assert!(restored.skips_python(path));
    assert!(!restored.skips_python(Path::new("other/.venv")));
    assert_eq!(restored.trusted_repo(path), None);
    restored.skip_python(path, false);
    assert!(!restored.skips_python(path));
}

#[test]
fn replace_preview_and_stale_confirmation_do_not_write() {
    let dir = sample_folder("replace-confirm-stale");
    let mut app = app_with(&dir, true);
    app.show_global_search(true, Some("fn".into()));
    let g = &mut app.panels.global;
    g.engine.wait();
    g.replace.set_text("new");
    let (total, version) = (g.engine.total(), g.engine.version());
    assert!(total > 0);
    let detail = g.replace_preview_detail();
    for file in g.engine.results.iter().take(4) {
        assert!(detail.contains(&file.relative), "{detail}");
    }
    assert!(detail.contains("「fn」 → 「new」"), "{detail}");
    app.replace_all_confirmed(total, version, "old");
    app.replace_all_confirmed(total, version.wrapping_add(1), "new");
    assert_eq!(app.panels.global.engine.total(), total);
}

#[test]
fn current_file_replace_stays_in_the_original_document() {
    use crate::app::workspace::search_dialog::SearchScope;
    let dir = sample_folder("replace-current");
    let mut app = app_with(&dir.join("short.rs"), true);
    let original = app.editor.active().unwrap().id;
    app.open_search_dialog();
    app.search_dialog.scope = SearchScope::File;
    app.search_dialog.file_doc = Some(original);
    app.search_dialog.query.set_text("main");
    app.search_dialog.regex = true;
    app.replace_in_files();
    assert_eq!(app.editor.active().unwrap().id, original);
    assert_eq!(app.focus, Focus::Replace);
    assert!(app.bars.search.regex);
    assert_eq!(app.bars.search.query, "main");
    assert!(!app.panels.global.replace_open);
}
