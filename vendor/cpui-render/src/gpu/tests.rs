use super::{Canvas, Scene};

#[test]
fn queued_frames_preserve_capture_order_after_upload_slots_wrap() {
    const FRAMES: u32 = 8;
    let (device, queue) = crow_gpu_platform::offscreen_device().unwrap();
    let canvas = Canvas::new(&device, 2, 1).unwrap();
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Queued frame results"),
        size: canvas.pixels().size() * u64::from(FRAMES),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut scene = Scene::default();
    scene.set_target((2, 1));
    let all = [0, 0, 2, 1];
    let left = [0, 0, 1, 1];
    let mut submitted = None;
    let expected: Vec<u32> = (0..FRAMES)
        .flat_map(|index| [0xff00_ff00 + index, 0xff00_0040 + index])
        .collect();
    for (index, colors) in expected.as_chunks::<2>().0.iter().enumerate() {
        scene.clear(0xff00_0000);
        scene.rect(left, all, colors[0], [0.0; 4]);
        let (_, capture) = scene.capture(left).unwrap();
        scene.rect(all, all, colors[1], [0.0; 4]);
        scene.restore(&capture, 0);
        let mut encoder = device.create_command_encoder(&Default::default());
        assert!(canvas.encode_with_queue(&scene, &device, &queue, &mut encoder));
        let bytes = canvas.pixels().size();
        encoder.copy_buffer_to_buffer(canvas.pixels(), 0, &readback, index as u64 * bytes, bytes);
        submitted = Some(queue.submit([encoder.finish()]));
    }
    let slice = readback.slice(..);
    let (signal, ready) = std::sync::mpsc::sync_channel(1);
    slice.map_async(wgpu::MapMode::Read, move |result| {
        signal.send(result).unwrap();
    });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: submitted,
            timeout: None,
        })
        .unwrap();
    ready.recv().unwrap().unwrap();
    assert_eq!(
        bytemuck::cast_slice::<u8, u32>(&slice.get_mapped_range()),
        expected
    );
}

#[test]
fn the_warm_atlas_omits_outline_bytes_without_changing_pixels() {
    use super::{atlas::Identity, paths::GlyphOutline};
    use crate::text::{antialias::Raster, glyphs::GlyphKey};

    let (device, queue) = crow_gpu_platform::offscreen_device().unwrap();
    let canvas = Canvas::new(&device, 24, 8).unwrap();
    let mut scene = Scene::default();
    scene.clear(0xff00_0000);
    let raster = Raster::Grayscale;
    let identity = |glyph| Identity {
        revision: 1,
        key: GlyphKey {
            slot: 0,
            glyph,
            size: 32,
            subpixel: 0,
            oblique: false,
            widen: 0,
            dark: true,
            raster,
            hinted: false,
        },
        optical: 0,
        layer: 0,
    };
    let square = [
        [0.0, 0.0, 8.0, 0.0],
        [8.0, 0.0, 8.0, 8.0],
        [8.0, 8.0, 0.0, 8.0],
        [0.0, 8.0, 0.0, 0.0],
    ];
    let outline = GlyphOutline::new(&square.repeat(16), &[]);
    let gamma = std::array::from_fn(|index| index as u8);
    let clip = [0, 0, 24, 8];
    scene.glyph(
        identity(1),
        [0, 0, 8, 8],
        clip,
        0xff00_aa00,
        &outline,
        (0, 0),
        raster,
        false,
        &gamma,
    );
    // The second shape exceeds the atlas's maximum side and is rasterized directly every frame.
    scene.glyph(
        identity(2),
        [8, 0, 137, 8],
        clip,
        0xff00_00aa,
        &outline,
        (8, 0),
        raster,
        false,
        &gamma,
    );
    let bytes = canvas.pixels().size();
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Glyph atlas results"),
        size: 2 * bytes,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut recorded = [0; 2];
    let mut submitted = None;
    for (index, count) in recorded.iter_mut().enumerate() {
        let mut encoder = device.create_command_encoder(&Default::default());
        assert!(canvas.encode_with_queue(&scene, &device, &queue, &mut encoder));
        *count = canvas.upload_bytes();
        encoder.copy_buffer_to_buffer(canvas.pixels(), 0, &readback, index as u64 * bytes, bytes);
        submitted = Some(queue.submit([encoder.finish()]));
    }
    assert!(recorded[0] - recorded[1] >= 1024, "{recorded:?}");
    let slice = readback.slice(..);
    let (signal, ready) = std::sync::mpsc::sync_channel(1);
    slice.map_async(wgpu::MapMode::Read, move |result| {
        signal.send(result).unwrap();
    });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: submitted,
            timeout: None,
        })
        .unwrap();
    ready.recv().unwrap().unwrap();
    let mapped = slice.get_mapped_range();
    let pixels: &[u32] = bytemuck::cast_slice(&mapped);
    let (cold, warm) = pixels.split_at(pixels.len() / 2);
    assert_eq!(cold, warm);
    assert_eq!(
        warm[..24],
        [0xff00_aa00; 8]
            .into_iter()
            .chain([0xff00_00aa; 8])
            .chain([0xff00_0000; 8])
            .collect::<Vec<_>>()
    );
}
