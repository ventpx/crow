//! 按钮、分段选项及其状态。命令和焦点归调用方管理。

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Idle,
    Hovered,
    Disabled,
}

/// 一帧中的按钮。位置直接取自布局，图标、文字和可点击区域共用该矩形。
#[derive(Clone, Copy)]
pub(in crate::view) struct Button {
    pub(super) rect: Rect,
    state: State,
    selected: bool,
}

/// 操作按钮的语义决定底色和文字颜色。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::view) enum ButtonRole {
    Primary,
    PrimaryDestructive,
    Normal,
    Destructive,
}

impl Button {
    pub(in crate::view) fn new(rect: Rect, hovered: bool) -> Self {
        let state = if hovered { State::Hovered } else { State::Idle };
        Self {
            rect,
            state,
            selected: false,
        }
    }

    pub(in crate::view) fn enabled(mut self, enabled: bool) -> Self {
        if !enabled {
            self.state = State::Disabled;
        }
        self
    }

    pub(in crate::view) fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// 调用方只在按钮可用时登记命中区域。
    pub(in crate::view) fn hit(self) -> Option<Rect> {
        (self.state != State::Disabled).then_some(self.rect)
    }

    pub(super) fn center(self) -> (f32, f32) {
        center(self.rect)
    }

    fn ink(self, p: &Palette) -> Color {
        match self.state {
            State::Disabled => p.text_dim,
            State::Idle if !self.selected => p.text_muted,
            _ => p.text,
        }
    }

    fn background(self, frame: &mut Frame<'_>, p: &Palette, selected: Color, clip: Rect) {
        if self.selected {
            frame.rect_clipped(self.rect, RADIUS_ROW, selected, clip);
        }
        if self.state == State::Hovered {
            frame.rect_clipped(self.rect, RADIUS_ROW, p.hover, clip);
        }
    }

    /// 工具栏按钮。调用方可用返回的标准图标色，也可为特定操作指定颜色。
    pub(in crate::view) fn tool(self, frame: &mut Frame<'_>, p: &Palette, clip: Rect) -> Color {
        self.background(frame, p, p.selected_inactive, clip);
        self.ink(p)
    }

    /// 查找选项采用强调色。不可用时仍保留已选底色。
    pub(in crate::view) fn toggle(self, frame: &mut Frame<'_>, p: &Palette, clip: Rect) -> Color {
        self.background(frame, p, p.selected, clip);
        match self.state {
            State::Disabled => p.text_dim,
            _ if self.selected => p.accent,
            _ => p.text_muted,
        }
    }

    /// 凸起的选中段已由底槽绘制，只有其余段可以叠加悬停色。
    pub(in crate::view) fn segment(
        self,
        app: &App,
        frame: &mut Frame<'_>,
        label: &str,
        clip: Rect,
    ) {
        let p = &*app.palette;
        if self.state == State::Hovered && !self.selected {
            frame.rect_clipped(self.rect, RADIUS_ROW, p.hover, clip);
        }
        let w = frame.measure(Font::ui(app.fonts.ui_small), label);
        let at = (self.rect.x + (self.rect.w - w) / 2.0).round();
        ui_text_small(frame, app, at, self.rect, label, self.ink(p), clip);
    }

    /// 不可用的主按钮采用灰底淡字，和普通按钮一致。
    pub(in crate::view) fn action_colors(self, p: &Palette, role: ButtonRole) -> (Color, Color) {
        match (self.state, role) {
            (State::Disabled, _) => (p.hover, p.text_dim),
            (State::Hovered, ButtonRole::Primary) => (p.accent_fill.alpha(0.85), p.text_on_accent),
            (State::Idle, ButtonRole::Primary) => (p.accent_fill, p.text_on_accent),
            (State::Hovered, ButtonRole::PrimaryDestructive) => {
                (p.error.alpha(0.85), p.text_on_accent)
            }
            (State::Idle, ButtonRole::PrimaryDestructive) => (p.error, p.text_on_accent),
            (state, _) => {
                let fill = if state == State::Hovered {
                    p.selected_inactive
                } else {
                    p.hover
                };
                let ink = if role == ButtonRole::Destructive {
                    p.error
                } else {
                    p.text
                };
                (fill, ink)
            }
        }
    }

    pub(in crate::view) fn action(
        self,
        app: &App,
        frame: &mut Frame<'_>,
        text: &str,
        role: ButtonRole,
    ) {
        let (fill, ink) = self.action_colors(&app.palette, role);
        frame.rounded(self.rect, RADIUS_ROW, fill);
        let at = centered_label(frame, app, self.rect, text);
        ui_text(frame, app, at, self.rect, text, ink, self.rect);
    }
}

fn centered_label(frame: &mut Frame<'_>, app: &App, rect: Rect, text: &str) -> f32 {
    let w = frame.measure(Font::ui(app.fonts.ui), text);
    (center(rect).0 - w / 2.0).round()
}

/// 按文字定宽的对话框、提示框按钮的宽度（逻辑像素）：文字（字号 `size`）加两边的留白，不窄于
/// [`DIALOG_BUTTON_W`]。
pub(in crate::view) fn fitted_button_w(frame: &mut Frame<'_>, size: f32, text: &str) -> f32 {
    (frame.measure(Font::ui(size), text) + 2.0 * DIALOG_BUTTON_PAD).max(DIALOG_BUTTON_W)
}

/// 绘制显示进度的主按钮，文字居中：灰底上从左向右铺强调色，宽度占按钮的 `fraction`（0 到 1）。
///
/// 强调色上的文字用白色，其余部分用正文色，文字跨过进度的边界时两侧各自清晰。进行中的按钮不可按，
/// 不响应悬停。
pub(in crate::view) fn draw_progress_button(
    app: &App,
    frame: &mut Frame<'_>,
    rect: Rect,
    text: &str,
    fraction: f32,
) {
    let p = &*app.palette;
    frame.rounded(rect, RADIUS_ROW, p.hover);
    let split = (rect.x + rect.w * fraction.clamp(0.0, 1.0)).round();
    let filled = Rect::new(rect.x, rect.y, split - rect.x, rect.h);
    let rest = Rect::new(split, rect.y, rect.right() - split, rect.h);
    frame.rect_clipped(rect, RADIUS_ROW, p.accent_fill, filled);
    let at = centered_label(frame, app, rect, text);
    ui_text(frame, app, at, rect, text, p.text_on_accent, filled);
    ui_text(frame, app, at, rect, text, p.text, rest);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_actions_have_no_hit_or_hover_and_keep_their_bounds_when_enabled() {
        let rect = Rect::new(10.25, 8.5, 73.0, 25.0);
        for p in [&CROW_DAY, &CROW_NIGHT] {
            for hovered in [false, true] {
                let button = Button::new(rect, hovered);
                assert_eq!(button.hit(), Some(rect));
                let disabled = button.enabled(false);
                assert_eq!(disabled.hit(), None);
                assert_eq!(disabled.selected(true).ink(p), p.text_dim);
                for role in [
                    ButtonRole::Normal,
                    ButtonRole::Primary,
                    ButtonRole::Destructive,
                ] {
                    assert_eq!(disabled.action_colors(p, role), (p.hover, p.text_dim));
                }
                let (fill, ink) = button.action_colors(p, ButtonRole::Primary);
                assert_eq!(ink, p.text_on_accent);
                assert_eq!(
                    fill,
                    if hovered {
                        p.accent_fill.alpha(0.85)
                    } else {
                        p.accent_fill
                    }
                );
                assert_eq!(button.action_colors(p, ButtonRole::Destructive).1, p.error);
            }
        }
    }

    #[test]
    fn toggles_keep_selection_under_hover_and_respect_the_shared_clip() {
        let p = &CROW_NIGHT;
        let clip = Rect::new(4.0, 0.0, 12.0, 16.0);
        let rect = Rect::new(0.0, 0.0, 20.0, 16.0);
        let mut renderer = cpui_render::Renderer::offscreen(20.0, 16.0, 1.5, p.editor_bg).unwrap();
        for enabled in [false, true] {
            let button = Button::new(rect, true).selected(true).enabled(enabled);
            assert!(renderer.draw(|frame| {
                let ink = button.toggle(frame, p, clip);
                assert_eq!(ink, if enabled { p.accent } else { p.text_dim });
            }));
            let actual = renderer.snapshot().unwrap().pixels.clone();
            assert!(renderer.draw(|frame| {
                frame.rect_clipped(rect, RADIUS_ROW, p.selected, clip);
                if enabled {
                    frame.rect_clipped(rect, RADIUS_ROW, p.hover, clip);
                }
            }));
            assert_eq!(actual, renderer.snapshot().unwrap().pixels);
        }
    }
}
