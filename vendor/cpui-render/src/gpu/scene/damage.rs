//! Detect local edits from consecutive physical display lists. Surface textures rotate,
//! so only a successfully submitted compute pass can seed the persistent canvas.

use std::sync::{Arc, OnceLock, Weak};

use super::{Draw, Identity, Scene};

type Area = [u32; 4];

#[derive(Clone, Copy)]
pub(crate) struct ScrollView {
    pub id: u64,
    pub area: [i32; 4],
    pub first: u64,
    pub origin: f32,
    pub line: f32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::gpu) struct Shift {
    pub dest: Area,
    pub dy: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::gpu) enum Update {
    Full,
    Seed,
    Patch([u32; 4]),
    Batch(Vec<Area>, Option<Shift>),
    Reuse,
}

impl Update {
    pub(in crate::gpu) fn pixels(&self, (width, height): (u32, u32)) -> u64 {
        match self {
            Self::Reuse => 0,
            Self::Batch(rects, _) => rects.iter().map(|&rect| area(rect)).sum(),
            Self::Patch([l, t, r, b]) => u64::from(r - l) * u64::from(b - t),
            _ => u64::from(width) * u64::from(height),
        }
    }
}

#[derive(Default)]
pub(in crate::gpu) struct History {
    size: Option<(u32, u32)>,
    resident: bool,
    presented: bool,
    capture: Option<Weak<OnceLock<(wgpu::Device, wgpu::Buffer)>>>,
    base: u32,
    gamma: Option<[u8; 256]>,
    draws: Vec<Draw>,
    glyphs: Vec<Identity>,
    data: Vec<u32>,
    views: Vec<ScrollView>,
}

impl History {
    pub(in crate::gpu) fn invalidate(&mut self) {
        self.size = None;
        self.presented = false;
        self.resident = false;
    }

    fn same_capture(&self, scene: &Scene) -> bool {
        match (&self.capture, scene.captures.as_slice()) {
            (None, []) => true,
            (Some(old), [source]) => old.as_ptr() == Arc::as_ptr(&source.pixels.storage),
            _ => false,
        }
    }

    pub(in crate::gpu) fn unchanged(&self, scene: &Scene, size: (u32, u32)) -> bool {
        self.presented
            && self.size == Some(size)
            && scene.can_reuse_frame()
            && self.same_capture(scene)
            && scene.wallpaper.is_none()
            && self.base == scene.base
            && self.gamma == scene.gamma
            && bytemuck::cast_slice::<_, u8>(&self.draws)
                == bytemuck::cast_slice::<_, u8>(&scene.draws)
            && self.data == scene.data
            && self
                .glyphs
                .iter()
                .copied()
                .eq(scene.glyphs.iter().map(|g| g.id))
    }

    pub(in crate::gpu) fn plan(&mut self, scene: &Scene, size: (u32, u32)) -> Update {
        // Bound the extra CPU copy per window. Never retain image or outline objects.
        if !scene.can_reuse_frame()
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
            && self.same_capture(scene)
            && self.base == scene.base
            && self.gamma == scene.gamma
            && self.data == scene.data
        {
            self.changes(scene, size)
        } else {
            Update::Full
        };
        // A failed encode must never allow the following patch to read stale pixels.
        self.presented = false;
        self.resident = false;
        self.size = Some(size);
        self.capture = scene
            .captures
            .first()
            .map(|c| Arc::downgrade(&c.pixels.storage));
        self.views.clone_from(&scene.scroll_views);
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
        self.presented = true;
        self.resident = update != Update::Full;
    }

    fn changes(&self, scene: &Scene, (width, height): (u32, u32)) -> Update {
        let next = &scene.draws;
        let same_table = self
            .glyphs
            .iter()
            .copied()
            .eq(scene.glyphs.iter().map(|g| g.id));
        // Trim identical prefixes and suffixes, including for insertion and deletion.
        // Use the union of BOTH extents to erase a removed or moved caret.
        let same = |(a, b): &(&Draw, &Draw)| {
            // A new character can renumber every later glyph. Compare its identity
            // and all other draw fields, even when the slot number stayed the same.
            if !same_table && a.operation[1] == 5 && b.operation[1] == 5 {
                if self.glyphs[a.operation[2] as usize] != scene.glyphs[b.operation[2] as usize].id
                {
                    return false;
                }
                let mut old = **a;
                old.operation[2] = b.operation[2];
                return bytemuck::bytes_of(&old) == bytemuck::bytes_of(*b);
            }
            bytemuck::bytes_of(*a) == bytemuck::bytes_of(*b)
        };
        let start = self.draws.iter().zip(next).take_while(same).count();
        let (old, new) = (&self.draws[start..], &next[start..]);
        let tail = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take_while(same)
            .count();
        let old = &old[..old.len() - tail];
        let new = &new[..new.len() - tail];
        let mut rects = Vec::new();
        // Keep distant edits separate, e.g. two cursors in opposite panes.
        if old.len() == new.len() {
            for (a, b) in old.iter().zip(new).filter(|pair| !same(pair)) {
                add(&mut rects, a.visible(width, height));
                add(&mut rects, b.visible(width, height));
            }
        } else {
            // Resynchronize after short insertions/deletions rather than including
            // the entire unchanged panel between two typing cursors.
            let (mut a, mut b) = (old, new);
            while let (Some(left), Some(right)) = (a.first(), b.first()) {
                if same(&(left, right)) {
                    a = &a[1..];
                    b = &b[1..];
                    continue;
                }
                if a.len() > b.len() && a.iter().skip(1).take(8).any(|d| same(&(d, right))) {
                    add(&mut rects, left.visible(width, height));
                    a = &a[1..];
                } else if b.len() > a.len() && b.iter().skip(1).take(8).any(|d| same(&(left, d))) {
                    add(&mut rects, right.visible(width, height));
                    b = &b[1..];
                } else {
                    add(&mut rects, left.visible(width, height));
                    add(&mut rects, right.visible(width, height));
                    a = &a[1..];
                    b = &b[1..];
                }
            }
            for draw in a.iter().chain(b) {
                add(&mut rects, draw.visible(width, height));
            }
        }
        let size = (width, height);
        let shift = self.scroll_shift(scene, &rects);
        if let Some(shift) = shift {
            rects = rects
                .into_iter()
                .flat_map(|r| subtract(r, shift.dest))
                .collect();
        }
        let update = match (rects.as_slice(), shift) {
            ([], None) => Update::Reuse,
            ([one], None) => Update::Patch(*one),
            _ => Update::Batch(rects, shift),
        };
        if update.pixels(size) > Update::Full.pixels(size) / 4 {
            Update::Full
        } else if self.resident {
            update
        } else {
            Update::Seed
        }
    }
}

fn area([x, y, r, b]: Area) -> u64 {
    u64::from(r - x) * u64::from(b - y)
}

fn union(a: Area, b: Area) -> Area {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

fn add(rects: &mut Vec<Area>, mut rect: Area) {
    if rect[0] >= rect[2] || rect[1] >= rect[3] {
        return;
    }
    // Bound the number of dispatches and merge adjacent glyphs into text runs.
    let mut i = 0;
    while i < rects.len() {
        let merged = union(rects[i], rect);
        if area(merged) <= area(rects[i]) + area(rect) + 1024 {
            rect = merged;
            rects.swap_remove(i);
        } else {
            i += 1;
        }
    }
    if rects.len() == 8 {
        let near = rects
            .iter_mut()
            .min_by_key(|r| area(union(**r, rect)) - area(**r))
            .unwrap();
        *near = union(*near, rect);
    } else {
        rects.push(rect);
    }
}

fn subtract([x, y, r, b]: Area, [l, t, u, v]: Area) -> Vec<Area> {
    let (l, t, u, v) = (x.max(l), y.max(t), r.min(u), b.min(v));
    if l >= u || t >= v {
        return vec![[x, y, r, b]];
    }
    [[x, y, r, t], [x, v, r, b], [x, t, l, v], [u, t, r, v]]
        .into_iter()
        .filter(|&a| area(a) > 0)
        .collect()
}

// Compare a physical slice in destination coordinates. Unsupported primitives
// (images, shadows, gradients, etc.) must veto the move, never be ignored.
fn projected(draws: &[Draw], [l, t, r, b]: [i32; 4], dy: i32) -> impl Iterator<Item = Draw> + '_ {
    draws.iter().filter_map(move |draw| {
        let [x, y, u, v] = draw.clipped_area();
        let clip = [
            x.max(l),
            y.saturating_add(dy).max(t),
            u.min(r),
            v.saturating_add(dy).min(b),
        ];
        if clip[0] >= clip[2] || clip[1] >= clip[3] {
            return None;
        }
        let mut d = *draw;
        d.clip = clip;
        if d.operation[1] == 0 && d.settings == [0.0; 4] {
            d.area = clip;
        } else if d.operation[1] == 5 {
            d.area[1] += dy;
            d.area[3] += dy;
            d.settings[3] += dy as f32;
        } else {
            d.operation[1] = u32::MAX;
        }
        Some(d)
    })
}

impl History {
    fn scroll_shift(&self, scene: &Scene, rects: &[Area]) -> Option<Shift> {
        scene.scroll_views.iter().find_map(|view| {
            let old = self
                .views
                .iter()
                .find(|v| v.id == view.id && v.area == view.area)?;
            let dy = ((old.first as i128 - view.first as i128) as f32 * view.line + view.origin
                - old.origin)
                .round() as i32;
            let [l, t, r, b] = view.area;
            if dy == 0 || dy.unsigned_abs() >= (b - t) as u32 / 2 {
                return None;
            }
            let dest = [l, t + dy.max(0), r, b + dy.min(0)];
            let bounds = dest.map(|v| v as u32);
            let changed: u64 = rects
                .iter()
                .map(|&[x, y, r, b]| {
                    let w = r.min(bounds[2]).saturating_sub(x.max(bounds[0]));
                    let h = b.min(bounds[3]).saturating_sub(y.max(bounds[1]));
                    u64::from(w) * u64::from(h)
                })
                .sum();
            if changed < area(bounds) / 4 {
                return None;
            }
            let mut before = projected(&self.draws, dest, dy);
            let mut text = false;
            for mut new in projected(&scene.draws, dest, 0) {
                let prev = before.next()?;
                if new.operation[1] != prev.operation[1] || new.operation[1] == u32::MAX {
                    return None;
                }
                if new.operation[1] == 5 {
                    text = true;
                    if self.glyphs[prev.operation[2] as usize]
                        != scene.glyphs[new.operation[2] as usize].id
                    {
                        return None;
                    }
                    new.operation[2] = prev.operation[2];
                }
                if bytemuck::bytes_of(&prev) != bytemuck::bytes_of(&new) {
                    return None;
                }
            }
            (text && before.next().is_none()).then_some(Shift { dest: bounds, dy })
        })
    }
}

impl Scene {
    /// Called only after remembering the complete frame. Keep geometry, glyph sampling
    /// origins and paint order unchanged when compacting the upload for a patch.
    pub(in crate::gpu) fn restrict_to(&mut self, bounds: &[Area]) {
        debug_assert!(self.can_reuse_frame());
        self.draws.retain(|draw| {
            let [x, y, r, b] = draw.clipped_area();
            bounds.iter().any(|rect| {
                let [left, top, right, bottom] = rect.map(|v| v as i32);
                x < right && y < bottom && r > left && b > top
            })
        });
        self.glyph_draws.clear();
        // Text and solid rectangles have no references into packed paths/images.
        if self.draws.iter().all(|d| matches!(d.operation[1], 0 | 5)) {
            self.data.clear();
        }
        // A patch should not evict the atlas or upload outlines for untouched panes.
        let mut slots = vec![usize::MAX; self.glyphs.len()];
        for draw in &self.draws {
            if draw.operation[1] == 5 {
                slots[draw.operation[2] as usize] = 0;
            }
        }
        let mut next = 0;
        let mut marks = slots.iter_mut();
        self.glyphs.retain(|_| {
            let slot = marks.next().unwrap();
            if *slot == usize::MAX {
                return false;
            }
            *slot = next;
            next += 1;
            true
        });
        self.glyph_lookup.clear();
        for (index, draw) in self.draws.iter_mut().enumerate() {
            if draw.operation[1] == 5 {
                draw.operation[2] = slots[draw.operation[2] as usize] as u32;
                self.glyph_draws.push((index, draw.operation[2] as usize));
            }
        }
    }
}
