//! 协议编辑的范围校验和格式化结果的应用。

use crow_core::{Change, Indent, LineEnding};
use crow_editor::normalize_newlines;
use crow_lsp::{Formatting, InteractiveRequest, PositionEncoding, Range, Request, TextEdit};
use ropey::Rope;

use super::features::Feature;
use super::*;

/// 把同一快照上的编辑换算为从后向前应用的修改，插入文字的换行统一为 `line_ending`。遇到无效或
/// 重叠的范围时拒绝整组修改。
pub(super) fn changes(
    rope: &Rope,
    encoding: PositionEncoding,
    line_ending: LineEnding,
    edits: Vec<TextEdit>,
) -> Option<Vec<Change>> {
    let mut spans: Vec<_> = edits
        .into_iter()
        .enumerate()
        .map(|(order, edit)| Some((encoding.char_range(rope, edit.range)?, order, edit.new_text)))
        .collect::<Option<_>>()?;
    spans.sort_unstable_by_key(|(span, order, _)| (span.start, *order));
    let mut end = rope.len_chars();
    let mut out = Vec::with_capacity(spans.len());
    for (span, _, inserted) in spans.into_iter().rev() {
        if span.end > end {
            return None;
        }
        end = span.start;
        let removed = rope.slice(span).to_string();
        let inserted = normalize_newlines(&inserted, line_ending.as_str()).into_owned();
        if removed != inserted {
            out.push(Change {
                start: end,
                removed,
                inserted,
            });
        }
    }
    Some(out)
}

impl App {
    /// 未配置格式化程序、也没有代码插件格式化该语言时，使用支持相应范围的语言服务器。
    pub(in crate::app) fn lsp_format(&mut self, selection: bool) -> bool {
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let supported = move |caps: &Capabilities| {
            if selection {
                caps.interactive.range_formatting
            } else {
                caps.interactive.formatting
            }
        };
        if !self.lsp_any(supported) || doc.readonly_reason().is_some() {
            return false;
        }
        let lang = doc.highlighter.language().id;
        let project = self.project_format();
        let command =
            self.configured_command(project.as_ref(), crow_editor::format::Task::Format, lang);
        if command.map(String::as_str) != Some(crow_config::AUTO_TOOL)
            || self.code_formatter(lang).is_some()
        {
            return false;
        }
        let tab_size = self.editor.active_tab_width();
        self.request_lsp(Feature::Format, move |doc, caps| {
            supported(caps).then_some(())?;
            let rope = doc.text().rope()?;
            let range = if selection {
                Some(Range {
                    start: caps.encoding.position(rope, doc.selection.from())?,
                    end: caps.encoding.position(rope, doc.selection.to())?,
                })
            } else {
                None
            };
            let options = Formatting {
                range,
                tab_size: doc.indent_size(tab_size),
                insert_spaces: matches!(doc.indent(), Indent::Spaces(_)),
            };
            Some(Request::Interactive(InteractiveRequest::Format(options)))
        })
    }

    /// 在当前版本上应用服务器返回的全部格式化修改。
    pub(super) fn lsp_format_result(
        &mut self,
        encoding: PositionEncoding,
        edits: Vec<TextEdit>,
    ) -> Option<()> {
        let doc = self.editor.active()?;
        let id = doc.id;
        let rope = doc.text().rope()?.clone();
        let changes = changes(&rope, encoding, doc.line_ending, edits)?;
        if changes.is_empty() {
            self.flash(t!("format-clean"));
        } else if !self.apply_formatted(id, &rope, changes) {
            return None;
        }
        Some(())
    }
}

#[cfg(test)]
mod tests;
