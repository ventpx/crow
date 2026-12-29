//! 标签的显示名称：同名标签的上级目录标注，以及用于选择图标的文件名。

use std::borrow::Cow;
use std::path::Path;

fn parents(path: &Path) -> Vec<Cow<'_, str>> {
    path.parent()
        .map(|dir| dir.iter().map(|c| c.to_string_lossy()).collect())
        .unwrap_or_default()
}

fn common_suffix(a: &[Cow<'_, str>], b: &[Cow<'_, str>]) -> usize {
    a.iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(a, b)| a == b)
        .count()
}

fn folder_label(dirs: &[Cow<'_, str>], shared: usize) -> Option<String> {
    let name = dirs[dirs.len().saturating_sub(shared + 1)..].join("/");
    if name.starts_with('/') {
        let trimmed = name.trim_start_matches('/');
        return (!trimmed.is_empty()).then(|| trimmed.to_owned());
    }
    (!name.is_empty()).then_some(name)
}

/// 同名文件按从最近到最远的目录排序。最长相同后缀一定出现在相邻项之间，
/// 因此每条路径只拆一次，再按原标签下标写回最短的可区分目录。
pub(crate) fn tab_folders(
    docs: &[crow_editor::Document],
    names: &[Cow<'_, str>],
) -> Vec<Option<String>> {
    let mut counts = std::collections::HashMap::<&str, usize>::with_capacity(names.len());
    for name in names {
        *counts.entry(name).or_default() += 1;
    }
    let mut paths: Vec<_> = docs
        .iter()
        .zip(names)
        .enumerate()
        .filter_map(|(i, (doc, name))| {
            let path = doc.path.as_deref()?;
            (counts[name.as_ref()] > 1).then(|| (name, parents(path), i))
        })
        .collect();
    paths.sort_unstable_by(|a, b| {
        a.0.cmp(b.0)
            .then_with(|| a.1.iter().rev().cmp(b.1.iter().rev()))
    });
    let mut folders = vec![None; docs.len()];
    for group in paths.chunk_by(|a, b| a.0 == b.0) {
        if group.len() < 2 {
            continue;
        }
        let mut left = 0;
        for (i, (_, dirs, index)) in group.iter().enumerate() {
            let right = group
                .get(i + 1)
                .map_or(0, |next| common_suffix(dirs, &next.1));
            folders[*index] = folder_label(dirs, left.max(right));
            left = right;
        }
    }
    folders
}

/// 标签列表菜单按需查询单个标签。
pub(crate) fn tab_folder(docs: &[crow_editor::Document], index: usize) -> Option<String> {
    let doc = docs.get(index)?;
    let dirs = parents(doc.path.as_deref()?);
    let name = doc.name();
    let shared = docs
        .iter()
        .filter(|d| d.id != doc.id && d.name() == name)
        .filter_map(|d| d.path.as_deref())
        .map(|path| common_suffix(&dirs, &parents(path)))
        .max()?;
    folder_label(&dirs, shared)
}

/// 返回用于选择标签图标的文件名，标签栏与标签列表菜单共用。
///
/// 差异标签取所比较的文件名；其余标签的标题可能带有「· 差异」「· 提交号」等后缀，
/// 按完整标题无法识别类型，因此取「·」之前的部分。
pub(crate) fn tab_icon_name(doc: &crow_editor::Document) -> String {
    doc.diff
        .as_deref()
        .and_then(crow_editor::diff_view::DiffView::file_path)
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| {
            let name = doc.name();
            name.split(" · ").next().unwrap_or(&name).to_owned()
        })
}
