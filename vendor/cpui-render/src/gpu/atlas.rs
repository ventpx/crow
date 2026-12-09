//! Bounded, GPU-generated glyph coverage retained by a canvas across its frames.

use std::cell::RefCell;
use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};

use super::Scene;
use super::scene::{Draw, GlyphId};
use super::upload::{Region, Uploads};
use crate::text::glyphs::GlyphKey;

const MAX_ATLAS_PIXELS: u32 = 1 << 20;
const MAX_CACHED_SIDE: u32 = 128;

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(crate) struct Identity {
    pub revision: u64,
    pub key: GlyphKey,
    pub optical: i16,
    pub layer: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Job {
    draw: Draw,
    target: [u32; 4],
}

#[derive(Default)]
struct Cache {
    entries: HashMap<Identity, u32>,
    used: u32,
}

#[derive(Clone, Copy)]
enum OutlineLocation {
    Atlas(u32),
    DrawData(u32),
}

pub(super) struct Batch {
    jobs: Region,
    groups: [u32; 3],
}

pub(super) struct Atlas {
    pub pixels: wgpu::Buffer,
    capacity: u32,
    cache: RefCell<Cache>,
    pipeline: wgpu::ComputePipeline,
}

impl Atlas {
    pub fn new(device: &wgpu::Device, shader: &wgpu::ShaderModule) -> Self {
        let capacity = MAX_ATLAS_PIXELS.min(device.limits().max_storage_buffer_binding_size / 4);
        let pixels = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("CPUI glyph coverage atlas"),
            size: u64::from(capacity) * 4,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("CPUI glyph outline coverage"),
            layout: None,
            module: shader,
            entry_point: Some("cache_glyph"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self {
            pixels,
            capacity,
            cache: RefCell::default(),
            pipeline,
        }
    }

    pub fn prepare(
        &self,
        scene: &Scene,
        draws: &mut [Draw],
        device: &wgpu::Device,
        uploads: &mut Uploads,
    ) -> (Region, Option<Batch>) {
        let mut cache = self.cache.borrow_mut();
        let glyphs = scene.glyphs();
        let (needed, working_set) = glyphs.iter().fold((0u64, 0u64), |(needed, total), glyph| {
            let pixels =
                glyph_size(glyph).map_or(0, |(width, height)| u64::from(width) * u64::from(height));
            let missing = if cache.entries.contains_key(&glyph.id) {
                0
            } else {
                pixels
            };
            (needed + missing, total + pixels)
        });
        let capacity = u64::from(self.capacity);
        // A working set larger than the atlas would otherwise evict every frame. Keep existing
        // entries and draw the remainder directly on the GPU in that case.
        if needed > 0 && working_set <= capacity && u64::from(cache.used) + needed > capacity {
            cache.entries.clear();
            cache.used = 0;
        }

        let mut words = scene.data().len() as u32;
        let mut parts = vec![bytemuck::cast_slice(scene.data())];
        let mut locations = Vec::with_capacity(glyphs.len());
        let mut jobs = Vec::new();
        let (mut max_width, mut max_height) = (0, 0);
        let max_jobs = device.limits().max_compute_workgroups_per_dimension as usize;
        for glyph in glyphs {
            let location = if let Some(&offset) = cache.entries.get(&glyph.id) {
                OutlineLocation::Atlas(offset)
            } else {
                let outline_offset = words;
                let outline = glyph.outline.words();
                words += outline.len() as u32;
                parts.push(bytemuck::cast_slice(outline));
                if let Some((width, height)) = glyph_size(glyph)
                    && jobs.len() < max_jobs
                    && cache.used + width * height <= self.capacity
                {
                    let offset = cache.used;
                    cache.used += width * height;
                    cache.entries.insert(glyph.id, offset);
                    let mut draw = glyph.draw;
                    draw.set_outline_offset(outline_offset);
                    jobs.push(Job {
                        draw,
                        target: [offset, width, height, 0],
                    });
                    max_width = max_width.max(width);
                    max_height = max_height.max(height);
                    OutlineLocation::Atlas(offset)
                } else {
                    OutlineLocation::DrawData(outline_offset)
                }
            };
            locations.push(location);
        }

        for &(draw, glyph) in scene.glyph_draws() {
            match locations[glyph] {
                OutlineLocation::Atlas(offset) => draws[draw].cached_glyph(offset),
                OutlineLocation::DrawData(offset) => draws[draw].set_outline_offset(offset),
            }
        }
        let data = uploads.push_parts(&parts, 4);
        let batch = (!jobs.is_empty()).then(|| Batch {
            jobs: uploads.push(bytemuck::cast_slice(&jobs), size_of::<Job>()),
            groups: [
                max_width.div_ceil(8),
                max_height.div_ceil(8),
                jobs.len() as u32,
            ],
        });
        (data, batch)
    }

    pub fn encode(
        &self,
        batch: Batch,
        data: Region,
        buffers: &[wgpu::Buffer],
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("CPUI glyph atlas inputs"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: data.binding(buffers),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: self.pixels.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: batch.jobs.binding(buffers),
                },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        let [x, y, z] = batch.groups;
        pass.dispatch_workgroups(x, y, z);
    }
}

fn glyph_size(glyph: &GlyphId) -> Option<(u32, u32)> {
    let (width, height) = glyph.draw.size();
    (width > 0 && height > 0 && width <= MAX_CACHED_SIDE && height <= MAX_CACHED_SIDE)
        .then_some((width, height))
}
