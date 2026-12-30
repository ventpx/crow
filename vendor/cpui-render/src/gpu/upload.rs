//! Per-frame read-only inputs packed into one queue write.

use std::num::NonZeroU64;

use wgpu::util::DeviceExt;

const SLOTS: usize = 3;
const MIN_CAPACITY: u64 = 64 * 1024;
const MAX_CAPACITY: u64 = 8 * 1024 * 1024;
const USAGE: wgpu::BufferUsages = wgpu::BufferUsages::STORAGE.union(wgpu::BufferUsages::UNIFORM);

#[derive(Clone, Copy)]
pub(super) struct Region {
    buffer: usize,
    offset: u64,
    size: NonZeroU64,
}

impl Region {
    pub fn binding(self, buffers: &[wgpu::Buffer]) -> wgpu::BindingResource<'_> {
        wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &buffers[self.buffer],
            offset: self.offset,
            size: Some(self.size),
        })
    }
}

#[derive(Default)]
pub(super) struct Uploads {
    bytes: Vec<Vec<u8>>,
    used: usize,
    limit: usize,
    slots: [Option<wgpu::Buffer>; SLOTS],
    next: usize,
    alignment: usize,
}

impl Uploads {
    // Keep common text frames warm without holding three peak-sized buffers
    // and their CPU staging copy after a large preview or terminal redraw.
    pub fn trim_idle(&mut self) {
        const KEEP: u64 = 1 << 20;
        for slot in &mut self.slots {
            if slot.as_ref().is_some_and(|buffer| buffer.size() > KEEP) {
                *slot = None;
            }
        }
        self.bytes.retain(|chunk| chunk.capacity() as u64 <= KEEP);
        self.used = 0;
    }

    pub fn begin(&mut self, limits: &wgpu::Limits) {
        self.used = 1;
        self.limit = limits.max_buffer_size.try_into().unwrap_or(usize::MAX);
        for chunk in &mut self.bytes {
            chunk.clear();
        }
        if self.bytes.is_empty() {
            self.bytes.push(Vec::new());
        }
        self.alignment = limits
            .min_storage_buffer_offset_alignment
            .max(limits.min_uniform_buffer_offset_alignment) as usize;
    }

    /// Appends one binding, or its zero-initialized minimum when there are no elements.
    pub fn push(&mut self, bytes: &[u8], minimum: usize) -> Region {
        self.push_parts(&[bytes], minimum)
    }

    /// Appends disjoint pieces as one contiguous shader binding.
    pub fn push_parts(&mut self, parts: &[&[u8]], minimum: usize) -> Region {
        let size = parts
            .iter()
            .map(|part| part.len())
            .sum::<usize>()
            .max(minimum);
        let mut offset = self.bytes[self.used - 1]
            .len()
            .next_multiple_of(self.alignment);
        if offset > self.limit.saturating_sub(size) {
            if self.used == self.bytes.len() {
                self.bytes.push(Vec::new());
            }
            self.used += 1;
            offset = 0;
        }
        let buffer = self.used - 1;
        let chunk = &mut self.bytes[buffer];
        chunk.resize(offset, 0);
        for part in parts {
            chunk.extend_from_slice(part);
        }
        chunk.resize(offset + size, 0);
        Region {
            buffer,
            offset: offset as u64,
            size: NonZeroU64::new(size as u64).expect("nonempty binding"),
        }
    }

    pub fn bytes(&self) -> u64 {
        self.bytes[..self.used]
            .iter()
            .map(|chunk| chunk.len() as u64)
            .sum()
    }

    pub fn buffers(
        &mut self,
        device: &wgpu::Device,
        queue: Option<&wgpu::Queue>,
    ) -> Vec<wgpu::Buffer> {
        let size = self.bytes[0].len() as u64;
        let capacity_limit = MAX_CAPACITY.min(device.limits().max_buffer_size);
        if let Some(queue) = queue
            && self.used == 1
            && size <= capacity_limit
        {
            let slot = &mut self.slots[self.next];
            let buffer = match slot {
                Some(buffer) if buffer.size() >= size => buffer,
                entry => {
                    let capacity = size
                        .next_power_of_two()
                        .max(MIN_CAPACITY)
                        .min(capacity_limit);
                    entry.insert(device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("CPUI retained frame inputs"),
                        size: capacity,
                        usage: USAGE | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    }))
                }
            };
            // Queue writes land before the next submission and after all previously submitted
            // GPU reads. A slot can wrap without making the CPU wait for completion.
            queue.write_buffer(buffer, 0, &self.bytes[0]);
            self.next = (self.next + 1) % SLOTS;
            return vec![buffer.clone()];
        }

        // Very large exceptional frames keep their previous limits and do not grow the ring.
        // Encoder-only callers can submit in any order, so their inputs are owned by the pass.
        let buffers = self.bytes[..self.used]
            .iter()
            .map(|chunk| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("CPUI transient frame inputs"),
                    contents: chunk,
                    usage: USAGE,
                })
            })
            .collect();
        self.bytes.truncate(1);
        for chunk in &mut self.bytes {
            if chunk.capacity() as u64 > MAX_CAPACITY {
                *chunk = Vec::new();
            }
        }
        buffers
    }
}

#[cfg(test)]
#[test]
fn idle_trim_drops_oversized_staging_and_allows_reuse() {
    let mut uploads = Uploads::default();
    let limits = wgpu::Limits::default();
    uploads.begin(&limits);
    uploads.push(&[], 2 << 20);
    uploads.trim_idle();
    assert!(uploads.bytes.is_empty());
    uploads.begin(&limits);
    uploads.push(&[1; 16], 16);
    assert_eq!(uploads.bytes(), 16);
    let capacity = uploads.bytes[0].capacity();
    uploads.trim_idle();
    assert_eq!(uploads.bytes[0].capacity(), capacity);
}
