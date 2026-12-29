#[cfg(test)]
mod tests;
use super::{Reply, Review, Step};
use crow_config::Json;
use crow_editor::git::forge_api;
use crow_i18n::t;

pub(super) fn project_ok(path: &str, github: bool) -> bool {
    let parts = path.split('/').count();
    parts >= 2
        && (!github || parts == 2)
        && path.split('/').all(|p| {
            !matches!(p, "" | "." | "..")
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
}

fn esc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
fn text<'a>(j: &'a Json, k: &str) -> Option<&'a str> {
    j.get(k)?.as_str()
}
fn num(j: &Json, k: &str) -> Option<u64> {
    Some(j.get(k)?.as_number()? as u64)
}
fn list(s: &str) -> impl Iterator<Item = &str> {
    s.split(',').map(str::trim).filter(|s| !s.is_empty())
}
fn strings(s: &str) -> Json {
    Json::Array(list(s).map(|s| Json::String(s.into())).collect())
}

impl Review {
    fn call(&self, path: &str, body: Option<Json>) -> Option<Json> {
        if !self.api {
            return None;
        }
        #[cfg(test)]
        if let Some(result) = tests::response(path, body.as_ref()) {
            return result;
        }
        let raw = forge_api(
            self.push.repo.forge,
            &self.host,
            path,
            body.map(|v| v.compact()),
        )?;
        Json::parse(&raw)
    }
    fn repo(&self, name: &str) -> String {
        if self.github() {
            format!("repos/{name}")
        } else {
            format!("projects/{}", esc(name))
        }
    }
    fn get(&self, path: &str) -> Option<Json> {
        self.call(path, None)
    }
    fn project_id(&self, name: &str) -> Option<u64> {
        num(&self.get(&self.repo(name))?, "id")
    }
    pub(super) fn default_branch(&self) -> Option<String> {
        Some(text(&self.get(&self.repo(&self.project))?, "default_branch")?.into())
    }
    fn head(&self) -> String {
        format!(
            "{}:{}",
            self.project.split('/').next().unwrap_or_default(),
            self.push.branch
        )
    }
    pub(super) fn browser(&self) -> String {
        let source = esc(&self.push.branch);
        let base = esc(&self.branch);
        if self.github() {
            let head = if self.target == self.project {
                source
            } else {
                format!(
                    "{}:{source}",
                    self.project.split('/').next().unwrap_or_default()
                )
            };
            let spec = if base.is_empty() {
                head
            } else {
                format!("{base}...{head}")
            };
            format!(
                "https://{}/{}/compare/{spec}?expand=1",
                self.host, self.target
            )
        } else {
            let mut url = format!(
                "{}/-/merge_requests/new?merge_request%5Bsource_branch%5D={source}",
                self.push.repo.base
            );
            if !base.is_empty() {
                url.push_str(&format!("&merge_request%5Btarget_branch%5D={base}"));
            }
            url
        }
    }
    pub(super) fn browser_fork(&self) -> Result<String, &'static str> {
        let id = self
            .project_id(&self.target)
            .ok_or(t!("git-review-error"))?;
        Ok(format!(
            "{}&merge_request%5Btarget_project_id%5D={id}",
            self.browser()
        ))
    }
    fn link(&self, n: u64) -> String {
        let path = if self.github() {
            "pull"
        } else {
            "-/merge_requests"
        };
        format!("https://{}/{}/{path}/{n}", self.host, self.target)
    }
    fn status(&self, n: u64) -> String {
        let repo = self.repo(&self.target);
        let path = if self.github() {
            format!("{repo}/pulls/{n}")
        } else {
            format!("{repo}/merge_requests/{n}")
        };
        let Some(j) = self.get(&path) else {
            return format!("#{n}");
        };
        let (merge, ci) = if self.github() {
            let ci = j.get("head").and_then(|h| text(h, "sha")).and_then(|sha| {
                let checks = self.get(&format!("{repo}/commits/{}/check-runs", esc(sha)))?;
                let runs = checks.get("check_runs")?.as_array()?;
                if runs.is_empty()
                    || num(&checks, "total_count").is_some_and(|n| n > runs.len() as u64)
                {
                    return None;
                }
                Some(
                    if runs.iter().any(|c| {
                        matches!(
                            text(c, "conclusion"),
                            Some("failure" | "cancelled" | "timed_out" | "action_required")
                        )
                    }) {
                        "failure"
                    } else if runs.iter().all(|c| {
                        matches!(
                            text(c, "conclusion"),
                            Some("success" | "skipped" | "neutral")
                        )
                    }) {
                        "success"
                    } else {
                        "pending"
                    },
                )
            });
            (text(&j, "mergeable_state"), ci)
        } else {
            (
                text(&j, "detailed_merge_status"),
                j.get("head_pipeline").and_then(|v| text(v, "status")),
            )
        };
        format!("#{n} · {} · CI {}", merge.unwrap_or("?"), ci.unwrap_or("?"))
    }

    pub(super) fn existing(
        &mut self,
        discover: bool,
    ) -> Result<Option<(String, String)>, &'static str> {
        let repo = self.repo(&self.target);
        let err = t!("git-review-error");
        // A pushed topic may already target a non-default branch. Never broaden
        // the query once the user has confirmed a specific target.
        let (mut path, id) = if self.github() {
            (
                format!("{repo}/pulls?state=open&head={}", esc(&self.head())),
                None,
            )
        } else {
            (
                format!(
                    "{repo}/merge_requests?state=opened&scope=all&source_branch={}",
                    esc(&self.push.branch)
                ),
                Some(self.project_id(&self.project).ok_or(err)?),
            )
        };
        if !discover {
            path.push_str(if self.github() {
                "&base="
            } else {
                "&target_branch="
            });
            path.push_str(&esc(&self.branch));
        }
        let rows = self.get(&path).ok_or(err)?;
        let mut candidate = None;
        for row in rows.as_array().ok_or(err)? {
            let n = if let Some(id) = id {
                if num(row, "source_project_id") != Some(id) {
                    continue;
                }
                num(row, "iid")
            } else {
                if !row
                    .get("head")
                    .and_then(|h| h.get("repo"))
                    .and_then(|r| text(r, "full_name"))
                    .is_some_and(|s| s.eq_ignore_ascii_case(&self.project))
                {
                    continue;
                }
                num(row, "number")
            }
            .ok_or(err)?;
            if discover {
                let branch = if self.github() {
                    row.get("base").and_then(|b| text(b, "ref"))
                } else {
                    text(row, "target_branch")
                };
                let Some(branch) = branch else { continue };
                if branch != self.branch {
                    if candidate.is_none() {
                        candidate = Some((n, branch.to_owned()));
                    }
                    continue;
                }
            }
            return Ok(Some((self.link(n), self.status(n))));
        }
        if let Some((n, branch)) = candidate {
            self.branch = branch;
            return Ok(Some((self.link(n), self.status(n))));
        }
        Ok(None)
    }
    pub(super) fn compare(&self) -> Result<Option<(String, String, String)>, &'static str> {
        let err = t!("git-review-error");
        let path = if self.github() {
            let head = if self.target == self.project {
                self.push.branch.clone()
            } else {
                self.head()
            };
            format!(
                "{}/compare/{}...{}",
                self.repo(&self.target),
                esc(&self.branch),
                esc(&head)
            )
        } else {
            let mut path = format!(
                "{}/repository/compare?from={}&to={}",
                self.repo(&self.project),
                esc(&self.branch),
                esc(&self.push.branch)
            );
            if self.project != self.target {
                path.push_str(&format!(
                    "&from_project_id={}",
                    self.project_id(&self.target).ok_or(err)?
                ));
            }
            path
        };
        let data = self.get(&path).ok_or(err)?;
        if data.get("compare_timeout").and_then(Json::as_bool) == Some(true) {
            return Err(err);
        }
        let commits = data.get("commits").and_then(Json::as_array).ok_or(err)?;
        let count = num(&data, "ahead_by").unwrap_or(commits.len() as u64);
        let files = data
            .get(if self.github() { "files" } else { "diffs" })
            .and_then(Json::as_array)
            .ok_or(err)?;
        if count == 0 || files.is_empty() {
            return Ok(None);
        }
        let title = commits
            .last()
            .and_then(|c| {
                if self.github() {
                    text(c.get("commit")?, "message")
                } else {
                    text(c, "title")
                }
            })
            .and_then(|s| s.lines().next())
            .unwrap_or(&self.push.branch);
        let names = files
            .iter()
            .take(3)
            .filter_map(|f| {
                text(
                    f,
                    if self.github() {
                        "filename"
                    } else {
                        "new_path"
                    },
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let summary = t!(
            "git-review-summary",
            count = count as usize,
            files = files.len()
        );
        let revision = if self.github() {
            text(commits.last().ok_or(err)?, "sha")
        } else {
            data.get("commit").and_then(|v| text(v, "id"))
        }
        .ok_or(err)?;
        Ok(Some((
            format!("{summary} · {names}"),
            title.into(),
            revision.into(),
        )))
    }

    pub(super) fn execute(mut self, id: u64) -> Result<Reply, &'static str> {
        if let Some((url, status)) = self.existing(false)? {
            return Ok(Reply::Link(self, Some(id), url, status, false));
        }
        let (preview, title, revision) = self.compare()?.ok_or(t!("git-review-empty"))?;
        if self.step == Step::Target {
            self.revision = revision.clone();
            self.step = Step::Details;
            self.preview = preview;
            self.title = title;
            return Ok(Reply::Next(id, self));
        }
        if self.step != Step::Options || self.preview != preview || self.revision != revision {
            return Err(t!("git-review-changed"));
        }
        let err = t!("git-review-create-error");
        let repo = self.repo(&self.target);
        let mut partial = false;
        let n = if self.github() {
            let mut fields = vec![
                ("title", Json::String(self.title.clone())),
                ("body", Json::String(self.description.clone())),
                ("base", Json::String(self.branch.clone())),
                ("draft", Json::Bool(self.draft)),
                (
                    "head",
                    Json::String(if self.project == self.target {
                        self.push.branch.clone()
                    } else {
                        self.head()
                    }),
                ),
            ];
            if self.project != self.target {
                fields.push((
                    "head_repo",
                    Json::String(
                        self.project
                            .split('/')
                            .next_back()
                            .unwrap_or_default()
                            .into(),
                    ),
                ));
            }
            let pr = self
                .call(&format!("{repo}/pulls"), Some(Json::object(fields)))
                .ok_or(err)?;
            let n = num(&pr, "number").ok_or(err)?;
            for (path, key, s) in [
                (
                    format!("pulls/{n}/requested_reviewers"),
                    "reviewers",
                    &self.reviewers,
                ),
                (format!("issues/{n}/labels"), "labels", &self.labels),
            ] {
                if !s.is_empty()
                    && self
                        .call(
                            &format!("{repo}/{path}"),
                            Some(Json::object([(key, strings(s))])),
                        )
                        .is_none()
                {
                    partial = true;
                }
            }
            n
        } else {
            let mut reviewers = Vec::new();
            for name in list(&self.reviewers) {
                let users = self
                    .get(&format!("users?username={}", esc(name)))
                    .ok_or(err)?;
                let user = users
                    .as_array()
                    .and_then(|v| {
                        v.iter().find(|u| {
                            text(u, "username").is_some_and(|s| s.eq_ignore_ascii_case(name))
                        })
                    })
                    .ok_or(t!("git-review-user-error"))?;
                reviewers.push(user.get("id").ok_or(err)?.clone());
            }
            let title = if self.draft {
                format!("Draft: {}", self.title)
            } else {
                self.title.clone()
            };
            let data = Json::object([
                ("title", Json::String(title)),
                ("description", Json::String(self.description.clone())),
                ("source_branch", Json::String(self.push.branch.clone())),
                ("target_branch", Json::String(self.branch.clone())),
                (
                    "target_project_id",
                    Json::Number(self.project_id(&self.target).ok_or(err)? as f64),
                ),
                ("labels", Json::String(self.labels.clone())),
                ("reviewer_ids", Json::Array(reviewers)),
                ("squash", Json::Bool(self.squash)),
                ("remove_source_branch", Json::Bool(self.remove)),
            ]);
            let mr = self
                .call(
                    &format!("{}/merge_requests", self.repo(&self.project)),
                    Some(data),
                )
                .ok_or(err)?;
            num(&mr, "iid").ok_or(err)?
        };
        let url = self.link(n);
        let mut status = self.status(n);
        if partial {
            status.push_str(t!("git-review-partial"));
        }
        Ok(Reply::Link(self, Some(id), url, status, true))
    }
}
