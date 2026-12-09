//! An offscreen target and its explicit CPU-readable image export.
use crate::{Error, gpu};
use std::sync::OnceLock;

pub(super) struct Output {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    canvas: Option<gpu::Canvas>,
    staging: Option<wgpu::Buffer>,
}

impl Output {
    pub fn headless(width: u32, height: u32) -> Result<Self, Error> {
        static SHARED: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
        let (device, queue) = SHARED
            .get_or_init(|| winc_gpu_platform::offscreen_device().map_err(|e| e.to_string()))
            .as_ref()
            .map_err(|reason| Error::Surface(reason.clone()))?;
        Self::new(device, queue, width, height)
    }

    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
    ) -> Result<Self, Error> {
        let (canvas, staging) = if width == 0 || height == 0 {
            (None, None)
        } else {
            let canvas = gpu::Canvas::new(device, width, height).ok_or_else(|| {
                Error::Surface(format!(
                    "image dimensions exceed GPU limits ({width} × {height})"
                ))
            })?;
            let staging = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Winc image export"),
                size: canvas.pixels().size(),
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            (Some(canvas), Some(staging))
        };
        Ok(Self {
            device: device.clone(),
            queue: queue.clone(),
            canvas,
            staging,
        })
    }

    pub fn render(&self, scene: &gpu::Scene, pixels: &mut [u32]) -> bool {
        let (Some(canvas), Some(staging)) = (&self.canvas, &self.staging) else {
            return pixels.is_empty();
        };
        let mut encoder = self.device.create_command_encoder(&Default::default());
        if !canvas.encode(scene, &self.device, &mut encoder) {
            return false;
        }
        encoder.copy_buffer_to_buffer(canvas.pixels(), 0, staging, 0, staging.size());
        let submission = self.queue.submit([encoder.finish()]);
        let slice = staging.slice(..);
        let (done, wait) = std::sync::mpsc::sync_channel(1);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = done.send(result);
        });
        if self
            .device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: None,
            })
            .is_err()
            || !matches!(wait.recv(), Ok(Ok(())))
        {
            return false;
        }
        pixels.copy_from_slice(bytemuck::cast_slice(&slice.get_mapped_range()));
        staging.unmap();
        static FIRST_FRAME: std::sync::Once = std::sync::Once::new();
        FIRST_FRAME.call_once(|| {
            if std::env::var_os("WINC_FRAME_LOG").is_some() {
                eprintln!("winc: completed GPU offscreen render");
            }
        });
        true
    }
}
