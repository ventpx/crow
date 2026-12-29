use super::{Canvas, Scene};

#[test]
fn thin_pane_border_limits_coverage_to_edges_and_corners() {
    let mut scene = Scene::default();
    let area = [0, 0, 1280, 800];
    scene.set_target((1280, 800));
    scene.inset_border(area, area, 20.0, 2.0, 0xffff_ffff);
    let pixels: u32 = scene
        .draws()
        .iter()
        .map(|draw| {
            let [l, t, r, b] =
                Scene::visible_bounds(std::slice::from_ref(draw), 1280, 800).unwrap();
            (r - l) * (b - t)
        })
        .sum();
    assert_eq!(pixels, 4 * 20 * 20 + 2 * 2 * (1240 + 760));
}

#[test]
fn queued_frames_preserve_capture_order_after_upload_slots_wrap() {
    const FRAMES: u32 = 8;
    const WIDTH: u32 = 48;
    const HEIGHT: u32 = 40;
    let (device, queue) = crow_gpu_platform::offscreen_device().unwrap();
    let canvas = Canvas::new(&device, WIDTH, HEIGHT).unwrap();
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Queued frame results"),
        size: canvas.pixels().size() * u64::from(FRAMES),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut scene = Scene::default();
    scene.set_target((WIDTH, HEIGHT));
    let all = [0, 0, WIDTH as i32, HEIGHT as i32];
    // This second pass starts at a non-zero tile origin and misses the tile edges.
    let covered = [23, 19, 35, 28];
    let restored = [25, 20, 31, 26];
    let mut submitted = None;
    let mut expected = Vec::new();
    for index in 0..FRAMES {
        let base = 0xff00_ff00 + index;
        let foreground = 0xff00_0040 + index;
        scene.clear(base);
        let crop = [27, 22, 30, 25];
        let marker = 0xffab_4500 + index;
        scene.rect(crop, all, marker, [0.0; 4]);
        let (_, capture) = scene.capture(restored).unwrap();
        scene.rect(covered, all, foreground, [0.0; 4]);
        scene.restore(&capture, 0);
        let thumbnail = [31, 21, 34, 24];
        scene.preview(&capture, crop, thumbnail, all, 0.0, 1.0);
        let scaled = [5, 2, 14, 8];
        scene.preview(&capture, crop, scaled, all, 0.0, 1.0);
        assert_eq!(scene.captures().len(), 1);
        let mut encoder = device.create_command_encoder(&Default::default());
        assert!(canvas.encode_with_queue(&scene, &device, &queue, &mut encoder));
        let bytes = canvas.pixels().size();
        encoder.copy_buffer_to_buffer(
            canvas.pixels(),
            0,
            &readback,
            u64::from(index) * bytes,
            bytes,
        );
        submitted = Some(queue.submit([encoder.finish()]));
        let includes =
            |[x0, y0, x1, y1]: [i32; 4], x, y| (x0..x1).contains(&x) && (y0..y1).contains(&y);
        for y in 0..HEIGHT as i32 {
            for x in 0..WIDTH as i32 {
                expected.push(
                    if includes(crop, x, y) || includes(thumbnail, x, y) || includes(scaled, x, y) {
                        marker
                    } else if includes(covered, x, y) && !includes(restored, x, y) {
                        foreground
                    } else {
                        base
                    },
                );
            }
        }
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

fn identity(glyph: u16) -> super::atlas::Identity {
    use super::atlas::Identity;
    use crate::text::glyphs::GlyphKey;
    Identity {
        revision: 1,
        key: GlyphKey {
            slot: 0,
            glyph,
            size: 32,
            subpixel: 0,
            oblique: false,
            widen: 0,
            dark: true,
            raster: crate::text::antialias::Raster::Grayscale,
            hinted: false,
        },
        optical: 0,
        layer: 0,
        adjustment: Default::default(),
    }
}

/// Read back two consecutive frames from the same atlas, including the warm path.
fn glyph_frames(scene: &Scene) -> (Vec<u32>, [u64; 2]) {
    let (device, queue) = crow_gpu_platform::offscreen_device().unwrap();
    let canvas = Canvas::new(&device, 24, 8).unwrap();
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
        assert!(canvas.encode_with_queue(scene, &device, &queue, &mut encoder));
        *count = canvas.upload_bytes();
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
    let mapped = slice.get_mapped_range();
    let pixels: &[u32] = bytemuck::cast_slice(&mapped);
    let (cold, warm) = pixels.split_at(pixels.len() / 2);
    assert_eq!(cold, warm);
    (warm.to_vec(), recorded)
}

#[test]
fn the_warm_atlas_omits_outline_bytes_without_changing_pixels() {
    use super::paths::GlyphOutline;
    use crate::text::antialias::Raster;
    let mut scene = Scene::default();
    scene.clear(0xff00_0000);
    let raster = Raster::Grayscale;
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
    let (warm, recorded) = glyph_frames(&scene);
    assert!(recorded[0] - recorded[1] >= 1024, "{recorded:?}");
    assert_eq!(
        warm[..24],
        [0xff00_aa00; 8]
            .into_iter()
            .chain([0xff00_00aa; 8])
            .chain([0xff00_0000; 8])
            .collect::<Vec<_>>()
    );
}

#[test]
fn clipped_masks_and_packed_gamma_survive_atlas_reuse() {
    use super::paths::GlyphOutline;
    use crate::text::antialias::Raster;

    let mut scene = Scene::default();
    scene.clear(0xff00_0000);
    let clip = [0, 0, 24, 8];
    let gamma = std::array::from_fn(|i| {
        if (80..84).contains(&i) {
            100 + 20 * (i - 80) as u8
        } else {
            i as u8
        }
    });
    let mut record = |id, x, width, clip| {
        let outline = GlyphOutline::new(
            &[
                [0.0, 0.0, width, 0.0],
                [width, 0.0, width, 1.0],
                [width, 1.0, 0.0, 1.0],
                [0.0, 1.0, 0.0, 0.0],
            ],
            &[],
        );
        scene.glyph(
            id,
            [x, 1, x + 1, 2],
            clip,
            0xffff_ffff,
            &outline,
            (x, 1),
            Raster::Grayscale,
            true,
            &gamma,
        );
    };
    // Four adjacent samples share a single packed gamma word.
    for i in 0..4 {
        record(
            identity(i),
            i32::from(i),
            (80.0 + f32::from(i)) / 256.0,
            clip,
        );
    }
    record(identity(4), 24, 1.0, clip);
    record(identity(5), 6, 1.0, [6, 1, 6, 2]);
    // Only the lifted glyph reaches the last visible pixel row.
    record(identity(6), 7, 1.0, [0, 0, 24, 1]);
    let mut lifted = identity(6);
    lifted.adjustment.lift = 64;
    record(lifted, 8, 1.0, [0, 0, 24, 1]);
    // The same 160/255 coverage at 1x, then at the two extremes of the
    // high-density ink range. The atlas must distinguish all three masks.
    for (x, contrast) in [(10, 0x40), (11, 0x0f), (12, 0x4f)] {
        let mut variant = identity(3);
        variant.adjustment.power = 255;
        variant.adjustment.contrast = contrast;
        record(variant, x, 83.0 / 256.0, clip);
    }
    assert_eq!(scene.glyphs().len(), 8);
    let (pixels, [cold, warm]) = glyph_frames(&scene);
    assert!(cold >= warm + 256);
    assert_eq!(
        &pixels[24..28],
        &[0xff64_6464, 0xff78_7878, 0xff8c_8c8c, 0xffa0_a0a0]
    );
    assert_eq!(pixels[7], 0xff00_0000);
    assert_eq!(pixels[8], 0xff40_4040);
    assert_eq!(pixels[32], 0xff00_0000);
    assert_eq!(&pixels[34..37], &[0xffa0_a0a0, 0xff9c_9c9c, 0xffa4_a4a4]);
}

#[test]
fn tile_occlusion_requires_a_solid_rect_covering_the_complete_clip() {
    let all = [0, 0, 32, 16];
    let left = [0, 0, 16, 16];
    let partial_right = [16, 0, 31, 16];
    let mut scene = Scene::default();
    scene.rect(all, all, 0xff11_1111, [0.0; 4]);
    scene.rect(all, left, 0xff22_2222, [0.0; 4]);
    scene.rect(all, partial_right, 0xff33_3333, [0.0; 4]);
    scene.rect(all, all, 0xff44_4444, [6.0; 4]);
    scene.rect(all, all, 0x8855_5555, [0.0; 4]);

    let (width, bins) = Scene::bins(scene.draws(), [0, 0, 32, 16]).unwrap();
    assert_eq!(width, 2);
    assert_eq!(&bins[..5], &[5, 7, 10, 0xff22_2222, 0xff11_1111]);
    assert_eq!(&bins[5..7], &[3, 4]);
    assert_eq!(&bins[7..], &[2, 3, 4]);
}

#[test]
fn direct_surface_composition_matches_packed_pixels_in_both_texture_orders() {
    use super::surface_pass::SurfacePass;
    const WIDTH: u32 = 64;
    const HEIGHT: u32 = 38;
    let (device, queue) = crow_gpu_platform::offscreen_device().unwrap();
    let canvas = Canvas::new(&device, WIDTH, HEIGHT).unwrap();
    let mut scene = Scene::default();
    scene.set_target((WIDTH, HEIGHT));
    scene.clear(0xffde_8042);
    let (_, retained) = scene.capture([2, 3, 20, 15]).unwrap();
    let mut seed = device.create_command_encoder(&Default::default());
    assert!(canvas.encode(&scene, &device, &mut seed));
    queue.submit([seed.finish()]);
    scene.clear(0xff23_3072);
    let all = [0, 0, WIDTH as i32, HEIGHT as i32];
    scene.rect([0, 0, 31, 27], all, 0xff16_aa1a, [0.0; 4]);
    scene.rect([9, 2, 47, 33], all, 0x8ade_8542, [5.0, 3.0, 7.0, 4.0]);
    scene.checker([44, 0, 64, 12], all, 3, [0xffff_ffff, 0xff08_277f]);
    scene.image(
        [19, 15, 38, 30],
        [21, 16, 38, 30],
        (2, 2),
        &[
            20, 255, 80, 155, 255, 0, 4, 81, 10, 35, 255, 195, 99, 12, 20, 255,
        ],
        166,
    );
    scene.outline(
        [24, 10, 56, 31],
        all,
        0xaeed_be03,
        &[
            [25.25, 12.75, 54.5, 18.0],
            [54.5, 18.0, 44.0, 30.5],
            [44.0, 30.5, 25.25, 12.75],
        ],
        false,
    );
    scene.preview(&retained, retained.area, [38, 22, 47, 28], all, 1.0, 0.9);
    assert!(scene.can_render_direct());
    let bytes = canvas.pixels().size();
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Direct and staged window colors"),
        size: bytes * 3,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    assert!(canvas.encode(&scene, &device, &mut encoder));
    encoder.copy_buffer_to_buffer(canvas.pixels(), 0, &readback, 0, bytes);
    for (index, format) in [
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Bgra8Unorm,
    ]
    .into_iter()
    .enumerate()
    {
        let size = wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Window color target"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let pipeline = canvas.direct_pipeline(&device, format);
        assert!(canvas.encode_direct(
            &scene,
            &device,
            &queue,
            &mut encoder,
            SurfacePass {
                pipeline: &pipeline,
                view: &view,
                timestamps: None
            },
        ));
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: (index as u64 + 1) * bytes,
                    bytes_per_row: Some(WIDTH * 4),
                    rows_per_image: Some(HEIGHT),
                },
            },
            size,
        );
        // The next upload must follow the submission reading the current ring slot.
        queue.submit([encoder.finish()]);
        encoder = device.create_command_encoder(&Default::default());
    }
    let slice = readback.slice(..);
    let (signal, ready) = std::sync::mpsc::sync_channel(1);
    slice.map_async(wgpu::MapMode::Read, move |result| {
        signal.send(result).unwrap();
    });
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    ready.recv().unwrap().unwrap();
    let mapped = slice.get_mapped_range();
    let size = bytes as usize;
    let packed: &[u32] = bytemuck::cast_slice(&mapped[..size]);
    let rgba = mapped[size..2 * size].as_chunks::<4>().0;
    let bgra = mapped[2 * size..].as_chunks::<4>().0;
    for ((argb, rgba), bgra) in packed.iter().zip(rgba).zip(bgra) {
        let [a, r, g, b] = argb.to_be_bytes();
        assert_eq!(*rgba, [r, g, b, a]);
        assert_eq!(*bgra, [b, g, r, a]);
    }

    scene.set_target((WIDTH, HEIGHT));
    let (_, retained) = scene.capture([0, 0, 4, 4]).unwrap();
    assert!(!scene.can_render_direct());
    scene.clear(0xff00_0000);
    scene.preview(
        &retained,
        retained.area,
        [0, 0, 2, 2],
        [0, 0, 2, 2],
        0.0,
        1.0,
    );
    assert!(scene.can_render_direct());
    assert!(scene.can_reuse_frame());
    use super::scene::damage::{History, Update};
    let mut history = History::default();
    let size = (WIDTH, HEIGHT);
    assert_eq!(history.plan(&scene, size), Update::Full);
    history.submitted(Update::Full);
    assert_eq!(history.plan(&scene, size), Update::Seed);
    history.submitted(Update::Seed);
    assert!(history.unchanged(&scene, size));
    scene.clear(0xff00_0000);
    scene.preview(&retained, retained.area, [1, 0, 3, 2], all, 0.0, 1.0);
    let patch = history.plan(&scene, size);
    assert_eq!(patch.pixels(size), 6);
    history.submitted(patch);
    let (_, other) = scene.capture(retained.area).unwrap();
    scene.clear(0xff00_0000);
    scene.preview(&other, other.area, [1, 0, 3, 2], all, 0.0, 1.0);
    assert!(!history.unchanged(&scene, size));
    assert_eq!(history.plan(&scene, size), Update::Full);
}

#[test]
fn retained_pixels_require_a_successful_seed_and_unchanged_resources() {
    use super::scene::damage::{History, Update};
    let mut history = History::default();
    let mut scene = Scene::default();
    let size = (80, 60);
    let area = [10, 12, 15, 18];
    scene.set_target(size);
    for value in [23, 192] {
        scene.clear(0xff00_0020);
        scene.image(area, area, (1, 1), &[value, 120, 85, 255], 255);
        assert!(!history.unchanged(&scene, size));
        assert_eq!(history.plan(&scene, size), Update::Full);
        assert!(!history.unchanged(&scene, size));
        history.submitted(Update::Full);
        assert!(history.unchanged(&scene, size));
        assert_eq!(history.plan(&scene, size), Update::Seed);
        // Abandon the encoder without submitting.
        assert_eq!(history.plan(&scene, size), Update::Seed);
        history.submitted(Update::Seed);
        assert_eq!(history.plan(&scene, size), Update::Reuse);
        history.submitted(Update::Reuse);
    }
    scene.rect([0, 0, 80, 60], [0, 0, 80, 60], 0x6600_00aa, [0.0; 4]);
    assert_eq!(history.plan(&scene, size), Update::Full);
    assert_eq!(history.plan(&scene, (80, 65)), Update::Full);
    assert_eq!(history.plan(&scene, size), Update::Full);
    history.invalidate();
    assert_eq!(history.plan(&scene, size), Update::Full);
    scene.capture(area).unwrap();
    for _ in 0..2 {
        assert_eq!(history.plan(&scene, size), Update::Full);
    }
    scene.clear(0xff00_0020);
    for _ in 0..16_385 {
        scene.rect(area, area, 0xffff_ffff, [0.0; 4]);
    }
    for _ in 0..2 {
        assert_eq!(history.plan(&scene, size), Update::Full);
    }
}

#[test]
fn moving_and_erasing_a_caret_over_glyphs_matches_every_full_frame() {
    use super::paths::GlyphOutline;
    use super::scene::damage::{History, Update};
    use crate::text::antialias::Raster;

    let (device, queue) = crow_gpu_platform::offscreen_device().unwrap();
    let (w, h) = (80, 48);
    let all = [0, 0, w as i32, h as i32];
    let full = Canvas::new(&device, w, h).unwrap();
    let retained = Canvas::new(&device, w, h).unwrap();
    let mut history = History::default();
    let mut scene = Scene::default();
    let bytes = full.pixels().size();
    let cases = [
        (None, 1, Update::Full),
        (Some(27), 1, Update::Seed),
        (Some(34), 1, Update::Patch([27, 17, 36, 31])),
        (None, 1, Update::Patch([34, 17, 36, 31])),
        (None, 1, Update::Reuse),
        (Some(31), 1, Update::Patch([31, 17, 33, 31])),
        // The same two glyphs are already in the list. Switching the last
        // instance must still damage it even with identical bounds and edge count.
        (Some(31), 2, Update::Patch([28, 20, 36, 28])),
        // Adding a new glyph shifts the index of the unchanged glyph at x=68.
        (Some(31), 3, Update::Patch([28, 20, 36, 28])),
        // Same command bytes and glyph index, but different outline identity.
        (Some(31), 4, Update::Patch([28, 20, 36, 28])),
        (Some(31), 4, Update::Reuse),
        (Some(31), 1, Update::Patch([28, 20, 36, 28])),
    ];
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Full and incremental frames"),
        size: bytes * 2 * cases.len() as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    for (i, (caret, last, expected)) in cases.into_iter().enumerate() {
        scene.clear(0xff18_2030);
        scene.checker(all, all, 4, [0xff22_3344, 0xff88_9977]);
        scene.rect([21, 14, 42, 29], all, 0x7788_6633, [4.0; 4]);
        let gamma = std::array::from_fn(|v| v as u8);
        for (id, x) in [(1, 0), (2, 8), (last, 28), (5, 68)] {
            let width = 4.0 + f32::from(id);
            let outline = GlyphOutline::new(
                &[
                    [0.0, 0.0, width, 0.0],
                    [width, 0.0, width, 8.0],
                    [width, 8.0, 0.0, 8.0],
                    [0.0, 8.0, 0.0, 0.0],
                ],
                &[],
            );
            scene.glyph(
                identity(id),
                [x, 20, x + 8, 28],
                all,
                0xffee_ddcc,
                &outline,
                (x, 20),
                Raster::Grayscale,
                false,
                &gamma,
            );
        }
        if let Some(x) = caret {
            scene.rect([x, 14, x + 2, 35], [20, 17, 45, 31], 0xcc44_99ff, [0.0; 4]);
        }
        // A common suffix also covers part of the changed pixels.
        scene.rect([22, 25, 48, 32], all, 0x4488_aaee, [3.0; 4]);
        for x in 0..70 {
            scene.rect([x, 36, x + 1, 42], all, 0xff12_3456, [0.0; 4]);
        }
        let mut encoder = device.create_command_encoder(&Default::default());
        assert!(full.encode_with_queue(&scene, &device, &queue, &mut encoder));
        let update = history.plan(&scene, (w, h));
        assert_eq!(update, expected);
        assert!(retained.encode_retained(&mut scene, &device, &queue, &mut encoder, &update));
        if matches!(update, Update::Patch(_)) {
            assert!(retained.upload_bytes() < full.upload_bytes());
        } else if update == Update::Reuse {
            assert_eq!(retained.upload_bytes(), 0);
        }
        for (j, canvas) in [&full, &retained].into_iter().enumerate() {
            encoder.copy_buffer_to_buffer(
                canvas.pixels(),
                0,
                &readback,
                (2 * i + j) as u64 * bytes,
                bytes,
            );
        }
        queue.submit([encoder.finish()]);
        history.submitted(update);
    }
    compare_frames(&device, &readback, bytes);
}

fn compare_frames(device: &wgpu::Device, readback: &wgpu::Buffer, bytes: u64) {
    let slice = readback.slice(..);
    let (signal, ready) = std::sync::mpsc::sync_channel(1);
    slice.map_async(wgpu::MapMode::Read, move |result| {
        signal.send(result).unwrap()
    });
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    ready.recv().unwrap().unwrap();
    let mapped = slice.get_mapped_range();
    for (i, pair) in mapped.chunks_exact(2 * bytes as usize).enumerate() {
        let (expected, actual) = pair.split_at(bytes as usize);
        assert!(expected == actual, "frame {i} differs");
    }
}

#[test]
fn insertions_in_two_panes_do_not_damage_the_intervening_panel() {
    use super::scene::damage::{History, Update};
    let mut history = History::default();
    let mut scene = Scene::default();
    let size = (800, 600);
    for (i, inserted) in [false, true, false].into_iter().enumerate() {
        scene.clear(0xffeeeeee);
        for rect in [[10, 10, 20, 20], [50, 0, 750, 600], [780, 580, 790, 590]] {
            if inserted || rect[0] == 50 {
                scene.rect(rect, rect, 0xff445566, [0.; 4]);
            }
        }
        assert!(!history.unchanged(&scene, size));
        let plan = history.plan(&scene, size);
        if i == 0 {
            assert_eq!(plan, Update::Full);
            history.submitted(plan);
            assert_eq!(history.plan(&scene, size), Update::Seed);
            history.submitted(Update::Seed);
        } else {
            assert_eq!(plan.pixels(size), 200);
            history.submitted(plan);
        }
    }
}

#[test]
fn split_edits_and_bidirectional_scroll_match_full_frames() {
    use super::paths::GlyphOutline;
    use super::scene::damage::{History, ScrollView, Update};
    use crate::text::antialias::Raster;
    let (device, queue) = crow_gpu_platform::offscreen_device().unwrap();
    let size = (192, 160);
    let full = Canvas::new(&device, size.0, size.1).unwrap();
    let partial = Canvas::new(&device, size.0, size.1).unwrap();
    let bytes = full.pixels().size();
    let cases = [0, 0, 0, 1, 0, 1];
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 2 * bytes * cases.len() as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut history = History::default();
    let outline = GlyphOutline::new(
        &[
            [0., 0., 6., 0.],
            [6., 0., 6., 8.],
            [6., 8., 0., 8.],
            [0., 8., 0., 0.],
        ],
        &[],
    );
    let gamma = std::array::from_fn(|v| v as u8);
    for (i, first) in cases.into_iter().enumerate() {
        let mut scene = Scene::default();
        scene.clear(0xff111122);
        scene.set_target(size);
        let view = [16, 16, 144, 144];
        scene.scroll_views.push(ScrollView {
            id: 1,
            area: view,
            first,
            origin: 16.,
            line: 16.,
        });
        for row in 0..8 {
            let y = 16 + 16 * row;
            let id = first as u16 + row as u16;
            for x in (16..144).step_by(8) {
                scene.glyph(
                    identity(id),
                    [x, y, x + 8, y + 8],
                    view,
                    0xff334400 + u32::from(id) * 20,
                    &outline,
                    (x, y),
                    Raster::Grayscale,
                    false,
                    &gamma,
                );
            }
        }
        for x in [0, 180] {
            let rect = [x, 1, x + 5, 9];
            scene.rect(rect, rect, 0xff112200 + i as u32, [0.; 4]);
        }
        if i == 5 {
            // A stationary selection makes the overlapping rows unsafe to copy.
            scene.rect([30, 40, 80, 60], view, 0x88992211, [0.; 4]);
        }
        let mut encoder = device.create_command_encoder(&Default::default());
        assert!(full.encode_with_queue(&scene, &device, &queue, &mut encoder));
        let update = history.plan(&scene, size);
        match i {
            2 => assert!(matches!(&update, Update::Batch(r,None) if r.len()==2)),
            3 | 4 => assert!(matches!(&update, Update::Batch(_, Some(_))), "{update:?}"),
            5 => assert!(!matches!(&update, Update::Batch(_, Some(_)))),
            _ => {}
        }
        assert!(partial.encode_retained(&mut scene, &device, &queue, &mut encoder, &update));
        if i == 2 {
            assert!(scene.glyphs().is_empty());
        }
        for (j, canvas) in [&full, &partial].into_iter().enumerate() {
            encoder.copy_buffer_to_buffer(
                canvas.pixels(),
                0,
                &readback,
                (2 * i + j) as u64 * bytes,
                bytes,
            );
        }
        queue.submit([encoder.finish()]);
        history.submitted(update);
    }
    compare_frames(&device, &readback, bytes);
}
