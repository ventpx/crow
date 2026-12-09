//! A fast hasher and a generational cache.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::hash::{BuildHasherDefault, Hash, Hasher};

/// `FxHash`, for small internal keys that need no collision resistance.
#[derive(Default, Clone, Copy)]
pub(crate) struct FxHasher {
    hash: u64,
}

impl FxHasher {
    /// The golden ratio's fraction in 64 bits.
    const SEED: u64 = 0x51_7c_c1_b7_27_22_0a_95;

    #[inline]
    fn add(&mut self, word: u64) {
        self.hash = (self.hash.rotate_left(5) ^ word).wrapping_mul(Self::SEED);
    }
}

impl Hasher for FxHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (chunks, rest) = bytes.as_chunks::<8>();
        for &chunk in chunks {
            self.add(u64::from_le_bytes(chunk));
        }
        for &b in rest {
            self.add(u64::from(b));
        }
    }

    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.add(u64::from(i));
    }

    #[inline]
    fn write_u16(&mut self, i: u16) {
        self.add(u64::from(i));
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.add(u64::from(i));
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }

    #[inline]
    fn finish(&self) -> u64 {
        self.hash
    }
}

pub(crate) type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FxHasher>>;

/// A cache that evicts by generation.
///
/// Rotating drops the old generation and demotes the new one; entries used again move back. With
/// per-frame rotation, mid-frame rotation waits for `FRAME_SLACK` times `cap`, to keep entries
/// this frame needs.
pub(crate) struct Generations<K, V> {
    new: FastMap<K, V>,
    old: FastMap<K, V>,
    /// Estimated bytes in `new`.
    bytes: usize,
    /// Soft byte limit of a generation.
    cap: usize,
    /// Rotation limit in `get_or_insert_with`.
    hard: usize,
}

/// Multiple of `cap` that forces rotation mid-frame, bounding memory.
const FRAME_SLACK: usize = 4;

impl<K: Hash + Eq + Copy, V> Generations<K, V> {
    pub(crate) fn new(cap: usize) -> Self {
        Self {
            new: FastMap::default(),
            old: FastMap::default(),
            bytes: 0,
            cap,
            hard: cap,
        }
    }

    /// Like `new`, rotating per frame: call [`Generations::new_frame`] at each start.
    pub(crate) fn per_frame(cap: usize) -> Self {
        Self {
            hard: cap * FRAME_SLACK,
            ..Self::new(cap)
        }
    }

    /// Rotates if the new generation exceeds `cap`.
    pub(crate) fn new_frame(&mut self) {
        if self.bytes > self.cap {
            self.swap();
        }
    }

    fn swap(&mut self) {
        self.old = std::mem::take(&mut self.new);
        self.bytes = 0;
    }

    /// Drops both generations.
    pub(crate) fn clear(&mut self) {
        self.new = FastMap::default();
        self.old = FastMap::default();
        self.bytes = 0;
    }

    /// Returns the entry for `key`, creating it with `make` if absent.
    ///
    /// `cost` is its size in bytes. Rotation happens first, so the returned entry stays cached.
    pub(crate) fn get_or_insert_with(
        &mut self,
        key: K,
        cost: impl FnOnce(&V) -> usize,
        make: impl FnOnce() -> V,
    ) -> &mut V {
        if self.bytes > self.hard {
            self.swap();
        }
        match self.new.entry(key) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let value = self.old.remove(&key).unwrap_or_else(make);
                self.bytes += cost(&value);
                entry.insert(value)
            }
        }
    }
}

#[cfg(test)]
mod tests;
