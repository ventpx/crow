//! Presents GPU raster output directly to a winit surface without a framebuffer readback.

use std::sync::Arc;
use std::time::{Duration, Instant};

use wgpu::util::DeviceExt;
use winit::window::Window;

use super::{Canvas, Scene};
use timing::{FrameTiming, Timing};

mod timing;

pub(crate) struct Target {
    pub window: Arc<Window>,
    pub platform: crow_gpu_platform::Presenter,
    pub scene: Scene,
    canvas: Option<Canvas>,
    blit: wgpu::RenderPipeline,
    timing: Option<Timing>,
}

impl Target {
    pub fn new(window: Arc<Window>, platform: crow_gpu_platform::Presenter) -> Self {
        let device = platform.device();
        let module = device.create_shader_module(wgpu::include_wgsl!("present.wgsl"));
        let blit = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("CPUI native presentation"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: platform.format(),
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview: None,
            cache: None,
        });
        let timing = Timing::new(device, platform.queue());
        Self {
            window,
            platform,
            scene: Scene::default(),
            canvas: None,
            blit,
            timing,
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if self.platform.size() != (width, height) {
            self.platform.resize(width, height);
        }
    }

    pub fn timing_enabled(&self) -> bool {
        self.timing.is_some()
    }

    pub fn draw(
        &mut self,
        frame: wgpu::SurfaceTexture,
        cpu_timing: Option<(Duration, Duration)>,
    ) -> bool {
        let (width, height) = self.platform.size();
        let device = self.platform.device();
        if let Some(timing) = self.timing.as_mut() {
            timing.poll(device);
        }
        let encode_started = cpu_timing.map(|_| Instant::now());
        if self.canvas.is_none() {
            self.canvas = Canvas::new(device, width, height);
        }
        let Some(canvas) = &mut self.canvas else {
            return false;
        };
        if !canvas.resize(device, width, height) {
            return false;
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("CPUI frame"),
        });
        let sample = self
            .timing
            .as_ref()
            .and_then(|timing| timing.begin(&mut encoder));
        if !canvas.encode(&self.scene, device, &mut encoder) {
            return false;
        }
        let view = self.platform.view(&frame);
        let dimensions = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("CPUI presentation width"),
            contents: bytemuck::cast_slice(&[width, height, 0, 0]),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let resources = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("CPUI presentation inputs"),
            layout: &self.blit.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: canvas.pixels().as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: dimensions.as_entire_binding(),
                },
            ],
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("CPUI window blit"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: sample
                    .and(self.timing.as_ref())
                    .map(Timing::blit_timestamps),
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.blit);
            pass.set_bind_group(0, &resources, &[]);
            pass.draw(0..3, 0..1);
        }
        if let Some((slot, timing)) = sample.zip(self.timing.as_ref()) {
            timing.resolve(slot, &mut encoder);
        }
        let frame_commands = encoder.finish();
        let after_encode = encode_started.map(|start| (start.elapsed(), Instant::now()));
        self.platform.queue().submit([frame_commands]);
        let after_submit =
            after_encode.map(|(encode, start)| (encode, start.elapsed(), Instant::now()));
        self.platform.present(frame);
        if let (Some(timing), Some((acquire, record)), Some((encode, submit, start))) =
            (self.timing.as_mut(), cpu_timing, after_submit)
        {
            timing.submitted(
                sample,
                FrameTiming {
                    size: (width, height),
                    acquire,
                    record,
                    encode,
                    submit,
                    present: start.elapsed(),
                },
            );
        }
        true
    }
}
