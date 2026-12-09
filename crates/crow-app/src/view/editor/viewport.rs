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
    pub(super) fn visit(
        &mut self,
        text: &impl Lines,
        key: (DocumentId, u64, usize),
        visible: Range<usize>,
        mut draw: impl FnMut(usize, usize, &str),
    ) {
        let cached_end = self.first + self.lines.len();
        if self.key != Some(key) || visible.start < self.first || visible.end > cached_end {
            self.key = Some(key);
            self.first = visible.start.saturating_sub(MARGIN);
            let end = visible.end.saturating_add(MARGIN).min(text.line_count());
            let mut used = 0;
            text.visit_lines(self.first, key.2, |line, start, content| {
                if used == self.lines.len() {
                    self.lines.push((start, content.to_owned()));
                } else {
                    let slot = &mut self.lines[used];
                    slot.0 = start;
                    slot.1.clear();
                    slot.1.push_str(content);
                }
                used += 1;
                if line + 1 >= end {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            });
            self.lines.truncate(used);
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
}
