//! 本机的目录偏好。路径相对仓库保存，不修改工作树、忽略规则或暂存区。

use super::*;

impl CommitState {
    pub(crate) fn fold_by_default(&self, root: &Path, dir: &Path) -> bool {
        self.changelists
            .get(root)
            .is_some_and(|p| p.folded_dirs.iter().any(|d| d == dir))
    }

    /// 合并单子目录时保留设过偏好的这一层，确保仍能通过右键撤销。
    pub(super) fn has_directory_rule(&self, root: &Path, dir: &Path) -> bool {
        self.changelists.get(root).is_some_and(|p| {
            p.folded_dirs
                .iter()
                .chain(&p.excluded_dirs)
                .any(|d| d == dir)
        })
    }

    pub(super) fn excluded_in(&self, root: &Path, path: &Path) -> bool {
        self.changelists.get(root).is_some_and(|p| {
            let rel = path.strip_prefix(root).unwrap_or(path);
            p.excluded_dirs.iter().any(|d| rel.starts_with(d))
        })
    }
}

impl App {
    /// 只在打开面板、切换仓库或展开全部时恢复。后台刷新保留手动展开状态。
    pub(in crate::app) fn restore_commit_folds(&mut self) {
        let commit = &mut self.git.commit;
        for (root, prefs) in &commit.changelists {
            if prefs.folded_dirs.is_empty() {
                continue;
            }
            if self.git.root.as_ref() == Some(root) {
                for group in commit.groups_for(Some(root)) {
                    commit
                        .collapsed_dirs
                        .entry(group)
                        .or_default()
                        .extend(prefs.folded_dirs.iter().cloned());
                }
            } else if self.git.repositories.contains(root) {
                for group in commit.other_groups_for(root) {
                    commit.other_collapsed_dirs.extend(
                        prefs
                            .folded_dirs
                            .iter()
                            .map(|d| (root.clone(), group, d.clone())),
                    );
                }
            }
        }
        commit.layout += 1;
    }

    pub(in crate::app::git) fn load_commit_directories(&mut self) {
        self.restore_commit_folds();
        self.load_commit_exclusions();
    }

    fn load_commit_exclusions(&mut self) {
        let commit = &mut self.git.commit;
        commit.picks.excluded_dirs.clear();
        if let Some(root) = &self.git.root
            && let Some(prefs) = commit.changelists.get(root)
        {
            commit
                .picks
                .excluded_dirs
                .extend(prefs.excluded_dirs.iter().map(|d| root.join(d)));
        }
        commit.picks.touch();
    }

    pub(in crate::app) fn toggle_commit_directory(
        &mut self,
        root: PathBuf,
        dir: PathBuf,
        command: MenuCommand,
    ) {
        let commit = &mut self.git.commit;
        let prefs = commit.changelists.entry(root.clone()).or_default();
        let fold = command == MenuCommand::CommitFoldByDefault;
        let dirs = if fold {
            &mut prefs.folded_dirs
        } else {
            &mut prefs.excluded_dirs
        };
        let enable = !dirs.contains(&dir);
        if enable {
            dirs.push(dir.clone());
        } else {
            dirs.retain(|d| d != &dir);
        }
        if fold {
            if self.git.root.as_ref() == Some(&root) {
                for group in commit.groups_for(Some(&root)) {
                    let dirs = commit.collapsed_dirs.entry(group).or_default();
                    if enable {
                        dirs.insert(dir.clone());
                    } else {
                        dirs.remove(&dir);
                    }
                }
            } else {
                for group in commit.other_groups_for(&root) {
                    let key = (root.clone(), group, dir.clone());
                    if enable {
                        commit.other_collapsed_dirs.insert(key);
                    } else {
                        commit.other_collapsed_dirs.remove(&key);
                    }
                }
            }
        } else {
            if enable {
                prefs.checked_untracked.retain(|p| !p.starts_with(&dir));
                let path = root.join(&dir);
                commit.other_checked.retain(|p| !p.starts_with(&path));
                if let Some(kept) = &mut commit.other_kept {
                    kept.retain(|p| !p.starts_with(&path));
                }
                if self.git.root.as_ref() == Some(&root) {
                    commit.picks.clear_directory(&path);
                }
            }
            self.load_commit_exclusions();
        }
        self.persist_changelists(&root);
        self.git.commit.layout += 1;
        self.git.commit.motion = None;
        self.git.commit.fold_motion = None;
        self.git.commit.scroll = self.git.commit.scroll.min(self.commit_max_scroll());
        self.request_redraw();
    }

    pub(super) fn toggle_bulk_checked(&mut self, paths: Vec<PathBuf>) {
        let commit = &self.git.commit;
        let members: HashSet<_> = paths.iter().collect();
        let on = self.git.status.iter().flat_map(|s| &s.entries).any(|e| {
            members.contains(&e.path)
                && !commit.picks.excluded_by_dir(&e.path)
                && commit.file_state(e) != Some(true)
        });
        self.set_bulk_checked(paths, on);
    }

    pub(in crate::app) fn set_bulk_checked(&mut self, mut paths: Vec<PathBuf>, on: bool) {
        if on {
            paths.retain(|p| !self.git.commit.picks.excluded_by_dir(p));
        }
        self.set_commit_checked(&paths, on);
    }
}
