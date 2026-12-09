//! CPU geometry recording and ordered tile bins. Nothing here rasterizes coverage.

use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;

use super::atlas::Identity;

use super::TILE;

mod effects;
mod primitives;
mod text;
mod wallpaper;
pub(crate) use effects::CapturedPixels;
pub(super) use effects::{CaptureCut, CaptureSource};

/// Half-open physical coordinates: left, top, right, bottom.
pub type PixelRect = [i32; 4];

const MAX_REFERENCES: usize = 4 << 20;

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub(super) struct Draw {
    area: PixelRect,
    clip: PixelRect,
    operation: [u32; 4],
    settings: [f32; 4],
}

impl Draw {
    pub(super) fn size(&self) -> (u32, u32) {
        (
            (self.area[2] - self.area[0]).max(0) as u32,
            (self.area[3] - self.area[1]).max(0) as u32,
        )
    }

    pub(super) fn cached_glyph(&mut self, offset: u32) {
        self.operation[1] = 6;
        self.operation[2] = offset;
    }

    pub(super) fn capture_offset(&self) -> Option<u32> {
        matches!(self.operation[1], 9 | 10 | 12).then_some(self.operation[2])
    }
}

pub(super) struct GlyphId {
    pub id: Identity,
    pub draw: Draw,
}

/// A display list in physical pixels. Insertion order controls visible stacking.
#[derive(Default)]
pub struct Scene {
    draws: Vec<Draw>,
    data: Vec<u32>,
    base: u32,
    gamma_offset: Option<u32>,
    glyph_lookup: HashMap<Identity, usize>,
    glyphs: Vec<GlyphId>,
    glyph_draws: Vec<(usize, usize)>,
    alpha: bool,
    target: (u32, u32),
    cuts: Vec<CaptureCut>,
    captures: Vec<CaptureSource>,
    capture_words: u32,
    wallpaper: Option<wallpaper::WallpaperData>,
}

impl Scene {
    /// Starts a fresh opaque frame, preserving allocation capacities.
    pub fn clear(&mut self, argb: u32) {
        self.reset(argb | 0xff00_0000, false);
    }

    /// Starts a fresh transparent frame that stores premultiplied ARGB pixels.
    pub fn clear_transparent(&mut self) {
        self.reset(0, true);
    }

    fn reset(&mut self, base: u32, alpha: bool) {
        self.draws.clear();
        self.data.clear();
        self.gamma_offset = None;
        self.glyph_lookup.clear();
        self.glyphs.clear();
        self.glyph_draws.clear();
        self.cuts.clear();
        self.captures.clear();
        self.capture_words = 0;
        self.wallpaper = None;
        self.base = base;
        self.alpha = alpha;
    }

    /// Sets the physical target dimensions used to clip captured regions.
    pub fn set_target(&mut self, size: (u32, u32)) {
        self.target = size;
    }

    pub(super) fn cuts(&self) -> &[CaptureCut] {
        &self.cuts
    }

    pub(super) fn captures(&self) -> &[CaptureSource] {
        &self.captures
    }

    pub(super) fn capture_words(&self) -> u32 {
        self.capture_words
    }

    pub(super) fn base(&self) -> u32 {
        self.base
    }

    pub(super) fn alpha(&self) -> bool {
        self.alpha
    }

    pub(super) fn draws(&self) -> &[Draw] {
        &self.draws
    }

    pub(super) fn glyphs(&self) -> &[GlyphId] {
        &self.glyphs
    }

    pub(super) fn glyph_draws(&self) -> &[(usize, usize)] {
        &self.glyph_draws
    }

    pub(super) fn data(&self) -> &[u32] {
        &self.data
    }

    /// Records a solid or rounded rectangle. Radii run clockwise starting at top left.
    pub fn rect(&mut self, area: PixelRect, clip: PixelRect, argb: u32, radii: [f32; 4]) {
        let max = ((area[2].saturating_sub(area[0])).min(area[3].saturating_sub(area[1]))).max(0)
            as f32
            / 2.0;
        self.draws.push(Draw {
            area,
            clip,
            operation: [argb, 0, 0, 0],
            settings: radii.map(|radius| radius.clamp(0.0, max)),
        });
    }

    /// Records line segments of an outline. The GPU computes pixel coverage using winding.
    pub fn outline(
        &mut self,
        area: PixelRect,
        clip: PixelRect,
        argb: u32,
        edges: &[[f32; 4]],
        even_odd: bool,
    ) {
        if edges.is_empty() {
            return;
        }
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
            operation: [argb, 1, offset, edges.len() as u32],
            settings: [if even_odd { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
        });
    }

    /// Records a nearest-neighbor scaled straight RGBA bitmap at the selected 8-bit opacity.
    pub fn image(
        &mut self,
        area: PixelRect,
        clip: PixelRect,
        size: (u32, u32),
        rgba: &[u8],
        opacity: u8,
    ) {
        let (width, height) = size;
        if (rgba.len() as u64) < u64::from(width) * u64::from(height) * 4
            || width == 0
            || height == 0
            || opacity == 0
        {
            return;
        }
        let offset = self.data.len() as u32;
        self.data.extend(
            rgba[..width as usize * height as usize * 4]
                .chunks_exact(4)
                .map(|texel| u32::from_be_bytes([texel[3], texel[0], texel[1], texel[2]])),
        );
        self.draws.push(Draw {
            area,
            clip,
            operation: [u32::from(opacity), 2, offset, width],
            settings: [height as f32, 0.0, 0.0, 0.0],
        });
    }

    pub(super) fn bins(draws: &[Draw], width: u32, height: u32, tiles_x: u32) -> Option<Vec<u32>> {
        let height_tiles = height.div_ceil(TILE);
        let len = (tiles_x * height_tiles + 1) as usize;
        let mut bins = vec![0u32; len];
        let mut count = 0usize;
        let tiles = |draw: &Draw| {
            let left = draw.area[0].max(draw.clip[0]).clamp(0, width as i32) as u32;
            let top = draw.area[1].max(draw.clip[1]).clamp(0, height as i32) as u32;
            let right = draw.area[2].min(draw.clip[2]).clamp(0, width as i32) as u32;
            let bottom = draw.area[3].min(draw.clip[3]).clamp(0, height as i32) as u32;
            let rows = if left < right && top < bottom {
                top / TILE..bottom.div_ceil(TILE)
            } else {
                0..0
            };
            rows.flat_map(move |y| {
                (left / TILE..right.div_ceil(TILE)).map(move |x| (y * tiles_x + x) as usize)
            })
        };
        for draw in draws {
            for tile in tiles(draw) {
                count += 1;
                if count > MAX_REFERENCES {
                    return None;
                }
                bins[tile + 1] += 1;
            }
        }
        bins[0] = len as u32;
        for i in 1..len {
            bins[i] += bins[i - 1];
        }
        let mut positions = bins.clone();
        bins.resize(len + count, 0);
        for (index, draw) in draws.iter().enumerate() {
            for tile in tiles(draw) {
                bins[positions[tile] as usize] = index as u32;
                positions[tile] += 1;
            }
        }
        Some(bins)
    }
}
