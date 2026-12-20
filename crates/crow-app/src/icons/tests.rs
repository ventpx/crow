//! 终端工具栏的窗框接缝在实际 GPU 输出里保持等粗。

use super::*;
use cpui_render::Renderer;

#[test]
fn terminal_frame_icons_have_an_even_top_edge() {
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let mut renderer = Renderer::offscreen(64.0, 28.0, scale, Color::hex(0x1b1e24)).unwrap();
        renderer.draw(|frame| {
            let clip = frame.bounds();
            let ink = Color::hex(0x969ca8);
            split(frame, (16.0, 14.0), ink, clip);
            to_editor(frame, (48.0, 14.0), false, ink, clip);
        });
        let image = renderer.snapshot().unwrap();
        // 顶边中心在 y=8。取外侧一行的直线部分，经过圆角接缝和分栏竖线圆头。
        let y = ((8.0 - STROKE / 2.0) * scale).floor() as usize;
        for center in [16.0, 48.0] {
            let first = ((center - 4.0) * scale).ceil() as usize;
            let last = ((center + 4.0) * scale).floor() as usize;
            let row = &image.pixels[y * image.width as usize..];
            let reds = row[first..=last].iter().map(|p| (p >> 16) as u8);
            let min = reds.clone().min().unwrap();
            let max = reds.max().unwrap();
            assert!(
                min > 0x1b && max - min <= 6,
                "{center} @ {scale}×: {min}..{max}"
            );
        }
    }
}
