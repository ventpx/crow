//! 短时文件撤销。只在本机同一项目内生效，不在通知历史或磁盘上保留文件副本。
use super::*;
use crow_backend::fs::local_file_id;
use crow_config::files::canonicalize;
use crow_i18n::t;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

type Identity = (u64, u64);
const MAX_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, PartialEq)]
pub struct FileUndo {
    path: PathBuf,
    parent: Identity,
    original: Identity,
    meta: crow_backend::fs::Metadata,
    action: Restore,
}

#[derive(PartialEq)]
enum Restore {
    Move(PathBuf),
    Trash(Vec<u8>, fs::Permissions),
}

impl std::fmt::Debug for Restore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Move(to) => f.debug_tuple("Move").field(to).finish(),
            Self::Trash(bytes, _) => f.debug_tuple("Trash").field(&bytes.len()).finish(),
        }
    }
}

impl FileUndo {
    fn prepare(path: &Path, dest: Option<&Path>) -> Option<Self> {
        if crate::system::has_no_trash(path, cfg!(windows)) {
            return None;
        }
        let meta = crow_backend::fs::symlink_metadata(path).ok()?;
        let original = local_file_id(path)?;
        let parent = local_file_id(path.parent()?)?;
        let action = if let Some(dir) = dest {
            if !(meta.is_file() || meta.is_dir())
                || dir.starts_with(path)
                || local_file_id(dir)?.0 != original.0
            {
                return None;
            }
            let to = dir.join(path.file_name()?);
            if !crate::system::is_gone(&to) {
                return None;
            }
            Restore::Move(to)
        } else {
            if !meta.is_file() || meta.len > MAX_BYTES || meta.readonly {
                return None;
            }
            let handle = crow_backend::fs::open(path, 0).ok()?.into_handle();
            let file = handle.local_file()?;
            let permissions = file.metadata().ok()?.permissions();
            let mut data = Vec::new();
            file.take(MAX_BYTES + 1).read_to_end(&mut data).ok()?;
            if data.len() as u64 != meta.len {
                return None;
            }
            Restore::Trash(data, permissions)
        };
        let undo = Self {
            path: path.to_owned(),
            parent,
            original,
            meta,
            action,
        };
        undo.matches(path).then_some(undo)
    }

    fn matches(&self, path: &Path) -> bool {
        local_file_id(path) == Some(self.original)
            && crow_backend::fs::symlink_metadata(path).ok() == Some(self.meta)
    }

    fn restore(&self) -> io::Result<()> {
        let parent = self.path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        if local_file_id(parent) != Some(self.parent) {
            return Err(io::ErrorKind::NotFound.into());
        }
        match &self.action {
            Restore::Move(to) => {
                if !self.matches(to) {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                crow_backend::local::rename_exclusive(to, &self.path)
            }
            Restore::Trash(data, permissions) => {
                let mut file = tempfile::NamedTempFile::new_in(parent)?;
                file.write_all(data)?;
                file.as_file().set_permissions(permissions.clone())?;
                file.persist_noclobber(&self.path).map_err(|e| e.error)?;
                Ok(())
            }
        }
    }
}

impl App {
    /// 不跨附加项目，不沿链接写到项目外，不处理未保存的缓冲区。
    pub(in crate::app) fn reversible_path(&self, path: &Path, dest: Option<&Path>) -> bool {
        if self.file_work_pending()
            || crate::system::has_no_trash(path, cfg!(windows))
            || self
                .editor
                .documents
                .iter()
                .any(|d| d.is_dirty() && d.path.as_ref().is_some_and(|p| p.starts_with(path)))
        {
            return false;
        }
        let Some(ws) = self.editor.workspace.as_ref() else {
            return false;
        };
        let Some(root) = ws.folder_of(path) else {
            return false;
        };
        if path == root || dest.is_some_and(|d| ws.folder_of(d) != Some(root)) {
            return false;
        }
        let Ok(real) = canonicalize(root) else {
            return false;
        };
        std::iter::once(path).chain(dest).all(|p| {
            p.strip_prefix(root).is_ok_and(|rel| {
                !crow_backend::fs::touches_git(rel)
                    && canonicalize(p).is_ok_and(|actual| actual == real.join(rel))
            })
        })
    }

    pub(super) fn move_with_undo(&mut self, path: &Path, dir: &Path) -> bool {
        if !self.reversible_path(path, Some(dir)) {
            return false;
        }
        self.wait_for_saves();
        let Some(undo) = FileUndo::prepare(path, Some(dir)) else {
            return false;
        };
        let Restore::Move(to) = &undo.action else {
            return false;
        };
        let result = crow_backend::local::rename_exclusive(path, to)
            .map(|()| crow_backend::fs::Destination::unchanged(to.clone()));
        let moved = result.is_ok();
        self.entries_moved(&[path.to_owned()], vec![result]);
        if moved {
            self.notify_with(
                NoticeKind::Done,
                t!(
                    "workspace-tree-moved",
                    name = crow_editor::display_name(path),
                    folder = crow_editor::display_name(dir)
                ),
                NoticeAction::UndoFile(Arc::new(undo)),
            );
        }
        true
    }

    pub(in crate::app) fn trash_with_undo(&mut self, path: PathBuf) {
        self.wait_for_saves();
        let trash = self.trash;
        let source = path.clone();
        self.file_work_in_background(
            Some(vec![path.clone()]),
            move || {
                let undo = FileUndo::prepare(&source, None)?;
                Some((undo, trash(&source)))
            },
            move |app, outcome| {
                if let Some((undo, result)) = outcome {
                    let saved = result
                        .is_ok()
                        .then(|| NoticeAction::UndoFile(Arc::new(undo)));
                    app.entries_deleted(vec![path], vec![result], false, saved);
                } else if app
                    .editor
                    .workspace
                    .as_ref()
                    .is_some_and(|ws| ws.folder_of(&path).is_some())
                {
                    app.confirm_delete_paths(vec![path], false);
                }
            },
        );
    }

    pub(in crate::app) fn undo_file(&mut self, undo: Arc<FileUndo>) {
        let path = undo.path.clone();
        let failed = |app: &mut App, path: &Path| {
            app.notify(
                NoticeKind::Error,
                t!(
                    "workspace-undo-failed",
                    name = crow_editor::display_name(path)
                ),
            )
        };
        let Some(root) = self
            .editor
            .workspace
            .as_ref()
            .and_then(|ws| ws.folder_of(&path))
        else {
            return failed(self, &path);
        };
        let Some(parent) = path.parent() else {
            return failed(self, &path);
        };
        if !canonicalize(parent).is_ok_and(|p| canonicalize(root).is_ok_and(|r| p.starts_with(r)))
            || self.file_work_pending()
            || self
                .editor
                .documents
                .iter()
                .any(|d| d.path.as_ref() == Some(&path) && d.is_dirty())
        {
            return failed(self, &path);
        }
        match &undo.action {
            Restore::Move(to) => {
                if !self.reversible_path(to, Some(parent)) {
                    return failed(self, &path);
                }
                self.wait_for_saves();
                if undo.restore().is_err() {
                    return failed(self, &path);
                }
                self.entries_moved(
                    std::slice::from_ref(to),
                    vec![Ok(crow_backend::fs::Destination::unchanged(path))],
                );
            }
            Restore::Trash(..) => {
                self.file_work_in_background(
                    Some(vec![path.clone()]),
                    move || undo.restore(),
                    move |app, result| {
                        if result.is_err() {
                            return failed(app, &path);
                        }
                        app.picker_touched(vec![path.clone()]);
                        app.files_changed_under_results();
                        app.rescan_tree(move |app| {
                            if let Some(ws) = &mut app.editor.workspace {
                                ws.select_paths(&[path]);
                            }
                            app.request_redraw();
                        });
                    },
                );
            }
        }
    }
}

#[test]
fn interaction_undo_never_overwrites_or_follows_a_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("a");
    let dst = dir.path().join("dst");
    fs::create_dir(&dst).unwrap();
    let to = dst.join("a");
    fs::write(&src, b"before").unwrap();
    let undo = FileUndo::prepare(&src, Some(&dst)).unwrap();
    crow_backend::local::rename_exclusive(&src, &to).unwrap();
    fs::write(&src, b"other").unwrap();
    assert!(undo.restore().is_err());
    assert_eq!(fs::read(&src).unwrap(), b"other");
    fs::remove_file(&src).unwrap();
    undo.restore().unwrap();
    let trash = FileUndo::prepare(&src, None).unwrap();
    fs::rename(&src, &to).unwrap();
    fs::write(&src, b"keep").unwrap();
    assert!(trash.restore().is_err());
    assert_eq!(fs::read(&src).unwrap(), b"keep");
    fs::remove_file(&src).unwrap();
    trash.restore().unwrap();
    assert_eq!(fs::read(&src).unwrap(), b"before");
    fs::remove_file(&src).unwrap();
    fs::write(&to, b"changed").unwrap();
    assert!(undo.restore().is_err());
    assert!(FileUndo::prepare(&dst, None).is_none());
}
