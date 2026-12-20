//! GPU-backed rendering contracts shared by the window and offscreen renderers.

use cpui_render::{Capture, Color, Rect, Renderer};

#[test]
fn captures_see_prior_draws_and_survive_across_frames() {
    let mut renderer = Renderer::offscreen(6.0, 4.0, 1.0, Color::hex(0)).unwrap();
    let area = Rect::new(1.0, 1.0, 3.0, 2.0);
    let mut capture = Capture::default();
    let transparent = Color::hex(0).alpha(0.0);
    assert!(renderer.draw(|frame| {
        frame.rect(area, Color::hex(0xff0000));
        frame.capture_into(area, &mut capture);
        frame.rect(frame.bounds(), Color::hex(0x0000ff));
        frame.restore(&capture, Color::hex(0x00ff00).alpha(0.5));
    }));
    assert!(capture.covers(area, 1.0));
    let pixels = &renderer.snapshot().unwrap().pixels;
    assert_eq!(pixels[0], 0xff00_00ff);
    assert_eq!(pixels[7..10], [0xff7f_7f00; 3]);

    assert!(renderer.draw(|frame| frame.restore(&capture, transparent)));
    let pixels = &renderer.snapshot().unwrap().pixels;
    assert_eq!(pixels[0], 0xff00_0000);
    assert_eq!(pixels[7..10], [0xffff_0000; 3]);
}

#[test]
fn checkerboard_clipping_does_not_change_the_pattern_origin() {
    let mut renderer = Renderer::offscreen(6.0, 4.0, 1.0, Color::hex(0)).unwrap();
    assert!(renderer.draw(|frame| {
        frame.checker(
            Rect::new(-1.0, 0.0, 8.0, 4.0),
            2.0,
            (Color::hex(0xff0000), Color::hex(0x00ff00)),
            Rect::new(2.0, 1.0, 4.0, 2.0),
        );
    }));
    let pixels = &renderer.snapshot().unwrap().pixels;
    let (black, red, green) = (0xff00_0000, 0xffff_0000, 0xff00_ff00);
    assert_eq!(pixels[0..6], [black; 6]);
    assert_eq!(pixels[6..12], [black, black, green, red, red, green]);
    assert_eq!(pixels[12..18], [black, black, red, green, green, red]);
    assert_eq!(pixels[18..24], [black; 6]);
}

#[test]
fn transparent_rendering_preserves_premultiplied_color() {
    let mut renderer = Renderer::offscreen(3.0, 1.0, 1.0, Color::hex(0)).unwrap();
    let image = renderer.draw_transparent(3.0, 1.0, |frame| {
        frame.rect(
            Rect::new(1.0, 0.0, 2.0, 1.0),
            Color::hex(0xff0000).alpha(0.5),
        );
        frame.rect(
            Rect::new(2.0, 0.0, 1.0, 1.0),
            Color::hex(0x00ff00).alpha(0.5),
        );
    });
    assert_eq!(image.pixels, [0, 0x8080_0000, 0xc040_8000]);
}

#[test]
fn rounded_clipping_restores_the_previous_gpu_pixels() {
    let mut renderer = Renderer::offscreen(8.0, 8.0, 1.0, Color::hex(0x0000ff)).unwrap();
    assert!(renderer.draw(|frame| {
        frame.within_rounded(
            Rect::new(1.0, 1.0, 6.0, 6.0),
            3.0,
            (0, 0),
            (0, 0, 8, 8),
            |inside| inside.rect(inside.bounds(), Color::hex(0xff0000)),
        );
    }));
    let pixels = &renderer.snapshot().unwrap().pixels;
    assert_eq!(pixels[0], 0xff00_00ff);
    assert_eq!(pixels[9], 0xff00_00ff);
    assert_eq!(pixels[27], 0xffff_0000);
    assert_eq!(pixels[54], 0xff00_00ff);
}

#[test]
fn bitmap_filters_sample_transparent_edges_on_the_gpu() {
    use cpui_render::{Renderer, gpu::ImageFilter};

    let source = [255, 0, 0, 255, 0, 255, 255, 0];
    let sample = |size, filter| Renderer::resample_rgba((2, 1), size, &source, filter).unwrap();
    assert_eq!(
        sample((4, 1), ImageFilter::Nearest),
        [
            255, 0, 0, 255, 255, 0, 0, 255, 0, 255, 255, 0, 0, 255, 255, 0
        ]
    );
    assert_eq!(
        sample((3, 1), ImageFilter::Bilinear),
        [255, 0, 0, 255, 255, 0, 0, 128, 0, 0, 0, 0]
    );
    assert_eq!(sample((1, 1), ImageFilter::Area), [255, 0, 0, 127]);
}

#[test]
fn clipped_gradient_preserves_stop_positions_and_corner_radii() {
    use cpui_render::{ColorStop, GradientShape};

    let mut renderer = Renderer::offscreen(10.0, 8.0, 1.0, Color::hex(0)).unwrap();
    assert!(renderer.draw(|frame| {
        let bounds = frame.bounds();
        frame.fill_gradient(
            bounds,
            0.0,
            GradientShape::Linear(90.0),
            &[
                ColorStop::new(Color::hex(0xff0000), 0.0),
                ColorStop::new(Color::hex(0x00ff00), 0.45),
                ColorStop::new(Color::hex(0x0000ff), 1.0),
            ],
            Rect::new(2.0, 0.0, 8.0, 8.0),
        );
        frame.round_surface_corners(bounds, [0.0, 4.0, 0.0, 0.0], Color::hex(0));
    }));
    let pixels = &renderer.snapshot().unwrap().pixels;
    assert_eq!(pixels[1], 0xff00_0000);
    assert_eq!(pixels[4], 0xff00_ff00);
    assert_eq!(pixels[9], 0xff00_0000);
    assert!(pixels[79] & 0xff > 220);
}
