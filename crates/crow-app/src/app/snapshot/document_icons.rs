//! 在关闭插件的窗口中检查内置图标和浅深色文件树。

use super::*;
use crate::app::document_icons::{DocumentIcon, builtin};

pub(super) fn wait_for_icon(app: &App, name: &str) {
    let Some(DocumentIcon::Builtin(index)) = app.document_icon(name) else {
        panic!("{name}");
    };
    let icon = builtin(index).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while icon.natural(app, (15.0 * SCALE) as u32).is_none() {
        assert!(std::time::Instant::now() < deadline, "{name}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn document_icons_work_without_plugins() {
    let folder = tempfile::tempdir().unwrap();
    let files = [
        ".gitignore",
        "App.vue",
        "Cargo.lock",
        "Cargo.toml",
        "Dockerfile",
        "index.html",
        "main.dart",
        "main.rs",
        "package.json",
        "pubspec.yaml",
        "README.md",
        "report.docx",
        "sheet.xlsx",
        "styles.css",
        "types.d.ts",
        "user.test.ts",
        "view.tsx",
    ];
    for file in files {
        std::fs::write(folder.path().join(file), "").unwrap();
    }
    for dark in [false, true] {
        let mut app = app_with(&folder.path().join("main.rs"), dark);
        app.plugins = None;
        paint(&mut app);
        for name in files {
            wait_for_icon(&app, name);
        }
        shoot_if_asked(&mut app, if dark { "icons-dark" } else { "icons-light" });
    }
}
