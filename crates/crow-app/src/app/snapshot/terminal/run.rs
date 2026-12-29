use super::*;
/// 最大化的调试面板盖住编辑器时，输入不得写入被盖住的文档。
#[test]
fn typing_in_a_maximized_debug_panel_leaves_the_document_alone() {
    let dir = sample_folder("debug-focus-safety");
    let main = dir.join("main.py");
    std::fs::write(&main, "a = 1\n").unwrap();
    let mut app = app_with(&main, false);
    app.config.terminal_enabled = Some(true);
    app.config.debug_enabled = Some(true);

    app.show_debug_tab();
    app.toggle_terminal_maximized();
    assert_eq!(app.focus, Focus::Debug);
    app.on_ime(winit::event::Ime::Commit("hidden".into()));
    let text = app.editor.active().unwrap().text();
    assert_eq!(text.rope().unwrap().to_string(), "a = 1\n");

    std::fs::remove_dir_all(dir).unwrap();
}
