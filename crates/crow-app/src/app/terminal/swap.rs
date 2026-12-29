//! 拖动时只保留一张窗口快照，所有窗格共享它。松手时才交换终端。
use super::App;
use crate::app::animation::Clock;
use cpui_render::{Capture, Rect};
use std::time::Duration;

pub(crate) struct Pane {
    pub id: u16,
    pub area: Rect,
    pub from: f32,
}

pub(crate) struct Preview {
    pub source: u16,
    pub target: Option<u16>,
    pub panes: Vec<Pane>,
    pub pixels: Capture,
    pub grab: (f32, f32),
    pub lift: Option<Clock>,
    pub hover: Option<Clock>,
    pub landing: Option<Clock>,
    pub floating: Rect,
}

impl Preview {
    pub fn area(&self, id: u16) -> Option<Rect> {
        self.panes.iter().find(|p| p.id == id).map(|p| p.area)
    }

    pub fn slide(&self) -> f32 {
        let t = self.hover.map_or(1.0, |c| c.linear());
        t * t * (3.0 - 2.0 * t)
    }

    pub fn retarget(&mut self, target: Option<u16>, clock: Option<Clock>) {
        // 切换目标时保留每个窗格当前的位移，包括还没滑回原位的窗格。
        let t = self.slide();
        for pane in &mut self.panes {
            pane.from = pane.position(self.target, t);
        }
        self.target = target;
        self.hover = clock;
    }
}

impl Pane {
    pub fn position(&self, target: Option<u16>, t: f32) -> f32 {
        let end = if Some(self.id) == target { 1.0 } else { 0.0 };
        self.from + (end - self.from) * t
    }
}

impl App {
    pub(super) fn start_swap_preview(
        &mut self,
        source: u16,
        target: Option<u16>,
        start: bool,
        grab: (f32, f32),
    ) {
        if start {
            self.terminal.swap = Some(Box::new(Preview {
                source,
                target: None,
                panes: Vec::new(),
                pixels: Capture::default(),
                grab,
                lift: self.clock(Duration::from_millis(115)),
                hover: None,
                landing: None,
                floating: Rect::default(),
            }));
        }
        let hover = if start && target.is_none() {
            None
        } else {
            self.clock(Duration::from_millis(155))
        };
        if let Some(preview) = &mut self.terminal.swap {
            preview.retarget(target, hover);
        }
    }

    pub(super) fn land_swap_preview(&mut self) {
        let landing = self.clock(Duration::from_millis(160));
        if let Some(preview) = &mut self.terminal.swap
            && preview.floating.w > 0.0
            && preview.target.and_then(|id| preview.area(id)).is_some()
        {
            preview.landing = landing;
        }
    }
}
