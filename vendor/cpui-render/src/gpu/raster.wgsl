// Packed straight ARGB colors and half-open physical coordinates.
override STAGED: bool = true;

struct Draw {
    area: vec4<i32>,
    // Intersection of the primitive area and its clip, computed when recording the upload.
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
    tiles_y: u32,
    tiles_x: u32,
    base: u32,
    options: vec4<u32>,
    region: vec4<u32>,
}

@group(0) @binding(0) var<storage, read_write> pixels: array<u32>;
@group(0) @binding(1) var<storage, read> draws: array<Draw>;
@group(0) @binding(2) var<storage, read> data: array<u32>;
@group(0) @binding(3) var<storage, read> bins: array<u32>;
@group(0) @binding(4) var<uniform> frame: Frame;
@group(0) @binding(5) var<storage, read> captures: array<u32>;
@group(0) @binding(6) var<storage, read> atlas: array<u32>;
@group(0) @binding(7) var<storage, read> wallpaper_pixels: array<u32>;
@group(0) @binding(8) var<storage, read_write> atlas_write: array<u32>;
@group(0) @binding(7) var<storage, read> glyph_jobs: array<GlyphJob>;

// Each invocation owns one column and one residue modulo the scroll distance.
// Traverse in memmove order so no other invocation reads a pixel we overwrite.
@compute @workgroup_size(64)
fn scroll_rows(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= frame.region.z { return; }
    let step = frame.options.x;
    let down = frame.options.y != 0u;
    for (var row = gid.y; row < frame.region.w; row += step) {
        let y = frame.region.y + select(row, frame.region.w - 1u - row, down);
        let pos = y * frame.width + frame.region.x + gid.x;
        let offset = step * frame.width;
        pixels[pos] = pixels[select(pos + offset, pos - offset, down)];
    }
}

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
    let resample = draw.operation.w != 0u;
    let scale = select(draw.settings.y, 1.0, resample);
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

    let offset = draw.operation.z + draw.operation.x;
    let stride = select(size.x, u32(draw.settings.y), resample);
    let source_size = select(size, vec2<u32>(draw.operation.w, u32(draw.settings.w)), resample);
    if all(source_size == size) && abs(scale - 1.0) < 0.0001 {
        let value = layer_pixel(offset, stride, at);
        if opacity == 256u { return value; }
        return layer_lerp(color, value, opacity);
    }
    let edge = source_size - 1u;
    let coord = select(center + (pixel - center) / scale, pixel * vec2<f32>(source_size) / vec2<f32>(size), resample);
    let sample_at = clamp(coord - 0.5, vec2<f32>(0.0), vec2<f32>(edge));
    let near = vec2<u32>(sample_at);
    let far = min(near + 1u, edge);
    let weight = vec2<u32>((sample_at - vec2<f32>(near)) * 256.0);
    let left = layer_lerp(layer_pixel(offset, stride, near),
        layer_pixel(offset, stride, vec2<u32>(near.x, far.y)), weight.y);
    let right = layer_lerp(layer_pixel(offset, stride, vec2<u32>(far.x, near.y)),
        layer_pixel(offset, stride, far), weight.y);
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

fn blur_backdrop(draw: Draw, p: vec2<i32>, color: vec4<u32>) -> vec4<u32> {
    let distance = rounded_distance(draw.area, draw.settings.x, vec2<f32>(p) + 0.5);
    let coverage = clamp(0.5 - distance, 0.0, 1.0) * draw.settings.z;
    if coverage <= 0.0 { return color; }
    let bounds = draw.operation.w;
    let origin = vec2<i32>(i32(data[bounds]), i32(data[bounds + 1u]));
    let size = vec2<i32>(i32(data[bounds + 2u]), i32(data[bounds + 3u])) - origin;
    // Stratify samples inside the disk. Staggering both axes keeps fine text
    // from reappearing as a regular grid when the device scale increases.
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    for (var y = 0; y < 8; y++) {
        for (var x = 0; x < 8; x++) {
            let cell = vec2<i32>((3 * y + 1) % 8, (5 * x + 2) % 8);
            let jitter = (vec2<f32>(cell) + 0.5) / 8.0;
            let uv = (vec2<f32>(f32(x), f32(y)) + jitter) * 0.25 - 1.0;
            let falloff = max(0.0, 1.0 - dot(uv, uv));
            let weight = falloff * falloff;
            let tap = p - origin + vec2<i32>(round(uv * draw.settings.y));
            let at = vec2<u32>(clamp(tap, vec2<i32>(0), size - 1));
            sum += vec4<f32>(layer_pixel(draw.operation.z, u32(size.x), at)) * weight;
            total += weight;
        }
    }
    return layer_lerp(color, vec4<u32>(round(sum / total)), u32(round(coverage * 256.0)));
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
    let pixel = wallpaper_pixels[y * data[base] + x];
    let opacity = bitcast<f32>(data[base + 3u]);
    // Match the old fixed-point image preparation and preserve full source alpha.
    let weight = u32(opacity * 256.0) * (pixel >> 24u) / 255u;
    let channels = (vec3<u32>(pixel) >> vec3<u32>(0u, 8u, 16u)) & vec3<u32>(255u);
    let image = channels * weight / 256u;
    let color = draw.operation.w;
    let surface = clamp(bitcast<vec3<f32>>(vec3<u32>(data[color], data[color + 1u], data[color + 2u])),
        vec3<f32>(0.0), vec3<f32>(1.0)) * (1.0 - opacity) * 255.0;
    // Fraction comparison implements positive round-half-up without losing a bit to +0.5.
    let tint = vec3<u32>(floor(surface))
        + select(vec3<u32>(0u), vec3<u32>(1u), fract(surface) >= vec3<f32>(0.5));
    let out_color = image + tint;
    return 0xff000000u | (out_color.x << 16u) | (out_color.y << 8u) | out_color.z;
}

// Native glyph contours and round caps of adjoining icon strokes can overlap.
// Remove the excess winding so each covered part of the pixel counts once.
fn overlap_area(base: u32, count: u32, pixel: vec2<f32>) -> f32 {
    var excess = 0.0;
    for (var row = 0u; row < 8u; row++) {
        let y = pixel.y + (f32(row) + 0.5) / 8.0;
        var winding = 0i;
        var hits: array<vec2<f32>, 12>;
        var length = 0u;
        for (var i = 0u; i < count; i++) {
            let edge = base + i * 4u;
            let a = bitcast<vec2<f32>>(vec2<u32>(data[edge], data[edge + 1u]));
            let b = bitcast<vec2<f32>>(vec2<u32>(data[edge + 2u], data[edge + 3u]));
            if y < min(a.y, b.y) || y >= max(a.y, b.y) { continue; }
            let x = a.x + (y - a.y) * (b.x - a.x) / (b.y - a.y) - pixel.x;
            let direction = select(-1i, 1i, b.y > a.y);
            if x <= 0.0 {
                winding += direction;
            } else if x < 1.0 {
                // Extremely dense crossings retain the analytic coverage.
                if length == 12u { return 0.0; }
                var j = length;
                while j > 0u {
                    if hits[j - 1u].x <= x { break; }
                    hits[j] = hits[j - 1u];
                    j--;
                }
                hits[j] = vec2<f32>(x, f32(direction));
                length++;
            }
        }
        var left = 0.0;
        for (var i = 0u; i < length; i++) {
            let hit = hits[i];
            excess += f32(max(abs(winding) - 1, 0)) * (hit.x - left);
            winding += i32(hit.y);
            left = hit.x;
        }
        excess += f32(max(abs(winding) - 1, 0)) * (1.0 - left);
    }
    return excess / 8.0;
}

// Integral of clamp(x(y), 0, 1) across the part of each directed edge
// in the sample row. Summed edge areas give signed coverage of the pixel.
fn sample_outline(draw: Draw, pixel: vec2<f32>, size: vec2<f32>) -> u32 {
    var coverage = 0.0;
    var widened = 0.0;
    let union_strokes = (draw.operation.y == 1u && draw.settings.x == 2.0)
        || (draw.operation.y == 5u && (u32(draw.settings.y) & 256u) != 0u);
    var winding_min = 0i;
    var winding_max = 0i;
    let glyph = draw.operation.y == 5u;
    let base = draw.operation.z + select(0u, 1u, glyph);
    var fill_edges = draw.operation.w;
    if glyph {
        fill_edges = data[draw.operation.z];
    }
    for (var i = 0u; i < draw.operation.w; i++) {
        let edge = base + i * 4u;
        let a = (bitcast<vec2<f32>>(vec2<u32>(data[edge], data[edge + 1u])) - pixel) / size;
        let b = (bitcast<vec2<f32>>(vec2<u32>(data[edge + 2u], data[edge + 3u])) - pixel) / size;
        let area = directed_edge_area(a, b);
        if union_strokes && i < fill_edges {
            // A full edge contributes its sign everywhere in the pixel. A partial
            // edge contributes either its sign or zero. Most pixels need no union pass.
            winding_min += i32(floor(area));
            winding_max += i32(ceil(area));
        }
        if i < fill_edges {
            coverage += area;
        } else {
            widened += area;
        }
    }
    var fill_area = abs(coverage);
    let correct_overlap = winding_min < -1i || winding_max > 1i;
    if correct_overlap && fill_area > 0.0 {
        fill_area = max(0.0, fill_area - overlap_area(base, fill_edges, pixel));
    }
    var area = max(fill_area, abs(widened));
    if draw.operation.y == 1u && draw.settings.x == 1.0 {
        area = 1.0 - abs(1.0 - (area - 2.0 * floor(area * 0.5)));
    }
    return u32(min(255.0, floor(min(area, 1.0) * 256.0)));
}

fn outline(draw: Draw, pixel: vec2<f32>) -> u32 {
    return sample_outline(draw, pixel, vec2<f32>(1.0));
}

// The last 64 words of a binding containing outlines hold four gamma samples each.
fn glyph_alpha(coverage: u32) -> u32 {
    let word = data[arrayLength(&data) - 64u + (coverage >> 2u)];
    return (word >> ((coverage & 3u) * 8u)) & 255u;
}

fn glyph_coverage(draw: Draw, pixel: vec2<f32>) -> vec3<u32> {
    let local = pixel - draw.settings.zw + vec2<f32>(0.0, draw.settings.x);
    let mode = u32(draw.settings.y) & 255u;
    if mode < 2u {
        var covered = outline(draw, local);
        if mode == 1u {
            covered = select(0u, 255u, covered >= 128u);
        }
        let alpha = glyph_alpha(covered);
        let power = (u32(draw.settings.y) >> 9u) & 255u;
        if power != 0u && alpha > 0u && alpha < 255u {
            // Fit the softer outer and denser inner edges separately. The curve
            // fixes both endpoints and its strength stays zero on the 1x grid.
            let contrast = u32(draw.settings.y) >> 17u;
            let pivot = 0.75 - f32(contrast >> 4u) * 0.0625;
            let strength = f32(contrast & 15u) / 30.0;
            let x = pow(f32(alpha) / 255.0, f32(power) / 255.0);
            let ink = x + strength * x * (1.0 - x) * (x - pivot);
            return vec3<u32>(u32(round(255.0 * ink)));
        }
        return vec3<u32>(alpha);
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
        result[channel] = glyph_alpha((filtered + 128u) >> 8u);
    }
    return result;
}

fn unpack_image(rgba8: u32) -> u32 {
    return (rgba8 & 0xff00ff00u) | ((rgba8 & 0xffu) << 16u) | ((rgba8 >> 16u) & 0xffu);
}

fn image_texel(draw: Draw, size: vec2<u32>, p: vec2<i32>) -> u32 {
    let at = vec2<u32>(clamp(p, vec2<i32>(0), vec2<i32>(size) - 1));
    return unpack_image(data[draw.operation.z + at.y * size.x + at.x]);
}

fn pack_rgba(value: vec4<u32>) -> u32 {
    return (value.w << 24u) | (value.x << 16u) | (value.y << 8u) | value.z;
}

fn premultiply(argb: u32) -> vec4<f32> {
    let value = vec4<f32>(rgba(argb));
    return vec4<f32>(value.xyz * (value.w / 255.0), value.w);
}

fn bilinear_image(draw: Draw, size: vec2<u32>, uv: vec2<u32>, dst: vec2<u32>) -> u32 {
    let position = (vec2<f32>(uv) + 0.5) * (vec2<f32>(size) / vec2<f32>(dst)) - 0.5;
    let at = vec2<i32>(floor(position));
    let frac = fract(position);
    let tl = premultiply(image_texel(draw, size, at));
    let tr = premultiply(image_texel(draw, size, at + vec2<i32>(1, 0)));
    let bl = premultiply(image_texel(draw, size, at + vec2<i32>(0, 1)));
    let br = premultiply(image_texel(draw, size, at + vec2<i32>(1, 1)));
    let top = tl + (tr - tl) * frac.x;
    let bottom = bl + (br - bl) * frac.x;
    let value = top + (bottom - top) * frac.y;
    let color = select(vec3<f32>(0.0), value.xyz * (255.0 / value.w), value.w > 0.0);
    return pack_rgba(vec4<u32>(clamp(floor(vec4<f32>(color, value.w) + 0.5), vec4<f32>(0.0), vec4<f32>(255.0))));
}

// The quotient is at most 255. The float estimate is corrected by comparing the exact
// split-integer product so that very large image reductions retain integer rounding.
fn product64(value: vec2<u32>, factor: u32) -> vec2<u32> {
    let low = (value.x & 65535u) * factor;
    let high = (value.x >> 16u) * factor + (low >> 16u);
    return vec2<u32>((low & 65535u) | (high << 16u), value.y * factor + (high >> 16u));
}

fn less64(left: vec2<u32>, right: vec2<u32>) -> bool {
    return left.y < right.y || (left.y == right.y && left.x < right.x);
}

fn divide64(numerator: vec2<u32>, denominator: vec2<u32>) -> u32 {
    if all(denominator == vec2<u32>(0u)) {
        return 0u;
    }
    let n = f32(numerator.x) + f32(numerator.y) * 4294967296.0;
    let d = f32(denominator.x) + f32(denominator.y) * 4294967296.0;
    var quotient = min(u32(n / d), 255u);
    if quotient > 0u && less64(numerator, product64(denominator, quotient)) {
        quotient -= 1u;
    } else if quotient < 255u && !less64(numerator, product64(denominator, quotient + 1u)) {
        quotient += 1u;
    }
    return quotient;
}

fn area_image(draw: Draw, size: vec2<u32>, uv: vec2<u32>, dst: vec2<u32>) -> u32 {
    let start = uv * size / dst;
    let limit = min(max((uv + 1u) * size / dst, start + 1u), size);
    var lo = vec4<u32>(0u);
    var hi = vec4<u32>(0u);
    for (var y = start.y; y < limit.y; y++) {
        for (var x = start.x; x < limit.x; x++) {
            let sample_color = rgba(unpack_image(data[draw.operation.z + y * size.x + x]));
            let next = lo + vec4<u32>(sample_color.xyz * sample_color.w, sample_color.w);
            hi += select(vec4<u32>(0u), vec4<u32>(1u), next < lo);
            lo = next;
        }
    }
    let alpha = vec2<u32>(lo.w, hi.w);
    let count = (limit.x - start.x) * (limit.y - start.y);
    return pack_rgba(vec4<u32>(
        divide64(vec2<u32>(lo.x, hi.x), alpha),
        divide64(vec2<u32>(lo.y, hi.y), alpha),
        divide64(vec2<u32>(lo.z, hi.z), alpha),
        divide64(alpha, vec2<u32>(count, 0u)),
    ));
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
    atlas_write[pixel] = coverage.x | (coverage.y << 8u) | (coverage.z << 16u);
}

fn tile_index(position: vec2<u32>) -> u32 {
    let tile_at = position / vec2<u32>(16u) - frame.region.xy / vec2<u32>(16u);
    return tile_at.y * frame.tiles_x + tile_at.x;
}

fn gradient_color(draw: Draw, position: vec2<f32>) -> u32 {
    let direction = draw.settings.yz;
    let size = vec2<f32>(draw.area.zw - draw.area.xy);
    let delta = position - vec2<f32>(draw.area.xy) - size * 0.5;
    let t = clamp(0.5 + dot(delta, direction) / dot(size, abs(direction)), 0.0, 1.0);
    var i = draw.operation.z;
    let last = i + (draw.operation.w - 1u) * 2u;
    while i < last && bitcast<f32>(data[i + 2u]) <= t {
        i += 2u;
    }
    let a = bitcast<f32>(data[i]);
    if i == last || t <= a {
        return data[i + 1u];
    }
    let b = bitcast<f32>(data[i + 2u]);
    let color = mix(premultiply(data[i + 1u]), premultiply(data[i + 3u]), (t - a) / (b - a));
    let straight = color.xyz * (255.0 / max(color.w, 0.00001));
    return pack_rgba(vec4<u32>(round(vec4<f32>(straight, color.w))));
}

fn tile_color(tile: u32) -> u32 {
    return bins[frame.tiles_x * frame.tiles_y + 1u + tile];
}

fn shade(position: vec2<u32>, tile: u32, base: u32) -> vec4<u32> {
    let p = vec2<i32>(position);
    var color = rgba(base);
    for (var k = bins[tile]; k < bins[tile + 1u]; k++) {
        let draw = draws[bins[k]];
        if !contains(draw.clip, p) {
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
                coverage = argb;
                let radius = draw.settings.z;
                if radius > 0.5 {
                    let distance = rounded_distance(draw.area, radius, vec2<f32>(p) + 0.5);
                    let mask = u32(clamp(0.5 - distance, 0.0, 1.0) * 255.0);
                    coverage = (coverage * mask + 127u) / 255u;
                }
                switch u32(draw.settings.y) {
                    case 1u: { argb = bilinear_image(draw, source_size, uv, destination_size); }
                    case 2u: { argb = area_image(draw, source_size, uv, destination_size); }
                    default: {
                        let source = uv * source_size / destination_size;
                        argb = unpack_image(data[draw.operation.z + source.y * source_size.x + source.x]);
                    }
                }
                if STAGED && frame.options.z != 0u {
                    return rgba(argb);
                }
            }
            case 3u: {
                coverage = 255u - rounded(draw, vec2<f32>(p) + 0.5);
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
                if STAGED {
                    let at = vec2<u32>(p - draw.area.xy);
                    let width = u32(draw.area.z - draw.area.x);
                    color = layer_lerp(layer_pixel(draw.operation.z, width, at),
                        vec4<u32>(rgb(argb), 255u), (argb >> 24u) * 256u / 255u);
                }
                continue;
            }
            case 10u: {
                color = blend_layer(draw, vec2<u32>(p - draw.area.xy), color);
                continue;
            }
            case 12u: {
                if STAGED {
                    let distance = rounded_distance(draw.area, draw.settings.x, vec2<f32>(p) + 0.5);
                    let coverage = u32(clamp(0.5 - distance, 0.0, 1.0) * 255.0);
                    if coverage < 255u {
                        let at = vec2<u32>(p - vec2<i32>(draw.settings.yz));
                        let behind = layer_pixel(draw.operation.z, draw.operation.w, at);
                        color = (color * coverage + behind * (255u - coverage) + 127u) / 255u;
                    }
                }
                continue;
            }
            case 13u: {
                argb = wallpaper_color(draw, p);
                coverage = rounded(draw, vec2<f32>(p) + 0.5);
            }
            case 15u: {
                let pos = vec2<f32>(p) + 0.5;
                argb = gradient_color(draw, pos);
                let distance = rounded_distance(draw.area, draw.settings.x, pos);
                coverage = u32(clamp(0.5 - distance, 0.0, 1.0) * 255.0);
            }
            case 14u: {
                argb = wallpaper_color(draw, p);
                coverage = 255u - rounded(draw, vec2<f32>(p) + 0.5);
            }
            case 17u: {
                let d = rounded_distance(draw.area, draw.settings.x, vec2<f32>(p) + 0.5);
                let outer = clamp(0.5 - d, 0.0, 1.0);
                let inner = clamp(0.5 - d - draw.settings.y, 0.0, 1.0);
                coverage = u32((outer - inner) * 255.0);
            }
            case 16u: {
                if STAGED { color = blur_backdrop(draw, p, color); }
                continue;
            }
            default: {}
        }
        let channel_coverage = select(vec3<u32>(coverage), text_coverage, (draw.operation.y == 5u || draw.operation.y == 6u));
        let effective_coverage = vec4<u32>(channel_coverage, channel_coverage.x);
        let alpha = ((argb >> 24u) * effective_coverage + vec4<u32>(127u)) / 255u;
        color = (vec4<u32>(rgb(argb), 255u) * alpha
            + color * (vec4<u32>(255u) - alpha) + vec4<u32>(127u)) / 255u;
    }
    return color;
}

@compute @workgroup_size(8, 8)
fn raster(@builtin(global_invocation_id) gid: vec3<u32>) {
    if any(gid.xy >= frame.region.zw) {
        return;
    }
    let position = gid.xy + frame.region.xy;
    let index = position.y * frame.width + position.x;
    let tile = tile_index(position);
    var base = tile_color(tile);
    if base == 0u {
        base = frame.base;
        if frame.options.y != 0u {
            base = pixels[index];
        }
    }
    pixels[index] = pack_rgba(shade(position, tile, base));
}

@vertex
fn direct_vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corners = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    return vec4(corners[index], 0.0, 1.0);
}

@fragment
fn direct_fragment(@builtin(position) fragment: vec4<f32>) -> @location(0) vec4<f32> {
    let position = vec2<u32>(fragment.xy);
    let tile = tile_index(position);
    let tile_base = tile_color(tile);
    let backdrop = select(frame.base, tile_base, tile_base != 0u);
    return vec4<f32>(shade(position, tile, backdrop)) / 255.0;
}
