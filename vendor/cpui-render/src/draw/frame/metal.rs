//! Optional Metal composition of the existing ordered glyph batches on an opaque canvas.

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{Canvas, GlyphFormat, GlyphOp, IRect};

const TILE: usize = 16; // Matches glyph_masks.metal.
const MAX_PIXELS: usize = 4 << 20;
const MAX_MASK_BYTES: usize = 16 << 20;
const MAX_TILE_REFERENCES: usize = 1 << 20;

static COMPLETED: AtomicUsize = AtomicUsize::new(0);
static ENABLED: OnceLock<bool> = OnceLock::new();

pub(super) fn enabled() -> bool {
    *ENABLED.get_or_init(|| std::env::var_os("WINC_RENDERER").is_some_and(|v| v == "metal"))
}

#[repr(C, align(16))]
struct Glyph {
    bounds: [i32; 4],
    clip: [i32; 4],
    payload: [u32; 4],
}

const _: () = assert!(size_of::<Glyph>() == 48);

unsafe extern "C" {
    fn winc_metal_blend_glyph_masks(
        pixels: *mut u32,
        width: u32,
        height: u32,
        tiles_x: u32,
        glyphs: *const c_void,
        glyph_bytes: usize,
        masks: *const u8,
        mask_bytes: usize,
        offsets: *const u32,
        offset_count: usize,
        indices: *const u32,
        index_count: usize,
    ) -> bool;
}

fn coords(rect: IRect, region: IRect) -> [i32; 4] {
    [
        rect.x0 - region.x0,
        rect.y0 - region.y0,
        rect.x1 - region.x0,
        rect.y1 - region.y0,
    ]
}

/// An ordered, per-tile list reduces each pixel's candidate glyphs to nearby ones.
fn tiles(glyph: &Glyph, tiles_x: usize) -> impl Iterator<Item = usize> {
    let [left, top, right, bottom] = glyph.clip.map(|p| p as usize);
    (top / TILE..bottom.div_ceil(TILE))
        .flat_map(move |y| (left / TILE..right.div_ceil(TILE)).map(move |x| y * tiles_x + x))
}

fn composite(canvas: &mut Canvas<'_>, bounds: IRect, ops: &[GlyphOp]) -> Option<()> {
    if canvas.alpha {
        return None;
    }
    let region = canvas.visible(bounds, bounds)?;
    let (width, height) = (region.width(), region.height());
    if region.pixels() > MAX_PIXELS {
        return None;
    }
    let tiles_x = width.div_ceil(TILE);
    let tiles_y = height.div_ceil(TILE);
    let mut offsets = vec![0u32; tiles_x * tiles_y + 1];
    let mut glyphs = Vec::with_capacity(ops.len());
    let mut masks = Vec::new();
    let mut references = 0;

    for op in ops {
        let Some(clip) = canvas.visible(op.area, op.clip) else {
            continue;
        };
        let channels = match op.format {
            GlyphFormat::Coverage => 1,
            GlyphFormat::Subpixel => 3,
            GlyphFormat::Color => 4,
        };
        let len = op.area.pixels().checked_mul(channels)?;
        let data = op.data.get(..len)?;
        if masks.len() + len > MAX_MASK_BYTES {
            return None;
        }
        let glyph = Glyph {
            bounds: coords(op.area, region),
            clip: coords(clip, region),
            payload: [op.color, masks.len() as u32, channels as u32, 0],
        };
        for tile in tiles(&glyph, tiles_x) {
            references += 1;
            if references > MAX_TILE_REFERENCES {
                return None;
            }
            offsets[tile + 1] += 1;
        }
        glyphs.push(glyph);
        masks.extend_from_slice(data);
    }
    if glyphs.is_empty() {
        return None;
    }

    for i in 1..offsets.len() {
        offsets[i] += offsets[i - 1];
    }
    let mut positions = offsets.clone();
    let mut indices = vec![0u32; references];
    for (index, glyph) in glyphs.iter().enumerate() {
        for tile in tiles(glyph, tiles_x) {
            indices[positions[tile] as usize] = index as u32;
            positions[tile] += 1;
        }
    }

    let stride = canvas.stride;
    let shift = region.x0 as usize;
    let mut pixels = Vec::with_capacity(width * height);
    let rows = canvas.lines(region.y0, region.y1);
    for row in rows.chunks(stride) {
        pixels.extend_from_slice(&row[shift..shift + width]);
    }

    // SAFETY: Every buffer covers the specified lengths and lives for the synchronous command.
    // The clip constrains mask coordinates to the original glyph bounds. Tile ranges index the
    // initialized glyph list. The bridge copies output bytes back only after a completed command.
    let ok = unsafe {
        winc_metal_blend_glyph_masks(
            pixels.as_mut_ptr(),
            width as u32,
            height as u32,
            tiles_x as u32,
            glyphs.as_ptr().cast(),
            size_of_val(glyphs.as_slice()),
            masks.as_ptr(),
            masks.len(),
            offsets.as_ptr(),
            offsets.len(),
            indices.as_ptr(),
            indices.len(),
        )
    };
    if !ok {
        return None;
    }

    for (row, rendered) in rows.chunks_mut(stride).zip(pixels.chunks(width)) {
        row[shift..shift + width].copy_from_slice(rendered);
    }
    if COMPLETED.fetch_add(1, Ordering::Relaxed) == 0 {
        eprintln!("winc: Metal completed its first glyph composition batch");
    }
    Some(())
}

pub(super) fn draw(canvas: &mut Canvas<'_>, bounds: IRect, ops: &[GlyphOp]) -> bool {
    composite(canvas, bounds, ops).is_some()
}
