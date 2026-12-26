//! 绘制各栏上的内置按钮，各栏使用同样的底色和悬停效果。

use crate::app::button_location::ButtonLocation;

use super::*;
use crate::app::bar_buttons::{BuiltinButton, PLACED, STATUS};

use crate::app::BarButtonId;

pub(super) fn draw_placed_buttons(
    app: &App,
    frame: &mut Frame<'_>,
    bar: ButtonLocation,
    area: Rect,
) {
    for (&rect, button) in app.layout.bar_buttons.iter().zip(&PLACED) {
        if button.bar == bar && rect.w > 0.0 {
            draw_builtin(app, frame, button, rect, area);
        }
    }
}

pub(super) fn draw_toolbar(app: &App, frame: &mut Frame<'_>) {
    let bar = app.layout.toolbar;
    if bar.h <= 0.0 {
        return;
    }
    let line = Rect::new(bar.x, bar.y, bar.w, 1.0_f32.min(bar.h));
    frame.rect(line, app.palette.separator);
    draw_placed_buttons(app, frame, ButtonLocation::Toolbar, bar);
}

/// 绘制内置按钮 `button`：出现、消失时图标和底色随比例淡入淡出，图标随之缩放。
fn draw_builtin(app: &App, frame: &mut Frame<'_>, button: &BuiltinButton, rect: Rect, clip: Rect) {
    let p = &*app.palette;
    let id = BarButtonId::Builtin(button.action);
    let hovered = button.present(app) && app.pointer.hover == Hover::BarButton(id);
    let look = (button.look)(app);
    let pressed = look.pressed || hovered && app.bar_button_pressed(id);
    let color = look.color.unwrap_or(match hovered {
        true => p.text,
        false => p.text_muted,
    });
    let (share, opacity) = button.reveal(app);
    frame.with_opacity(opacity, |frame| {
        draw_button(frame, p, rect, clip, hovered, pressed);
        let clip = rect.intersect(clip);
        (look.icon)(frame, center(rect), 0.6 + 0.4 * share, color, clip);
        if let Some(mark) = look.mark {
            let dot = Rect::new(rect.right() - 7.0, rect.y + 2.0, 5.0, 5.0);
            frame.rect_clipped(dot, 2.5, terminal::mark_color(p, mark), clip);
        }
    });
}

/// 从 `right` 起向左绘制状态栏上的内置按钮，返回响应点击的按钮及其区域。
pub(super) fn draw_status_builtins(
    app: &App,
    frame: &mut Frame<'_>,
    bar: Rect,
    right: &mut f32,
) -> Vec<(Rect, Action)> {
    let mut hits = Vec::new();
    for button in &STATUS {
        let (share, _) = button.reveal(app);
        if share <= 0.0 {
            continue;
        }
        let Some((pill, _)) = super::status::icon_slot(bar, right, share) else {
            continue;
        };
        draw_builtin(app, frame, button, pill, bar);
        if button.present(app) {
            hits.push((pill.intersect(bar), button.action));
        }
    }
    hits
}
