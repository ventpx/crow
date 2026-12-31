//! 终端标签的拆分：一个标签里可以左右、上下拆分终端。
//!
//! 前台的终端占的那一块就是终端的内容区域（`App::terminal_content_card`），其余终端绘制、
//! 滚动时临时换到前台（[`App::with_terminal_pane`]）。

use super::split_layout::{PaneDivider, PaneGeometry, PaneLayout};
use super::*;
use crate::app::Hover;
use crate::app::workspace::panes::DIVIDER;

/// 拆分的终端最小的宽度（上下排时为终端区的高度，逻辑像素）：拖动分隔线时不再缩小。
///
/// 取自调参：约容纳十个字符或四行，窄到这里已无法正常使用。
const PANE_MIN: f32 = 80.0;

impl TermTab {
    /// 前台会话随鼠标移动，其他会话仍按布局的叶子顺序存放。
    fn swap_active_pane(&mut self, target: u16) {
        let Some(to) = self.pane_index(target) else {
            return;
        };
        let Some(split) = self.split.as_mut() else {
            return;
        };
        let from = split.at;
        if from == to {
            return;
        }
        let other = split.others.remove(to - usize::from(to > from));
        split.others.insert(from - usize::from(from > to), other);
        split.layout.swap_panes(self.id, target);
        split.at = to;
    }

    /// 把排列中的第 `at` 个终端换到前台，布局仍属于整个标签。
    pub(in crate::app) fn rotate_pane(&mut self, at: usize) {
        let Some(mut split) = self.split.take() else {
            return;
        };
        let at = at.min(split.others.len());
        if at != split.at {
            let other = at - usize::from(at > split.at);
            let next = split.others.remove(other);
            let parked = split.at - usize::from(at < split.at);
            split.others.insert(parked, std::mem::replace(self, next));
            split.at = at;
        }
        self.split = Some(split);
    }

    /// 当前终端的后面插入一个新 shell，新的 shell 成为前台。
    pub(in crate::app) fn insert_pane(&mut self, tab: TermTab, axis: Option<Axis>) {
        let mut old = std::mem::replace(self, tab);
        let mut split = old.split.take().unwrap_or_else(|| {
            Box::new(TermSplit {
                others: Vec::new(),
                at: 0,
                layout: PaneLayout::Pane(old.id),
            })
        });
        split.layout.insert(old.id, self.id, axis);
        split.others.insert(split.at, old);
        split.at += 1;
        self.split = Some(split);
    }

    /// 前台终端所在的一行或一列恢复平分，`dock_column` 为默认拆分当前是否上下排列。
    pub(super) fn even_panes(&mut self, dock_column: bool) {
        if let Some(split) = &mut self.split {
            split.layout.even(self.id, dock_column);
        }
    }

    pub(super) fn remove_pane(&mut self, id: u16) {
        if self.id == id {
            let at = self.pane_at();
            self.rotate_pane(if at + 1 < self.pane_count() {
                at + 1
            } else {
                at - 1
            });
        }
        let split = self.split.as_mut().expect("拆分过的终端");
        let at = split
            .others
            .iter()
            .position(|pane| pane.id == id)
            .expect("按编号找到的终端");
        split.others.remove(at);
        split.at -= usize::from(at < split.at);
        split.layout.remove(id);
        if split.others.is_empty() {
            self.split = None;
        }
    }
}

impl App {
    pub(crate) fn terminal_pane_geometry(&self) -> PaneGeometry {
        self.terminal
            .tab()
            .and_then(|tab| tab.split.as_ref())
            .map_or_else(PaneGeometry::default, |split| {
                split
                    .layout
                    .geometry(self.terminal_whole_card(), self.terminal_group_right())
            })
    }

    pub(crate) fn terminal_pane_dividers(&self) -> Vec<PaneDivider> {
        self.terminal_pane_geometry().dividers
    }

    pub(in crate::app) fn terminal_split_at(&self, x: f32, y: f32) -> Option<usize> {
        if !self.terminal_shown_at(x, y) {
            return None;
        }
        self.terminal_pane_dividers()
            .iter()
            .position(|d| d.hit(x, y))
    }

    /// 正被悬停或拖动的分隔线（见 [`Self::terminal_split_at`]）。
    pub(crate) fn active_terminal_split(&self) -> Option<usize> {
        match (self.pointer.hover, &self.pointer.drag) {
            (_, crate::app::Drag::TerminalSplit { index }) => Some(*index),
            (Hover::TerminalSplit(index), _) => Some(index),
            _ => None,
        }
    }

    /// 点按立即移动一个逻辑像素，长按从同一位置平滑起步。
    pub(super) fn resize_terminal_by(&mut self, column: bool, direction: f32) {
        self.terminal.key_resize = None;
        let Some((divider, to)) = self.resize_divider(column, direction) else {
            return;
        };
        self.apply_key_resize(divider, to);
        let now = Instant::now();
        self.terminal.key_resize = Some(KeyResize {
            divider,
            column,
            direction,
            begin: now + Duration::from_millis(140),
            last: now,
            remainder: 0.0,
        });
        self.request_redraw();
    }

    pub(in crate::app) fn advance_terminal_resize(&mut self, now: Instant) {
        let Some(mut held) = self.terminal.key_resize.take() else {
            return;
        };
        if self.pointer.modifiers != winit::keyboard::ModifiersState::SHIFT
            || !self
                .input
                .terminal_resize
                .as_ref()
                .is_some_and(|(id, _)| self.terminal.tab().is_some_and(|tab| tab.id == *id))
        {
            return;
        }
        // 对 smoothstep 速度曲线积分，按时间从 32 加速到 160 px/s，避免依赖刷新率。
        let distance = |at: Instant| {
            let seconds = at.saturating_duration_since(held.begin).as_secs_f32();
            let t = (seconds / 0.36).min(1.0);
            32.0 * seconds
                + 128.0 * (0.36 * t.powi(3) * (1.0 - 0.5 * t) + (seconds - 0.36).max(0.0))
        };
        // 丢帧后不追赶全部距离，避免突然跳动。
        held.remainder += (distance(now) - distance(held.last)).clamp(0.0, 5.0);
        held.last = now;
        let pixels = held.remainder.floor();
        if pixels > 0.0 {
            held.remainder -= pixels;
            let Some((divider, to)) = self.resize_divider(held.column, pixels * held.direction)
            else {
                return;
            };
            if divider != held.divider {
                return;
            }
            self.apply_key_resize(divider, to);
        }
        self.terminal.key_resize = Some(held);
    }

    fn apply_key_resize(&mut self, divider: ResizeDivider, to: f32) {
        match divider {
            ResizeDivider::Pane(_, index) => self.apply_terminal_split(index, to),
            ResizeDivider::Groups(a, b) => self.apply_terminal_group_split(a, b, to),
        }
    }

    /// 同一轴固定移动右边或下边的分隔线，靠边时改用左边或上边，反向按键可原路调回。
    fn resize_divider(&self, column: bool, delta: f32) -> Option<(ResizeDivider, f32)> {
        let resize = |divider, (first, second): (f32, f32), min: f32| {
            let size = first + second;
            if size < min * 2.0 {
                return None;
            }
            let next = (first + delta).clamp(min, size - min);
            ((next - first) * delta.signum() > 0.001).then_some((divider, next / size))
        };
        let tab = self.terminal.tab()?;
        let geometry = self.terminal_pane_geometry();
        if let Some(body) = geometry.bodies.get(tab.pane_at()) {
            let (start, end, center) = if column {
                (body.y, body.bottom(), body.x + body.w / 2.0)
            } else {
                (body.x, body.right(), body.y + body.h / 2.0)
            };
            for edge in [end + DIVIDER / 2.0, start - DIVIDER / 2.0] {
                let (x, y) = if column {
                    (center, edge)
                } else {
                    (edge, center)
                };
                if let Some((index, d)) = geometry
                    .dividers
                    .iter()
                    .enumerate()
                    .find(|(_, d)| d.column == column && d.line.contains(x, y))
                {
                    return resize(ResizeDivider::Pane(tab.id, index), d.pixels, PANE_MIN);
                }
            }
        }
        let group = self.terminal.group_at;
        let dock = self.terminal.group_dock(group);
        if self.dock_shown(dock).1 != column || self.shown_aux_tab_in(dock).is_some() {
            return None;
        }
        let groups: Vec<_> = self.terminal.dock_groups(dock).collect();
        let at = groups.iter().position(|&g| g == group)?;
        let i = at.min(groups.len().checked_sub(2)?);
        let card = self.terminal_dock_card(dock);
        let length = if column { card.h } else { card.w };
        let shares = self.terminal.dock_shares(dock);
        let scale = (length - DIVIDER * (groups.len() - 1) as f32) / shares.iter().sum::<f32>();
        resize(
            ResizeDivider::Groups(groups[i], groups[i + 1]),
            (shares[i] * scale, shares[i + 1] * scale),
            groups::GROUP_MIN,
        )
    }

    /// 把第 `index` 条分隔线拖到 `(x, y)`：两侧的终端重新分配它们合起来的大小，各自不小于
    /// [`PANE_MIN`]，其余终端不变。
    pub(in crate::app) fn drag_terminal_split(&mut self, index: usize, (x, y): (f32, f32)) {
        let dividers = self.terminal_pane_dividers();
        let Some(d) = dividers.get(index) else { return };
        let size = d.end - d.start - DIVIDER;
        if size >= PANE_MIN * 2.0 {
            let at = if d.column { y } else { x };
            let first = (at - d.start).clamp(PANE_MIN, size - PANE_MIN);
            self.set_terminal_split(index, first / size);
        }
    }

    pub(in crate::app) fn reset_terminal_split(&mut self, index: usize) {
        self.set_terminal_split(index, 0.5);
    }

    fn set_terminal_split(&mut self, index: usize, fraction: f32) {
        self.terminal.key_resize = None;
        self.apply_terminal_split(index, fraction);
        self.relayout();
        self.request_redraw();
    }

    fn apply_terminal_split(&mut self, mut index: usize, fraction: f32) {
        let dock_column = self.terminal_group_right();
        if let Some(split) = self.terminal.tab_mut().and_then(|tab| tab.split.as_mut()) {
            split.layout.resize(&mut index, fraction, dock_column);
        }
    }

    /// 当前标签中 `(x, y)` 所在的、不在前台的终端的位置；被浮层遮住或该处未显示当前终端时为
    /// `None`。
    pub(in crate::app) fn terminal_pane_at(&self, x: f32, y: f32) -> Option<usize> {
        if !self.terminal_shown_at(x, y) {
            return None;
        }
        let tab = self.terminal.tab().filter(|t| t.pane_count() > 1)?;
        let at = self
            .terminal_pane_geometry()
            .bodies
            .iter()
            .position(|body| body.contains(x, y))?;
        (at != tab.pane_at()).then_some(at)
    }

    /// 临时把当前标签中第 `at` 个终端换到前台，运行 `f`，再换回原来的。
    pub(crate) fn with_terminal_pane<T>(&mut self, at: usize, f: impl FnOnce(&mut App) -> T) -> T {
        let index = self.terminal.active;
        let Some(back) = self.terminal.tab().map(TermTab::pane_at) else {
            return f(self);
        };
        if at == back || index >= self.terminal.tabs.len() {
            return f(self);
        }
        self.rotate_terminal_pane(index, at);
        let result = f(self);
        self.rotate_terminal_pane(index, back);
        result
    }

    /// 把第 `index` 个标签中第 `at` 个终端换到前台，滚动条的显示状态跟着换。
    fn rotate_terminal_pane(&mut self, index: usize, at: usize) {
        let area = [crate::app::ScrollArea::Terminal];
        if let Some(tab) = self.terminal.tabs.get_mut(index) {
            self.scroll.bars.exchange(&mut tab.scrollbars, &area);
        }
        self.terminal.tabs[index].rotate_pane(at);
        if let Some(tab) = self.terminal.tabs.get_mut(index) {
            self.scroll.bars.exchange(&mut tab.scrollbars, &area);
        }
    }

    /// 把当前标签中第 `at` 个终端换到前台。
    pub(in crate::app) fn focus_terminal_pane(&mut self, at: usize) {
        let index = self.terminal.active;
        let Some(tab) = self.terminal.tab() else {
            return;
        };
        if at == tab.pane_at() || at >= tab.pane_count() {
            return;
        }
        self.blur_terminal_tab();
        self.rotate_terminal_pane(index, at);
        self.terminal.focus_sent = false;
        self.set_focus(Focus::Terminal);
        self.relayout();
        self.request_redraw();
    }

    /// 竖向列表里点了第 `index` 个标签中排在第 `at` 个的终端：切到这个标签，再把它换到前台。
    pub(in crate::app) fn select_terminal_pane(&mut self, index: usize, at: usize) {
        if index >= self.terminal.tabs.len() {
            return;
        }
        if index != self.terminal.active {
            self.activate_terminal_tab(index);
        }
        self.focus_terminal_pane(at);
        self.set_focus(Focus::Terminal);
        self.request_redraw();
    }

    /// 切到正在用的一栏中编号是 `id` 的终端，可以是拆分出的，返回它所在标签的序号。
    pub(in crate::app) fn select_terminal_id(&mut self, id: u16) -> Option<usize> {
        let index = self
            .terminal
            .tabs
            .iter()
            .position(|tab| tab.panes().any(|pane| pane.id == id))?;
        let tab = &self.terminal.tabs[index];
        let offset = tab.panes().position(|pane| pane.id == id)?;
        let pane = match offset {
            0 => tab.pane_at(),
            n => n - 1 + usize::from(n > tab.pane_at()),
        };
        self.select_terminal_pane(index, pane);
        Some(index)
    }

    /// 关掉第 `index` 个标签中排在第 `at` 个的终端（竖向列表里那一行的关闭按钮、中键），其余的
    /// 终端留在标签里；还在运行程序时按设置先确认。
    pub(in crate::app) fn close_terminal_pane_at(&mut self, index: usize, at: usize) {
        let Some(tab) = self.terminal.tabs.get(index) else {
            return;
        };
        let Some(pane) = tab.split_order().get(at).copied() else {
            return;
        };
        let busy = pane.busy().map(str::to_owned);
        self.confirm_terminal_close(pane.id, busy, false);
    }

    /// 点在当前标签里不在前台的终端上时那个终端的位置；按在分隔线上是调整大小，不换。
    pub(in crate::app) fn terminal_pane_to_focus(&self, x: f32, y: f32) -> Option<usize> {
        if self.terminal_split_at(x, y).is_some() {
            return None;
        }
        self.terminal_pane_at(x, y)
    }

    /// 点在当前标签里不在前台的终端上：把它换到前台。
    pub(in crate::app) fn focus_terminal_pane_at(&mut self, x: f32, y: f32) {
        if let Some(at) = self.terminal_pane_to_focus(x, y) {
            self.focus_terminal_pane(at);
        }
    }

    /// 只在垂直于移动方向的投影重叠时跨栏，先选最近的边，再选中心更对齐的窗格。
    pub(in crate::app) fn focus_terminal_direction(&mut self, axis: Axis, forward: bool) {
        let Some(tab) = self.terminal.tab() else {
            return;
        };
        let current = (self.terminal.group_at, tab.pane_at());
        let project = |r: Rect| match axis {
            Axis::Row => (r.x, r.right(), r.y, r.bottom()),
            Axis::Column => (r.y, r.bottom(), r.x, r.right()),
        };
        let (start, end, low, high) = project(
            self.terminal_pane_geometry()
                .bodies
                .get(current.1)
                .copied()
                .unwrap_or_else(|| self.terminal_whole_card()),
        );
        let mut best = None;
        for group in 0..self.terminal.group_count() {
            if !self.terminal_group_laid_out(group) || self.terminal.group_tabs(group).is_empty() {
                continue;
            }
            let bodies = self.with_terminal_group(group, |app| {
                let mut bodies = app.terminal_pane_geometry().bodies;
                if bodies.is_empty() {
                    bodies.push(app.terminal_whole_card());
                }
                bodies
            });
            for (pane, body) in bodies.into_iter().enumerate() {
                if (group, pane) == current || body.w <= 0.0 || body.h <= 0.0 {
                    continue;
                }
                let (a, b, c, d) = project(body);
                let gap = if forward { a - end } else { start - b };
                if gap < 0.0 || c >= high || d <= low {
                    continue;
                }
                let rank = (gap, ((c + d) - (low + high)).abs());
                if best.is_none_or(|(old, _, _)| rank < old) {
                    best = Some((rank, group, pane));
                }
            }
        }
        if let Some((_, group, pane)) = best {
            self.focus_terminal_group(group);
            self.focus_terminal_pane(pane);
        }
    }

    /// 前台换成当前标签里的下一个（`forward`）或上一个终端；到了一端时分栏的进相邻一栏，没有分栏
    /// 的回到另一端。
    pub(in crate::app) fn cycle_terminal_pane(&mut self, forward: bool) {
        let Some(tab) = self.terminal.tab() else {
            return;
        };
        let (n, at) = (tab.pane_count(), tab.pane_at());
        let inside = if forward { at + 1 < n } else { at > 0 };
        let groups = self.terminal.group_count();
        if !inside && groups > 1 {
            let now = self.terminal.group_at;
            for step in 1..groups {
                let next = if forward {
                    (now + step) % groups
                } else {
                    (now + groups - step) % groups
                };
                if !self.terminal.group_shown(next) || self.terminal.group_tabs(next).is_empty() {
                    continue;
                }
                self.focus_terminal_group(next);
                let n = self.terminal.tab().map_or(1, TermTab::pane_count);
                self.focus_terminal_pane(if forward { 0 } else { n - 1 });
                return;
            }
        }
        if n < 2 {
            return;
        }
        self.focus_terminal_pane(if forward {
            (at + 1) % n
        } else {
            (at + n - 1) % n
        });
    }

    /// 编号为 `id` 的标签能不能拆分：它前台的终端还在运行。
    pub(in crate::app) fn terminal_splittable(&self, id: u16) -> bool {
        let tab = self
            .terminal
            .tabs
            .iter()
            .flat_map(TermTab::panes)
            .find(|t| t.id == id);
        !self.terminal.crashed && tab.is_some_and(|t| t.ended.is_none())
    }

    /// 拆分当前的终端标签：新终端在当前终端的目录里启动，排在它后面；没有终端时新建一个。
    pub(in crate::app) fn split_terminal(&mut self, axis: Option<Axis>) {
        let Some(tab) = self.terminal.tab().filter(|t| t.ended.is_none()) else {
            return self.new_terminal_tab();
        };
        let (id, cwd) = (tab.id, tab.cwd.clone());
        self.terminal.split_into = Some((id, axis));
        self.new_terminal_tab_in(cwd);
    }
}

impl App {
    /// 跨停靠栏时只交换两个会话，拆分树留在各自栏内。
    pub(super) fn swap_terminal_panes(&mut self, group: usize, target: u16) {
        let t = &mut self.terminal;
        let Some(source) = t.tabs.get_mut(t.active) else {
            return;
        };
        if group == t.group_at {
            source.swap_active_pane(target);
        } else {
            let Some(dest) = t.groups.get_mut(group) else {
                return;
            };
            let Some(other) = dest.tabs.get_mut(dest.active) else {
                return;
            };
            let Some(at) = other.pane_index(target) else {
                return;
            };
            other.rotate_pane(at);
            if let Some(split) = &mut source.split {
                split.layout.replace(source.id, target);
            }
            if let Some(split) = &mut other.split {
                split.layout.replace(target, source.id);
            }
            std::mem::swap(&mut source.split, &mut other.split);
            std::mem::swap(source, other);
            // 当前会话没变，前台的滚动条也无需换出。
            t.swap_group(group);
            if let Some(hits) = self.hits.terminal_groups.get(group) {
                self.hits.terminal.clone_from(hits);
            }
        }
        self.relayout();
        self.remember_session();
        self.request_redraw();
    }
}
