use super::*;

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
