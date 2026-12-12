//! Text antialiasing: grayscale, subpixel and monochrome glyph masks.

/// How text is antialiased.
///
/// Subpixel antialiasing samples the red, green and blue stripes of each pixel separately,
/// which sharpens text on LCD displays of normal density, but shows colored fringes on displays
/// whose stripes are in another order and in images viewed elsewhere. Text on a transparent
/// background, as [`Renderer::draw_transparent`](crate::Renderer::draw_transparent) draws it, is
/// always grayscale. Values other than [`TextAntialias::System`] ignore the system's settings,
/// hinting included.
///
/// # Examples
///
/// ```
/// use cpui_render::{Color, Font, Renderer, SubpixelOrder, TextAntialias};
///
/// # fn main() -> Result<(), cpui_render::Error> {
/// let mut renderer = Renderer::offscreen(200.0, 40.0, 1.0, Color::hex(0xffffff))?;
/// renderer.set_text_antialias(TextAntialias::Subpixel(SubpixelOrder::Rgb));
/// renderer.draw(|frame| {
///     frame.text(Font::ui(14.0), (10.0, 24.0), "Sharp", Color::hex(0x18181b), frame.bounds());
/// });
/// let pixels = &renderer.snapshot().unwrap().pixels;
/// // The edges of the glyphs differ between the red and blue channels.
/// assert!(pixels.iter().any(|&p| (p >> 16) & 0xff != p & 0xff));
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextAntialias {
    /// The system's settings for each font. On Linux, fontconfig decides per font and size between
    /// subpixel, grayscale and no antialiasing, the order of the stripes, the LCD filter and
    /// hinting. Elsewhere, the desktop's settings decide for every font, as on Windows its font
    /// smoothing does, and without them, grayscale.
    #[default]
    System,
    /// Grayscale antialiasing.
    Grayscale,
    /// Subpixel antialiasing for stripes in this order.
    Subpixel(SubpixelOrder),
}

/// The order of the red, green and blue stripes in the pixels of a display.
///
/// # Examples
///
/// ```
/// use cpui_render::{SubpixelOrder, TextAntialias};
///
/// // Most LCD monitors have red on the left.
/// let antialias = TextAntialias::Subpixel(SubpixelOrder::Rgb);
/// assert_ne!(antialias, TextAntialias::Subpixel(SubpixelOrder::Bgr));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SubpixelOrder {
    /// Red, green and blue from left to right.
    Rgb,
    /// Blue, green and red from left to right.
    Bgr,
    /// Red, green and blue from top to bottom.
    VerticalRgb,
    /// Blue, green and red from top to bottom.
    VerticalBgr,
}

/// The desktop's text settings, which other applications on the desktop follow too. Each is `None`
/// where the desktop says nothing.
///
/// Text following the system ([`TextAntialias::System`]) takes them. On Linux they are defaults that
/// fontconfig's rules for a font can still override; elsewhere they apply to every font.
///
/// # Examples
///
/// ```
/// use cpui_render::{
///     Color, DesktopAntialias, DesktopTextSettings, Renderer, SubpixelOrder, TextAntialias,
/// };
///
/// # fn main() -> Result<(), cpui_render::Error> {
/// let mut renderer = Renderer::offscreen(200.0, 100.0, 1.0, Color::hex(0xffffff))?;
/// renderer.set_text_antialias(TextAntialias::System);
/// let settings = DesktopTextSettings {
///     antialias: Some(DesktopAntialias::Subpixel(SubpixelOrder::Rgb)),
///     hinting: Some(true),
/// };
/// if renderer.font_system().set_desktop_settings(settings) {
///     renderer.invalidate();
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DesktopTextSettings {
    /// How text is antialiased.
    pub antialias: Option<DesktopAntialias>,
    /// Whether glyphs are hinted.
    pub hinting: Option<bool>,
}

/// How the desktop antialiases text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopAntialias {
    /// Not antialiased.
    None,
    /// Grayscale antialiasing.
    Grayscale,
    /// Subpixel antialiasing for stripes in this order.
    Subpixel(SubpixelOrder),
}

/// How much of each stripe's coverage spreads to its neighbors, to soften color fringes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
// Only fontconfig chooses the others.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) enum LcdFilter {
    Default,
    Light,
    None,
}

/// How a glyph's mask is rasterized; part of the glyph key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Raster {
    Grayscale,
    /// Coverage only 0 or full.
    Monochrome,
    Subpixel(SubpixelOrder, LcdFilter),
}

/// The system's settings for drawing one font at one size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rendering {
    pub(crate) antialias: bool,
    pub(crate) hinting: bool,
    /// `None` for grayscale.
    pub(crate) subpixel: Option<SubpixelOrder>,
    pub(crate) filter: LcdFilter,
}

impl Rendering {
    /// Without system settings: grayscale, hinted as the platform does.
    pub(crate) const DEFAULT: Rendering = Rendering {
        antialias: true,
        hinting: true,
        subpixel: None,
        filter: LcdFilter::Default,
    };

    /// The desktop's `settings` for every font, with the default where they say nothing.
    pub(crate) fn desktop(settings: DesktopTextSettings) -> Rendering {
        Rendering {
            antialias: settings.antialias != Some(DesktopAntialias::None),
            hinting: settings.hinting.unwrap_or(Rendering::DEFAULT.hinting),
            subpixel: match settings.antialias {
                Some(DesktopAntialias::Subpixel(order)) => Some(order),
                _ => None,
            },
            filter: LcdFilter::Default,
        }
    }
}

impl TextAntialias {
    /// The raster for a font the system draws as `system`, onto an `opaque` background or not.
    pub(crate) fn raster(self, system: Rendering, opaque: bool) -> Raster {
        let raster = match self {
            TextAntialias::System if !system.antialias => Raster::Monochrome,
            TextAntialias::System => system.subpixel.map_or(Raster::Grayscale, |order| {
                Raster::Subpixel(order, system.filter)
            }),
            TextAntialias::Grayscale => Raster::Grayscale,
            TextAntialias::Subpixel(order) => Raster::Subpixel(order, LcdFilter::Default),
        };
        match raster {
            // Each channel would blend with a backdrop that is not there yet.
            Raster::Subpixel(..) if !opaque => Raster::Grayscale,
            raster => raster,
        }
    }
}

/// Optical corrections to a grayscale mask. The default preserves the original coverage.
/// These values belong to the atlas key, never to shaping, advances or hit testing.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub(crate) struct MaskAdjustment {
    /// Edge exponent in 255ths, or zero for the unadjusted mask.
    pub power: u8,
    /// Distance to sample below the pixel origin, in 1/256 of a physical pixel.
    pub lift: u8,
    /// High three bits of the seven-bit field select the ink level, low four the scale ramp.
    pub contrast: u8,
}

/// Match Core Text's asymmetric ink expansion for Apple system outlines. Bucket
/// luminance before computing the corrections so each size, scale and phase has
/// at most five variants. Cap the fit at the largest measured size (16 pt at 2×).
pub(crate) fn system_mask(ink: crate::Color, size_px: f32, scale: f32) -> MaskAdjustment {
    let luminance = 0.2126 * ink.r + 0.7152 * ink.g + 0.0722 * ink.b;
    let level = (luminance.clamp(0.0, 1.0).sqrt() * 4.0).round();
    let gain = size_px.min(32.0) / 40.0 + 0.1875 * level;
    // Keep 1× grid alignment. Above 1×, the measured optical centre is higher
    // by about 0.2 physical px per unit of gain. Reach the full lift by 1.25×.
    let ramp = ((scale - 1.0) * 4.0).clamp(0.0, 1.0);
    MaskAdjustment {
        power: (255.0 / (1.0 + gain)).round() as u8,
        lift: (gain * 0.2 * ramp * 256.0).round() as u8,
        contrast: ((level as u8) << 4) | (ramp * 15.0).round() as u8,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_masks_are_bounded_and_preserve_grid_alignment_at_one_x() {
        use crate::Color;
        for scale in [1.0, 1.125, 1.25, 1.5, 2.0] {
            let masks: std::collections::HashSet<_> = (0..=255)
                .map(|ink| system_mask(Color::hex(ink * 0x010101), 14.0 * scale, scale))
                .collect();
            assert_eq!(masks.len(), 5);
            for mask in &masks {
                assert!(mask.contrast < 128);
                assert_eq!(
                    mask.contrast & 15,
                    (((scale - 1.0) * 60.0).round() as u8).min(15)
                );
            }
            assert!(masks.iter().all(|m| (m.lift == 0) == (scale == 1.0)));
        }
        let bright = Color::hex(0xffffff);
        let max = system_mask(bright, 32.0, 2.0);
        assert_eq!(max, system_mask(bright, 128.0, 4.0));
        assert!(max.lift < 128);
        assert!(max.lift > system_mask(Color::hex(0), 32.0, 2.0).lift);
        assert_ne!(
            system_mask(bright, 24.0, 1.0),
            system_mask(bright, 24.0, 2.0)
        );
    }
}
