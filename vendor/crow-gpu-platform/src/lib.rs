//! wgpu presentation for an existing winit desktop window.

use std::sync::Arc;

use winit::window::Window;

#[cfg(target_os = "macos")]
mod macos;

mod path_geometry;

pub use path_geometry::path_edges;
pub use wgpu;

/// Errors establishing a device and a swap chain suitable for Crow.
#[derive(Debug)]
pub enum InitError {
    /// The window does not expose a usable native surface.
    Surface(wgpu::CreateSurfaceError),
    /// No adapter can present to this window.
    Adapter(wgpu::RequestAdapterError),
    /// The adapter resolves to a software implementation.
    SoftwareAdapter(wgpu::AdapterInfo),
    /// The surface has no compatible eight-bit RGBA or BGRA format.
    SurfaceFormat,
    /// The Metal presentation layer could not be tagged with the display source color space.
    #[cfg(target_os = "macos")]
    ColorSpace,
    /// The adapter could not create a logical device.
    Device(wgpu::RequestDeviceError),
}

impl std::fmt::Display for InitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Surface(error) => write!(f, "cannot create GPU surface: {error}"),
            Self::Adapter(error) => write!(f, "cannot find a GPU adapter: {error}"),
            Self::SoftwareAdapter(info) => write!(f, "GPU adapter is software-only: {}", info.name),
            Self::SurfaceFormat => write!(f, "GPU surface has no compatible color format"),
            #[cfg(target_os = "macos")]
            Self::ColorSpace => write!(f, "cannot tag the Metal layer with its sRGB color space"),
            Self::Device(error) => write!(f, "cannot create GPU device: {error}"),
        }
    }
}

impl std::error::Error for InitError {}

/// Failure to acquire a drawable for an individual frame.
#[derive(Debug)]
pub enum AcquireError {
    /// The window is minimized or has not received a nonzero size.
    Suspended,
    /// The physical window cannot be configured at this adapter's texture limit.
    ExtentUnsupported {
        /// Requested physical drawable width.
        width: u32,
        /// Requested physical drawable height.
        height: u32,
        /// Maximum texture edge supported by this device.
        limit: u32,
    },
    /// The swap chain did not yield a drawable.
    Surface(wgpu::SurfaceError),
}

impl std::fmt::Display for AcquireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Suspended => write!(f, "GPU surface is suspended"),
            Self::ExtentUnsupported {
                width,
                height,
                limit,
            } => write!(
                f,
                "GPU surface size {width}x{height} exceeds the {limit}-pixel adapter limit"
            ),
            Self::Surface(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for AcquireError {}

/// A GPU surface and device associated with the same winit window.
///
/// Coordinates are in physical pixels. Callers finish or drop each acquired
/// frame before resizing or acquiring the next frame.
pub struct Presenter {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    info: wgpu::AdapterInfo,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    format: wgpu::TextureFormat,
    size: (u32, u32),
}

impl Presenter {
    /// Creates the GPU presentation surface for the window.
    ///
    /// # Errors
    ///
    /// Returns an error if no hardware adapter and compatible surface can be created.
    pub fn new(window: Arc<Window>) -> Result<Self, InitError> {
        let instance = gpu_instance();
        let surface = instance
            .create_surface(window.clone())
            .map_err(InitError::Surface)?;
        #[cfg(target_os = "macos")]
        macos::tag_srgb(&window).ok_or(InitError::ColorSpace)?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .map_err(InitError::Adapter)?;
        let info = adapter.get_info();
        if info.device_type == wgpu::DeviceType::Cpu {
            return Err(InitError::SoftwareAdapter(info));
        }

        let capabilities = surface.get_capabilities(&adapter);
        let surface_format = color_format(&capabilities.formats).ok_or(InitError::SurfaceFormat)?;
        let format = surface_format.remove_srgb_suffix();
        let alpha_mode = if capabilities
            .alpha_modes
            .contains(&wgpu::CompositeAlphaMode::Opaque)
        {
            wgpu::CompositeAlphaMode::Opaque
        } else {
            *capabilities
                .alpha_modes
                .first()
                .ok_or(InitError::SurfaceFormat)?
        };
        let timestamp_features =
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        let required_features = if !cfg!(target_os = "macos")
            && std::env::var_os("CROW_GPU_TIMING").is_some()
            && adapter.features().contains(timestamp_features)
        {
            timestamp_features
        } else {
            wgpu::Features::empty()
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("crow desktop GPU"),
            required_limits: rendering_limits(adapter.limits()),
            required_features,
            ..Default::default()
        }))
        .map_err(InitError::Device)?;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: surface_format,
            width: 1,
            height: 1,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            // CPUI's packed pixels are already display-encoded. The render pass
            // needs an unorm view to avoid encoding them a second time.
            view_formats: (format != surface_format)
                .then_some(format)
                .into_iter()
                .collect(),
        };
        let size = window.inner_size();
        let mut presenter = Self {
            window,
            surface,
            info,
            device,
            queue,
            config,
            format,
            size: (0, 0),
        };
        presenter.resize(size.width, size.height);
        Ok(presenter)
    }

    /// Adapter selected to present this window.
    pub fn adapter_info(&self) -> &wgpu::AdapterInfo {
        &self.info
    }

    /// Device used for scene pipelines and resources.
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// Queue used to submit scene work before calling [`Self::present`].
    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// Color format for a render pipeline writing into [`Self::view`].
    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// Current physical size, including a zero extent when suspended.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Updates the drawable size, deferring configuration while the window is minimized.
    pub fn resize(&mut self, width: u32, height: u32) {
        if self.size == (width, height) {
            return;
        }
        self.size = (width, height);
        let limit = self.device.limits().max_texture_dimension_2d;
        if width > 0 && height > 0 && width <= limit && height <= limit {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.device, &self.config);
        }
    }

    /// Acquires a drawable, rebuilding the surface configuration once after loss.
    ///
    /// # Errors
    ///
    /// Returns an error if the window is suspended or a drawable remains unavailable.
    pub fn acquire(&mut self) -> Result<wgpu::SurfaceTexture, AcquireError> {
        let (width, height) = self.size;
        if width == 0 || height == 0 {
            return Err(AcquireError::Suspended);
        }
        let limit = self.device.limits().max_texture_dimension_2d;
        if width > limit || height > limit {
            return Err(AcquireError::ExtentUnsupported {
                width,
                height,
                limit,
            });
        }
        match self.surface.get_current_texture() {
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.surface.configure(&self.device, &self.config);
                self.surface
                    .get_current_texture()
                    .map_err(AcquireError::Surface)
            }
            result => result.map_err(AcquireError::Surface),
        }
    }

    /// Creates the unorm render target view for an acquired drawable.
    pub fn view(&self, frame: &wgpu::SurfaceTexture) -> wgpu::TextureView {
        frame.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.format),
            ..Default::default()
        })
    }

    /// Presents an acquired drawable after the caller submits commands to the queue.
    pub fn present(&self, frame: wgpu::SurfaceTexture) {
        self.window.pre_present_notify();
        frame.present();
    }
}

fn gpu_instance() -> wgpu::Instance {
    // FXC fails to compile the dynamic loops in both the compositor and SVG shaders.
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        let mut options = wgpu::InstanceDescriptor::default();
        options.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::StaticDxc;
        wgpu::Instance::new(&options)
    }
    #[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
    wgpu::Instance::default()
}

fn color_format(formats: &[wgpu::TextureFormat]) -> Option<wgpu::TextureFormat> {
    use wgpu::TextureFormat::{Bgra8Unorm, Bgra8UnormSrgb, Rgba8Unorm, Rgba8UnormSrgb};

    [Bgra8Unorm, Rgba8Unorm, Bgra8UnormSrgb, Rgba8UnormSrgb]
        .into_iter()
        .find(|format| formats.contains(format))
}

/// Creates a device for GPU image export and window-independent rendering.
///
/// # Errors
///
/// Returns an error when a physical device is unavailable.
pub fn offscreen_device() -> Result<(wgpu::Device, wgpu::Queue), InitError> {
    static DEVICE: std::sync::Mutex<Option<(wgpu::Device, wgpu::Queue)>> =
        std::sync::Mutex::new(None);
    let mut shared = DEVICE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(pair) = &*shared {
        return Ok(pair.clone());
    }
    let pair = create_offscreen_device()?;
    *shared = Some(pair.clone());
    Ok(pair)
}

fn create_offscreen_device() -> Result<(wgpu::Device, wgpu::Queue), InitError> {
    let instance = gpu_instance();
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
        .map_err(InitError::Adapter)?;
    let info = adapter.get_info();
    if info.device_type == wgpu::DeviceType::Cpu && !cfg!(feature = "ci-software-adapter") {
        return Err(InitError::SoftwareAdapter(info));
    }
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("crow offscreen GPU"),
        required_limits: rendering_limits(adapter.limits()),
        ..Default::default()
    }))
    .map_err(InitError::Device)
}

fn rendering_limits(supported: wgpu::Limits) -> wgpu::Limits {
    // An 8192 × 8192 packed RGBA8 image alone needs a 256 MiB storage binding.
    // The same device limits govern resident wallpaper, frame and staging allocation.
    wgpu::Limits {
        max_buffer_size: supported.max_buffer_size,
        max_storage_buffer_binding_size: supported.max_storage_buffer_binding_size,
        max_texture_dimension_2d: supported.max_texture_dimension_2d,
        ..Default::default()
    }
}
