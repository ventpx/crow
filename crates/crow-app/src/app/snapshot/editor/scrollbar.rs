//! 缩略图的测试：各窗格的字形跨帧复用。

use super::*;

#[test]
fn fast_scroll_respects_touchpad_gesture_and_multiplier() {
    use winit::event::TouchPhase;
    use winit::keyboard::ModifiersState;

    let dir = sample_folder("editor-fast-scroll");
    let path = dir.join("long.txt");
    std::fs::write(&path, "text\n".repeat(200)).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    let text = app.layout.text;
    app.pointer.mouse = (text.x + text.w / 2.0, text.y + text.h / 2.0);
    let line = -f64::from(app.fonts.line_height * SCALE);
    let delta = MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, line));
    app.on_wheel_event(delta, TouchPhase::Started);
    app.pointer.modifiers = ModifiersState::ALT;
    app.on_wheel_event(delta, TouchPhase::Moved);
    assert_eq!(app.editor.active().unwrap().scroll_line, 2.0);

    app.config.fast_scroll_multiplier = Some(7);
    app.on_wheel_event(delta, TouchPhase::Started);
    assert_eq!(app.editor.active().unwrap().scroll_line, 9.0);
    app.pointer.modifiers = ModifiersState::empty();
    app.on_wheel_event(delta, TouchPhase::Moved);
    assert_eq!(app.editor.active().unwrap().scroll_line, 10.0);

    app.config.fast_scroll_multiplier = Some(1);
    app.pointer.modifiers = ModifiersState::ALT;
    app.on_wheel_event(delta, TouchPhase::Started);
    assert_eq!(app.editor.active().unwrap().scroll_line, 11.0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn split_minimaps_reuse_rows_when_either_pane_scrolls() {
    let dir = sample_folder("minimap-split");
    let left = dir.join("left.txt");
    let small = dir.join("small.rs");
    std::fs::write(&left, "left pane\n".repeat(2000)).unwrap();
    std::fs::write(&small, "fn right() {}\n".repeat(2000)).unwrap();
    let mut app = app_with(&left, false);
    app.config.word_wrap = Some(false);
    app.settings_toggle(Setting::Minimap);
    app.run_action(crow_keymap::Action::SplitDown);
    app.open_path(&small);
    paint(&mut app);

    let [top, bottom] = app.editor.panes.tree.panes()[..] else {
        panic!("应存在两个窗格");
    };
    let prepared = |app: &App, pane| app.caches.minimap.borrow().prepared_rows(pane).unwrap();
    let (top_rows, bottom_rows) = (prepared(&app, top), prepared(&app, bottom));
    assert!(top_rows > 100 && bottom_rows > 100);

    app.editor.active_mut().unwrap().scroll_line += 4.0;
    paint(&mut app);
    assert_eq!(prepared(&app, top), top_rows);
    assert!((bottom_rows + 1..=bottom_rows + 5).contains(&prepared(&app, bottom)));
    let bottom_rows = prepared(&app, bottom);

    app.focus_pane(top);
    app.editor.active_mut().unwrap().scroll_line += 4.0;
    paint(&mut app);
    assert!((top_rows + 1..=top_rows + 5).contains(&prepared(&app, top)));
    assert_eq!(prepared(&app, bottom), bottom_rows);
    std::fs::remove_dir_all(&dir).unwrap();
}
