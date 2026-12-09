//! Records selected font outline geometry and desktop text-antialias settings.

use super::{Draw, PixelRect, Scene};
use crate::text::antialias::{LcdFilter, Raster, SubpixelOrder};

impl Scene {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn glyph(
        &mut self,
        mut area: PixelRect,
        clip: PixelRect,
        argb: u32,
        edges: &[[f32; 4]],
        origin: (i32, i32),
        raster: Raster,
        gamma: &[u8; 256],
    ) {
        if edges.is_empty() {
            return;
        }
        let gamma = *self.gamma_offset.get_or_insert_with(|| {
            let offset = self.data.len() as u32;
            self.data.extend(gamma.iter().copied().map(u32::from));
            offset
        });
        let mode = match raster {
            Raster::Grayscale => 0,
            Raster::Monochrome => 1,
            Raster::Subpixel(order, filter) => {
                let order = match order {
                    SubpixelOrder::Rgb => 0,
                    SubpixelOrder::Bgr => 1,
                    SubpixelOrder::VerticalRgb => 2,
                    SubpixelOrder::VerticalBgr => 3,
                };
                let filter = match filter {
                    LcdFilter::Default => 0,
                    LcdFilter::Light => 1,
                    LcdFilter::None => 2,
                };
                area[if order < 2 { 0 } else { 1 }] -= 1;
                area[if order < 2 { 2 } else { 3 }] += 1;
                2 + order + filter * 4
            }
        };
        let offset = self.data.len() as u32;
        self.data.extend(
            edges
                .iter()
                .flatten()
                .map(|coordinate| coordinate.to_bits()),
        );
        self.draws.push(Draw {
            area,
            clip,
            operation: [argb, 5, offset, edges.len() as u32],
            settings: [gamma as f32, mode as f32, origin.0 as f32, origin.1 as f32],
        });
    }
}
