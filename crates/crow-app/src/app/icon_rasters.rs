//! 内置文档图标的后台光栅化和有界缓存。
use super::App;
use crow_preview::{image::Pixels, svg::Drawing};
use std::{collections::HashSet, sync::Arc};

pub(super) struct Icon {
    id: u64,
    drawing: Drawing,
}

impl Icon {
    pub(super) fn parse(text: &str) -> Option<Arc<Self>> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let drawing = Drawing::parse_icon(text).ok()?;
        if !drawing.width.is_finite()
            || !drawing.height.is_finite()
            || drawing.storage() > 512 * 1024
        {
            return None;
        }
        Some(Arc::new(Self {
            id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            drawing,
        }))
    }

    pub(super) fn mask(&self, edge: u32) -> Arc<Pixels> {
        let svg = &self.drawing;
        let longest = svg.width.max(svg.height);
        let dimension = |side: f32| ((side / longest) * edge as f32).round().max(1.0) as u32;
        Arc::new(svg.render(dimension(svg.width), dimension(svg.height)))
    }

    pub(super) fn natural(self: &Arc<Self>, app: &App, edge: u32) -> Option<Arc<Pixels>> {
        let cache = app.icon_rasters.get_or_init(Default::default);
        let edge = edge.clamp(1, 256);
        let key = (self.id, edge);
        let mut store = cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let rasters = &mut *store;
        let frame = app.frame.presented;
        if let Some(entry) = rasters.ready.get_mut(&key) {
            entry.frame = frame;
            return Some(entry.pixels.clone());
        }
        if rasters.pending.len() >= 4 || rasters.pending.contains(&key) {
            return None;
        }
        let cost = 512 + edge as usize * edge as usize * 8;
        if !rasters.reserve(key, frame, cost) {
            return None;
        }
        let window = app.window.handle.as_ref().map(Arc::downgrade);
        rasters.pending.insert(key);
        let cache = Arc::clone(cache);
        let icon = self.clone();
        crow_editor::background::spawn(move || {
            let pixels = icon.mask(edge);
            let mut rasters = cache
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            rasters.pending.remove(&key);
            rasters.ready.insert(
                key,
                Raster {
                    pixels,
                    cost,
                    frame,
                },
            );
            drop(rasters);
            if let Some(window) = window.and_then(|w| w.upgrade()) {
                window.request_redraw();
            }
        });
        None
    }
}
type RasterKey = (u64, u32);
#[derive(Debug)]
struct Raster {
    pixels: Arc<Pixels>,
    cost: usize,
    frame: usize,
}

#[derive(Debug, Default)]
pub(in crate::app) struct Rasters {
    ready: std::collections::HashMap<RasterKey, Raster>,
    order: std::collections::VecDeque<RasterKey>,
    pending: HashSet<RasterKey>,
    bytes: usize,
}

impl Rasters {
    /// 按正方形上界预留两份像素，保留本帧和上一帧访问的条目。
    fn reserve(&mut self, key: RasterKey, frame: usize, cost: usize) -> bool {
        for _ in 0..self.order.len().min(32) {
            if self.bytes + cost <= 32 << 20 {
                break;
            }
            let Some(old) = self.order.pop_front() else {
                break;
            };
            if let Some(raster) = self.ready.get(&old)
                && frame.saturating_sub(raster.frame) > 1
            {
                self.bytes -= raster.cost;
                self.ready.remove(&old);
            } else {
                self.order.push_back(old);
            }
        }
        if self.bytes + cost > 32 << 20 {
            return false;
        }
        self.bytes += cost;
        self.order.push_back(key);
        true
    }
}
