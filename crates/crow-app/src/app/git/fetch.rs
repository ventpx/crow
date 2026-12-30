//! 定时获取（`git.autoFetch`）：每隔 [`FETCH_PERIOD`] 在后台对工作区内已发现的仓库运行一次
//! `git fetch --all --prune`，分支行上与上游的差异随之更新，不用等用户手动获取。
//!
//! 多仓库工作区下按公共 Git 目录对同一仓库的多个 worktree 去重，并以固定上限并发执行；
//! 后台获取不经过输入请求（没有 askpass）：需要密码或口令的远程直接失败，不弹出询问，也不提示。
//! 窗口完全看不见、有其他操作在进行时不获取，下一个周期再试。

use crow_editor::git::CleanupResult;
use crow_i18n::t;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::app::{App, UserEvent};
use crate::askpass::Listener;

/// 两次获取之间的间隔，与常见编辑器的默认周期相同。
pub(in crate::app) const FETCH_PERIOD: Duration = Duration::from_secs(180);
/// 多仓库后台自动获取的最大并发数：兼顾同步速度与 CPU/磁盘/网络开销。
const MAX_CONCURRENCY: usize = 2;

/// 定时获取的状态。
#[derive(Default)]
pub(crate) struct AutoFetch {
    /// 下一次获取的时刻；尚未安排时为 `None`。
    next: Option<Instant>,
    /// 是否有一次获取正在后台进行。
    running: bool,
    /// 后台的获取结束时置位，界面线程据此重新读取分支（见 [`App::take_auto_fetch`]）。
    done: Arc<AtomicBool>,
    cancel_cleanup: Arc<AtomicBool>,
    reports: Arc<Mutex<Vec<Report>>>,
    history: HashMap<PathBuf, History>,
}

#[derive(Default)]
struct History {
    latest: String,
    removed: String,
}

enum Check {
    FetchFailed,
    Skipped,
    Duplicate,
    Busy,
    Hidden,
    Checked(Result<CleanupResult, String>),
}

struct Report {
    root: PathBuf,
    time: String,
    check: Check,
}

impl Report {
    fn new(root: PathBuf, check: Check) -> Self {
        Self {
            root,
            time: check_time(),
            check,
        }
    }
}

fn check_time() -> String {
    let (_, month, day, h, m, s) = crate::system::local_time();
    format!("{month:02}-{day:02} {h:02}:{m:02}:{s:02}")
}

impl History {
    fn record(&mut self, time: &str, check: Check) -> Option<usize> {
        let message = match check {
            Check::FetchFailed => t!("git-cleanup-fetch-failed").to_owned(),
            Check::Busy => t!("git-cleanup-busy").to_owned(),
            Check::Hidden => t!("git-cleanup-hidden").to_owned(),
            Check::Duplicate => t!("git-cleanup-duplicate").to_owned(),
            Check::Skipped => t!("git-cleanup-skipped").to_owned(),
            Check::Checked(Err(error)) => t!(
                "git-cleanup-failed",
                reason = error
                    .lines()
                    .find(|s| !s.trim().is_empty())
                    .unwrap_or("")
                    .trim()
            ),
            Check::Checked(Ok(result)) => match result {
                CleanupResult::Removed(count) => {
                    self.removed = t!("git-cleanup-removed", time = time, count = count);
                    self.latest.clear();
                    return Some(count);
                }
                CleanupResult::NoGone => t!("git-cleanup-no-gone"),
                CleanupResult::NoMatch => t!("git-cleanup-no-match"),
                CleanupResult::Cancelled => t!("git-cleanup-cancelled"),
                CleanupResult::Disabled => t!("git-cleanup-off"),
            }
            .to_owned(),
        };
        self.latest = t!("git-cleanup-latest", time = time, result = message.as_str());
        None
    }
}

impl AutoFetch {
    pub(super) fn cancel_cleanup(&self) {
        self.cancel_cleanup.store(true, Ordering::Release);
    }
}

/// 按公共 Git 目录对仓库列表去重（保留首次出现的顺序，避免同一仓库的多个 worktree 重复 fetch）。
pub(super) fn deduplicate_fetch_roots(roots: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut unique = Vec::with_capacity(roots.len());
    for root in roots {
        let key = crow_editor::git::git_common_dir(&root)
            .map(|dir| crow_config::files::canonicalize(&dir).unwrap_or(dir))
            .unwrap_or_else(|| {
                crow_config::files::canonicalize(&root).unwrap_or_else(|_| root.clone())
            });
        if seen.insert(key) {
            unique.push(root);
        }
    }
    unique
}

impl App {
    pub(crate) fn cleanup_status(&self, root: &Path) -> (String, String) {
        let history = self.git.auto_fetch.history.get(root);
        let removed = history.map_or_else(String::new, |h| h.removed.clone());
        let status = match self.state.branch_cleanup.get(root) {
            None => t!("git-cleanup-unsaved"),
            Some(rule) if !rule.automatic && !rule.automatic_worktrees => t!("git-cleanup-off"),
            Some(_) if self.config.git_auto_fetch != Some(true) || !self.git_enabled() => {
                t!("git-cleanup-paused")
            }
            Some(_) => history.map_or(t!("git-cleanup-waiting"), |h| h.latest.as_str()),
        };
        (status.to_owned(), removed)
    }

    /// 收集本次自动获取的目标仓库列表：当前激活仓库（若有远程）排在最前，其余工作区已发现仓库依次跟随。
    fn auto_fetch_roots(&self) -> Vec<PathBuf> {
        let mut roots = Vec::new();
        let active = self.git.root.as_deref();
        if let Some(root) = active.filter(|_| !self.git.remotes.is_empty()) {
            roots.push(root.to_path_buf());
        }
        for repo in &self.git.repositories {
            if Some(repo.as_path()) != active {
                roots.push(repo.clone());
            }
        }
        roots
    }

    /// 到时刻就在后台获取一次，返回下一次要醒来的时刻；没有开启定时获取时为 `None`。
    ///
    /// 开启后的第一个周期立即获取一次：打开仓库时分支行上的差异就是新的。
    pub(in crate::app) fn auto_fetch_tick(&mut self, now: Instant) -> Option<Instant> {
        let on = self.config.git_auto_fetch == Some(true) && self.git_enabled();
        if !on {
            self.git.auto_fetch.cancel_cleanup();
        }
        let roots = if on {
            self.auto_fetch_roots()
        } else {
            Vec::new()
        };
        if roots.is_empty() {
            self.git.auto_fetch.next = None;
            return None;
        }
        let next = *self.git.auto_fetch.next.get_or_insert(now);
        if now < next {
            return Some(next);
        }
        self.git.auto_fetch.next = Some(now + FETCH_PERIOD);
        let busy = self.git.auto_fetch.running || self.git.branch.running.is_some();
        if busy || self.unseen() {
            for root in roots {
                if self
                    .state
                    .branch_cleanup
                    .get(&root)
                    .is_some_and(|rule| rule.automatic || rule.automatic_worktrees)
                {
                    self.git.auto_fetch.history.entry(root).or_default().record(
                        &check_time(),
                        if busy { Check::Busy } else { Check::Hidden },
                    );
                }
            }
            return self.git.auto_fetch.next;
        }
        self.git.auto_fetch.running = true;
        let done = Arc::clone(&self.git.auto_fetch.done);
        self.git.auto_fetch.cancel_cleanup = Arc::default();
        let reports = Arc::clone(&self.git.auto_fetch.reports);
        let mut cleanup = HashMap::new();
        let blocked = self.overlays.form_dialog.is_some();
        for root in &roots {
            if let Some(rule) = self.state.branch_cleanup.get(root)
                && (rule.automatic || rule.automatic_worktrees)
            {
                let mut protection = self.cleanup_protection(root);
                protection.cancelled = Arc::clone(&self.git.auto_fetch.cancel_cleanup);
                cleanup.insert(root.clone(), (rule.clone(), protection));
            }
        }
        let remember = self.config.git_remember_credentials != Some(false);
        self.spawn_git(UserEvent::GitStatus, move |tool| {
            if let Ok(git) = tool {
                let unique = deduplicate_fetch_roots(roots);
                // 同一仓库只获取一次，未选中的工作树不能套用另一目录的清理规则。
                if let Ok(mut list) = reports.lock() {
                    for root in cleanup.keys().filter(|root| !unique.contains(root)) {
                        list.push(Report::new(root.clone(), Check::Duplicate));
                    }
                }
                let fetch_one = |root: &Path| {
                    // 端点只提供已保存的凭据，在获取结束时关闭。
                    let listener = super::question::listen_unattended(
                        remember && crow_editor::git::runs_here(root),
                    );
                    let askpass = listener.as_ref().and_then(Listener::askpass);
                    let git = git.clone().with_askpass(askpass);
                    let fetched = git.fetch_unattended(root);
                    let Some((rule, protection)) = cleanup.get(root) else {
                        return;
                    };
                    let check = if fetched.is_err() {
                        Check::FetchFailed
                    } else if blocked {
                        Check::Skipped
                    } else {
                        Check::Checked(git.cleanup_after_fetch(root, rule, protection))
                    };
                    if let Ok(mut list) = reports.lock() {
                        list.push(Report::new(root.to_owned(), check));
                    }
                };
                if unique.len() <= 1 {
                    if let Some(root) = unique.first() {
                        fetch_one(root);
                    }
                } else {
                    let workers = MAX_CONCURRENCY.min(unique.len());
                    let queue = Mutex::new(VecDeque::from(unique));
                    let fetch_ref = &fetch_one;
                    std::thread::scope(|scope| {
                        for _ in 0..workers {
                            scope.spawn(|| {
                                while let Some(root) =
                                    queue.lock().ok().and_then(|mut q| q.pop_front())
                                {
                                    fetch_ref(&root);
                                }
                            });
                        }
                    });
                }
            } else if let Ok(mut list) = reports.lock() {
                list.extend(
                    cleanup
                        .into_keys()
                        .map(|root| Report::new(root, Check::FetchFailed)),
                );
            }
            done.store(true, Ordering::Release);
        });
        self.take_auto_fetch();
        self.git.auto_fetch.next
    }

    /// 后台的获取结束了：重新读取状态和分支，与上游的差异随之更新。
    pub(in crate::app) fn take_auto_fetch(&mut self) {
        if !self.git.auto_fetch.done.swap(false, Ordering::AcqRel) {
            return;
        }
        self.git.auto_fetch.running = false;
        let reports = self
            .git
            .auto_fetch
            .reports
            .lock()
            .map(|mut list| std::mem::take(&mut *list))
            .unwrap_or_default();
        let mut cleaned = Vec::new();
        for Report { root, time, check } in reports {
            let history = self.git.auto_fetch.history.entry(root.clone()).or_default();
            if let Some(count) = history.record(&time, check) {
                cleaned.push(super::cleanup::summary(&root, count));
            }
        }
        if !cleaned.is_empty() {
            self.flash(cleaned.join(" · "));
        }
        self.git_refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_status_tracks_saved_rules_and_last_removal() {
        use crate::app::snapshot::{blank_app, shoot_if_asked};
        let mut app = blank_app(false);
        app.config.git_enabled = Some(true);
        let root = PathBuf::from("mapp");
        app.git.root = Some(root.clone());
        let rule = crow_config::BranchCleanup {
            automatic: true,
            automatic_worktrees: true,
            targets: vec!["origin/main".into(), "origin/refeact/pad".into()],
            ..Default::default()
        };
        app.state.save_cleanup_rule("other".into(), rule.clone());
        assert_eq!(app.cleanup_status(&root).0, t!("git-cleanup-unsaved"));
        app.open_cleanup_rules();
        shoot_if_asked(&mut app, "cleanup-new");
        app.close_form_dialog();
        app.state.save_cleanup_rule(root.clone(), rule);
        app.config.git_auto_fetch = Some(false);
        assert_eq!(app.cleanup_status(&root).0, t!("git-cleanup-paused"));
        app.config.git_auto_fetch = Some(true);
        assert_eq!(app.cleanup_status(&root).0, t!("git-cleanup-waiting"));
        let history = app.git.auto_fetch.history.entry(root.clone()).or_default();
        assert_eq!(
            history.record(
                "12-30 09:42:10",
                Check::Checked(Ok(CleanupResult::Removed(2)))
            ),
            Some(2)
        );
        let removed = history.removed.clone();
        history.record("12-30 09:45:10", Check::FetchFailed);
        assert!(history.latest.contains(t!("git-cleanup-fetch-failed")));
        history.record("12-30 09:48:10", Check::Checked(Ok(CleanupResult::NoGone)));
        let (status, last) = app.cleanup_status(&root);
        assert!(status.contains(t!("git-cleanup-no-gone")));
        assert!(!last.is_empty());
        assert_eq!(last, removed);
        app.open_cleanup_rules();
        shoot_if_asked(&mut app, "cleanup-checked");
        app.palette = app.theme_palette(true);
        shoot_if_asked(&mut app, "cleanup-checked-dark");
        app.frame.renderer = Some(crate::app::snapshot::offscreen(&app, (480.0, 380.0), 2.0));
        shoot_if_asked(&mut app, "cleanup-compact");
        let layout = app.dialog_layout();
        assert!(layout.card.bottom() <= 380.0);
        assert!(
            layout.options.last().unwrap().1.bottom() + 3.0 * crow_layout::QUESTION_LINE_H
                <= layout.confirm.y
        );
    }

    #[test]
    fn deduplicate_fetch_roots_collapses_worktrees_sharing_common_dir() {
        let base = std::env::temp_dir().join(format!("crow-autofetch-{}", std::process::id()));
        let main = base.join("repo");
        let wt = base.join("repo-wt");
        let other = base.join("other");
        let wt_git = main.join(".git/worktrees/repo-wt");
        std::fs::create_dir_all(&wt_git).unwrap();
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::create_dir_all(other.join(".git")).unwrap();
        std::fs::write(wt_git.join("commondir"), "../..\n").unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", wt_git.display())).unwrap();

        let unique = deduplicate_fetch_roots(vec![main.clone(), wt, other.clone()]);
        assert_eq!(unique, vec![main, other]);

        let _ = std::fs::remove_dir_all(&base);
    }
}
