//! Ordered 2D primitives rasterized into a GPU-resident frame.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

pub(crate) use self::scene::CapturedPixels;
pub use self::scene::{ImageFilter, PixelRect, Scene};
pub(crate) use scene::damage::ScrollView;

pub(crate) mod atlas;
pub(crate) mod paths;
mod scene;
mod surface_pass;
mod upload;
pub(crate) mod window;

const TILE: u32 = 16;
// One storage buffer holds frame pixels. Check dimensions against the device's actual limit.
const PIXEL_BYTES: u32 = 4;

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct Params {
    width: u32,
    tiles_y: u32,
    tiles_x: u32,
    base: u32,
    options: [u32; 4],
    region: [u32; 4],
}

/// Texture-independent target for an ordered scene. The output is packed ARGB8 in row order.
pub struct Canvas {
    pixels: wgpu::Buffer,
    compute: wgpu::ComputePipeline,
    scroll: std::cell::OnceCell<wgpu::ComputePipeline>,
    module: wgpu::ShaderModule,
    atlas: atlas::Atlas,
    wallpaper: RefCell<Option<(Arc<[u32]>, wgpu::Buffer)>>,
    empty_wallpaper: wgpu::Buffer,
    empty_captures: wgpu::Buffer,
    uploads: RefCell<upload::Uploads>,
    upload_bytes: Cell<u64>,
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
                    include_str!("../../../crow-gpu-platform/src/edge.wgsl"),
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
        let empty_captures = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("CPUI empty captures"),
            size: u64::from(PIXEL_BYTES),
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        Some(Self {
            pixels,
            compute,
            scroll: Default::default(),
            module,
            atlas,
            wallpaper: RefCell::new(None),
            empty_wallpaper,
            empty_captures,
            uploads: RefCell::default(),
            upload_bytes: Cell::new(0),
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
        self.encode_impl(scene, device, None, encoder, None, &[])
    }

    /// Records a scene using queue-ordered, reusable input buffers.
    ///
    /// Submit the encoder before recording another frame with this method. Queue writes and the
    /// draw reading them must be submitted together.
    pub fn encode_with_queue(
        &self,
        scene: &Scene,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
    ) -> bool {
        self.encode_impl(scene, device, Some(queue), encoder, None, &[])
    }

    fn encode_retained(
        &self,
        scene: &mut Scene,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        update: &scene::damage::Update,
    ) -> bool {
        use scene::damage::Update;
        match update {
            Update::Reuse => {
                self.upload_bytes.set(0);
                true
            }
            Update::Patch(rect) => {
                let regions = std::slice::from_ref(rect);
                scene.restrict_to(regions);
                self.encode_impl(scene, device, Some(queue), encoder, None, regions)
            }
            Update::Batch(regions, shift) => {
                if let Some(shift) = shift {
                    self.shift_pixels(*shift, device, encoder);
                }
                if regions.is_empty() {
                    self.upload_bytes.set(size_of::<Params>() as u64);
                    return true;
                }
                scene.restrict_to(regions);
                let encoded = self.encode_impl(scene, device, Some(queue), encoder, None, regions);
                if shift.is_some() {
                    self.upload_bytes
                        .set(self.upload_bytes.get() + size_of::<Params>() as u64);
                }
                encoded
            }
            Update::Seed | Update::Full => self.encode_with_queue(scene, device, queue, encoder),
        }
    }

    fn shift_pixels(
        &self,
        shift: scene::damage::Shift,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        let pipeline = self.scroll.get_or_init(|| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("CPUI vertical scroll"),
                layout: None,
                module: &self.module,
                entry_point: Some("scroll_rows"),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let [x, y, r, b] = shift.dest;
        let params = Params {
            width: self.width,
            region: [x, y, r - x, b - y],
            options: [shift.dy.unsigned_abs(), u32::from(shift.dy > 0), 0, 0],
            ..Params::zeroed()
        };
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("CPUI scroll bounds"),
            contents: bytemuck::bytes_of(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("CPUI scroll pixels"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.pixels.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: uniform.as_entire_binding(),
                },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.dispatch_workgroups((r - x).div_ceil(64), shift.dy.unsigned_abs(), 1);
    }

    fn direct_pipeline(
        &self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
        surface_pass::pipeline(device, &self.module, format)
    }

    fn encode_direct(
        &self,
        scene: &Scene,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        pass: surface_pass::SurfacePass<'_>,
    ) -> bool {
        debug_assert!(scene.can_render_direct());
        self.encode_impl(scene, device, Some(queue), encoder, Some(pass), &[])
    }

    /// Bytes of CPU-generated scene data uploaded by the latest successful encode.
    pub fn upload_bytes(&self) -> u64 {
        self.upload_bytes.get()
    }

    fn encode_impl(
        &self,
        scene: &Scene,
        device: &wgpu::Device,
        queue: Option<&wgpu::Queue>,
        encoder: &mut wgpu::CommandEncoder,
        mut direct: Option<surface_pass::SurfacePass<'_>>,
        damage: &[[u32; 4]],
    ) -> bool {
        // A direct pass writes the surface, not the retained pixel buffer.
        let (width, height) = if direct.is_some() {
            scene.target
        } else {
            (self.width, self.height)
        };
        let max = device.limits().max_storage_buffer_binding_size as usize;
        let size = u64::from(scene.capture_words()) * u64::from(PIXEL_BYTES);
        if size > max as u64 || scene.input_words() > max / PIXEL_BYTES as usize {
            return false;
        }
        let Some(wallpaper) = self.wallpaper_buffer(scene, device, max) else {
            return false;
        };

        // Start from the base color even for a patch. Only passes after a capture
        // may blend over the existing destination inside the region.
        let mut spans = Vec::with_capacity(scene.cuts().len() + 1);
        let mut start = 0;
        debug_assert!(damage.is_empty() || scene.can_render_direct());
        for i in 0..damage.len().max(scene.cuts().len() + 1) {
            let end = scene
                .cuts()
                .get(i)
                .map_or(scene.draws().len(), |cut| cut.before);
            let draws = &scene.draws()[start..end];
            let bounds = if !damage.is_empty() {
                Some(damage[i])
            } else if spans.is_empty() {
                Some([0, 0, width, height])
            } else {
                Scene::visible_bounds(draws, width, height)
            };
            let pass = if let Some([left, top, right, bottom]) = bounds {
                let Some((tiles_x, bins)) = Scene::bins(draws, [left, top, right, bottom]) else {
                    return false;
                };
                if std::mem::size_of_val(draws) > max
                    || std::mem::size_of_val(bins.as_slice()) > max
                {
                    return false;
                }
                Some((bins, tiles_x, [left, top, right - left, bottom - top]))
            } else {
                None
            };
            spans.push((start..end, pass));
            if damage.is_empty() {
                start = end;
            }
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
        let mut uploads = self.uploads.borrow_mut();
        uploads.begin(&device.limits());
        let mut all_draws: Vec<_> = scene.draws().iter().map(scene::Draw::for_upload).collect();
        let (data, atlas) = self
            .atlas
            .prepare(scene, &mut all_draws, device, &mut uploads);
        let mut load = false;
        let mut shared_draws = None;
        let spans: Vec<_> = spans
            .into_iter()
            .map(|(range, pass)| {
                pass.map(|(bins, tiles_x, region)| {
                    let params = Params {
                        width,
                        tiles_y: (region[1] + region[3]).div_ceil(TILE) - region[1] / TILE,
                        tiles_x,
                        base: scene.base(),
                        region,
                        options: [
                            u32::from(scene.alpha()),
                            u32::from(load),
                            u32::from(scene.export_bitmap()),
                            0,
                        ],
                    };
                    load = damage.is_empty();
                    let uniform = uploads.push(bytemuck::bytes_of(&params), size_of::<Params>());
                    let draws = shared_draws.unwrap_or_else(|| {
                        uploads.push(
                            bytemuck::cast_slice(&all_draws[range.clone()]),
                            size_of::<scene::Draw>(),
                        )
                    });
                    if !damage.is_empty() {
                        shared_draws = Some(draws);
                    }
                    let bins = uploads.push(bytemuck::cast_slice(&bins), 4);
                    (range, uniform, draws, bins, region)
                })
            })
            .collect();
        self.upload_bytes.set(uploads.bytes());
        let buffers = uploads.buffers(device, queue);
        if let Some(atlas) = atlas {
            self.atlas.encode(atlas, data, &buffers, device, encoder);
        }
        // Bind one retained image directly instead of allocating and copying it every frame.
        let single = scene.captures().len() == 1;
        let captures = if single {
            scene.captures()[0]
                .pixels
                .buffer(device)
                .expect("device checked above")
                .clone()
        } else if size == 0 {
            self.empty_captures.clone()
        } else {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("CPUI capture sources"),
                size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            })
        };
        let mut uploaded = vec![single; scene.captures().len()];
        for (span, inputs) in spans.into_iter().enumerate() {
            if let Some((range, uniform, draws, bins, region)) = inputs {
                for offset in all_draws[range]
                    .iter()
                    .filter_map(scene::Draw::capture_offset)
                {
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
                let entries = [
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.pixels.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: draws.binding(&buffers),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: data.binding(&buffers),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: bins.binding(&buffers),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: uniform.binding(&buffers),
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
                ];
                if let Some(pass) = direct.take() {
                    pass.encode(device, encoder, &entries[1..]);
                    continue;
                }
                let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("CPUI raster resources"),
                    layout: &self.compute.get_bind_group_layout(0),
                    entries: &entries,
                });
                {
                    let mut pass =
                        encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
                    pass.set_pipeline(&self.compute);
                    pass.set_bind_group(0, &bindings, &[]);
                    pass.dispatch_workgroups(region[2].div_ceil(8), region[3].div_ceil(8), 1);
                }
            }
            if let Some(cut) = scene.cuts().get(span) {
                let buffer = cut.pixels.buffer(device).expect("capture allocated above");
                let [left, top, right, bottom] = cut.pixels.area.map(|edge| edge as u64);
                let columns = right - left;
                let stride = u64::from(self.width);
                let bytes = u64::from(PIXEL_BYTES);
                if columns == stride {
                    encoder.copy_buffer_to_buffer(
                        &self.pixels,
                        top * stride * bytes,
                        buffer,
                        0,
                        (bottom - top) * stride * bytes,
                    );
                } else {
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

#[cfg(test)]
mod tests;
