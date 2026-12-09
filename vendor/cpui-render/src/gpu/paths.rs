//! Physical-space geometry for GPU winding and image sampling.
pub(crate) use winc_gpu_platform::path_edges as edges;

pub(crate) struct GlyphGeometry {
    /// Bounds relative to the integer pen and baseline, in device coordinates.
    pub bounds: [i32; 4],
    pub layers: Vec<GlyphLayer>,
    pub system_outline: bool,
}

pub(crate) enum GlyphLayer {
    Outline {
        edges: Vec<[f32; 4]>,
        /// Synthesized weight, merged with the fill coverage before blending.
        widened: Vec<[f32; 4]>,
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
                GlyphLayer::Outline { edges, widened, .. } => {
                    std::mem::size_of_val(edges.as_slice())
                        + std::mem::size_of_val(widened.as_slice())
                }
                GlyphLayer::Bitmap { rgba, .. } => rgba.len(),
            })
            .sum::<usize>()
            + std::mem::size_of_val(self.layers.as_slice())
    }
}

pub(crate) fn outline_geometry(
    layers: Vec<GlyphLayer>,
    system_outline: bool,
) -> Option<GlyphGeometry> {
    let mut low = [f32::INFINITY; 2];
    let mut high = [f32::NEG_INFINITY; 2];
    for layer in &layers {
        if let GlyphLayer::Outline { edges, widened, .. } = layer {
            for &[x, y, xx, yy] in edges.iter().chain(widened) {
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
        system_outline,
    })
}
