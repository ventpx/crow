//! 大文件的视口文本副本。缓存单位是显示所需的行前缀，行号和字符位置仍由文档提供。

use std::ops::{ControlFlow, Range};

use crow_core::Lines;
use crow_editor::DocumentId;

/// 两端各留若干行，让连续滚动直接复用同一批文本。
const MARGIN: usize = 24;

#[derive(Default)]
pub(crate) struct TextViewport {
    key: Option<(DocumentId, u64, usize)>,
    first: usize,
    /// 文档内的字符起点，以及该行按读取上限截取的 UTF-8 内容。
    lines: Vec<(usize, String)>,
}

impl TextViewport {
    pub(crate) fn visit(
        &mut self,
        text: &impl Lines,
        key: (DocumentId, u64, usize),
        visible: Range<usize>,
        mut draw: impl FnMut(usize, usize, &str),
    ) {
        if visible.is_empty() {
            return;
        }
        let cached_end = self.first + self.lines.len();
        if self.key != Some(key) || visible.start < self.first || visible.end > cached_end {
            let first = visible.start.saturating_sub(MARGIN).min(text.line_count());
            let end = visible.end.saturating_add(MARGIN).min(text.line_count());
            let overlap = first.max(self.first)..end.min(cached_end);
            let keep = if self.key == Some(key) && !overlap.is_empty() {
                // 先将旧窗口中仍需要的行移到开头，原有字符串也可用于补齐两端。
                self.lines.rotate_left(overlap.start - self.first);
                overlap
            } else {
                first..first
            };
            self.lines.resize_with(end - first, Default::default);
            self.lines.rotate_right(keep.start - first);
            self.first = first;
            self.key = Some(key);
            for missing in [first..keep.start, keep.end..end] {
                if missing.is_empty() {
                    continue;
                }
                let mut next = missing.start;
                text.visit_lines(next, key.2, |line, start, content| {
                    let slot = &mut self.lines[line - first];
                    slot.0 = start;
                    slot.1.clear();
                    slot.1.push_str(content);
                    next = line + 1;
                    if next == missing.end {
                        ControlFlow::Break(())
                    } else {
                        ControlFlow::Continue(())
                    }
                });
                if next < missing.end {
                    // 读取提前结束时，只交出到第一个缺口为止的连续行。
                    self.lines.truncate(next - first);
                    break;
                }
            }
        }
        for line in visible {
            if let Some((start, content)) = self.lines.get(line - self.first) {
                draw(line, *start, content);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use ropey::Rope;

    use super::*;

    #[test]
    fn scrolling_and_edits_keep_the_correct_offsets_and_text() {
        let text = Rope::from_str(&"猫x\r\n".repeat(400));
        let mut view = TextViewport::default();
        let key = (DocumentId(1), 0, 80);
        view.visit(&text, key, 300..350, |i, start, s| {
            assert_eq!((start, s), (i * 4, "猫x"));
        });
        assert_eq!(view.first, 276);
        assert_eq!(view.lines.len(), 98);
        view.visit(&text, key, 310..360, |i, start, _| assert_eq!(start, i * 4));
        assert_eq!(view.first, 276);
        let edited = Rope::from_str("new");
        let mut seen = Vec::new();
        view.visit(&edited, (key.0, 1, 80), 0..1, |_, _, s| {
            seen.push(s.to_owned())
        });
        assert_eq!(seen, ["new"]);
    }

    #[test]
    fn overlapping_windows_only_read_missing_prefixes() {
        struct Counted {
            text: Rope,
            reads: std::cell::Cell<usize>,
        }
        impl Lines for Counted {
            fn line_count(&self) -> usize {
                self.text.line_count()
            }
            fn line_start(&self, line: usize) -> usize {
                self.text.line_start(line)
            }
            fn line_of(&self, pos: usize) -> usize {
                self.text.line_of(pos)
            }
            fn line_content(&self, line: usize) -> crow_core::Line<'_> {
                self.reads.set(self.reads.get() + 1);
                self.text.line_content(line)
            }
            fn substring(&self, from: usize, to: usize) -> String {
                self.text.substring(from, to)
            }
            fn end_pos(&self) -> usize {
                self.text.end_pos()
            }
        }

        let source: String = (0..1000).map(|i| format!("{i}猫xyz\r\n")).collect();
        let text = Counted {
            text: Rope::from_str(&source),
            reads: Default::default(),
        };
        let mut view = TextViewport::default();
        let key = (DocumentId(1), 0, 80);
        let mut check = |range: Range<usize>, key, reads| {
            text.reads.set(0);
            let mut seen = 0;
            view.visit(&text, key, range.clone(), |line, start, content| {
                assert_eq!(line, range.start + seen);
                assert_eq!(start, text.text.line_start(line));
                text.text.visit_lines(line, key.2, |_, _, expected| {
                    assert_eq!(content, expected);
                    ControlFlow::Break(())
                });
                seen += 1;
            });
            assert_eq!(seen, range.len());
            assert_eq!(text.reads.get(), reads);
        };

        check(300..350, key, 98);
        check(310..360, key, 0);
        check(325..375, key, 25);
        check(300..350, key, 25);
        check(275..375, key, 50); // 同时扩大两端
        check(900..950, key, 98);
        check(950..1001, key, 27); // 文末空行
        check(950..1001, (key.0, 1, 4), 75);
        check(950..1001, (DocumentId(2), 1, 4), 75);
    }
}
