//! Detect local edits from consecutive physical display lists. Surface textures rotate,
//! so only a successfully submitted compute pass can seed the persistent canvas.

use super::{Draw, Identity, Scene};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::gpu) enum Update {
    Full,
    Seed,
    Patch([u32; 4]),
    Reuse,
}

impl Update {
    pub(in crate::gpu) fn pixels(self, (width, height): (u32, u32)) -> u64 {
        match self {
            Self::Reuse => 0,
            Self::Patch([l, t, r, b]) => u64::from(r - l) * u64::from(b - t),
            _ => u64::from(width) * u64::from(height),
        }
    }
}

#[derive(Default)]
pub(in crate::gpu) struct History {
    size: Option<(u32, u32)>,
    resident: bool,
    base: u32,
    gamma: Option<[u8; 256]>,
    draws: Vec<Draw>,
    glyphs: Vec<Identity>,
    data: Vec<u32>,
}

impl History {
    pub(in crate::gpu) fn invalidate(&mut self) {
        self.size = None;
        self.resident = false;
    }

    pub(in crate::gpu) fn plan(&mut self, scene: &Scene, size: (u32, u32)) -> Update {
        // Bound the extra CPU copy per window. Never retain image or outline objects.
        if !scene.can_render_direct()
            || scene.wallpaper.is_some()
            || scene.draws.len() > 16_384
            || scene.data.len() > 65_536
            || scene.glyphs.len() > 4096
        {
            self.invalidate();
            return Update::Full;
        }
        // Draws address glyphs and packed paths/images by index. Comparing just the
        // command bytes would miss a different resource placed at the same index.
        let glyphs = scene.glyphs.iter().map(|g| g.id);
        let update = if self.size == Some(size)
            && self.base == scene.base
            && self.gamma == scene.gamma
            && self.data == scene.data
            && self.glyphs.iter().copied().eq(glyphs.clone())
        {
            self.changes(&scene.draws, size)
        } else {
            Update::Full
        };
        // A failed encode must never allow the following patch to read stale pixels.
        self.resident = false;
        self.size = Some(size);
        if update != Update::Reuse {
            self.base = scene.base;
            self.gamma = scene.gamma;
            self.draws.clone_from(&scene.draws);
            self.data.clone_from(&scene.data);
            self.glyphs.clear();
            self.glyphs.extend(glyphs);
        }
        update
    }

    pub(in crate::gpu) fn submitted(&mut self, update: Update) {
        self.resident = update != Update::Full;
    }

    fn changes(&self, next: &[Draw], (width, height): (u32, u32)) -> Update {
        // Trim identical prefixes and suffixes, including for insertion and deletion.
        // Use the union of BOTH extents to erase a removed or moved caret.
        let same = |(a, b): &(&Draw, &Draw)| bytemuck::bytes_of(*a) == bytemuck::bytes_of(*b);
        let start = self.draws.iter().zip(next).take_while(same).count();
        let (old, new) = (&self.draws[start..], &next[start..]);
        let tail = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take_while(same)
            .count();
        let bounds =
            |items: &[Draw]| Scene::visible_bounds(&items[..items.len() - tail], width, height);
        let rect = [bounds(old), bounds(new)]
            .into_iter()
            .flatten()
            .reduce(|[x, y, r, b], [xx, yy, rr, bb]| [x.min(xx), y.min(yy), r.max(rr), b.max(bb)]);
        let size = (width, height);
        let update = rect.map_or(Update::Reuse, Update::Patch);
        if update.pixels(size) > Update::Full.pixels(size) / 4 {
            Update::Full
        } else if self.resident {
            update
        } else {
            Update::Seed
        }
    }
}

impl Scene {
    /// Called only after remembering the complete frame. Keep geometry, glyph sampling
    /// origins and paint order unchanged when compacting the upload for a patch.
    pub(in crate::gpu) fn restrict_to(&mut self, bounds: [u32; 4]) {
        debug_assert!(self.can_render_direct());
        let [left, top, right, bottom] = bounds.map(|v| v as i32);
        self.draws.retain(|draw| {
            let [x, y, r, b] = draw.clipped_area();
            x < right && y < bottom && r > left && b > top
        });
        self.glyph_draws.clear();
        for (index, draw) in self.draws.iter().enumerate() {
            if draw.operation[1] == 5 {
                self.glyph_draws.push((index, draw.operation[2] as usize));
            }
        }
    }
}
