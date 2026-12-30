//! 编辑区右侧的缩略图：按语法颜色绘制微缩字形，半透明的滑块标出当前显示的范围。
//!
//! 只绘制缩略图容纳得下的行；文档长于缩略图时，缩略图随滚动位置按比例移动。自动换行时每个显示行
//! 各占一行；按整行断开的长行只读取缩略图范围内的若干段。缓存每行的字形与语法类别，由窗口的 Frame 绘制。

use std::collections::HashMap;

use crow_editor::panes::PaneId;
use crow_syntax::{Token, TokenContext};

use super::*;

/// 微缩文字的字体大小（逻辑像素）。
const FONT_SIZE: f32 = 2.0;
/// 显示列之间的距离（逻辑像素），独立于实际字形的宽度。
const COLUMN_WIDTH: f32 = 0.75;
/// 文字左边留出的空隙（逻辑像素）。
const PAD: f32 = 4.0;
/// 滑块的圆角半径（逻辑像素）。
const SLIDER_RADIUS: f32 = 3.0;
/// 注释字形的不透明度（0 到 1）。
const COMMENT_OPACITY: f32 = 0.85;

/// 缩略图跨帧复用的内容：每个窗格可见行的字形位置与语法类别。
///
/// 字体更新时清除缓存。
#[derive(Default)]
pub(crate) struct MinimapCache {
    panes: HashMap<PaneId, MinimapRows>,
    font_revision: u64,
}

impl MinimapCache {
    /// 渲染器的字体版本为 `revision`：与缓存所依据的版本不同时（本窗口或共用字体的其他窗口改了
    /// 字体）丢弃全部内容。
    pub(crate) fn sync_fonts(&mut self, revision: u64) {
        if self.font_revision != revision {
            *self = Self {
                font_revision: revision,
                ..Self::default()
            };
        }
    }

    /// 只保留仍然存在的窗格 `alive` 的行缓存。
    pub(crate) fn retain_panes(&mut self, alive: &[PaneId]) {
        self.panes.retain(|pane, _| alive.contains(pane));
    }

    #[cfg(test)]
    pub(crate) fn prepared_rows(&self, pane: PaneId) -> Option<usize> {
        self.panes.get(&pane).map(|rows| rows.prepared)
    }
}

/// 一个窗格的缩略图行：按文档行号缓存的字形与位置。
#[derive(Default)]
struct MinimapRows {
    key: Option<RowsKey>,
    revision: u64,
    line_count: usize,
    rows: HashMap<usize, CachedRow>,
    cached_parts: usize,
    cached_bytes: usize,
    #[cfg(test)]
    prepared: usize,
}

/// 决定行内容的条件；任一项改变时缓存的行全部作废。
#[derive(PartialEq)]
struct RowsKey {
    document: crow_editor::DocumentId,
    columns: usize,
    rule: text::CellRule,
    language: &'static str,
    delimiter: Option<char>,
    /// 自动换行的（断行宽度，Tab 宽度）：改变时各行的分段随之改变。
    wrap: Option<(usize, usize)>,
    wrap_pending: bool,
}

impl MinimapRows {
    fn retain(&mut self, keep: impl Fn(usize) -> bool) {
        self.rows.retain(|&line, row| {
            if keep(line) {
                true
            } else {
                self.cached_bytes -= row.bytes();
                self.cached_parts -= row.parts.len();
                false
            }
        });
    }

    fn insert(&mut self, line: usize, row: CachedRow) {
        self.cached_bytes += row.bytes();
        self.cached_parts += row.parts.len();
        if let Some(old) = self.rows.insert(line, row) {
            self.cached_bytes -= old.bytes();
            self.cached_parts -= old.parts.len();
        }
    }

    /// 与文档 `doc` 同步：条件 `key` 改变时清空；文档改动后只丢弃从第一处改动到改动末尾的行，
    /// 行数改变时丢弃其后的全部行。
    fn sync_document(&mut self, doc: &crow_editor::Document, key: RowsKey) {
        let line_count = doc.text().line_count();
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key);
            self.rows.clear();
            self.cached_parts = 0;
            self.cached_bytes = 0;
        } else if self.revision != doc.revision {
            let start = doc.unchanged_lines_since(self.revision);
            let end = doc
                .text()
                .rope()
                .filter(|_| self.line_count == line_count)
                .zip(doc.byte_span_since(self.revision))
                .map_or(usize::MAX, |(rope, edit)| {
                    rope.byte_to_line(edit.new.end.min(rope.len_bytes()))
                });
            // 行号未改变的行可以复用。后续的词法状态在逐行绘制时另行核对。
            self.retain(|line| line < start || line > end);
        }
        self.revision = doc.revision;
        self.line_count = line_count;
    }
}

/// 一行的着色范围及各显示段的绘制内容。
struct CachedRow {
    open: Option<usize>,
    revision: u64,
    /// 折行时的字符数上限和内联提示版本，未折行时为 `None`。
    wrap: Option<(usize, u64)>,
    context: Option<TokenContext>,
    tokens: Box<[Token]>,
    first_part: usize,
    parts: Vec<Box<[MinimapGlyph]>>,
}

impl CachedRow {
    fn bytes(&self) -> usize {
        std::mem::size_of_val(self.tokens.as_ref())
            + std::mem::size_of_val(self.parts.as_slice())
            + self
                .parts
                .iter()
                .map(|p| std::mem::size_of_val(p.as_ref()))
                .sum::<usize>()
    }
}

/// 缩略图中一个字符的内容、显示列、占用列数及语法类别。
#[derive(Clone, Copy, PartialEq, Eq)]
struct MinimapGlyph {
    ch: char,
    column: u16,
    width: u8,
    kind: TokenKind,
}

/// [`MinimapRows`] 的行数回收阈值；超出时保留当前显示的行。
///
/// 远大于缩略图通常可同时显示的行数，连续滚动时不会反复清空。
const ROWS_MAX: usize = 4096;
/// 每个窗格的字形、显示段和着色范围共用的缓存预算。
const CACHE_BYTES: usize = 4 << 20;

/// 绘制缩略图；当前布局没有缩略图时不执行任何操作。
///
/// # Panics
///
/// `index` 超出 `documents` 的范围时 panic。
pub(super) fn draw_minimap(app: &mut App, frame: &mut Frame<'_>, index: usize) {
    let area = app.layout.minimap;
    if area.w <= 0.0 || area.h <= 0.0 {
        return;
    }
    let p = &*app.palette;
    let (first, slider, active) = app.minimap_view();
    let row_height = app.layout.minimap_row_height;
    let shown = app.layout.minimap_visible_rows();
    let doc = &mut app.editor.documents[index];
    let tab_width = doc.tab_width(app.editor.tab_width).max(1);
    let rule = doc.cell_rule(tab_width);
    let segments = doc.folds().segments(first, shown, doc.text().line_count());
    let delimiter = doc.delimiter();
    if delimiter.is_none()
        && let (Some(start), Some(end)) = (segments.first(), segments.last())
    {
        app.caches.highlight_pending |= !doc.prepare_highlight_range(start.start..end.end);
    }
    let language = doc.highlighter.language();

    let color = p.text.alpha(if active { 0.16 } else { 0.08 });
    frame.rect_clipped(slider, SLIDER_RADIUS, color, area);

    // 光标所在行的底色绘制在代码下方，标出光标的位置。
    let caret = doc.row_of(doc.text().line_of(doc.selection.head));
    // 行号先相减再转为 `f32`：超过 2²⁴ 的行号 `f32` 无法逐一表示。
    let row_y = |row: usize| area.y + (row as f64 - first as f64) as f32 * row_height;
    let caret = Rect::new(area.x, row_y(caret), area.w, row_height);
    frame.rect_clipped(caret, 0.0, p.accent.alpha(p.accent.a * 0.5), area);

    let font = Font::mono(FONT_SIZE.min(row_height + 0.25)).bold();
    let metrics = frame.metrics(font);
    let glyph_cell = metrics.cell;
    // 行高是整物理像素，基线也对齐后，同一个字形滚到另一行时保持相同的像素形状。
    let scale = frame.scale();
    let baseline_px = ((row_height + metrics.cap_height) * 0.5 * scale).round();
    let baseline = ((area.y * scale).round() + baseline_px) / scale - area.y;
    let row_pixels = (row_height * scale).round();
    let row_clip = |y: f32| {
        // 文字裁剪向外取整。把上下边各缩进半个物理像素，使它们稳定取整到本行边界。
        let top = ((y * scale).round() + 0.5) / scale;
        let height = (row_pixels - 1.0) / scale;
        area.intersect(Rect::new(area.x, top, area.w, height))
    };
    let columns = ((area.w - PAD) / COLUMN_WIDTH) as usize;
    let short_cap = (columns + 1) * 4;
    let large = doc.is_large();
    let (mut chars, mut tokens) = (Vec::new(), Vec::new());
    let text_x = area.x + PAD;
    let draw = |frame: &mut Frame<'_>, y: f32, glyphs: &[MinimapGlyph]| {
        let clip = row_clip(y);
        for glyph in glyphs {
            let x = text_x + f32::from(glyph.column) * COLUMN_WIDTH;
            let width = usize::from(glyph.width);
            let color = glyph.color(p);
            frame.cell_char(
                font,
                (x, y + baseline),
                glyph_cell,
                width,
                glyph.ch,
                color,
                clip,
            );
        }
    };

    let cache = &mut *app.caches.minimap.borrow_mut();
    let rows = cache.panes.entry(app.editor.panes.focused).or_default();
    rows.sync_document(
        doc,
        RowsKey {
            document: doc.id,
            columns,
            rule,
            language: language.id,
            delimiter,
            wrap: doc.wrap_width(),
            wrap_pending: doc.wrap_pending(),
        },
    );
    // 后台断行完成前各行的分段还会改变：这期间的行只绘制，不缓存。
    let keep = !doc.wrap_pending();
    if rows.cached_parts > ROWS_MAX.max(shown) || rows.cached_bytes > CACHE_BYTES {
        rows.retain(|line| segments.iter().any(|range| range.contains(&line)));
    }
    let paint = |frame: &mut Frame<'_>, parts: &[Box<[MinimapGlyph]>], top: usize| {
        for (part, ink) in parts.iter().enumerate() {
            let row = top + part;
            let y = row_y(row);
            if y + row_height <= area.y {
                continue;
            }
            if y >= area.bottom() {
                break;
            }
            draw(frame, y, ink);
        }
    };

    for range in &segments {
        for line in range.clone() {
            let top = doc.row_of(line);
            if row_y(top) >= area.bottom() {
                break;
            }
            let mut context = doc.highlighter.token_context(line);
            let open = doc.open_field(line);
            let count = doc.rows_of(line);
            let wrapped = count > 1;
            let cap = if large && !wrapped {
                short_cap
            } else {
                MAX_LINE_BYTES
            };
            let from = first.saturating_sub(top).min(count.saturating_sub(1));
            let to = (first + shown).saturating_sub(top).min(count);
            let wrap = wrapped.then(|| {
                let epoch = if doc.inlay_gaps(line).is_empty() {
                    0
                } else {
                    doc.inlay_epoch()
                };
                (doc.wrap_limit_of(line), epoch)
            });
            let row = rows
                .rows
                .get_mut(&line)
                .filter(|row| row.wrap == wrap)
                .filter(|row| {
                    row.open == open
                        && row.first_part <= from
                        && row.first_part + row.parts.len() >= to
                });
            if let Some(row) = row.as_ref()
                && row.revision == doc.revision
                && (delimiter.is_some()
                    || row.context.is_some() && context.is_none_or(|now| row.context == Some(now)))
            {
                paint(frame, &row.parts, top + row.first_part);
                continue;
            }
            let read_chars = |doc: &crow_editor::Document, chars: &mut Vec<char>| {
                let content = doc.text().line_prefix(line, cap);
                let content = content.slice();
                chars.clear();
                chars.extend(content.chars().take(MAX_LINE_CHARS + 1));
                content.len_bytes() + 3 >= cap
            };
            let capped = cap < MAX_LINE_BYTES;
            let mut clipped = capped && read_chars(doc, &mut chars);
            if delimiter.is_none() {
                if clipped {
                    if context.is_none() {
                        doc.prepare_highlight(line);
                        context = doc.highlighter.token_context(line);
                    }
                    doc.highlighter.known_tokens(line, &mut tokens);
                } else if !doc.known_highlight_tokens(line, &mut tokens) {
                    doc.highlight_tokens(line, &mut tokens);
                    context = doc.highlighter.token_context(line);
                }
            }
            // 编辑可能改变未改动行的词法范围，即使分析窗口的起点相同。
            if let Some(row) = row
                && (delimiter.is_some() || row.tokens.as_ref() == tokens)
            {
                row.revision = doc.revision;
                row.context = context;
                paint(frame, &row.parts, top + row.first_part);
                continue;
            }
            if !capped {
                clipped = read_chars(doc, &mut chars);
            }
            let long = chars.len() > MAX_LINE_CHARS || clipped;
            // 不断开的长行只需着色缩略图显示的列。
            chars.truncate(if long && !wrapped {
                columns
            } else {
                MAX_LINE_CHARS
            });
            if let Some(separator) = delimiter {
                crow_syntax::columns::column_tokens(&chars, separator, open, &mut tokens);
            }
            // 按整行断开的长行只取缩略图范围内的行内窗口，缓存可见段；着色只覆盖前
            // `MAX_LINE_CHARS` 个字符，其后按普通文本绘制。
            let window = (wrapped && long)
                .then(|| doc.line_window(line, from..to))
                .flatten();
            let (line_chars, breaks, first_part) = match &window {
                Some(w) => {
                    if w.col > 0 {
                        tokens.retain_mut(|token| {
                            token.start = token.start.saturating_sub(w.col);
                            token.end = token.end.saturating_sub(w.col);
                            token.end > 0
                        });
                    }
                    (&w.chars[..], w.breaks.clone(), w.part)
                }
                None => (
                    &chars[..],
                    fit_breaks(doc.line_breaks(line), chars.len()),
                    0,
                ),
            };
            // 不缓存的行直接逐字绘制，不必栅格化。
            let cached = keep && (delimiter.is_some() || context.is_some());
            let len = line_chars.len();
            let mut parts = Vec::with_capacity(breaks.rows());
            for part in 0..breaks.rows() {
                let range = breaks.range(part, len);
                let segment = (range.start..range.end.min(len), breaks.indent_of(part));
                let mut row_glyphs = Vec::new();
                glyphs(
                    (line_chars, &tokens),
                    segment,
                    tab_width,
                    columns,
                    |glyph| {
                        row_glyphs.push(glyph);
                    },
                );
                #[cfg(test)]
                if cached && !row_glyphs.is_empty() {
                    rows.prepared += 1;
                }
                parts.push(row_glyphs.into_boxed_slice());
            }
            paint(frame, &parts, top + first_part);
            if cached {
                rows.insert(
                    line,
                    CachedRow {
                        revision: doc.revision,
                        wrap,
                        context,
                        open,
                        tokens: if delimiter.is_none() {
                            tokens.as_slice().into()
                        } else {
                            Box::new([])
                        },
                        first_part,
                        parts,
                    },
                );
            }
        }
    }
}

impl MinimapGlyph {
    fn color(&self, palette: &Palette) -> Color {
        let color = palette.token(self.kind);
        if self.kind == TokenKind::Comment {
            color.alpha(color.a * COMMENT_OPACITY)
        } else {
            color
        }
    }
}

/// 按编辑器的显示列计算前 `columns` 列的字形位置。空白推进列号，绘制时只提交有字形的字符。
///
/// `line` 是整行的字符和词法单元，`segment` 是该显示行的字符范围和缩进（列）。
fn glyphs(
    (chars, tokens): (&[char], &[Token]),
    (range, indent): (Range<usize>, usize),
    tab_width: usize,
    columns: usize,
    mut f: impl FnMut(MinimapGlyph),
) {
    let mut behind = text::Behind::before(chars, range.start);
    let mut cell = indent;
    let mut next = tokens.partition_point(|token| token.end <= range.start);
    for (i, &c) in chars.iter().enumerate().take(range.end).skip(range.start) {
        if cell >= columns {
            break;
        }
        let column = cell;
        let width = behind.cells(c, cell, tab_width);
        cell += width;
        if width == 0 || c.is_whitespace() {
            continue;
        }
        while next < tokens.len() && tokens[next].end <= i {
            next += 1;
        }
        let kind = tokens
            .get(next)
            .filter(|token| token.start <= i)
            .map_or(TokenKind::Text, |token| token.kind);
        f(MinimapGlyph {
            ch: c,
            column: column as u16,
            width: width as u8,
            kind,
        });
    }
}
