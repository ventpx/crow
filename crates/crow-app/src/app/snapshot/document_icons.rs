//! 检查内置图标和浅深色文件树。

use super::*;
use crate::app::document_icons::{DocumentIcon, builtin};

pub(super) fn wait_for_icon(app: &App, name: &str) {
    let Some(DocumentIcon(index)) = app.document_icon(name) else {
        panic!("{name}");
    };
    let icon = builtin(index).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while icon.natural(app, (15.0 * SCALE) as u32).is_none() {
        assert!(std::time::Instant::now() < deadline, "{name}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
