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
