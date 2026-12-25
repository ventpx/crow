//! 分支清理规则与手动预览。两种表单共用可滚动的勾选列表。

use super::branch::Then;
use super::form::FormKind;
use crate::app::{App, TextField};
use crow_config::BranchCleanup;
use crow_editor::git::{CleanupPlan, CleanupProtection};
use crow_i18n::t;
use crow_layout::DialogPart;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CleanupForm {
    pub root: PathBuf,
    pub rows: Vec<(String, bool)>,
    pub plan: Option<CleanupPlan>,
    pub scroll: f32,
}

impl Eq for CleanupForm {}

impl CleanupForm {
    pub fn selected(&self) -> usize {
        self.rows.iter().filter(|(_, checked)| *checked).count()
    }

    pub fn toggle(&mut self, part: DialogPart) {
        match part {
            DialogPart::PushRepo(index) => {
                let Some((_, checked)) = self.rows.get_mut(index) else {
                    return;
                };
                *checked = !*checked;
                if let Some(plan) = &self.plan {
                    // 工作树和对应分支相邻。保留工作树时必须保留分支。
                    let row = &plan.candidates[index];
                    if row.worktree.is_some() && !*checked {
                        self.rows[index + 1].1 = false;
                    } else if row.worktree.is_none()
                        && *checked
                        && index > 0
                        && plan.candidates[index - 1].worktree.is_some()
                    {
                        self.rows[index - 1].1 = true;
                    }
                }
            }
            DialogPart::Copy if self.plan.is_some() => {
                let select = self.selected() != self.rows.len();
                for (_, checked) in &mut self.rows {
                    *checked = select;
                }
            }
            _ => {}
        }
    }
}

pub(super) fn summary(root: &Path, count: usize) -> String {
    t!(
        "git-cleanup-done",
        repo = crow_editor::display_name(root),
        count = count
    )
}

impl App {
    pub(super) fn cleanup_protection(&self, root: &Path) -> CleanupProtection {
        let mut open = self.link.shared.open_roots();
        open.extend(self.git.repositories.iter().cloned());
        open.extend(
            self.editor
                .documents
                .iter()
                .filter_map(|doc| doc.path.clone()),
        );
        CleanupProtection {
            favorites: self
                .state
                .favorite_branches
                .get(root)
                .cloned()
                .unwrap_or_default(),
            open,
            cancelled: Default::default(),
        }
    }

    pub(in crate::app) fn open_cleanup_rules(&mut self) {
        self.git.auto_fetch.cancel_cleanup();
        let Some(root) = self.git.root.clone() else {
            return;
        };
        let rule = self
            .state
            .branch_cleanup
            .get(&root)
            .cloned()
            .unwrap_or_default();
        let remote = self
            .git
            .remotes
            .iter()
            .find(|r| *r == "origin")
            .or(self.git.remotes.first());
        let mut rows: Vec<_> = rule.targets.into_iter().map(|name| (name, true)).collect();
        if let Some(remote) = remote {
            let prefix = format!("{remote}/");
            for branch in &self.git.branches {
                if branch.remote
                    && branch.name.starts_with(&prefix)
                    && !rows.iter().any(|(name, _)| name == &branch.name)
                {
                    rows.push((branch.name.clone(), false));
                }
            }
        }
        self.show_cleanup_form(CleanupForm {
            root,
            rows,
            plan: None,
            scroll: 0.0,
        });
        if let Some(dialog) = &mut self.overlays.form_dialog {
            dialog.copy = rule.require_all;
            dialog.track = rule.automatic;
            dialog.new_window = rule.automatic_worktrees;
        }
    }

    pub(in crate::app) fn preview_branch_cleanup(&mut self) {
        let Some(root) = &self.git.root else { return };
        let rule = self
            .state
            .branch_cleanup
            .get(root)
            .cloned()
            .unwrap_or_default();
        let protection = self.cleanup_protection(root);
        self.git_operate_then(t!("git-cleanup-scan").into(), move |git, root| {
            let plan = git.preview_cleanup(root, &rule, &protection)?;
            Ok((String::new(), Then::Cleanup(plan)))
        });
    }

    pub(super) fn open_cleanup_preview(&mut self, plan: CleanupPlan) {
        let Some(root) = self.git.root.clone() else {
            return;
        };
        if plan.candidates.is_empty() {
            self.flash(t!("git-cleanup-empty"));
            return;
        }
        let rows = plan
            .candidates
            .iter()
            .map(|c| (c.name.clone(), true))
            .collect();
        self.show_cleanup_form(CleanupForm {
            root,
            rows,
            plan: Some(plan),
            scroll: 0.0,
        });
    }

    fn show_cleanup_form(&mut self, form: CleanupForm) {
        self.show_form_dialog(
            FormKind::Cleanup(Box::new(form)),
            TextField::default(),
            DialogPart::Cancel,
        );
    }

    pub(super) fn submit_cleanup(
        &mut self,
        form: CleanupForm,
        require_all: bool,
        automatic: bool,
        automatic_worktrees: bool,
    ) {
        let root = form.root;
        if self.git.root.as_ref() != Some(&root) || !self.git_enabled() {
            self.close_form_dialog();
            return;
        }
        let Some(mut plan) = form.plan else {
            let rule = BranchCleanup {
                targets: form
                    .rows
                    .into_iter()
                    .filter_map(|(name, on)| on.then_some(name))
                    .collect(),
                require_all,
                automatic,
                automatic_worktrees,
            };
            self.update_state(move |state| {
                state.branch_cleanup.insert(root, rule);
            });
            self.close_form_dialog();
            return;
        };
        let rule = self
            .state
            .branch_cleanup
            .get(&root)
            .cloned()
            .unwrap_or_default();
        let protection = self.cleanup_protection(&root);
        let mut checks = form.rows.into_iter();
        plan.candidates.retain(|row| {
            checks
                .next()
                .is_some_and(|(name, on)| on && name == row.name)
        });
        self.git_operate(t!("git-cleanup-delete").into(), move |git, root| {
            git.execute_cleanup(root, &rule, &protection, &plan)
                .map(|n| summary(root, n))
        });
    }
}
