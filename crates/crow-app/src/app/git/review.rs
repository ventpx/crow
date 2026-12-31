//! Native review wizard. Only the last step can issue a write.
mod api;
use super::branch::split_upstream;
use super::form::{FormDialog, FormKind, FormPlan};
use super::question::{QuestionInput, QuestionValue, QuestionView};
use crate::app::{App, NoticeAction, NoticeKind, TextField, UserEvent};
use crow_editor::git::{Forge, PushedBranch, remote_host};
use crow_i18n::t;
use crow_layout::DialogPart;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    Target,
    Details,
    Options,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Review {
    push: PushedBranch,
    host: String,
    project: String,
    target: String,
    branch: String,
    api: bool,
    step: Step,
    preview: String,
    revision: String,
    title: String,
    description: String,
    draft: bool,
    reviewers: String,
    labels: String,
    squash: bool,
    remove: bool,
}

pub(super) enum Reply {
    Offer(Review, bool),
    Next(u64, Review),
    Link(Review, Option<u64>, String, String, bool),
    Browser(u64, String),
    Error(u64, &'static str),
}

impl Review {
    fn github(&self) -> bool {
        self.push.repo.forge == Forge::GitHub
    }
    fn source(&self) -> String {
        format!("{}:{}", self.project, self.push.branch)
    }
    fn destination(&self) -> String {
        format!("{}:{}", self.target, self.branch)
    }
    fn choose_target(&mut self, saved: Option<&str>, origin: Option<&str>) {
        if let Some((project, branch)) = saved.and_then(|s| s.split_once(':'))
            && (self.api || self.github() || project == self.project)
            && self.valid_target(project, branch)
        {
            self.target = project.into();
            self.branch = branch.into();
        } else if let Some(origin) = origin
            && self.valid_target(&self.project, origin)
        {
            self.branch = origin.into();
        }
    }
    fn valid_target(&self, project: &str, branch: &str) -> bool {
        api::project_ok(project, self.github())
            && !branch.is_empty()
            && !branch.chars().any(|c| c.is_control() || c.is_whitespace())
            && !(project.eq_ignore_ascii_case(&self.project) && branch == self.push.branch)
    }

    fn into_action(self) -> NoticeAction {
        if !self.api
            && self.push.repo.forge == Forge::GitLab
            && self.target == self.project
            && (self.branch.is_empty() || self.valid_target(&self.target, &self.branch))
        {
            NoticeAction::MergeRequest {
                url: self.browser(),
                existing: false,
            }
        } else {
            NoticeAction::Review(Box::new(self))
        }
    }

    pub(super) fn view(&self) -> QuestionView {
        let value = |label, text| QuestionValue {
            label,
            text,
            mono: false,
        };
        let input = |label, placeholder| QuestionInput { label, placeholder };
        let mut values = vec![value(t!("git-review-source"), self.source())];
        if self.step != Step::Target {
            values.push(value(t!("git-review-to"), self.destination()));
            values.push(value(t!("git-review-diff"), self.preview.clone()));
        }
        let (inputs, confirm, remember) = match self.step {
            Step::Target => (
                vec![
                    input(t!("git-review-project"), "owner/repo"),
                    input(t!("git-review-branch"), ""),
                ],
                if self.api {
                    t!("git-review-preview")
                } else {
                    t!("git-review-browser")
                },
                if self.api {
                    t!("git-review-browser")
                } else {
                    ""
                },
            ),
            Step::Details => (
                vec![
                    input(t!("git-review-title"), ""),
                    input(t!("git-review-body"), ""),
                ],
                t!("git-review-next"),
                t!("git-review-draft"),
            ),
            Step::Options => {
                values.push(value(t!("git-review-title"), self.title.clone()));
                (
                    vec![
                        input(t!("git-review-users"), "alice, bob"),
                        input(t!("git-review-labels"), "bug, ui"),
                    ],
                    t!("git-form-create"),
                    if self.github() {
                        ""
                    } else {
                        t!("git-review-squash")
                    },
                )
            }
        };
        QuestionView {
            title: format!(
                "{} · {}",
                if self.github() {
                    "GitHub PR"
                } else {
                    "GitLab MR"
                },
                self.host
            ),
            message: (!self.api).then(|| {
                t!(
                    "git-review-offline",
                    cli = if self.github() { "gh" } else { "glab" }
                )
            }),
            message_lines: if self.api { 0 } else { 2 },
            values,
            inputs,
            confirm,
            remember,
        }
    }

    pub(crate) fn remove_option(&self) -> bool {
        self.step == Step::Options && !self.github()
    }
    pub(super) fn plan(&self, d: &FormDialog) -> FormPlan {
        let project = d.name.text().trim();
        let branch = d.second.text().trim();
        let browser = self.step == Step::Target && (!self.api || d.checkout);
        let enabled = match self.step {
            Step::Target => {
                (self.valid_target(project, branch)
                    && (self.api || self.github() || project == self.project))
                    || (browser && project == self.project && branch.is_empty())
            }
            Step::Details => !project.is_empty(),
            Step::Options => true,
        };
        FormPlan {
            confirm: if browser {
                t!("git-review-browser")
            } else {
                self.view().confirm
            },
            enabled,
            problem: (!enabled && self.step == Step::Target)
                .then(|| t!("git-review-invalid").to_owned()),
            ..Default::default()
        }
    }
}

impl App {
    pub(super) fn open_branch_review(&mut self) {
        let Some(root) = self.git.root.clone() else {
            return;
        };
        let tracked = self
            .git
            .branches
            .iter()
            .find(|b| b.current && !b.remote)
            .and_then(|b| b.upstream.as_deref())
            .and_then(|s| split_upstream(s, &self.git.remotes));
        let Some((remote, branch)) = tracked else {
            self.flash(t!("git-review-publish"));
            return;
        };
        if let Some(repo) = self.web_repo(Some(remote)) {
            self.offer_merge_request(
                PushedBranch {
                    root,
                    repo,
                    branch: branch.into(),
                    iid: None,
                },
                true,
            );
        } else {
            self.flash(t!("git-review-unsupported"));
        }
    }

    pub(super) fn offer_merge_request(&mut self, mut push: PushedBranch, open: bool) {
        let Some(host) = remote_host(&push.repo.base) else {
            return;
        };
        let configured = self
            .config
            .git_forges
            .get(&host)
            .and_then(|s| Forge::parse(s));
        let forge = configured.unwrap_or(push.repo.forge);
        push.repo.forge = forge;
        let Some((authority, project)) = push
            .repo
            .base
            .split_once("://")
            .and_then(|(_, s)| s.split_once('/'))
        else {
            return;
        };
        let known = match forge {
            Forge::GitHub => host == "github.com" || configured.is_some(),
            Forge::GitLab => true,
            _ => false,
        };
        if !known
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
            || !api::project_ok(project, forge == Forge::GitHub)
        {
            if open {
                self.flash(t!("git-review-unsupported"));
            }
            return;
        }
        let api = authority.eq_ignore_ascii_case(&host)
            && push.repo.base.starts_with("https://")
            && (configured.is_some() || matches!(host.as_str(), "github.com" | "gitlab.com"));
        let saved = self.state.review_targets.get(&push.repo.base).cloned();
        let mut r = Review {
            project: project.into(),
            target: project.into(),
            host,
            push,
            api,
            branch: String::new(),
            step: Step::Target,
            preview: String::new(),
            revision: String::new(),
            title: String::new(),
            description: String::new(),
            draft: false,
            reviewers: String::new(),
            labels: String::new(),
            squash: false,
            remove: false,
        };
        let tx = self.git.branch.reviews.0.clone();
        if open {
            self.flash(t!("git-review-check"));
        }
        self.spawn_git(UserEvent::GitOperated, move |git| {
            let git = git.ok();
            let default = r.default_branch();
            let local = if default.is_none() {
                git.as_ref().and_then(|git| git.review_base(&r.push))
            } else {
                None
            };
            r.api = default.is_some();
            r.branch = default
                .or_else(|| local.as_ref().map(|(b, _)| b.clone()))
                .unwrap_or_default();
            if !open && r.branch == r.push.branch {
                return;
            }
            let origin = if saved.is_none() {
                git.as_ref().and_then(|git| git.review_origin(&r.push))
            } else {
                None
            };
            r.choose_target(saved.as_deref(), origin.as_deref());
            if r.api
                && let Some((url, status)) = r.existing(!open).ok().flatten()
            {
                let _ = tx.send(Reply::Link(r, None, url, status, false));
                return;
            }
            if !r.github()
                && r.push.iid.is_some()
                && r.target == r.project
                && let Some(url) = r.push.merge_request(|_| Some(Forge::GitLab))
            {
                let _ = tx.send(Reply::Link(r, None, url, String::new(), false));
                return;
            }
            if !r.api
                && !open
                && r.project == r.target
                && local.is_some_and(|(b, empty)| empty && b == r.branch)
            {
                return;
            }
            if !open && r.api && matches!(r.compare(), Ok(None)) {
                return;
            }
            let _ = tx.send(Reply::Offer(r, open));
        });
    }

    pub(in crate::app) fn show_review(&mut self, r: Review) {
        if self.overlays.form_dialog.is_some() {
            self.flash(t!("git-op-busy"));
            return;
        }
        let (first, second) = match r.step {
            Step::Target => (&r.target, &r.branch),
            Step::Details => (&r.title, &r.description),
            Step::Options => (&r.reviewers, &r.labels),
        };
        let mut name = TextField::default();
        name.set_text(first);
        let mut field = TextField::default();
        field.set_text(second);
        self.show_form_dialog(FormKind::Review(Box::new(r)), name, DialogPart::Branch);
        if let Some(d) = &mut self.overlays.form_dialog {
            d.second = field;
            d.checkout = false;
            d.copy = false;
        }
    }

    pub(super) fn submit_review(&mut self) {
        let Some(d) = &mut self.overlays.form_dialog else {
            return;
        };
        let FormKind::Review(review) = &d.kind else {
            return;
        };
        let mut r = *review.clone();
        let browser = r.step == Step::Target && (!r.api || d.checkout);
        let first = d.name.text().trim().to_owned();
        let second = d.second.text().trim().to_owned();
        match r.step {
            Step::Target => {
                r.target = first;
                r.branch = second;
                if browser && (r.github() || r.project == r.target) {
                    let url = r.browser();
                    self.close_form_dialog();
                    self.open_web_link(url, false);
                    return;
                }
            }
            Step::Details => {
                r.title = first;
                r.description = second;
                r.draft = d.checkout;
                r.step = Step::Options;
                self.close_form_dialog();
                self.show_review(r);
                return;
            }
            Step::Options => {
                r.reviewers = first;
                r.labels = second;
                r.squash = d.checkout;
                r.remove = d.copy;
            }
        }
        self.git.branch.review_id += 1;
        let id = u64::MAX - self.git.branch.review_id;
        d.running = Some(id);
        d.error = None;
        let tx = self.git.branch.reviews.0.clone();
        self.spawn_blocking_then(UserEvent::GitOperated, move || {
            let reply = if browser {
                r.browser_fork().map(|url| Reply::Browser(id, url))
            } else {
                r.execute(id)
            }
            .unwrap_or_else(|e| Reply::Error(id, e));
            let _ = tx.send(reply);
        });
    }

    pub(super) fn poll_reviews(&mut self) {
        while let Ok(reply) = self.git.branch.reviews.1.try_recv() {
            let current = |app: &App, id| {
                app.overlays
                    .form_dialog
                    .as_ref()
                    .is_some_and(|d| matches!(d.kind, FormKind::Review(_)) && d.running == Some(id))
            };
            match reply {
                Reply::Offer(r, open)
                    if open
                        && self.git.root.as_ref() == Some(&r.push.root)
                        && self.overlays.form_dialog.is_none() =>
                {
                    self.perform_notice_action(r.into_action())
                }
                Reply::Offer(r, _) => {
                    let branch = r.push.branch.as_str();
                    let message = if self.git.repositories.len() > 1 {
                        t!(
                            "git-repository-branch-pushed",
                            repo = r.project.as_str(),
                            branch = branch
                        )
                    } else {
                        t!("git-branch-pushed", branch = branch)
                    };
                    self.notify_with(NoticeKind::Done, message, r.into_action());
                }
                Reply::Browser(id, url) if current(self, id) => {
                    self.close_form_dialog();
                    self.open_web_link(url, false);
                }
                Reply::Next(id, r) if current(self, id) => {
                    self.close_form_dialog();
                    self.show_review(r);
                }
                Reply::Error(id, msg) if current(self, id) => {
                    self.form_operation_done(id, Some(msg));
                }
                Reply::Link(r, id, url, status, created) => {
                    if id.is_some_and(|id| current(self, id)) {
                        self.close_form_dialog();
                    }
                    if created {
                        let target = r.destination();
                        let key = r.push.repo.base.clone();
                        self.update_state(move |s| {
                            s.review_targets.insert(key, target);
                        });
                    }
                    let message = if status.is_empty() {
                        r.source()
                    } else {
                        format!("{} → {}", r.source(), r.destination())
                    };
                    let action = NoticeAction::MergeRequest {
                        url,
                        existing: true,
                    };
                    if status.is_empty() {
                        self.notify_with(NoticeKind::Done, message, action);
                    } else {
                        self.notify_detailed(NoticeKind::Done, message, status, action);
                    }
                }
                _ => {}
            }
            self.request_redraw();
        }
    }
}
