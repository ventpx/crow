// Signed integral of clamp(x(y), 0, 1) through the unit pixel.
fn directed_edge_area(a: vec2<f32>, b: vec2<f32>) -> f32 {
    let y0 = clamp(a.y, 0.0, 1.0);
    let y1 = clamp(b.y, 0.0, 1.0);
    if y0 == y1 { return 0.0; }
    let slope = (b.x - a.x) / (b.y - a.y);
    let x0 = a.x + (y0 - a.y) * slope;
    let x1 = a.x + (y1 - a.y) * slope;
    let lo = min(x0, x1);
    let hi = max(x0, x1);
    if hi <= 0.0 { return 0.0; }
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
    return (y1 - y0) * width;
}
