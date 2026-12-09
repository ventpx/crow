//! Background image sampling and surface tinting.

use super::{Draw, PixelRect, Scene};
use crate::Color;
use crate::draw::canvas::Wall;

#[derive(Clone, Copy)]
pub(super) struct WallpaperData {
    base: u32,
    keep: f32,
}

impl Scene {
    /// Uploads the source image and the two nearest-neighbor coordinate maps once for this scene.
    pub(crate) fn wallpaper(&mut self, wall: &Wall<'_>) {
        if wall.span.is_empty() {
            return;
        }
        let size = 8 + wall.xmap.len() + wall.ymap.len() + wall.px.len();
        let Ok(base) = u32::try_from(self.data.len()) else {
            return;
        };
        if self.data.len().saturating_add(size) > u32::MAX as usize {
            return;
        }
        let x = base + 8;
        let y = x + wall.xmap.len() as u32;
        let pixels = y + wall.ymap.len() as u32;
        self.data.extend([
            wall.width as u32,
            x,
            y,
            pixels,
            wall.span.x0 as u32,
            wall.span.y0 as u32,
            wall.span.x1 as u32,
            wall.span.y1 as u32,
        ]);
        self.data.extend_from_slice(wall.xmap);
        self.data.extend_from_slice(wall.ymap);
        self.data.extend_from_slice(wall.px);
        self.wallpaper = Some(WallpaperData {
            base,
            keep: wall.keep,
        });
    }

    /// Draws an opaque surface with the mapped wallpaper showing through it.
    pub(crate) fn surface_rect(
        &mut self,
        area: PixelRect,
        clip: PixelRect,
        color: Color,
        radii: [f32; 4],
    ) {
        let Some(wall) = self.wallpaper.filter(|_| color.a >= 1.0) else {
            self.rect(area, clip, color.argb(), radii);
            return;
        };
        let width = area[2].saturating_sub(area[0]);
        let height = area[3].saturating_sub(area[1]);
        let limit = width.min(height).max(0) as f32 / 2.0;
        self.draws.push(Draw {
            area,
            clip,
            operation: [color.argb(), 13, wall.base, wall.tint(color)],
            settings: radii.map(|radius| radius.clamp(0.0, limit)),
        });
    }

    /// Trims the outside of rounded corners with a wallpaper-tinted surface.
    pub(crate) fn trim_surface(
        &mut self,
        area: PixelRect,
        clip: PixelRect,
        color: Color,
        radius: f32,
    ) {
        let Some(wall) = self.wallpaper.filter(|_| color.a >= 1.0) else {
            self.trim(area, clip, color.argb(), radius);
            return;
        };
        let width = area[2].saturating_sub(area[0]);
        let height = area[3].saturating_sub(area[1]);
        let radius = radius.min(width.min(height).max(0) as f32 / 2.0);
        if radius > 0.5 {
            self.draws.push(Draw {
                area,
                clip,
                operation: [color.argb(), 14, wall.base, wall.tint(color)],
                settings: [radius; 4],
            });
        }
    }
}

impl WallpaperData {
    fn tint(self, color: Color) -> u32 {
        let part = |channel: f32| (channel.clamp(0.0, 1.0) * self.keep * 255.0).round() as u32;
        0xff00_0000 | (part(color.r) << 16) | (part(color.g) << 8) | part(color.b)
    }
}
