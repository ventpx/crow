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
