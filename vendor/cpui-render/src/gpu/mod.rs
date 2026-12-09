//! Ordered 2D primitives rasterized into a GPU-resident frame.

use std::cell::RefCell;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

pub(crate) use self::scene::CapturedPixels;
pub use self::scene::{ImageFilter, PixelRect, Scene};

pub(crate) mod atlas;
pub(crate) mod paths;
mod scene;
pub(crate) mod window;

const TILE: u32 = 16;
// One storage buffer holds frame pixels. Check dimensions against the device's actual limit.
const PIXEL_BYTES: u32 = 4;

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct Params {
    width: u32,
    height: u32,
    tiles_x: u32,
    base: u32,
    options: [u32; 4],
}

/// Texture-independent target for an ordered scene. The output is packed ARGB8 in row order.
pub struct Canvas {
    pixels: wgpu::Buffer,
    compute: wgpu::ComputePipeline,
    atlas: atlas::Atlas,
    wallpaper: RefCell<Option<(Arc<[u32]>, wgpu::Buffer)>>,
    empty_wallpaper: wgpu::Buffer,
    width: u32,
    height: u32,
}

impl Canvas {
    /// Creates an opaque GPU canvas within the device's storage-buffer size limit.
    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Option<Self> {
        let pixels = frame_pixels(device, width, height)?;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("raster.wgsl"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("../../../winc-gpu-platform/src/edge.wgsl"),
                    "\n",
                    include_str!("raster.wgsl")
                )
                .into(),
            ),
        });
        let compute = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("CPUI 2D raster and composition"),
            layout: None,
            module: &module,
            entry_point: Some("raster"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        let atlas = atlas::Atlas::new(device, &module);
        let empty_wallpaper = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("CPUI empty wallpaper"),
            size: u64::from(PIXEL_BYTES),
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        Some(Self {
            pixels,
            compute,
            atlas,
            wallpaper: RefCell::new(None),
            empty_wallpaper,
            width,
            height,
        })
    }

    /// Updates only the framebuffer size, leaving resident glyph masks and pipelines in place.
    pub(crate) fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) -> bool {
        if (self.width, self.height) != (width, height) {
            let Some(pixels) = frame_pixels(device, width, height) else {
                return false;
            };
            self.pixels = pixels;
            self.width = width;
            self.height = height;
        }
        true
    }

    /// Returns the resident pixel buffer. Submitting the encoder makes the frame available.
    pub fn pixels(&self) -> &wgpu::Buffer {
        &self.pixels
    }

    /// Records the scene and its ordered capture copies without a CPU framebuffer or readback.
    pub fn encode(
        &self,
        scene: &Scene,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
    ) -> bool {
        let tiles_x = self.width.div_ceil(TILE);
        let max = device.limits().max_storage_buffer_binding_size as usize;
        let size = u64::from(scene.capture_words()) * u64::from(PIXEL_BYTES);
        let data = bytemuck::cast_slice(scene.data());
        if size > max as u64 || data.len() > max {
            return false;
        }
        let Some(wallpaper) = self.wallpaper_buffer(scene, device, max) else {
            return false;
        };

        // A capture divides drawing into consecutive passes. The first pass initializes every
        // pixel. Later passes load the existing destination to preserve the blend order.
        let mut spans = Vec::with_capacity(scene.cuts().len() + 1);
        let mut start = 0;
        let ends = scene.cuts().iter().map(|cut| cut.before);
        for end in ends.chain(std::iter::once(scene.draws().len())) {
            let draws = &scene.draws()[start..end];
            let needs_pass = start < end || spans.is_empty();
            let bins = if needs_pass {
                let Some(bins) = Scene::bins(draws, self.width, self.height, tiles_x) else {
                    return false;
                };
                if std::mem::size_of_val(draws) > max
                    || std::mem::size_of_val(bins.as_slice()) > max
                {
                    return false;
                }
                Some(bins)
            } else {
                None
            };
            spans.push((start..end, bins));
            start = end;
        }

        for cut in scene.cuts() {
            cut.pixels.allocate(device);
        }
        if scene
            .captures()
            .iter()
            .any(|source| source.pixels.buffer(device).is_none())
        {
            return false;
        }
        let upload = |label: &str, contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        let data = upload(
            "CPUI edges and images",
            if data.is_empty() { &[0; 4] } else { data },
            wgpu::BufferUsages::STORAGE,
        );
        let mut all_draws = scene.draws().to_vec();
        self.atlas
            .encode(scene, &mut all_draws, &data, device, encoder);
        let captures = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("CPUI capture sources"),
            size: size.max(u64::from(PIXEL_BYTES)),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let mut uploaded = vec![false; scene.captures().len()];
        let mut load = false;
        for (span, (range, bins)) in spans.into_iter().enumerate() {
            if let Some(bins) = bins {
                let draws = &all_draws[range];
                for offset in draws.iter().filter_map(scene::Draw::capture_offset) {
                    let index = scene
                        .captures()
                        .binary_search_by_key(&offset, |source| source.offset)
                        .expect("draw references its recorded capture");
                    if uploaded[index] {
                        continue;
                    }
                    uploaded[index] = true;
                    let source = &scene.captures()[index];
                    let buffer = source.pixels.buffer(device).expect("device checked above");
                    encoder.copy_buffer_to_buffer(
                        buffer,
                        0,
                        &captures,
                        u64::from(offset) * u64::from(PIXEL_BYTES),
                        u64::from(source.pixels.words()) * u64::from(PIXEL_BYTES),
                    );
                }
                let params = Params {
                    width: self.width,
                    height: self.height,
                    tiles_x,
                    base: scene.base(),
                    options: [
                        u32::from(scene.alpha()),
                        u32::from(load),
                        u32::from(scene.export_bitmap()),
                        0,
                    ],
                };
                let uniform = upload(
                    "CPUI dimensions and pass state",
                    bytemuck::bytes_of(&params),
                    wgpu::BufferUsages::UNIFORM,
                );
                let draws = bytemuck::cast_slice(draws);
                let empty = [0; size_of::<scene::Draw>()];
                let draw = upload(
                    "CPUI commands",
                    if draws.is_empty() { &empty } else { draws },
                    wgpu::BufferUsages::STORAGE,
                );
                let bins = upload(
                    "CPUI tile lists",
                    bytemuck::cast_slice(&bins),
                    wgpu::BufferUsages::STORAGE,
                );
                let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("CPUI raster resources"),
                    layout: &self.compute.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: self.pixels.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: draw.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: data.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: bins.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: uniform.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 5,
                            resource: captures.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 6,
                            resource: self.atlas.pixels.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 7,
                            resource: wallpaper.as_entire_binding(),
                        },
                    ],
                });
                {
                    let mut pass =
                        encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
                    pass.set_pipeline(&self.compute);
                    pass.set_bind_group(0, &bindings, &[]);
                    pass.dispatch_workgroups(self.width.div_ceil(8), self.height.div_ceil(8), 1);
                }
                load = true;
            }
            if let Some(cut) = scene.cuts().get(span) {
                let buffer = cut.pixels.buffer(device).expect("capture allocated above");
                let [left, top, right, bottom] = cut.pixels.area.map(|edge| edge as u64);
                let columns = right - left;
                let stride = u64::from(self.width);
                let bytes = u64::from(PIXEL_BYTES);
                for y in top..bottom {
                    encoder.copy_buffer_to_buffer(
                        &self.pixels,
                        (y * stride + left) * bytes,
                        buffer,
                        (y - top) * columns * bytes,
                        columns * bytes,
                    );
                }
            }
        }
        true
    }

    fn wallpaper_buffer(
        &self,
        scene: &Scene,
        device: &wgpu::Device,
        max: usize,
    ) -> Option<wgpu::Buffer> {
        let mut cached = self.wallpaper.borrow_mut();
        let Some(pixels) = scene.wallpaper_pixels() else {
            *cached = None;
            return Some(self.empty_wallpaper.clone());
        };
        if let Some((previous, buffer)) = cached.as_ref()
            && Arc::ptr_eq(previous, pixels)
        {
            return Some(buffer.clone());
        }
        let bytes: &[u8] = bytemuck::cast_slice(pixels);
        if bytes.len() > max {
            return None;
        }
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("CPUI resident wallpaper RGBA"),
            contents: bytes,
            usage: wgpu::BufferUsages::STORAGE,
        });
        *cached = Some((Arc::clone(pixels), buffer.clone()));
        Some(buffer)
    }
}

fn frame_pixels(device: &wgpu::Device, width: u32, height: u32) -> Option<wgpu::Buffer> {
    let bytes = width.checked_mul(height)?.checked_mul(PIXEL_BYTES)?;
    if bytes == 0 || bytes > device.limits().max_storage_buffer_binding_size {
        return None;
    }
    Some(device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("CPUI resident pixels"),
        size: u64::from(bytes),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    }))
}
