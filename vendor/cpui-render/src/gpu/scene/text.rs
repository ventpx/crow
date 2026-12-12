//! Records selected font outline geometry and desktop text-antialias settings.

use super::{Draw, GlyphId, Identity, PixelRect, Scene};
use crate::gpu::paths::GlyphOutline;
use crate::text::antialias::{LcdFilter, Raster, SubpixelOrder};

impl Scene {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn glyph(
        &mut self,
        id: Identity,
        mut area: PixelRect,
        clip: PixelRect,
        argb: u32,
        outline: &GlyphOutline,
        origin: (i32, i32),
        raster: Raster,
        system_outline: bool,
        gamma: &[u8; 256],
    ) {
        if outline.edges().is_empty() || clip[0] >= clip[2] || clip[1] >= clip[3] {
            return;
        }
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
        // Keep all 24 bits exactly representable in the f32 draw setting.
        let mode = mode
            | (u32::from(id.adjustment.power) << 9)
            | (u32::from(id.adjustment.contrast) << 17);
        // A fractional lift can reach the preceding scanline. Expand only the
        // device mask, and keep the original clip and logical baseline.
        if id.adjustment.lift != 0 {
            area[1] -= 1;
        }
        if area[0] >= clip[2] || area[2] <= clip[0] || area[1] >= clip[3] || area[3] <= clip[1] {
            return;
        }
        self.gamma.get_or_insert_with(|| *gamma);
        let glyph = if let Some(&glyph) = self.glyph_lookup.get(&id) {
            glyph
        } else {
            let lift = f32::from(id.adjustment.lift) / 256.0;
            let bounds = [
                area[0] - origin.0,
                area[1] - origin.1,
                area[2] - origin.0,
                area[3] - origin.1,
            ];
            let glyph = self.glyphs.len();
            self.glyphs.push(GlyphId {
                id,
                outline: outline.clone(),
                draw: Draw {
                    area: bounds,
                    clip: bounds,
                    operation: [argb, 5, 0, outline.edges().len() as u32],
                    settings: [lift, mode as f32, 0.0, 0.0],
                },
            });
            self.glyph_lookup.insert(id, glyph);
            glyph
        };
        let mut draw = self.glyphs[glyph].draw;
        draw.operation[0] = argb;
        // Stable within this scene until atlas preparation replaces it with a GPU offset.
        draw.operation[2] = glyph as u32;
        draw.area = area;
        draw.clip = clip;
        draw.settings[2] = origin.0 as f32;
        draw.settings[3] = origin.1 as f32;
        self.glyph_draws.push((self.draws.len(), glyph));
        self.draws.push(draw);
    }
}
