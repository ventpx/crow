//! Records the base color and wallpaper before window content.

use crate::Color;
use crate::draw::canvas::{IRect, Wall};
use crate::gpu::Scene;

pub(super) fn record_wallpaper(
    scene: &mut Scene,
    wall: Option<Wall<'_>>,
    background: u32,
    based: &[(IRect, u32)],
    all: IRect,
) {
    scene.clear(background);
    let clip = [all.x0, all.y0, all.x1, all.y1];
    if let Some(wall) = wall {
        scene.wallpaper(&wall);
        scene.surface_rect(clip, clip, Color::hex(background & 0x00ff_ffff), [0.0; 4]);
    }
    for &(area, color) in based {
        scene.surface_rect(
            [area.x0, area.y0, area.x1, area.y1],
            clip,
            Color::hex(color & 0x00ff_ffff),
            [0.0; 4],
        );
    }
}
