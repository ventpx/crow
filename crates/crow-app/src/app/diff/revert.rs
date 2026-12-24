//! 回滚差异中的改动：修改右侧标签，或在后台核对并写回磁盘。

use super::*;

/// 没有源文件标签时在后台完成的磁盘改动。
pub(super) struct DiskReverted {
    path: PathBuf,
    old: ropey::Rope,
    shown: ropey::Rope,
    fade: DiffFade,
    offset: f64,
    result: Result<ropey::Rope, String>,
}

impl App {
    pub(super) fn poll_disk_reverts(&mut self) {
        while let Ok(done) = self.diff.rediff.reverted.1.try_recv() {
            self.diff.rediff.reverting.remove(&done.path);
            match done.result {
                Ok(rope) => {
                    self.sync_documents(|path| path == done.path);
                    let id = done.fade.doc;
                    if let Some(index) = self.editor.index_of(id)
                        && let Some(view) = self.editor.documents[index].diff.as_deref_mut()
                        && view.new.path.as_ref() == Some(&done.path)
                        && view.old.text == done.old
                        && view.new.text == done.shown
                    {
                        view.set_new_text(rope);
                        self.show_diff_revert(index, done.fade, done.offset);
                    } else if let Some(view) = self.combined_view_mut(id, &done.path, &done.old)
                        && view.new.text == done.shown
                    {
                        view.set_new_text(rope);
                        view.pin_new(done.fade.right.clone());
                        self.request_redraw();
                    }
                }
                Err(error) => self.notify(
                    NoticeKind::Error,
                    t!("git-diff-revert-failed", error = error),
                ),
            }
        }
    }

    /// 用左侧内容替换右侧第 `hunk` 段改动。
    ///
    /// 文件已打开时修改编辑器中的文档，⌘Z 可撤销，保存仍然可用；未打开时直接写回磁盘，
    /// 不为这一处修改额外打开标签。
    pub(in crate::app) fn revert_diff_hunk(&mut self, hunk: usize) {
        let Some(index) = self.editor.active else {
            return;
        };
        // 点击时看到的是重算之前的各段：重算后同一序号换成了另一段时不替换。
        let drawn = |app: &Self| {
            let view = app.editor.documents[index].diff.as_deref()?;
            view.hunks.get(hunk).cloned()
        };
        let clicked = drawn(self);
        self.sync_diff(index, true);
        if clicked.is_none() || drawn(self) != clicked {
            return;
        }
        let Some(view) = self.editor.documents[index].diff.as_deref() else {
            return;
        };
        let (Some(path), Some(h)) = (view.new.path.clone(), view.hunks.get(hunk).cloned()) else {
            return;
        };
        let inserted = view.old_lines(hunk);
        // 差异右侧显示的那份内容：行号是按它算的。
        let shown = view.new.text.clone();
        let old = view.old.text.clone();
        // 记录该段改动首行与视图顶部的距离，替换后使该行停留在原位置。
        let offset = view.hunk_rows[RIGHT][hunk].start as f64
            - view.row_at(RIGHT, self.editor.documents[index].scroll_line);
        let doc_id = self.editor.documents[index].id;
        let fade = DiffFade {
            doc: doc_id,
            left: h.old.clone(),
            right: h.new.start..h.new.start + h.old.len(),
            kind: HunkKind::of(&h),
            clock: Clock::new(REPLACE_FADE),
        };
        match self.diff_source(&path, false) {
            Some(source) => {
                if let Err(reason) =
                    replace_lines(&mut self.editor.documents[source], h.new, inserted)
                {
                    self.flash(reason);
                    return;
                }
                self.sync_diff(index, true);
            }
            // 已有尚未读好的源标签时等待。远端文件始终经文档替换，可撤销。
            None if crow_backend::is_remote(&path)
                || self
                    .editor
                    .documents
                    .iter()
                    .any(|doc| doc.path.as_ref() == Some(&path) && doc.is_pending()) =>
            {
                self.diff.revert_after_load = self.editor.documents[index]
                    .diff
                    .as_deref()
                    .and_then(|view| {
                        DeferredRevert::new(doc_id, self.combined_inside_id(), view, hunk)
                    });
                self.diff_source(&path, true);
                return;
            }
            None => {
                if !self.diff.rediff.reverting.insert(path.clone()) {
                    return;
                }
                let sender = self.diff.rediff.reverted.0.clone();
                let private = self.is_user_config(&path);
                self.spawn_then(UserEvent::Rediffed, move || {
                    // 文件变过时不写：行号只对这个差异的右侧有效。
                    let result = Document::open(DocumentId(u64::MAX), path.clone())
                        .map_err(|error| error.to_string())
                        .and_then(|mut doc| {
                            if doc.text().rope() != Some(&shown) {
                                return Err(t!("editor-original-changed").to_owned());
                            }
                            if private
                                && let Some(error) =
                                    crate::app::settings::diagnostics::user_config_encoding_error(
                                        doc.encoding,
                                    )
                            {
                                return Err(error.to_owned());
                            }
                            replace_lines(&mut doc, h.new, inserted).map_err(str::to_owned)?;
                            if private {
                                doc.save_private(None)
                            } else {
                                doc.save()
                            }
                            .map_err(|error| error.to_string())?;
                            doc.text()
                                .rope()
                                .cloned()
                                .ok_or_else(|| t!("editor-original-changed").to_owned())
                        });
                    let _ = sender.send(DiskReverted {
                        path,
                        old,
                        shown,
                        fade,
                        offset,
                        result,
                    });
                });
                return;
            }
        }
        self.show_diff_revert(index, fade, offset);
    }

    fn show_diff_revert(&mut self, index: usize, fade: DiffFade, offset: f64) {
        // 替换后这些行不再有改动，会被折入「n 行未改动」：只保持这些行及其上下相邻的行展开，
        // 其余仍然折叠；视图位置不变，替换后的行仍在原处。
        if let Some(doc) = self.editor.documents.get_mut(index)
            && let Some(view) = doc.diff.as_deref_mut()
        {
            view.pin_new(fade.right.clone());
            let row = view.row_of_new(fade.right.start) as f64 - offset;
            let row = view.pos_of(RIGHT, row.max(0.0));
            set_scroll_line(doc, row);
        }
        if self.editor.active == Some(index) {
            self.clamp_scroll();
            // 被替换的改动不立即失去颜色，而是在原处淡出；动态效果关闭时不显示淡出。
            self.diff.fade = self
                .clock(REPLACE_FADE)
                .map(|clock| DiffFade { clock, ..fade });
            self.flash(t!("git-change-reverted"));
        }
        self.request_redraw();
    }

    /// 在差异标签中执行「回滚光标处的改动」。
    ///
    /// 光标在右侧时回滚光标所在的改动，否则回滚视口第四行所在的改动。
    pub(in crate::app) fn revert_diff_hunk_here(&mut self) {
        let Some(index) = self.editor.active else {
            return;
        };
        self.sync_diff_source(index);
        let hunk = match self.diff_caret_line(index) {
            Some(_) => self.diff_caret_hunk(),
            None => {
                let doc = &self.editor.documents[index];
                doc.diff
                    .as_deref()
                    .and_then(|v| v.hunk_at_pos(doc.scroll_line.max(0.0) + 3.0))
            }
        };
        match hunk {
            Some(hunk) => self.revert_diff_hunk(hunk),
            None => self.flash(t!("git-diff-none-at-caret")),
        }
    }
}
