//! Translates parsed SVG nodes into GPU passes without rasterizing on the CPU.

use std::collections::HashMap;
use std::rc::Rc;

use winc_gpu_platform::path_edges;
use zeno::{Command, Fill, Stroke};

use super::{
    Affine, Area, Clip, Drawing, Gradient, Group, ImageItem, Item, MAX_DASHES, MaskRef, Paint,
    Pattern, Pixels, Shape, Spread, any_on_canvas, device_path, fit, image_rect, on_canvas, outset,
    path_length, premultiply, rounded_rect,
};
use crate::svg::filter::Blend;
use crate::svg::gpu::{GpuLayer, GpuSvg};

pub(super) fn render(
    drawing: &Drawing,
    whole: (f32, f32),
    region: [u32; 4],
) -> Result<Pixels, String> {
    let (device, _) = winc_gpu_platform::offscreen_device().map_err(|error| error.to_string())?;
    let limits = device.limits();
    let max_pixels =
        (u64::from(limits.max_storage_buffer_binding_size).min(limits.max_buffer_size) / 4) as u32;
    render_bounded(
        drawing,
        whole,
        region,
        max_pixels,
        limits.max_texture_dimension_2d,
    )
}

fn render_bounded(
    drawing: &Drawing,
    whole: (f32, f32),
    [x, y, width, height]: [u32; 4],
    max_pixels: u32,
    max_edge: u32,
) -> Result<Pixels, String> {
    if u64::from(width) * u64::from(height) <= u64::from(max_pixels)
        && width <= max_edge
        && height <= max_edge
    {
        return Ok(render_tile(drawing, whole, [x, y, width, height]));
    }
    if has_canvas_filter(&drawing.items) {
        return Err(format!(
            "SVG with filters at {width}x{height} exceeds the GPU layer limit"
        ));
    }
    if x.checked_add(width - 1).is_none() || y.checked_add(height - 1).is_none() {
        return Err("SVG region is outside the supported coordinate range".to_owned());
    }
    let stride = width as usize * 4;
    let bytes = stride
        .checked_mul(height as usize)
        .ok_or_else(|| "SVG image is too large".to_owned())?;
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(bytes)
        .map_err(|error| error.to_string())?;
    rgba.resize(bytes, 0);

    // A filter can read across tile boundaries. The remaining operations only
    // blend pixels at the same location, so each region can be read back intact.
    let tile_width = width.min(max_edge).min(max_pixels);
    let tile_height = height.min(max_edge).min(max_pixels / tile_width);
    for top in (0..height).step_by(tile_height as usize) {
        for left in (0..width).step_by(tile_width as usize) {
            let w = tile_width.min(width - left);
            let h = tile_height.min(height - top);
            let tile = render_tile(drawing, whole, [x + left, y + top, w, h]);
            for (row, line) in tile.rgba.chunks_exact(w as usize * 4).enumerate() {
                let start = (top as usize + row) * stride + left as usize * 4;
                rgba[start..start + line.len()].copy_from_slice(line);
            }
        }
    }
    Ok(Pixels {
        width,
        height,
        rgba,
    })
}

fn has_canvas_filter(items: &[Item]) -> bool {
    fn masked(mask: &MaskRef) -> bool {
        has_canvas_filter(&mask.items) || mask.mask.as_deref().is_some_and(masked)
    }
    items.iter().any(|item| match item {
        Item::Group(group) => {
            group.filter.is_some()
                || group.mask.as_deref().is_some_and(masked)
                || has_canvas_filter(&group.items)
        }
        // Patterns have their own coordinate space and bounded render target.
        Item::Shape(_) | Item::Image(_) => false,
    })
}

fn render_tile(drawing: &Drawing, whole: (f32, f32), region: [u32; 4]) -> Pixels {
    let [x, y, width, height] = region;
    let viewport = fit(drawing.view_box, drawing.aspect, whole.0, whole.1)
        .then(Affine::translate(-(x as f32), -(y as f32)));
    let gpu = GpuSvg::new();
    let mut layer = gpu.layer(width as usize, height as usize);
    let mut scene = Scene {
        gpu,
        tiles: HashMap::new(),
    };
    scene.draw(&drawing.items, &mut layer, viewport);
    Pixels {
        width,
        height,
        rgba: scene.gpu.rgba(layer),
    }
}

struct Scene {
    gpu: GpuSvg,
    tiles: HashMap<*const Pattern, ([f32; 6], Rc<GpuLayer>)>,
}

enum Source<'a> {
    Solid([u8; 4]),
    Gradient(&'a Gradient, Affine),
    Pattern(Rc<GpuLayer>, Affine),
    Image(&'a GpuLayer, Affine, bool),
}

impl Scene {
    fn draw(&mut self, items: &[Item], layer: &mut GpuLayer, viewport: Affine) {
        for item in items {
            match item {
                Item::Shape(shape) => self.shape(shape, layer, viewport),
                Item::Image(image) => self.image(image, layer, viewport),
                Item::Group(group) => self.group(group, layer, viewport),
            }
        }
    }

    fn group(&mut self, group: &Group, layer: &mut GpuLayer, viewport: Affine) {
        if group.filter.is_none() && !any_on_canvas(&group.items, layer, viewport) {
            return;
        }
        let mut inner = self.gpu.layer(layer.width, layer.height);
        self.draw(&group.items, &mut inner, viewport);
        if let Some(filter) = &group.filter {
            inner = filter.apply_gpu(inner, viewport, &mut self.gpu);
        }
        if inner.touched.is_empty() {
            return;
        }
        let size = (inner.width, inner.height);
        if let Some(clip) = &group.clip {
            let clip = self.clip(clip, viewport, size);
            self.multiply(&inner, &clip);
        }
        if let Some(mask) = &group.mask {
            let mask = self.mask(mask, viewport, size);
            self.multiply(&inner, &mask);
        }
        let area = inner.touched.intersect(layer.full());
        let opacity = group.opacity.clamp(0.0, 1.0);
        let mode = match group.blend {
            Blend::Normal => 0,
            Blend::Multiply => 1,
            Blend::Screen => 2,
            Blend::Overlay => 3,
            Blend::Darken => 4,
            Blend::Lighten => 5,
            Blend::ColorDodge => 6,
            Blend::ColorBurn => 7,
            Blend::HardLight => 8,
            Blend::SoftLight => 9,
            Blend::Difference => 10,
            Blend::Exclusion => 11,
        };
        self.gpu.pass(
            layer,
            area,
            1,
            &[(opacity * 255.0).round() as u32, mode, opacity.to_bits()],
            Some(&inner.buffer),
            None,
        );
        layer.touched = layer.touched.union(area);
    }

    fn multiply(&mut self, layer: &GpuLayer, coverage: &GpuLayer) {
        self.gpu
            .pass(layer, layer.touched, 2, &[], Some(&coverage.buffer), None);
    }

    fn clip(&mut self, clip: &Clip, viewport: Affine, size: (usize, usize)) -> GpuLayer {
        let mut coverage = self.gpu.layer(size.0, size.1);
        for (path, transform, rule) in &clip.shapes {
            let path = device_path(path, transform.then(viewport));
            self.paint(&mut coverage, path, *rule, Source::Solid([255; 4]));
        }
        if let Some(clip) = &clip.clip {
            let nested = self.clip(clip, viewport, size);
            self.multiply(&coverage, &nested);
        }
        coverage
    }

    fn mask(&mut self, mask: &MaskRef, viewport: Affine, size: (usize, usize)) -> GpuLayer {
        let mut content = self.gpu.layer(size.0, size.1);
        self.draw(&mask.items, &mut content, viewport);
        let region = self.clip(&mask.region, viewport, size);
        let mut coverage = self.gpu.layer(size.0, size.1);
        coverage.touched = content.touched.intersect(region.touched);
        self.gpu.pass(
            &coverage,
            coverage.touched,
            3,
            &[u32::from(mask.luminance)],
            Some(&content.buffer),
            None,
        );
        self.multiply(&coverage, &region);
        if let Some(mask) = &mask.mask {
            let nested = self.mask(mask, viewport, size);
            self.multiply(&coverage, &nested);
        }
        coverage
    }

    fn shape(&mut self, shape: &Shape, layer: &mut GpuLayer, viewport: Affine) {
        let to_pixels = shape.transform.then(viewport);
        if !on_canvas(shape.bounds, to_pixels, outset(shape, to_pixels), layer) {
            return;
        }
        let device = device_path(&shape.path, to_pixels);
        let fill = |this: &mut Self, layer: &mut GpuLayer| {
            if let Some((paint, rule)) = &shape.fill {
                let source = this.source(paint, to_pixels);
                this.paint(layer, device.iter().copied(), *rule, source);
            }
        };
        let stroke = |this: &mut Self, layer: &mut GpuLayer| {
            if let Some((paint, style)) = &shape.stroke {
                let [a, b, c, d, ..] = to_pixels.0;
                let scale = (a * a + b * b).sqrt().max((c * c + d * d).sqrt()).max(1e-6);
                let factor = if style.non_scaling { 1.0 } else { scale };
                let dashes: Vec<f32> = style.dashes.iter().map(|d| d * factor).collect();
                let mut stroke = Stroke::new(style.width * factor);
                stroke
                    .cap(style.cap)
                    .join(style.join)
                    .miter_limit(style.miter);
                let period: f32 = dashes.iter().sum();
                if !dashes.is_empty() && path_length(&device) / period <= MAX_DASHES {
                    stroke.dash(&dashes, style.offset * factor);
                }
                let mut path: Vec<Command> = Vec::new();
                let rule = zeno::apply(&device, stroke, None, &mut path);
                let source = this.source(paint, to_pixels);
                this.paint(layer, path, rule, source);
            }
        };
        if shape.stroke_first {
            stroke(self, layer);
            fill(self, layer);
        } else {
            fill(self, layer);
            stroke(self, layer);
        }
    }

    fn source<'a>(&mut self, paint: &'a Paint, to_pixels: Affine) -> Source<'a> {
        match paint {
            Paint::Solid(color) => Source::Solid(premultiply(*color)),
            Paint::Gradient(gradient) => match gradient.transform.then(to_pixels).invert() {
                Some(inverse) => Source::Gradient(gradient, inverse),
                None => Source::Solid(gradient.table[255]),
            },
            Paint::Pattern(pattern) => {
                let device = pattern.transform.then(to_pixels);
                let [a, b, c, d, ..] = device.0;
                let (sx, sy) = ((a * a + b * b).sqrt(), (c * c + d * d).sqrt());
                let width = (pattern.size.0 * sx).round().clamp(1.0, 2048.0);
                let height = (pattern.size.1 * sy).round().clamp(1.0, 2048.0);
                let to_tile = Affine::scale(width / pattern.size.0, height / pattern.size.1);
                let Some(inverse) = to_tile
                    .invert()
                    .map(|inv| inv.then(device))
                    .and_then(Affine::invert)
                else {
                    return Source::Solid([0; 4]);
                };
                let key = std::ptr::from_ref(&**pattern);
                let cached = self
                    .tiles
                    .get(&key)
                    .filter(|(at, _)| *at == device.0)
                    .map(|(_, tile)| Rc::clone(tile));
                let tile = cached.unwrap_or_else(|| {
                    let mut tile = self.gpu.layer(width as usize, height as usize);
                    self.draw(&pattern.items, &mut tile, to_tile);
                    if pattern.opacity < 1.0 {
                        let amount = (pattern.opacity.clamp(0.0, 1.0) * 255.0).round() as u32;
                        self.gpu.pass(&tile, tile.touched, 4, &[amount], None, None);
                    }
                    let tile = Rc::new(tile);
                    self.tiles.insert(key, (device.0, Rc::clone(&tile)));
                    tile
                });
                Source::Pattern(tile, inverse)
            }
        }
    }

    fn image(&mut self, image: &ImageItem, layer: &mut GpuLayer, viewport: Affine) {
        let mut to_pixels = image.transform.then(viewport);
        if !on_canvas(image_rect(image), to_pixels, 1.0, layer) {
            return;
        }
        let (iw, ih) = (image.pixels.width as f32, image.pixels.height as f32);
        let source = GpuLayer {
            buffer: self.gpu.data("SVG embedded RGBA image", &image.pixels.rgba),
            width: image.pixels.width as usize,
            height: image.pixels.height as usize,
            touched: Area::EMPTY,
        };
        let [a, b, c, d, ..] = to_pixels.0;
        let (sx, sy) = ((a * a + b * b).sqrt(), (c * c + d * d).sqrt());
        let resized;
        let source = if (sx < 0.5 || sy < 0.5) && !image.pixelated {
            let tw = (iw * sx).ceil().max(1.0);
            let th = (ih * sy).ceil().max(1.0);
            resized = self.gpu.layer(tw as usize, th as usize);
            self.gpu.pass(
                &resized,
                resized.full(),
                8,
                &[source.width as u32, source.height as u32, th as u32],
                Some(&source.buffer),
                None,
            );
            to_pixels = Affine::scale(iw / tw, ih / th).then(to_pixels);
            &resized
        } else {
            &source
        };
        let Some(inverse) = to_pixels.invert() else {
            return;
        };
        let mut rect = Vec::new();
        rounded_rect(
            &mut rect,
            0.0,
            0.0,
            source.width as f32,
            source.height as f32,
            0.0,
            0.0,
        );
        self.paint(
            layer,
            device_path(&rect, to_pixels),
            Fill::NonZero,
            Source::Image(source, inverse, image.pixelated),
        );
    }

    fn paint(
        &mut self,
        layer: &mut GpuLayer,
        path: impl IntoIterator<Item = Command>,
        rule: Fill,
        source: Source<'_>,
    ) {
        let edges = path_edges(path);
        if edges.is_empty() {
            return;
        }
        let bounds = edges.iter().fold(
            [
                f32::INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::NEG_INFINITY,
            ],
            |[left, top, right, bottom], &[x, y, xx, yy]| {
                [
                    left.min(x).min(xx),
                    top.min(y).min(yy),
                    right.max(x).max(xx),
                    bottom.max(y).max(yy),
                ]
            },
        );
        let area = Area {
            x0: bounds[0].floor().max(0.0) as usize,
            y0: bounds[1].floor().max(0.0) as usize,
            x1: bounds[2].ceil().max(0.0) as usize,
            y1: bounds[3].ceil().max(0.0) as usize,
        }
        .intersect(layer.full());
        if area.is_empty() {
            return;
        }
        let bytes: Vec<u8> = edges
            .iter()
            .flatten()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        let geometry = self.gpu.data("SVG flattened path", &bytes);
        let mut config = [0; 20];
        config[0] = edges.len() as u32;
        config[1] = u32::from(rule == Fill::EvenOdd);
        let table;
        let buffer = match &source {
            Source::Solid(color) => {
                config[3] = u32::from_le_bytes(*color);
                None
            }
            Source::Gradient(gradient, inverse) => {
                config[2] = 1;
                config[6] = u32::from(gradient.radial);
                config[7] = match gradient.spread {
                    Spread::Pad => 0,
                    Spread::Repeat => 1,
                    Spread::Reflect => 2,
                };
                config[8..14].copy_from_slice(&inverse.0.map(f32::to_bits));
                config[14..20].copy_from_slice(&gradient.geometry.map(f32::to_bits));
                table = self
                    .gpu
                    .data("SVG gradient ramp", gradient.table.as_flattened());
                Some(&table)
            }
            Source::Pattern(tile, inverse) => {
                config[2] = 2;
                config[4] = tile.width as u32;
                config[5] = tile.height as u32;
                config[8..14].copy_from_slice(&inverse.0.map(f32::to_bits));
                Some(&tile.buffer)
            }
            Source::Image(image, inverse, pixelated) => {
                config[2] = if *pixelated { 4 } else { 3 };
                config[4] = image.width as u32;
                config[5] = image.height as u32;
                config[8..14].copy_from_slice(&inverse.0.map(f32::to_bits));
                Some(&image.buffer)
            }
        };
        self.gpu
            .pass(layer, area, 0, &config, Some(&geometry), buffer);
        layer.touched = layer.touched.union(area);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_gpu_tiles_match_a_single_layer() {
        let drawing = Drawing::parse(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 30">
              <defs>
                <linearGradient id="g"><stop stop-color="#f00"/><stop offset="1" stop-color="#00f"/></linearGradient>
                <pattern id="p" width="4" height="4" patternUnits="userSpaceOnUse"><rect width="2" height="2" fill="#0a0"/></pattern>
                <clipPath id="c"><circle cx="20" cy="15" r="12"/></clipPath>
              </defs>
              <rect width="40" height="30" fill="url(#g)"/>
              <g opacity="0.7" clip-path="url(#c)"><rect width="40" height="30" fill="url(#p)"/></g>
              <path d="M2 28L38 2" stroke="#fc0" stroke-width="1.5"/>
            </svg>"##,
            None,
            None,
        )
        .unwrap();
        let whole = (160.0, 120.0);
        let region = [23, 19, 77, 53];
        let full = render_tile(&drawing, whole, region);
        let tiled = render_bounded(&drawing, whole, region, 35 * 13, 35).unwrap();
        assert_eq!(tiled, full);
    }

    #[test]
    fn a_filter_exceeding_the_gpu_limit_returns_an_error() {
        let drawing = Drawing::parse(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 30">
              <rect width="20" height="12" filter="blur(2px)"/>
            </svg>"#,
            None,
            None,
        )
        .unwrap();
        let result = render_bounded(&drawing, (40.0, 30.0), [0, 0, 40, 30], 400, 40);
        assert!(result.unwrap_err().contains("SVG with filters at 40x30"));
    }

    #[test]
    #[ignore = "allocates a 256 MiB output and GPU staging resources"]
    fn renders_the_full_8192_edge_for_clipboard_export() {
        let drawing = Drawing::parse(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="8192" height="8192">
              <rect x="8190" y="8190" width="2" height="2" fill="red"/>
            </svg>"#,
            None,
            None,
        )
        .unwrap();
        let pixels = drawing.try_render(8192, 8192).unwrap();
        assert_eq!((pixels.width, pixels.height), (8192, 8192));
        assert_eq!(pixels.rgba.len(), 256 << 20);
        assert_eq!(&pixels.rgba[..4], &[0; 4]);
        assert_eq!(&pixels.rgba[pixels.rgba.len() - 4..], &[255, 0, 0, 255]);
    }
}
