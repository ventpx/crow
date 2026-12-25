//! `markdown` 的测试：等待后台解析、读图和绘制完成的辅助方法，下载的 SVG 徽章绘制文字，以及
//! 专注模式的分段。

use super::*;

impl MarkdownPreview {
    /// 测试用：后台还有没做完的解析、读图或画图。
    pub fn is_busy(&self) -> bool {
        self.pending.is_some()
            || self.images.values().any(|slot| match slot {
                ImageSlot::Loading => true,
                ImageSlot::Ready { drawing, .. } => !drawing.is_empty(),
                ImageSlot::Failed => false,
            })
    }

    /// Windows CI 并行绘制设置页快照时，软件渲染可能占用工作线程超过一分钟。
    fn wait(&self) -> Option<Done> {
        let seconds = if cfg!(windows) && std::env::var_os("GITHUB_ACTIONS").is_some() {
            90
        } else {
            10
        };
        self.receiver
            .recv_timeout(std::time::Duration::from_secs(seconds))
            .ok()
    }
}

impl App {
    /// 测试用：等后台正在做的解析、读图和绘制全部完成并收下结果（绘制一帧可能又提出新的
    /// 任务，调用方再次调用）。
    pub(crate) fn wait_for_markdown(&mut self) {
        self.advance_markdown();
        while self.preview.markdown.is_busy() {
            let done = self.preview.markdown.wait().expect("Markdown 预览超时");
            // 放回通道，按正常路径收下。
            let _ = self.preview.markdown.sender.send(done);
            self.poll_markdown();
        }
    }
}

#[test]
fn file_links_stay_local() {
    let doc = Path::new("/repo/docs/README.md");
    assert_eq!(
        local_target(doc, "file:///Applications/Calculator.app"),
        Some(PathBuf::from("/Applications/Calculator.app"))
    );
    assert_eq!(
        local_target(doc, "file://host/a%20b.md#top"),
        Some(PathBuf::from("/a b.md"))
    );
    assert_eq!(
        local_target(doc, "guide.md"),
        Some(PathBuf::from("/repo/docs/guide.md"))
    );
    for url in ["https://a.dev", "smb://host/share", "mailto:a@b.c", ""] {
        assert_eq!(local_target(doc, url), None, "{url}");
    }
}

#[test]
fn live_leaf_clamps_stale_drag_caret_when_document_shrinks() {
    let mut editor = crow_editor::Editor::default();
    editor.new_untitled();
    let mut app = App::for_test(editor, crow_config::Config::default());
    let initial = "第一段文字\n\n第二段很长的中文内容用于触发越界\n";
    app.run(crow_editor::Command::Insert(initial.to_owned()));
    app.preview.markdown.parsed = Some(std::sync::Arc::new(crow_preview::markdown::parse(initial)));
    app.preview.markdown.checked = Some(app.editor.active().unwrap().revision);
    let before = initial.len();
    app.pointer.drag = crate::app::Drag::MarkdownText;
    app.preview.markdown.live_drag = Some(((0, 0), false, Some(before)));

    // 拖动期间文档被大幅缩短，缓存的 `before` 超出当前字节长度。
    app.run(crow_editor::Command::SelectAll);
    app.run(crow_editor::Command::Insert("短".to_owned()));
    let leaf = app.live_leaf().expect("缩短后仍应安全返回叶子块");
    let len = app
        .editor
        .active()
        .unwrap()
        .text()
        .rope()
        .unwrap()
        .len_bytes();
    assert!(leaf.at <= len);
}
