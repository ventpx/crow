//! Per-terminal paste attachments and hover matching. A pasted image is linked
//! only to its own path or to a new image marker observed after that paste.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crow_preview::image::{self, Pixels};
use crow_pty::protocol::Line;

use super::tab::{Point, TermTab, col_at, logical_text};
use super::*;
use crate::app::editor::clipboard::ClipImage;

const MAX_ATTACHMENTS: usize = 8;
const MAX_CAPTURE_JOBS: usize = 2;
const THUMBNAIL_EDGE: u32 = 512;
const MAX_PNG_BYTES: usize = 16 << 20;
const MARKER_WAIT: Duration = Duration::from_secs(8);
const REDRAW_GRACE: Duration = Duration::from_millis(500);
const PREVIEW_TTL: Duration = Duration::from_secs(30 * 60);
const SCAN_ROWS: usize = 128;
const WRAPPED_ROWS: usize = 16;
const MAX_LINE_BYTES: usize = 16 << 10;

/// The thumbnail of a successfully captured clipboard image.
pub(crate) struct PasteAttachment {
    /// Monotonic identity unique to a captured image within this process.
    pub id: u64,
    /// Small, decoded image retained independently of the pasted file.
    pub pixels: Arc<Pixels>,
}

struct Entry {
    id: u64,
    started: Instant,
    attachment: Option<PasteAttachment>,
    path: Option<(String, String)>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum MarkerKey {
    Numbered(u32),
    Agy(u64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Marker {
    at: Point,
    end: Point,
    key: MarkerKey,
}

struct Bound {
    marker: Marker,
    id: u64,
    hidden: Option<Instant>,
}

#[derive(Default)]
pub(super) struct Attachments {
    captures: Vec<u64>,
    entries: VecDeque<Entry>,
    pending: VecDeque<u64>,
    observed: Vec<Marker>,
    baseline: Vec<Marker>,
    bound: Vec<Bound>,
    deletion: Option<(Instant, Marker)>,
}

impl Attachments {
    fn prune(&mut self, now: Instant) {
        self.entries
            .retain(|entry| now.saturating_duration_since(entry.started) < PREVIEW_TTL);
        let get = |id| self.entries.iter().find(|entry| entry.id == id);
        self.bound.retain(|bound| {
            get(bound.id).is_some()
                && bound
                    .hidden
                    .is_none_or(|at| now.saturating_duration_since(at) < REDRAW_GRACE)
        });
        self.pending.retain(|id| {
            get(*id).is_some_and(|entry| now.saturating_duration_since(entry.started) < MARKER_WAIT)
        });
    }

    fn begin(&mut self, rows: &[Line], first: u64, cursor: u16, now: Instant, marker: bool) -> u64 {
        self.prune(now);
        if marker {
            if self.pending.is_empty() {
                self.baseline.clear();
            }
            self.observed = screen_markers(rows, first, cursor);
            for mark in self
                .observed
                .iter()
                .copied()
                .chain(self.bound.iter().map(|bound| bound.marker))
            {
                if self.baseline.len() == SCAN_ROWS {
                    break;
                }
                if !self.baseline.contains(&mark) {
                    self.baseline.push(mark);
                }
            }
        }
        self.discard_hidden();
        if self.entries.len() == MAX_ATTACHMENTS
            && let Some(old) = self.entries.pop_front()
        {
            self.bound.retain(|bound| bound.id != old.id);
            self.pending.retain(|id| *id != old.id);
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        self.entries.push_back(Entry {
            id,
            started: now,
            attachment: None,
            path: None,
        });
        if marker {
            self.pending.push_back(id);
        }
        id
    }

    fn finish(
        &mut self,
        id: u64,
        pixels: Option<Arc<Pixels>>,
        path: Option<(String, String)>,
    ) -> bool {
        self.prune(Instant::now());
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) else {
            return false;
        };
        let Some(pixels) = pixels else {
            self.entries.retain(|entry| entry.id != id);
            self.pending.retain(|pending| *pending != id);
            self.bound.retain(|bound| bound.id != id);
            return false;
        };
        entry.attachment = Some(PasteAttachment { id, pixels });
        entry.path = path;
        true
    }

    pub(super) fn frame(
        &mut self,
        rows: &[Line],
        first: u64,
        history_start: u64,
        cursor: u16,
        reset: bool,
        reflow: bool,
    ) {
        if self.entries.is_empty() {
            return;
        }
        self.prune(Instant::now());
        if reset {
            // A clear, reflow or screen switch can reuse the same absolute
            // coordinates for unrelated output.
            self.bound.clear();
            self.pending.clear();
            self.observed.clear();
            self.baseline.clear();
            self.deletion = None;
            return;
        }
        let valid_start = if reflow { first } else { history_start };
        self.bound
            .retain(|bound| bound.marker.at.line >= valid_start);
        if self.bound.is_empty() && self.pending.is_empty() {
            return;
        }
        let (start, limit) = scan_range(rows.len(), cursor);
        let scanned = first + start as u64..first + limit as u64;
        let current = screen_markers(rows, first, cursor);
        if self.reconcile_deletion(&current) {
            self.observed = current;
            return;
        }
        let now = Instant::now();
        for bound in &mut self.bound {
            if !scanned.contains(&bound.marker.at.line) {
                continue;
            }
            if current.contains(&bound.marker) {
                bound.hidden = None;
                continue;
            }
            if self.pending.is_empty() {
                let same = |marker: &&Marker| marker.key == bound.marker.key;
                let mut moved = current.iter().filter(same);
                if self.observed.iter().filter(same).count() <= 1
                    && let (Some(next), None) = (moved.next(), moved.next())
                    && next.at.line.abs_diff(bound.marker.at.line) <= WRAPPED_ROWS as u64
                {
                    bound.marker = *next;
                    bound.hidden = None;
                    continue;
                }
            }
            bound.hidden.get_or_insert(now);
        }

        if !self.pending.is_empty() {
            for marker in &current {
                let seen = self.observed.iter().chain(&self.baseline);
                if seen.clone().any(|old| old == marker)
                    || seen
                        .filter(|old| old.key == marker.key)
                        .any(|old| !current.contains(old))
                {
                    continue;
                }
                let Some(id) = self.pending.pop_front() else {
                    break;
                };
                self.bound.push(Bound {
                    marker: *marker,
                    id,
                    hidden: None,
                });
                if self.baseline.len() < SCAN_ROWS {
                    self.baseline.push(*marker);
                }
            }
        }
        self.observed = current;
    }

    fn discard_hidden(&mut self) {
        self.bound.retain(|bound| bound.hidden.is_none());
        self.deletion = None;
    }

    fn note_delete(&mut self, point: Point, backwards: bool) {
        let Some(col) = (if backwards {
            point.col.checked_sub(1)
        } else {
            Some(point.col)
        }) else {
            return;
        };
        let at = Point { col, ..point };
        self.deletion = self
            .bound
            .iter()
            .find(|bound| {
                bound.hidden.is_none() && (bound.marker.at..bound.marker.end).contains(&at)
            })
            .map(|bound| (Instant::now(), bound.marker));
    }

    fn reconcile_deletion(&mut self, current: &[Marker]) -> bool {
        let Some((at, removed)) = self.deletion else {
            return false;
        };
        if at.elapsed() >= MARKER_WAIT {
            self.deletion = None;
            return false;
        }
        if self.observed.len().checked_sub(1) != Some(current.len()) {
            return false;
        }
        self.deletion = None;
        let sorted = |iter: &mut dyn Iterator<Item = MarkerKey>| {
            let mut numbers: Vec<_> = iter.collect();
            numbers.sort_unstable();
            numbers
        };
        let expected = |marker: &Marker, renumber: bool| {
            if renumber
                && let (MarkerKey::Numbered(number), MarkerKey::Numbered(deleted)) =
                    (marker.key, removed.key)
                && number > deleted
                && self
                    .bound
                    .iter()
                    .any(|bound| bound.marker == *marker && bound.hidden.is_none())
            {
                MarkerKey::Numbered(number - 1)
            } else {
                marker.key
            }
        };
        let others: Vec<_> = self
            .observed
            .iter()
            .copied()
            .filter(|marker| *marker != removed)
            .collect();
        if others.len() != current.len() {
            return false;
        }
        let actual = sorted(&mut current.iter().map(|marker| marker.key));
        let fits = |renumber| {
            sorted(&mut others.iter().map(|marker| expected(marker, renumber))) == actual
        };
        let renumber = !fits(false);
        if renumber && !fits(true) {
            return false;
        }
        let mut replacements = Vec::new();
        for (index, marker) in others.iter().enumerate() {
            let key = expected(marker, renumber);
            let preceding = others[..index]
                .iter()
                .filter(|old| expected(old, renumber) == key)
                .count();
            if let Some(next) = current.iter().filter(|at| at.key == key).nth(preceding) {
                replacements.push((*marker, *next));
            }
        }
        self.bound.retain_mut(|bound| {
            if bound.marker == removed {
                return false;
            }
            if let Some((_, new)) = replacements.iter().find(|(old, _)| *old == bound.marker) {
                bound.marker = *new;
                bound.hidden = None;
            }
            true
        });
        true
    }

    fn image_at(&self, tab: &TermTab, point: Point) -> Option<(&PasteAttachment, Range<usize>)> {
        let row = tab.line(point.line)?;
        let mut first = point.line;
        let mut last = point.line;
        for _ in 0..WRAPPED_ROWS {
            let Some(above) = first.checked_sub(1) else {
                break;
            };
            if !tab.line(above).is_some_and(|line| line.wrapped) {
                break;
            }
            first = above;
        }
        for _ in 0..WRAPPED_ROWS {
            if !tab.line(last).is_some_and(|line| line.wrapped) || tab.line(last + 1).is_none() {
                break;
            }
            last += 1;
        }
        let logical =
            LogicalLine::from_rows(first, (first..=last).map_while(|line| tab.line(line)))?;
        let bytes = logical.row_bytes(point.line)?;
        let row_text = logical_text(row);
        let columns = |start: usize, end: usize| {
            let start = start.max(bytes.start);
            let end = end.min(bytes.end);
            (start < end)
                .then(|| col_at(row_text, start - bytes.start)..col_at(row_text, end - bytes.start))
        };
        let active = |entry: &&Entry| entry.started.elapsed() < PREVIEW_TTL;
        for entry in self.entries.iter().rev().filter(active) {
            let (Some((path, quoted)), Some(attachment)) = (&entry.path, &entry.attachment) else {
                continue;
            };
            for text in [path, quoted] {
                for (start, value) in logical.text.match_indices(text) {
                    let end = start + value.len();
                    if path_boundary(&logical.text[..start], &logical.text[end..])
                        && let Some(cols) =
                            columns(start, end).filter(|cols| cols.contains(&point.col))
                    {
                        return Some((attachment, cols));
                    }
                }
            }
        }
        for (start, end, key) in markers(&logical.text) {
            let Some(cols) = columns(start, end).filter(|cols| cols.contains(&point.col)) else {
                continue;
            };
            let marker = logical.marker(start, end, key)?;
            let bound = self
                .bound
                .iter()
                .find(|bound| bound.marker == marker && bound.hidden.is_none())?;
            let attachment = self
                .entries
                .iter()
                .filter(active)
                .find(|entry| entry.id == bound.id)?
                .attachment
                .as_ref()?;
            return Some((attachment, cols));
        }
        None
    }
}

fn path_boundary(before: &str, after: &str) -> bool {
    let boundary = |c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '\'' | '"' | '`' | '[' | ']' | '(' | ')' | '<' | '>' | ',' | ';' | '|'
            )
    };
    before.chars().next_back().is_none_or(boundary) && after.chars().next().is_none_or(boundary)
}

struct LogicalLine {
    first: u64,
    /// Start byte of each physical row, followed by the total length.
    offsets: Vec<usize>,
    text: String,
}

impl LogicalLine {
    fn from_rows<'a>(first: u64, rows: impl IntoIterator<Item = &'a Line>) -> Option<Self> {
        let mut line = Self {
            first,
            offsets: vec![0],
            text: String::new(),
        };
        for row in rows {
            let text = logical_text(row);
            if line.text.len() + text.len() > MAX_LINE_BYTES {
                return None;
            }
            line.text.push_str(text);
            line.offsets.push(line.text.len());
        }
        Some(line)
    }

    fn row_bytes(&self, row: u64) -> Option<Range<usize>> {
        let start = usize::try_from(row.checked_sub(self.first)?).ok()?;
        Some(*self.offsets.get(start)?..*self.offsets.get(start + 1)?)
    }

    fn marker(&self, start: usize, end: usize, key: MarkerKey) -> Option<Marker> {
        let at = self.point(start)?;
        let mut end = self.point(end - 1)?;
        end.col += 1;
        Some(Marker { at, end, key })
    }

    fn point(&self, byte: usize) -> Option<Point> {
        let row = self
            .offsets
            .partition_point(|&offset| offset <= byte)
            .checked_sub(1)?;
        let start = self.offsets[row];
        Some(Point {
            line: self.first + row as u64,
            col: col_at(&self.text[start..byte], byte - start),
        })
    }
}

// agy 没有附件编号。用大小和 MIME 类型区分同一位置更新的摘要，忽略展开按钮的变化。
fn agy_marker(text: &str) -> Option<(usize, usize, MarkerKey)> {
    use std::hash::{DefaultHasher, Hash, Hasher};

    let (prefix, rest) = text.split_once("1 media attached (file, ")?;
    if !prefix
        .chars()
        .all(|c| c.is_whitespace() || matches!(c, '▸' | '▶' | '▾' | '▼' | '📎' | '\u{fe0f}'))
    {
        return None;
    }
    let (details, hint) = rest.split_once(')')?;
    let (size, subtype) = details.split_once(", image/")?;
    if !size.starts_with(|c: char| c.is_ascii_digit())
        || subtype.is_empty()
        || !subtype
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".+-".contains(&c))
    {
        return None;
    }
    let mut hash = DefaultHasher::new();
    details.hash(&mut hash);
    let end = if hint.trim() == "(ctrl+o to expand)" {
        text.trim_end().len()
    } else {
        text.len() - hint.len()
    };
    Some((
        text.len() - text.trim_start().len(),
        end,
        MarkerKey::Agy(hash.finish()),
    ))
}

fn markers(text: &str) -> impl Iterator<Item = (usize, usize, MarkerKey)> + '_ {
    text.match_indices("[Image #")
        .filter_map(|(start, prefix)| {
            let digits = &text[start + prefix.len()..];
            let end = digits
                .bytes()
                .take(10)
                .take_while(u8::is_ascii_digit)
                .count();
            if digits.as_bytes().get(end) != Some(&b']') {
                return None;
            }
            let number = digits[..end].parse::<u32>().ok().filter(|&n| n > 0)?;
            Some((
                start,
                start + prefix.len() + end + 1,
                MarkerKey::Numbered(number),
            ))
        })
        .chain(agy_marker(text))
}

fn scan_range(rows: usize, cursor: u16) -> (usize, usize) {
    let position = usize::from(cursor).min(rows);
    let start = position
        .saturating_sub(SCAN_ROWS / 2)
        .min(rows.saturating_sub(SCAN_ROWS));
    (start, (start + SCAN_ROWS).min(rows))
}

fn screen_markers(rows: &[Line], first: u64, cursor: u16) -> Vec<Marker> {
    let (from, end) = scan_range(rows.len(), cursor);
    let mut sites = Vec::new();
    let mut start = from;
    while start < end {
        let mut limit = start + 1;
        while limit < end && rows[limit - 1].wrapped {
            limit += 1;
        }
        if let Some(logical) = LogicalLine::from_rows(first + start as u64, &rows[start..limit]) {
            for (start, end, key) in markers(&logical.text) {
                if let Some(marker) = logical.marker(start, end, key) {
                    sites.push(marker);
                }
                if sites.len() == SCAN_ROWS {
                    return sites;
                }
            }
        }
        start = limit;
    }
    sites
}

impl TermTab {
    /// Returns an image reference and the relevant columns of its marker or path.
    pub(crate) fn paste_attachment_at(
        &self,
        line: u64,
        col: usize,
    ) -> Option<(&PasteAttachment, Range<usize>)> {
        if self.attachments.entries.is_empty() {
            return None;
        }
        self.attachments.image_at(self, Point { line, col })
    }

    pub(super) fn begin_paste_attachment(&mut self, marker: bool) -> u64 {
        self.attachments.begin(
            &self.rows,
            self.history.1,
            self.cursor.row,
            Instant::now(),
            marker,
        )
    }

    pub(super) fn complete_paste_attachment(
        &mut self,
        id: u64,
        pixels: Option<Arc<Pixels>>,
        path: Option<(String, String)>,
    ) -> bool {
        self.attachments.finish(id, pixels, path)
    }

    pub(super) fn remember_pasted_path(
        &mut self,
        path: String,
        quoted: String,
        preview: Option<Arc<Pixels>>,
        marker: bool,
    ) {
        if preview.is_some() {
            let id = self.begin_paste_attachment(marker);
            self.complete_paste_attachment(id, preview, Some((path, quoted)));
        }
    }
}

pub(super) fn thumbnail(png: &[u8]) -> Option<Arc<Pixels>> {
    if png.len() > MAX_PNG_BYTES {
        return None;
    }
    image::decode_thumbnail(png, THUMBNAIL_EDGE)
        .ok()
        .map(Arc::new)
}

fn clipboard_thumbnail(image: ClipImage) -> Option<Arc<Pixels>> {
    let (width, height, bytes) = match image {
        ClipImage::Png(png) => return thumbnail(&png),
        ClipImage::Rgba {
            width,
            height,
            bytes,
        } => (width, height, bytes),
    };
    if width.checked_mul(height)?.checked_mul(4)? != bytes.len() || width == 0 || height == 0 {
        return None;
    }
    let (width, height) = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
    let edge = width.max(height);
    if edge <= THUMBNAIL_EDGE {
        return Some(Arc::new(Pixels {
            width,
            height,
            rgba: bytes,
        }));
    }
    let scale =
        |size| ((u64::from(size) * u64::from(THUMBNAIL_EDGE) / u64::from(edge)) as u32).max(1);
    let output = (scale(width), scale(height));
    let rgba = cpui_render::Renderer::resample_rgba(
        (width, height),
        output,
        &bytes,
        cpui_render::gpu::ImageFilter::Area,
    )
    .ok()?;
    Some(Arc::new(Pixels {
        width: output.0,
        height: output.1,
        rgba,
    }))
}

impl App {
    /// Follow the actual input bytes, leaving the client's native paste and delete shortcuts intact.
    pub(super) fn track_terminal_image_input(&mut self, bytes: &[u8]) {
        if matches!(
            bytes,
            b"\x08" | b"\x7f" | b"\x1b[3~" | b"\x1b[127u" | b"\x1b[57349u"
        ) {
            if let Some(tab) = self.terminal.tab_mut() {
                let point = Point {
                    line: tab.history.1 + u64::from(tab.cursor.row),
                    col: usize::from(tab.cursor.col),
                };
                let backwards = !matches!(bytes, b"\x1b[3~" | b"\x1b[57349u");
                tab.attachments.note_delete(point, backwards);
            }
        } else if matches!(
            bytes,
            b"\x16"
                | b"\x1bv"
                | b"\x1b\x16"
                | b"\x1b[118;3u"
                | b"\x1b[118;5u"
                | b"\x1b[118;7u"
                | b"\x1b[27;5;118~"
                | b"\x1b[200~\x1b[201~"
        ) {
            if self.terminal.client.is_some() {
                self.note_forwarded_image_paste();
            }
        } else if !bytes.is_empty()
            && let Some(tab) = self.terminal.tab_mut()
        {
            tab.attachments.discard_hidden();
        }
    }

    /// Capture a local clipboard image without altering the terminal's key bytes.
    fn note_forwarded_image_paste(&mut self) {
        if self.terminal_at_prompt() {
            return;
        }
        // Native paste shortcuts read the clipboard independently of bracketed text paste.
        let Some(tab) = self.terminal.tab().filter(|tab| {
            tab.ended.is_none()
                && tab.attachments.captures.len() < MAX_CAPTURE_JOBS
                && super::paste::can_preview_native_paste(tab)
        }) else {
            return;
        };
        let id = tab.id;
        if self.clipboard_text().is_some_and(|text| !text.is_empty())
            || !self.clipboard.files().is_empty()
        {
            return;
        }
        let Some(image) = self.clipboard.image() else {
            return;
        };
        let Some(tab) = self.terminal.tab_mut() else {
            return;
        };
        let attachment = tab.begin_paste_attachment(true);
        tab.attachments.captures.push(attachment);
        let task = move || clipboard_thumbnail(image);
        if let Some(proxy) = self.link.proxy.clone() {
            crow_editor::background::spawn(move || {
                let _ = proxy.send_event(UserEvent::TerminalImageCaptured(id, attachment, task()));
            });
        } else {
            self.terminal_image_captured(id, attachment, task());
        }
    }

    /// A worker finished making a thumbnail for a passively captured clipboard paste.
    pub(crate) fn terminal_image_captured(
        &mut self,
        id: u16,
        attachment: u64,
        pixels: Option<Arc<Pixels>>,
    ) {
        let Some(group) = self.terminal.group_of(id) else {
            return;
        };
        self.with_terminal_group(group, |app| {
            let Some(tab) = app.terminal.by_id(id) else {
                return;
            };
            let Some(job) = tab
                .attachments
                .captures
                .iter()
                .position(|&id| id == attachment)
            else {
                return;
            };
            tab.attachments.captures.swap_remove(job);
            if tab.complete_paste_attachment(attachment, pixels, None) {
                app.request_redraw();
            }
        });
    }
}

#[cfg(test)]
mod tests;
