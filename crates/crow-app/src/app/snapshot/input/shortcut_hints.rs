//! 长按主修饰键的计时、按键优先级、卡片命中和推荐绑定。

use super::*;
use crate::app::input::shortcut_hints::{PRIMARY, PRIMARY_KEY};
use crate::keymap::{self, Action, Custom, Preset};
use crow_i18n::t;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase};
use winit::keyboard::{Key, ModifiersState, NamedKey};

fn hold_primary(app: &mut App) {
    app.modifiers_changed(PRIMARY);
    let due = app.shortcut_hint_tick(Instant::now()).unwrap();
    assert!(app.shortcut_hint_rows().is_empty());
    assert_eq!(app.shortcut_hint_tick(due), None);
}

#[test]
fn releasing_primary_or_using_a_chord_cancels_the_hold() {
    let mut app = blank_app(false);
    let modifier = PRIMARY;
    let up = ModifiersState::empty();
    app.modifiers_changed(modifier);
    let due = app.shortcut_hint_tick(Instant::now()).unwrap();
    app.modifiers_changed(up);
    app.shortcut_hint_tick(due);
    assert!(app.shortcut_hint_rows().is_empty());

    app.modifiers_changed(modifier);
    app.track_tap(&Key::Character("x".into()), ElementState::Pressed, false);
    assert_eq!(app.shortcut_hint_tick(Instant::now()), None);
    app.modifiers_changed(modifier | ModifiersState::SHIFT);
    app.modifiers_changed(modifier);
    assert_eq!(app.shortcut_hint_tick(Instant::now()), None);
    app.modifiers_changed(up);
    hold_primary(&mut app);
    assert!(!app.shortcut_hint_rows().is_empty());
    app.focus_changed(false);
    assert!(app.shortcut_hint_rows().is_empty());
}

#[test]
fn a_long_hold_does_not_count_towards_a_double_modifier_binding() {
    let mut app = blank_app(false);
    let mut custom = Custom::default();
    custom.set(
        Action::NewFile,
        vec![
            keymap::parse_spec(if cfg!(target_os = "macos") {
                "cmd cmd"
            } else {
                "ctrl ctrl"
            })
            .unwrap(),
        ],
    );
    keymap::install(Preset::VsCode, &custom);
    let modifier = Key::Named(PRIMARY_KEY);
    app.track_tap(&modifier, ElementState::Pressed, false);
    hold_primary(&mut app);
    app.modifiers_changed(ModifiersState::empty());
    app.track_tap(&modifier, ElementState::Released, false);
    for expected in [0, 1] {
        app.track_tap(&modifier, ElementState::Pressed, false);
        app.track_tap(&modifier, ElementState::Released, false);
        assert_eq!(app.editor.documents.len(), expected);
    }
}

#[test]
fn suggestions_follow_the_selection_custom_bindings_and_focus() {
    let dir = sample_folder("shortcut-hints");
    for i in 0..32 {
        std::fs::write(dir.join(format!("chapter-{i:02}.md")), "").unwrap();
    }
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        let mut app = app_with(&dir.join("short.rs"), dark);
        let mut custom = Custom::default();
        let keys = keymap::parse_spec("ctrl+k ctrl+y").unwrap();
        custom.set(Action::Copy, vec![keys]);
        custom.set(Action::Find, vec![]);
        keymap::install(Preset::VsCode, &custom);
        app.select(0, 2);
        hold_primary(&mut app);
        let rows = app.shortcut_hint_rows();
        assert_eq!(rows[0].action, Action::Copy);
        assert_eq!((rows[0].first, rows[0].second), keys);
        assert!(rows.iter().all(|r| r.action != Action::Find));
        assert_eq!(app.focus, Focus::Editor);
        shoot_if_asked(&mut app, &format!("shortcut-hints-{theme}"));
        // 同一张卡片内的留白应透出侧栏底色，避免用不透明的菜单边框填满整张卡。
        let sample = (20.0, app.layout.status.y - 10.0);
        let level = |app: &App| pixel(app, sample) & 255;
        let palette = app.palette.clone();
        Arc::make_mut(&mut app.palette).sidebar_bg = Color::hex(0x000000);
        paint(&mut app);
        let black = level(&app);
        Arc::make_mut(&mut app.palette).sidebar_bg = Color::hex(0xffffff);
        paint(&mut app);
        let contrast = level(&app).saturating_sub(black);
        assert!(
            (10..140).contains(&contrast),
            "transparent card: {contrast}"
        );
        app.palette = palette;
        app.modifiers_changed(ModifiersState::empty());
        assert!(app.shortcut_hint_rows().is_empty());
        app.focus = Focus::Terminal;
        app.config.terminal_enabled = Some(true);
        hold_primary(&mut app);
        assert_eq!(app.shortcut_hint_rows()[0].action, Action::FindInTerminal);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn paste_is_only_intercepted_after_the_card_has_been_drawn() {
    let mut app = blank_app(false);
    let v = Key::Character("v".into());
    let down = ElementState::Pressed;
    let up = ElementState::Released;
    app.modifiers_changed(ModifiersState::ALT);
    assert!(app.shortcut_hint_tick(Instant::now()).is_none());
    app.modifiers_changed(ModifiersState::empty());
    app.modifiers_changed(PRIMARY);
    let due = app.shortcut_hint_tick(Instant::now()).unwrap();
    assert!(!app.shortcut_hint_key("v", &v, down, false));
    app.track_tap(&v, down, false);
    app.shortcut_hint_tick(due);
    assert!(app.shortcut_hint_layout().is_none());
    app.modifiers_changed(ModifiersState::empty());
    hold_primary(&mut app);
    assert!(!app.shortcut_hint_key("v", &v, down, false));
    paint(&mut app);
    assert!(app.shortcut_hint_key("v", &v, down, false));
    assert!(app.vim_reference().unwrap().group.is_none());
    assert!(app.shortcut_hint_key("v", &v, down, true));
    app.modifiers_changed(ModifiersState::empty());
    assert!(app.shortcut_hint_layout().is_none());
    assert!(app.shortcut_hint_key("v", &v, down, true));
    assert!(app.shortcut_hint_key("v", &v, up, false));
    assert!(!app.shortcut_hint_key("v", &v, down, false));
}

#[test]
fn clicking_browses_groups_and_scrolls_without_editing_or_zooming() {
    let dir = sample_folder("vim-shortcut-guide");
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        let mut app = app_with(&dir.join("short.rs"), dark);
        let before = app.editor.active().unwrap().selection;
        hold_primary(&mut app);
        paint(&mut app);
        let mut layout = app.shortcut_hint_layout().unwrap();
        let click = |app: &mut App, rect: Rect| {
            app.on_mouse_move(rect.x + 8.0, rect.y + rect.h * 0.5);
            assert_eq!(app.pointer.cursor_icon, CursorIcon::Pointer);
            app.on_mouse_down(MouseButton::Left);
            app.on_mouse_up(MouseButton::Left);
        };
        click(&mut app, layout.footer);
        shoot_if_asked(&mut app, &format!("vim-shortcut-groups-{theme}"));
        let v = app.vim_reference().unwrap();
        assert!(v.sections.iter().all(|s| !s.entries.is_empty()));
        let has = |key: &str| {
            v.sections
                .iter()
                .any(|s| s.entries.iter().any(|e| e.keys == key))
        };
        for keys in ["i", "Esc", "dd", "yy", "gg", "gUU / gUgU", "iw", "Ctrl+w h"] {
            assert!(has(keys), "{keys}");
        }
        assert!(!has("Q") && !has("zd"));
        assert!(has("@@") && has("Ctrl+["));
        layout = app.shortcut_hint_layout().unwrap();
        click(&mut app, layout.row(0, 0.0));
        shoot_if_asked(&mut app, &format!("vim-shortcut-input-{theme}"));
        assert_eq!(app.vim_reference().unwrap().group, Some(0));
        layout = app.shortcut_hint_layout().unwrap();
        app.on_mouse_move(layout.body.x + 5.0, layout.body.y + 8.0);
        let font = app.fonts.ui;
        app.on_wheel_event(MouseScrollDelta::LineDelta(0.0, -2.0), TouchPhase::Moved);
        assert!(
            app.vim_reference()
                .unwrap()
                .offset(layout.row_h, layout.body.h)
                > 0.0
        );
        assert_eq!(app.fonts.ui, font);
        click(&mut app, layout.footer);
        assert!(app.vim_reference().unwrap().group.is_none());
        assert!(app.shortcut_hint_key(
            "",
            &Key::Named(NamedKey::ArrowDown),
            ElementState::Pressed,
            false
        ));
        assert!(app.shortcut_hint_key(
            "",
            &Key::Named(NamedKey::Enter),
            ElementState::Pressed,
            false
        ));
        assert_eq!(app.vim_reference().unwrap().group, Some(1));
        assert_eq!(app.editor.active().unwrap().selection, before);
        assert_eq!(app.focus, Focus::Editor);
        app.modifiers_changed(ModifiersState::empty());
        assert!(app.vim_reference().is_none());
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn guide_expands_the_configured_leader_even_with_vim_disabled() {
    let mut app = blank_app(false);
    app.config.vim_leader = Some("<Space>".into());
    app.config.vim_keys.push(crow_config::VimMapping {
        mode: crow_config::VimMapMode::Normal,
        keys: "<Leader>f".into(),
        to: "gg".into(),
    });
    assert!(app.vim.is_none());
    hold_primary(&mut app);
    paint(&mut app);
    assert!(app.shortcut_hint_key(
        "v",
        &Key::Character("v".into()),
        ElementState::Pressed,
        false
    ));
    let reference = app.vim_reference().unwrap();
    let custom = reference
        .sections
        .iter()
        .find(|s| s.title == t!("vim-guide-group-custom"))
        .unwrap();
    assert!(custom.entries.iter().any(|e| e.keys == "Space f"
        && e.description == "gg"
        && e.modes == t!("vim-guide-ordinary")));
    assert!(app.vim.is_none());
}
