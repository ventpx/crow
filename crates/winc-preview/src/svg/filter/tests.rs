//! Compare the two separable GPU morphology passes with the definition on a small image.
use super::*;
use crate::svg::gpu::GpuSvg;

#[test]
fn morphology_matches_scanning_every_window() {
    let (width, height) = (13usize, 7usize);
    let input: Vec<[u8; 4]> = (0..width * height)
        .map(|i| {
            let channel = |k| ((i * 37 + k * 11usize) % 251) as u8;
            [channel(0), channel(1), channel(2), 255]
        })
        .collect();
    for dilate in [false, true] {
        for (rx, ry) in [(0, 0), (1, 0), (0, 2), (2, 3), (5, 1), (6, 6), (12, 20)] {
            let mut ctx = GpuSvg::new();
            let mut layer = ctx.layer(width, height);
            layer.touched = layer.full();
            ctx.queue
                .write_buffer(&layer.buffer, 0, bytemuck::cast_slice(&input));
            let filter = Filter {
                region: [0.0, 0.0, width as f32, height as f32],
                ctm: Affine::IDENTITY,
                primitives: vec![Primitive {
                    kind: Kind::Morphology {
                        dilate,
                        radius: (rx as f32, ry as f32),
                    },
                    inputs: [Input::Source, Input::Empty],
                    result: None,
                    linear: false,
                    subregion: None,
                }],
            };
            let output = filter.apply_gpu(layer, Affine::IDENTITY, &mut ctx);
            let pixels = ctx.rgba(output);
            for y in 0..height {
                for x in 0..width {
                    let border = x < rx || y < ry || x + rx >= width || y + ry >= height;
                    let mut wanted = if dilate { [0; 4] } else { [255; 4] };
                    if !dilate && border {
                        wanted = [0; 4];
                    } else {
                        for sy in y.saturating_sub(ry)..=(y + ry).min(height - 1) {
                            for sx in x.saturating_sub(rx)..=(x + rx).min(width - 1) {
                                let sample = input[sy * width + sx];
                                for c in 0..4 {
                                    wanted[c] = if dilate {
                                        wanted[c].max(sample[c])
                                    } else {
                                        wanted[c].min(sample[c])
                                    };
                                }
                            }
                        }
                    }
                    let i = (y * width + x) * 4;
                    assert_eq!(
                        pixels[i..i + 4],
                        wanted,
                        "dilate={dilate}, ({rx}, {ry}), ({x}, {y})"
                    );
                }
            }
        }
    }
}
