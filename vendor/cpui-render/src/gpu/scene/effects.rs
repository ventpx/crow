//! Pixel-exact effects recorded without rasterization.

use std::sync::{Arc, OnceLock};

use super::{Draw, PixelRect, Scene};

#[derive(Clone)]
pub(crate) struct CapturedPixels {
    pub(in crate::gpu) area: PixelRect,
    pub(super) storage: Arc<OnceLock<(wgpu::Device, wgpu::Buffer)>>,
}

impl CapturedPixels {
    pub(in crate::gpu) fn words(&self) -> u32 {
        let [left, top, right, bottom] = self.area;
        (right - left) as u32 * (bottom - top) as u32
    }

    pub(in crate::gpu) fn buffer(&self, device: &wgpu::Device) -> Option<&wgpu::Buffer> {
        let (owner, buffer) = self.storage.get()?;
        (owner == device).then_some(buffer)
    }

    pub(in crate::gpu) fn allocate(&self, device: &wgpu::Device) {
        self.storage.get_or_init(|| {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("CPUI retained capture"),
                size: u64::from(self.words()) * 4,
                usage: wgpu::BufferUsages::COPY_SRC
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            });
            (device.clone(), buffer)
        });
    }
}

pub(in crate::gpu) struct CaptureCut {
    pub(in crate::gpu) before: usize,
    pub(in crate::gpu) pixels: CapturedPixels,
}

pub(in crate::gpu) struct CaptureSource {
    pub(in crate::gpu) offset: u32,
    pub(in crate::gpu) pixels: CapturedPixels,
}

impl Scene {
    /// Records opaque equal-sized cells with the first color at the area's origin.
    pub fn checker(&mut self, area: PixelRect, clip: PixelRect, cell: u32, colors: [u32; 2]) {
        self.draws.push(Draw {
            area,
            clip,
            operation: [colors[0], 8, colors[1], cell.max(1)],
            settings: [0.0; 4],
        });
    }

    pub(crate) fn capture(&mut self, area: PixelRect) -> Option<(PixelRect, CapturedPixels)> {
        let (width, height) = (self.target.0 as i32, self.target.1 as i32);
        let area = [
            area[0].clamp(0, width),
            area[1].clamp(0, height),
            area[2].clamp(0, width),
            area[3].clamp(0, height),
        ];
        let words = u32::try_from(area[2] - area[0])
            .ok()?
            .checked_mul(u32::try_from(area[3] - area[1]).ok()?)?;
        if words == 0 {
            return None;
        }
        let pixels = CapturedPixels {
            area,
            storage: Arc::new(OnceLock::new()),
        };
        self.cuts.push(CaptureCut {
            before: self.draws.len(),
            pixels: pixels.clone(),
        });
        Some((area, pixels))
    }

    pub(crate) fn blur_backdrop(
        &mut self,
        capture: &CapturedPixels,
        area: PixelRect,
        clip: PixelRect,
        radius: f32,
        spread: i32,
        opacity: f32,
    ) {
        if let Some(offset) = self.capture_source(capture) {
            let bounds = self.data.len() as u32;
            self.data.extend(capture.area.map(|v| v as u32));
            self.draws.push(Draw {
                area,
                clip,
                operation: [0, 16, offset, bounds],
                settings: [radius, spread as f32, opacity, 0.0],
            });
        }
    }

    pub(crate) fn restore(&mut self, capture: &CapturedPixels, tint: u32) {
        if let Some(offset) = self.capture_source(capture) {
            self.draws.push(Draw {
                area: capture.area,
                clip: capture.area,
                operation: [tint, 9, offset, 0],
                settings: [0.0; 4],
            });
        }
    }

    pub(crate) fn blend(
        &mut self,
        capture: &CapturedPixels,
        opacity: f32,
        scale: f32,
        radius: f32,
    ) {
        let area = capture.area;
        if area[2] > self.target.0 as i32 || area[3] > self.target.1 as i32 {
            return;
        }
        if let Some(offset) = self.capture_source(capture) {
            self.draws.push(Draw {
                area,
                clip: area,
                operation: [0, 10, offset, 0],
                settings: [opacity.clamp(0.0, 1.0), scale.max(0.01), radius, 0.0],
            });
        }
    }

    pub(crate) fn preview(
        &mut self,
        capture: &CapturedPixels,
        source: PixelRect,
        area: PixelRect,
        clip: PixelRect,
        radius: f32,
        opacity: f32,
    ) {
        let [x, y, right, bottom] = source;
        let [left, top, r, b] = capture.area;
        if x < left || y < top || right > r || bottom > b || x >= right || y >= bottom {
            return;
        }
        if let Some(offset) = self.capture_source(capture) {
            // Keep the binding offset separate from the crop within the image.
            let stride = (r - left) as u32;
            let origin = (y - top) as u32 * stride + (x - left) as u32;
            self.draws.push(Draw {
                area,
                clip,
                operation: [origin, 10, offset, (right - x) as u32],
                settings: [opacity.clamp(0.0, 1.0), stride as f32, radius, (bottom - y) as f32],
            });
        }
    }

    pub(crate) fn restore_corners(
        &mut self,
        capture: &CapturedPixels,
        area: PixelRect,
        clip: PixelRect,
        radius: f32,
    ) {
        let [left, top, right, bottom] = capture.area;
        let clip = [
            clip[0].max(left),
            clip[1].max(top),
            clip[2].min(right),
            clip[3].min(bottom),
        ];
        if let Some(offset) = self.capture_source(capture) {
            self.draws.push(Draw {
                area,
                clip,
                operation: [0, 12, offset, (right - left) as u32],
                settings: [radius, left as f32, top as f32, 0.0],
            });
        }
    }

    fn capture_source(&mut self, capture: &CapturedPixels) -> Option<u32> {
        if let Some(source) = self
            .captures
            .iter()
            .find(|source| Arc::ptr_eq(&source.pixels.storage, &capture.storage))
        {
            return Some(source.offset);
        }
        let offset = self.capture_words;
        self.capture_words = offset.checked_add(capture.words())?;
        self.captures.push(CaptureSource {
            offset,
            pixels: capture.clone(),
        });
        Some(offset)
    }
}

#[cfg(test)]
mod tests {
    use super::Scene;

    #[test]
    fn checker_preserves_its_origin_separately_from_the_clip() {
        let mut scene = Scene::default();
        let area = [-5, 0, 40, 20];
        let clip = [1, 2, 18, 20];
        scene.checker(area, clip, 7, [0xff00_0000, 0xffff_ffff]);
        let draw = &scene.draws()[0];
        assert_eq!(draw.area, area);
        assert_eq!(draw.clip, clip);
        assert_eq!(draw.operation, [0xff00_0000, 8, 0xffff_ffff, 7]);
        assert!(scene.data().is_empty());
    }
}
