//! Builds the optional macOS glyph compositor bridge.

fn main() {
    use std::path::PathBuf;

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }

    let source = "src/draw/frame/glyph_masks.metal";
    let bridge = "src/draw/frame/glyph_masks.m";
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo output directory"));
    let shader = std::fs::read_to_string(source).expect("read Metal shader");
    std::fs::write(
        out.join("glyph_masks_shader.h"),
        format!("static const char glyph_masks_shader[] = {shader:?};\n"),
    )
    .expect("write embedded Metal shader");
    cc::Build::new()
        .file(bridge)
        .include(out)
        .flag("-fobjc-arc")
        .compile("winc_metal_glyph_masks");
    println!("cargo:rustc-link-lib=framework=Foundation");
    println!("cargo:rustc-link-lib=framework=Metal");
    println!("cargo:rerun-if-changed={bridge}");
    println!("cargo:rerun-if-changed={source}");
}
