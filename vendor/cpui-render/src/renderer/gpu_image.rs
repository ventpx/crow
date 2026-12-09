//! An offscreen target and its explicit CPU-readable image export.
use crate::{Error, gpu};

pub(super) struct Output {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    canvas: Option<gpu::Canvas>,
    staging: Option<wgpu::Buffer>,
}

impl Output {
    pub fn headless(width: u32, height: u32) -> Result<Self, Error> {
        let (device, queue) =
            crow_gpu_platform::offscreen_device().map_err(|e| Error::Surface(e.to_string()))?;
        Self::new(&device, &queue, width, height)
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
                label: Some("Crow image export"),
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
        if !canvas.encode_with_queue(scene, &self.device, &self.queue, &mut encoder) {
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
            if std::env::var_os("CROW_FRAME_LOG").is_some() {
                eprintln!("crow: completed GPU offscreen render");
            }
        });
        true
    }
}

impl crate::Renderer {
    /// Returns a hardware-resampled bitmap as straight RGBA bytes for export or a cached asset.
    ///
    /// Normal window rendering samples directly in the resident frame without this readback.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid input, unrepresentable dimensions, or a failed GPU submission.
    pub fn resample_rgba(
        src: (u32, u32),
        dst: (u32, u32),
        rgba: &[u8],
        filter: gpu::ImageFilter,
    ) -> Result<Vec<u8>, Error> {
        let valid_size = |(w, h): (u32, u32)| w > 0 && h > 0 && w as i32 > 0 && h as i32 > 0;
        let source_len = u64::from(src.0) * u64::from(src.1);
        if !valid_size(src) || !valid_size(dst) || source_len * 4 != rgba.len() as u64 {
            return Err(Error::Surface("invalid RGBA bitmap dimensions".into()));
        }
        let output = Output::headless(dst.0, dst.1)?;
        let mut scene = gpu::Scene::default();
        scene.resample_image(src, dst, rgba, filter);
        let mut pixels = vec![0; dst.0 as usize * dst.1 as usize];
        if !output.render(&scene, &mut pixels) {
            return Err(Error::Surface("GPU bitmap resampling failed".into()));
        }
        Ok(pixels
            .into_iter()
            .flat_map(|packed| {
                let [a, r, g, b] = packed.to_be_bytes();
                [r, g, b, a]
            })
            .collect())
    }
}
