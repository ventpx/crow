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
