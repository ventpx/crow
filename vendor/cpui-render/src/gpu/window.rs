//! Presents GPU raster output directly to a winit surface without a framebuffer readback.

use std::sync::Arc;

use wgpu::util::DeviceExt;
use winit::window::Window;

use super::{Canvas, Scene};

pub(crate) struct Target {
    pub window: Arc<Window>,
    pub platform: winc_gpu_platform::Presenter,
    pub scene: Scene,
    canvas: Option<Canvas>,
    blit: wgpu::RenderPipeline,
}

impl Target {
    pub fn new(window: Arc<Window>, platform: winc_gpu_platform::Presenter) -> Self {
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
        Self {
            window,
            platform,
            scene: Scene::default(),
            canvas: None,
            blit,
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if self.platform.size() != (width, height) {
            self.platform.resize(width, height);
        }
    }

    pub fn draw(&mut self, frame: wgpu::SurfaceTexture) -> bool {
        let (width, height) = self.platform.size();
        let device = self.platform.device();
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
        if !canvas.encode(&self.scene, device, &mut encoder) {
            return false;
        }
        let view = self.platform.view(&frame);
        let width = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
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
                    resource: width.as_entire_binding(),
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
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.blit);
            pass.set_bind_group(0, &resources, &[]);
            pass.draw(0..3, 0..1);
        }
        self.platform.queue().submit([encoder.finish()]);
        self.platform.present(frame);
        true
    }
}
