//! Presents GPU raster output directly to a winit surface without a framebuffer readback.

use std::sync::Arc;
use std::time::{Duration, Instant};

use wgpu::util::DeviceExt;
use winit::window::Window;

use super::scene::damage::{History, Update};
use super::{Canvas, Scene, surface_pass::SurfacePass};
use timing::{FrameTiming, Timing};

mod timing;

pub(crate) struct Target {
    pub window: Arc<Window>,
    pub platform: crow_gpu_platform::Presenter,
    pub scene: Scene,
    pub drawable_wait: Duration,
    canvas: Option<Canvas>,
    history: History,
    pub purgeable_at: Option<crate::Instant>,
    blit: wgpu::RenderPipeline,
    direct: Option<wgpu::RenderPipeline>,
    blit_bindings: Option<((u32, u32), wgpu::BindGroup)>,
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
            drawable_wait: Duration::ZERO,
            canvas: None,
            history: History::default(),
            purgeable_at: None,
            blit,
            direct: None,
            blit_bindings: None,
            timing,
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if self.platform.size() != (width, height) {
            self.history.invalidate();
            self.blit_bindings = None;
            self.platform.resize(width, height);
        }
    }

    /// Called from the existing event-loop deadline. Keep the atlas and pipelines
    /// warm, but release the window-sized storage and its presentation binding.
    pub fn release_idle_pixels(&mut self) {
        if self.purgeable_at.take().is_none() {
            return;
        }
        self.history = History::default();
        self.blit_bindings = None;
        if let Some(canvas) = &mut self.canvas {
            let device = self.platform.device();
            // The next draw resizes before encoding. A minimal valid buffer also
            // handles a window that happens to return at exactly 1 x 1.
            canvas.resize(device, 1, 1);
            let _ = device.poll(wgpu::PollType::Poll);
        }
    }

    pub fn timing_enabled(&self) -> bool {
        self.timing.is_some()
    }

    pub fn draw(
        &mut self,
        frame: wgpu::SurfaceTexture,
        cpu_timing: Option<(Duration, Duration)>,
        stale: bool,
    ) -> bool {
        let drawable_wait = std::mem::take(&mut self.drawable_wait);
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
        let queue = self.platform.queue();
        let view = self.platform.view(&frame);
        let size = (width, height);
        if stale {
            self.history.invalidate();
        }
        let update = self.history.plan(&self.scene, size);
        let direct = update == Update::Full && self.scene.can_render_direct();
        let mut presentation_upload = 0;
        if direct {
            let pipeline = self
                .direct
                .get_or_insert_with(|| canvas.direct_pipeline(device, self.platform.format()));
            let pass = SurfacePass {
                pipeline,
                view: &view,
                timestamps: sample
                    .and(self.timing.as_ref())
                    .map(Timing::blit_timestamps),
            };
            if !canvas.encode_direct(&self.scene, device, queue, &mut encoder, pass) {
                return false;
            }
        } else {
            if !canvas.encode_retained(&mut self.scene, device, queue, &mut encoder, update) {
                return false;
            }
            if self
                .blit_bindings
                .as_ref()
                .is_none_or(|(old, _)| *old != size)
            {
                let dimensions = [width, height, 0, 0];
                presentation_upload = std::mem::size_of_val(&dimensions) as u64;
                let dimensions = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("CPUI presentation dimensions"),
                    contents: bytemuck::bytes_of(&dimensions),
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
                self.blit_bindings = Some((size, resources));
            }
            let (_, resources) = self
                .blit_bindings
                .as_ref()
                .expect("blit resources initialized");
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
                pass.set_bind_group(0, resources, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        if let Some((slot, timing)) = sample.zip(self.timing.as_ref()) {
            timing.resolve(slot, &mut encoder);
        }
        let frame_commands = encoder.finish();
        let after_encode = encode_started.map(|start| (start.elapsed(), Instant::now()));
        queue.submit([frame_commands]);
        let after_submit =
            after_encode.map(|(encode, start)| (encode, start.elapsed(), Instant::now()));
        self.history.submitted(update);
        self.platform.present(frame);
        // Longer than a normal caret blink. Continuous input moves this one
        // deadline, and a direct-only window never schedules it.
        self.purgeable_at = self
            .blit_bindings
            .as_ref()
            .map(|_| crate::Instant::now() + Duration::from_secs(1));
        if let (Some(timing), Some((acquire, record)), Some((encode, submit, start))) =
            (self.timing.as_mut(), cpu_timing, after_submit)
        {
            timing.submitted(
                sample,
                FrameTiming {
                    size,
                    direct,
                    acquire,
                    drawable_wait,
                    record,
                    encode,
                    submit,
                    present: start.elapsed(),
                    raster_pixels: update.pixels(size),
                    upload_bytes: canvas.upload_bytes() + presentation_upload,
                },
            );
        }
        true
    }
}
