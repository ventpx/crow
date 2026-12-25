use super::*;

#[test]
fn notification_positions_stack_inward_and_buttons_follow() {
    use crow_config::NotificationPosition::{self, *};
    let mut app = blank_app(true);
    app.config.ui_animations = Some(false);
    app.notify_detailed(
        NoticeKind::Warning,
        "配置提示",
        "第二行",
        NoticeAction::GitOutput,
    );
    app.notify_with(
        NoticeKind::Done,
        "已推送 feature/sidebar",
        NoticeAction::MergeRequest {
            url: "https://gitlab.example.com/team/project/-/merge_requests/new".into(),
            existing: false,
        },
    );
    for position in NotificationPosition::ALL {
        if position != BottomCenter {
            app.config.notification_position = Some(position);
        }
        shoot_if_asked(&mut app, &format!("notice-{}", position.key()));
        let hits = &app.hits.notices;
        assert_eq!(hits.len(), 2);
        let (card, older) = (hits[0].card, hits[1].card);
        assert!(older.h > card.h);
        let width = app.layout.window.w;
        for rect in [card, older] {
            match position {
                BottomCenter => assert!((rect.x + rect.w / 2.0 - width / 2.0).abs() <= 1.0),
                TopLeft | BottomLeft => assert_eq!(rect.x, 8.0),
                TopRight | BottomRight => assert!((rect.right() - (width - 8.0)).abs() <= 1.0),
            }
        }
        if position.at_top() {
            assert!(card.y >= app.layout.top_bar.bottom());
            assert!(card.bottom() < older.y);
        } else {
            assert_eq!(card.bottom(), app.layout.status.y - 8.0);
            assert!(older.bottom() < card.y);
        }
        let button = hits[0].button.unwrap();
        let close = hits[0].close.unwrap();
        assert!(matches!(
            app.hover_at(button.x + 4.0, button.y + 4.0),
            Hover::NoticeButton(..)
        ));
        assert!(matches!(
            app.hover_at(close.x + 4.0, close.y + 4.0),
            Hover::NoticeClose(..)
        ));
    }
}

#[test]
fn an_open_menu_remeasures_on_scale_or_font_change_and_reuses_geometry_on_hover() {
    let dir = search_folder("menu-metrics");
    let mut app = app_with(&dir, false);
    app.open_path(&dir.join("src/main.rs"));
    paint(&mut app);
    app.open_line_ending_menu();
    paint(&mut app);
    let metrics = |app: &App| app.popup().unwrap().levels[0].metrics.unwrap();
    let initial = metrics(&app);
    let rows = &app.popup().unwrap().levels[0].row_rects;
    let ptr = rows.as_ptr();
    let first = rows[0];
    app.on_mouse_move(first.x + 8., first.y + first.h * 0.5);
    paint(&mut app);
    assert_eq!(app.popup().unwrap().levels[0].row_rects.as_ptr(), ptr);
    assert_eq!(metrics(&app).revision, initial.revision);

    app.frame.renderer = Some(offscreen(&app, SIZE, 1.25));
    paint(&mut app);
    assert_eq!(metrics(&app).scale, 1.25);
    assert_eq!(metrics(&app).revision, initial.revision);
    app.frame.renderer =
        Some(Renderer::offscreen(SIZE.0, SIZE.1, 1.25, app.palette.frame_bg).unwrap());
    paint(&mut app);
    assert_ne!(metrics(&app).revision, initial.revision);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn run_buttons_use_status_bar_with_or_without_terminal() {
    use crate::app::StatusItem;
    use crate::app::terminal::run::RunButton;

    let dir = sample_folder("run-status");
    std::fs::create_dir_all(dir.join(".crow")).unwrap();
    std::fs::write(
        dir.join(".crow/run.json"),
        r#"{"configurations":[{"name":"api","command":"cargo run"},{"name":"web","command":"npm run dev"}]}"#,
    ).unwrap();
    let mut app = app_with(&dir.join("short.rs"), false);
    app.config.terminal_enabled = Some(true);
    app.reload_run_configs();
    app.relayout();
    let check = |app: &mut App| {
        paint(app);
        let bar = app.layout.status;
        let button = |button| {
            app.hits
                .status
                .iter()
                .find(|(_, item)| *item == StatusItem::Run(button))
                .unwrap()
                .0
        };
        let menu = button(RunButton::Menu);
        let start = button(RunButton::Start);
        assert!(menu.y >= bar.y && menu.bottom() <= bar.bottom());
        assert!(menu.right() <= start.x && start.right() <= bar.right());
        assert!(start.y >= bar.y && start.bottom() <= bar.bottom());
        for &(rect, item) in &app.hits.status {
            if !matches!(item, StatusItem::Run(_)) {
                assert!(rect.right() <= menu.x || rect.x >= start.right());
            }
        }
    };
    check(&mut app);
    app.terminal.primary.open = true;
    app.terminal.height = crate::app::terminal::DEFAULT_HEIGHT;
    for vertical in [false, true] {
        app.config.terminal_vertical_tabs = Some(vertical);
        app.relayout();
        check(&mut app);
    }
    app.frame.renderer = Some(offscreen(&app, (420.0, 360.0), SCALE));
    app.relayout();
    check(&mut app);
    let menu = app
        .hits
        .status
        .iter()
        .find(|(_, i)| *i == StatusItem::Run(RunButton::Menu))
        .unwrap()
        .0;
    click(&mut app, (menu.x + menu.w / 2.0, menu.y + menu.h / 2.0));
    assert!(menu_commands(&app).contains(&(MenuCommand::RunSelect(1), true)));
    shoot_if_asked(&mut app, "run-status-menu");
    std::fs::remove_dir_all(dir).unwrap();
}
