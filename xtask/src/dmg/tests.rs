use super::*;

#[test]
fn the_packaged_app_icon_has_a_rounded_tile_at_every_size() {
    let temp = std::env::temp_dir().join(format!("crow-icon-edges-{}", std::process::id()));
    std::fs::create_dir_all(&temp).unwrap();
    let icns = temp.join("crow.icns");
    app_icon(&temp, &icns).unwrap();
    let icons = temp.join("check.iconset");
    assert!(
        Command::new("iconutil")
            .args(["-c", "iconset", "-o"])
            .arg(&icons)
            .arg(icns)
            .status()
            .unwrap()
            .success()
    );
    for (size, scale) in ICON_SIZES {
        let retina = if scale == 2 { "@2x" } else { "" };
        let path = icons.join(format!("icon_{size}x{size}{retina}.png"));
        let input = std::io::BufReader::new(File::open(path).unwrap());
        let mut decoder = png::Decoder::new(input);
        decoder.set_transformations(
            png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
        );
        let mut reader = decoder.read_info().unwrap();
        let mut data = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut data).unwrap();
        let side = size * scale;
        assert_eq!((info.width, info.height), (side, side));
        assert_eq!(info.color_type, png::ColorType::Rgba);
        let alpha = |x, y| data[4 * (y * side + x) as usize + 3];
        let middle = side / 2;
        let corner = side / 8;
        for (x, y) in [
            (0, middle),
            (side - 1, middle),
            (middle, 0),
            (middle, side - 1),
        ] {
            assert_eq!(alpha(x, y), 0, "{side}px ({x}, {y})");
        }
        assert_eq!(alpha(corner, middle), 255, "{side}px left edge of tile");
        assert!(alpha(corner, corner) < 255, "{side}px rounded corner");
        assert_eq!(alpha(middle, middle), 255, "{side}px tile center");
    }
    std::fs::remove_dir_all(temp).unwrap();
}
