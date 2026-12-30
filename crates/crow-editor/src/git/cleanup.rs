//! 清理已合入指定远端主线、且上游已消失的本地分支。预览和执行共用同一套检查。

use super::*;
use crow_config::BranchCleanup;
use crow_i18n::t;
use std::collections::{BTreeMap, BTreeSet};

use std::sync::atomic::{AtomicBool, Ordering};

/// 由界面提供的保护范围。在后台自动清理期间变更规则时，放弃旧任务。
#[derive(Default)]
pub struct CleanupProtection {
    /// 当前仓库的收藏。
    pub favorites: Vec<(bool, String)>,
    /// 已打开的目录、项目和文件。
    pub open: Vec<PathBuf>,
    /// 用户已开始手动操作或变更规则。
    pub cancelled: Arc<AtomicBool>,
}

/// 定时获取后的检查结果。
#[derive(Debug, PartialEq, Eq)]
pub enum CleanupResult {
    /// 未启用自动清理。
    Disabled,
    /// 开始前已取消。
    Cancelled,
    /// 没有上游已消失的本地分支。
    NoGone,
    /// 候选均未通过规则或保护检查。
    NoMatch,
    /// 已移除的分支和工作树总数。
    Removed(usize),
}

/// 一项可清理的工作树或本地分支。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanupCandidate {
    /// 本地分支名。
    pub name: String,
    /// 预览时的完整提交号。
    pub oid: String,
    /// 已包含本提交的远端主线。
    pub merged_into: Vec<String>,
    /// 有路径时只移除该附属工作树，不删分支。
    pub worktree: Option<PathBuf>,
    upstream: String,
}

/// 一次清理的快照，执行前仍须重新检查。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanupPlan {
    /// 预览时可移除不想删除的候选。
    pub candidates: Vec<CleanupCandidate>,
    targets: BTreeMap<String, String>,
    head: String,
    remote: String,
}

fn changed() -> String {
    t!("git-cleanup-changed").to_owned()
}

impl Git {
    /// 刷新跟踪引用后生成预览。只接受完整的 heads 映射，避免 prune 作用于标签或本地分支。
    ///
    /// # Errors
    /// 仓库未获信任、获取失败或无法核实主线时不提供删除清单。
    pub fn preview_cleanup(
        &self,
        root: &Path,
        rule: &BranchCleanup,
        protection: &CleanupProtection,
    ) -> Result<CleanupPlan, String> {
        let remote = self.cleanup_remote(root)?;
        self.operate(
            root,
            &[
                "fetch",
                "--no-write-fetch-head",
                "--prune",
                "--no-prune-tags",
                "--no-tags",
                "--no-recurse-submodules",
                "--",
                &remote,
            ],
        )?;
        self.cleanup_plan(root, &remote, rule, protection, false)
    }

    /// 仅在自动获取成功后调用。不重复 fetch，不提示输入凭据。
    ///
    /// # Errors
    /// 无法确认已合并、远端状态或工作树状态时不删除。
    pub fn cleanup_after_fetch(
        &self,
        root: &Path,
        rule: &BranchCleanup,
        protection: &CleanupProtection,
    ) -> Result<CleanupResult, String> {
        if !(rule.automatic || rule.automatic_worktrees) {
            return Ok(CleanupResult::Disabled);
        }
        if protection.cancelled.load(Ordering::Acquire) {
            return Ok(CleanupResult::Cancelled);
        }
        if !self
            .branches(root, &Cancel::default())?
            .iter()
            .any(|b| b.gone)
        {
            return Ok(CleanupResult::NoGone);
        }
        let remote = self.cleanup_remote(root)?;
        let plan = self.cleanup_plan(root, &remote, rule, protection, true)?;
        match self.apply_cleanup(root, &plan, protection)? {
            0 => Ok(CleanupResult::NoMatch),
            count => Ok(CleanupResult::Removed(count)),
        }
    }

    /// 只接受用户从预览中保留的候选。重新读取远端和本地，不能追加新的候选。
    ///
    /// # Errors
    /// 预览过期时拒绝执行。执行中一旦失败即停止，已移除的工作树不会回滚。
    pub fn execute_cleanup(
        &self,
        root: &Path,
        rule: &BranchCleanup,
        protection: &CleanupProtection,
        selected: &CleanupPlan,
    ) -> Result<usize, String> {
        let remote = self.cleanup_remote(root)?;
        let fresh = self.cleanup_plan(root, &remote, rule, protection, false)?;
        if selected.remote != fresh.remote
            || selected.head != fresh.head
            || selected.targets != fresh.targets
            || !selected
                .candidates
                .iter()
                .all(|row| fresh.candidates.contains(row))
        {
            return Err(changed());
        }
        self.apply_cleanup(root, selected, protection)
    }

    fn cleanup_remote(&self, root: &Path) -> Result<String, String> {
        self.require_trust(root)?;
        let remote = self.default_remote(root)?;
        let mapping = self.cleanup_read(
            root,
            &["config", "--get-all", &format!("remote.{remote}.fetch")],
        )?;
        if mapping.trim_end() != format!("+refs/heads/*:refs/remotes/{remote}/*")
            || remote.starts_with('-')
            || remote.contains('/')
            || remote == "."
        {
            return Err(t!("git-cleanup-mapping").to_owned());
        }
        Ok(remote)
    }

    fn cleanup_read(&self, root: &Path, args: &[&str]) -> Result<String, String> {
        let mut command = self.command(root);
        command.env("GIT_NO_REPLACE_OBJECTS", "1").args(args);
        let data = self.run(&mut command, STATUS_TIMEOUT, &Cancel::default())?;
        String::from_utf8(data).map_err(|_| changed())
    }

    // 不能把缺少本地跟踪引用当作远端已删。核对服务器实际公布的分支及默认主线。
    fn advertised_heads(
        &self,
        root: &Path,
        remote: &str,
        unattended: bool,
    ) -> Result<(String, BTreeMap<String, String>), String> {
        let mut command = self.command_with(root, true);
        self.ask_through(root, &mut command);
        if !crow_backend::is_remote(root) {
            crate::proxy::apply_for(&mut command, crate::proxy::Scope::Git);
        }
        if unattended {
            command
                .env("GIT_ASKPASS", "false")
                .env("SSH_ASKPASS", "false")
                .env("SSH_ASKPASS_REQUIRE", "force");
        }
        command.args([
            "ls-remote",
            "--symref",
            "--",
            remote,
            "HEAD",
            "refs/heads/*",
        ]);
        let data = self.run(&mut command, OPERATION_TIMEOUT, &Cancel::default())?;
        let text = std::str::from_utf8(&data).map_err(|_| changed())?;
        let mut default = None;
        let mut heads = BTreeMap::new();
        for line in text.lines() {
            let (value, key) = line.split_once('\t').ok_or_else(changed)?;
            if key == "HEAD" {
                if let Some(name) = value.strip_prefix("ref: refs/heads/") {
                    default = Some(name.to_owned());
                }
            } else if let Some(name) = key.strip_prefix("refs/heads/") {
                heads.insert(name.to_owned(), value.to_owned());
            }
        }
        let default = default
            .filter(|name| heads.contains_key(name))
            .ok_or_else(|| t!("git-remote-head-missing").to_owned())?;
        Ok((default, heads))
    }

    fn cleanup_plan(
        &self,
        root: &Path,
        remote: &str,
        rule: &BranchCleanup,
        protection: &CleanupProtection,
        unattended: bool,
    ) -> Result<CleanupPlan, String> {
        let (default, heads) = self.advertised_heads(root, remote, unattended)?;
        let mut targets = BTreeMap::new();
        let mut merged: HashMap<String, Vec<String>> = HashMap::new();
        let mut protected = BTreeSet::from(["main", "master", "dev", "develop", default.as_str()]);
        let prefix = format!("{remote}/");
        let fallback = [format!("{prefix}{default}")];
        let chosen = if rule.targets.is_empty() {
            &fallback[..]
        } else {
            &rule.targets
        };
        for target in chosen {
            let name = target.strip_prefix(&prefix).ok_or_else(changed)?;
            let oid = heads
                .get(name)
                .ok_or_else(|| t!("git-cleanup-missing", name = target.as_str()))?;
            let full = format!("refs/remotes/{target}");
            if !is_commit_hash(oid)
                || self
                    .cleanup_read(root, &["rev-parse", "--verify", &full])?
                    .trim()
                    != oid
            {
                return Err(changed());
            }
            protected.insert(name);
            if targets.insert(full, oid.clone()).is_some() {
                continue;
            }
            let rows = self.cleanup_read(
                root,
                &[
                    "for-each-ref",
                    &format!("--merged={oid}"),
                    "--format=%(refname)%00%(objectname)",
                    "refs/heads",
                ],
            )?;
            for row in rows.lines() {
                merged
                    .entry(row.to_owned())
                    .or_default()
                    .push(target.clone());
            }
        }
        let head = self
            .cleanup_read(root, &["symbolic-ref", "HEAD"])?
            .trim_end()
            .to_owned();
        let trees = self.cleanup_worktrees(root)?;
        let mut candidates = Vec::new();
        let refs = self.cleanup_read(root, &["for-each-ref",
            "--format=%(refname)%00%(objectname)%00%(symref)%00%(upstream)%00%(upstream:remotename)%00%(upstream:remoteref)",
            "refs/heads", "refs/remotes"])?;
        let existing: BTreeSet<_> = refs
            .lines()
            .filter_map(|line| line.split('\0').next())
            .collect();
        for row in refs.lines() {
            let fields: Vec<_> = row.split('\0').collect();
            let [full, oid, "", upstream, source, tracking] = fields.as_slice() else {
                continue;
            };
            let Some(name) = full.strip_prefix("refs/heads/") else {
                continue;
            };
            let Some(original) = tracking.strip_prefix("refs/heads/") else {
                continue;
            };
            if *source != remote
                || *upstream != format!("refs/remotes/{remote}/{original}")
                || existing.contains(upstream)
                || heads.contains_key(original)
                || heads.contains_key(name)
                || *full == head
                || protected.contains(name)
                || protection
                    .favorites
                    .iter()
                    .any(|(remote, fav)| !remote && fav == name)
            {
                continue;
            }
            // 两次读取间分支可能前移，合并结果只对当时的提交有效。
            let Some(matches) = merged.get(&format!("{full}\0{oid}")) else {
                continue;
            };
            if rule.require_all && matches.len() != targets.len() {
                continue;
            }
            let mut row = CleanupCandidate {
                name: name.to_owned(),
                oid: (*oid).to_owned(),
                upstream: (*upstream).to_owned(),
                merged_into: matches.clone(),
                worktree: None,
            };
            if let Some(tree) = trees.iter().find(|t| t.branch() == Some(name)) {
                if (unattended && !rule.automatic_worktrees)
                    || !self.removable_tree(root, &trees, tree, &row, protection)?
                {
                    continue;
                }
                row.worktree = Some(tree.path.clone());
                candidates.push(row.clone());
                row.worktree = None;
            }
            if !unattended || rule.automatic {
                candidates.push(row);
            }
        }
        Ok(CleanupPlan {
            candidates,
            targets,
            head,
            remote: remote.to_owned(),
        })
    }

    fn cleanup_worktrees(&self, root: &Path) -> Result<Vec<Worktree>, String> {
        let check = |path: &Path| {
            let dir = git_dir(path).ok_or_else(changed)?;
            if Operation::detect(&dir).is_some()
                || crow_backend::fs::exists(dir.join("BISECT_START"))
            {
                return Err(changed());
            }
            Ok(())
        };
        check(root)?;
        let trees = self.worktrees(root, &Cancel::default())?;
        for tree in &trees {
            if !tree.prunable {
                check(&tree.path)?;
            }
        }
        Ok(trees)
    }

    fn removable_tree(
        &self,
        root: &Path,
        trees: &[Worktree],
        tree: &Worktree,
        row: &CleanupCandidate,
        protection: &CleanupProtection,
    ) -> Result<bool, String> {
        let path = &tree.path;
        if tree.locked
            || tree.prunable
            || trees.first() == Some(tree)
            || root.starts_with(path)
            || tree.oid.as_ref() != Some(&row.oid)
            || tree.branch() != Some(row.name.as_str())
            || trees.iter().any(|other| {
                other != tree && (other.path.starts_with(path) || other.branch() == tree.branch())
            })
            || protection.open.iter().any(|open| open.starts_with(path))
            || !crow_backend::fs::is_file(path.join(".git"))
        {
            return Ok(false);
        }
        self.require_trust(path)?;
        // status 不报告 assume-unchanged / skip-worktree 文件，子模块也可能藏有未提交内容。
        let index = self.cleanup_read(path, &["ls-files", "-v", "--stage", "-z"])?;
        if index.split('\0').any(|line| {
            !line.is_empty() && (!line.starts_with("H ") || line.starts_with("H 160000 "))
        }) {
            return Ok(false);
        }
        Ok(self
            .cleanup_read(
                path,
                &[
                    "status",
                    "--porcelain=v1",
                    "-z",
                    "--ignored",
                    "--untracked-files=all",
                    "--ignore-submodules=none",
                ],
            )?
            .is_empty())
    }

    fn apply_cleanup(
        &self,
        root: &Path,
        plan: &CleanupPlan,
        protection: &CleanupProtection,
    ) -> Result<usize, String> {
        if plan.candidates.is_empty() {
            return Ok(0);
        }
        // 引用事务不能包含文件系统操作。移除每个目录前单独验证一次引用和工作树。
        let mut verify = format!("symref-verify HEAD {}\n", plan.head);
        for (target, oid) in &plan.targets {
            verify.push_str(&format!("verify {target} {oid}\n"));
        }
        let update = |input: String| {
            if protection.cancelled.load(Ordering::Acquire) {
                return Err(changed());
            }
            self.operate_fed(
                root,
                &["update-ref", "--no-deref", "--stdin"],
                input.into_bytes(),
            )
        };
        for row in &plan.candidates {
            let Some(path) = &row.worktree else { continue };
            update(format!(
                "{verify}verify {}\nverify refs/heads/{} {}\n",
                row.upstream, row.name, row.oid
            ))?;
            let trees = self.cleanup_worktrees(root)?;
            let tree = trees.iter().find(|t| &t.path == path).ok_or_else(changed)?;
            if !self.removable_tree(root, &trees, tree, row, protection)?
                || protection.cancelled.load(Ordering::Acquire)
            {
                return Err(changed());
            }
            let target = crate::host::arg(root, path);
            self.operate(root, &["worktree", "remove", "--end-of-options", &target])?;
        }
        let held = self.cleanup_worktrees(root)?;
        // 上游消失时 branch -d 会改看当前 HEAD，无法表达多主线。用一次引用事务锁定预期值。
        let mut input = verify;
        let mut verified = BTreeSet::new();
        for row in &plan.candidates {
            if row.worktree.is_some() {
                continue;
            }
            if held.iter().any(|tree| tree.branch() == Some(&row.name)) {
                return Err(changed());
            }
            if verified.insert(&row.upstream) {
                input.push_str(&format!("verify {}\n", row.upstream));
            }
            input.push_str(&format!("delete refs/heads/{} {}\n", row.name, row.oid));
        }
        if !verified.is_empty() {
            update(input)?;
            // update-ref 不会像 branch -d 那样清理上游。只解除匹配旧值的跟踪设置，
            // 避免以后创建同名分支时继承已失效的上游；保留其他用户配置。
            for row in plan.candidates.iter().filter(|c| c.worktree.is_none()) {
                let full = format!("refs/heads/{}", row.name);
                if !self
                    .cleanup_read(root, &["for-each-ref", "--format=%(refname)", &full])
                    .is_ok_and(|s| s.is_empty())
                {
                    continue;
                }
                let Some(source) = row
                    .upstream
                    .strip_prefix(&format!("refs/remotes/{}/", plan.remote))
                else {
                    continue;
                };
                let key = format!("branch.{}", row.name);
                if self
                    .operate(
                        root,
                        &[
                            "config",
                            "--local",
                            "--fixed-value",
                            "--unset-all",
                            &format!("{key}.merge"),
                            &format!("refs/heads/{source}"),
                        ],
                    )
                    .is_ok()
                {
                    let _ = self.operate(
                        root,
                        &[
                            "config",
                            "--local",
                            "--fixed-value",
                            "--unset-all",
                            &format!("{key}.remote"),
                            &plan.remote,
                        ],
                    );
                }
            }
        }
        Ok(plan.candidates.len())
    }
}

#[cfg(test)]
mod tests;
