//! 固定行高的列表、折叠中的树和滚动条。滚动位置和动画归各自的窗口。
use super::*;

/// 列表两端可能各露出一截行，多算一行。沿用调用方已经对齐的滚动位置。
pub(in crate::view) fn row_window(
    scroll: f32,
    height: f32,
    step: f32,
    count: usize,
) -> Range<usize> {
    let first = ((scroll / step).floor() as usize).min(count);
    let visible = (height / step).ceil() as usize;
    first..first.saturating_add(visible).saturating_add(1).min(count)
}

/// 从有序的异高行中找到与裁剪区相交的范围，保留贴边的行供分隔线定位。
pub(in crate::view) fn visible_items(rows: &[Rect], clip: Rect) -> Range<usize> {
    let first = rows.partition_point(|row| row.bottom() < clip.y);
    let end = rows.partition_point(|row| row.y <= clip.bottom());
    first..end.max(first)
}

/// 折叠块内的行仍在原位，下方的行整体上移。分开求两段的候选范围，
/// 跳过中间被折叠的行，最终位置和裁剪仍由布局层给出。
pub(in crate::view) fn tree_slots(
    area: Rect,
    scroll: f32,
    count: usize,
    block: Option<(usize, usize)>,
    hidden: f32,
) -> impl Iterator<Item = (usize, Rect, Rect)> {
    let end = block.map_or(count, |(_, end)| end.min(count));
    let before = row_window(scroll, area.h, TREE_ROW, end);
    let mut after = row_window(scroll + hidden, area.h, TREE_ROW, count);
    after.start = after.start.max(end);
    before.chain(after).map(move |index| {
        let (row, clip) = crate::layout::tree_row_slot(area, scroll, index, block, hidden);
        (index, row, clip)
    })
}

/// 返回列表行（文件树、搜索结果）的底色；不需要底色时返回 `None`。
///
/// 选中的行在有焦点时用强调的选中色，没有焦点时用不透明度减半的选中色，以便与悬停时的浅灰
/// 区分。未选中但悬停的行用浅色，其余行没有底色。
pub(in crate::view) fn row_color(
    p: &Palette,
    selected: bool,
    focused: bool,
    hovered: bool,
) -> Option<Color> {
    match (selected, hovered) {
        (true, _) if focused => Some(p.selected),
        (true, _) => Some(p.selected_unfocused),
        (false, true) => Some(p.hover),
        (false, false) => None,
    }
}

/// 绘制区域 `area` 的竖直滚动条，返回本帧滑块的显示状态。
///
/// 滚动条平时隐藏，按 [`App::scrollbar_look`] 淡入、淡出和变色，`owner` 的含义见该方法。
/// 内容高度不超过 `track` 时没有滑块，不绘制。
pub(in crate::view) fn draw_scrollbar(
    app: &mut App,
    frame: &mut Frame<'_>,
    area: ScrollArea,
    owner: u64,
    track: Rect,
    scroll: f32,
    content: f32,
) -> ThumbLook {
    let thumb = scrollbar_thumb(track, scroll, content);
    let look = app.scrollbar_look(area, owner, scroll, thumb.map(|_| track));

    if let Some(thumb) = thumb {
        draw_thumb(frame, &app.palette, thumb, look);
    }
    look
}

/// 绘制滚动条的滑块：宽 6 逻辑像素（`SCROLLBAR_THUMB`）的细条，颜色和不透明度按 `look`。
///
/// 鼠标位于滑块的可点击区域内或滑块正在被拖动时颜色加深；宽度不随颜色变化，鼠标进出时
/// 滑块宽度保持一致。
pub(in crate::view) fn draw_thumb(
    frame: &mut Frame<'_>,
    p: &Palette,
    thumb: Rect,
    look: ThumbLook,
) {
    if look.opacity > 0.0 {
        frame.rounded(thumb, 3.0, look.color(p.scrollbar, p.scrollbar_active));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_skips_hidden_rows_without_losing_either_viewport_edge() {
        let count = 87;
        let area = Rect::new(12.5, 37.25, 219.0, 6.3 * TREE_ROW);
        for block in [None, Some((2, 52)), Some((15, 23)), Some((74, count))] {
            let full = block.map_or(0.0, |(a, b)| (b - a) as f32 * TREE_ROW);
            for hidden in [0.0, full * 0.35, full - 0.25, full].map(|v| v.max(0.0)) {
                for n in 0..(count * 4) {
                    let scroll = n as f32 * TREE_ROW / 4.0;
                    let visible = |row: Rect, clip: Rect| {
                        clip.h > 0.0 && row.bottom() > clip.y && row.y < clip.bottom()
                    };
                    let all: Vec<_> = (0..count)
                        .filter(|&i| {
                            let (r, c) =
                                crate::layout::tree_row_slot(area, scroll, i, block, hidden);
                            visible(r, c)
                        })
                        .collect();
                    let window: Vec<_> = tree_slots(area, scroll, count, block, hidden)
                        .filter(|&(_, r, c)| visible(r, c))
                        .map(|(i, _, _)| i)
                        .collect();
                    assert_eq!(all, window);
                }
            }
        }
        let slots = tree_slots(area, 0.0, 100_000, Some((2, 99_990)), 99_988.0 * TREE_ROW);
        assert!(slots.count() <= 16);
    }

    #[test]
    fn variable_rows_keep_touching_separators_at_both_edges() {
        let rows = [
            Rect::new(0., -32., 120., 24.),
            Rect::new(0., -8., 120., 8.),
            Rect::new(0., 0., 120., 42.),
            Rect::new(0., 42., 120., 9.),
            Rect::new(0., 51., 120., 24.),
        ];
        let clip = Rect::new(0., 0., 120., 42.);
        assert_eq!(visible_items(&rows, clip), 1..4);
        assert!(visible_items(&[], clip).is_empty());
    }
}
