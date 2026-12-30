//! wgpu presentation for an existing winit desktop window.

use std::sync::Arc;

use winit::window::Window;

#[cfg(any(target_os = "macos", test))]
mod drawable;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "macos")]
type Drawables = drawable::Queue<Result<wgpu::SurfaceTexture, wgpu::SurfaceError>>;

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
    surface: Arc<wgpu::Surface<'static>>,
    #[cfg(target_os = "macos")]
    drawables: Option<Drawables>,
    #[cfg(target_os = "macos")]
    last_present: Option<std::time::Instant>,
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
        let Gpu {
            adapter,
            device,
            queue,
        } = gpu(Some((&instance, &surface)))?;
        let info = adapter.get_info();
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
        // On Metal, two drawables leave at most one submitted frame waiting for
        // display. The event loop remains available while we wait for the next one.
        let latency = if cfg!(target_os = "macos") { 1 } else { 2 };
        if std::env::var_os("CROW_GPU_TIMING").is_some() {
            eprintln!(
                "CROW present_mode=Fifo requested_latency={latency} backend={:?}",
                info.backend
            );
        }
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | (capabilities.usages & wgpu::TextureUsages::COPY_DST),
            format: surface_format,
            width: 1,
            height: 1,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: latency,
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
            surface: Arc::new(surface),
            #[cfg(target_os = "macos")]
            drawables: None,
            #[cfg(target_os = "macos")]
            last_present: None,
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
        #[cfg(target_os = "macos")]
        if let Some(queue) = &mut self.drawables {
            // wgpu requires every previous surface texture to be released before
            // configuration. Defer an in-flight resize until acquisition finishes.
            queue.discard_ready();
            if queue.pending() {
                return;
            }
        }
        self.configure_size();
    }

    fn configure_size(&mut self) {
        let (width, height) = self.size;
        let limit = self.device.limits().max_texture_dimension_2d;
        if width > 0 && height > 0 && width <= limit && height <= limit {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.device, &self.config);
        }
    }

    /// Starts a single acquisition for a burst of redraws. `None` means to
    /// return to the event loop until `wake` is called. Isolated draws and
    /// unsupported sizes follow the synchronous path.
    #[cfg(target_os = "macos")]
    pub fn prepare_drawable(
        &mut self,
        wake: impl Fn() + Send + 'static,
    ) -> Option<std::time::Duration> {
        use std::time::Duration;
        if let Some(queue) = &mut self.drawables
            && queue.pending()
        {
            return queue.prepare();
        }
        // Two refresh intervals at 60 Hz. After a pause the swap chain normally
        // has a free slot, so avoid an extra wake for the first isolated input.
        const BURST_GAP: Duration = Duration::from_millis(34);
        if self.size != (self.config.width, self.config.height)
            || self
                .last_present
                .is_none_or(|last| last.elapsed() >= BURST_GAP)
        {
            return Some(Duration::ZERO);
        }
        if self.drawables.is_none() {
            let surface = self.surface.clone();
            self.drawables = Drawables::spawn(move || surface.get_current_texture(), wake);
        }
        self.drawables
            .as_mut()
            .map_or(Some(Duration::ZERO), Drawables::prepare)
    }

    /// Accept a completed request on the window thread and report whether to redraw.
    #[cfg(target_os = "macos")]
    pub fn drawable_received(&mut self, visible: bool) -> bool {
        self.drawables
            .as_mut()
            .is_some_and(|queue| queue.receive(visible))
    }

    /// Release any unconsumed drawable when hiding a window.
    #[cfg(target_os = "macos")]
    pub fn discard_drawable(&mut self) {
        if let Some(queue) = &mut self.drawables {
            queue.discard_ready();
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
        #[cfg(target_os = "macos")]
        let prepared = self.drawables.as_mut().and_then(Drawables::take);
        let result = if self.size != (self.config.width, self.config.height) {
            #[cfg(target_os = "macos")]
            drop(prepared);
            self.configure_size();
            self.surface.get_current_texture()
        } else {
            #[cfg(target_os = "macos")]
            {
                prepared.unwrap_or_else(|| self.surface.get_current_texture())
            }
            #[cfg(not(target_os = "macos"))]
            {
                self.surface.get_current_texture()
            }
        };
        match result {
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
    pub fn present(&mut self, frame: wgpu::SurfaceTexture) {
        self.window.pre_present_notify();
        frame.present();
        #[cfg(target_os = "macos")]
        {
            self.last_present = Some(std::time::Instant::now());
        }
    }
}

fn gpu_instance() -> wgpu::Instance {
    // FXC fails to compile the dynamic loops in both the compositor and SVG shaders.
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        // Surface and adapter handles must belong to the same instance.
        static INSTANCE: std::sync::OnceLock<wgpu::Instance> = std::sync::OnceLock::new();
        INSTANCE
            .get_or_init(|| {
                let mut options = wgpu::InstanceDescriptor::default();
                options.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::StaticDxc;
                wgpu::Instance::new(&options)
            })
            .clone()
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
    let gpu = gpu(None)?;
    Ok((gpu.device, gpu.queue))
}

#[derive(Clone)]
struct Gpu {
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
}

// DX12 allocates descriptor and resource heaps per device. Share them across
// compatible windows and SVG workers, even when an icon is requested first.
fn gpu(window: Option<(&wgpu::Instance, &wgpu::Surface<'_>)>) -> Result<Gpu, InitError> {
    const DX12: bool = cfg!(all(target_os = "windows", target_arch = "x86_64"));
    static SHARED: std::sync::Mutex<Option<Gpu>> = std::sync::Mutex::new(None);
    let mut shared =
        (DX12 || window.is_none()).then(|| SHARED.lock().unwrap_or_else(|e| e.into_inner()));
    if let Some(Some(gpu)) = shared.as_deref()
        && window.is_none_or(|(_, surface)| {
            gpu.adapter.get_info().device_type != wgpu::DeviceType::Cpu
                && gpu.adapter.is_surface_supported(surface)
        })
    {
        return Ok(gpu.clone());
    }
    let instance = window.map_or_else(gpu_instance, |(instance, _)| instance.clone());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: if DX12 || window.is_some() {
            wgpu::PowerPreference::HighPerformance
        } else {
            Default::default()
        },
        force_fallback_adapter: false,
        compatible_surface: window.map(|(_, surface)| surface),
    }))
    .map_err(InitError::Adapter)?;
    let info = adapter.get_info();
    if info.device_type == wgpu::DeviceType::Cpu
        && (window.is_some() || !cfg!(feature = "ci-software-adapter"))
    {
        return Err(InitError::SoftwareAdapter(info));
    }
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
        label: Some(if window.is_some() {
            "crow desktop GPU"
        } else {
            "crow offscreen GPU"
        }),
        required_limits: rendering_limits(adapter.limits()),
        required_features,
        // Small DX12 heaps (8/4 MiB) do not limit individual large allocations.
        memory_hints: if info.backend == wgpu::Backend::Dx12 {
            wgpu::MemoryHints::MemoryUsage
        } else {
            Default::default()
        },
        ..Default::default()
    }))
    .map_err(InitError::Device)?;
    let gpu = Gpu {
        adapter,
        device,
        queue,
    };
    if let Some(slot) = shared.as_deref_mut()
        && slot.is_none()
    {
        *slot = Some(gpu.clone());
    }
    Ok(gpu)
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
