use gitnest_core::Result;
use std::path::Path;

use crate::client::GitCliAdapter;

pub const PRUNE_WORKTREES_ARGS: &[&str] = &["worktree", "prune", "--verbose", "--expire=now"];
pub const PREVIEW_PRUNE_WORKTREES_ARGS: &[&str] = &[
    "worktree",
    "prune",
    "--dry-run",
    "--verbose",
    "--expire=now",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrunePreviewEntry {
    pub git_dir_name: String,
    pub reason: String,
}

pub fn build_create_worktree_args(
    destination: &str,
    start_point: &str,
    branch: Option<&str>,
    create_branch: bool,
    detached: bool,
) -> Vec<String> {
    if detached {
        return vec![
            "worktree".into(),
            "add".into(),
            "--detach".into(),
            destination.into(),
            start_point.into(),
        ];
    }
    if create_branch {
        return vec![
            "worktree".into(),
            "add".into(),
            "-b".into(),
            branch.unwrap_or_default().into(),
            destination.into(),
            start_point.into(),
        ];
    }
    vec![
        "worktree".into(),
        "add".into(),
        destination.into(),
        branch.unwrap_or_default().into(),
    ]
}

pub fn build_lock_worktree_args(worktree_path: &str, reason: Option<&str>) -> Vec<String> {
    let mut args = vec!["worktree".into(), "lock".into()];
    if let Some(r) = reason.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--reason".into());
        args.push(r.into());
    }
    args.push(worktree_path.into());
    args
}

pub fn build_unlock_worktree_args(worktree_path: &str) -> Vec<String> {
    vec!["worktree".into(), "unlock".into(), worktree_path.into()]
}

pub fn build_move_worktree_args(worktree_path: &str, destination: &str) -> Vec<String> {
    vec![
        "worktree".into(),
        "move".into(),
        worktree_path.into(),
        destination.into(),
    ]
}

pub fn build_repair_worktrees_args(worktree_paths: &[String]) -> Vec<String> {
    let mut args = vec!["worktree".into(), "repair".into()];
    args.extend(worktree_paths.iter().cloned());
    args
}

pub fn build_remove_worktree_args(worktree_path: &str) -> Vec<String> {
    vec!["worktree".into(), "remove".into(), worktree_path.into()]
}

pub fn parse_prune_preview_output(raw: &str) -> Vec<PrunePreviewEntry> {
    let mut entries = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        let rest = trimmed
            .strip_prefix("Removing worktrees/")
            .or_else(|| trimmed.strip_prefix("Removing worktrees\\"));
        if let Some(after) = rest {
            if let Some((name, reason)) = after.split_once(':') {
                entries.push(PrunePreviewEntry {
                    git_dir_name: name.trim().to_string(),
                    reason: reason.trim().to_string(),
                });
            } else {
                entries.push(PrunePreviewEntry {
                    git_dir_name: after.trim().to_string(),
                    reason: String::new(),
                });
            }
        }
    }
    entries
}

impl GitCliAdapter {
    pub async fn create_worktree(
        &self,
        anchor_worktree: &Path,
        new_path: &Path,
        branch: &str,
        create_new_branch: bool,
        start_point: Option<&str>,
    ) -> Result<()> {
        let dest = new_path.to_string_lossy().into_owned();
        let trimmed_branch = branch.trim();
        let detached = trimmed_branch.is_empty();
        let sp = start_point
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("HEAD");
        let args = build_create_worktree_args(
            &dest,
            sp,
            (!detached).then_some(trimmed_branch),
            !detached && create_new_branch,
            detached,
        );
        self.runner
            .run_writable(anchor_worktree, &args, None, None)
            .await
            .map(|_| ())
    }

    pub async fn check_worktree_branch_name(&self, anchor_worktree: &Path, branch: &str) -> bool {
        let trimmed = branch.trim();
        if trimmed.is_empty() || trimmed.starts_with('-') {
            return false;
        }
        self.runner
            .run_readonly(
                anchor_worktree,
                &["check-ref-format", "--branch", trimmed],
                None,
            )
            .await
            .is_ok()
    }

    pub async fn resolve_worktree_revision(
        &self,
        anchor_worktree: &Path,
        revision: &str,
    ) -> Result<String> {
        let spec = format!("{}^{{commit}}", revision.trim());
        let out = self
            .runner
            .run_readonly(
                anchor_worktree,
                &["rev-parse", "--verify", "--end-of-options", &spec],
                None,
            )
            .await?;
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    pub async fn lock_worktree(
        &self,
        anchor_worktree: &Path,
        target_path: &Path,
        reason: Option<&str>,
    ) -> Result<()> {
        let path_str = target_path.to_string_lossy().into_owned();
        let args = build_lock_worktree_args(&path_str, reason);
        self.runner
            .run_writable(anchor_worktree, &args, None, None)
            .await
            .map(|_| ())
    }

    pub async fn unlock_worktree(&self, anchor_worktree: &Path, target_path: &Path) -> Result<()> {
        let path_str = target_path.to_string_lossy().into_owned();
        let args = build_unlock_worktree_args(&path_str);
        self.runner
            .run_writable(anchor_worktree, &args, None, None)
            .await
            .map(|_| ())
    }

    pub async fn move_worktree(
        &self,
        anchor_worktree: &Path,
        old_path: &Path,
        new_path: &Path,
    ) -> Result<()> {
        let old_s = old_path.to_string_lossy().into_owned();
        let new_s = new_path.to_string_lossy().into_owned();
        let args = build_move_worktree_args(&old_s, &new_s);
        self.runner
            .run_writable(anchor_worktree, &args, None, None)
            .await
            .map(|_| ())
    }

    pub async fn remove_worktree(
        &self,
        anchor_worktree: &Path,
        target_path: &Path,
        _force_ignored: bool,
    ) -> Result<()> {
        let path_str = target_path.to_string_lossy().into_owned();
        let args = build_remove_worktree_args(&path_str);
        self.runner
            .run_writable(anchor_worktree, &args, None, None)
            .await
            .map(|_| ())
    }

    pub async fn preview_prune_worktrees(
        &self,
        anchor_worktree: &Path,
    ) -> Result<Vec<PrunePreviewEntry>> {
        let out = self
            .runner
            .run_readonly(anchor_worktree, PREVIEW_PRUNE_WORKTREES_ARGS, None)
            .await?;
        let combined = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), out.stderr);
        Ok(parse_prune_preview_output(&combined))
    }

    pub async fn prune_worktrees(&self, anchor_worktree: &Path) -> Result<()> {
        self.runner
            .run_writable(anchor_worktree, PRUNE_WORKTREES_ARGS, None, None)
            .await
            .map(|_| ())
    }

    pub async fn repair_worktrees(&self, anchor_worktree: &Path) -> Result<()> {
        self.repair_worktrees_with_paths(anchor_worktree, &[]).await
    }

    pub async fn repair_worktrees_with_paths(
        &self,
        anchor_worktree: &Path,
        worktree_paths: &[String],
    ) -> Result<()> {
        let args = build_repair_worktrees_args(worktree_paths);
        self.runner
            .run_writable(anchor_worktree, &args, None, None)
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        PREVIEW_PRUNE_WORKTREES_ARGS, PRUNE_WORKTREES_ARGS, build_create_worktree_args,
        build_lock_worktree_args, build_move_worktree_args, build_remove_worktree_args,
        build_repair_worktrees_args, build_unlock_worktree_args, parse_prune_preview_output,
    };

    #[test]
    fn builds_legacy_worktree_cli_arguments_without_force_flag() {
        assert_eq!(
            build_create_worktree_args("C:\\wt\\det", "HEAD", None, false, true),
            vec!["worktree", "add", "--detach", "C:\\wt\\det", "HEAD"]
        );
        assert_eq!(
            build_create_worktree_args("C:\\wt\\new", "abc1234", Some("feat/wt"), true, false),
            vec!["worktree", "add", "-b", "feat/wt", "C:\\wt\\new", "abc1234"]
        );
        assert_eq!(
            build_create_worktree_args("C:\\wt\\exist", "HEAD", Some("hotfix/a"), false, false),
            vec!["worktree", "add", "C:\\wt\\exist", "hotfix/a"]
        );
        assert_eq!(
            build_lock_worktree_args("C:\\wt\\a", Some("release build")),
            vec!["worktree", "lock", "--reason", "release build", "C:\\wt\\a"]
        );
        assert_eq!(
            build_unlock_worktree_args("C:\\wt\\a"),
            vec!["worktree", "unlock", "C:\\wt\\a"]
        );
        assert_eq!(
            build_move_worktree_args("C:\\wt\\a", "C:\\wt\\b"),
            vec!["worktree", "move", "C:\\wt\\a", "C:\\wt\\b"]
        );
        assert_eq!(
            build_repair_worktrees_args(&["C:\\wt\\b".to_string()]),
            vec!["worktree", "repair", "C:\\wt\\b"]
        );
        let rm_args = build_remove_worktree_args("C:\\wt\\b");
        assert_eq!(rm_args, vec!["worktree", "remove", "C:\\wt\\b"]);
        assert!(!rm_args.iter().any(|a| a.contains("force")));
        assert_eq!(
            PRUNE_WORKTREES_ARGS,
            &["worktree", "prune", "--verbose", "--expire=now"]
        );
        assert_eq!(
            PREVIEW_PRUNE_WORKTREES_ARGS,
            &[
                "worktree",
                "prune",
                "--dry-run",
                "--verbose",
                "--expire=now"
            ]
        );
        let parsed = parse_prune_preview_output(
            "Removing worktrees/alpha-wt: gitdir file points to non-existent location\n",
        );
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].git_dir_name, "alpha-wt");
    }
}
