use super::*;
use crow_pty::protocol::Size;

fn tab() -> TermTab {
    TermTab::new(
        1,
        Size {
            rows: 3,
            cols: 80,
            ..Size::default()
        },
    )
}

fn pixels(color: u8) -> Arc<Pixels> {
    Arc::new(Pixels {
        width: 1,
        height: 1,
        rgba: vec![color, 0, 0, 255],
    })
}

fn paste(tab: &mut TermTab, color: u8) -> u64 {
    let id = tab.begin_paste_attachment(true);
    assert!(tab.complete_paste_attachment(id, Some(pixels(color)), None));
    id
}

fn row(text: &str) -> Line {
    Line {
        text: text.into(),
        ..Default::default()
    }
}

fn observe(tab: &mut TermTab, rows: Vec<Line>) {
    tab.rows = rows;
    tab.attachments
        .frame(&tab.rows, tab.history.1, tab.history.0, 0, false, false);
}

fn marker(tab: &TermTab, line: u64, col: usize) -> Option<(u8, Range<usize>)> {
    tab.paste_attachment_at(line, col)
        .map(|(image, cells)| (image.pixels.rgba[0], cells))
}

#[test]
fn native_image_without_bracketed_paste_matches_the_new_marker() {
    assert_native_preview("codex", "[Image #1]", |_| {});
}

#[test]
fn claude_code_image_in_a_wsl_prompt_previews_on_hover() {
    assert_native_preview("claude", "❯ [Image #1] ", |tab| {
        if cfg!(windows) {
            tab.wsl_distro = Some("Ubuntu".into());
        }
    });
}

#[test]
fn agy_collapsed_image_renders_a_hover_preview() {
    assert_native_preview(
        "agy",
        "  ▸ 📎 1 media attached (file, 132 KB, image/png)  (ctrl+o to expand)",
        |tab| {
            if cfg!(windows) {
                tab.wsl_distro = Some("Ubuntu".into());
            }
        },
    );
}

#[cfg(windows)]
#[test]
fn wsl_codex_native_paste_previews_the_new_marker() {
    assert_native_preview("codex", "[Image #1]", |tab| {
        let target = crow_backend::Target::wsl("Ubuntu").unwrap();
        let root = crow_backend::virtual_path(&target, b"/home/me/project");
        tab.cwd = root.to_string_lossy().into_owned().into_bytes();
        tab.wsl_distro = Some("Ubuntu".into());
        tab.set_remote_target(Some(target));
    });
}

#[cfg(windows)]
#[test]
fn native_preview_distinguishes_wsl_from_unknown_unix_and_ssh_sessions() {
    use super::super::paste::can_preview_native_paste;

    let mut tab = tab();
    tab.cwd = br"\\wsl.localhost\Ubuntu\home\me".to_vec();
    assert!(can_preview_native_paste(&tab));
    tab.cwd = b"/home/me".to_vec();
    assert!(!can_preview_native_paste(&tab));
    tab.wsl_distro = Some("Ubuntu".into());
    assert!(can_preview_native_paste(&tab));
    tab.set_remote_target(Some(crow_backend::Target::new("host").unwrap()));
    assert!(!can_preview_native_paste(&tab));
}

fn assert_native_preview(process: &str, marker: &str, configure: impl FnOnce(&mut TermTab)) {
    use crate::app::snapshot::{blank_app, paint};
    let mut app = blank_app(false);
    app.config.terminal_enabled = Some(true);
    app.terminal.primary.open = true;
    app.terminal.height = crate::app::terminal::DEFAULT_HEIGHT;
    app.relayout();
    let size = app.terminal_size();
    let mut term = crow_pty::Terminal::new(size.cols.into(), size.rows.into(), 100);
    let mut tab = TermTab::new(1, size);
    tab.process = process.into();
    configure(&mut tab);
    app.terminal.tabs.push(tab);
    app.focus = crate::app::Focus::Terminal;
    app.clipboard.copied_image =
        Some(crow_editor::paste::encode_png(1, 1, &[17, 173, 231, 255]).unwrap());
    app.note_forwarded_image_paste();
    term.feed(marker.as_bytes());
    app.terminal
        .tab_mut()
        .unwrap()
        .apply(term.take_frame().unwrap());
    paint(&mut app);
    let grid = app.terminal_grid();
    let x = grid.x + 5.5 * app.metrics.terminal_cell;
    let y = grid.y + 0.5 * app.fonts.terminal_line_height;
    app.pointer.cursor_inside = true;
    app.on_mouse_move(x, y);
    assert!(app.hovered_terminal_attachment().is_some());
    paint(&mut app);
    let frame = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
    assert!(
        frame
            .pixels
            .iter()
            .filter(|p| **p & 0xffffff == 0x11ade7)
            .count()
            > 512
    );
    app.on_mouse_move(x, y + app.fonts.terminal_line_height);
    assert!(app.hovered_terminal_attachment().is_none());
}

#[test]
fn agy_media_only_binds_new_image_rows_and_follows_wrapping() {
    let mut tab = tab();
    let old = "1 media attached (file, 132 KB, image/png)";
    observe(&mut tab, vec![row(old)]);
    paste(&mut tab, 7);
    let mut start = row("  ▸ 📎 1 media attached (file, ");
    start.wrapped = true;
    observe(
        &mut tab,
        vec![
            row(old),
            row("1 media attached (file, 1 KB, application/pdf)"),
            row("example: 1 media attached (file, 132 KB, image/png)"),
            start,
            row("2.5 MB, image/jpeg)  (ctrl+o to expand)"),
        ],
    );
    for line in 0..3 {
        assert_eq!(marker(&tab, line, 8), None);
    }
    assert_eq!(marker(&tab, 3, 2).unwrap().0, 7);
    assert_eq!(marker(&tab, 4, 12).unwrap().0, 7);
    assert_eq!(marker(&tab, 4, 42), None);
    paste(&mut tab, 9);
    observe(
        &mut tab,
        vec![row(old), row("1 media attached (file, 144 KB, image/png)")],
    );
    assert_eq!(marker(&tab, 1, 10).unwrap().0, 9);
}

#[test]
fn old_markers_do_not_claim_a_new_paste() {
    let mut tab = tab();
    observe(&mut tab, vec![row("[Image #1]"), row("")]);
    paste(&mut tab, 8);
    observe(&mut tab, vec![row(""), row("")]);
    observe(&mut tab, vec![row("[Image #1]"), row("")]);
    assert_eq!(marker(&tab, 0, 5), None);
    observe(&mut tab, vec![row("[Image #1]"), row("猫 [Image #1]")]);
    assert_eq!(marker(&tab, 1, 5), Some((8, 3..13)));
    assert_eq!(marker(&tab, 0, 5), None);
}

#[test]
fn backspace_rebinds_a_renumbered_survivor() {
    let mut tab = tab();
    paste(&mut tab, 1);
    paste(&mut tab, 2);
    observe(&mut tab, vec![row("[Image #1] [Image #2]")]);
    assert_eq!(marker(&tab, 0, 12), Some((2, 11..21)));
    tab.attachments
        .note_delete(Point { line: 0, col: 10 }, true);
    observe(&mut tab, vec![row("[Image #1]")]);
    assert_eq!(marker(&tab, 0, 5), Some((2, 0..10)));
}

#[test]
fn moving_and_redrawing_a_marker_keeps_the_original_attachment() {
    let mut tab = tab();
    paste(&mut tab, 5);
    observe(&mut tab, vec![row("[Image #1]")]);
    observe(&mut tab, vec![row(""), row("    [Image #1]")]);
    assert_eq!(marker(&tab, 1, 8), Some((5, 4..14)));
    observe(&mut tab, vec![row(""), row("")]);
    assert_eq!(marker(&tab, 1, 8), None);
    observe(&mut tab, vec![row(""), row("    [Image #1]")]);
    assert_eq!(marker(&tab, 1, 8), Some((5, 4..14)));
    observe(&mut tab, vec![row("")]);
    tab.attachments.discard_hidden();
    observe(&mut tab, vec![row("[Image #1]")]);
    assert_eq!(marker(&tab, 0, 5), None);
}

#[test]
fn paths_are_exact_and_work_across_soft_wraps() {
    let mut tab = tab();
    tab.remember_pasted_path(
        "/tmp/a b.png".into(),
        "'/tmp/a b.png'".into(),
        Some(pixels(4)),
        false,
    );
    let mut first = row("猫 '/tmp/a ");
    first.wrapped = true;
    observe(
        &mut tab,
        vec![first, row("b.png'"), row("/tmp/a b.png.bak")],
    );
    assert_eq!(marker(&tab, 0, 6), Some((4, 4..11)));
    assert_eq!(marker(&tab, 1, 3), Some((4, 0..5)));
    assert_eq!(marker(&tab, 2, 5), None);
}

#[test]
fn a_reset_or_expiry_drops_marker_candidates() {
    let mut tab = tab();
    paste(&mut tab, 7);
    tab.attachments.frame(&tab.rows, 0, 0, 0, true, true);
    observe(&mut tab, vec![row("[Image #1]")]);
    assert_eq!(marker(&tab, 0, 3), None);

    let old = Instant::now() - MARKER_WAIT;
    let pending = tab.attachments.begin(&tab.rows, 0, 0, old, true);
    assert!(tab.complete_paste_attachment(pending, Some(pixels(7)), None));
    observe(&mut tab, vec![row("[Image #1] [Image #2]")]);
    assert_eq!(marker(&tab, 0, 14), None);

    let first = paste(&mut tab, 2);
    for _ in 0..MAX_ATTACHMENTS {
        paste(&mut tab, 3);
    }
    assert_eq!(tab.attachments.entries.len(), MAX_ATTACHMENTS);
    assert!(!tab.complete_paste_attachment(first, Some(pixels(7)), None));
}
