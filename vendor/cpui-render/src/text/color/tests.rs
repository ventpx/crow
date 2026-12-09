use super::color_layers;

/// The GPU receives the layers in paint order with straight palette colors.
#[test]
fn layered_glyphs_keep_their_outlines_and_colors() {
    let font = skrifa::Font::new(crate::text::test_font::color_font(), 0).unwrap();
    let layers = color_layers(&font, 1, 10.0, 0.0).expect("A is a color glyph");
    assert_eq!(layers.len(), 2);
    assert!(layers.iter().all(|(path, _)| !path.verbs.is_empty()));
    assert_eq!(layers[0].1, [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(layers[1].1, [0.0, 0.0, 1.0, 128.0 / 255.0]);
    assert!(color_layers(&font, 2, 10.0, 0.0).is_none());
}
