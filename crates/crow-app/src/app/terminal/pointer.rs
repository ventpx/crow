//! 终端里的鼠标：选字、滚轮翻回滚缓冲，以及程序要了鼠标时上报给它。
//!
//! 程序开了鼠标上报（全屏程序）时，按键、拖动、滚轮都编码后发给程序；按住 ⇧ 时仍然由
//! 终端自己选字。没开时：单击拖动按字选、双击选词、三击选行，⇧ 单击扩展选区，⌥ 单击移动 shell
//! 的光标；滚轮在主屏上滚动回滚缓冲，在备用屏上（分页器）换成 ↑ ↓。

use winit::event::MouseButton;

use crow_pty::input::{self, Button, MouseAction};
use crow_pty::protocol::Modes;

use super::paste_preview::PasteAttachment;
use super::tab::{Point, Selection, Unit, ViewRow};
use super::{App, Focus};
use crate::app::Drag;

/// 命令块上可以点的地方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlockHit {
    /// 吸顶的命令行。
    Sticky,
    /// 第几个块的色带（或者它折起的那一行）。
    Band(usize),
}

impl App {
    /// 窗口坐标落在第几个显示行（超出内容区域的夹到边上）。
    fn terminal_display_row(&self, y: f32) -> u64 {
        let view = self.terminal_view();
        let (first, origin) = self.terminal_origin();
        let y = y.clamp(view.y, (view.bottom() - 0.5).max(view.y));
        first
            + ((y - origin) / self.fonts.terminal_line_height)
                .floor()
                .max(0.0) as u64
    }

    /// 窗口坐标 `y` 是否落在吸顶行上。
    fn terminal_on_sticky(&self, y: f32) -> bool {
        let band = self.terminal_sticky_band();
        let sticky = self.terminal.tab().is_some_and(|t| t.sticky().is_some());
        sticky && y < band.bottom()
    }

    /// 窗口坐标 `y` 上显示的是不是终端里的一行字：吸顶的命令行和折起的那一行不是。
    pub(in crate::app) fn terminal_shows_line(&self, y: f32) -> bool {
        let Some(tab) = self.terminal.tab() else {
            return false;
        };
        if self.terminal_on_sticky(y) {
            return false;
        }
        matches!(
            tab.row_at(self.terminal_display_row(y)),
            Some(ViewRow::Line(_))
        )
    }

    /// 返回活动终端可见行上的已知附件，以及在窗口坐标中可见的标记矩形。
    pub(in crate::app) fn terminal_attachment_at(
        &self,
        x: f32,
        y: f32,
    ) -> Option<(&PasteAttachment, cpui_render::Rect)> {
        if !self.window.focused
            || !self.cursor_inside()
            || self.focus != Focus::Terminal
            || self.dragging()
            || self.settings.open
            || self.settings.motion.is_some()
            || self.overlays.form_dialog.is_some()
            || self.overlays.picker.open
            || self.preview.markdown.diagram.is_some()
        {
            return None;
        }
        let tab = self.terminal.tab()?;
        if tab.ended.is_some() || self.terminal.borrowed() || self.terminal.error.is_some() {
            return None;
        }
        let view = self.terminal_view();
        if !view.contains(x, y) || self.terminal_on_sticky(y) {
            return None;
        }

        let grid = self.terminal_grid();
        let cell = self.metrics.terminal_cell;
        let col = ((x - grid.x) / cell).floor() as usize;
        let cols = usize::from(tab.size.cols);
        if col >= cols {
            return None;
        }
        let height = self.fonts.terminal_line_height;
        let (first, origin) = self.terminal_origin();
        let row = ((y - origin) / height).floor();
        if row < 0.0 {
            return None;
        }
        let ViewRow::Line(line) = tab.row_at(first + row as u64)? else {
            return None;
        };
        let (attachment, columns) = tab.paste_attachment_at(line, col)?;
        let rect = cpui_render::Rect::new(
            grid.x + columns.start as f32 * cell,
            origin + row * height,
            (columns.end.min(cols) - columns.start) as f32 * cell,
            height,
        )
        .intersect(view);
        (rect.contains(x, y) && self.terminal_group_focused_at(x, y)).then_some((attachment, rect))
    }

    /// 窗口坐标落在屏幕的哪一格：（屏幕上的行，格），超出网格的夹到边上，上报给程序用。
    ///
    /// 往上翻着、或者落在回滚缓冲的行上时没有对应的屏幕行，返回 `None`。
    fn terminal_cell(&self, x: f32, y: f32) -> Option<(u16, u16)> {
        let tab = self.terminal.tab()?;
        let grid = self.terminal_grid();
        let col = ((x - grid.x) / self.metrics.terminal_cell).floor().max(0.0) as usize;
        let cols = usize::from(tab.size.cols).max(1);
        let line = match tab.row_at(self.terminal_display_row(y))? {
            ViewRow::Line(line) => line,
            ViewRow::Fold(..) => return None,
        };
        let row = line.checked_sub(tab.history.1)?;
        Some((row as u16, col.min(cols - 1) as u16))
    }

    /// 窗口坐标对应的选区位置。
    ///
    /// `between` 为真时取两格之间的那条缝（按字选时用，鼠标过了一格的
    /// 一半才算选上它），并避开宽字符的中间：一个汉字要么整字选中，要么不选。
    /// 否则取所在的那一格。网格下面没有内容的地方算最后一行；吸顶的命令行
    /// 盖着的那一行看不见，算它下面一行。
    pub(super) fn terminal_point(&self, x: f32, y: f32, between: bool) -> Option<Point> {
        let tab = self.terminal.tab()?;
        let grid = self.terminal_grid();
        let y = if self.terminal_on_sticky(y) {
            self.terminal_sticky_band().bottom()
        } else {
            y
        };
        let cells = (x - grid.x) / self.metrics.terminal_cell;
        let last = tab.display_len().checked_sub(1)?;
        let row = tab.row_at(self.terminal_display_row(y).min(last))?;
        let line = row.line(tab);
        let col = if between {
            tab.char_boundary(line, cells)
        } else {
            cells.floor().max(0.0) as usize
        }
        .min(usize::from(tab.size.cols));
        Some(Point { line, col })
    }

    /// 窗口坐标落在命令块的哪个可以点的地方：吸顶的命令行、色带（网格左边）、折起的那一行。
    pub(in crate::app) fn terminal_block_hit(&self, x: f32, y: f32) -> Option<BlockHit> {
        let tab = self.terminal.tab()?;
        let view = self.terminal_view();
        if y < view.y || y >= view.bottom() || x >= view.right() {
            return None;
        }
        if self.terminal_on_sticky(y) {
            return Some(BlockHit::Sticky);
        }
        let block = match tab.row_at(self.terminal_display_row(y))? {
            ViewRow::Fold(block, _) => block,
            ViewRow::Line(line) if x < view.x => tab.block_at(line)?,
            ViewRow::Line(_) => return None,
        };
        tab.blocks[block]
            .output
            .is_some()
            .then_some(BlockHit::Band(block))
    }

    /// 窗口坐标所在的、已经运行过的命令块的编号：吸顶的那一行算它那个块，折起的那一行算被折起
    /// 的块，其余按所在的行。
    ///
    /// 右键菜单用。
    pub(in crate::app) fn terminal_block_under(&self, x: f32, y: f32) -> Option<u32> {
        let tab = self.terminal.tab()?;
        let view = self.terminal_view();
        if y < view.y || y >= view.bottom() || x >= view.right() {
            return None;
        }
        let block = match tab.sticky().filter(|_| self.terminal_on_sticky(y)) {
            Some(block) => block,
            None => match tab.row_at(self.terminal_display_row(y))? {
                ViewRow::Fold(block, _) => block,
                ViewRow::Line(line) => tab.block_at(line)?,
            },
        };
        let block = &tab.blocks[block];
        block.output.is_some().then_some(block.id)
    }

    /// 点在命令块上：吸顶的命令行跳回那条命令，色带和折起的那一行折起、展开。
    ///
    /// 处理了返回真。
    fn terminal_block_click(&mut self, x: f32, y: f32) -> bool {
        match self.terminal_block_hit(x, y) {
            Some(BlockHit::Sticky) => {
                if let Some(tab) = self.terminal.tab_mut()
                    && let Some(block) = tab.sticky()
                {
                    let prompt = tab.blocks[block].prompt;
                    tab.jump = Some(tab.blocks[block].id);
                    tab.scroll_to(prompt, 0);
                }
                self.fetch_terminal_history();
                self.request_redraw();
                true
            }
            Some(BlockHit::Band(block)) => {
                self.click_terminal_band(block);
                true
            }
            None => false,
        }
    }

    /// 程序当前是否需要鼠标：开了鼠标上报、没按住 ⇧。
    fn terminal_reports_mouse(&self) -> bool {
        !self.pointer.modifiers.shift_key()
            && self
                .terminal
                .tab()
                .is_some_and(|t| t.ended.is_none() && input::wants_mouse(t.modes))
    }

    /// 坐标 `(x, y)` 所在终端当前是否需要鼠标：开了鼠标上报、没按住 ⇧。
    pub(in crate::app) fn terminal_reports_mouse_at(&self, x: f32, y: f32) -> bool {
        if self.pointer.modifiers.shift_key() {
            return false;
        }
        let tab = match self.terminal_group_at(x, y) {
            Some(at) if at != self.terminal.group_at => self
                .terminal
                .groups
                .get(at)
                .and_then(|group| group.tabs.get(group.active)),
            _ => self.terminal.tab(),
        };
        tab.is_some_and(|t| t.ended.is_none() && input::wants_mouse(t.modes))
    }

    /// 把一次鼠标事件上报给程序。
    fn report_terminal_mouse(&mut self, button: Button, action: MouseAction, (x, y): (f32, f32)) {
        let Some(cell) = self.terminal_cell(x, y) else {
            return;
        };
        let Some(modes) = self.terminal.tab().map(|t| t.modes) else {
            return;
        };
        let mods = self.terminal_mods();
        let mut bytes = Vec::new();
        if input::mouse(button, action, (cell.1, cell.0), mods, modes, &mut bytes) {
            self.terminal_input(bytes);
        }
        self.terminal.last_mouse_cell = Some(cell);
    }

    /// 在终端的网格上按下鼠标键。
    pub(in crate::app) fn terminal_mouse_down(&mut self, x: f32, y: f32, button: MouseButton) {
        self.set_focus(Focus::Terminal);
        self.reset_blink();
        self.request_redraw();
        let mods = self.pointer.modifiers;
        if button == MouseButton::Left
            && mods.alt_key()
            && !mods.shift_key()
            && !mods.control_key()
            && !mods.super_key()
            && let Some(tab) = self.terminal.tab()
            && (tab.pane_count() > 1
                || (self.terminal.editor_document().is_none()
                    && self.terminal.panel_groups().count() > 1))
        {
            let source = tab.id;
            self.terminal.swap = None;
            self.pointer.drag = Drag::TerminalSwap {
                source,
                from: (x, y),
                moving: false,
                target: None,
            };
            return;
        }
        self.terminal_press(x, y, button);
    }

    fn terminal_press(&mut self, x: f32, y: f32, button: MouseButton) {
        // ⌘ 单击链接（程序要了鼠标时也是）。
        if button == MouseButton::Left
            && self.open_terminal_link(self.pointer.modifiers.shift_key())
        {
            return;
        }
        if self.terminal_reports_mouse() {
            let button = match button {
                MouseButton::Left => Button::Left,
                MouseButton::Middle => Button::Middle,
                MouseButton::Right => Button::Right,
                _ => return,
            };
            self.report_terminal_mouse(button, MouseAction::Press, (x, y));
            self.pointer.drag = Drag::TerminalMouse(button);
            return;
        }
        if button != MouseButton::Left || self.terminal_block_click(x, y) {
            return;
        }
        if self.pointer.modifiers.alt_key() && self.move_shell_cursor(x, y) {
            return;
        }
        // ⇧ 单击：保留选区起点，把终点移到点击处，之后可以继续拖动。
        if self.pointer.modifiers.shift_key()
            && let Some(head) = self.terminal_point(x, y, true)
            && let Some(selection) = self.terminal.tab_mut().and_then(|t| t.selection.as_mut())
        {
            selection.head = head;
            self.pointer.drag = Drag::TerminalSelect;
            return;
        }
        let unit = match self.click_count(x, y) {
            1 => Unit::Char,
            2 => Unit::Word,
            _ => Unit::Line,
        };
        let Some(anchor) = self.terminal_point(x, y, unit == Unit::Char) else {
            return;
        };
        if let Some(tab) = self.terminal.tab_mut() {
            tab.selection = Some(Selection {
                anchor,
                head: anchor,
                unit,
            });
        }
        self.pointer.drag = Drag::TerminalSelect;
    }

    /// 按着键拖动：选字时扩选区（拖出网格上下时一次翻一行），上报时报拖动。
    pub(in crate::app) fn terminal_mouse_drag(&mut self, x: f32, y: f32) {
        match self.pointer.drag {
            Drag::TerminalMouse(button) => {
                if self.terminal_cell(x, y) != self.terminal.last_mouse_cell {
                    self.report_terminal_mouse(button, MouseAction::Motion, (x, y));
                }
            }
            Drag::TerminalSelect => {
                self.terminal_drag_scroll(y);
                let between = self
                    .terminal
                    .tab()
                    .and_then(|t| t.selection)
                    .is_some_and(|s| s.unit == Unit::Char);
                if let Some(head) = self.terminal_point(x, y, between)
                    && let Some(selection) =
                        self.terminal.tab_mut().and_then(|t| t.selection.as_mut())
                {
                    selection.head = head;
                }
                self.request_redraw();
            }
            _ => {}
        }
    }

    /// 拖选时鼠标位于内容区上下之外：按超出的距离滚动回滚缓冲，滚动量按经过的时间计算。
    ///
    /// 鼠标静止时仍逐帧滚动（[`App::drag_autoscrolling`]），速度不受鼠标事件频率影响。
    fn terminal_drag_scroll(&mut self, y: f32) {
        let view = self.terminal_view();
        let outside = if y < view.y {
            view.y - y
        } else if y >= view.bottom() {
            view.bottom() - y
        } else {
            0.0
        };
        if outside == 0.0 {
            self.pointer.drag_scrolled_at = None;
            return;
        }
        let lines = self.drag_scroll_lines(outside.abs() / self.fonts.terminal_line_height);
        if let Some(tab) = self.terminal.tab_mut() {
            let (position, _) = tab.scroll_position();
            tab.set_scroll_position(position + f64::from(lines.copysign(outside)));
        }
        self.fetch_terminal_history();
    }

    /// ⌥ 单击：发送相应次数的方向键，把 shell 的光标移到点击处；已处理时返回真。
    ///
    /// 仅在光标确定位于输入行时生效：有 shell 集成、最后一个块尚未运行、点击处与光标同行。软换行的
    /// 输入和提示符不做特殊处理，方向键越界时由 shell 忽略。
    fn move_shell_cursor(&mut self, x: f32, y: f32) -> bool {
        let Some(point) = self.terminal_point(x, y, true) else {
            return false;
        };
        let Some(tab) = self.terminal.tab() else {
            return false;
        };
        let at_prompt = tab
            .blocks
            .last()
            .is_some_and(|block| block.output.is_none());
        let line = tab.history.1 + u64::from(tab.cursor.row);
        if !at_prompt
            || tab.modes.has(Modes::ALT_SCREEN)
            || tab.ended.is_some()
            || point.line != line
        {
            return false;
        }
        let Some(row) = tab.rows.get(usize::from(tab.cursor.row)) else {
            return false;
        };
        let (key, count) = input::cursor_steps(&row.text, usize::from(tab.cursor.col), point.col);
        let (modes, keyboard) = (tab.modes, tab.keyboard);
        let mut bytes = Vec::new();
        for _ in 0..count {
            input::encode(key, input::Mods::default(), modes, keyboard, &mut bytes);
        }
        self.terminal_input(bytes);
        true
    }

    /// 没按键时在网格上移动：程序要了所有移动（1003）时上报，同一格里不重复报。
    pub(in crate::app) fn terminal_mouse_hover(&mut self, x: f32, y: f32) {
        let wants = self
            .terminal
            .tab()
            .is_some_and(|t| t.modes.has(Modes::MOUSE_MOTION));
        if wants
            && self.terminal_reports_mouse()
            && self.terminal_cell(x, y) != self.terminal.last_mouse_cell
        {
            self.report_terminal_mouse(Button::None, MouseAction::Motion, (x, y));
        }
    }

    /// 松开鼠标键：上报松开；选字时什么也没选上（单击）就清掉选区。
    pub(in crate::app) fn terminal_mouse_up(&mut self) {
        match self.pointer.drag {
            Drag::TerminalMouse(button) => {
                self.report_terminal_mouse(button, MouseAction::Release, self.pointer.mouse);
            }
            Drag::TerminalSelect => {
                if let Some(tab) = self.terminal.tab_mut()
                    && tab.selection_range().is_none()
                {
                    tab.selection = None;
                } else if self.config.terminal_copy_on_select == Some(true) {
                    self.terminal_copy(false);
                }
                self.request_redraw();
            }
            _ => {}
        }
    }

    /// 滚轮在终端上（`dy` 是逻辑像素，正数往上）。
    ///
    /// 翻回滚缓冲时按像素移动；上报给程序、改发方向键时攒够一行才发一次。
    pub(in crate::app) fn terminal_wheel(&mut self, dy: f32, speed: f32) {
        let line_height = self.fonts.terminal_line_height;
        let reports = self.terminal_reports_mouse();
        let Some(tab) = self.terminal.tab_mut() else {
            return;
        };
        if !reports && !tab.modes.has(Modes::ALT_SCREEN) {
            let (position, _) = tab.scroll_position();
            tab.set_scroll_position(position + f64::from(dy / line_height));
            self.fetch_terminal_history();
            self.request_redraw();
            return;
        }
        tab.scroll_rest += dy / line_height;
        let lines = tab.scroll_rest.trunc();
        tab.scroll_rest -= lines;
        let lines = lines as isize;
        if lines == 0 {
            return;
        }
        let modes = tab.modes;
        let mouse = if reports {
            let (x, y) = self.pointer.mouse;
            let Some(cell) = self.terminal_cell(x, y) else {
                return;
            };
            self.terminal.last_mouse_cell = Some(cell);
            Some(((cell.1, cell.0), self.terminal_mods()))
        } else {
            None
        };
        let bytes = wheel_input(lines, speed, modes, mouse);
        if !bytes.is_empty() {
            self.terminal_input(bytes);
        }
    }
}

/// 滚动量已乘过倍率。把同一次滚动的上报合并写入，避免每一行都唤醒终端。
fn wheel_input(
    lines: isize,
    speed: f32,
    modes: Modes,
    mouse: Option<((u16, u16), input::Mods)>,
) -> Vec<u8> {
    let mut bytes = Vec::new();
    if let Some((cell, mut mods)) = mouse {
        // Alt 用于加速时，CLI 收到普通滚轮；1× 时仍可使用程序的 Alt 快捷键。
        if speed > 1.0 {
            mods.alt = false;
        }
        let button = if lines > 0 {
            Button::WheelUp
        } else {
            Button::WheelDown
        };
        input::mouse(button, MouseAction::Press, cell, mods, modes, &mut bytes);
    } else if modes.has(Modes::ALT_SCROLL) {
        let key = if lines > 0 {
            input::Key::Up
        } else {
            input::Key::Down
        };
        input::encode(key, input::Mods::default(), modes, 0, &mut bytes);
    }
    // 保留每次最多处理十个原始行的限制，避免截断加速后的一格滚动。
    bytes.repeat(lines.unsigned_abs().min(10 * speed as usize))
}

impl App {
    fn swap_target(&mut self, source: u16, x: f32, y: f32) -> Option<(usize, u16)> {
        if self.panel_covers(x, y)
            || self.modal_open()
            || self.terminal_group_split_at(x, y).is_some()
            || self.terminal.tab()?.id != source
        {
            return None;
        }
        let group = self.terminal_drop_group(x, y)?;
        if group != self.terminal.group_at
            && (self.terminal.editor_document().is_some()
                || self.terminal.editor_at(group).is_some())
        {
            return None;
        }
        self.with_terminal_group(group, |app| {
            if app.terminal_find_bar().is_some_and(|r| r.contains(x, y)) {
                return None;
            }
            let tab = app.terminal.tab()?;
            let id = if tab.pane_count() > 1 {
                let geometry = app.terminal_pane_geometry();
                if geometry.dividers.iter().any(|d| d.hit(x, y)) {
                    return None;
                }
                let at = geometry
                    .bodies
                    .iter()
                    .position(|body| body.contains(x, y))?;
                if at == tab.pane_at() && (tab.id == source || !app.terminal_view().contains(x, y))
                {
                    return None;
                }
                tab.pane_by_index(at)?.id
            } else if app.terminal_view().contains(x, y) {
                tab.id
            } else {
                return None;
            };
            (id != source).then_some((group, id))
        })
    }

    pub(in crate::app) fn drag_terminal_swap(&mut self, x: f32, y: f32) {
        let Drag::TerminalSwap {
            source,
            from,
            moving,
            target,
        } = self.pointer.drag
        else {
            return;
        };
        if !moving && (x - from.0).hypot(y - from.1) < 5.0 {
            return;
        }
        // 同一目标内部的高频指针事件复用已命中的窗格。边缘和松手仍完整校验。
        if let Some((_, id)) = target
            && let Some(rect) = self.terminal.swap.as_ref().and_then(|s| s.area(id))
            && rect.inset(4.0, 4.0).contains(x, y)
            && self.terminal.find.is_none()
        {
            self.request_redraw();
            return;
        }
        let next = self.swap_target(source, x, y);
        self.request_redraw();
        if !moving || next != target {
            self.start_swap_preview(source, next.map(|(_, id)| id), !moving, from);
            self.pointer.drag = Drag::TerminalSwap {
                source,
                from,
                moving: true,
                target: next,
            };
            self.update_cursor_icon();
        }
    }

    pub(in crate::app) fn release_terminal_swap(&mut self, button: MouseButton) {
        let Drag::TerminalSwap {
            source,
            from,
            moving,
            target,
        } = self.pointer.drag
        else {
            return;
        };
        self.pointer.drag = Drag::None;
        self.request_redraw();
        if button != MouseButton::Left || self.terminal.tab().is_none_or(|t| t.id != source) {
            return;
        }
        let (x, y) = self.pointer.mouse;
        if !moving && (x - from.0).hypot(y - from.1) < 5.0 {
            // Alt 单击仍然移动命令行光标，或将按下、松开发给终端程序。
            self.terminal_press(from.0, from.1, button);
        } else if let Some((group, id)) = target
            && self.swap_target(source, x, y) == target
        {
            self.land_swap_preview();
            self.swap_terminal_panes(group, id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accelerated_wheel_sends_plain_reports_and_keeps_other_modifiers() {
        let modes = Modes(Modes::MOUSE_PRESS | Modes::MOUSE_SGR);
        let mut mods = input::Mods {
            alt: true,
            ..Default::default()
        };
        let mouse = Some(((2, 4), mods));
        assert_eq!(
            wheel_input(8, 8.0, modes, mouse),
            b"\x1b[<64;3;5M".repeat(8)
        );
        assert_eq!(wheel_input(-1, 1.0, modes, mouse), b"\x1b[<73;3;5M");
        mods.ctrl = true;
        assert_eq!(
            wheel_input(-4, 4.0, modes, Some(((2, 4), mods))),
            b"\x1b[<81;3;5M".repeat(4)
        );
    }

    #[test]
    fn accelerated_alternate_scroll_does_not_clip_a_notch_or_force_disabled_input() {
        let modes = Modes(Modes::ALT_SCREEN | Modes::ALT_SCROLL);
        assert_eq!(wheel_input(24, 8.0, modes, None), b"\x1b[A".repeat(24));
        assert_eq!(wheel_input(-45, 15.0, modes, None), b"\x1b[B".repeat(45));
        assert_eq!(wheel_input(100, 1.0, modes, None), b"\x1b[A".repeat(10));
        assert!(wheel_input(5, 5.0, Modes(Modes::ALT_SCREEN), None).is_empty());
    }
}
