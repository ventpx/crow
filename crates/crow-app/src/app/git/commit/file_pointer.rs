//! 改动列表中的文件手势。按路径和所在的组识别双击，后台刷新可以改变行号。

use super::*;
use crate::app::DOUBLE_CLICK;

use crate::app::workspace::tree_drag::DRAG_THRESHOLD;

#[derive(PartialEq, Eq)]
pub(super) enum FileSource {
    Current(Option<CommitGroup>),
    Other(PathBuf, Option<CommitGroup>),
}

#[derive(PartialEq, Eq)]
pub(in crate::app) struct FileRow {
    path: PathBuf,
    source: FileSource,
}

pub(in crate::app) struct FilePress {
    row: FileRow,
    origin: (f32, f32),
    until: Instant,
    double: bool,
    paths: Option<Vec<PathBuf>>,
}

#[derive(Default)]
pub(in crate::app) struct FilePointer {
    pub(in crate::app) pressed: Option<FilePress>,
    pub(in crate::app) pending: Option<(FileRow, Instant)>,
}

impl App {
    pub(super) fn press_commit_file(&mut self, path: PathBuf, source: FileSource) {
        self.set_focus(Focus::CommitList);
        let row = FileRow { path, source };
        let (x, y) = self.pointer.mouse;
        let previous = self.git.commit.file_pointer.pending.take();
        if !previous.is_some_and(|(last, _)| last == row) {
            self.pointer.last_click = None;
        }
        let double = self.click_count(x, y) == 2;
        // 更早的单击可能仍在后台比较。不能让它在这次拖动或打开文件之后切换标签。
        self.git.preview_seq += 1;
        self.git.commit.file_pointer.pressed = Some(FilePress {
            row,
            origin: (x, y),
            until: Instant::now() + DOUBLE_CLICK,
            double,
            paths: None,
        });
    }

    /// 已经开始拖动的文件以及同行拖动的路径数，供光标和拖动卡片使用。
    pub(crate) fn dragged_commit_file(&self) -> Option<(&Path, usize)> {
        let press = self.git.commit.file_pointer.pressed.as_ref()?;
        Some((&press.row.path, press.paths.as_ref()?.len()))
    }

    pub(in crate::app) fn drag_commit_file(&mut self, x: f32, y: f32) -> bool {
        let Some(press) = &self.git.commit.file_pointer.pressed else {
            return false;
        };
        if press.paths.is_none() {
            if (x - press.origin.0).hypot(y - press.origin.1) < DRAG_THRESHOLD {
                return false;
            }
            let paths = if self.commit_is_selected(&press.row.path) && self.commit_multi_selected()
            {
                self.commit_selection()
            } else {
                vec![press.row.path.clone()]
            };
            self.git.commit.file_pointer.pressed.as_mut().unwrap().paths = Some(paths);
        }
        self.request_redraw();
        true
    }

    pub(in crate::app) fn release_commit_file(&mut self) {
        let Some(press) = self.git.commit.file_pointer.pressed.take() else {
            return;
        };
        if let Some(paths) = press.paths {
            let (x, y) = self.pointer.mouse;
            if let Some(group) = self.terminal_drop_group(x, y) {
                self.drop_paths_on_terminal(group, (x, y), &paths);
            }
            self.refresh_pointer_hover();
            self.request_redraw();
            return;
        }
        let row = press.row;
        match &row.source {
            FileSource::Current(group) => self.mark_commit_file(&row.path, *group),
            FileSource::Other(root, group) => {
                self.scope_commit_selection(Some(root));
                let commit = &mut self.git.commit;
                commit.marked.clear();
                commit.anchor = Some(row.path.clone());
                commit.selected = Some(row.path.clone());
                commit.cursor = group.map(|g| (row.path.clone(), g));
            }
        }
        if press.double && self.may_be_file(&row.path) {
            self.open_path(&row.path);
            self.set_focus(Focus::Editor);
        } else {
            self.git.commit.file_pointer.pending = Some((row, press.until));
        }
        self.request_redraw();
    }

    /// 松手后等到两次按下的判定期限，只为仍选中的文件发起预览。
    pub(in crate::app) fn commit_file_preview_tick(&mut self, now: Instant) -> Option<Instant> {
        let (_, until) = self.git.commit.file_pointer.pending.as_ref()?;
        if now < *until {
            return Some(*until);
        }
        let (row, _) = self.git.commit.file_pointer.pending.take()?;
        if self.focus != Focus::CommitList || !self.commit_shown() {
            return None;
        }
        match row.source {
            FileSource::Current(_)
                if self.git.commit.selection_root.is_none()
                    && self.git.commit.selected.as_ref() == Some(&row.path)
                    && self.commit_selected_row(&row.path).is_some() =>
            {
                if self.config.git_combined_diff == Some(true) || !self.preview_untracked(&row.path)
                {
                    self.git_preview_changes(&row.path);
                }
            }
            FileSource::Other(root, _)
                if self.commit_selection_root() == Some(root.as_path())
                    && self.git.commit.selected.as_ref() == Some(&row.path)
                    && self.commit_selection().contains(&row.path) =>
            {
                self.preview_commit_selection(row.path, false);
            }
            _ => {}
        }
        None
    }
}
