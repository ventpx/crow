// Packed straight ARGB colors and half-open physical coordinates.
struct Draw {
    area: vec4<i32>,
    clip: vec4<i32>,
    // color or image opacity, operation, data offset, edge count or image width.
    operation: vec4<u32>,
    settings: vec4<f32>,
}

struct GlyphJob {
    draw: Draw,
    destination: vec4<u32>,
}

struct Frame {
    width: u32,
    height: u32,
    tiles_x: u32,
    base: u32,
    options: vec4<u32>,
}

@group(0) @binding(0) var<storage, read_write> pixels: array<u32>;
@group(0) @binding(1) var<storage, read> draws: array<Draw>;
@group(0) @binding(2) var<storage, read> data: array<u32>;
@group(0) @binding(3) var<storage, read> bins: array<u32>;
@group(0) @binding(4) var<uniform> frame: Frame;
@group(0) @binding(5) var<storage, read> captures: array<u32>;
@group(0) @binding(6) var<storage, read_write> atlas: array<u32>;
@group(0) @binding(7) var<storage, read> glyph_jobs: array<GlyphJob>;

fn contains(rect: vec4<i32>, p: vec2<i32>) -> bool {
    return all(p >= rect.xy) && all(p < rect.zw);
}

fn rgb(argb: u32) -> vec3<u32> {
    return (vec3<u32>(argb) >> vec3<u32>(16u, 8u, 0u)) & vec3<u32>(255u);
}

fn rgba(argb: u32) -> vec4<u32> {
    return vec4<u32>(rgb(argb), argb >> 24u);
}

// Capture interpolation is in 1/256 units with truncation after each axis.
fn layer_lerp(a: vec4<u32>, b: vec4<u32>, weight: u32) -> vec4<u32> {
    return (a * (256u - weight) + b * weight) / 256u;
}

fn layer_pixel(offset: u32, width: u32, at: vec2<u32>) -> vec4<u32> {
    let pixel = rgba(captures[offset + at.y * width + at.x]);
    return vec4<u32>(pixel.xyz, select(255u, pixel.w, frame.options.x != 0u));
}

fn blend_layer(draw: Draw, at: vec2<u32>, color: vec4<u32>) -> vec4<u32> {
    let size = vec2<u32>(draw.area.zw - draw.area.xy);
    let center = vec2<f32>(size) * 0.5;
    let scale = draw.settings.y;
    let extent = center * scale;
    let radius = draw.settings.z * scale;
    let pixel = vec2<f32>(at) + 0.5;
    let relative = abs(pixel - center);
    if any(relative > extent + 1.0) {
        return color;
    }

    var coverage = 1.0;
    var middle = 0.0;
    if relative.y < extent.y - 1.0 {
        middle = extent.x - 1.0;
        if relative.y >= extent.y - radius - 1.0 {
            middle -= radius;
        }
    }
    if relative.x >= middle {
        let q = relative - (extent - radius);
        let d = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
        coverage = clamp(0.5 - d, 0.0, 1.0);
    }
    let opacity = u32(floor(draw.settings.x * coverage * 256.0 + 0.5));
    if opacity == 0u {
        return color;
    }

    let offset = draw.operation.z;
    if abs(scale - 1.0) < 0.0001 {
        return layer_lerp(color, layer_pixel(offset, size.x, at), opacity);
    }
    let edge = size - 1u;
    let sample_at = clamp(center + (pixel - center) / scale - 0.5,
        vec2<f32>(0.0), vec2<f32>(edge));
    let near = vec2<u32>(sample_at);
    let far = min(near + 1u, edge);
    let weight = vec2<u32>((sample_at - vec2<f32>(near)) * 256.0);
    let left = layer_lerp(layer_pixel(offset, size.x, near),
        layer_pixel(offset, size.x, vec2<u32>(near.x, far.y)), weight.y);
    let right = layer_lerp(layer_pixel(offset, size.x, vec2<u32>(far.x, near.y)),
        layer_pixel(offset, size.x, far), weight.y);
    return layer_lerp(color, layer_lerp(left, right, weight.x), opacity);
}

fn rounded_distance(area: vec4<i32>, radius: f32, position: vec2<f32>) -> f32 {
    let half_size = vec2<f32>(area.zw - area.xy) * 0.5;
    let delta = position - vec2<f32>(area.xy) - half_size;
    let d = abs(delta) - half_size + vec2<f32>(radius);
    return length(max(d, vec2<f32>(0.0))) + min(max(d.x, d.y), 0.0) - radius;
}

fn rounded(draw: Draw, position: vec2<f32>) -> u32 {
    let radii = draw.settings;
    if max(max(radii.x, radii.y), max(radii.z, radii.w)) <= 0.5 {
        return 255u;
    }
    let half_size = vec2<f32>(draw.area.zw - draw.area.xy) * 0.5;
    let delta = position - vec2<f32>(draw.area.xy) - half_size;
    let radius = select(
        select(radii.z, radii.w, delta.x < 0.0),
        select(radii.y, radii.x, delta.x < 0.0),
        delta.y < 0.0,
    );
    let distance = rounded_distance(draw.area, radius, position);
    return u32(clamp(0.5 - distance, 0.0, 1.0) * 255.0);
}

fn wallpaper_color(draw: Draw, p: vec2<i32>) -> u32 {
    let base = draw.operation.z;
    let span = bitcast<vec4<i32>>(vec4<u32>(data[base + 4u], data[base + 5u],
        data[base + 6u], data[base + 7u]));
    if !contains(span, p) {
        return draw.operation.x;
    }
    let x = data[data[base + 1u] + u32(p.x)];
    let y = data[data[base + 2u] + u32(p.y)];
    let pixel = data[data[base + 3u] + y * data[base] + x];
    return draw.operation.w + pixel;
}

// Integral of clamp(x(y), 0, 1) across the part of each directed edge
// in the sample row. Summed edge areas give signed coverage of the pixel.
fn sample_outline(draw: Draw, pixel: vec2<f32>, size: vec2<f32>) -> u32 {
    var coverage = 0.0;
    for (var i = 0u; i < draw.operation.w; i++) {
        let edge = draw.operation.z + i * 4u;
        let a = (bitcast<vec2<f32>>(vec2<u32>(data[edge], data[edge + 1u])) - pixel) / size;
        let b = (bitcast<vec2<f32>>(vec2<u32>(data[edge + 2u], data[edge + 3u])) - pixel) / size;
        let y0 = clamp(a.y, 0.0, 1.0);
        let y1 = clamp(b.y, 0.0, 1.0);
        if y0 == y1 { continue; }
        let slope = (b.x - a.x) / (b.y - a.y);
        let x0 = a.x + (y0 - a.y) * slope;
        let x1 = a.x + (y1 - a.y) * slope;
        let lo = min(x0,x1);
        let hi = max(x0,x1);
        if hi <= 0.0 { continue; }
        var width = 1.0;
        if lo < 1.0 {
            let low = clamp(lo, 0.0, 1.0);
            let high = clamp(hi, 0.0, 1.0);
            if lo >= 0.0 && hi <= 1.0 {
                width = 0.5 * (lo + hi);
            } else {
                width = (0.5 * (high + low) * (high - low) + max(hi - 1.0, 0.0)) / (hi - lo);
            }
        }
        coverage += (y1 - y0) * width;
    }
    var area = abs(coverage);
    if draw.operation.y == 1u && draw.settings.x != 0.0 {
        area = 1.0 - abs(1.0 - (area - 2.0 * floor(area * 0.5)));
    }
    return u32(min(255.0, floor(min(area, 1.0) * 256.0)));
}

fn outline(draw: Draw, pixel: vec2<f32>) -> u32 {
    return sample_outline(draw, pixel, vec2<f32>(1.0));
}

fn glyph_coverage(draw: Draw, pixel: vec2<f32>) -> vec3<u32> {
    let local = pixel - draw.settings.zw;
    let gamma = u32(draw.settings.x);
    let mode = u32(draw.settings.y);
    if mode < 2u {
        var covered = outline(draw, local);
        if mode == 1u {
            covered = select(0u, 255u, covered >= 128u);
        }
        return vec3<u32>(data[gamma + covered]);
    }
    let order = (mode - 2u) % 4u;
    let filter_index = (mode - 2u) / 4u;
    let weights = array(
        array(8u, 77u, 86u, 77u, 8u),
        array(0u, 85u, 86u, 85u, 0u),
        array(0u, 0u, 256u, 0u, 0u),
    );
    let vertical = order >= 2u;
    let step = select(vec2<f32>(1.0 / 3.0, 0.0), vec2<f32>(0.0, 1.0 / 3.0), vertical);
    let size = select(vec2<f32>(1.0 / 3.0, 1.0), vec2<f32>(1.0, 1.0 / 3.0), vertical);
    var result: vec3<u32>;
    for (var channel = 0u; channel < 3u; channel++) {
        let stripe = select(channel, 2u - channel, (order & 1u) != 0u);
        var filtered = 0u;
        for (var tap = 0u; tap < 5u; tap++) {
            let weight = weights[filter_index][tap];
            if weight != 0u {
                let position = local + step * f32(i32(stripe + tap) - 2i);
                filtered += weight * sample_outline(draw, position, size);
            }
        }
        result[channel] = data[gamma + ((filtered + 128u) >> 8u)];
    }
    return result;
}

@compute @workgroup_size(8, 8)
fn cache_glyph(@builtin(global_invocation_id) gid: vec3<u32>) {
    let job = glyph_jobs[gid.z];
    let width = job.destination.y;
    let height = job.destination.z;
    if gid.x >= width || gid.y >= height {
        return;
    }
    let position = vec2<f32>(job.draw.area.xy) + vec2<f32>(gid.xy);
    let coverage = glyph_coverage(job.draw, position);
    let pixel = job.destination.x + gid.y * width + gid.x;
    atlas[pixel] = coverage.x | (coverage.y << 8u) | (coverage.z << 16u);
}

@compute @workgroup_size(8, 8)
fn raster(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= frame.width || gid.y >= frame.height {
        return;
    }
    let p = vec2<i32>(gid.xy);
    let tile = (gid.y / 16u) * frame.tiles_x + gid.x / 16u;
    let index = gid.y * frame.width + gid.x;
    var color = rgba(frame.base);
    if frame.options.y != 0u {
        color = rgba(pixels[index]);
    }
    for (var k = bins[tile]; k < bins[tile + 1u]; k++) {
        let draw = draws[bins[k]];
        if !contains(draw.area, p) || !contains(draw.clip, p) {
            continue;
        }
        var argb = draw.operation.x;
        var coverage = 255u;
        var text_coverage = vec3<u32>(255u);
        switch draw.operation.y {
            case 0u: {
                coverage = rounded(draw, vec2<f32>(p) + 0.5);
            }
            case 1u: {
                coverage = outline(draw, vec2<f32>(p));
            }
            case 2u: {
                let source_size = vec2<u32>(draw.operation.w, u32(draw.settings.x));
                let uv = vec2<u32>(p - draw.area.xy);
                let destination_size = vec2<u32>(draw.area.zw - draw.area.xy);
                let source = uv * source_size / destination_size;
                coverage = argb;
                argb = data[draw.operation.z + source.y * source_size.x + source.x];
            }
            case 3u: {
                let d = rounded_distance(draw.area, draw.settings.x, vec2<f32>(p) + 0.5);
                coverage = u32(clamp(0.5 + d, 0.0, 1.0) * 255.0);
            }
            case 4u: {
                let offset = draw.operation.z;
                let shape = bitcast<vec4<i32>>(vec4<u32>(data[offset], data[offset + 1u], data[offset + 2u], data[offset + 3u]));
                let d = rounded_distance(shape, draw.settings.x, vec2<f32>(p) + 0.5);
                let t = clamp((d / draw.settings.y + 1.0) * 0.5, 0.0, 1.0);
                let alpha = u32(f32(argb >> 24u) * (1.0 - t * t * (3.0 - 2.0 * t)));
                argb = (argb & 0x00ffffffu) | alpha << 24u;
            }
            case 5u: {
                text_coverage = glyph_coverage(draw, vec2<f32>(p));
            }
            case 6u: {
                let at = vec2<u32>(p - draw.area.xy);
                let width = u32(draw.area.z - draw.area.x);
                let coverage = atlas[draw.operation.z + at.y * width + at.x];
                text_coverage = (vec3<u32>(coverage) >> vec3<u32>(0u, 8u, 16u)) & vec3<u32>(255u);
            }
            case 8u: {
                let cell = vec2<u32>(p - draw.area.xy) / draw.operation.w;
                argb = select(argb, draw.operation.z, ((cell.x + cell.y) & 1u) != 0u);
            }
            case 9u: {
                let at = vec2<u32>(p - draw.area.xy);
                let width = u32(draw.area.z - draw.area.x);
                color = layer_lerp(layer_pixel(draw.operation.z, width, at),
                    vec4<u32>(rgb(argb), 255u), (argb >> 24u) * 256u / 255u);
                continue;
            }
            case 10u: {
                color = blend_layer(draw, vec2<u32>(p - draw.area.xy), color);
                continue;
            }
            case 12u: {
                let distance = rounded_distance(draw.area, draw.settings.x, vec2<f32>(p) + 0.5);
                let coverage = u32(clamp(0.5 - distance, 0.0, 1.0) * 255.0);
                if coverage < 255u {
                    let at = vec2<u32>(p - vec2<i32>(draw.settings.yz));
                    let behind = layer_pixel(draw.operation.z, draw.operation.w, at);
                    color = (color * coverage + behind * (255u - coverage) + 127u) / 255u;
                }
                continue;
            }
            case 13u: {
                argb = wallpaper_color(draw, p);
                coverage = rounded(draw, vec2<f32>(p) + 0.5);
            }
            case 14u: {
                argb = wallpaper_color(draw, p);
                let distance = rounded_distance(draw.area, draw.settings.x, vec2<f32>(p) + 0.5);
                coverage = u32(clamp(0.5 + distance, 0.0, 1.0) * 255.0);
            }
            default: {}
        }
        let channel_coverage = select(vec3<u32>(coverage), text_coverage, (draw.operation.y == 5u || draw.operation.y == 6u));
        let effective_coverage = vec4<u32>(channel_coverage, channel_coverage.x);
        let alpha = ((argb >> 24u) * effective_coverage + vec4<u32>(127u)) / 255u;
        color = (vec4<u32>(rgb(argb), 255u) * alpha
            + color * (vec4<u32>(255u) - alpha) + vec4<u32>(127u)) / 255u;
    }
    pixels[index] =
        (color.w << 24u) | (color.x << 16u) | (color.y << 8u) | color.z;
}
