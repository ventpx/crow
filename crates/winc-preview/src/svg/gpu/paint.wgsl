@group(0) @binding(0) var<storage, read_write> pixels: array<u32>;
@group(0) @binding(1) var<storage, read> cfg: array<u32>;
@group(0) @binding(2) var<storage, read> input_a: array<u32>;
@group(0) @binding(3) var<storage, read> input_b: array<u32>;

fn unpack(pixel: u32) -> vec4<u32> {
    return (vec4<u32>(pixel) >> vec4<u32>(0u, 8u, 16u, 24u)) & vec4<u32>(255u);
}

fn pack(pixel: vec4<u32>) -> u32 {
    return pixel.x | (pixel.y << 8u) | (pixel.z << 16u) | (pixel.w << 24u);
}

fn scaled(pixel: vec4<u32>, amount: u32) -> vec4<u32> {
    return (pixel * amount + 127u) / 255u;
}

fn over(top: vec4<u32>, bottom: vec4<u32>, amount: u32) -> vec4<u32> {
    let t = scaled(top, amount);
    return min(vec4<u32>(255u), t + scaled(bottom, 255u - t.a));
}

fn affine(p: vec2<f32>) -> vec2<f32> {
    return p.x * vec2<f32>(bitcast<f32>(cfg[14]), bitcast<f32>(cfg[15]))
        + p.y * vec2<f32>(bitcast<f32>(cfg[16]), bitcast<f32>(cfg[17]))
        + vec2<f32>(bitcast<f32>(cfg[18]), bitcast<f32>(cfg[19]));
}

fn inside(p: vec2<f32>) -> bool {
    var net = 0i;
    for (var i = 0u; i < cfg[6]; i++) {
        let base = 4u * i;
        let start = bitcast<vec2<f32>>(vec2<u32>(input_a[base], input_a[base + 1u]));
        let to = bitcast<vec2<f32>>(vec2<u32>(input_a[base + 2u], input_a[base + 3u]));
        let rising = start.y <= p.y && to.y > p.y;
        let falling = to.y <= p.y && start.y > p.y;
        if rising || falling {
            let cross_x = start.x + (p.y - start.y) * (to.x - start.x) / (to.y - start.y);
            if cross_x > p.x {
                net += select(-1i, 1i, rising);
            }
        }
    }
    return select(net != 0i, (net & 1i) != 0i, cfg[7] != 0u);
}

fn coverage(p: vec2<f32>) -> u32 {
    var hits = 0u;
    for (var y = 0u; y < 4u; y++) {
        for (var x = 0u; x < 4u; x++) {
            hits += select(0u, 1u, inside(p + (vec2<f32>(f32(x), f32(y)) + 0.5) * 0.25));
        }
    }
    return (hits * 255u + 8u) / 16u;
}

fn radial(p: vec2<f32>, center: vec2<f32>, focal: vec2<f32>, radius: f32, inner: f32) -> f32 {
    let delta = center - focal;
    let relative = p - focal;
    let dr = radius - inner;
    let a = dot(delta, delta) - dr * dr;
    let b = dot(relative, delta) + inner * dr;
    let c = dot(relative, relative) - inner * inner;
    if abs(a) < 1e-6 {
        return select(c / (2.0 * b), 0.0, abs(b) < 1e-9);
    }
    let disc = b * b - a * c;
    if disc < 0.0 {
        return 0.0;
    }
    let root = sqrt(disc);
    let t = vec2<f32>(b + root, b - root) / a;
    let high = max(t.x, t.y);
    let low = min(t.x, t.y);
    if inner + high * dr >= 0.0 {
        return high;
    }
    return select(0.0, low, inner + low * dr >= 0.0);
}

fn gradient(p: vec2<f32>) -> vec4<u32> {
    let first = vec2<f32>(bitcast<f32>(cfg[20]), bitcast<f32>(cfg[21]));
    let second = vec2<f32>(bitcast<f32>(cfg[22]), bitcast<f32>(cfg[23]));
    var t: f32;
    if cfg[12] != 0u {
        t = radial(p, first, vec2<f32>(second.y, bitcast<f32>(cfg[24])),
            second.x, bitcast<f32>(cfg[25]));
    } else {
        let delta = second - first;
        let span = dot(delta, delta);
        t = select(dot(p - first, delta) / span, 1.0, span <= 0.0);
    }
    switch cfg[13] {
        case 1u: { t -= floor(t); }
        case 2u: {
            t -= 2.0 * floor(t / 2.0);
            t = min(t, 2.0 - t);
        }
        default: { t = clamp(t, 0.0, 1.0); }
    }
    return unpack(input_b[u32(floor(clamp(t, 0.0, 1.0) * 255.0 + 0.5))]);
}

fn image_texel(p: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    let at = vec2<u32>(clamp(p, vec2<i32>(0i), size - 1));
    let color = vec4<f32>(unpack(input_b[at.y * u32(size.x) + at.x]));
    return vec4<f32>(color.rgb * color.a / 255.0, color.a);
}

fn sample_color(p: vec2<f32>) -> vec4<u32> {
    let kind = cfg[8];
    if kind == 0u { return unpack(cfg[9]); }
    let uv = affine(p);
    if kind == 1u { return gradient(uv); }
    let size = vec2<i32>(i32(cfg[10]), i32(cfg[11]));
    if kind == 2u {
        let i = vec2<i32>(floor(uv));
        let at = vec2<u32>(((i % size) + size) % size);
        return unpack(input_b[at.y * u32(size.x) + at.x]);
    }
    if kind == 4u {
        return vec4<u32>(floor(image_texel(vec2<i32>(floor(uv)), size) + 0.5));
    }
    let pos = uv - 0.5;
    let at = vec2<i32>(floor(pos));
    let frac = fract(pos);
    let top = mix(image_texel(at, size), image_texel(at + vec2<i32>(1, 0), size), frac.x);
    let bottom = mix(image_texel(at + vec2<i32>(0, 1), size), image_texel(at + 1, size), frac.x);
    return vec4<u32>(floor(mix(top, bottom, frac.y) + 0.5));
}

fn hard_light(top: f32, bottom: f32) -> f32 {
    return select(1.0 - 2.0 * (1.0 - top) * (1.0 - bottom),
                  2.0 * top * bottom, top <= 0.5);
}

fn channel(top: f32, bottom: f32, mode: u32) -> f32 {
    switch mode {
        case 1u: { return top * bottom; }
        case 2u: { return top + bottom - top * bottom; }
        case 3u: { return hard_light(bottom, top); }
        case 4u: { return min(top, bottom); }
        case 5u: { return max(top, bottom); }
        case 6u: {
            if bottom == 0.0 { return 0.0; }
            if top >= 1.0 { return 1.0; }
            return min(1.0, bottom / (1.0 - top));
        }
        case 7u: {
            if bottom >= 1.0 { return 1.0; }
            if top <= 0.0 { return 0.0; }
            return 1.0 - min(1.0, (1.0 - bottom) / top);
        }
        case 8u: { return hard_light(top, bottom); }
        case 9u: {
            if top <= 0.5 { return bottom - (1.0 - 2.0 * top) * bottom * (1.0 - bottom); }
            let d = select(sqrt(bottom), ((16.0 * bottom - 12.0) * bottom + 4.0) * bottom, bottom <= 0.25);
            return bottom + (2.0 * top - 1.0) * (d - bottom);
        }
        case 10u: { return abs(top - bottom); }
        case 11u: { return top + bottom - 2.0 * top * bottom; }
        default: { return top; }
    }
}

fn blend(top: vec4<f32>, bottom: vec4<f32>, mode: u32) -> vec4<u32> {
    let a = top.a;
    let b = bottom.a;
    let t = select(vec3<f32>(0.0), top.rgb / a, a > 0.0);
    let s = select(vec3<f32>(0.0), bottom.rgb / b, b > 0.0);
    let c = vec3<f32>(channel(t.r, s.r, mode), channel(t.g, s.g, mode), channel(t.b, s.b, mode));
    let rgb = top.rgb * (1.0 - b) + bottom.rgb * (1.0 - a) + a * b * c;
    return vec4<u32>(floor(clamp(vec4<f32>(rgb, a + b - a * b), vec4<f32>(0.0), vec4<f32>(1.0)) * 255.0 + 0.5));
}

// Embedded image prefilter follows the original whole-source-pixel box spans.
fn prefilter(p: vec2<u32>) -> vec4<u32> {
    let source = vec2<u32>(cfg[6], cfg[7]);
    let destination = vec2<u32>(cfg[4], cfg[8]);
    let start = p * source / destination;
    let to = min(source, max(start + 1u, (p + 1u) * source / destination));
    var sum = vec4<f32>(0.0);
    for (var y = start.y; y < to.y; y++) {
        for (var x = start.x; x < to.x; x++) {
            let rgba = vec4<f32>(unpack(input_a[y * source.x + x]));
            sum += vec4<f32>(rgba.rgb * rgba.a, rgba.a);
        }
    }
    if sum.a == 0.0 { return vec4<u32>(0u); }
    let count = f32((to.x - start.x) * (to.y - start.y));
    return vec4<u32>(clamp(vec4<f32>(sum.rgb / sum.a, sum.a / count),
        vec4<f32>(0.0), vec4<f32>(255.0)));
}

@compute @workgroup_size(8, 8)
fn paint(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= cfg[2] || id.y >= cfg[3] { return; }
    let p = id.xy + vec2<u32>(cfg[0], cfg[1]);
    let at = p.y * cfg[4] + p.x;
    let raw = unpack(pixels[at]);
    var result = raw;
    switch cfg[5] {
        case 0u: {
            let amount = coverage(vec2<f32>(p));
            if amount != 0u {
                result = over(sample_color(vec2<f32>(p) + 0.5), raw, amount);
            }
        }
        case 1u: {
            let top = unpack(input_a[at]);
            if cfg[7] == 0u {
                result = over(top, raw, cfg[6]);
            } else {
                result = blend(vec4<f32>(top) * bitcast<f32>(cfg[8]) / 255.0,
                    vec4<f32>(raw) / 255.0, cfg[7]);
            }
        }
        case 2u: {
            result = scaled(raw, input_a[at] >> 24u);
        }
        case 3u: {
            let start = unpack(input_a[at]);
            let luma = u32(floor(dot(vec3<f32>(start.rgb), vec3<f32>(0.2125, 0.7154, 0.0721)) + 0.5));
            let amount = select(start.a, luma, cfg[6] != 0u);
            result = vec4<u32>(amount);
        }
        case 4u: {
            result = scaled(raw, cfg[6]);
        }
        case 7u: {
            if raw.a > 0u {
                result = vec4<u32>(min(vec3<u32>(255u), (raw.rgb * 255u + raw.a / 2u) / raw.a), raw.a);
            }
        }
        case 8u: { result = prefilter(p); }
        default: {}
    }
    pixels[at] = pack(result);
}
