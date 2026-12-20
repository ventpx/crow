//! Background image sampling and surface tinting.

use std::sync::Arc;

use super::{Draw, PixelRect, Scene};
use crate::Color;
use crate::draw::canvas::Wall;

pub(super) struct WallpaperData {
    base: u32,
    pixels: Arc<[u32]>,
}

impl Scene {
    /// Records the coordinate maps and retains the source image for the GPU cache.
    pub(crate) fn wallpaper(&mut self, wall: &Wall<'_>) {
        if wall.span.is_empty() {
            return;
        }
        let size = 8 + wall.xmap.len() + wall.ymap.len();
        let Ok(base) = u32::try_from(self.data.len()) else {
            return;
        };
        if self.data.len().saturating_add(size) > u32::MAX as usize {
            return;
        }
        let x = base + 8;
        let y = x + wall.xmap.len() as u32;
        self.data.extend([
            wall.width as u32,
            x,
            y,
            wall.opacity.to_bits(),
            wall.span.x0 as u32,
            wall.span.y0 as u32,
            wall.span.x1 as u32,
            wall.span.y1 as u32,
        ]);
        self.data.extend_from_slice(wall.xmap);
        self.data.extend_from_slice(wall.ymap);
        self.wallpaper = Some(WallpaperData {
            base,
            pixels: Arc::clone(wall.rgba),
        });
    }

    pub(in crate::gpu) fn wallpaper_pixels(&self) -> Option<&Arc<[u32]>> {
        Some(&self.wallpaper.as_ref()?.pixels)
    }

    fn wallpaper_color(&mut self, color: Color) -> Option<(u32, u32)> {
        let base = self.wallpaper.as_ref().filter(|_| color.a >= 1.0)?.base;
        let channels = u32::try_from(self.data.len()).ok()?;
        self.data
            .extend([color.r.to_bits(), color.g.to_bits(), color.b.to_bits()]);
        Some((base, channels))
    }

    /// Draws an opaque surface with the mapped wallpaper showing through it.
    pub(crate) fn surface_rect(
        &mut self,
        area: PixelRect,
        clip: PixelRect,
        color: Color,
        radii: [f32; 4],
    ) {
        let Some((base, channels)) = self.wallpaper_color(color) else {
            self.rect(area, clip, color.argb(), radii);
            return;
        };
        let width = area[2].saturating_sub(area[0]);
        let height = area[3].saturating_sub(area[1]);
        let limit = width.min(height).max(0) as f32 / 2.0;
        self.draws.push(Draw {
            area,
            clip,
            operation: [color.argb(), 13, base, channels],
            settings: radii.map(|radius| radius.clamp(0.0, limit)),
        });
    }

    /// Trims the outside of rounded corners with a wallpaper-tinted surface.
    pub(crate) fn trim_surface(
        &mut self,
        area: PixelRect,
        clip: PixelRect,
        color: Color,
        radii: [f32; 4],
    ) {
        let Some((base, channels)) = self.wallpaper_color(color) else {
            self.trim(area, clip, color.argb(), radii);
            return;
        };
        let width = area[2].saturating_sub(area[0]);
        let height = area[3].saturating_sub(area[1]);
        let radii = radii.map(|r| r.clamp(0.0, width.min(height).max(0) as f32 / 2.0));
        if radii.iter().any(|&r| r > 0.5) {
            self.draws.push(Draw {
                area,
                clip,
                operation: [color.argb(), 14, base, channels],
                settings: radii,
            });
        }
    }
}
