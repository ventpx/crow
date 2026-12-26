//! 真实粘贴、终端命中与 GPU 图片浮层的回归检查。

use super::*;
use crate::app::terminal::local_paste::DIR;

/// 用一种界面不会使用的纯色，检查 GPU 实际画出了预览及其圆角。
const PREVIEW_COLOR: [u8; 4] = [17, 173, 231, 255];
const IMAGE_WIDTH: u32 = 96;
const IMAGE_HEIGHT: u32 = 64;

fn image_bytes() -> Vec<u8> {
    PREVIEW_COLOR.repeat((IMAGE_WIDTH * IMAGE_HEIGHT) as usize)
}

fn hovered(app: &mut App, row: usize, col: usize) -> (f32, f32) {
    let (x, y) = cell_center(app, row, col);
    app.pointer.cursor_inside = true;
    app.on_mouse_move(x, y);
    (x, y)
}

fn surface(app: &App) -> &Snapshot {
    app.frame.renderer.as_ref().unwrap().snapshot().unwrap()
}

#[test]
fn image_clipboard_paste_shows_a_transient_gpu_preview_in_both_themes() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("pasted images");
    let data = image_bytes();
    let png =
        crow_editor::paste::encode_png(IMAGE_WIDTH as usize, IMAGE_HEIGHT as usize, &data).unwrap();

    for dark in [false, true] {
        let mut app = blank_app(dark);
        let mut term = show_terminal(&mut app, "\x1b[?2004h");
        let id = app.terminal.tab().unwrap().id;
        let log = app.attach_recording_helper(dir.path());
        app.clipboard.copied_image = Some(png.clone());

        DIR.set(Some(cache.clone()));
        app.terminal_paste();
        DIR.set(None);

        let sent = app.input_sent_to(&log, id);
        let quoted = std::str::from_utf8(&sent)
            .unwrap()
            .strip_prefix("\x1b[200~")
            .and_then(|text| text.strip_suffix("\x1b[201~"))
            .expect("一次括号粘贴中的实际路径");
        let path = quoted.trim_matches(['\'', '"']);
        assert_eq!(std::fs::read(path).unwrap(), png);
        let echo = format!("$ {quoted}\r\n");
        assert!(echo.trim_end().chars().count() < term.cols());
        term.feed(echo.as_bytes());
        app.terminal_message(FromHelper::Frame {
            tab: id,
            frame: term.take_frame().unwrap(),
        });

        let mut plain = blank_app(dark);
        show_terminal(&mut plain, &echo);
        hovered(&mut plain, 1, 0);
        paint(&mut plain);
        let plain_pixels = surface(&plain).pixels.to_vec();

        let theme = if dark { "dark" } else { "light" };
        hovered(&mut app, 1, 0);
        shoot_if_asked(&mut app, &format!("terminal-image-rest-{theme}"));
        assert!(
            surface(&app).pixels == plain_pixels,
            "{theme} 无悬停画面有变化"
        );

        // 即使绝对路径和文件确实存在，没有本次粘贴关联时也没有图片浮层。
        let col = 2 + quoted.chars().count() / 2;
        hovered(&mut plain, 0, col);
        assert!(plain.hovered_terminal_attachment().is_none());

        let (x, y) = hovered(&mut app, 0, col);
        let (pixels, anchor) = app.hovered_terminal_attachment().expect("已粘贴的图片路径");
        assert_eq!((pixels.width, pixels.height), (IMAGE_WIDTH, IMAGE_HEIGHT));
        assert_eq!(pixels.rgba, data);
        assert!(anchor.contains(x, y));
        assert_eq!(app.focus, Focus::Terminal);
        assert!(app.terminal.tab().unwrap().selection.is_none());
        shoot_if_asked(&mut app, &format!("terminal-image-hover-{theme}"));
        assert_visible_rounded_preview(surface(&app), &plain_pixels);

        app.cursor_left();
        assert!(app.hovered_terminal_attachment().is_none());
        hovered(&mut app, 0, col);
        assert!(app.hovered_terminal_attachment().is_some());
        hovered(&mut app, 1, 0);
        assert!(app.hovered_terminal_attachment().is_none());
        shoot_if_asked(&mut app, &format!("terminal-image-after-leave-{theme}"));
        assert!(
            surface(&app).pixels == plain_pixels,
            "{theme} 离开后画面未恢复"
        );

        // 点击路径仍可选择文字，右键仍打开终端原来的菜单。
        double_click(&mut app, (x, y));
        assert!(app.terminal.tab().unwrap().selection_range().is_some());
        right_click(&mut app, (x, y));
        assert!(app.overlays.context_menu.is_some());
        assert!(app.hovered_terminal_attachment().is_none());
    }
}

fn assert_visible_rounded_preview(frame: &Snapshot, before: &[u32]) {
    let rgb = u32::from_be_bytes(PREVIEW_COLOR) >> 8;
    let color = Color::hex(rgb);
    let width = frame.width as usize;
    let (mut min_x, mut min_y) = (width, frame.height as usize);
    let (mut max_x, mut max_y, mut count) = (0, 0, 0);
    for (index, (&after, &before)) in frame.pixels.iter().zip(before).enumerate() {
        if after != before && near(after, color) {
            let (x, y) = (index % width, index / width);
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
            count += 1;
        }
    }
    assert!(count > 512, "只找到了 {count} 个新增的图片色像素");
    let at = |x, y| frame.pixels[y * width + x];
    assert!(near(at((min_x + max_x) / 2, (min_y + max_y) / 2), color));
    for (x, y) in [
        (min_x, min_y),
        (max_x, min_y),
        (min_x, max_y),
        (max_x, max_y),
    ] {
        assert!(!near(at(x, y), color), "({x}, {y}) 的预览角应透明");
    }
    let midpoint = (min_x + max_x) / 2;
    assert!(
        (max_y + 4..(max_y + 20).min(frame.height as usize)).any(|y| {
            let index = y * width + midpoint;
            frame.pixels[index] != before[index] && !near(frame.pixels[index], color)
        }),
        "图片外应绘制阴影"
    );
}

#[test]
fn native_image_paste_without_bracketed_paste_still_previews() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = blank_app(false);
    let mut term = show_terminal(&mut app, "\x1b[?1049h");
    let id = app.terminal.tab().unwrap().id;
    let log = app.attach_recording_helper(dir.path());
    app.clipboard.copied_image =
        Some(crow_editor::paste::encode_png(1, 1, &PREVIEW_COLOR).unwrap());
    app.terminal_input(vec![0x16]);
    term.feed(b"[Image #1]");
    app.terminal_message(FromHelper::Frame {
        tab: id,
        frame: term.take_frame().unwrap(),
    });
    hovered(&mut app, 0, 5);
    assert_eq!(app.input_sent_to(&log, id), [0x16]);
    assert!(app.hovered_terminal_attachment().is_some());
}

#[test]
fn agy_image_paste_previews_on_the_collapsed_attachment_row() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = blank_app(false);
    let mut term = show_terminal(&mut app, "\x1b[?1049h\x1b[?2004h");
    let tab = app.terminal.tab_mut().unwrap();
    tab.process = "agy".into();
    let id = tab.id;
    let log = app.attach_recording_helper(dir.path());
    app.clipboard.copied_image =
        Some(crow_editor::paste::encode_png(1, 1, &PREVIEW_COLOR).unwrap());
    app.terminal_input(vec![0x16]);
    term.feed("  ▸ 📎 1 media attached (file, 132 KB, image/png)  (ctrl+o to expand)".as_bytes());
    app.terminal_message(FromHelper::Frame {
        tab: id,
        frame: term.take_frame().unwrap(),
    });
    assert_eq!(app.input_sent_to(&log, id), [0x16]);
    hovered(&mut app, 0, 14);
    let (pixels, _) = app.hovered_terminal_attachment().expect("agy 图片预览");
    assert_eq!(&pixels.rgba[..4], PREVIEW_COLOR);
    hovered(&mut app, 1, 14);
    assert!(app.hovered_terminal_attachment().is_none());
}

#[test]
fn alternate_screen_native_pastes_follow_marker_deletion_and_renumbering() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = blank_app(false);
    let mut term = show_terminal(&mut app, "\x1b[?1049h\x1b[?2004h");
    let tab = app.terminal.tab_mut().unwrap();
    tab.process = "codex".into();
    let id = tab.id;
    let log = app.attach_recording_helper(dir.path());
    let mut terminal_output = |app: &mut App, bytes: &[u8]| {
        term.feed(bytes);
        app.terminal_message(FromHelper::Frame {
            tab: id,
            frame: term.take_frame().unwrap(),
        });
    };
    let first = [17, 173, 231, 255];
    let second = [241, 47, 101, 255];
    let first_col = 5;
    let second_col = 16;
    let assert_image = |app: &mut App, col, color: [u8; 4]| {
        hovered(app, 0, col);
        let (pixels, _) = app.hovered_terminal_attachment().expect("终端图片标记");
        assert_eq!(&pixels.rgba[..4], color);
    };

    for (color, marker, col) in [
        (first, &b"[Image #1]"[..], first_col),
        (second, &b" [Image #2]"[..], second_col),
    ] {
        app.clipboard.copied_image = Some(crow_editor::paste::encode_png(1, 1, &color).unwrap());
        app.terminal_input(vec![0x16]);
        terminal_output(&mut app, marker);
        assert_image(&mut app, col, color);
    }
    assert_image(&mut app, first_col, first);

    // TUI 把光标移到第一张图片后，收到 Backspace 时删除它并重排存活的图片编号。
    terminal_output(&mut app, b"\x1b[1;11H");
    app.terminal_input(vec![0x7f]);
    terminal_output(&mut app, b"\x1b[1;1H\x1b[2K[Image #1]");
    assert_image(&mut app, first_col, second);
    hovered(&mut app, 0, second_col);
    assert!(app.hovered_terminal_attachment().is_none());
    assert_eq!(app.input_sent_to(&log, id), [0x16, 0x16, 0x7f]);
}

#[test]
fn image_save_finishing_after_switching_tabs_cannot_attach_to_either_tab() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("inactive.png");
    let mut app = blank_app(false);
    let mut first = show_terminal(&mut app, "");
    let first_id = app.terminal.tab().unwrap().id;
    let mut second = add_tab(&mut app, "zsh", "");
    let second_id = app.terminal.tab().unwrap().id;
    let log = app.attach_recording_helper(dir.path());
    let pixels = crow_preview::image::Pixels {
        width: IMAGE_WIDTH,
        height: IMAGE_HEIGHT,
        rgba: image_bytes(),
    };

    app.terminal_image_saved(first_id, Ok((cache.clone(), Some(Arc::new(pixels)))));
    assert!(app.input_sent_to(&log, first_id).is_empty());
    assert!(app.input_sent_to(&log, second_id).is_empty());

    // 即使两个标签后来都显示该路径，过时的完成事件也不能留下预览。
    let path = cache.to_str().unwrap();
    for (terminal, id) in [(&mut first, first_id), (&mut second, second_id)] {
        terminal.feed(path.as_bytes());
        app.terminal_message(FromHelper::Frame {
            tab: id,
            frame: terminal.take_frame().unwrap(),
        });
        let tab = app.terminal.tabs.iter().find(|tab| tab.id == id).unwrap();
        assert!(tab.paste_attachment_at(tab.top(), path.len() / 2).is_none());
    }
}
