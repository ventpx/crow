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
    blit_bindings: Option<wgpu::BindGroup>,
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
            // Direct frames can resize the canvas and return to the previous dimensions
            // before the next blit. Its bindings would still read the old pixel buffer.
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
        self.scene = Scene::default();
        self.blit_bindings = None;
        if let Some(canvas) = &mut self.canvas {
            let device = self.platform.device();
            // The next draw resizes before encoding. A minimal valid buffer also
            // handles a window that happens to return at exactly 1 x 1.
            canvas.resize(device, 1, 1);
            canvas.uploads.get_mut().trim_idle();
            let _ = device.poll(wgpu::PollType::Poll);
        }
    }

    pub fn timing_enabled(&self) -> bool {
        self.timing.is_some()
    }

    pub fn unchanged(&self) -> bool {
        self.history.unchanged(&self.scene, self.platform.size())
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
            self.canvas = Canvas::new(device, 1, 1);
        }
        let Some(canvas) = &mut self.canvas else {
            return false;
        };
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
            if !canvas.resize(device, width, height) {
                return false;
            }
            if !canvas.encode_retained(&mut self.scene, device, queue, &mut encoder, &update) {
                return false;
            }
            // Packed ARGB words are already BGRA bytes on little-endian hosts.
            // Rotating surface images still need every row, even on a tiny patch.
            if cfg!(target_endian = "little")
                && self.platform.format() == wgpu::TextureFormat::Bgra8Unorm
                && frame
                    .texture
                    .usage()
                    .contains(wgpu::TextureUsages::COPY_DST)
                && (width * 4).is_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            {
                let timer = sample.and(self.timing.as_ref());
                if let Some(t) = timer {
                    t.copy_timestamp(&mut encoder, 1);
                }
                encoder.copy_buffer_to_texture(
                    wgpu::TexelCopyBufferInfo {
                        buffer: canvas.pixels(),
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(width * 4),
                            rows_per_image: None,
                        },
                    },
                    frame.texture.as_image_copy(),
                    frame.texture.size(),
                );
                if let Some(t) = timer {
                    t.copy_timestamp(&mut encoder, 2);
                }
            } else {
                if self.blit_bindings.is_none() {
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
                    self.blit_bindings = Some(resources);
                }
                let resources = self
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
        }
        if let Some((slot, timing)) = sample.zip(self.timing.as_ref()) {
            timing.resolve(slot, &mut encoder);
        }
        let frame_commands = encoder.finish();
        let after_encode = encode_started.map(|start| (start.elapsed(), Instant::now()));
        queue.submit([frame_commands]);
        let after_submit =
            after_encode.map(|(encode, start)| (encode, start.elapsed(), Instant::now()));
        let raster_pixels = update.pixels(size);
        self.history.submitted(update);
        self.platform.present(frame);
        // Longer than a normal caret blink. Continuous input moves this one
        // deadline. Direct frames only need cleanup after large uploads or captures.
        if !direct
            || self.purgeable_at.is_some()
            || canvas.upload_bytes() > 1 << 20
            || !self.scene.captures().is_empty()
        {
            self.purgeable_at = Some(crate::Instant::now() + Duration::from_secs(1));
        }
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
                    raster_pixels,
                    upload_bytes: canvas.upload_bytes() + presentation_upload,
                },
            );
        }
        true
    }
}

#[cfg(all(test, target_os = "windows"))]
#[test]
#[allow(deprecated)]
fn popup_after_direct_resize_binds_the_current_frame() {
    use winit::event_loop::EventLoop;
    use winit::platform::windows::EventLoopBuilderExtWindows;

    let events = EventLoop::builder().with_any_thread(true).build().unwrap();
    let window = Arc::new(
        events
            .create_window(Window::default_attributes().with_visible(false))
            .unwrap(),
    );
    let platform = crow_gpu_platform::Presenter::new(window.clone()).unwrap();
    if platform.adapter_info().backend == wgpu::Backend::Dx12 {
        let (offscreen, _) = crow_gpu_platform::offscreen_device().unwrap();
        assert_eq!(platform.device(), &offscreen);
    }
    let mut target = Target::new(window, platform);
    let draw = |target: &mut Target, width, popup| {
        target.resize(width, 80);
        target.scene.set_target((width, 80));
        target.scene.clear(0xff101010);
        if let Some(x) = popup {
            let area = [x, 10, x + 20, 70];
            target.scene.capture(area).unwrap();
            target.scene.rect(area, area, 0xffffffff, [0.0; 4]);
        }
        let frame = target.platform.acquire().unwrap();
        assert!(target.draw(frame, None, false));
    };

    draw(&mut target, 120, None);
    assert_eq!(target.canvas.as_ref().unwrap().pixels().size(), 4);
    draw(&mut target, 120, Some(45));
    let first = target.blit_bindings.clone().unwrap();
    draw(&mut target, 120, Some(15));
    assert_eq!(target.blit_bindings.as_ref().unwrap(), &first);
    // Without a popup these frames draw directly, bypassing the cached blit.
    draw(&mut target, 160, None);
    draw(&mut target, 120, None);
    draw(&mut target, 120, Some(80));
    assert_ne!(target.blit_bindings.as_ref().unwrap(), &first);
    target.release_idle_pixels();
    assert!(target.blit_bindings.is_none());
    assert_eq!(target.canvas.as_ref().unwrap().pixels().size(), 4);
    draw(&mut target, 120, None);
    assert_eq!(target.canvas.as_ref().unwrap().pixels().size(), 4);
    draw(&mut target, 120, Some(20));
    assert_eq!(
        target.canvas.as_ref().unwrap().pixels().size(),
        120 * 80 * 4
    );

    // Reuse the event loop: winit permits only one per process. A second submission
    // would seed retained pixels and schedule their release.
    let window = events
        .create_window(Window::default_attributes().with_visible(false))
        .unwrap();
    let mut renderer = crate::Renderer::new(
        Arc::new(window),
        crate::Color::hex(0x181820),
        &crate::FontSet::default(),
    )
    .unwrap();
    let paint = |frame: &mut crate::Frame<'_>| {
        frame.rect(
            crate::Rect::new(12.0, 12.0, 24.0, 24.0),
            crate::Color::hex(0x009955),
        );
    };
    assert!(renderer.draw(paint));
    for _ in 0..120 {
        assert!(renderer.draw_if_changed(paint));
    }
    assert!(renderer.purgeable_at().is_none());
    assert!(renderer.draw(paint));
    assert!(renderer.purgeable_at().is_some());
}
