//! Assigns the source color space for colors packed by CPUI.

#![allow(unsafe_code)]

use objc2::MainThreadMarker;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceSRGB};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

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
