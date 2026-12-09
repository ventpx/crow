//! Physical-space geometry for GPU winding and image sampling.
use zeno::{Command, Point};

pub(crate) struct GlyphGeometry {
    /// Bounds relative to the integer pen and baseline, in device coordinates.
    pub bounds: [i32; 4],
    pub layers: Vec<GlyphLayer>,
}

pub(crate) enum GlyphLayer {
    Outline {
        edges: Vec<[f32; 4]>,
        /// Straight ARGB, or the run's foreground color.
        color: Option<u32>,
    },
    Bitmap {
        size: (u32, u32),
        rgba: Vec<u8>,
    },
}

impl GlyphGeometry {
    pub(crate) fn cost(&self) -> usize {
        self.layers
            .iter()
            .map(|layer| match layer {
                GlyphLayer::Outline { edges, .. } => std::mem::size_of_val(edges.as_slice()),
                GlyphLayer::Bitmap { rgba, .. } => rgba.len(),
            })
            .sum::<usize>()
            + std::mem::size_of_val(self.layers.as_slice())
    }
}

/// Converts fills (including outlines previously expanded by a stroker) to closed edges.
/// Curve subdivision bounds the chord error using the maximum second derivative in pixels.
pub(crate) fn edges(commands: impl IntoIterator<Item = Command>) -> Vec<[f32; 4]> {
    const ERROR: f32 = 1.0 / 32.0;
    let mut result = Vec::new();
    let mut start = Point::ZERO;
    let mut at = start;
    let mut line = |a: Point, b: Point| {
        if a != b {
            result.push([a.x, a.y, b.x, b.y]);
        }
    };
    let steps = |second_derivative: f32| {
        (second_derivative / (8.0 * ERROR))
            .sqrt()
            .ceil()
            .clamp(1.0, 4096.0) as u32
    };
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
                let count = steps(((c - b) - (b - a)).length() * 2.0);
                for i in 1..=count {
                    let t = i as f32 / count as f32;
                    let u = 1.0 - t;
                    let p = a * (u * u) + b * (2.0 * u * t) + c * (t * t);
                    line(at, p);
                    at = p;
                }
            }
            Command::CurveTo(b, c, d) => {
                let a = at;
                let ab = b - a;
                let bc = c - b;
                let cd = d - c;
                let count = steps((bc - ab).length().max((cd - bc).length()) * 6.0);
                for i in 1..=count {
                    let t = i as f32 / count as f32;
                    let u = 1.0 - t;
                    let p = a * (u * u * u)
                        + b * (3.0 * u * u * t)
                        + c * (3.0 * u * t * t)
                        + d * (t * t * t);
                    line(at, p);
                    at = p;
                }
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

pub(crate) fn outline_geometry(layers: Vec<GlyphLayer>) -> Option<GlyphGeometry> {
    let mut low = [f32::INFINITY; 2];
    let mut high = [f32::NEG_INFINITY; 2];
    for layer in &layers {
        if let GlyphLayer::Outline { edges, .. } = layer {
            for &[x, y, xx, yy] in edges {
                low[0] = low[0].min(x).min(xx);
                low[1] = low[1].min(y).min(yy);
                high[0] = high[0].max(x).max(xx);
                high[1] = high[1].max(y).max(yy);
            }
        }
    }
    (low[0] < high[0] && low[1] < high[1]).then(|| GlyphGeometry {
        bounds: [
            low[0].floor() as i32,
            low[1].floor() as i32,
            high[0].ceil() as i32,
            high[1].ceil() as i32,
        ],
        layers,
    })
}
