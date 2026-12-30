//! 问题面板的绘制：每个文件一行标题，其下每条诊断一行。可以点击的位置记入 `Hits::problems`。

use super::*;
use crate::app::ScrollArea;
use crate::app::lsp::problems::ProblemRow;
use crate::view::editor::severity_color;
use crow_lsp::Severity;
use crow_theme::{RADIUS_ROW, TREE_ROW};
const PAD: f32 = 12.0;

/// 诊断说明最多绘制的字符数，更长的只绘制开头。
const MESSAGE_CHARS: usize = 500;

/// 绘制整个面板。
pub(super) fn draw(app: &mut App, frame: &mut Frame<'_>) {
    app.refresh_problems();
    let mut hits = std::mem::take(&mut app.hits.problems);
    let list = app.problems_list();
    frame.within(list, |frame| draw_rows(app, frame, list, &mut hits));
    let (scroll, content) = (app.problems_scroll(), app.problems_content());
    draw_scrollbar(app, frame, ScrollArea::Problems, 0, list, scroll, content);
    app.hits.problems = hits;
}

/// 绘制可见的各行；没有诊断时绘制说明。
fn draw_rows(app: &App, frame: &mut Frame<'_>, list: Rect, hits: &mut Vec<(Rect, usize)>) {
    let p = &*app.palette;
    let rows = app.problem_rows();
    if rows.is_empty() {
        draw_empty_state(app, frame, (list, list), t!("lsp-no-problems"), None);
        return;
    }
    let scroll = drawn_scroll(app.problems_scroll());
    let (range, mut y) = visible(list, scroll, TREE_ROW, rows.len());
    for row in &rows[range] {
        let rect = Rect::new(list.x, y, list.w, TREE_ROW);
        y += TREE_ROW;
        let (x, right) = (rect.x + PAD, rect.right() - PAD);
        match row {
            ProblemRow::File(path, count) => {
                let count = count.to_string();
                let count_w = frame.measure(Font::ui(app.fonts.ui_small), &count);
                let room = (right - x - count_w - 8.0).max(0.0);
                let path = ellipsize(frame, path, app.fonts.ui, room);
                let end = ui_text(frame, app, x, rect, &path, p.text, list);
                ui_text_small(frame, app, end + 8.0, rect, &count, p.text_dim, list);
            }
            &ProblemRow::Item(index) => {
                let Some((severity, message, line)) = app.problem(index) else {
                    continue;
                };
                let hovered = app.pointer.hover == Hover::Problem(index);
                let pill = draw_row_bg(p, frame, rect, false, hovered);
                let icon = (x + 18.0, rect.y + TREE_ROW / 2.0);
                let color = severity_color(p, severity);
                if severity == Some(Severity::Error) {
                    icons::error(frame, icon, color, list);
                } else {
                    icons::warning(frame, icon, color, list);
                }
                let place = t!("lsp-problem-line", line = line + 1);
                let place_w = frame.measure(Font::ui(app.fonts.ui_small), &place);
                let place_x = right - place_w;
                ui_text_small(frame, app, place_x, rect, &place, p.text_dim, list);
                let x = x + 30.0;
                let message = message.lines().next().unwrap_or_default();
                let cut = message.char_indices().nth(MESSAGE_CHARS);
                let message = &message[..cut.map_or(message.len(), |(at, _)| at)];
                let room = (place_x - 8.0 - x).max(0.0);
                let message = ellipsize(frame, message, app.fonts.ui, room);
                ui_text(frame, app, x, rect, &message, p.text_muted, list);
                hits.push((pill.intersect(list), index));
            }
            &ProblemRow::Hidden(count) => {
                let text = t!("lsp-problems-hidden", count = count);
                ui_text_small(frame, app, x, rect, &text, p.text_dim, list);
            }
        }
    }
}

/// 返回滚动到 `scroll` 时列表 `list` 中可见的行号和第一行的位置，每行高 `height`。
fn visible(list: Rect, scroll: f32, height: f32, count: usize) -> (std::ops::Range<usize>, f32) {
    let first = ((scroll / height).floor().max(0.0) as usize).min(count);
    let shown = (list.h / height).ceil() as usize + 1;
    let y = list.y + first as f32 * height - scroll;
    (first..(first + shown).min(count), y)
}

/// 绘制一行的底色，返回可以点击的区域。
fn draw_row_bg(
    p: &Palette,
    frame: &mut Frame<'_>,
    row: Rect,
    selected: bool,
    hovered: bool,
) -> Rect {
    let pill = Rect::new(
        row.x + 4.0,
        row.y + 1.0,
        (row.w - 8.0).max(0.0),
        row.h - 2.0,
    );
    if let Some(color) = row_color(p, selected, false, hovered) {
        frame.rounded(pill, RADIUS_ROW, color);
    }
    pill
}
