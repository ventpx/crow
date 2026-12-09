//! 滤镜的设备坐标范围与混合模式名称。

use super::*;

/// 返回矩形的像素范围：先按 `device` 变换四个角，取外接矩形后限制在画布内。
pub(super) fn device_area(rect: [f32; 4], device: Affine, width: usize, height: usize) -> Area {
    let [x, y, w, h] = rect;
    let corners =
        [(x, y), (x + w, y), (x, y + h), (x + w, y + h)].map(|(px, py)| device.apply(px, py));
    let min_x = corners.iter().map(|c| c.0).fold(f32::MAX, f32::min);
    let min_y = corners.iter().map(|c| c.1).fold(f32::MAX, f32::min);
    let max_x = corners.iter().map(|c| c.0).fold(f32::MIN, f32::max);
    let max_y = corners.iter().map(|c| c.1).fold(f32::MIN, f32::max);
    Area {
        x0: min_x.floor().clamp(0.0, width as f32) as usize,
        y0: min_y.floor().clamp(0.0, height as f32) as usize,
        x1: max_x.ceil().clamp(0.0, width as f32) as usize,
        y1: max_y.ceil().clamp(0.0, height as f32) as usize,
    }
}

/// 返回 `mix-blend-mode` 的值或 `feBlend` 的 `mode` 属性对应的混合模式。
/// 无法识别的值返回 `Blend::Normal`。
pub(in crate::svg) fn blend_mode(value: &str) -> Blend {
    match value.trim() {
        "multiply" => Blend::Multiply,
        "screen" => Blend::Screen,
        "overlay" => Blend::Overlay,
        "darken" => Blend::Darken,
        "lighten" => Blend::Lighten,
        "color-dodge" => Blend::ColorDodge,
        "color-burn" => Blend::ColorBurn,
        "hard-light" => Blend::HardLight,
        "soft-light" => Blend::SoftLight,
        "difference" => Blend::Difference,
        "exclusion" => Blend::Exclusion,
        _ => Blend::Normal,
    }
}
