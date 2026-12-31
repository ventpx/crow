//! 远程仓库的网页：由远程地址得出仓库的网址，再拼出提交、分支的网页链接。

/// 托管远程仓库的平台，决定网页链接的写法。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forge {
    /// `github.com` 与自建的 GitHub Enterprise。
    GitHub,
    /// `gitlab.com` 与自建的 GitLab。
    GitLab,
    /// `bitbucket.org`。
    Bitbucket,
    /// Gitea、Forgejo（`codeberg.org`）。
    Gitea,
}

impl Forge {
    /// 设置中写的平台名（`github`、`gitlab`、`bitbucket`、`gitea`，不区分大小写）。
    pub fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "github" => Some(Self::GitHub),
            "gitlab" => Some(Self::GitLab),
            "bitbucket" => Some(Self::Bitbucket),
            "gitea" | "forgejo" => Some(Self::Gitea),
            _ => None,
        }
    }
}

/// 远程仓库的网页：平台和仓库首页的网址（`https://host/owner/repo`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebRepo {
    /// 托管仓库的平台。
    pub forge: Forge,
    /// 仓库首页的网址，末尾不带 `/`。
    pub base: String,
}

impl WebRepo {
    /// 由远程地址 `url` 得出仓库的网页；`forges` 给出自建平台的域名对应哪种平台，其余按域名
    /// 判断，认不出的按 GitHub 的写法。
    ///
    /// 支持 `https://[user@]host[:port]/owner/repo[.git]`、`ssh://[user@]host[:port]/owner/repo`
    /// 和 `user@host:owner/repo`；本地路径、`file://` 地址没有网页，返回 `None`。
    pub fn of(url: &str, forges: impl Fn(&str) -> Option<Forge>) -> Option<Self> {
        let url = url.trim();
        // 网页的协议：http 的远程沿用 http，其余（https、SSH）都是 https。
        let web = if url.starts_with("http://") {
            "http"
        } else {
            "https"
        };
        let (host, path) = match url.split_once("://") {
            Some((scheme, rest)) => {
                if !matches!(scheme, "https" | "http" | "ssh" | "git" | "git+ssh") {
                    return None;
                }
                let (authority, path) = rest.split_once('/')?;
                let host = authority.rsplit('@').next()?;
                // 网页不在 SSH 的端口上：只有 http(s) 保留端口。
                let host = match scheme {
                    "https" | "http" => host,
                    _ => host.split(':').next()?,
                };
                (host, path)
            }
            None => {
                let (authority, path) = url.split_once(':')?;
                let host = authority.rsplit('@').next()?;
                if host.is_empty() || host.contains(['/', '\\']) || path.starts_with('/') {
                    return None;
                }
                (host, path)
            }
        };
        let path = path.trim_end_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path).trim_matches('/');
        if host.is_empty() || !path.contains('/') {
            return None;
        }
        let name = host.split(':').next().unwrap_or(host).to_ascii_lowercase();
        let forge = forges(&name).unwrap_or_else(|| match name.as_str() {
            "bitbucket.org" => Forge::Bitbucket,
            "codeberg.org" => Forge::Gitea,
            _ if name.contains("gitlab") => Forge::GitLab,
            _ if name.contains("gitea") || name.contains("forgejo") => Forge::Gitea,
            _ => Forge::GitHub,
        });
        Some(Self {
            forge,
            base: format!("{web}://{host}/{path}"),
        })
    }

    /// 提交 `oid` 的网页。
    pub fn commit(&self, oid: &str) -> String {
        let at = match self.forge {
            Forge::GitHub | Forge::Gitea => "commit",
            Forge::GitLab => "-/commit",
            Forge::Bitbucket => "commits",
        };
        format!("{}/{at}/{}", self.base, encode(oid))
    }

    /// 远程分支 `branch`（不带远程名）的网页。
    pub fn branch(&self, branch: &str) -> String {
        let at = match self.forge {
            Forge::GitHub => "tree",
            Forge::GitLab => "-/tree",
            Forge::Bitbucket => "src",
            Forge::Gitea => "src/branch",
        };
        format!("{}/{at}/{}", self.base, encode(branch))
    }
}

/// Run only the authenticated forge CLI. Keep request contents out of argv.
pub fn forge_api(forge: Forge, host: &str, endpoint: &str, body: Option<String>) -> Option<String> {
    use super::{Cancel, process};
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(match forge {
        Forge::GitHub => "gh",
        Forge::GitLab => "glab",
        _ => return None,
    });
    cmd.args([
        "api",
        "--hostname",
        host,
        "--method",
        if body.is_some() { "POST" } else { "GET" },
    ])
    .env("GH_PROMPT_DISABLED", "1")
    .env("GLAB_PROMPT_DISABLED", "1")
    .stderr(Stdio::piped());
    if !matches!(host, "github.com" | "gitlab.com") {
        for key in [
            "GH_TOKEN",
            "GITHUB_TOKEN",
            "GITLAB_TOKEN",
            "GITLAB_ACCESS_TOKEN",
            "OAUTH_TOKEN",
        ] {
            cmd.env_remove(key);
        }
    }
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    if body.is_some() {
        cmd.args(["--input", "-"]);
    }
    cmd.arg(endpoint);
    let output = process::run(
        &mut cmd,
        body.unwrap_or_default().into_bytes(),
        std::time::Duration::from_secs(15),
        &Cancel::default(),
    )
    .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

impl super::Git {
    /// Only trust an explicit creation ref that still exists on this remote.
    /// A tracking branch set by push -u is not evidence of ancestry.
    pub fn review_origin(&self, push: &PushedBranch) -> Option<String> {
        let root = &push.root;
        let cancel = super::Cancel::default();
        let mut cmd = self.command(root);
        cmd.args([
            "reflog",
            "show",
            "-100",
            "--format=%gs",
            "--end-of-options",
            &format!("refs/heads/{}", push.branch),
            "--",
        ]);
        let bytes = self.run(&mut cmd, super::STATUS_TIMEOUT, &cancel).ok()?;
        let log = std::str::from_utf8(&bytes).ok()?;
        let start = log.lines().last()?.strip_prefix("branch: Created from ")?;
        if start == "HEAD" {
            return None;
        }
        let remote = self
            .remote_list(root, &cancel)
            .ok()?
            .1
            .into_iter()
            .find(|r| WebRepo::of(&r.url, |_| None).is_some_and(|r| r.base == push.repo.base))?;
        let name = start.strip_prefix("refs/remotes/").unwrap_or(start);
        let name = name
            .strip_prefix(&format!("{}/", remote.name))
            .or_else(|| start.strip_prefix("refs/heads/"))
            .unwrap_or(start);
        if name == "HEAD" || name == push.branch {
            return None;
        }
        let tip = self.tracking_tip(root, &remote.name, name).ok()?;
        (!tip.is_empty()).then(|| name.into())
    }

    /// Offline hint only. Use the tracking refs of the remote actually pushed to.
    pub fn review_base(&self, push: &PushedBranch) -> Option<(String, bool)> {
        let root = &push.root;
        let cancel = super::Cancel::default();
        let remote = self
            .remote_list(root, &cancel)
            .ok()?
            .1
            .into_iter()
            .find(|r| WebRepo::of(&r.url, |_| None).is_some_and(|r| r.base == push.repo.base))?;
        let prefix = format!("refs/remotes/{}/", remote.name);
        let read = |args: &[&str]| {
            let mut cmd = self.command(root);
            cmd.args(args);
            let out = self.run(&mut cmd, super::STATUS_TIMEOUT, &cancel).ok()?;
            Some(String::from_utf8(out).ok()?.trim().to_owned())
        };
        let base = read(&["symbolic-ref", "-q", &format!("{prefix}HEAD")])?;
        let name = base.strip_prefix(&prefix)?.to_owned();
        let head = format!("{prefix}{}", push.branch);
        let empty = read(&[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--shortstat",
            &format!("{base}...{head}"),
            "--",
        ])
        .is_some_and(|out| out.is_empty());
        Some((name, empty))
    }
}

/// 根据 git push --porcelain 的结果提供后续操作，每条结果都绑定实际执行的仓库。
#[derive(Debug, Clone)]
pub enum PushReport {
    /// 已更新分支，可继续创建或查看评审。
    Updated(PushedBranch),
    /// 远端有本地未包含的提交，记录被拒绝的仓库。
    NeedsFetch(std::path::PathBuf),
}

/// 只识别分支的非快进拒绝，不把标签冲突、服务端钩子或远端打印的文本当作落后。
pub(super) fn needs_fetch(stdout: &[u8]) -> bool {
    String::from_utf8_lossy(stdout).lines().any(|line| {
        let Some((refs, reason)) = line.strip_prefix("!\t").and_then(|s| s.split_once('\t')) else {
            return false;
        };
        refs.contains(":refs/heads/")
            && matches!(
                reason,
                "[rejected] (fetch first)" | "[rejected] (non-fast-forward)"
            )
    })
}

/// 推送实际更新的远程分支。只保留去掉凭据的项目地址。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushedBranch {
    /// Local repository used by this particular push.
    pub root: std::path::PathBuf,
    /// 目标分支，不含 refs/heads/ 前缀。
    pub branch: String,
    /// GitLab 返回的已有合并请求编号。
    pub iid: Option<u64>,
    /// Credential-free destination.
    pub repo: WebRepo,
}

impl PushedBranch {
    /// 打开已有的 GitLab 合并请求，或预填远端源分支，由 GitLab 选择默认目标。
    pub fn merge_request(&self, forges: impl Fn(&str) -> Option<Forge>) -> Option<String> {
        let host = super::remote_host(&self.repo.base)?;
        if forges(&host).unwrap_or(self.repo.forge) != Forge::GitLab {
            return None;
        }
        let base = &self.repo.base;
        let path = match self.iid {
            Some(iid) => iid.to_string(),
            None => {
                let source = encode(&self.branch).replace('/', "%2F");
                format!("new?merge_request%5Bsource_branch%5D={source}")
            }
        };
        Some(format!("{base}/-/merge_requests/{path}"))
    }
}

/// 只从 git push --porcelain 的标准输出取实际目标。远端消息仅用于识别同一项目的 MR 编号。
pub(super) fn report_push(
    root: &std::path::Path,
    stdout: &[u8],
    stderr: &[u8],
    reports: &std::sync::mpsc::Sender<PushReport>,
) -> Option<String> {
    let output = String::from_utf8_lossy(stdout);
    let mut repo = None;
    let mut summary = None;
    let mut branches = Vec::new();
    for line in output.lines() {
        if let Some(url) = line.strip_prefix("To ") {
            repo = WebRepo::of(url, |_| None);
            continue;
        }
        let mut fields = line.split('\t');
        let (Some(flag), Some(refs), Some(status)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let Some((source, target)) = refs.split_once(':') else {
            continue;
        };
        fn short(name: &str) -> &str {
            name.strip_prefix("refs/heads/")
                .or_else(|| name.strip_prefix("refs/tags/"))
                .unwrap_or(name)
        }
        summary = Some(format!("{status} {} -> {}", short(source), short(target)));
        if matches!(flag, "*" | " " | "+")
            && let Some(branch) = target.strip_prefix("refs/heads/")
            && let Some(repo) = repo.clone()
        {
            branches.push(PushedBranch {
                root: root.to_owned(),
                repo,
                branch: branch.to_owned(),
                iid: None,
            });
        }
    }
    // 同时更新多个分支时不能把一个分支的 MR 编号套给另一个。
    if let [push] = branches.as_mut_slice() {
        let prefix = format!("{}/-/merge_requests/", push.repo.base);
        push.iid = String::from_utf8_lossy(stderr)
            .split_whitespace()
            .find_map(|word| word.strip_prefix(&prefix)?.parse::<u64>().ok());
    }
    for push in branches {
        let _ = reports.send(PushReport::Updated(push));
    }
    summary
}

/// 把分支名、提交号写进网址的路径：保留 `/`，其余不是字母、数字和 `-._~` 的字节按百分号编码。
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pushes(output: &str, remote: &str) -> Vec<PushedBranch> {
        let (tx, rx) = std::sync::mpsc::channel();
        report_push(
            std::path::Path::new("."),
            output.as_bytes(),
            remote.as_bytes(),
            &tx,
        );
        rx.try_iter()
            .map(|report| match report {
                PushReport::Updated(push) => push,
                _ => panic!("expected a successful push"),
            })
            .collect()
    }

    #[test]
    fn only_branch_divergence_offers_fetch() {
        assert!(needs_fetch(
            b"!\tHEAD:refs/heads/topic\t[rejected] (fetch first)\n"
        ));
        assert!(needs_fetch(
            b"!\trefs/heads/a:refs/heads/a\t[rejected] (non-fast-forward)\r\n"
        ));
        assert!(!needs_fetch(
            b"!\tHEAD:refs/tags/v1\t[rejected] (fetch first)\n"
        ));
        assert!(!needs_fetch(
            b"!\tHEAD:refs/heads/a\t[remote rejected] (pre-receive hook declined)\n"
        ));
    }

    #[test]
    fn gitlab_push_opens_only_the_matching_projects_request() {
        let output = "To git@gitlab.example.com:org/team/app.git\n \tHEAD:refs/heads/topic\t123..456\nDone\n";
        let base = "https://gitlab.example.com/org/team/app/-/merge_requests";
        let message = format!("remote: View merge request for topic:\nremote:   {base}/376   \n");
        let pushed = pushes(output, &message).pop().unwrap();
        assert_eq!(pushed.iid, Some(376));
        assert_eq!(pushed.merge_request(|_| None), Some(format!("{base}/376")));
        assert!(pushed.merge_request(|_| Some(Forge::GitHub)).is_none());
        let unrelated = message.replace("team/app", "team/other");
        assert!(pushes(output, &unrelated)[0].iid.is_none());
    }

    #[test]
    fn gitlab_push_prefills_actual_remote_branch_without_credentials() {
        let output = "To https://user:secret@git.example.com:8443/a/b.git\n+\trefs/heads/local:refs/heads/fix/中+#\tforced update\n";
        let pushed = pushes(
            output,
            "remote: https://unrelated.example.com/-/merge_requests/4",
        )
        .pop()
        .unwrap();
        assert!(pushed.merge_request(|_| None).is_none());
        assert_eq!(
            pushed
                .merge_request(|host| (host == "git.example.com").then_some(Forge::GitLab))
                .unwrap(),
            "https://git.example.com:8443/a/b/-/merge_requests/new?merge_request%5Bsource_branch%5D=fix%2F%E4%B8%AD%2B%23"
        );
    }

    #[test]
    fn gitlab_push_skips_tags_deletions_and_unchanged_branches() {
        let output = "To ssh://git@gitlab.example.com:2222/a/b.git\n=\tHEAD:refs/heads/main\t[up to date]\n-\t:refs/heads/old\t[deleted]\n*\trefs/tags/v1:refs/tags/v1\t[new tag]\n*\tHEAD:refs/heads/new\t[new branch]\nDone\n";
        let pushed = pushes(output, "");
        assert_eq!(pushed.len(), 1);
        assert_eq!(pushed[0].branch, "new");
        assert!(
            pushed[0]
                .merge_request(|_| None)
                .unwrap()
                .starts_with("https://gitlab.example.com/a/b/")
        );
    }
}
