use crate::process::CancelReceiver;
use gitnest_core::Result;
use std::path::Path;

use crate::client::GitCliAdapter;

pub fn normalize_ls_remote_heads(raw: &str) -> String {
    let mut pairs: Vec<(&str, &str)> = raw
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                return None;
            }
            let (sha, rname) = trimmed
                .split_once('\t')
                .or_else(|| trimmed.split_once(' '))?;
            let sha = sha.trim();
            let rname = rname.trim();
            if sha.is_empty() || rname.is_empty() {
                return None;
            }
            Some((rname, sha))
        })
        .collect();
    pairs.sort_by(|a, b| a.0.cmp(b.0).then_with(|| a.1.cmp(b.1)));
    pairs
        .into_iter()
        .map(|(r, s)| format!("{r}={s}"))
        .collect::<Vec<_>>()
        .join(";")
}

impl GitCliAdapter {
    pub async fn fetch(
        &self,
        worktree_path: &Path,
        remote: Option<&str>,
        prune: bool,
        cancel: Option<CancelReceiver>,
    ) -> Result<()> {
        let mut args = vec!["fetch".to_string()];
        if prune {
            args.push("--prune".to_string());
        }
        if let Some(r) = remote {
            args.push(r.to_string());
        } else {
            args.push("--all".to_string());
        }
        self.runner
            .run_writable(worktree_path, &args, None, cancel)
            .await
            .map(|_| ())
    }

    /// 后台静默自动 Fetch：禁用 GCM 登录弹窗与 SSH 口令交互，避免打断用户前台操作
    pub async fn fetch_background(
        &self,
        worktree_path: &Path,
        remote: Option<&str>,
        prune: bool,
        cancel: Option<CancelReceiver>,
    ) -> Result<()> {
        let mut args = vec!["fetch".to_string()];
        if prune {
            args.push("--prune".to_string());
        }
        if let Some(r) = remote {
            args.push(r.to_string());
        } else {
            args.push("--all".to_string());
        }
        self.runner
            .run_background_network(worktree_path, &args, cancel)
            .await
            .map(|_| ())
    }

    pub async fn pull_ff_only(
        &self,
        worktree_path: &Path,
        cancel: Option<CancelReceiver>,
    ) -> Result<()> {
        self.runner
            .run_writable(worktree_path, &["pull", "--ff-only"], None, cancel)
            .await
            .map(|_| ())
    }

    pub async fn push(
        &self,
        worktree_path: &Path,
        remote: Option<&str>,
        branch: Option<&str>,
        set_upstream: bool,
        force_with_lease: bool,
        cancel: Option<CancelReceiver>,
    ) -> Result<()> {
        let mut args = vec!["push".to_string()];
        if set_upstream {
            args.push("--set-upstream".to_string());
        }
        if force_with_lease {
            args.push("--force-with-lease".to_string());
        }
        if let Some(r) = remote {
            args.push(r.to_string());
            if let Some(b) = branch {
                args.push(b.to_string());
            }
        }
        self.runner
            .run_writable(worktree_path, &args, None, cancel)
            .await
            .map(|_| ())
    }

    pub async fn pull_with_strategy(
        &self,
        worktree_path: &Path,
        strategy: gitnest_core::GitPushStrategy,
        cancel: Option<CancelReceiver>,
    ) -> Result<()> {
        let args: &[&str] = match strategy {
            gitnest_core::GitPushStrategy::Rebase => &["pull", "--rebase"],
            gitnest_core::GitPushStrategy::Merge => &["pull", "--no-rebase"],
        };
        self.runner
            .run_writable(worktree_path, args, None, cancel)
            .await
            .map(|_| ())
    }

    /// 读取远程服务器广告分支引用摘要（用于 `M3-13` 出队执行前二次状态比对）
    pub async fn read_remote_heads_fingerprint(
        &self,
        worktree_path: &Path,
        remote: Option<&str>,
    ) -> Option<String> {
        let rem = remote.unwrap_or("origin");
        let out = self
            .runner
            .run_background_network(
                worktree_path,
                &["ls-remote", "--heads", "--refs", rem],
                None,
            )
            .await
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        Some(normalize_ls_remote_heads(&text))
    }
}

#[cfg(test)]
mod tests {
    use super::normalize_ls_remote_heads;

    #[test]
    fn normalizes_and_sorts_ls_remote_heads_deterministically() {
        let sample = "bbbb2222\trefs/heads/main\naaaa1111\trefs/heads/feature/a\n";
        assert_eq!(
            normalize_ls_remote_heads(sample),
            "refs/heads/feature/a=aaaa1111;refs/heads/main=bbbb2222"
        );
    }
}
