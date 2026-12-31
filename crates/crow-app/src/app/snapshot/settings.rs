//! 设置浮层的测试：模态行为、键盘遍历、快捷键打开、分类列表的滚动、窗口位置的记录，以及开始页的
//! 首次设置。

mod ai_key;
// 格式化设置页的测试用 sh 脚本冒充格式化工具。
mod appearance;
#[cfg(unix)]
mod format;

mod transfer;

use super::*;

#[cfg(windows)]
#[test]
fn standalone_settings_allows_native_resize_below_the_title_bar() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{HTBOTTOM, HTCLIENT, HTRIGHT};
    let mut app = blank_app(false);
    app.window.settings_only = true;
    app.window.controls = true;
    app.open_settings();
    let hit = app.window_hit_test();
    assert_eq!(hit.hit(799.0, 300.0, 800.0, 600.0, false), HTRIGHT);
    assert_eq!(hit.hit(400.0, 599.0, 800.0, 600.0, false), HTBOTTOM);
    assert_eq!(hit.hit(400.0, 599.0, 800.0, 600.0, true), HTCLIENT);
}

#[test]
fn legacy_settings_do_not_restore_removed_commands() {
    let mut app = blank_app(false);
    let (config, problems) =
        crow_config::Config::parse(r#"{"plugins":{"enabled":true,"checkUpdates":true}}"#);
    assert!(problems.is_empty(), "{problems:?}");
    app.config = config;
    app.open_settings();
    assert!(!crate::cli::usage().contains("crow plugin"));
}

#[test]
fn settings_window_header_clears_window_controls() {
    let mut app = blank_app(false);

    app.window.settings_only = true;
    app.window.controls = true;
    app.frame.renderer = Some(offscreen(&app, (860.0, 620.0), SCALE));
    app.set_window_controls(WindowControls::default());
    app.relayout();
    app.open_settings();
    app.settings_show_page(SettingsPage::Keys);
    let keys = app.keys_layout().header;
    shoot_if_asked(&mut app, "settings-window-keys");
    let layout = app.settings_layout();
    assert_eq!(app.window_control_rects().count(), 3);
    let items = [keys.search, keys.record];
    let end = app.layout.controls.x - 8.0;
    assert!(
        items.iter().all(|r| r.w > 0.0 && r.right() <= end),
        "{items:?}, end = {end}"
    );
    assert!(keys.search.y >= layout.header.y && keys.search.bottom() <= layout.header.bottom());
    app.set_window_controls(WindowControls {
        left: WindowControl::ALL.to_vec(),
        right: Vec::new(),
    });
    let left_search = app.settings_layout().search;
    assert!(left_search.y >= app.layout.controls_left.bottom());
    assert!(left_search.w > 120.0);
}

#[test]
fn remote_settings_page_shows_global_defaults_and_host_overrides() {
    let mut app = blank_app(false);
    app.config.remote_enabled = Some(true);
    app.config.remote_server_dir = Some("~/.local/share/crow-server".into());
    app.config
        .remote_env
        .insert("HTTP_PROXY".into(), "http://127.0.0.1:7890".into());
    app.window.settings_only = true;
    app.frame.renderer = Some(offscreen(&app, (860.0, 680.0), SCALE));
    app.relayout();
    app.open_settings();
    app.settings_show_page(SettingsPage::Remote);

    let layout = app.settings_layout();
    assert!(layout.row(Setting::RemoteServerDir).is_some());
    assert!(layout.row(Setting::AddRemoteEnv).is_some());
    assert!(layout.row(Setting::HostServerDir).is_none());
    shoot_if_asked(&mut app, "settings-remote-global");

    app.settings.listed.remote_host = Some("prod");
    let layout = app.settings_layout();
    assert!(layout.row(Setting::HostServerDir).is_some());
    assert!(layout.row(Setting::AddHostEnv).is_some());
    shoot_if_asked(&mut app, "settings-remote-with-host");
}

#[test]
fn palette_shortcuts_outline_toggle_and_open_global_config() {
    use crow_keymap::Action;

    let dir = search_folder("keymap-commands-preview");
    let config_path = dir.join("config.json");
    let mut app = app_with(&dir, false);
    app.store.config_path = Some(config_path.clone());
    app.frame.renderer = Some(offscreen(&app, (980.0, 660.0), SCALE));
    app.relayout();

    // 1. ShowOutline 两次触发切换大纲显示与隐藏。
    assert!(!app.panels.outline.open);
    app.run_action(Action::ShowOutline);
    assert!(app.panels.outline.open);
    app.run_action(Action::ShowOutline);
    assert!(!app.panels.outline.open);

    // 2. 命令面板 `>` 显示右侧快捷键配置按钮，点击直达对应命令的快捷键录制。
    app.open_palette();
    app.overlays.picker.input.set_text(">折叠所有目录");
    app.palette_refresh();
    draw(&mut app);
    shoot_if_asked(&mut app, "palette-shortcuts-light");
    let hit = app.overlays.picker.hits[0];
    let part = crate::app::PickerPart::ConfigureShortcut(hit);
    assert!(app.hits.picker_parts.iter().any(|(_, p)| *p == part));
    app.press_picker_part(part);
    assert!(app.settings.open);
    assert_eq!(app.settings.selected.page(), SettingsPage::Keys);
    assert_eq!(
        app.settings.key_edit.as_ref().map(|e| e.row),
        Some(crow_keymap::RowId::Action(Action::CollapseAllFolders))
    );
    shoot_if_asked(&mut app, "settings-keys-jump-light");

    // 3. 设置 → 通用 中的「全局配置文件」按钮一键写出并打开 config.json。
    app.settings_show_page(SettingsPage::General);
    app.settings.scroll = app.settings_layout().max_scroll();
    shoot_if_asked(&mut app, "settings-general-config-light");
    app.run_action(Action::OpenConfigFile);
    assert!(!app.settings.open);
    assert!(config_path.exists());
    assert_eq!(
        app.editor.active().and_then(|d| d.path.as_deref()),
        Some(config_path.as_path())
    );

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn app_icon_picker_matches_keyboard_order_in_a_narrow_window() {
    use crow_config::AppIcon;

    let mut app = blank_app(true);
    app.frame.renderer = Some(offscreen(&app, (720.0, 560.0), SCALE));
    app.relayout();
    app.show_setting(Setting::AppIcon);
    app.settings.motion = None;
    app.settings_step(false);
    assert_eq!(app.app_icon(), AppIcon::BlueTeal);
    shoot_if_asked(&mut app, "app-icon-picker-narrow");
    for icon in AppIcon::ALL {
        let part = SettingsPart::AppIcon(icon);
        let (x, y) = settings_point(&app, part);
        assert_eq!(app.settings_part_at(x, y), Some(part));
    }
    app.settings_step(true);
    assert_eq!(app.app_icon(), AppIcon::default());
}

#[test]
fn about_logo_has_rounded_corners_during_and_after_its_animation() {
    use crate::app::{animation::Clock, setup::LOGO_BUILD};
    for (theme, dark) in [("light", false), ("dark", true)] {
        let mut app = blank_app(dark);
        app.open_settings();
        app.settings_show_page(SettingsPage::About);
        app.settings.motion = None;
        let layout = app.settings_layout();
        let row = layout.row(Setting::Version).unwrap();
        let logo = crow_layout::ProductParts::new(row.row).logo;
        let midway = Clock::stopped(LOGO_BUILD, LOGO_BUILD / 2);
        for (phase, clock) in [("animated", Some((midway, 0.0))), ("static", None)] {
            app.motion.about_logo = clock;
            shoot_if_asked(&mut app, &format!("about-{theme}-{phase}"));
            let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
            let at = |x: f32, y: f32| {
                image.pixels[(y * SCALE) as usize * image.width as usize + (x * SCALE) as usize]
            };
            let background = at(logo.x - 2.0, logo.y);
            let inset = logo.w * 0.12;
            for x in [logo.x + inset, logo.right() - inset] {
                for y in [logo.y + inset, logo.bottom() - inset] {
                    assert_eq!(at(x, y), background, "{theme} {phase}");
                }
            }
            let center = logo.x + logo.w / 2.0;
            assert_eq!(at(center, logo.y + 1.0), background, "{theme} {phase}");
            assert!(
                near(at(center, logo.y + logo.h * 0.25), Color::hex(0x000000)),
                "{theme} {phase}"
            );
        }
    }
}
