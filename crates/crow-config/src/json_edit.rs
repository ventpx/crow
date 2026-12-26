use crate::issue::{Spot, Step};
use std::ops::Range;
use tree::Node;
pub(crate) mod complete;
pub(crate) mod tree;
/// 文本中的位置，行与列都从 0 开始，列按 Unicode 标量计。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    /// 行号。
    pub line: usize,
    /// 列号。
    pub column: usize,
}

/// 配置中的一个问题。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// 起始位置。
    pub start: Position,
    /// 结束位置，不含。
    pub end: Position,
    /// 是否为错误：条目或配置因此无效。否则是被忽略的内容。
    pub error: bool,
    /// 问题说明。
    pub message: String,
}

/// 补全结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    /// 接受候选项时替换的字节范围。
    pub range: Range<usize>,
    /// 候选项。
    pub items: Vec<CompletionItem>,
}

/// 一个补全候选项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionItem {
    /// 显示的键名或取值。
    pub label: String,
    /// 结构说明中的描述，没有时为空。
    pub detail: String,
    /// 插入的代码片段文字，`$0` 是插入后光标的位置。
    pub insert: String,
    /// 是否为取值。否则是键名。
    pub value: bool,
}
/// 字节位置与行列的换算。
pub(crate) struct Lines<'a> {
    text: &'a str,
    starts: Vec<usize>,
}

impl<'a> Lines<'a> {
    /// 记录每行起点，连续的回车和换行只计一次。
    pub(crate) fn new(text: &'a str) -> Self {
        let starts = std::iter::once(0)
            .chain(text.match_indices(['\n', '\r']).filter_map(|(at, ch)| {
                (ch == "\n" || text.as_bytes().get(at + 1) != Some(&b'\n')).then_some(at + 1)
            }))
            .collect();
        Self { text, starts }
    }

    fn line_of(&self, offset: usize) -> usize {
        self.starts.partition_point(|&start| start <= offset) - 1
    }

    fn position(&self, offset: usize) -> Position {
        let offset = offset.min(self.text.len());
        let line = self.line_of(offset);
        let start = self.starts[line];
        let column = self
            .text
            .get(start..offset)
            .map_or(0, |part| part.chars().count());
        Position { line, column }
    }

    /// 返回第 `line` 行（从 0 开始）的字节范围，不含换行符。
    fn line(&self, line: usize) -> Range<usize> {
        let line = line.min(self.starts.len() - 1);
        let start = self.starts[line];
        let end = self.text[start..]
            .find(['\r', '\n'])
            .map_or(self.text.len(), |at| start + at);
        start..end
    }

    /// 把范围截到起始行之内，没有内容时延伸到行尾。
    pub(crate) fn problem(&self, span: Range<usize>, error: bool, message: String) -> Problem {
        let line = self.line(self.line_of(span.start.min(self.text.len())));
        let start = span.start.clamp(line.start, line.end);
        let mut end = span.end.min(line.end);
        if end <= start {
            end = line.end;
        }
        Problem {
            start: self.position(start),
            end: self.position(end),
            error,
            message,
        }
    }
}

/// 把文字转成代码片段中的字面内容。
pub(crate) fn snippet_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '$' | '}' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}
pub(crate) fn locate(text: &str, tree: Option<&Node>, spot: &Spot) -> Range<usize> {
    if let Some(offset) = spot.offset {
        return tree
            .and_then(|tree| key_at(tree, offset))
            .unwrap_or(offset..offset);
    }
    let Some(mut node) = tree else {
        return 0..0;
    };
    for (index, step) in spot.steps.iter().enumerate() {
        let last = index + 1 == spot.steps.len();
        node = match step {
            Step::Key(key) => {
                let Some(member) = node.member(key) else {
                    break;
                };
                match &member.value {
                    Some(value) if !(last && spot.key) => value,
                    _ => return member.key_start..member.key_end,
                }
            }
            Step::Index(at) => match node.items().and_then(|items| items.get(*at)) {
                Some(item) => item,
                None => break,
            },
        };
        if last
            && let Some(needle) = &spot.needle
            && let Some(at) = text
                .get(node.start..node.end)
                .and_then(|raw| raw.find(needle))
        {
            let start = node.start + at;
            return start..start + needle.len();
        }
    }
    node.start..node.end
}

/// 返回从字节位置 `offset` 开始的键的范围。
fn key_at(node: &Node, offset: usize) -> Option<Range<usize>> {
    if let Some(members) = node.members() {
        return members.iter().find_map(|member| {
            if member.key_start == offset {
                return Some(member.key_start..member.key_end);
            }
            key_at(member.value.as_ref()?, offset)
        });
    }
    node.items()?.iter().find_map(|item| key_at(item, offset))
}
