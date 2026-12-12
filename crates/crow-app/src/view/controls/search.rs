//! 编辑器、终端和工作区的查找控件。
use super::*;

/// 绘制查找选项的三个开关：区分大小写 `Aa`、全字匹配 `ab`、正则 `.*`。
///
/// 查找条和搜索面板传入相同顺序的按钮，各自保留快捷键与命中映射。
pub(in crate::view) fn draw_search_options(
    app: &App,
    frame: &mut Frame<'_>,
    toggles: [Button; 3],
    clip: Rect,
) {
    let p = &*app.palette;

    for (i, button) in toggles.into_iter().enumerate() {
        let rect = button.rect;
        let color = button.toggle(frame, p, clip);
        let (cx, cy) = center(rect);

        match i {
            0 => {
                let w = frame.measure(Font::ui(app.fonts.ui_small), "Aa");
                ui_text_small(frame, app, cx - w / 2.0, rect, "Aa", color, clip);
            }
            1 => {
                let w = frame.measure(Font::ui(app.fonts.ui_small), "ab");
                let raised = Rect::new(rect.x, rect.y - 2.0, rect.w, rect.h);
                ui_text_small(frame, app, cx - w / 2.0, raised, "ab", color, clip);
                icons::word_bracket(frame, (cx, cy + 6.0), 13.0, color, clip);
            }
            _ => icons::regex(frame, (cx, cy), color, clip),
        }
    }
}

/// 编辑器和终端共用上一处、下一处、关闭。编辑器可额外插入行过滤开关。
/// 先绘制导航的底色，再绘制过滤和关闭，最后覆盖图标，保留窄窗口的层次。
pub(in crate::view) fn find_navigation(
    frame: &mut Frame<'_>,
    p: &Palette,
    bar: Rect,
    [prev, next, close]: [Button; 3],
    can_step: bool,
    filter: Option<Button>,
) {
    for step in [prev, next] {
        step.enabled(can_step).tool(frame, p, bar);
    }
    if let Some(filter) = filter {
        let ink = filter.toggle(frame, p, bar);
        icons::filter(frame, filter.center(), ink, bar);
    }
    close.tool(frame, p, bar);
    let ink = if can_step { p.text_muted } else { p.text_dim };
    icons::chevron(frame, prev.center(), 8.0, icons::Direction::Up, ink, bar);
    icons::chevron(frame, next.center(), 8.0, icons::Direction::Down, ink, bar);
    icons::close(frame, close.center(), 7.0, p.text_muted, bar);
}
