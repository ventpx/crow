//! CPU geometry recording and ordered tile bins. Nothing here rasterizes coverage.

use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;

use super::atlas::Identity;
use super::paths::GlyphOutline;

use super::TILE;

pub(super) mod damage;
mod effects;
mod primitives;
mod text;
mod wallpaper;
pub(crate) use effects::CapturedPixels;
pub(super) use effects::{CaptureCut, CaptureSource};

/// Half-open physical coordinates: left, top, right, bottom.
pub type PixelRect = [i32; 4];

/// The filter applied to displayed RGBA pixels by the GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum ImageFilter {
    /// Point sampling preserves square pixels at high magnification.
    Nearest = 0,
    /// Interpolates adjacent texels with transparency-weighted color.
    Bilinear = 1,
    /// Averages the source pixels covered by a shrinking destination pixel.
    Area = 2,
}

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

    fn opaque_rect(&self) -> Option<u32> {
        (self.operation[1] == 0
            && self.operation[0] >> 24 == 255
            && self.settings.iter().all(|&radius| radius <= 0.5))
        .then_some(self.operation[0])
    }

    fn clipped_area(&self) -> PixelRect {
        [
            self.area[0].max(self.clip[0]),
            self.area[1].max(self.clip[1]),
            self.area[2].min(self.clip[2]),
            self.area[3].min(self.clip[3]),
        ]
    }

    fn visible(&self, width: u32, height: u32) -> [u32; 4] {
        let [x0, y0, x1, y1] = self.clipped_area();
        [
            x0.clamp(0, width as i32) as u32,
            y0.clamp(0, height as i32) as u32,
            x1.clamp(0, width as i32) as u32,
            y1.clamp(0, height as i32) as u32,
        ]
    }

    pub(super) fn for_upload(&self) -> Self {
        // Geometry retains its origin and extent for sampling even when cropped.
        Self {
            clip: self.clipped_area(),
            ..*self
        }
    }

    pub(super) fn set_outline_offset(&mut self, offset: u32) {
        self.operation[2] = offset;
    }

    pub(super) fn capture_offset(&self) -> Option<u32> {
        matches!(self.operation[1], 9 | 10 | 12 | 16).then_some(self.operation[2])
    }
}

pub(super) struct GlyphId {
    pub id: Identity,
    pub draw: Draw,
    pub outline: GlyphOutline,
}

/// A display list in physical pixels. Insertion order controls visible stacking.
#[derive(Default)]
pub struct Scene {
    draws: Vec<Draw>,
    data: Vec<u32>,
    base: u32,
    gamma: Option<[u8; 256]>,
    glyph_lookup: HashMap<Identity, usize>,
    glyphs: Vec<GlyphId>,
    glyph_draws: Vec<(usize, usize)>,
    pub(crate) scroll_views: Vec<damage::ScrollView>,
    alpha: bool,
    export_bitmap: bool,
    pub(super) target: (u32, u32),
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
        self.gamma = None;
        self.glyph_lookup.clear();
        self.glyphs.clear();
        self.glyph_draws.clear();
        self.scroll_views.clear();
        self.cuts.clear();
        self.captures.clear();
        self.capture_words = 0;
        self.wallpaper = None;
        self.base = base;
        self.alpha = alpha;
        self.export_bitmap = false;
    }

    /// Sets the physical target dimensions used to clip captured regions.
    pub fn set_target(&mut self, size: (u32, u32)) {
        self.target = size;
    }

    /// Retained layers can be sampled on the surface. Other effects require staged shading.
    pub(super) fn can_render_direct(&self) -> bool {
        self.cuts.is_empty()
            && !self.alpha
            && !self.export_bitmap
            && (self.captures.is_empty()
                || self
                    .draws
                    .iter()
                    .all(|d| d.operation[1] == 10 || d.capture_offset().is_none()))
    }

    /// History also checks the identity of the single immutable capture.
    pub(super) fn can_reuse_frame(&self) -> bool {
        self.captures.len() <= 1 && self.can_render_direct()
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

    pub(super) fn export_bitmap(&self) -> bool {
        self.export_bitmap
    }

    pub(crate) fn resample_image(
        &mut self,
        source: (u32, u32),
        destination: (u32, u32),
        rgba: &[u8],
        filter: ImageFilter,
    ) {
        self.clear_transparent();
        self.export_bitmap = true;
        let area = [0, 0, destination.0 as i32, destination.1 as i32];
        self.filtered_image(area, area, source, rgba, 255, (filter, 0.0));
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

    /// Only uncached outlines need the packed coverage table, at the end of the data binding.
    pub(super) fn gamma(&self) -> Option<&[u8; 256]> {
        self.gamma.as_ref()
    }

    pub(super) fn input_words(&self) -> usize {
        self.data.len()
            + self.gamma().map_or(0, |table| table.len() / 4)
            + self
                .glyphs
                .iter()
                .map(|glyph| glyph.outline.words().len())
                .sum::<usize>()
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
        self.record_outline(area, clip, argb, edges, u8::from(even_odd));
    }

    /// Round caps from separate strokes may cover the same fraction of a pixel.
    pub(crate) fn strokes(
        &mut self,
        area: PixelRect,
        clip: PixelRect,
        argb: u32,
        edges: &[[f32; 4]],
        multiple: bool,
    ) {
        self.record_outline(area, clip, argb, edges, if multiple { 2 } else { 0 });
    }

    fn record_outline(
        &mut self,
        area: PixelRect,
        clip: PixelRect,
        argb: u32,
        edges: &[[f32; 4]],
        fill: u8,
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
            settings: [f32::from(fill), 0.0, 0.0, 0.0],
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
        self.filtered_image(area, clip, size, rgba, opacity, (ImageFilter::Nearest, 0.0));
    }

    /// Records a straight RGBA bitmap for GPU sampling with `filter`.
    pub(crate) fn filtered_image(
        &mut self,
        area: PixelRect,
        clip: PixelRect,
        size: (u32, u32),
        rgba: &[u8],
        opacity: u8,
        (filter, radius): (ImageFilter, f32),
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
        let rgba = &rgba[..width as usize * height as usize * 4];
        // Keep the decoded RGBA channel order in the uploaded frame data. The GPU swizzles it
        // at sampling time; aligned decoded images can then be copied without a CPU pixel loop.
        if cfg!(target_endian = "little")
            && let Ok(words) = bytemuck::try_cast_slice(rgba)
        {
            self.data.extend_from_slice(words);
        } else {
            self.data.extend(
                rgba.as_chunks::<4>()
                    .0
                    .iter()
                    .copied()
                    .map(u32::from_le_bytes),
            );
        }
        self.draws.push(Draw {
            area,
            clip,
            operation: [u32::from(opacity), 2, offset, width],
            settings: [height as f32, filter as u32 as f32, radius, 0.0],
        });
    }

    /// Physical bounding rectangle of visible commands in a pass with an existing backdrop.
    pub(super) fn visible_bounds(draws: &[Draw], width: u32, height: u32) -> Option<[u32; 4]> {
        draws
            .iter()
            .map(|draw| draw.visible(width, height))
            .filter(|&[x0, y0, x1, y1]| x0 < x1 && y0 < y1)
            .reduce(|[x0, y0, x1, y1], [left, top, right, bottom]| {
                [x0.min(left), y0.min(top), x1.max(right), y1.max(bottom)]
            })
    }

    pub(super) fn bins(
        draws: &[Draw],
        [left, top, right, bottom]: [u32; 4],
    ) -> Option<(u32, Vec<u32>)> {
        let column = left / TILE;
        let row = top / TILE;
        let tiles_x = right.div_ceil(TILE) - column;
        let tiles_y = bottom.div_ceil(TILE) - row;
        let tile_count = (tiles_x * tiles_y) as usize;
        let offsets = tile_count + 1;
        let header = offsets + tile_count;
        let mut bins = vec![0u32; header];
        let mut first = vec![0u32; tile_count];
        let mut count = 0usize;
        let bounds = |draw: &Draw| {
            let [x0, y0, x1, y1] = draw.visible(right, bottom);
            [x0.max(left), y0.max(top), x1, y1]
        };
        let tiles = |[x0, y0, x1, y1]: [u32; 4]| {
            let rows = if x0 < x1 && y0 < y1 {
                y0 / TILE..y1.div_ceil(TILE)
            } else {
                0..0
            };
            rows.flat_map(move |y| {
                (x0 / TILE..x1.div_ceil(TILE))
                    .map(move |x| (x, y, ((y - row) * tiles_x + x - column) as usize))
            })
        };
        // A fully covered tile has a known base color after the latest opaque rectangle.
        // Earlier commands in that span cannot contribute to the tile's output.
        for (index, draw) in draws.iter().enumerate().rev() {
            let area = bounds(draw);
            let [x0, y0, x1, y1] = area;
            let solid = draw.opaque_rect();
            for (x, y, tile) in tiles(area) {
                if first[tile] != 0 {
                    continue;
                }
                if let Some(argb) = solid
                    && x0 <= (x * TILE).max(left)
                    && y0 <= (y * TILE).max(top)
                    && x1 >= ((x + 1) * TILE).min(right)
                    && y1 >= ((y + 1) * TILE).min(bottom)
                {
                    first[tile] = (index + 1) as u32;
                    bins[offsets + tile] = argb;
                    continue;
                }
                count += 1;
                if count > MAX_REFERENCES {
                    return None;
                }
                bins[tile + 1] += 1;
            }
        }
        bins[0] = header as u32;
        for i in 1..offsets {
            bins[i] += bins[i - 1];
        }
        let mut positions = bins[..tile_count].to_vec();
        bins.resize(header + count, 0);
        for (index, draw) in draws.iter().enumerate() {
            let index = index as u32;
            for (_, _, tile) in tiles(bounds(draw)) {
                if index >= first[tile] {
                    bins[positions[tile] as usize] = index;
                    positions[tile] += 1;
                }
            }
        }
        Some((tiles_x, bins))
    }
}
