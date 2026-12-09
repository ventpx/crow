//! Converts styled path geometry to closed edges for GPU winding.

use zeno::{Command, Point};

/// Converts fills (including outlines previously expanded by a stroker) to closed edges.
/// Coordinates are snapped to the 24.8 subpixel grid before upload. This also keeps an
/// icon invariant under translations by whole pixels.
pub fn path_edges(commands: impl IntoIterator<Item = Command>) -> Vec<[f32; 4]> {
    let mut result = Vec::new();
    let mut start = Point::ZERO;
    let mut at = start;
    let mut line = |a: Point, b: Point| {
        let grid = |p: Point| Point::new((p.x * 256.0).round(), (p.y * 256.0).round()) / 256.0;
        let (a, b) = (grid(a), grid(b));
        if a != b {
            result.push([a.x, a.y, b.x, b.y]);
        }
    };
    fn magnitude(p: Point) -> f32 {
        p.x.abs().max(p.y.abs())
    }
    for cmd in commands {
        match cmd {
            Command::MoveTo(p) => {
                line(at, start);
                start = p;
                at = p;
            }
            Command::LineTo(p) => {
                line(at, p);
                at = p;
            }
            Command::QuadTo(b, c) => {
                let a = at;
                let mut deviation = magnitude(a + c - b * 2.0);
                let mut count = 1;
                while deviation > 0.25 && count < 4096 {
                    count *= 2;
                    deviation *= 0.25;
                }
                for i in 1..=count {
                    let t = i as f32 / count as f32;
                    let u = 1.0 - t;
                    let p = a * (u * u) + b * (2.0 * u * t) + c * (t * t);
                    line(at, p);
                    at = p;
                }
            }
            Command::CurveTo(b, c, d) => {
                // De Casteljau subdivision with the same half-pixel control-polygon
                // flatness criterion as the original font renderer.
                fn cubic(
                    a: Point,
                    b: Point,
                    c: Point,
                    d: Point,
                    depth: u8,
                    line: &mut impl FnMut(Point, Point),
                ) {
                    if depth == 12
                        || (magnitude(a - b * 3.0 + d * 2.0) <= 0.5
                            && magnitude(a * 2.0 - c * 3.0 + d) <= 0.5)
                    {
                        line(a, d);
                        return;
                    }
                    let ab = (a + b) * 0.5;
                    let bc = (b + c) * 0.5;
                    let cd = (c + d) * 0.5;
                    let left = (ab + bc) * 0.5;
                    let right = (bc + cd) * 0.5;
                    let mid = (left + right) * 0.5;
                    cubic(a, ab, left, mid, depth + 1, line);
                    cubic(mid, right, cd, d, depth + 1, line);
                }
                cubic(at, b, c, d, 0, &mut line);
                at = d;
            }
            Command::Close => {
                line(at, start);
                at = start;
            }
        }
    }
    line(at, start);
    result
}
