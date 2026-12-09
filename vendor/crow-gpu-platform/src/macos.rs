//! Assigns the source color space for colors packed by CPUI.

#![allow(unsafe_code)]

use objc2::MainThreadMarker;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceSRGB};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// Nonblocking timing of one native Metal command buffer.
pub struct MetalFrameTiming(Retained<AnyObject>);

impl MetalFrameTiming {
    /// Retains the Metal command buffer wgpu will submit from this encoder.
    pub fn attach(encoder: &mut wgpu::CommandEncoder) -> Option<Self> {
        // SAFETY: We only retain the existing Metal object. wgpu keeps ownership of
        // command recording, finalization and submission.
        unsafe {
            encoder.as_hal_mut::<wgpu::hal::api::Metal, _, _>(|raw| {
                let buffer = raw?.raw_command_buffer()?;
                let object = std::ptr::from_ref(&**buffer).cast::<AnyObject>();
                Retained::retain(object.cast_mut()).map(Self)
            })
        }
    }

    /// Returns the device execution time in microseconds after successful completion.
    /// The outer option is empty while the command buffer is still in flight.
    pub fn elapsed_us(&self) -> Option<Option<f64>> {
        const COMPLETED: usize = 4;
        // SAFETY: The retained object is an MTLCommandBuffer. These properties may
        // be queried without waiting or modifying the command buffer.
        let status: usize = unsafe { msg_send![&*self.0, status] };
        if status < COMPLETED {
            return None;
        }
        if status != COMPLETED {
            return Some(None);
        }
        // SAFETY: Metal defines these properties as CFTimeInterval after completion.
        let (start, end): (f64, f64) = unsafe {
            (
                msg_send![&*self.0, GPUStartTime],
                msg_send![&*self.0, GPUEndTime],
            )
        };
        Some((start > 0.0 && end.is_finite() && end > start).then_some((end - start) * 1_000_000.0))
    }
}

pub(super) fn tag_srgb(window: &Window) -> Option<()> {
    let _main = MainThreadMarker::new()?;
    let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    // SAFETY: The AppKit handle belongs to this live window on the main thread.
    let view: &AnyObject = unsafe { handle.ns_view.cast().as_ref() };
    // SAFETY: `view` is an NSView, already made layer-backed by wgpu's surface constructor.
    let root: Option<Retained<AnyObject>> = unsafe { msg_send![view, layer] };
    let root = root?;
    let metal_class = AnyClass::get(c"CAMetalLayer")?;

    let is_metal = |layer: &AnyObject| {
        // SAFETY: Both operands are live Objective-C objects, and isKindOfClass: returns BOOL.
        let result: Bool = unsafe { msg_send![layer, isKindOfClass: metal_class] };
        result.as_bool()
    };
    let layer = if is_metal(&root) {
        root
    } else {
        // SAFETY: CALayer.sublayers is an NSArray; wgpu appends its Metal layer here if
        // the view's backing layer is not already a CAMetalLayer.
        let sublayers: Option<Retained<AnyObject>> = unsafe { msg_send![&*root, sublayers] };
        // SAFETY: The receiver is the live NSArray returned by CALayer.sublayers.
        let last: Option<Retained<AnyObject>> = unsafe { msg_send![&*sublayers?, lastObject] };
        last.filter(|layer| is_metal(layer))?
    };
    // SAFETY: CoreGraphics provides the constant CFString for the sRGB color space.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
    // SAFETY: The layer was checked against the CAMetalLayer class, and the framework retains
    // the named CGColorSpace passed to its colorspace setter.
    let _: () = unsafe { msg_send![&*layer, setColorspace: &*space] };
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metal_command_buffer_reports_hardware_execution_time() {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
            .expect("hardware Metal adapter");
        assert_ne!(adapter.get_info().device_type, wgpu::DeviceType::Cpu);
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))
            .expect("hardware Metal device");
        let output = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 1024 * 1024,
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.clear_buffer(&output, 0, None);
        let timing = MetalFrameTiming::attach(&mut encoder).expect("native Metal command buffer");
        assert_eq!(timing.elapsed_us(), None);
        queue.submit([encoder.finish()]);
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert!(timing.elapsed_us().flatten().is_some_and(|time| time > 0.0));
    }
}
