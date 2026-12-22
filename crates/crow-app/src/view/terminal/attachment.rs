//! 鼠标指向已知附件标记时显示其图片。

use cpui_render::{Frame, Rect, gpu::ImageFilter};

use crate::app::App;
use crow_theme::RADIUS_POPUP;

const MAX_EDGE: f32 = 240.0;
const GAP: f32 = 10.0;

pub(in crate::view) fn draw_attachment_preview(app: &App, frame: &mut Frame<'_>) {
    let Some((pixels, anchor)) = app.hovered_terminal_attachment() else {
        return;
    };
    let view = app.layout.window;
    let size = (pixels.width, pixels.height);
    let Some(image) = placed(view, anchor, size) else {
        return;
    };
    let covered = frame.covered(image, RADIUS_POPUP);
    frame.shadow(
        image,
        RADIUS_POPUP,
        16.0,
        4.0,
        app.palette.shadow,
        Some(covered),
    );
    let filter = if image.w * frame.scale() < pixels.width as f32
        || image.h * frame.scale() < pixels.height as f32
    {
        ImageFilter::Area
    } else {
        ImageFilter::Bilinear
    };
    frame.pixels_filtered_rounded(image, RADIUS_POPUP, size, &pixels.rgba, view, filter);
}

/// 尽量放在附件标记上方，空间不足时向下摆放或等比缩小。
fn placed(view: Rect, anchor: Rect, (width, height): (u32, u32)) -> Option<Rect> {
    if width == 0 || height == 0 {
        return None;
    }
    let (w, h) = (width as f32, height as f32);
    let above = anchor.y - view.y - 2.0 * GAP;
    let below = view.bottom() - anchor.bottom() - 2.0 * GAP;
    let ideal = (MAX_EDGE / w.max(h)).min((view.w - 2.0 * GAP) / w);
    let use_above = above >= h * ideal || above >= below;
    let available = if use_above { above } else { below };
    let scale = ideal.min(available / h);
    let (w, h) = (w * scale, h * scale);
    if w < 1.0 || h < 1.0 {
        return None;
    }
    let x = anchor
        .x
        .clamp(view.x + GAP, (view.right() - GAP - w).max(view.x + GAP));
    let y = if use_above {
        anchor.y - GAP - h
    } else {
        anchor.bottom() + GAP
    };
    Some(Rect::new(x, y, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_attachment_gap_aspect_and_window_margin() {
        let view = Rect::new(0.0, 0.0, 450.0, 360.0);
        let low = Rect::new(420.0, 270.0, 20.0, 15.0);
        let above = placed(view, low, (640, 320)).unwrap();
        assert_eq!(above, Rect::new(200.0, 140.0, 240.0, 120.0));
        let high = Rect::new(5.0, 25.0, 20.0, 15.0);
        let below = placed(view, high, (320, 320)).unwrap();
        assert_eq!(below, Rect::new(10.0, 50.0, 240.0, 240.0));
        let small = Rect::new(0.0, 0.0, 20.0, 160.0);
        assert!(placed(small, high, (320, 320)).is_none());
    }
}
