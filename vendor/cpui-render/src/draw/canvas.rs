//! Physical geometry and wallpaper placement for GPU frames.

use std::f32::consts::{FRAC_PI_2, PI};

/// A rectangle in physical pixels, half-open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IRect {
    pub(crate) x0: i32,
    pub(crate) y0: i32,
    pub(crate) x1: i32,
    pub(crate) y1: i32,
}

impl IRect {
    pub(crate) fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self {
            x0: x,
            y0: y,
            x1: x.saturating_add(w),
            y1: y.saturating_add(h),
        }
    }

    /// Moved by `(dx, dy)`.
    pub(crate) fn translate(self, (dx, dy): (i32, i32)) -> IRect {
        IRect {
            x0: self.x0 + dx,
            y0: self.y0 + dy,
            x1: self.x1 + dx,
            y1: self.y1 + dy,
        }
    }

    /// May return an empty rectangle.
    pub(crate) fn intersect(self, other: IRect) -> IRect {
        IRect {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        }
    }

    pub(crate) fn width(self) -> usize {
        (self.x1 - self.x0).max(0) as usize
    }

    pub(crate) fn is_empty(self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    /// Bounding rectangle of both, ignoring empty ones.
    pub(crate) fn union(self, other: IRect) -> IRect {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        IRect {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    pub(crate) fn height(self) -> usize {
        (self.y1 - self.y0).max(0) as usize
    }

    /// Half the short side.
    pub(crate) fn max_radius(self) -> f32 {
        (self.width().min(self.height()) as f32 / 2.0).max(0.0)
    }

    pub(crate) fn pixels(self) -> usize {
        self.width().saturating_mul(self.height())
    }
}

/// A basic stroke shape, in logical pixels.
///
/// # Examples
///
/// ```
/// # use cpui_render::{Color, Stroke};
/// # cpui_render::doctest::frame(|frame| {
/// // A check mark.
/// let check = [Stroke::Line(4.0, 9.0, 8.0, 13.0), Stroke::Line(8.0, 13.0, 16.0, 5.0)];
/// let clip = frame.bounds();
/// frame.stroke(&check, 2.0, Color::hex(0x16a34a), clip);
/// # });
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Stroke {
    /// A line segment from `(x0, y0)` to `(x1, y1)` with round ends.
    Line(f32, f32, f32, f32),
    /// A circle around `(x, y)` with radius `r`.
    Circle(f32, f32, f32),
    /// An arc of the circle around `(x, y)` with radius `r`, from the angle `from` to `to`
    /// (radians, `from < to`). The angles may be any number of turns around, as a spinner's
    /// grow: from 4π to 5π is the arc from 0 to π, and an arc of a turn or more is the circle.
    ///
    /// Angle 0 points right; screen y points down, so -π to 0 is the top half. The ends are round.
    Arc(f32, f32, f32, f32, f32),
}

impl Stroke {
    /// Returns the outline of a rounded rectangle as four sides and four corner arcs.
    ///
    /// `radius` should be at most half the short side of `rect` (logical pixels).
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::{Color, Rect, Stroke};
    /// # cpui_render::doctest::frame(|frame| {
    /// let outline = Stroke::rounded_rect(Rect::new(10.0, 10.0, 80.0, 40.0), 6.0);
    /// let clip = frame.bounds();
    /// frame.stroke(&outline, 1.5, Color::hex(0x71717a), clip);
    /// # });
    /// ```
    pub fn rounded_rect(rect: crate::Rect, radius: f32) -> [Stroke; 8] {
        let (x, y, r) = (rect.x, rect.y, radius);
        let (right, bottom) = (rect.right(), rect.bottom());
        [
            Stroke::Line(x + r, y, right - r, y),
            Stroke::Arc(right - r, y + r, r, -FRAC_PI_2, 0.0),
            Stroke::Line(right, y + r, right, bottom - r),
            Stroke::Arc(right - r, bottom - r, r, 0.0, FRAC_PI_2),
            Stroke::Line(right - r, bottom, x + r, bottom),
            Stroke::Arc(x + r, bottom - r, r, FRAC_PI_2, PI),
            Stroke::Line(x, bottom - r, x, y + r),
            Stroke::Arc(x + r, y + r, r, -PI, -FRAC_PI_2),
        ]
    }
}

/// The radius `area` is rounded with, at most half its shorter side, and the four squares of its
/// corners, which do not overlap; `None` if it is square.
pub(crate) fn corner_tiles(area: IRect, radius: f32) -> Option<(f32, [IRect; 4])> {
    if area.is_empty() {
        return None;
    }
    let r = radius.clamp(0.0, area.max_radius());
    if r.is_nan() || r <= 0.5 {
        return None;
    }
    let IRect { x0, y0, x1, y1 } = area;
    let n = r.ceil() as i32;
    // Split at the middle, so that the corners of a circle of odd size do not overlap.
    let (left, top) = (
        (x0 + n).min(x0 + (x1 - x0 + 1) / 2),
        (y0 + n).min(y0 + (y1 - y0 + 1) / 2),
    );
    let (right, bottom) = ((x1 - n).max(left), (y1 - n).max(top));
    let tile = |x0, y0, x1, y1| IRect { x0, y0, x1, y1 };
    Some((
        r,
        [
            tile(x0, y0, left, top),
            tile(right, y0, x1, top),
            tile(right, bottom, x1, y1),
            tile(x0, bottom, left, y1),
        ],
    ))
}

/// The pixels an opaque rounded rectangle is certain to cover completely.
///
/// Rows at least one radius from the top and bottom are covered whole, other rows lose one radius
/// on each side. Shadows, borders and scrims drawn beneath the rectangle can skip these pixels.
///
/// # Examples
///
/// ```
/// # use cpui_render::{Color, Rect};
/// # cpui_render::doctest::frame(|frame| {
/// let card = Rect::new(20.0, 20.0, 160.0, 80.0);
/// let covered = frame.covered(card, 8.0);
/// frame.shadow(card, 8.0, 12.0, 2.0, Color::hex(0x000000).alpha(0.1), Some(covered));
/// frame.rounded(card, 8.0, Color::hex(0xffffff));
/// # });
/// ```
#[derive(Clone, Copy)]
pub struct Covered {
    area: IRect,
    /// Corner radius rounded up, at most half the short side.
    r: i32,
}

impl Covered {
    pub(crate) fn new(area: IRect, radius: f32) -> Self {
        let limit = area.max_radius();
        Covered {
            area,
            r: radius.clamp(0.0, limit).ceil() as i32,
        }
    }
}

impl std::fmt::Debug for Covered {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Covered")
            .field("area", &self.area)
            .field("r", &self.r)
            .finish()
    }
}

/// The background image premultiplied by its opacity, with the image column and row of each
/// canvas column and row.
#[derive(Clone, Copy)]
pub(crate) struct Wall<'a> {
    pub(crate) px: &'a [u32],
    pub(crate) width: usize,
    pub(crate) xmap: &'a [u32],
    pub(crate) ymap: &'a [u32],
    /// Canvas area the image covers; only the surface color shows outside it.
    pub(crate) span: IRect,
    /// One minus the image's opacity: how much of a surface's color shows.
    pub(crate) keep: f32,
}
