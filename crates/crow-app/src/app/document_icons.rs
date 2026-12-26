//! 内置文档图标。按文件名选图，菜单和普通视图共用同一套规则。

use std::sync::{LazyLock, OnceLock};

use cpui_render::{Frame, Rect};
use crow_syntax::FileNames;

use super::App;
use super::icon_rasters::Icon;
use std::sync::Arc;

struct Entry {
    svg: &'static str,
    names: &'static [&'static str],
    extensions: &'static [&'static str],
}

static ENTRIES: &[Entry] = include!("../../assets/document-icons/index.rs");
static INDEX: LazyLock<FileNames<usize>> = LazyLock::new(|| {
    let mut index = FileNames::default();
    for (i, entry) in ENTRIES.iter().enumerate() {
        for &name in entry.names {
            index.insert(name, true, i);
        }
        for &ext in entry.extensions {
            index.insert(ext, false, i);
        }
    }
    index
});

fn lookup(name: &str) -> Option<usize> {
    if name.bytes().any(|b| b.is_ascii_uppercase()) {
        INDEX.get(&name.to_ascii_lowercase()).copied()
    } else {
        INDEX.get(name).copied()
    }
}

pub(super) fn builtin(index: usize) -> Option<&'static Arc<Icon>> {
    static ICONS: LazyLock<Vec<OnceLock<Option<Arc<Icon>>>>> =
        LazyLock::new(|| (0..ENTRIES.len()).map(|_| OnceLock::new()).collect());
    ICONS[index]
        .get_or_init(|| Icon::parse(ENTRIES[index].svg))
        .as_ref()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DocumentIcon(pub(crate) usize);

impl App {
    pub(crate) fn document_icon(&self, name: &str) -> Option<DocumentIcon> {
        lookup(name).map(DocumentIcon)
    }

    pub(crate) fn draw_document_icon(
        &self,
        frame: &mut Frame<'_>,
        icon: DocumentIcon,
        (cx, cy): (f32, f32),
        clip: Rect,
    ) -> bool {
        let DocumentIcon(index) = icon;
        let scale = frame.scale();
        let edge = (15.0 * scale).round().max(1.0) as u32;
        let Some(pixels) = builtin(index).and_then(|icon| icon.natural(self, edge)) else {
            return false;
        };
        let w = pixels.width as f32 / scale;
        let h = pixels.height as f32 / scale;
        let snap = |v: f32| (v * scale).round() / scale;
        let rect = Rect::new(snap(cx - w / 2.0), snap(cy - h / 2.0), w, h);
        frame.pixels_scaled(rect, pixels.width, pixels.height, &pixels.rgba, clip);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_icons_resolve_names_and_compound_extensions() {
        for (name, svg) in [
            (
                "Cargo.toml",
                include_str!("../../assets/document-icons/simple-file-toml-rust.svg"),
            ),
            (
                "Cargo.lock",
                include_str!("../../assets/document-icons/simple-lock-rust.svg"),
            ),
            (
                "Dockerfile",
                include_str!("../../assets/document-icons/docker.svg"),
            ),
            (
                ".gitignore",
                include_str!("../../assets/document-icons/git.svg"),
            ),
            (
                "README.md",
                include_str!("../../assets/document-icons/readme.svg"),
            ),
            (
                "App.VUE",
                include_str!("../../assets/document-icons/vue.svg"),
            ),
            (
                "types.D.TS",
                include_str!("../../assets/document-icons/ts-types.svg"),
            ),
        ] {
            assert_eq!(ENTRIES[lookup(name).unwrap()].svg, svg, "{name}");
        }
        assert_eq!(lookup("unknown.crowunknown"), None);
    }

    #[test]
    fn document_icons_render_at_both_scales() {
        let mut failed = Vec::new();
        for (index, entry) in ENTRIES.iter().enumerate() {
            for edge in [15, 30] {
                if !builtin(index)
                    .map(|icon| icon.mask(edge))
                    .is_some_and(|p| p.rgba.as_chunks::<4>().0.iter().any(|c| c[3] > 64))
                {
                    failed.push((entry.names.first(), entry.extensions.first(), edge));
                }
            }
        }
        assert!(failed.is_empty(), "{failed:?}");
    }
}
