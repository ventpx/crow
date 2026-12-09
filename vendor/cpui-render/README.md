# cpui-render

Crow adapts the rendering layer of [CPUI](https://github.com/DEEIX-AI/cpui). Text shaping and outline preparation feed a hardware GPU for glyph coverage, image sampling and composition. Windows and offscreen images use the same drawing primitives.

Applications use the [`cpui`](https://crates.io/crates/cpui) crate, which re-exports the types
needed for custom drawing. Depend on this crate directly only to draw without the widget layer.

```rust
use cpui_render::{Color, Rect, Renderer};

let mut renderer = Renderer::offscreen(200.0, 100.0, 2.0, Color::hex(0xffffff))?;
renderer.draw(|frame| {
    frame.rounded(Rect::new(20.0, 20.0, 160.0, 60.0), 8.0, Color::hex(0x2563eb));
});
let image = renderer.snapshot().expect("an offscreen renderer keeps its frame");
assert_eq!((image.width, image.height), (400, 200));
# Ok::<(), cpui_render::Error>(())
```

Licensed under Apache-2.0. The license does not cover the CPUI name or logo; see
[TRADEMARKS.md](https://github.com/DEEIX-AI/cpui/blob/main/TRADEMARKS.md).
