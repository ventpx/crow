#include <metal_stdlib>
using namespace metal;

struct Glyph {
    int4 bounds;
    int4 clip;
    // ARGB tint (or color glyph opacity), mask offset, channel count, reserved.
    uint4 payload;
};

kernel void blend_glyph_masks(
    device uint *pixels [[buffer(0)]],
    const device Glyph *glyphs [[buffer(1)]],
    const device uchar *masks [[buffer(2)]],
    const device uint *offsets [[buffer(3)]],
    const device uint *indices [[buffer(4)]],
    constant uint4 &frame [[buffer(5)]],
    uint2 position [[thread_position_in_grid]]
) {
    if (any(position >= frame.xy)) {
        return;
    }

    const uint pixel = position.y * frame.x + position.x;
    const uint initial = pixels[pixel];
    const int2 point = int2(position);
    const uint tile = (position.y / 16u) * frame.z + position.x / 16u;
    const uint3 shifts = uint3(16, 8, 0);
    uint3 result = (uint3(initial) >> shifts) & 255u;
    uint alpha_byte = initial & 0xff000000u;
    for (uint i = offsets[tile]; i < offsets[tile + 1u]; ++i) {
        const Glyph glyph = glyphs[indices[i]];
        if (any(point < glyph.clip.xy) || any(point >= glyph.clip.zw)) {
            continue;
        }

        const uint2 offset = uint2(point - glyph.bounds.xy);
        const uint width = uint(glyph.bounds.z - glyph.bounds.x);
        const uint channels = glyph.payload.z;
        const uint mask = glyph.payload.y + (offset.y * width + offset.x) * channels;
        const uint argb = glyph.payload.x;
        uint3 source;
        uint3 coverage;
        uint opacity;
        if (channels == 4u) {
            source = uint3(masks[mask], masks[mask + 1u], masks[mask + 2u]);
            opacity = uint(masks[mask + 3u]);
            coverage = uint3(argb);
        } else {
            source = (uint3(argb) >> shifts) & 255u;
            opacity = argb >> 24u;
            coverage = channels == 1u
                ? uint3(masks[mask])
                : uint3(masks[mask], masks[mask + 1u], masks[mask + 2u]);
        }

        // CPUI's opaque canvas rounds effective opacity and every output channel separately.
        const uint3 alpha = (coverage * opacity + 127u) / 255u;
        if (opacity == 0u || (channels == 4u && argb == 0u)
            || (channels == 3u && all(alpha == 0u))) {
            continue;
        }
        result = (source * alpha + result * (255u - alpha) + 127u) / 255u;
        alpha_byte = 0xff000000u;
    }
    pixels[pixel] = alpha_byte | (result.x << 16u) | (result.y << 8u) | result.z;
}
