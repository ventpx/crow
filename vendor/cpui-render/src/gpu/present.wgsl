@group(0) @binding(0) var<storage, read> pixels: array<u32>;
@group(0) @binding(1) var<uniform> dimensions: vec4<u32>;

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corners = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    return vec4(corners[index], 0.0, 1.0);
}

@fragment
fn fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<u32>(position.xy);
    let argb = pixels[p.y * dimensions.x + p.x];
    let channels = (vec4<u32>(argb) >> vec4<u32>(16u, 8u, 0u, 24u)) & vec4<u32>(255u);
    return vec4<f32>(channels) / 255.0;
}
