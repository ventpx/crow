//! 终端分屏标签与悬停布局预览。
use super::*;

pub(super) const SPLIT_TEXT_X: f32 = 28.0;

pub(super) fn badge_width(app: &App, frame: &mut Frame<'_>, count: usize) -> f32 {
    let text = frame.measure(Font::ui(app.fonts.ui_small), &count.to_string());
    (text.ceil() + 8.0).max(16.0) + 5.0
}

pub(super) fn draw_badge(
    app: &App,
    frame: &mut Frame<'_>,
    tab: &TermTab,
    badge: Rect,
    clip: Rect,
    active: bool,
) {
    let p = &*app.palette;
    let color = if active { p.text } else { p.text_muted };
    frame.rect_clipped(badge, 5.0, color.alpha(0.09), clip);
    let count = tab.pane_count().to_string();
    let w = frame.measure(Font::ui(app.fonts.ui_small), &count);
    let opacity = app
        .terminal
        .strip
        .pane_transition(tab.id)
        .map_or(1.0, |(_, changed, t)| if changed { t } else { 1.0 });
    ui_text_small(
        frame,
        app,
        badge.x + (badge.w - w) / 2.0,
        badge,
        &count,
        color.alpha(0.84 * opacity),
        badge.intersect(clip),
    );
}

pub(super) fn draw_split_indicator(
    app: &App,
    frame: &mut Frame<'_>,
    tab: &TermTab,
    (x, y): (f32, f32),
    active: bool,
    clip: Rect,
) {
    let p = &*app.palette;
    let area = Rect::new(x - 7.0, y - 7.0, 14.0, 14.0);
    let count = tab.pane_count();
    let accent = if active { p.accent } else { p.text_muted };
    let muted = p.text_dim.alpha(0.65);
    let motion = app.terminal.strip.pane_transition(tab.id);
    let cells = if count > 4 {
        Vec::new()
    } else {
        // 放大后再缩回，避免整像素取整把余量全部留给最后一个窗格。
        let mut cells = tab.pane_map(
            Rect::new(0.0, 0.0, 248.0, 248.0),
            app.terminal_group_right(),
        );
        for cell in &mut cells {
            *cell = Rect::new(
                area.x + cell.x / 16.0,
                area.y + cell.y / 16.0,
                (cell.w / 16.0 - 1.5).max(0.0),
                (cell.h / 16.0 - 1.5).max(0.0),
            );
        }
        cells
    };
    // 极窄或过多的窗格改用四格概览，完整布局在预览中显示。
    let compact = cells.is_empty() || cells.iter().any(|r| r.w < 1.5 || r.h < 1.5);
    let slot = |i: usize| if compact { i * 3 / (count - 1) } else { i };
    let focus = slot(tab.pane_at());
    let previous = motion.and_then(|(id, _, _)| tab.pane_index(id)).map(slot);
    let t = motion.map_or(1.0, |m| m.2);
    let grid = std::array::from_fn::<_, 4, _>(|i| {
        Rect::new(
            area.x + (i % 2) as f32 * 8.0,
            area.y + (i / 2) as f32 * 8.0,
            6.0,
            6.0,
        )
    });
    let cells = if compact { &grid[..] } else { &cells[..] };
    for (i, &cell) in cells.iter().enumerate() {
        let from = if previous == Some(i) { 1.0 } else { 0.0 };
        let to = if i == focus { 1.0 } else { 0.0 };
        let level = from + (to - from) * t;
        let inset = (1.0 - level) * 0.65;
        let cell = if cell.h > cell.w {
            cell.inset(0.0, inset)
        } else {
            cell.inset(inset, 0.0)
        };
        frame.rect_clipped(cell, 0.9, muted.mix(accent, level), clip);
    }
    if let Some(mark) = tab.group_mark() {
        let dot = Rect::new(area.right() - 2.5, area.y - 2.5, 5.0, 5.0);
        frame.rect_clipped(dot.inset(-1.0, -1.0), 3.5, p.editor_bg, clip);
        frame.rect_clipped(dot, 2.5, mark_color(p, mark), clip);
    }
}

pub(in crate::view) fn draw_preview(
    app: &mut App,
    frame: &mut Frame<'_>,
    group: usize,
    index: usize,
) {
    let Some((anchor, _)) = app
        .hits
        .terminal_groups
        .get(group)
        .and_then(|hits| hits.iter().find(|(_, h)| *h == HeaderHit::Tab(index)))
    else {
        return;
    };
    let Some(tab) = app
        .terminal
        .group_tabs(group)
        .get(index)
        .filter(|t| t.pane_count() > 1)
    else {
        return;
    };
    let window = app.layout.window;
    let w = (window.w - 16.0).min(260.0);
    let below = window.bottom() - anchor.bottom();
    let above = anchor.y - window.y;
    let h = (above.max(below) - 8.0).min(144.0);
    if w < 96.0 || h < 64.0 {
        return;
    }
    let x = (anchor.x - 8.0).clamp(window.x + 8.0, window.right() - 8.0 - w);
    let y = if below >= h + 8.0 || below >= above {
        anchor.bottom()
    } else {
        anchor.y - h
    };
    let card = Rect::new(x, y, w, h);
    let right = app.dock_right(app.terminal.group_dock(group));
    let cells = tab.pane_map(card.inset(7.0, 7.0), right);
    let p = &*app.palette;
    let (mx, my) = app.mouse();
    let mut hits = Vec::new();
    frame.with_opacity(app.tooltip_opacity(), |frame| {
        Surface::Tip.draw(frame, p, card);
        for (i, cell) in cells.into_iter().enumerate() {
            let Some(pane) = tab.pane_by_index(i) else {
                continue;
            };
            hits.push((cell, pane.id));
            let focused = i == tab.pane_at();
            let fill = if cell.contains(mx, my) {
                p.accent.alpha(0.22)
            } else if focused {
                p.accent.alpha(0.13)
            } else {
                p.text.alpha(0.055)
            };
            if cell.w < 4.0 || cell.h < 4.0 {
                continue;
            }
            let tile = cell.inset(1.5, 1.5);
            frame.rect_clipped(tile, 6.0, fill, card);
            if focused {
                frame.inset_border(tile, 6.0, 1.0, p.accent);
            }
            let color = if focused { p.text } else { p.text_muted };
            let size = app.fonts.ui_small;
            let w = (tile.w - 12.0).max(0.0);
            let status = pane.status_text().filter(|_| tile.h >= 44.0);
            let mut row = tile;
            if status.is_some() {
                row.y -= 9.0;
            }
            let label = truncate_end(frame, pane.label(), size, w);
            let text_w = frame.measure(Font::ui(size), &label);
            ui_text_small(
                frame,
                app,
                tile.x + (tile.w - text_w) / 2.0,
                row,
                &label,
                color,
                tile,
            );
            if let Some(status) = status {
                row.y += 18.0;
                let text = truncate_end(frame, &status, size, w);
                let width = frame.measure(Font::ui(size), &text);
                ui_text_small(
                    frame,
                    app,
                    tile.x + (tile.w - width) / 2.0,
                    row,
                    &text,
                    p.text_muted,
                    tile,
                );
            }
            if let Some(mark) = pane.mark() {
                frame.rect_clipped(
                    Rect::new(tile.right() - 9.0, tile.y + 5.0, 4.0, 4.0),
                    2.0,
                    mark_color(p, mark),
                    tile,
                );
            }
        }
    });
    app.hits.terminal_map = Some((card, hits));
}
