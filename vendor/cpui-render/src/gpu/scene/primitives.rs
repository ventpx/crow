//! Rounded-corner trims and analytic shadows.

use super::{Draw, PixelRect, Scene};

impl Scene {
    pub(crate) fn gradient(
        &mut self,
        area: PixelRect,
        clip: PixelRect,
        radius: f32,
        direction: [f32; 2],
        stops: impl ExactSizeIterator<Item = [u32; 2]>,
    ) {
        let offset = self.data.len() as u32;
        let count = stops.len() as u32;
        self.data.extend(stops.flatten());
        self.draws.push(Draw {
            area,
            clip,
            operation: [0, 15, offset, count],
            settings: [clamp_radius(area, radius), direction[0], direction[1], 0.0],
        });
    }

    pub(crate) fn inset_border(
        &mut self,
        area: PixelRect,
        clip: PixelRect,
        radius: f32,
        width: f32,
        argb: u32,
    ) {
        let [l, t, r, b] = area;
        if r <= l || b <= t || width <= 0.0 {
            return;
        }
        let radius = clamp_radius(area, radius);
        // Only corners need the full radius. Keep long edges as thin as the
        // stroke so resizing a pane invalidates fewer pixels on the canvas.
        let edge = width.ceil() as i32;
        let n = (radius.ceil() as i32).max(edge);
        let top = (t + n).min(b);
        let bottom = (b - n).max(top);
        let left = (l + n).min(r);
        let right = (r - n).max(left);
        for [x0, y0, x1, y1] in [
            [l, t, left, top],
            [right, t, r, top],
            [l, bottom, left, b],
            [right, bottom, r, b],
            [left, t, right, (t + edge).min(top)],
            [left, (b - edge).max(bottom), right, b],
            [l, top, (l + edge).min(left), bottom],
            [(r - edge).max(right), top, r, bottom],
        ] {
            let visible = [
                x0.max(clip[0]),
                y0.max(clip[1]),
                x1.min(clip[2]),
                y1.min(clip[3]),
            ];
            if visible[0] < visible[2] && visible[1] < visible[3] {
                self.draws.push(Draw {
                    area,
                    clip: visible,
                    operation: [argb, 17, 0, 0],
                    settings: [radius, width, 0.0, 0.0],
                });
            }
        }
    }

    pub(crate) fn trim(&mut self, area: PixelRect, clip: PixelRect, argb: u32, radii: [f32; 4]) {
        let radii = radii.map(|r| clamp_radius(area, r));
        let radius = radii.into_iter().fold(0.0, f32::max);
        if radius <= 0.5 {
            return;
        }
        // Bounds limit the operation to precisely the four square corner regions.
        let [left, top, right, bottom] = area;
        let n = radius.ceil() as i32;
        let x0 = (left + n).min(left + (right - left + 1) / 2);
        let y0 = (top + n).min(top + (bottom - top + 1) / 2);
        let x1 = (right - n).max(x0);
        let y1 = (bottom - n).max(y0);
        for bounds in [
            [left, top, x0, y0],
            [x1, top, right, y0],
            [x1, y1, right, bottom],
            [left, y1, x0, bottom],
        ] {
            let visible = [
                clip[0].max(bounds[0]),
                clip[1].max(bounds[1]),
                clip[2].min(bounds[2]),
                clip[3].min(bounds[3]),
            ];
            self.draws.push(Draw {
                area,
                clip: visible,
                operation: [argb, 3, 0, 0],
                settings: radii,
            });
        }
    }

    pub(crate) fn shadow(
        &mut self,
        spread: PixelRect,
        clip: PixelRect,
        shape: PixelRect,
        argb: u32,
        radius: f32,
        blur: f32,
    ) {
        if blur <= 0.0 {
            self.rect(shape, clip, argb, [radius; 4]);
            return;
        }
        let offset = self.data.len() as u32;
        self.data.extend(shape.map(|x| x as u32));
        self.draws.push(Draw {
            area: spread,
            clip,
            operation: [argb, 4, offset, 0],
            settings: [clamp_radius(shape, radius), blur, 0.0, 0.0],
        });
    }
}

fn clamp_radius(area: PixelRect, radius: f32) -> f32 {
    let half = (area[2]
        .saturating_sub(area[0])
        .min(area[3].saturating_sub(area[1])))
    .max(0) as f32
        / 2.0;
    radius.clamp(0.0, half)
}
