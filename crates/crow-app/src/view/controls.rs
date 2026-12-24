//! 共用控件。每帧借用视图的逻辑几何和主题，状态由调用方传入。
//! 布局决定命中区域，控件不持有窗口、事件处理器或跨帧缓存。

use super::*;

mod button;
mod list;
mod search;
mod surface;

pub(super) use list::{
    draw_scrollbar, draw_thumb, row_color, row_window, tree_slots, visible_items,
};
pub(super) use surface::{Surface, draw_card_frame, draw_floating_bar};

pub(super) use button::{Button, ButtonRole, draw_progress_button, fitted_button_w};
pub(super) use search::{draw_search_options, find_navigation};
/// 菜单控件扣除边距和箭头后可显示文字的宽度。
pub(in crate::view) fn popup_text_width(width: f32) -> f32 {
    (width - 10.0 - SETTINGS_GLYPH_PAD - 16.0).max(0.0)
}

/// 绘制点击后弹出菜单的值：平时是一段右对齐的淡色文本（未选择时 `dim` 为真，颜色更淡），
/// 其后一对上下小箭头表示可选；悬停时铺悬停底色。
///
/// 不绘制边框，样式与字体名等其他设置项一致。
pub(in crate::view) fn popup_value(
    app: &App,
    frame: &mut Frame<'_>,
    rect: Rect,
    text: &str,
    dim: bool,
    hovered: bool,
    clip: Rect,
) {
    let arrows = popup_text(app, frame, rect, text, dim, hovered, clip);
    icons::up_down(frame, arrows, app.palette.text_dim, clip);
}

/// 绘制 [`popup_value`] 中除箭头以外的部分，返回箭头的中心。
pub(in crate::view) fn popup_text(
    app: &App,
    frame: &mut Frame<'_>,
    rect: Rect,
    text: &str,
    dim: bool,
    hovered: bool,
    clip: Rect,
) -> (f32, f32) {
    let p = &*app.palette;
    if hovered {
        frame.rect_clipped(rect, RADIUS_ROW, p.hover, clip);
    }
    let area = Rect::new(
        rect.x + 10.0,
        rect.y,
        (rect.w - 10.0 - SETTINGS_GLYPH_PAD).max(0.0),
        rect.h,
    );
    let room = Rect::new(area.x, area.y, popup_text_width(rect.w), area.h);
    let text = ellipsize(frame, text, app.fonts.ui, room.w);
    let w = frame.measure(Font::ui(app.fonts.ui), &text);
    let color = if dim { p.text_dim } else { p.text_muted };
    ui_text(frame, app, room.right() - w, room, &text, color, room);
    (area.right() - 3.0, rect.y + rect.h / 2.0)
}

/// 绘制开关 `track`：圆角底色，开启时为强调色、圆钮在右侧，关闭时为灰色、圆钮在左侧。
///
/// 切换途中，圆钮和强调色随 `slide` 一起过渡。
pub(in crate::view) fn switch(
    frame: &mut Frame<'_>,
    p: &Palette,
    track: Rect,
    on: bool,
    slide: Option<crate::app::animation::Clock>,
    clip: Rect,
) {
    let end = if on { 1.0 } else { 0.0 };
    let t = slide.map_or(end, |clock| clock.between(1.0 - end, end));
    let radius = track.h / 2.0;
    frame.rect_clipped(track, radius, p.switch_off, clip);
    if t > 0.0 {
        frame.rect_clipped(track, radius, p.accent.alpha(p.accent.a * t), clip);
    }
    let knob = track.h - 4.0;
    let left = track.x + 2.0;
    let x = left + (track.right() - 2.0 - knob - left) * t;
    let knob = Rect::new(x, track.y + 2.0, knob, knob);
    frame.rect_clipped(knob, knob.h / 2.0, p.switch_knob, clip);
}

/// 绘制分段控件的底槽 `track` 和其中凸起的一段 `slot`（没有选中项时为 `None`），各段的文字由
/// 调用方压在上面。返回底槽和选中段的合成色，供图标外圈取色。
pub(in crate::view) fn segment_track(
    frame: &mut Frame<'_>,
    p: &Palette,
    track: Rect,
    under: Color,
    slot: Option<Rect>,
    clip: Rect,
) -> (Color, Color) {
    frame.rect_clipped(track, RADIUS_TAB, p.hover, clip);
    let track_bg = over(under, p.hover);
    let (raised, edge) = segment_colors(p, track_bg);
    if let Some(slot) = slot {
        frame.rect_clipped(slot, RADIUS_ROW, edge, clip);
        frame.rect_clipped(slot.inset(0.5, 0.5), RADIUS_ROW - 0.5, raised, clip);
    }
    (track_bg, raised)
}

/// 分段控件里凸起那一段的底色和细边：浅色配色是叠了 [`SEGMENT_LIGHT`] 白色的卡片底色、淡黑边；
/// 深色配色是比底槽 `track` 亮一档的灰、淡白边。
///
/// 都是不透明色，叠在底槽上不会透出下面。浅色配色的卡片近白时凸起的一段接近纯白；卡片带颜色
/// （例如米色）时同样偏向该颜色，不显得突兀。
fn segment_colors(p: &Palette, track: Color) -> (Color, Color) {
    let white = Color::hex(0xFFFFFF);
    if p.dark {
        let raised = over(track, white.alpha(0.09));
        (raised, over(track, white.alpha(0.14)))
    } else {
        let raised = over(p.editor_bg, white.alpha(SEGMENT_LIGHT));
        (raised, over(track, Color::hex(0x000000).alpha(0.08)))
    }
}

/// 浅色配色中分段控件凸起的一段在卡片底色上叠加的白色不透明度（0 到 1）。
///
/// 取自调参：内置浅色配色的卡片叠加后每个通道与纯白相差不超过 6（最暖的 `#F7F4EE` 为
/// `#FDFCFA`）；米色卡片 `#F2E5BC` 叠加后为 `#FBF7EB`，仍明显亮于底槽。
const SEGMENT_LIGHT: f32 = 0.7;

/// 返回 `fg` 叠在不透明的 `bg` 上得到的颜色，结果不透明。
///
/// 用于绘制与下层完全相同的底色，以遮盖其上的文本。
pub(in crate::view) fn over(bg: Color, fg: Color) -> Color {
    let mix = |b: f32, f: f32| b + (f - b) * fg.a;
    Color {
        r: mix(bg.r, fg.r),
        g: mix(bg.g, fg.g),
        b: mix(bg.b, fg.b),
        a: 1.0,
    }
}

/// 绘制输入框的外框：平时没有边框，只在底色 `base` 上铺一层略深的中性色。
///
/// 有焦点时改为编辑区底色并加一圈强调色外环，出错时外环为错误色。侧栏的搜索框、提交信息框和日志标签
/// 的筛选框共用该函数。外环宽度为整数个物理像素（缩放倍数四舍五入，至少为 1）：输入框四边先对齐到
/// 物理像素，再向外扩出外环，缩放倍数不是整数时四边的宽度才一致。
pub(super) fn field_box(
    app: &App,
    frame: &mut Frame<'_>,
    rect: Rect,
    base: Color,
    focused: bool,
    error: bool,
) {
    let p = &*app.palette;
    let ring = if error {
        Some(p.error)
    } else if focused {
        Some(p.accent)
    } else {
        None
    };
    match ring {
        Some(color) => {
            let scale = frame.scale();
            let snap = |v: f32| (v * scale).round() / scale;
            let (x, y) = (snap(rect.x), snap(rect.y));
            let inner = Rect::new(x, y, snap(rect.right()) - x, snap(rect.bottom()) - y);
            let ring = scale.round().max(1.0) / scale;
            frame.rounded(inner.inset(-ring, -ring), RADIUS_ROW + ring, color);
            frame.rounded(inner, RADIUS_ROW, p.editor_bg);
        }
        None => frame.rounded(rect, RADIUS_ROW, over(base, p.hover)),
    }
}

/// 三态勾选框。空框边线由所在区域决定，勾选与半选共用主题强调色。
pub(super) fn checkbox(
    frame: &mut Frame<'_>,
    p: &Palette,
    at: (f32, f32),
    state: Option<bool>,
    border: Color,
    clip: Rect,
) {
    icons::checkbox(frame, at, state, p.accent, border, p.text_on_accent, clip);
}

/// 提交列表中未勾选的边线比对话框淡。
pub(super) fn list_checkbox(
    frame: &mut Frame<'_>,
    p: &Palette,
    at: (f32, f32),
    state: Option<bool>,
    clip: Rect,
) {
    checkbox(frame, p, at, state, p.text_dim.alpha(0.55), clip);
}

/// 在 `row` 中绘制一行勾选项，返回名称右端的 x 坐标。
///
/// 勾选框的左边与 `row` 的左边对齐，名称跟在勾选框之后。
pub(super) fn draw_check_option(
    app: &App,
    frame: &mut Frame<'_>,
    row: Rect,
    text: &str,
    on: bool,
) -> f32 {
    let p = &*app.palette;
    let at = (row.x + 6.0, row.y + row.h / 2.0);
    let state = on.then_some(true);
    checkbox(frame, p, at, state, p.text_dim, row);
    ui_text(frame, app, row.x + 20.0, row, text, p.text, row)
}
