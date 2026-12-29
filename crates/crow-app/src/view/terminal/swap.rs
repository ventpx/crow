//! 拖动期间只组合快照中的区域。绘制位置不影响原始命中范围或 PTY 尺寸。
use super::*;
use crate::app::terminal::swap::Pane;

pub(super) fn note_panes(app: &mut App, bodies: &[Rect]) {
    if app.terminal.swap.is_none() {
        return;
    }
    let cards = app.terminal_split_cards();
    let single = bodies.is_empty().then(|| app.terminal_view());
    let Some(tab) = app.terminal.tabs.get(app.terminal.active) else {
        return;
    };
    let preview = app.terminal.swap.as_mut().unwrap();
    for i in 0..tab.pane_count() {
        let Some(pane) = tab.pane_by_index(i) else {
            continue;
        };
        let Some(area) = bodies
            .get(i)
            .copied()
            .map(|r| if cards { pane_card(r) } else { r })
            .or(single)
        else {
            continue;
        };
        if area.w > 0.0 && area.h > 0.0 {
            preview.panes.push(Pane {
                id: pane.id,
                area,
                from: 0.0,
            });
        }
    }
}

fn mix_rect(a: Rect, b: Rect, t: f32) -> Rect {
    let mix = |a: f32, b: f32| a + (b - a) * t;
    Rect::new(mix(a.x, b.x), mix(a.y, b.y), mix(a.w, b.w), mix(a.h, b.h))
}

fn dragged(bounds: Rect, area: Rect, grab: (f32, f32), mouse: (f32, f32), lift: f32) -> Rect {
    // 以按下的位置为缩放中心，指针移动不经过缓动。
    let scale = (340.0 / area.w).min(216.0 / area.h).min(0.86);
    let scale = 1.0 + (scale - 1.0) * lift;
    let w = (area.w * scale).min(bounds.w);
    let h = (area.h * scale).min(bounds.h);
    Rect::new(
        (mouse.0 - (grab.0 - area.x) * scale).clamp(bounds.x, bounds.right() - w),
        (mouse.1 - (grab.1 - area.y) * scale).clamp(bounds.y, bounds.bottom() - h),
        w,
        h,
    )
}

pub(in crate::view) fn cached_swap(app: &mut App, frame: &mut Frame<'_>) -> bool {
    let Some(preview) = &app.terminal.swap else {
        return false;
    };
    if app.overlays.alert.is_some()
        || app.popup().is_some()
        || app.overlays.form_dialog.is_some()
        || app.settings.open
    {
        app.terminal.swap = None;
        return false;
    }
    let bounds = frame.bounds();
    if !preview.pixels.covers(bounds, frame.scale()) {
        let preview = app.terminal.swap.as_mut().unwrap();
        if preview.landing.is_some() {
            app.terminal.swap = None;
        } else {
            preview.panes.clear();
        }
        return false;
    }
    frame.preview(&preview.pixels, bounds, bounds, 0.0, 1.0);
    draw_swap(app, frame);
    true
}

pub(in crate::view) fn draw_swap(app: &mut App, frame: &mut Frame<'_>) {
    if app.terminal.swap.is_none() {
        return;
    }
    let mouse = app.mouse();
    let radius = if app.terminal_split_cards() {
        RADIUS_ISLAND
    } else {
        0.0
    };
    let p = app.terminal_palette();
    let preview = app.terminal.swap.as_mut().unwrap();
    let Some(src) = preview.area(preview.source) else {
        return;
    };
    if !preview.pixels.covers(frame.bounds(), frame.scale()) {
        frame.capture_into(frame.bounds(), &mut preview.pixels);
    }
    let t = preview.slide();
    let dest = preview.target.and_then(|id| preview.area(id));
    let hole = dest.unwrap_or(src);
    let land = preview.landing.map_or(0.0, |c| c.progress());
    let lift = preview.lift.map_or(1.0, |c| c.progress());
    let bg = p.editor_bg.mix(p.frame_bg, 0.65);
    frame.rounded(src, radius, bg);
    for pane in &preview.panes {
        if pane.position(preview.target, t) > 0.0 || Some(pane.id) == preview.target {
            frame.rounded(pane.area, radius, bg);
        }
    }
    // 用两个简单的圆角填充画出落点，避免每帧生成描边路径和文字。
    frame.rounded(hole, radius, bg.mix(p.accent, 0.5));
    frame.rounded(
        hole.inset(1.0, 1.0),
        (radius - 1.0).max(0.0),
        bg.mix(p.accent, 0.06),
    );
    for pane in &preview.panes {
        let travel = pane.position(preview.target, t);
        if travel > 0.0 {
            frame.preview(
                &preview.pixels,
                pane.area,
                mix_rect(pane.area, src, travel),
                radius,
                1.0,
            );
        }
    }
    let rect = if preview.landing.is_some() {
        mix_rect(preview.floating, hole, land)
    } else {
        preview.floating = dragged(frame.bounds(), src, preview.grab, mouse, lift);
        preview.floating
    };
    let depth = lift * (1.0 - land);
    frame.shadow(
        rect,
        radius,
        14.0,
        4.0,
        p.shadow.alpha(p.shadow.a * depth),
        None,
    );
    frame.rounded(
        rect.inset(-1.0, -1.0),
        radius + 1.0,
        p.accent.alpha(0.56 * depth),
    );
    frame.preview(&preview.pixels, src, rect, radius, 1.0);
}
