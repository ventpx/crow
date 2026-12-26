use super::tree::{Member, Value};
use std::ops::Range;
pub(crate) enum Parent<'a> {
    Member(&'a Member),
    Array,
}

pub(crate) struct Cursor<'a> {
    pub path: Vec<Parent<'a>>,
    pub range: Range<usize>,
    pub object: Option<(&'a [Member], Option<usize>, bool)>,
}

/// 沿光标所在的嵌套结构定位待补全的键或值。
pub(crate) fn cursor<'a>(
    root: &'a super::tree::Node,
    text: &str,
    offset: usize,
) -> Option<Cursor<'a>> {
    let mut node = root;
    let mut path = Vec::new();
    loop {
        match &node.value {
            Value::Object(members, _) => {
                if !node.contains(offset) {
                    return None;
                }
                let mut next = None;
                for (index, member) in members.iter().enumerate() {
                    if member.key_contains(offset) {
                        // 未闭合的键一直读到行尾，只替换光标之前的部分。
                        let end = if member.quoted == Some(false) {
                            offset
                        } else {
                            member.key_end
                        };
                        let range = member.key_start..end;
                        let colon = member.colon.is_some();
                        return Some(Cursor {
                            path,
                            range,
                            object: Some((members, Some(index), colon)),
                        });
                    }
                    if let Some(value) = member.value.as_ref().filter(|v| v.contains(offset)) {
                        next = Some((index, value));
                        break;
                    }
                }
                let Some((index, value)) = next else {
                    if let Some(member) = awaiting_value(text, members, offset) {
                        path.push(Parent::Member(member));
                        return Some(Cursor {
                            path,
                            range: offset..offset,
                            object: None,
                        });
                    }
                    return Some(Cursor {
                        path,
                        range: offset..offset,
                        object: Some((members, None, false)),
                    });
                };
                path.push(Parent::Member(&members[index]));
                node = value;
            }
            Value::Array(items, _) => {
                if !node.contains(offset) {
                    return None;
                }
                path.push(Parent::Array);
                match items.iter().find(|item| item.contains(offset)) {
                    Some(item) => {
                        node = item;
                    }
                    None => {
                        return Some(Cursor {
                            path,
                            range: offset..offset,
                            object: None,
                        });
                    }
                }
            }
            Value::String(_, false) => {
                return Some(Cursor {
                    path,
                    range: node.start..offset,
                    object: None,
                });
            }
            Value::String(..) | Value::Word => {
                return Some(Cursor {
                    path,
                    range: node.start..node.end,
                    object: None,
                });
            }
        }
    }
}

/// 光标前最近的成员已有冒号而没有值，且两者之间只有空白时返回该成员。
fn awaiting_value<'a>(text: &str, members: &'a [Member], offset: usize) -> Option<&'a Member> {
    let member = members
        .iter()
        .rev()
        .find(|member| member.key_start < offset)?;
    let colon = member.colon?;
    let between = text.get(colon + 1..offset)?;
    (member.value.is_none() && colon < offset && between.trim().is_empty()).then_some(member)
}
