//! Git 页中的「API 密钥」：保存在系统凭据存储中，不写入配置文件。
//!
//! 凭据存储中没有密钥时使用配置文件中的 `ai.apiKey`。在设置页中保存密钥后，配置文件中的明文随之
//! 去掉；写入凭据存储失败时明文保持不变。读写在凭据线程中进行，界面只使用是否已保存的缓存。

use super::*;

use crate::credentials::{self, AppSecret};

/// 返回请求使用的密钥：系统凭据存储中保存的优先，没有时使用配置文件中的 `configured`。
///
/// 访问系统的凭据存储，可能等待用户解锁钥匙串：应在后台线程调用。
pub(in crate::app) fn effective(configured: Option<String>) -> Option<String> {
    credentials::find_app_secret(AppSecret::AiApiKey).or(configured)
}

/// 返回密钥 `key` 的显示文本：8 个圆点加末尾 4 个字符；不超过 8 个字符时只显示圆点。
fn masked(key: &str) -> String {
    let count = key.chars().count();
    let shown = if count > 8 { 4 } else { 0 };
    let tail: String = key.chars().skip(count - shown).collect();
    format!("{DOTS}{tail}")
}

impl App {
    /// 「API 密钥」一项显示的文字：已保存时为固定的圆点，使用配置文件中的密钥时另显示末尾几位，
    /// 都没有时返回 `None`。
    pub(crate) fn ai_api_key_text(&self) -> Option<String> {
        if self.settings.ai_key_state == SecretState::Set {
            return Some(DOTS.to_owned());
        }
        self.config.ai_api_key.as_deref().map(masked)
    }

    /// 「API 密钥」一项为空时显示的提示文字。
    pub(crate) fn ai_api_key_placeholder(&self) -> &'static str {
        let editing = matches!(&self.settings.editing, Some((s, _)) if *s == Setting::AiApiKey);
        match self.settings.ai_key_state {
            SecretState::Unavailable => t!("settings-secret-unavailable"),
            _ if editing && self.ai_api_key_text().is_some() => DOTS,
            _ => t!("settings-ai-api-key-unset"),
        }
    }

    /// 去掉配置文件中的 `ai.apiKey`；没有这一项时不写文件。
    pub(in crate::app) fn remove_configured_ai_api_key(&mut self) {
        if self.config.ai_api_key.take().is_some() {
            self.save_config();
        }
    }
}

use std::sync::{
    Mutex, PoisonError,
    mpsc::{self, Sender},
};
const DOTS: &str = "••••••••";
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum SecretState {
    #[default]
    Unknown,
    Set,
    Unset,
    Unavailable,
}
type Task = Box<dyn FnOnce() + Send>;

/// 凭据线程的任务队列。所有读写按提交顺序执行，先保存再运行的命令一定读到新值。
static QUEUE: Mutex<Option<Sender<Task>>> = Mutex::new(None);

/// 把任务交给凭据线程，线程尚未启动或已退出时先启动。
fn enqueue(task: Task) {
    let mut queue = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);
    let task = match queue.as_ref() {
        Some(sender) => match sender.send(task) {
            Ok(()) => return,
            Err(mpsc::SendError(task)) => task,
        },
        None => task,
    };
    let (sender, receiver) = mpsc::channel::<Task>();
    let spawned = std::thread::Builder::new()
        .name("crow-credentials".into())
        .spawn(move || {
            for task in receiver {
                task();
            }
        });
    // 无法启动线程时改用共用的后台线程执行这一项，不丢弃任务。
    let task = match spawned {
        Ok(_) => match sender.send(task) {
            Ok(()) => {
                *queue = Some(sender);
                return;
            }
            Err(mpsc::SendError(task)) => task,
        },
        Err(_) => task,
    };
    crow_editor::background::spawn_blocking(task);
}

impl App {
    pub(crate) fn setting_editable(&self, row: Setting) -> bool {
        row != Setting::AiApiKey || self.settings.ai_key_state != SecretState::Unavailable
    }
    pub(in crate::app) fn look_up_ai_key(&mut self) {
        self.ai_key_task(|| None);
    }
    pub(in crate::app) fn update_ai_key(&mut self, value: Option<String>) {
        self.ai_key_task(move || match value {
            Some(value) => Some(credentials::save_app_secret(AppSecret::AiApiKey, &value)),
            None => {
                credentials::forget_app_secret(AppSecret::AiApiKey);
                None
            }
        });
    }
    fn ai_key_task(&mut self, work: impl FnOnce() -> Option<bool> + Send + 'static) {
        let job = move || {
            let saved = work();
            (
                credentials::available(),
                credentials::has_app_secret(AppSecret::AiApiKey),
                saved,
            )
        };
        if let Some(proxy) = self.link.proxy.clone() {
            enqueue(Box::new(move || {
                let _ = proxy.send_event(UserEvent::AiKeyChecked(job()));
            }));
        } else {
            self.ai_key_checked(job());
        }
    }
    pub(in crate::app) fn ai_key_checked(
        &mut self,
        (available, stored, saved): (bool, bool, Option<bool>),
    ) {
        self.settings.ai_key_state = if !available {
            SecretState::Unavailable
        } else if stored {
            SecretState::Set
        } else {
            SecretState::Unset
        };
        match saved {
            Some(true) => self.remove_configured_ai_api_key(),
            Some(false) => self.notify(
                NoticeKind::Error,
                t!(
                    "settings-secret-save-failed",
                    title = t!("settings-ai-api-key")
                ),
            ),
            None => {}
        }
        if self.settings.open {
            self.refresh_changed_settings();
            self.settings.cache = None;
            self.settings.scroll_base = None;
        }
        self.request_redraw();
    }
}
