//! 粘贴到本机终端的图片：存为本机的 PNG 文件，再把文件的路径作为一次粘贴发给程序，与把该文件
//! 拖进终端相同；什么时候这样做见 `paste`，远端标签的做法见 `upload`。

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crow_backend::fs;
use crow_i18n::t;
use crow_preview::image::Pixels;

use super::editor::{path_text, shell_quote};
use super::paste_preview::thumbnail;
use super::upload::write_new;
use super::*;
use crate::app::NoticeKind;
use crate::app::editor::clipboard::ClipImage;

/// 存放的图片保留的时间（7 天）：程序可能在发送消息时才读取文件；与远端存放目录
/// （`upload::PREPARE`）的保留时间相同。
const KEEP: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[cfg(test)]
std::thread_local! {
    /// 测试中代替存放目录（[`paste_dir`]）的目录，避免写进系统的临时目录。
    pub(crate) static DIR: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

impl App {
    /// 在后台把剪贴板中的图片存为 PNG 文件（[`save`]），存好后把路径粘贴到标签 `id`
    /// （[`App::terminal_image_saved`]）；剪贴板中没有图片时返回 `false`。
    ///
    /// 测试中没有事件循环，就地完成。
    pub(super) fn save_clipboard_image(&mut self, id: u16, distro: Option<String>) -> bool {
        let Some(image) = self.clipboard.image() else {
            return false;
        };
        let task = move || {
            paste_dir(distro.as_deref())
                .and_then(|dir| save(&dir, image))
                .map_err(|e| e.to_string())
        };
        match self.link.proxy.clone() {
            Some(proxy) => {
                crow_editor::background::spawn_blocking(move || {
                    let _ = proxy.send_event(UserEvent::TerminalImageSaved(id, task()));
                });
            }
            None => {
                let result = task();
                self.terminal_image_saved(id, result);
            }
        }
        true
    }

    /// 剪贴板中的图片已存为文件（[`App::save_clipboard_image`]）：把文件的路径粘贴到标签 `id`；
    /// 该标签已不是正在看的标签时不粘贴，提示存到了哪里。失败时说明原因。
    pub(crate) fn terminal_image_saved(
        &mut self,
        id: u16,
        result: Result<(PathBuf, Option<Arc<Pixels>>), String>,
    ) {
        let (path, preview) = match result {
            Ok(saved) => saved,
            Err(error) => {
                self.notify(
                    NoticeKind::Error,
                    t!("terminal-image-paste-failed", error = error),
                );
                return;
            }
        };
        let (native, text) = image_path(&path);
        let watch_marker = !self.terminal_at_prompt();
        let connected = self.terminal.client.is_some();
        if let Some(tab) = self.terminal.tab_mut().filter(|tab| tab.id == id) {
            if connected && tab.ended.is_none() {
                tab.remember_pasted_path(native, text.clone(), preview, watch_marker);
            }
            self.confirmed_terminal_paste(id, text);
        } else {
            self.notify(
                NoticeKind::Done,
                t!("terminal-image-saved-elsewhere", path = text),
            );
        }
    }
}

/// 预览和终端输入都使用程序所在系统的路径，只有输入需要引号。
fn image_path(path: &Path) -> (String, String) {
    if let Some(place) = crow_editor::wsl::locate_here(path) {
        let text = shell_quote(Path::new(&place.path));
        return (place.path, text);
    }
    (
        crow_backend::native_lossy(path).into_owned(),
        path_text(path),
    )
}

/// 返回存放图片的目录：用户缓存目录下的 `paste`（见 [`crow_config::files::cache_dir`]），
/// 无法确定时为系统临时目录下的 `crow/paste`。
fn paste_dir(
    #[cfg_attr(not(windows), allow(unused_variables))] distro: Option<&str>,
) -> io::Result<PathBuf> {
    #[cfg(test)]
    if let Some(dir) = DIR.with_borrow(Clone::clone) {
        return Ok(dir);
    }
    #[cfg(windows)]
    if let Some(distro) = distro {
        use std::os::windows::process::CommandExt;
        // UNC 路径不是 crow-server 的虚拟路径。直接启动的 WSL 终端也不一定有服务器连接。
        let output = std::process::Command::new("wsl.exe")
            .args(["-d", distro, "--cd", "~", "--exec", "/bin/pwd"])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .output()?;
        let home = std::str::from_utf8(&output.stdout)
            .map_err(io::Error::other)?
            .trim_end_matches(['\r', '\n']);
        if !output.status.success() || !home.starts_with('/') {
            return Err(io::Error::new(io::ErrorKind::NotFound, "WSL $HOME"));
        }
        let root = crow_editor::wsl::distro_root(distro);
        return Ok(root
            .join(home.trim_start_matches('/'))
            .join(".cache/crow/paste"));
    }
    let base = crow_config::files::cache_dir().unwrap_or_else(|| std::env::temp_dir().join("crow"));
    Ok(base.join("paste"))
}

/// 把 `image` 编码为 PNG，存入 `dir`，返回文件的路径；名字是 `<毫秒时间戳>-paste.png`，重名时
/// 在时间戳后加编号。顺便删去存放超过 [`KEEP`] 的图片。
///
/// 编码与图片的大小成正比，删除旧图片与目录中的文件数成正比：应在后台线程调用。
///
/// # Errors
///
/// 剪贴板中的像素数据无法编码、目录无法创建或写入失败时返回对应的错误。
pub(super) fn save(dir: &Path, image: ClipImage) -> io::Result<(PathBuf, Option<Arc<Pixels>>)> {
    let png = image
        .into_png()
        .ok_or_else(|| io::Error::other(t!("terminal-upload-no-image")))?;
    fs::create_dir_all(dir)?;
    // 截图里可能有不想给同一台机器上其他用户看的内容，目录只给本人。
    #[cfg(unix)]
    fs::set_mode(dir, 0o700)?;
    let now = SystemTime::now();
    remove_old(dir, now.checked_sub(KEEP).unwrap_or(UNIX_EPOCH));
    let stamp = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let path = write_new(dir, stamp, "paste.png", &png)?;
    Ok((path, thumbnail(&png)))
}

/// 删去 `dir` 中修改时间早于 `before` 的 PNG 文件；读不到的目录和删不掉的文件跳过。
fn remove_old(dir: &Path, before: SystemTime) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let before = fs::Stamp::from(before);
    for entry in entries.flatten().filter(|entry| entry.kind.is_file()) {
        let path = entry.path();
        let old = (fs::metadata(&path).ok())
            .and_then(|meta| meta.modified)
            .is_some_and(|stamp| stamp < before);
        if old && path.extension().is_some_and(|ext| ext == "png") {
            let _ = fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests;
