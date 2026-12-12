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
    pub adjustment: crate::text::antialias::MaskAdjustment,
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
        // If even a completely cold frame would fit in the tail, skip the
        // extra hash lookup per glyph. Oversized frames keep their resident set.
        let pixels =
            |glyph: &GlyphId| glyph_size(glyph).map_or(0, |(w, h)| u64::from(w) * u64::from(h));
        let working_set: u64 = glyphs.iter().map(pixels).sum();
        let remaining = u64::from(self.capacity - cache.used);
        if working_set > remaining && working_set <= u64::from(self.capacity) {
            let needed: u64 = glyphs
                .iter()
                .filter(|glyph| !cache.entries.contains_key(&glyph.id))
                .map(pixels)
                .sum();
            if needed > remaining {
                cache.entries.clear();
                cache.used = 0;
            }
        }

        let mut words = scene.data().len() as u32;
        let data = bytemuck::cast_slice(scene.data());
        let mut parts = Vec::new();
        let mut locations = Vec::with_capacity(glyphs.len());
        let mut jobs = Vec::new();
        let (mut max_width, mut max_height) = (0, 0);
        let max_jobs = device.limits().max_compute_workgroups_per_dimension as usize;
        for glyph in glyphs {
            let location = if let Some(&offset) = cache.entries.get(&glyph.id) {
                OutlineLocation::Atlas(offset)
            } else {
                if parts.is_empty() {
                    parts.push(data);
                }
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
        // Cached masks already include the coverage correction. Any miss (including a
        // glyph too large for the atlas) needs the table after the last outline.
        let data = if parts.is_empty() {
            uploads.push(data, 4)
        } else {
            parts.push(scene.gamma().expect("glyphs require a coverage table"));
            uploads.push_parts(&parts, 4)
        };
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
                    binding: 8,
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
