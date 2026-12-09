//! Records selected font outline geometry and desktop text-antialias settings.

use super::{Draw, GlyphId, Identity, PixelRect, Scene};
use crate::text::antialias::{LcdFilter, Raster, SubpixelOrder};

impl Scene {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn glyph(
        &mut self,
        id: Identity,
        mut area: PixelRect,
        clip: PixelRect,
        argb: u32,
        (edges, widened): (&[[f32; 4]], &[[f32; 4]]),
        origin: (i32, i32),
        raster: Raster,
        system_outline: bool,
        gamma: &[u8; 256],
    ) {
        if edges.is_empty() && widened.is_empty() {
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
            Raster::Subpixel(..) if system_outline => 0,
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
        let mode = mode | if system_outline { 256 } else { 0 };
        let glyph = if let Some(&glyph) = self.glyph_lookup.get(&id) {
            glyph
        } else {
            let offset = self.data.len() as u32;
            self.data.push(edges.len() as u32);
            self.data.extend(
                edges
                    .iter()
                    .chain(widened)
                    .flatten()
                    .map(|coordinate| coordinate.to_bits()),
            );
            let bounds = [
                area[0] - origin.0,
                area[1] - origin.1,
                area[2] - origin.0,
                area[3] - origin.1,
            ];
            let glyph = self.glyphs.len();
            self.glyphs.push(GlyphId {
                id,
                draw: Draw {
                    area: bounds,
                    clip: bounds,
                    operation: [argb, 5, offset, (edges.len() + widened.len()) as u32],
                    settings: [gamma as f32, mode as f32, 0.0, 0.0],
                },
            });
            self.glyph_lookup.insert(id, glyph);
            glyph
        };
        let mut draw = self.glyphs[glyph].draw;
        draw.operation[0] = argb;
        draw.area = area;
        draw.clip = clip;
        draw.settings[2] = origin.0 as f32;
        draw.settings[3] = origin.1 as f32;
        self.glyph_draws.push((self.draws.len(), glyph));
        self.draws.push(draw);
    }
}
