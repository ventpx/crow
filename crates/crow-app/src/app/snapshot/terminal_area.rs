//! 编辑器终端：移动时保留会话，复用文件标签的拖放和窗格，并可移回面板。

use super::*;
use crate::app::terminal::TermTab;
use crate::app::workspace::panes::TabDrop;
use crow_editor::panes::Axis;
use crow_pty::protocol::Line;

#[cfg(windows)]
#[test]
fn terminal_image_paste_shortcuts() {
    use crate::app::terminal::local_paste::DIR;
    use crow_pty::protocol::Modes;

    let mut app = blank_app(false);
    app.config.terminal_enabled = Some(true);
    app.terminal.primary.open = true;
    app.relayout();
    let mut tab = TermTab::new(1, app.terminal_size());
    tab.process = "codex".into();
    tab.modes.set(Modes::BRACKETED_PASTE, true);
    app.terminal.tabs.push(tab);
    app.focus = Focus::Terminal;
    let png = crow_editor::paste::encode_png(1, 1, &[12, 34, 56, 255]).unwrap();
    app.clipboard.copied_image = Some(png.clone());
    for (cwd, distro) in [
        (r"D:\work", None),
        ("/D:/work", None),
        (r"\\wsl.localhost\Ubuntu\home\me", None),
        ("/home/me", Some("Ubuntu")),
    ] {
        let tab = app.terminal.tab_mut().unwrap();
        tab.cwd = cwd.as_bytes().to_vec();
        tab.wsl_distro = distro.map(String::from);
        for key in ["alt+v", "ctrl+v", "ctrl+shift+v"] {
            let cache = tempfile::tempdir().unwrap();
            let cache = cache.path().join(key);
            DIR.set(Some(cache.clone()));
            assert!(app.on_shortcut(crow_keymap::parse_spec(key).unwrap().0));
            DIR.set(None);
            let file = std::fs::read_dir(cache).unwrap().next().unwrap().unwrap();
            assert_eq!(std::fs::read(file.path()).unwrap(), png);
        }
    }
}

#[cfg(windows)]
#[test]
fn alt_v_image_paste_in_wsl_respects_terminal_and_clipboard() {
    use crate::app::terminal::local_paste::DIR;
    use crow_pty::protocol::Modes;
    let (mut app, dir, _) = terminal_app("alt-v-image");
    let key = crow_keymap::parse_spec("alt+v").unwrap().0;
    let target = crow_backend::Target::wsl("Ubuntu").unwrap();
    let tab = app.terminal.tab_mut().unwrap();
    tab.set_remote_target(Some(target));
    tab.modes.set(Modes::BRACKETED_PASTE, true);
    app.clipboard.copied = Some("text".into());
    assert!(!app.on_shortcut(key));
    let png = crow_editor::paste::encode_png(1, 1, &[12, 34, 56, 255]).unwrap();
    app.clipboard.copied_image = Some(png.clone());
    let cache = tempfile::tempdir().unwrap();
    DIR.set(Some(cache.path().to_owned()));
    app.terminal.tab_mut().unwrap().process = "vim".into();
    assert!(!app.on_shortcut(key));
    app.terminal.tab_mut().unwrap().process = "/home/me/.local/bin/claude".into();
    assert!(app.on_shortcut(key));
    app.terminal.tab_mut().unwrap().process.clear();
    assert!(app.on_shortcut(key));
    app.terminal
        .tab_mut()
        .unwrap()
        .set_remote_target(Some(crow_backend::Target::new("server").unwrap()));
    assert!(!app.on_shortcut(key));
    DIR.set(None);
    let mut files = std::fs::read_dir(cache.path()).unwrap();
    assert_eq!(
        std::fs::read(files.next().unwrap().unwrap().path()).unwrap(),
        png
    );
    assert_eq!(
        std::fs::read(files.next().unwrap().unwrap().path()).unwrap(),
        png
    );
    assert!(files.next().is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

fn terminal_app(name: &str) -> (App, PathBuf, DocumentId) {
    let dir = sample_folder(name);
    let mut app = app_with(&dir.join("short.rs"), false);
    let file = app.editor.active().unwrap().id;
    app.config.terminal_enabled = Some(true);
    app.terminal.primary.open = true;
    app.terminal.height = crate::app::terminal::DEFAULT_HEIGHT;
    app.relayout();
    let mut tab = TermTab::new(1, app.terminal_size());
    tab.name = "session".into();
    tab.rows[0] = Line {
        text: "retained output".into(),
        ..Line::default()
    };
    app.terminal.tabs.push(tab);
    app.focus = Focus::Terminal;
    paint(&mut app);
    (app, dir, file)
}

#[test]
fn terminal_split_shortcuts_work_with_shifted_symbols_and_cli_priority() {
    use crow_keymap::{Action, Lookup};
    use winit::keyboard::{Key, KeyCode, KeyLocation, ModifiersState, PhysicalKey};
    let (mut app, dir, _) = terminal_app("terminal-split-shortcuts");
    app.pointer.modifiers = ModifiersState::CONTROL | ModifiersState::SHIFT;
    for (physical, base, shifted, action) in [
        (KeyCode::Minus, "-", "_", Action::SplitTerminalDown),
        (KeyCode::Backslash, "\\", "|", Action::SplitTerminalRight),
    ] {
        let physical = PhysicalKey::Code(physical);
        for (key, text) in [
            (Key::Character(shifted.into()), base),
            (Key::Named(winit::keyboard::NamedKey::Process), ""),
        ] {
            let stroke = app
                .stroke_of(&key, text, physical, KeyLocation::Standard)
                .unwrap();
            for priority in [false, true] {
                app.config.terminal_application_priority = Some(priority);
                assert_eq!(app.lookup_shortcut(stroke, None), Lookup::Run(vec![action]));
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn terminal_resize_animation_retargets_without_jumping() {
    use std::time::Duration;
    use winit::keyboard::{Key, ModifiersState, NamedKey::*};

    let (mut app, dir, _) = terminal_app("terminal-resize-animation");
    let size = app.terminal_size();
    app.terminal.tabs[0].insert_pane(TermTab::new(2, size), Some(Axis::Row));
    app.terminal.tabs[0].insert_pane(TermTab::new(3, size), Some(Axis::Column));
    paint(&mut app);
    app.pointer.modifiers = ModifiersState::SHIFT;
    let width = app.terminal_content_card().w;
    assert!(app.terminal_resize_key(&Key::Named(Tab), false));
    assert!(app.terminal_resize_key(&Key::Named(ArrowLeft), false));
    let start = app.terminal.key_resize.as_ref().unwrap().last;
    for _ in 0..10 {
        assert!(app.terminal_resize_key(&Key::Named(ArrowLeft), true));
    }
    app.advance_terminal_resize(start + Duration::from_millis(120));
    assert_eq!(app.terminal_content_card().w, width + 1.0);
    for ms in (130..=640).step_by(10) {
        app.advance_terminal_resize(start + Duration::from_millis(ms));
    }
    let continued = app.terminal_content_card().w;
    assert_eq!(continued, width + 57.0);
    shoot_if_asked(&mut app, "terminal-resize-repeat");
    assert!(app.terminal_resize_key(&Key::Named(ArrowRight), false));
    assert_eq!(app.terminal_content_card().w, continued - 1.0);
    app.release_terminal_resize_key(&Key::Named(ArrowRight));
    app.advance_terminal_resize(start + Duration::from_secs(2));
    assert!(app.terminal.key_resize.is_none());
    assert_eq!(app.terminal_content_card().w, continued - 1.0);
    assert!(app.terminal_resize_key(&Key::Named(ArrowLeft), false));
    let start = app.terminal.key_resize.unwrap().last;
    for ms in (16..=640).step_by(16) {
        app.advance_terminal_resize(start + Duration::from_millis(ms));
    }
    assert_eq!(app.terminal_content_card().w, continued + 56.0);
    app.advance_terminal_resize(start + Duration::from_secs(2));
    assert_eq!(app.terminal_content_card().w, continued + 61.0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn shift_tab_arrows_resize_the_active_nested_terminal() {
    use winit::keyboard::{Key, ModifiersState, NamedKey::*};

    let (mut app, dir, _) = terminal_app("terminal-resize-keys");
    let size = app.terminal_size();
    app.terminal.tabs[0].insert_pane(TermTab::new(2, size), Some(Axis::Row));
    app.focus_terminal_pane(0);
    app.terminal.tabs[0].insert_pane(TermTab::new(3, size), Some(Axis::Column));
    app.relayout();
    #[cfg(unix)]
    let log = app.attach_recording_helper(&dir);
    let before = app.terminal_content_card();
    app.pointer.modifiers = ModifiersState::SHIFT;
    for (key, repeat) in [
        (Tab, false),
        (Tab, true),
        (ArrowUp, false),
        (ArrowRight, false),
        (ArrowRight, true),
    ] {
        assert!(app.terminal_resize_key(&Key::Named(key), repeat));
    }
    let after = app.terminal_content_card();
    assert_eq!(after.w, before.w + 1.0);
    assert_eq!(after.h, before.h + 1.0);
    assert_eq!(app.terminal.tab().unwrap().id, 3);
    assert!(app.terminal_resize_key(&Key::Named(ArrowDown), false));
    let start = app.terminal.key_resize.as_ref().unwrap().last;
    for frame in 1..=200 {
        app.advance_terminal_resize(start + std::time::Duration::from_millis(frame * 16));
    }
    assert!(app.terminal.key_resize.is_none());
    assert!((app.terminal_pane_geometry().bodies[1].h - 80.0).abs() <= 1.0);
    app.finish_terminal_resize();
    #[cfg(unix)]
    assert!(app.input_sent_to(&log, 3).is_empty());
    assert!(app.terminal_resize_key(&Key::Named(ArrowDown), true));
    assert!(!app.terminal_resize_key(&Key::Named(ArrowDown), false));
    assert!(!app.terminal_resize_key(&Key::Named(ArrowLeft), false));
    assert!(app.terminal_resize_key(&Key::Named(Tab), false));
    app.finish_terminal_resize();
    #[cfg(unix)]
    assert_eq!(app.input_sent_to(&log, 3), b"\x1b[Z");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn shift_tab_arrows_move_one_pixel_across_three_panes() {
    use winit::keyboard::{Key, ModifiersState, NamedKey::*};

    let (mut app, dir, _) = terminal_app("terminal-resize-pixels");
    let size = app.terminal_size();
    for id in [2, 3] {
        app.terminal.tabs[0].insert_pane(TermTab::new(id, size), Some(Axis::Row));
    }
    app.focus_terminal_pane(0);
    app.relayout();
    app.pointer.modifiers = ModifiersState::SHIFT;
    assert!(app.terminal_resize_key(&Key::Named(Tab), false));
    let before = app.terminal_pane_geometry().bodies;
    for (key, sign) in [(ArrowRight, 1.0), (ArrowLeft, -1.0)] {
        for _ in 0..60 {
            let old = app.terminal_pane_geometry().bodies;
            assert!(app.terminal_resize_key(&Key::Named(key), false));
            let new = app.terminal_pane_geometry().bodies;
            assert_eq!(new[0].w, old[0].w + sign);
            assert_eq!(new[2].x, before[2].x);
        }
    }
    assert_eq!(app.terminal_pane_geometry().bodies[0].w, before[0].w);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn shift_tab_arrows_resize_terminal_groups() {
    use winit::keyboard::{Key, ModifiersState, NamedKey::*};

    let (mut app, dir, _) = terminal_app("terminal-resize-groups");
    app.pointer.modifiers = ModifiersState::SHIFT;
    assert!(!app.terminal_resize_key(&Key::Named(Tab), false));
    app.terminal.tabs.push(TermTab::new(2, app.terminal_size()));
    app.terminal.active = 1;
    app.move_terminal_to_new_group();
    paint(&mut app);
    let width = app.terminal_content_card().w;
    assert!(app.terminal_resize_key(&Key::Named(Tab), false));
    assert!(app.terminal_resize_key(&Key::Named(ArrowLeft), false));
    assert_eq!(app.terminal_content_card().w, width + 1.0);
    assert!(app.terminal_resize_key(&Key::Named(ArrowRight), false));
    assert_eq!(app.terminal_content_card().w, width);
    app.set_focus(Focus::Editor);
    assert!(app.input.terminal_resize.is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn terminal_arrows_follow_nested_splits_without_wrapping() {
    let (mut app, dir, _) = terminal_app("terminal-directions");
    let left = app.terminal.tab().unwrap().id;
    let size = app.terminal_size();
    app.terminal.tabs[0].insert_pane(TermTab::new(98, size), Some(Axis::Row));
    app.terminal.tabs[0].insert_pane(TermTab::new(99, size), Some(Axis::Column));
    app.relayout();
    for (key, id) in [
        ("ctrl+shift+right", 99),
        ("ctrl+shift+up", 98),
        ("ctrl+shift+down", 99),
        ("ctrl+shift+left", left),
        ("ctrl+shift+left", left),
    ] {
        assert!(app.on_shortcut(crow_keymap::parse_spec(key).unwrap().0));
        assert_eq!(app.terminal.tab().unwrap().id, id, "{key}");
    }
    // 右边两格的高度可能因取整相差一个像素。
    assert!(app.on_shortcut(crow_keymap::parse_spec("ctrl+shift+right").unwrap().0));
    assert!(matches!(app.terminal.tab().unwrap().id, 98 | 99));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn terminal_arrows_cross_visible_groups() {
    let (mut app, dir, _) = terminal_app("terminal-group-directions");
    let size = app.terminal_size();
    app.terminal.tabs.push(TermTab::new(2, size));
    app.terminal.active = 1;
    app.move_terminal_to_new_group();
    paint(&mut app);
    for (key, id) in [("ctrl+shift+left", 1), ("ctrl+shift+right", 2)] {
        assert!(app.on_shortcut(crow_keymap::parse_spec(key).unwrap().0));
        assert_eq!(app.terminal.tab().unwrap().id, id);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(windows)]
#[test]
fn ctrl_wheel_text_zoom_is_opt_in() {
    use winit::keyboard::ModifiersState;
    let (mut app, dir, _) = terminal_app("ctrl-wheel-text");
    app.pointer.modifiers = ModifiersState::CONTROL;
    let wheel = MouseScrollDelta::LineDelta(0.0, 1.0);
    for on in [false, true] {
        if on {
            app.config.wheel_zoom = Some(true);
        }
        assert_eq!(app.switch_on(Setting::WheelZoom), on);
        for terminal in [true, false] {
            let card = if terminal {
                app.terminal_whole_card()
            } else {
                app.layout.editor
            };
            app.pointer.mouse = (card.x + card.w / 2.0, card.y + card.h / 2.0);
            let size = |app: &App| {
                if terminal {
                    app.config.terminal_size
                } else {
                    app.config.editor_size
                }
            };
            let before = size(&app);
            app.on_wheel_event(wheel, winit::event::TouchPhase::Started);
            assert_eq!(size(&app) != before, on, "terminal={terminal}");
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn fast_scroll_accelerates_terminal_history_and_cli_input() {
    use crow_pty::protocol::Modes;
    use winit::event::TouchPhase;
    use winit::keyboard::ModifiersState;

    let (mut app, dir, _) = terminal_app("terminal-fast-scroll");
    let card = app.terminal_whole_card();
    app.pointer.mouse = (card.x + card.w / 2.0, card.y + card.h / 2.0);
    app.terminal.tabs[0].history = (0, 1000);
    let notch = MouseScrollDelta::LineDelta(0.0, 1.0);
    app.on_wheel_event(notch, TouchPhase::Moved);
    assert_eq!(app.terminal.tabs[0].scroll_position().0, 3.0);
    app.pointer.modifiers = ModifiersState::ALT;
    app.on_wheel_event(notch, TouchPhase::Moved);
    assert_eq!(app.terminal.tabs[0].scroll_position().0, 27.0);

    let setting = Setting::FastScrollMultiplier;
    assert_eq!(app.setting_value(setting).0, "8×");
    app.settings_adjust(setting, false);
    assert_eq!(app.setting_value(setting).0, "7×");
    let line = f64::from(app.fonts.terminal_line_height * SCALE);
    let pixels = |y| MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, y));
    app.on_wheel_event(pixels(line), TouchPhase::Started);
    assert_eq!(app.terminal.tabs[0].scroll_position().0, 34.0);
    app.on_wheel_event(MouseScrollDelta::LineDelta(0.0, -0.25), TouchPhase::Started);
    assert_eq!(app.terminal.tabs[0].scroll_position().0, 28.75);
    app.config.fast_scroll_multiplier = Some(15);
    app.settings_adjust(setting, true);
    assert_eq!(app.setting_value(setting).0, "15×");

    // 程序接管滚轮时，触控板的小幅移动也按同一倍率累计。
    for (process, mode) in [
        ("codex", Modes::MOUSE_PRESS),
        ("agy", Modes::ALT_SCREEN),
        (
            "claude",
            Modes::ALT_SCREEN | Modes::MOUSE_PRESS | Modes::MOUSE_SGR,
        ),
    ] {
        app.terminal.tabs[0].process = process.into();
        app.terminal.tabs[0].modes.set(mode, true);
        app.config.fast_scroll_multiplier = Some(15);
        app.terminal.tabs[0].scroll_rest = 0.0;
        app.on_wheel_event(pixels(line / 32.0), TouchPhase::Started);
        assert_eq!(app.terminal.tabs[0].scroll_rest, 15.0 / 32.0);
        app.config.fast_scroll_multiplier = Some(1);
        app.terminal.tabs[0].scroll_rest = 0.0;
        app.on_wheel_event(pixels(line / 8.0), TouchPhase::Started);
        assert_eq!(app.terminal.tabs[0].scroll_rest, 0.125);
        app.terminal.tabs[0].modes.set(mode, false);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn split_strip_label_tracks_pane_order_count_and_focus() {
    let (mut app, dir, _) = terminal_app("terminal-split-label");
    let size = app.terminal_size();
    let tab = &mut app.terminal.tabs[0];
    tab.name = "api".into();
    assert_eq!(tab.strip_label(), "api");
    tab.insert_pane(TermTab::new(2, size), None);
    tab.name = "api".into();
    assert_eq!(tab.strip_label(), "api");
    tab.name = "web".into();
    assert_eq!(tab.strip_label(), "api · web");
    tab.rotate_pane(0);
    assert_eq!(tab.strip_label(), "api · web");
    tab.rotate_pane(1);
    tab.insert_pane(TermTab::new(3, size), None);
    tab.name = "Git".into();
    let title = tab.strip_label().into_owned();
    assert_eq!(title, crow_i18n::t!("terminal-tab-default-name"));
    shoot_if_asked(&mut app, "terminal-split-label");
    app.terminal.tabs[0].rotate_pane(0);
    assert_eq!(app.terminal.tabs[0].strip_label(), title);
    for id in 4..=5 {
        app.terminal.tabs[0].insert_pane(TermTab::new(id, size), None);
    }
    app.terminal.tabs[0].name = "shell".into();
    assert_eq!(app.terminal.tabs[0].strip_label(), title);
    shoot_if_asked(&mut app, "terminal-split-grid");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn terminal_map_previews_nested_panes_and_selects_by_id() {
    use crate::app::terminal::HeaderHit;
    let (mut app, dir, _) = terminal_app("terminal-map");
    let size = app.terminal_size();
    let tab = &mut app.terminal.tabs[0];
    tab.name = "Claude".into();
    tab.insert_pane(TermTab::new(2, size), Some(Axis::Row));
    tab.name = "Codex".into();
    tab.unseen = Some(true);
    tab.insert_pane(TermTab::new(3, size), Some(Axis::Column));
    tab.name = "Git".into();
    paint(&mut app);
    let header = app.hits.terminal_groups[0]
        .iter()
        .find(|(_, hit)| *hit == HeaderHit::Tab(0))
        .unwrap()
        .0;
    app.on_mouse_move(header.x + 14.0, header.y + 12.0);
    assert!(matches!(app.pointer.hover, Hover::TerminalMap(0, 0)));
    paint(&mut app);
    assert!(app.hits.terminal_map.is_none());
    app.overlays.tooltip.since =
        Some(std::time::Instant::now() - std::time::Duration::from_secs(1));
    shoot_if_asked(&mut app, "terminal-map");
    app.set_theme(winit::window::Theme::Dark);
    shoot_if_asked(&mut app, "terminal-map-dark");
    let (_, cells) = app.hits.terminal_map.as_ref().unwrap();
    assert_eq!(cells.len(), 3);
    let (left, top, bottom) = (cells[0].0, cells[1].0, cells[2].0);
    assert!(left.right() <= top.x && top.bottom() <= bottom.y && top.x == bottom.x);
    let point = (top.x + 10.0, top.y + 10.0);
    app.on_mouse_move(point.0, point.1);
    paint(&mut app);
    assert!(app.hits.terminal_map.is_some());
    click(&mut app, point);
    assert_eq!(app.terminal.tabs[0].id, 2);
    paint(&mut app);
    assert!(app.hits.terminal_map.is_none());
    app.config.terminal_vertical_tabs = Some(true);
    app.relayout();
    paint(&mut app);
    let row = app.hits.terminal_groups[0]
        .iter()
        .find(|(_, hit)| *hit == HeaderHit::Tab(0))
        .unwrap()
        .0;
    app.on_mouse_move(row.x + 14.0, row.y + row.h / 2.0);
    assert!(matches!(app.pointer.hover, Hover::TerminalMap(0, 0)));
    app.overlays.tooltip.since =
        Some(std::time::Instant::now() - std::time::Duration::from_secs(1));
    shoot_if_asked(&mut app, "terminal-map-vertical");
    assert!(app.hits.terminal_map.is_some());
    app.on_mouse_move(30.0, 30.0);
    paint(&mut app);
    assert!(app.hits.terminal_map.is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn split_terminal_titles_stay_in_place_without_reopening_the_tab() {
    use crate::app::terminal::HeaderHit;
    use std::time::Duration;

    let (mut app, dir, _) = terminal_app("terminal-split-title");
    let size = app.terminal_size();
    let mut wide = TermTab::new(2, size);
    wide.name = "feature/long-terminal-title".into();
    app.terminal.tabs[0].insert_pane(wide, Some(Axis::Row));
    let mut other = TermTab::new(3, size);
    other.name = "feature/other-long-terminal".into();
    app.terminal.tabs[0].insert_pane(other, Some(Axis::Column));
    app.terminal.tabs.push(TermTab::new(4, size));
    paint(&mut app);
    let wide_width = app.terminal.strip.sizes[0];
    app.focus_terminal_pane(0);
    paint(&mut app);
    let header = |app: &App, i| {
        app.hits.terminal_groups[0]
            .iter()
            .find(|(_, hit)| *hit == HeaderHit::Tab(i))
            .unwrap()
            .0
    };
    let original = header(&app, 0);
    let next = header(&app, 1);
    app.terminal.strip.frozen = Some(Duration::ZERO);
    let divider = app.terminal_pane_dividers()[0].line;
    click(&mut app, (divider.right() + 20.0, divider.y + 20.0));
    paint(&mut app);
    assert_eq!(app.terminal.tabs[0].id, 2);
    assert_eq!(header(&app, 0), original);
    assert_eq!(header(&app, 1), next);
    assert_eq!(app.terminal.strip.grow(2), 1.0);

    app.terminal.strip.frozen = Some(Duration::from_millis(40));
    app.cycle_terminal_pane(true);
    paint(&mut app);
    assert_eq!(app.terminal.tabs[0].id, 3);
    let middle = header(&app, 0);
    assert_eq!(middle.x, original.x);
    assert_eq!(original, middle);
    assert_eq!(wide_width, middle.w);
    let (old, changed, t) = app.terminal.strip.pane_transition(3).unwrap();
    assert_eq!(old, 2);
    assert!(!changed && t > 0.0 && t < 1.0);
    assert_eq!(
        header(&app, 1).x - middle.right(),
        next.x - original.right()
    );
    app.terminal.strip.frozen = Some(Duration::ZERO);
    app.focus_terminal_pane(0);
    paint(&mut app);
    assert_eq!(header(&app, 0), middle);
    app.terminal.strip.frozen = Some(Duration::from_millis(200));
    app.focus_terminal_pane(2);
    paint(&mut app);
    assert_eq!(header(&app, 0).w, wide_width);
    app.terminal.strip.frozen = None;
    app.focus_terminal_pane(0);
    paint(&mut app);
    assert_eq!(header(&app, 0), original);
    app.terminal.strip.frozen = Some(Duration::ZERO);
    app.terminal.tabs.push(TermTab::new(5, size));
    paint(&mut app);
    assert_eq!(app.terminal.strip.grow(5), 0.0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn terminal_dividers_follow_focus_and_appearance_switch() {
    let (mut app, dir, _) = terminal_app("terminal-split-focus");
    app.window.focused = true;
    let size = app.terminal_size();
    app.terminal.tabs[0].insert_pane(TermTab::new(2, size), Some(Axis::Row));
    app.terminal.tabs[0].insert_pane(TermTab::new(3, size), Some(Axis::Column));
    let dividers = app.terminal_pane_dividers();
    let vertical = dividers[0].line;
    let horizontal = dividers[1].line;
    let upper = (vertical.x, vertical.y + 20.0);
    let lower = (vertical.x, vertical.bottom() - 20.0);
    let middle = (horizontal.x + 20.0, horizontal.y);
    let blue = |app: &App, point| near(pixel(app, point), Color::hex(0x58A6FF));
    paint(&mut app);
    assert!(!blue(&app, upper));
    assert!(!blue(&app, lower));
    assert!(!blue(&app, middle));
    let focused = crate::app::terminal::pane_card(app.terminal_pane_geometry().bodies[2]);
    let edge = (focused.x + 0.5, focused.y + 20.0);
    let lit = pixel(&app, edge);
    let whole = app.terminal_whole_card();
    let corner = (whole.x + 3.0, vertical.y - 3.0);
    assert!(near(pixel(&app, corner), app.palette.frame_bg));
    app.settings_toggle(Setting::TerminalSplitHighlight);
    paint(&mut app);
    assert_ne!(pixel(&app, edge), lit);
    app.settings_toggle(Setting::TerminalSplitHighlight);
    app.settings_toggle(Setting::TerminalSplitCards);
    shoot_if_asked(&mut app, "terminal-minimal");
    assert!(!near(pixel(&app, corner), app.palette.frame_bg));
    assert!(!blue(&app, upper));
    assert!(blue(&app, lower));
    assert!(blue(&app, middle));
    assert!(!blue(&app, (vertical.right() + 1.0, lower.1)));

    click(&mut app, (upper.0 + 20.0, upper.1));
    paint(&mut app);
    assert!(blue(&app, upper));
    assert!(!blue(&app, lower));
    app.settings_toggle(Setting::TerminalSplitHighlight);
    paint(&mut app);
    assert!(!blue(&app, upper));
    assert!(!blue(&app, middle));
    app.settings_toggle(Setting::TerminalSplitHighlight);
    app.window.focused = false;
    paint(&mut app);
    assert!(!blue(&app, upper));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn terminal_editor_alt_drag_moves_a_single_live_session_instead_of_duplicating_it() {
    let (mut app, dir, file) = terminal_app("terminal-editor-alt");
    app.move_terminal_to_editor();
    paint(&mut app);
    let terminal = app.editor.active().unwrap().id;
    let source = app.editor.panes.focused;
    app.pointer.modifiers = winit::keyboard::ModifiersState::ALT;
    app.drop_tabs(
        &[terminal],
        terminal,
        TabDrop::Split {
            pane: source,
            axis: Axis::Row,
            before: false,
        },
        true,
    );
    paint(&mut app);
    assert_eq!(
        app.editor
            .tabs()
            .iter()
            .map(|doc| doc.id)
            .collect::<Vec<_>>(),
        [terminal]
    );
    let other = app
        .editor
        .panes
        .others
        .iter()
        .find(|pane| pane.id == source)
        .unwrap();
    assert_eq!(other.tabs, [file]);
    assert_eq!(
        app.terminal
            .all_tabs()
            .map(|tab| tab.id)
            .collect::<Vec<_>>(),
        [1]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn renaming_a_split_terminal_survives_repainting_the_other_pane() {
    let (mut app, dir, _) = terminal_app("terminal-editor-rename");
    app.terminal.tabs.push(TermTab::new(2, app.terminal_size()));
    app.move_terminal_to_editor();
    let left = app.editor.active().unwrap().id;
    app.move_terminal_tab_to_editor(
        2,
        TabDrop::Split {
            pane: app.editor.panes.focused,
            axis: Axis::Row,
            before: false,
        },
    );
    let right = app.editor.active().unwrap().id;
    paint(&mut app);
    let tab = app.hits.tabs[0].tab;
    right_click(&mut app, (tab.x + tab.w / 2.0, tab.y + tab.h / 2.0));
    app.run_menu_command(MenuCommand::RenameTerminal);
    paint(&mut app);
    app.on_ime(winit::event::Ime::Commit("server".into()));
    app.finish_terminal_rename(true);
    let titles = [left, right].map(|id| app.editor.document(id).unwrap().title.as_deref());
    assert_eq!(titles, [Some("session"), Some("server")]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn terminal_editor_move_keeps_output_scrollback_and_split_layout() {
    let (mut app, dir, file) = terminal_app("terminal-editor-move");
    let size = app.terminal_size();
    app.terminal.tabs[0].insert_pane(TermTab::new(2, size), None);
    let card = app.terminal_whole_card();
    app.drag_terminal_split(0, (card.x + card.w / 4.0, card.y));
    let first = &mut app.terminal.tabs[0].split.as_mut().unwrap().others[0];
    first.history = (0, 100);
    first.scroll = 3;
    first.scroll_frac = 0.25;
    first.cwd = b"/retained/cwd".to_vec();
    let pane_fraction = |app: &App| app.terminal_content_card().w / app.terminal_whole_card().w;
    let fraction = pane_fraction(&app);
    assert!((fraction - 0.75).abs() < 0.01);

    app.move_terminal_to_editor();
    paint(&mut app);
    let document = app.editor.active().unwrap();
    assert!(document.terminal && !document.shows_text() && !document.edits_text());
    let document = document.id;
    assert!(!app.terminal.primary.open);
    assert_eq!(app.terminal.editor_document(), Some(document));
    assert_eq!(app.terminal.groups.len(), 1);
    assert!((pane_fraction(&app) - fraction).abs() < 0.01);
    let retained = app
        .terminal
        .tab()
        .unwrap()
        .panes()
        .find(|tab| tab.id == 1)
        .unwrap();
    assert_eq!(retained.rows[0].text, "retained output");
    assert_eq!(
        (retained.history, retained.scroll, retained.scroll_frac),
        ((0, 100), 3, 0.25)
    );
    assert_eq!(retained.cwd, b"/retained/cwd");
    assert_eq!(app.terminal_view().y, app.layout.editor.y + 6.5);

    app.move_editor_terminal_to_panel(document);
    paint(&mut app);
    assert!(app.editor.document(document).is_none());
    assert_eq!(app.editor.active().unwrap().id, file);
    assert!(app.terminal.primary.open);
    assert_eq!(app.terminal.editor_document(), None);
    assert!((pane_fraction(&app) - fraction).abs() < 0.01);
    let retained = app
        .terminal
        .tab()
        .unwrap()
        .panes()
        .find(|tab| tab.id == 1)
        .unwrap();
    assert_eq!(retained.rows[0].text, "retained output");
    assert_eq!(
        (retained.history, retained.scroll, retained.scroll_frac),
        ((0, 100), 3, 0.25)
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn alt_drag_swaps_diagonal_terminal_panes_without_changing_splits() {
    let (mut app, dir, _) = terminal_app("terminal-swap-diagonal");
    app.palette = std::sync::Arc::clone(&app.appearance.themes.list(true)[0].palette);
    app.terminal.height = 512.0;
    app.relayout();
    let size = app.terminal_size();
    app.terminal.tabs[0].insert_pane(TermTab::new(2, size), Some(Axis::Row));
    app.terminal.tabs[0].insert_pane(TermTab::new(4, size), Some(Axis::Column));
    app.focus_terminal_pane(0);
    app.terminal.tabs[0].insert_pane(TermTab::new(3, size), Some(Axis::Column));
    app.relayout();
    app.terminal.tabs[0].name = "Build".into();
    for (row, text) in app.terminal.tabs[0].rows.iter_mut().zip([
        "$ cargo test --locked",
        "   Compiling crow-app",
        "   Running tests",
        "test terminal_panes ... ok",
        "test git_review ... ok",
        "test drag_preview ... ok",
        "",
        "test result: ok. 3 passed",
        "$ ",
    ]) {
        row.text = text.into();
    }
    app.focus_terminal_pane(2);
    app.terminal.tabs[0].name = "Server".into();
    for (row, text) in app.terminal.tabs[0].rows.iter_mut().zip([
        "$ cargo run --bin server",
        "   Finished dev profile",
        "   Listening on localhost:8080",
        "",
        "GET /health  200 OK",
        "GET /api/status  200 OK",
    ]) {
        row.text = text.into();
    }
    app.focus_terminal_pane(0);
    paint(&mut app);
    let order = |app: &App| {
        app.terminal
            .tab()
            .unwrap()
            .split_order()
            .iter()
            .map(|t| t.id)
            .collect::<Vec<_>>()
    };
    let bodies = app.terminal_pane_geometry().bodies;
    assert_eq!(order(&app), [1, 3, 2, 4]);
    shoot_if_asked(&mut app, "terminal-cards");
    let dark = app.palette.clone();
    app.palette = std::sync::Arc::clone(&app.appearance.themes.list(false)[0].palette);
    shoot_if_asked(&mut app, "terminal-cards-light");
    app.palette = dark;
    let press = |app: &mut App, i: usize| {
        app.pointer.modifiers = winit::keyboard::ModifiersState::ALT;
        app.on_mouse_move(bodies[i].x + 30.0, bodies[i].y + 25.0);
        app.on_mouse_down(MouseButton::Left);
    };
    press(&mut app, 1);
    app.on_mouse_move(bodies[2].x + 30.0, bodies[2].y + 25.0);
    assert!(matches!(
        app.pointer.drag,
        crate::app::Drag::TerminalSwap {
            target: Some((_, 2)),
            ..
        }
    ));
    app.terminal.swap.as_mut().unwrap().hover = Some(crate::app::animation::Clock::stopped(
        std::time::Duration::from_millis(155),
        std::time::Duration::from_millis(77),
    ));
    shoot_if_asked(&mut app, "terminal-swap-hover");
    assert_eq!(order(&app), [1, 3, 2, 4]);
    app.terminal.swap.as_mut().unwrap().hover = None;
    shoot_if_asked(&mut app, "terminal-swap");
    let preview = app.terminal.swap.as_ref().unwrap();
    assert_eq!(
        preview.area(preview.source).unwrap(),
        crate::app::terminal::pane_card(bodies[1])
    );
    assert_eq!(
        preview.area(preview.target.unwrap()).unwrap(),
        crate::app::terminal::pane_card(bodies[2])
    );
    assert_eq!(preview.panes.len(), 4);
    let original = preview.floating;
    app.on_mouse_move(bodies[2].x + 50.0, bodies[2].y + 45.0);
    paint_once(&mut app);
    let moved = app.terminal.swap.as_ref().unwrap().floating;
    assert!((moved.x - original.x - 20.0).abs() < 0.01);
    assert!((moved.y - original.y - 20.0).abs() < 0.01);
    app.on_mouse_move(bodies[2].x + 30.0, bodies[2].y + 25.0);
    paint_once(&mut app);
    let mut preview = app.terminal.swap.take().unwrap();
    preview.landing = Some(crate::app::animation::Clock::stopped(
        std::time::Duration::from_millis(160),
        std::time::Duration::from_millis(42),
    ));
    app.on_mouse_up(MouseButton::Left);
    app.terminal.swap = Some(preview);
    shoot_if_asked(&mut app, "terminal-swap-flight");
    app.terminal.swap.as_mut().unwrap().landing = Some(crate::app::animation::Clock::stopped(
        std::time::Duration::from_millis(160),
        std::time::Duration::from_millis(160),
    ));
    app.settle_animations();
    assert!(app.terminal.swap.is_none());
    assert_eq!(order(&app), [1, 2, 3, 4]);
    assert_eq!(app.terminal.tab().unwrap().id, 3);
    assert_eq!(app.terminal.tab().unwrap().pane_at(), 2);
    assert_eq!(app.terminal_pane_geometry().bodies, bodies);
    press(&mut app, 2);
    app.on_mouse_move(bodies[1].x + 30.0, bodies[1].y + 25.0);
    paint_once(&mut app);
    let slide = crate::app::animation::Clock::stopped(
        std::time::Duration::from_millis(160),
        std::time::Duration::from_millis(80),
    );
    app.terminal.swap.as_mut().unwrap().hover = Some(slide);
    app.on_mouse_move(bodies[0].x + 30.0, bodies[0].y + 25.0);
    let preview = app.terminal.swap.as_mut().unwrap();
    assert_eq!(preview.target, Some(1));
    let previous = preview.panes.iter().find(|pane| pane.id == 2).unwrap();
    assert_eq!(previous.from, 0.5);
    assert_eq!(previous.position(preview.target, 1.0), 0.0);
    preview.hover = Some(slide);
    shoot_if_asked(&mut app, "terminal-swap-retarget");
    app.on_mouse_move(0.0, 0.0);
    paint_once(&mut app);
    let floating = app.terminal.swap.as_ref().unwrap().floating;
    assert_eq!((floating.x, floating.y), (0.0, 0.0));
    assert!(app.terminal.swap.as_ref().unwrap().target.is_none());
    app.on_mouse_up(MouseButton::Left);
    assert!(app.terminal.swap.is_none());
    assert_eq!(order(&app), [1, 2, 3, 4]);
    press(&mut app, 3);
    app.on_mouse_move(bodies[0].x + 30.0, bodies[0].y + 25.0);
    app.on_mouse_up(MouseButton::Left);
    assert_eq!(order(&app), [4, 2, 3, 1]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn alt_drag_swaps_between_terminal_groups() {
    let (mut app, dir, _) = terminal_app("terminal-swap-groups");
    let size = app.terminal_size();
    app.terminal.tabs[0].insert_pane(TermTab::new(3, size), Some(Axis::Column));
    app.terminal.tabs.push(TermTab::new(2, size));
    app.terminal.active = 1;
    app.move_terminal_to_new_group();
    paint(&mut app);
    let from = app.terminal_view();
    let to = app.with_terminal_group(0, |app| app.terminal_pane_geometry().bodies[0]);
    app.pointer.modifiers = winit::keyboard::ModifiersState::ALT;
    app.on_mouse_move(from.x + 30.0, from.y + 25.0);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(to.x + 30.0, to.y + 25.0);
    shoot_if_asked(&mut app, "terminal-swap-groups");
    let preview = app.terminal.swap.as_ref().unwrap();
    assert_eq!(
        preview.area(preview.target.unwrap()).unwrap(),
        crate::app::terminal::pane_card(to)
    );
    assert_eq!(preview.area(preview.source).unwrap(), from);
    app.on_mouse_up(MouseButton::Left);
    assert!(app.terminal.swap.is_none());
    assert_eq!(app.terminal.group_at, 0);
    assert_eq!(
        app.terminal_pane_geometry().bodies[app.terminal.tab().unwrap().pane_at()],
        to
    );
    assert_eq!(app.terminal.tab().unwrap().id, 2);
    assert_eq!(app.terminal.group_tabs(1)[0].id, 1);
    assert_eq!(app.terminal.tab().unwrap().pane_count(), 2);
    std::fs::remove_dir_all(dir).unwrap();
}
