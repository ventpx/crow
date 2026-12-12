//! 浮层外观。调用方保留布局、动画和命中顺序。
use super::*;

/// 按用途同时选择圆角和底色。需要逐层绘制内容的窗口仍可单独绘制外框。
#[derive(Clone, Copy)]
pub(in crate::view) enum Surface {
    Popup,
    Bar,
    Dialog,
    Tip,
}

impl Surface {
    pub(in crate::view) fn draw(self, frame: &mut Frame<'_>, p: &Palette, rect: Rect) {
        let (radius, background) = match self {
            Self::Popup => (RADIUS_POPUP, p.popup_bg),
            Self::Bar => (RADIUS_BAR, p.popup_bg),
            Self::Dialog => (RADIUS_CARD, p.editor_bg),
            Self::Tip => (RADIUS_ROW, p.popup_bg),
        };
        // 外框跳过卡片遮住的区域，底色必须不透明。
        debug_assert!(background.a >= 1.0, "卡片的底色要不透明");
        draw_card_frame(frame, p, rect, radius);
        frame.rounded(rect, radius, background);
    }
}

/// 绘制卡片外侧的阴影与细边框（`rect` 内部不绘制）；细边框画在一圈卡片底色上，不透出下方的
/// 内容。
pub(in crate::view) fn draw_card_frame(
    frame: &mut Frame<'_>,
    p: &Palette,
    rect: Rect,
    radius: f32,
) {
    let covered = frame.covered(rect, radius);
    frame.shadow(rect, radius, 16.0, 4.0, p.shadow, Some(covered));
    let edge = rect.inset(-1.0, -1.0);
    frame.rect_except(edge, radius + 1.0, p.popup_bg, covered);
    frame.rect_except(edge, radius + 1.0, p.popup_border, covered);
}

/// 绘制浮在预览内容上的工具栏或卡片 `rect`（含细边框）：阴影、细边框和底色，裁剪到 `clip`；
/// 细边框画在卡片底色上，不透出下方的内容。
pub(in crate::view) fn draw_floating_bar(
    frame: &mut Frame<'_>,
    p: &Palette,
    rect: Rect,
    clip: Rect,
) {
    frame.within(clip, |frame| {
        let covered = frame.covered(rect, RADIUS_POPUP);
        frame.shadow(rect, RADIUS_POPUP, 12.0, 4.0, p.shadow, Some(covered));
        frame.rect_clipped(rect, RADIUS_POPUP, p.popup_bg, clip);
        frame.rect_clipped(rect, RADIUS_POPUP, p.popup_border, clip);
        let inner = rect.inset(1.0, 1.0);
        frame.rect_clipped(inner, RADIUS_POPUP - 1.0, p.popup_bg, clip);
    });
}
