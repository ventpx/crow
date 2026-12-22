//! Glyph cache: GPU outline geometry, advances, emoji sequences, and synthesized italic and bold.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use harfrust::Script;
use skrifa::raw::types::GlyphId;
use skrifa::{DrawMemory, Font, HintOptions, RasterTarget, ScalerFont};
use zeno::{Join, Stroke};

use crate::text::emoji as sequence;

use crate::FontKind;
use crate::TextAntialias;
use crate::cache::{FastMap, Generations};
use crate::text::antialias::{DesktopTextSettings, Raster, Rendering};
use crate::text::font::Fonts;
use crate::text::line::{LineCache, LineCluster, ShapedLine, is_complex};
use crate::text::punctuation::{PunctuationContext, contextual};
use crate::text::shaper::{Settings, Shaper};
use crate::text::squeeze::{self, Blank, Mark};
use crate::text::system_outline::GlyphPath;
use crate::text::{BOLD_RATIO, FontStyle, Metrics, OBLIQUE_DEGREES, fontconfig};

/// Soft limit of one glyph cache generation, in bytes.
///
/// The two generations swap at frame start. A frame needing more (dense CJK) keeps all of it, up
/// to four times this per generation.
pub(crate) const GLYPH_CACHE_BYTES: usize = 2 << 20;

/// Maximum advance cache entries; cleared when full.
pub(crate) const ADVANCE_CACHE_ENTRIES: usize = 1 << 16;

/// Maximum fonts and sizes whose system settings, and whether the font grid-fits there, are kept;
/// each cleared when full.
const RENDERING_ENTRIES: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct GlyphKey {
    pub(crate) slot: u8,
    pub(crate) glyph: u16,
    /// Physical pixel font size in quarter pixels. `u16` would saturate past 16383 px.
    pub(crate) size: u32,
    /// Horizontal subpixel step: quarters of a pixel.
    pub(crate) subpixel: u8,
    /// Synthesized italic: slanted upright glyphs.
    pub(crate) oblique: bool,
    /// Synthesized weight: strokes widened by this many hundreds of weight units.
    pub(crate) widen: u8,
    /// Coverage mapped for a dark background (see [`GlyphCache::gpu_glyph`]).
    pub(crate) dark: bool,
    pub(crate) raster: Raster,
    /// Whether outlines are hinted. Only vertical positions move, so layout is unaffected.
    pub(crate) hinted: bool,
}

/// Platform default for hinting, matching system text: off on macOS, on elsewhere.
const HINTING: bool = cfg!(not(target_vendor = "apple"));

pub(crate) struct GlyphCache {
    pub(crate) fonts: Fonts,
    /// Different for every font system and every change of its fonts.
    pub(crate) revision: u64,
    /// Whether outlines are hinted where the system does not decide.
    pub(crate) hinting: bool,
    /// Outline scalers, hinted ones kept for their programs.
    scalers: Scalers,
    /// Each generation is limited to [`GLYPH_CACHE_BYTES`].
    geometry: Generations<(GlyphKey, i16), Option<crate::gpu::paths::GlyphGeometry>>,
    /// (slot, glyph, size × 4) to advance in logical pixels.
    feature_glyphs: FastMap<(u8, i16, u16, char), u16>,
    pub(crate) advances: FastMap<(u8, u16, u32), f32>,
    pub(crate) shaper: Shaper,
    /// Shaped lines of complex text; see [`crate::text::line`].
    pub(crate) lines: LineCache,
    /// Shaped emoji sequences in new and old generations, at the last optical size used.
    sequences: [SequenceCache; 2],
    /// Cached because measuring [`heights`] may read outlines.
    metrics: RefCell<FastMap<(FontKind, u32), Metrics>>,
    /// (slot, glyph, optical coordinate) to the blank half of full-width punctuation.
    pub(crate) blanks: FastMap<(u8, u16, i16), Blank>,
    /// Runs shaped with ligatures, in generations as `sequences`.
    ligated: [ligature::Cache; 2],
    /// (slot, size × 4) to the optical-size coordinate, for faces with that axis.
    opticals: FastMap<(u8, u32), i16>,
    /// The text whose parts were laid out last; see [`GlyphCache::range_line`].
    last_text: LastText,
    /// Defaults for the system's settings; see [`GlyphCache::set_desktop`].
    desktop: DesktopTextSettings,
    /// (slot, size × 4) to the system's settings for drawing it, the last one apart.
    renderings: FastMap<(u8, u32), Rendering>,
    last_rendering: Option<((u8, u32), Rendering)>,
    /// (slot, pixels per em) to whether its font asks for grid fitting there, the last one apart.
    grid_fits: FastMap<(u8, u32), bool>,
    last_grid_fit: Option<((u8, u32), bool)>,
}

/// A text and the line it is shaped as, kept so that its parts, drawn one after another, find
/// the line without scanning and hashing all of it each time.
#[derive(Default)]
struct LastText {
    text: String,
    /// Kind, style and quarter-pixel size; `None` before any text.
    params: Option<(FontKind, FontStyle, u32)>,
    /// `None` when the text needs no shaping.
    line: Option<Rc<ShapedLine>>,
}

/// The shaped line a range of text is laid out with; see [`GlyphCache::range_line`].
pub(crate) enum RangeLine {
    /// All of the text, to cut the range from (see [`ShapedLine::cut`]), so that ranges add up
    /// to the whole with kerning, ligatures and squeezing across their ends.
    Cut(Rc<ShapedLine>),
    /// The range shaped by itself, as text with right-to-left runs is, with punctuation chosen
    /// from all of the text.
    Alone(Rc<ShapedLine>),
}

/// A number no font system has had, for [`GlyphCache::revision`].
fn next_revision() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Maximum cached metrics; cleared when full.
const METRICS_ENTRIES: usize = 64;

/// Maximum emoji sequences per generation.
const SEQUENCE_ENTRIES: usize = 1024;

/// Maximum cached optical-size coordinates; cleared when full.
const OPTICAL_ENTRIES: usize = 256;

type SequenceCache = FastMap<Box<str>, (i16, Option<Rc<Shaped>>)>;

/// An emoji sequence shaped by the emoji font, in units of the font size.
#[derive(Debug)]
pub(crate) struct Shaped {
    pub(crate) slot: u8,
    /// (glyph ID, x offset, y offset, advance).
    pub(crate) glyphs: Vec<(u16, f32, f32, f32)>,
}

impl Shaped {
    /// Returns the rightmost glyph edge. Some fonts layer a picture from overlapping glyphs, so
    /// summing advances overshoots.
    pub(crate) fn advance(&self) -> f32 {
        let mut pen = 0.0;
        let mut right = 0.0f32;
        for &(_, dx, _, advance) in &self.glyphs {
            right = right.max(pen + dx + advance);
            pen += advance;
        }
        right
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Resolved {
    pub(crate) slot: u8,
    pub(crate) glyph: u16,
    /// In logical pixels, including synthesized widening.
    pub(crate) advance: f32,
    /// Font advance before synthesized widening, in logical pixels.
    pub(crate) font_advance: f32,
    /// Hundreds of weight units asked for that the font lacks: strokes are widened by them.
    pub(crate) widen: u8,
}

impl Resolved {
    pub(crate) fn mark(self, c: char) -> Option<Mark> {
        squeeze::candidate(c).then_some((self.slot, self.glyph, self.advance))
    }
}

impl GlyphCache {
    pub(crate) fn new(fonts: Fonts) -> Self {
        Self {
            fonts,
            revision: next_revision(),
            hinting: HINTING,
            scalers: Scalers::default(),
            geometry: Generations::per_frame(GLYPH_CACHE_BYTES),
            feature_glyphs: FastMap::default(),
            advances: FastMap::default(),
            shaper: Shaper::default(),
            lines: Default::default(),
            sequences: Default::default(),
            metrics: RefCell::default(),
            blanks: FastMap::default(),
            ligated: Default::default(),
            opticals: FastMap::default(),
            last_text: LastText::default(),
            desktop: DesktopTextSettings::default(),
            renderings: FastMap::default(),
            last_rendering: None,
            grid_fits: FastMap::default(),
            last_grid_fit: None,
        }
    }

    /// Replaces the fonts, dropping everything cached for the old ones.
    pub(crate) fn set_fonts(&mut self, fonts: Fonts) {
        self.fonts = fonts;
        self.revision = next_revision();
        self.scalers = Scalers::default();
        self.shaper = Shaper::default();
        self.geometry.clear();
        self.advances = FastMap::default();
        self.lines = LineCache::default();
        self.sequences = Default::default();
        self.metrics.borrow_mut().clear();
        self.blanks = FastMap::default();
        self.ligated = Default::default();
        self.opticals = FastMap::default();
        self.last_text = LastText::default();
        self.renderings = FastMap::default();
        self.last_rendering = None;
        self.grid_fits = FastMap::default();
        self.last_grid_fit = None;
    }

    /// Returns the sequence `unit` shaped by the emoji font, cached.
    ///
    /// `None`, to draw per character, if it has text presentation (see
    /// [`sequence::presents_as_emoji`]), there is no emoji font or it lacks the first character.
    /// Without a composed glyph the result has several glyphs side by side.
    pub(crate) fn shaped(&mut self, size: f32, unit: &str) -> Option<Rc<Shaped>> {
        let emoji = self.fonts.emoji_face().map(|(slot, _)| slot);
        let optical = emoji.map_or(0, |slot| self.optical(slot, size));
        if let Some((_, found)) = self.sequences[0].get(unit).filter(|(at, _)| *at == optical) {
            return found.clone();
        }
        if self.sequences[0].len() >= SEQUENCE_ENTRIES {
            self.sequences.swap(0, 1);
            self.sequences[0].clear();
        }
        let shaped = match self.sequences[1].remove(unit) {
            Some((at, kept)) if at == optical => kept,
            _ => sequence::presents_as_emoji(unit)
                .then(|| self.shape(unit, optical))
                .flatten()
                .map(Rc::new),
        };
        self.sequences[0].insert(unit.into(), (optical, shaped.clone()));
        shaped
    }

    fn shape(&mut self, unit: &str, optical: i16) -> Option<Shaped> {
        let (slot, face) = self.fonts.emoji_face()?;
        if face.glyph(unit.chars().next()?) == 0 {
            return None;
        }
        let font = face.at(optical);
        let settings = Settings {
            slot,
            optical,
            script: Script::COMMON,
            rtl: false,
            ligatures: true,
            features: 0,
        };
        // In units of the font size.
        let scale = 1.0 / face.units_per_em();
        let shaper = &mut self.shaper;
        let mut shape = |text: &str| {
            let mut glyphs = Vec::new();
            shaper.shape(&font, settings, &[], text, scale, |_, shaped| {
                glyphs.extend_from_slice(shaped)
            });
            // Some fonts leave empty zero-width glyphs for selectors and joiners.
            glyphs.retain(|&(id, .., advance)| id != 0 || advance > 0.0);
            glyphs
        };
        // Keycap rules vary: some fonts reject the variation selector, others require it. Try
        // without, then with, and keep the result with fewer glyphs.
        let mut glyphs = if unit.contains(sequence::KEYCAP) && unit.contains(sequence::VS16) {
            let bare = shape(&unit.replace(sequence::VS16, ""));
            let full = if bare.len() > 1 {
                shape(unit)
            } else {
                Vec::new()
            };
            if full.is_empty() || bare.len() <= full.len() {
                bare
            } else {
                full
            }
        } else {
            shape(unit)
        };
        glyphs.shrink_to_fit();
        (!glyphs.is_empty()).then_some(Shaped { slot, glyphs })
    }

    /// Returns the width of `text` in logical pixels, accounting for shaping, emoji sequences and
    /// squeezed punctuation (see [`crate::text::squeeze`]).
    pub(crate) fn measure(
        &mut self,
        kind: FontKind,
        style: FontStyle,
        size: f32,
        text: &str,
    ) -> f32 {
        self.measure_in((kind, style, size), text, 0..text.len())
    }

    pub(crate) fn measure_in(
        &mut self,
        face: (FontKind, FontStyle, f32),
        text: &str,
        range: Range<usize>,
    ) -> f32 {
        let slice = &text[range.clone()];
        let mut context = PunctuationContext::new(text);
        let (width, last) = match self.range_line(face, text, range.clone()) {
            Some(RangeLine::Cut(line)) => {
                let cut = line.cut(range);
                return cut.end - cut.start;
            }
            Some(RangeLine::Alone(line)) => (line.width, line.last),
            None => self.measure_run(face, &mut context, range.start, slice),
        };
        width - self.trim_after(face, &mut context, text, range.end, last)
    }

    /// Returns the shaped line that byte `range` of `text` is laid out with; `None` lays it out
    /// per character, as text without letters or complex scripts needs no shaping.
    pub(crate) fn range_line(
        &mut self,
        face: (FontKind, FontStyle, f32),
        text: &str,
        range: Range<usize>,
    ) -> Option<RangeLine> {
        let params = (face.0, face.1, crate::text::quantize(face.2).0);
        let last = &self.last_text;
        let whole = if last.params == Some(params) && last.text == text {
            last.line.clone()
        } else {
            // A slice needs shaping only where all of `text` does.
            let line = is_complex(text).then(|| self.line_in(face, text, (text, 0), None));
            let last = &mut self.last_text;
            last.text.clear();
            last.text.push_str(text);
            (last.params, last.line) = (Some(params), line.clone());
            line
        };
        let whole = whole?;
        if !whole.rtl {
            return Some(RangeLine::Cut(whole));
        }
        if range == (0..text.len()) {
            return Some(RangeLine::Alone(whole));
        }
        let slice = &text[range.clone()];
        if !is_complex(slice) {
            return None;
        }
        Some(RangeLine::Alone(self.line_in(
            face,
            slice,
            (text, range.start),
            None,
        )))
    }

    /// Measures a slice from byte `start` using its neighbours in the full run. Also returns the
    /// last mark, which may be squeezed against what follows.
    pub(super) fn measure_run(
        &mut self,
        face: (FontKind, FontStyle, f32),
        context: &mut PunctuationContext<'_>,
        start: usize,
        slice: &str,
    ) -> (f32, Option<Mark>) {
        let mut width = 0.0;
        let mut prev = None;
        for (at, unit) in sequence::indexed_units(slice) {
            width += match unit {
                sequence::Unit::Char(c) => {
                    let resolved = self.lookup_run(face, context, start + at, c);
                    let mark = resolved.mark(c);
                    let trim = self.trim(face.2, prev, mark);
                    prev = mark;
                    resolved.advance - trim.map_or(0.0, |t| t.width)
                }
                sequence::Unit::Sequence(unit) => {
                    prev = None;
                    self.sequence_advance(face, context, start + at, unit)
                }
            };
        }
        (width, prev)
    }

    /// Returns the blank squeezed from mark `last`, which ends a range at byte `end` of `text`,
    /// against the character after it, as if that character were drawn in `face` too.
    pub(crate) fn trim_after(
        &mut self,
        face: (FontKind, FontStyle, f32),
        context: &mut PunctuationContext<'_>,
        text: &str,
        end: usize,
        last: Option<Mark>,
    ) -> f32 {
        if last.is_none() {
            return 0.0;
        }
        let Some((_, sequence::Unit::Char(c))) = sequence::indexed_units(&text[end..]).next()
        else {
            return 0.0;
        };
        if !squeeze::candidate(c) {
            return 0.0;
        }
        let next = self.lookup_run(face, context, end, c).mark(c);
        self.trim(face.2, last, next).map_or(0.0, |trim| trim.width)
    }

    /// Appends the advance of each of `chars` in logical pixels to `out`, placing them as
    /// [`Self::measure`] and drawing do, so that the entries add up to the measured width.
    ///
    /// Shaped text gives each cluster's advance to its first character; an emoji sequence also
    /// counts on its first character. The others get 0. A squeezed blank comes off the character
    /// before it, so that each running sum is where the next character starts.
    pub(crate) fn advances(
        &mut self,
        kind: FontKind,
        style: FontStyle,
        size: f32,
        chars: &[char],
        out: &mut Vec<f32>,
    ) {
        let text: String = chars.iter().collect();
        let start = out.len();
        out.resize(start + chars.len(), 0.0);
        self.fill_advances((kind, style, size), &text, 0..text.len(), &mut out[start..]);
    }

    pub(crate) fn fill_advances(
        &mut self,
        face: (FontKind, FontStyle, f32),
        text: &str,
        range: Range<usize>,
        entries: &mut [f32],
    ) {
        let (start, end) = (range.start, range.end);
        let slice = &text[range.clone()];
        let mut context = PunctuationContext::new(text);
        match self.range_line(face, text, range.clone()) {
            Some(RangeLine::Cut(line)) => {
                // Each cluster spans from where it is placed to where the next one is.
                let cut = line.cut(range);
                let mut starts = slice.char_indices().map(|(at, _)| start + at).peekable();
                let mut index = 0;
                for i in cut.clusters {
                    let cluster = &line.clusters[i];
                    while starts
                        .next_if(|&at| at < cluster.range.start as usize)
                        .is_some()
                    {
                        index += 1;
                    }
                    let next = line.clusters.get(i + 1).map_or(line.width, |next| next.pen);
                    entries[index] += next - cluster.pen;
                }
                return;
            }
            Some(RangeLine::Alone(line)) => {
                let starts: Vec<usize> = slice.char_indices().map(|(at, _)| at).collect();
                let entry = |cluster: &LineCluster| {
                    starts.partition_point(|&at| at < cluster.range.start as usize)
                };
                for cluster in &line.clusters {
                    if let Some(entry) = entries.get_mut(entry(cluster)) {
                        *entry += cluster.w;
                    }
                }
                // The last mark is the last cluster placed.
                let trim = self.trim_after(face, &mut context, text, end, line.last);
                if let Some(entry) = line.clusters.last().and_then(|c| entries.get_mut(entry(c))) {
                    *entry -= trim;
                }
                return;
            }
            None => {}
        }
        let mut index = 0;
        let mut prev = None;
        for (at, unit) in sequence::indexed_units(slice) {
            match unit {
                sequence::Unit::Char(c) => {
                    let resolved = self.lookup_run(face, &mut context, start + at, c);
                    let mark = resolved.mark(c);
                    if let Some(trim) = self.trim(face.2, prev, mark) {
                        entries[index - 1] -= trim.width;
                    }
                    prev = mark;
                    entries[index] = resolved.advance;
                    index += 1;
                }
                sequence::Unit::Sequence(unit) => {
                    prev = None;
                    entries[index] = self.sequence_advance(face, &mut context, start + at, unit);
                    index += unit.chars().count();
                }
            }
        }
        if prev.is_some() {
            entries[index - 1] -= self.trim_after(face, &mut context, text, end, prev);
        }
    }

    /// Returns the sequence advance, using the visible characters when shaping fails.
    pub(crate) fn sequence_advance(
        &mut self,
        face: (FontKind, FontStyle, f32),
        context: &mut PunctuationContext<'_>,
        at: usize,
        unit: &str,
    ) -> f32 {
        match self.shaped(face.2, unit) {
            Some(shaped) => shaped.advance() * face.2,
            None => unit
                .char_indices()
                .filter(|&(_, c)| !sequence::ignorable(c))
                .map(|(i, c)| self.lookup_run(face, context, at + i, c).advance)
                .sum(),
        }
    }

    /// Starts a frame, rotating the glyph and line caches if due (see
    /// [`Generations::per_frame`]).
    pub(crate) fn new_frame(&mut self) {
        self.geometry.new_frame();
        self.lines.new_frame();
    }

    /// Returns the metrics of `kind` at `size` logical pixels; see
    /// [`FontSystem::metrics`](crate::FontSystem::metrics). Italics share them, as an italic with
    /// other advances is never used.
    pub(crate) fn metrics(&self, kind: FontKind, size: f32) -> Metrics {
        let key = (kind, size.to_bits());
        if let Some(&found) = self.metrics.borrow().get(&key) {
            return found;
        }
        let metrics = self.compute_metrics(kind, size);
        let mut cache = self.metrics.borrow_mut();
        if cache.len() >= METRICS_ENTRIES {
            cache.clear();
        }
        cache.insert(key, metrics);
        metrics
    }

    fn compute_metrics(&self, kind: FontKind, size: f32) -> Metrics {
        let face = self
            .fonts
            .primary_face(kind)
            .expect("the primary font is always loaded");
        let font = face.at(face.optical_size(size));
        let scale = size / face.units_per_em();
        let line = font.metrics().h_line().unwrap_or_default();
        let cell = font
            .glyph_metrics()
            .h_advance(GlyphId::new(face.glyph('0').into()))
            * scale;
        let (x_height, cap_height) = heights(&font, size);
        Metrics {
            ascent: line.ascender.to_f32() * scale,
            descent: -line.descender.to_f32() * scale,
            cell,
            x_height,
            cap_height,
        }
    }

    /// Resolves a glyph using its neighbours for ambiguous-width punctuation, except in
    /// monospaced text, which keeps its own.
    #[inline]
    pub(crate) fn lookup_run(
        &mut self,
        (kind, style, size): (FontKind, FontStyle, f32),
        context: &mut PunctuationContext<'_>,
        at: usize,
        c: char,
    ) -> Resolved {
        if contextual(c)
            && !self.fonts.monospaced(kind)
            && let Some(found) = context.glyph(&mut self.fonts, (kind, style), at, c)
        {
            return self.glyph_advance(size, c, found);
        }
        self.lookup_styled(kind, style, size, c)
    }

    /// Returns the slot, glyph and advance of `c` at `size` logical pixels, cached.
    ///
    /// Other weights use the font's own (see [`Fonts::resolve_weighted`]); when the font cannot
    /// get heavier, strokes are widened and so is the advance.
    pub(crate) fn lookup_styled(
        &mut self,
        kind: FontKind,
        style: FontStyle,
        size: f32,
        c: char,
    ) -> Resolved {
        let found = if style.step != 0 {
            self.fonts
                .resolve_weighted(kind, style.step, style.italic, c)
        } else {
            let (slot, glyph) = self.fonts.resolve(kind, style.italic, c);
            (slot, glyph, 0)
        };
        let found = self.feature_glyph_of(kind, size, c, found);
        self.glyph_advance(size, c, found)
    }

    /// Resolves `found` through the OpenType features of `kind`, if they substitute a glyph for
    /// `c` alone.
    fn feature_glyph_of(
        &mut self,
        kind: FontKind,
        size: f32,
        c: char,
        (slot, glyph, widen): (u8, u16, u8),
    ) -> (u8, u16, u8) {
        let features = self.fonts.feature_id(kind);
        if features == 0 {
            return (slot, glyph, widen);
        }
        let optical = self.optical(slot, size);
        let key = (slot, optical, features, c);
        let shaped = match self.feature_glyphs.get(&key) {
            Some(&shaped) => shaped,
            None => {
                let shaped = self.shape_single(slot, optical, features, c).unwrap_or(0);
                self.feature_glyphs.insert(key, shaped);
                shaped
            }
        };
        let glyph = if shaped == 0 { glyph } else { shaped };
        (slot, glyph, widen)
    }

    /// Returns the glyph `c` is shaped to when its kind's features replace it with a single glyph,
    /// `None` when they do not.
    fn shape_single(&mut self, slot: u8, optical: i16, features: u16, c: char) -> Option<u16> {
        let fonts = &self.fonts;
        let font = fonts.face(slot)?.at(optical);
        let settings = Settings {
            slot,
            optical,
            script: crate::text::unicode::script(c),
            rtl: false,
            ligatures: false,
            features,
        };
        let extra = fonts.feature_list(features);
        let mut text = [0u8; 4];
        let text = c.encode_utf8(&mut text);
        let (mut glyph, mut count) = (0u16, 0usize);
        self.shaper
            .shape(&font, settings, extra, text, 1.0, |_, shaped| {
                count += shaped.len();
                if let Some(&(id, ..)) = shaped.first() {
                    glyph = id;
                }
            });
        (count == 1 && glyph != 0).then_some(glyph)
    }

    fn glyph_advance(
        &mut self,
        size: f32,
        c: char,
        (slot, glyph, widen): (u8, u16, u8),
    ) -> Resolved {
        let (quarters, size) = crate::text::quantize(size);
        let key = (slot, glyph, quarters);

        if self.advances.len() >= ADVANCE_CACHE_ENTRIES && !self.advances.contains_key(&key) {
            self.advances = FastMap::default();
        }
        let font_advance = match self.advances.get(&key) {
            Some(&known) => known,
            None => {
                let optical = self.optical(slot, size);
                let advance = self.fonts.face(slot).map_or(0.0, |face| {
                    let advance = face.at(optical).glyph_metrics().h_advance(glyph.into());
                    advance * size / face.units_per_em()
                });
                self.advances.insert(key, advance);
                advance
            }
        };
        Resolved {
            slot,
            glyph,
            advance: if c.is_whitespace() {
                font_advance
            } else {
                font_advance + size * widening(widen)
            },
            font_advance,
            widen,
        }
    }

    /// Returns how glyphs of `slot` at `quarters` (physical pixels × 4) are rasterized with
    /// `antialias` onto an `opaque` background or not, and whether they are hinted.
    pub(crate) fn raster(
        &mut self,
        slot: u8,
        quarters: u32,
        antialias: TextAntialias,
        opaque: bool,
    ) -> (Raster, bool) {
        let system = match antialias {
            TextAntialias::System => self.rendering(slot, quarters),
            _ => Rendering::DEFAULT,
        };
        // Fonts' instructions run at a whole number of pixels per em: between two, they snap stems
        // as for one of them, and weights jump from size to size. Fonts also tell where their
        // instructions help: snapping wider stems to whole pixels thickens some by half.
        let whole = quarters.is_multiple_of(4);
        let hinted = self.hinting && system.hinting && whole && self.grid_fits(slot, quarters / 4);
        (antialias.raster(system, opaque), hinted)
    }

    /// Sets the desktop's settings; returns whether they changed.
    pub(crate) fn set_desktop(&mut self, settings: DesktopTextSettings) -> bool {
        if settings == self.desktop {
            return false;
        }
        self.desktop = settings;
        self.renderings.clear();
        self.last_rendering = None;
        true
    }

    /// The system's settings for drawing `slot` at `quarters`, cached.
    fn rendering(&mut self, slot: u8, quarters: u32) -> Rendering {
        if !cfg!(target_os = "linux") {
            return Rendering::desktop(self.desktop);
        }
        let key = (slot, quarters);
        if let Some((last, rendering)) = self.last_rendering
            && last == key
        {
            return rendering;
        }
        if self.renderings.len() >= RENDERING_ENTRIES {
            self.renderings.clear();
        }
        let (fonts, desktop) = (&self.fonts, self.desktop);
        let rendering = *self.renderings.entry(key).or_insert_with(|| {
            let face = fonts.face(slot);
            face.and_then(|face| fontconfig::rendering(face.font(), quarters as f32 / 4.0, desktop))
                .unwrap_or(Rendering::desktop(desktop))
        });
        self.last_rendering = Some((key, rendering));
        rendering
    }

    /// Whether the font in `slot` asks for grid fitting at `ppem`, cached.
    fn grid_fits(&mut self, slot: u8, ppem: u32) -> bool {
        let key = (slot, ppem);
        if let Some((last, fits)) = self.last_grid_fit
            && last == key
        {
            return fits;
        }
        if self.grid_fits.len() >= RENDERING_ENTRIES {
            self.grid_fits.clear();
        }
        let fonts = &self.fonts;
        let fits = *self.grid_fits.entry(key).or_insert_with(|| {
            let face = fonts.face(slot);
            grid_fits_at(face.and_then(|face| face.font().tables().gasp_data()), ppem)
        });
        self.last_grid_fit = Some((key, fits));
        fits
    }

    /// The optical-size coordinate of the face in `slot` at `size` logical pixels, cached; 0
    /// without that axis.
    pub(crate) fn optical(&mut self, slot: u8, size: f32) -> i16 {
        let Some(face) = self.fonts.face(slot).filter(|face| face.has_optical_size()) else {
            return 0;
        };
        let key = (slot, crate::text::quantize(size).0);
        if self.opticals.len() >= OPTICAL_ENTRIES && !self.opticals.contains_key(&key) {
            self.opticals.clear();
        }
        *self
            .opticals
            .entry(key)
            .or_insert_with(|| face.optical_size(size))
    }

    /// Prepares the selected font's outlines or embedded strike in baseline-relative device pixels.
    pub(crate) fn gpu_glyph(
        &mut self,
        key: GlyphKey,
        size_px: f32,
        optical_size: f32,
    ) -> Option<&crate::gpu::paths::GlyphGeometry> {
        use crate::gpu::paths::{GlyphGeometry, GlyphLayer, GlyphOutline, edges, outline_geometry};
        use zeno::PathData;
        let optical = self.optical(key.slot, optical_size);
        let face = self.fonts.face(key.slot)?;
        let make = || {
            let slant = if key.oblique {
                OBLIQUE_DEGREES.to_radians().tan()
            } else {
                0.0
            };
            let dx = f32::from(key.subpixel) / 4.0;
            let place = |path: &mut GlyphPath, shear: f32| {
                for p in &mut path.points {
                    p.x += dx + shear * p.y;
                    p.y = -p.y;
                }
            };
            let mut path = if let Some(system) = &face.system {
                let mut path = GlyphPath::default();
                system.outline(key.glyph, size_px, &mut path);
                path
            } else {
                let font = face.at(optical);
                if let Some(layers) =
                    crate::text::color::color_layers(&font, key.glyph, size_px, slant)
                {
                    let layers = layers
                        .into_iter()
                        .map(|(mut path, color)| {
                            place(&mut path, 0.0);
                            let [r, g, b, a] =
                                color.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
                            GlyphLayer::Outline {
                                outline: GlyphOutline::new(&edges(path.data().commands()), &[]),
                                color: Some(u32::from_be_bytes([a, r, g, b])),
                            }
                        })
                        .collect();
                    return outline_geometry(layers, false);
                }
                if let Some(strike) = crate::text::color::bitmap_strike(&font, key.glyph, size_px) {
                    return Some(GlyphGeometry {
                        bounds: strike.bounds,
                        system_outline: false,
                        layers: vec![GlyphLayer::Bitmap {
                            size: strike.size,
                            rgba: strike.rgba,
                        }],
                    });
                }
                let scaler = self
                    .scalers
                    .get(&font, (key.slot, optical), size_px, key.hinted);
                outline(scaler, key.glyph)?
            };
            place(&mut path, slant);
            let widen = size_px * (face.embolden + widening(key.widen));
            let widened = if widen > 0.0 {
                let mut stroke = Stroke::new(widen);
                stroke.join(Join::Miter);
                let mut widened = Vec::new();
                zeno::apply(path.data(), stroke, None, &mut widened);
                edges(widened)
            } else {
                Vec::new()
            };
            outline_geometry(
                vec![GlyphLayer::Outline {
                    outline: GlyphOutline::new(&edges(path.data().commands()), &widened),
                    color: None,
                }],
                face.system.is_some(),
            )
        };
        self.geometry
            .get_or_insert_with(
                (key, optical),
                |item| std::mem::size_of_val(item) + item.as_ref().map_or(0, GlyphGeometry::cost),
                make,
            )
            .as_ref()
    }
}

/// Returns the stroke widening, as a share of the font size, that stands for `hundreds` of
/// weight units.
pub(crate) fn widening(hundreds: u8) -> f32 {
    f32::from(hundreds) * BOLD_RATIO / 3.0
}

/// Whether a font's `gasp` table asks for grid fitting at `ppem` in antialiased text, as each
/// range up to a size tells; yes without the table. Version 1 tells it for `ClearType`'s symmetric
/// smoothing, which antialiased text follows, as on Windows; version 0 only for the older font
/// smoothing.
fn grid_fits_at(gasp: Option<&[u8]>, ppem: u32) -> bool {
    /// Grid fitting for the older font smoothing, and for `ClearType`'s symmetric smoothing.
    const GRIDFIT: u16 = 0x1;
    const SYMMETRIC_GRIDFIT: u16 = 0x4;
    let Some(gasp) = gasp else {
        return true;
    };
    let at = |i: usize| gasp.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    let (Some(version), Some(count)) = (at(0), at(2)) else {
        return true;
    };
    let bit = if version == 0 {
        GRIDFIT
    } else {
        SYMMETRIC_GRIDFIT
    };
    (0..usize::from(count))
        .map_while(|i| Some((at(4 + 4 * i)?, at(6 + 4 * i)?)))
        .find(|&(max, _)| ppem <= u32::from(max))
        .is_none_or(|(_, behavior)| behavior & bit != 0)
}

/// Returns x-height and cap height in logical pixels, measured from `x` and `H` if the OS/2 table
/// (versions 0 and 1) lacks them.
pub(crate) fn heights(font: &Font, size: f32) -> (f32, f32) {
    let metrics = font.metrics();
    let scale = size / f32::from(font.units_per_em());
    let top = |stated: Option<skrifa::raw::types::F48Dot16>, c: char| {
        if let Some(stated) = stated.map(|stated| stated.to_f32()).filter(|&h| h > 0.0) {
            return stated * scale;
        }
        let glyph = GlyphId::new(crate::text::font::glyph(font, c).into());
        font.glyph_metrics()
            .extents(glyph)
            .map_or(0.0, |ink| ink.y_bearing * scale)
    };
    (top(metrics.x_height, 'x'), top(metrics.cap_height, 'H'))
}

/// Scalers of glyph outlines, the most recently used last. A hinted one runs the font's programs
/// when made, so a few are kept.
#[derive(Default)]
struct Scalers(Vec<(ScalerKey, ScalerFont)>);

/// Slot, optical-size coordinate, pixels per em and whether hinted.
type ScalerKey = (u8, i16, u32, bool);

/// Maximum scalers kept.
const SCALERS: usize = 8;

impl Scalers {
    /// The scaler of `font`, in `slot` at `optical`, at `ppem` pixels per em.
    fn get(
        &mut self,
        font: &Font,
        (slot, optical): (u8, i16),
        ppem: f32,
        hinted: bool,
    ) -> &ScalerFont {
        let key = (slot, optical, ppem.to_bits(), hinted);
        match self.0.iter().position(|(known, _)| *known == key) {
            Some(at) => {
                let entry = self.0.remove(at);
                self.0.push(entry);
            }
            None => {
                // Hinting moves only vertical positions, keeping advances and layout.
                let options = HintOptions::auto_fallback()
                    .with_target(RasterTarget::Lcd)
                    .with_preserve_linear_metrics(true);
                let scaler = match hinted {
                    true => ScalerFont::hinted(font.clone(), ppem, options),
                    false => ScalerFont::unhinted(font.clone(), Some(ppem)),
                };
                if self.0.len() >= SCALERS {
                    self.0.remove(0);
                }
                self.0.push((key, scaler));
            }
        }
        &self.0.last().expect("just added").1
    }
}

/// The outline of `glyph` in pixels, y up; `None` if it cannot be drawn.
fn outline(scaler: &ScalerFont, glyph: u16) -> Option<GlyphPath> {
    let mut path = GlyphPath::default();
    let outline = scaler.outline(GlyphId::new(glyph.into()))?;
    outline.draw(DrawMemory::Scratch, &mut path).ok()?;
    Some(path)
}

mod ligature;

#[cfg(test)]
mod tests;
