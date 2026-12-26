/// 配置路径中的一步。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    /// 对象的键。
    Key(String),
    /// 数组的序号，从 0 开始。
    Index(usize),
}

/// 问题在配置中的位置。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Spot {
    /// 从配置顶层起的路径。
    pub steps: Vec<Step>,
    /// 是否指向路径最后一个键本身，而不是它的值。
    pub key: bool,
    /// 值为字符串时要标出的其中一段文字。
    pub needle: Option<String>,
    /// 直接给出的字节偏移，用于无法按路径定位的问题。
    pub offset: Option<usize>,
}
pub(crate) fn display(steps: &[Step]) -> String {
    let mut out = String::new();
    for step in steps {
        match step {
            Step::Key(key) => {
                if !out.is_empty() {
                    out.push('.');
                }
                out.push_str(key);
            }
            Step::Index(index) => out.push_str(&format!("[{}]", index + 1)),
        }
    }
    out
}

pub(crate) fn suggestion(
    key: &str,
    allowed: impl IntoIterator<Item = &'static str>,
) -> Option<&'static str> {
    let lower = key.to_ascii_lowercase();
    allowed
        .into_iter()
        .filter(|name| lower.len().abs_diff(name.len()) <= 2 || !key.is_ascii())
        .map(|name| (distance(&lower, &name.to_ascii_lowercase()), name))
        .filter(|(distance, name)| *distance <= 2.min(name.len() / 2))
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, name)| name)
}

/// 两段文字按字符计的编辑距离。
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, left) in a.chars().enumerate() {
        let mut previous = row[0];
        row[0] = i + 1;
        for (j, right) in b.iter().enumerate() {
            let current = row[j + 1];
            row[j + 1] = (previous + usize::from(left != *right))
                .min(row[j] + 1)
                .min(current + 1);
            previous = current;
        }
    }
    row[b.len()]
}
