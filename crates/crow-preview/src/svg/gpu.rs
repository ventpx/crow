//! GPU buffers and pixel passes shared by SVG drawing and filters.

use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use wgpu::util::DeviceExt;
use crow_gpu_platform::wgpu;

use super::render::Area;

pub(super) struct GpuLayer {
    pub buffer: wgpu::Buffer,
    pub width: usize,
    pub height: usize,
    pub touched: Area,
}

impl GpuLayer {
    pub(super) fn full(&self) -> Area {
        Area {
            x0: 0,
            y0: 0,
            x1: self.width,
            y1: self.height,
        }
    }
}

pub(super) struct GpuSvg {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub encoder: wgpu::CommandEncoder,
    pipeline: &'static wgpu::ComputePipeline,
    empty: wgpu::Buffer,
    passes: u32,
    _job: MutexGuard<'static, ()>,
}

impl GpuSvg {
    pub(super) fn new() -> Self {
        static PIPELINE: OnceLock<wgpu::ComputePipeline> = OnceLock::new();
        static JOB: Mutex<()> = Mutex::new(());
        // Independent assets share one GPU. Do not let multiple workers reserve
        // unsubmitted command buffers from the same finite device pool.
        let job = JOB.lock().unwrap_or_else(PoisonError::into_inner);
        let (device, queue) = crow_gpu_platform::offscreen_device()
            .expect("SVG rasterization requires the crow GPU device");
        let pipeline = PIPELINE.get_or_init(|| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("gpu/paint.wgsl"),
                source: wgpu::ShaderSource::Wgsl(
                    concat!(
                        include_str!("../../../../vendor/crow-gpu-platform/src/edge.wgsl"),
                        "\n",
                        include_str!("gpu/paint.wgsl")
                    )
                    .into(),
                ),
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("SVG scene"),
                layout: None,
                module: &shader,
                entry_point: Some("paint"),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("SVG draw"),
        });
        let empty = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("SVG unused input"),
            contents: &[0; 4],
            usage: wgpu::BufferUsages::STORAGE,
        });
        Self {
            device,
            queue,
            encoder,
            pipeline,
            empty,
            passes: 0,
            _job: job,
        }
    }

    pub(super) fn before_pass(&mut self) {
        // Keep the number of live Metal command encoders bounded even for SVGs
        // that build thousands of clip or mask layers.
        const BATCH_PASSES: u32 = 32;
        if self.passes == BATCH_PASSES {
            let next = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("SVG draw"),
                });
            let completed = std::mem::replace(&mut self.encoder, next);
            self.queue.submit([completed.finish()]);
            self.passes = 0;
        }
        self.passes += 1;
    }

    pub(super) fn layer(&self, width: usize, height: usize) -> GpuLayer {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("SVG layer"),
            size: (width as u64 * height as u64 * 4).max(4),
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        GpuLayer {
            buffer,
            width,
            height,
            touched: Area::EMPTY,
        }
    }

    pub(super) fn data(&self, label: &'static str, bytes: &[u8]) -> wgpu::Buffer {
        self.device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytes,
                usage: wgpu::BufferUsages::STORAGE,
            })
    }

    pub(super) fn pass(
        &mut self,
        layer: &GpuLayer,
        area: Area,
        operation: u32,
        settings: &[u32],
        first: Option<&wgpu::Buffer>,
        second: Option<&wgpu::Buffer>,
    ) {
        if area.is_empty() {
            return;
        }
        self.before_pass();
        let width = (area.x1 - area.x0) as u32;
        let height = (area.y1 - area.y0) as u32;
        let mut config = [0u32; 32];
        config[..6].copy_from_slice(&[
            area.x0 as u32,
            area.y0 as u32,
            width,
            height,
            layer.width as u32,
            operation,
        ]);
        config[6..6 + settings.len()].copy_from_slice(settings);
        let bytes: Vec<u8> = config.into_iter().flat_map(u32::to_le_bytes).collect();
        let args = self.data("SVG operation", &bytes);
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: layer.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: args.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: first.unwrap_or(&self.empty).as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: second.unwrap_or(&self.empty).as_entire_binding(),
                },
            ],
        });
        let mut pass = self
            .encoder
            .begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(self.pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(width.div_ceil(8), height.div_ceil(8), 1);
    }

    pub(super) fn rgba(mut self, layer: GpuLayer) -> Vec<u8> {
        self.pass(&layer, layer.touched, 7, &[], None, None);
        let size = (layer.width * layer.height * 4) as u64;
        let output = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("SVG RGBA image"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.encoder
            .copy_buffer_to_buffer(&layer.buffer, 0, &output, 0, size);
        let index = self.queue.submit([self.encoder.finish()]);
        let (send, receive) = std::sync::mpsc::channel();
        let slice = output.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(index),
                timeout: None,
            })
            .expect("SVG GPU submission completed");
        receive
            .recv()
            .expect("SVG image map callback")
            .expect("map SVG image");
        slice.get_mapped_range().to_vec()
    }
}
