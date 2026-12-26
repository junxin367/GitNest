use crate::parsers::{
    detect_workflow_progress, parse_commit_log_z, parse_diff_numstat_z,
    parse_status_porcelain_v2_z, parse_worktree_list_porcelain_z, resolve_git_dir,
};
use crate::process::{CancelReceiver, GitProcessRunner};
use gitnest_core::{
    CommitSummary, GitNestError, RepositoryStatusSnapshot, Result, WorkspaceRepository,
    WorkspaceWorktree, deterministic_id, normalize_path_identity,
};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct DiscoveredWorktreeSet {
    pub repository: WorkspaceRepository,
    pub worktrees: Vec<WorkspaceWorktree>,
}

#[derive(Debug, Clone, Default)]
pub struct GitCliAdapter {
    pub(crate) runner: GitProcessRunner,
}

impl GitCliAdapter {
    pub fn new(runner: GitProcessRunner) -> Self {
        Self { runner }
    }

    pub fn runner(&self) -> &GitProcessRunner {
        &self.runner
    }

    /// 探测任意 Git 目录及其全部关联 Worktrees
    pub async fn probe_repository(&self, dir: &Path) -> Result<DiscoveredWorktreeSet> {
        let common_out = self
            .runner
            .run_readonly(dir, &["rev-parse", "--git-common-dir"], None)
            .await?;
        let common_raw = String::from_utf8_lossy(&common_out.stdout)
            .trim()
            .to_string();
        let common_path = {
            let p = PathBuf::from(&common_raw);
            if p.is_absolute() { p } else { dir.join(p) }
        };
        let canonical_common = normalize_path_identity(&common_path);
        let repo_id = deterministic_id("repo", &canonical_common);

        let wt_out = self
            .runner
            .run_readonly(dir, &["worktree", "list", "--porcelain", "-z"], None)
            .await?;
        let parsed_wts = parse_worktree_list_porcelain_z(&wt_out.stdout);

        let mut worktrees = Vec::with_capacity(parsed_wts.len());
        let mut worktree_ids = Vec::with_capacity(parsed_wts.len());
        let mut primary_worktree_id = None;

        for (idx, item) in parsed_wts.into_iter().enumerate() {
            let canonical_wt = normalize_path_identity(&item.path);
            let wt_id = deterministic_id("wt", &canonical_wt);
            let is_primary = idx == 0;
            if is_primary {
                primary_worktree_id = Some(wt_id.clone());
            }
            let name = item
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| item.path.to_string_lossy().into_owned());
            let git_dir = resolve_git_dir(&item.path).map(|p| p.to_string_lossy().into_owned());

            worktree_ids.push(wt_id.clone());
            worktrees.push(WorkspaceWorktree {
                id: wt_id,
                repository_id: repo_id.clone(),
                name,
                path: item.path.to_string_lossy().into_owned(),
                canonical_path: canonical_wt,
                git_dir,
                head: item.head,
                branch: item.branch,
                is_primary,
                is_bare: item.is_bare,
                is_detached: item.is_detached,
                is_locked: item.is_locked,
                lock_reason: item.lock_reason,
                is_prunable: item.is_prunable,
                prune_reason: item.prune_reason,
            });
        }

        let repo_name = worktrees
            .first()
            .map(|w| w.name.clone())
            .or_else(|| {
                common_path
                    .parent()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| "repository".to_string());

        Ok(DiscoveredWorktreeSet {
            repository: WorkspaceRepository {
                id: repo_id,
                name: repo_name,
                common_dir: common_path.to_string_lossy().into_owned(),
                canonical_common_dir: canonical_common,
                primary_worktree_id,
                worktree_ids,
            },
            worktrees,
        })
    }

    /// 读取单个 Worktree 的无锁状态快照与最新提交摘要
    pub async fn read_status_snapshot(
        &self,
        worktree_path: &Path,
        repository_id: &str,
        worktree_id: &str,
        content_version: u64,
        cancel: Option<CancelReceiver>,
    ) -> Result<RepositoryStatusSnapshot> {
        let status_out = self
            .runner
            .run_readonly(
                worktree_path,
                &["status", "--porcelain=v2", "--branch", "-z", "-uall"],
                cancel.clone(),
            )
            .await?;

        let workflow = resolve_git_dir(worktree_path)
            .map(|gd| detect_workflow_progress(&gd))
            .unwrap_or_default();

        let recent_commit = self
            .read_head_commit_summary(worktree_path, cancel.clone())
            .await
            .ok()
            .flatten();

        let mut snap = parse_status_porcelain_v2_z(
            &status_out.stdout,
            repository_id,
            worktree_id,
            workflow,
            recent_commit,
            content_version,
        );
        self.populate_snapshot_line_stats(worktree_path, &mut snap, cancel)
            .await;
        Ok(snap)
    }

    async fn populate_snapshot_line_stats(
        &self,
        worktree_path: &Path,
        snap: &mut RepositoryStatusSnapshot,
        cancel: Option<CancelReceiver>,
    ) {
        let staged_map = if snap.staged > 0 {
            self.runner
                .run_readonly(
                    worktree_path,
                    &["diff", "--cached", "--numstat", "-z"],
                    cancel.clone(),
                )
                .await
                .map(|o| parse_diff_numstat_z(&o.stdout))
                .unwrap_or_default()
        } else {
            std::collections::HashMap::new()
        };
        let unstaged_map = if snap.unstaged > 0 {
            self.runner
                .run_readonly(worktree_path, &["diff", "--numstat", "-z"], cancel)
                .await
                .map(|o| parse_diff_numstat_z(&o.stdout))
                .unwrap_or_default()
        } else {
            std::collections::HashMap::new()
        };

        let mut untracked_budget = 150usize;
        for item in &mut snap.changes {
            if let Some(&(a, d, bin)) = staged_map.get(&item.path) {
                item.staged_additions = a;
                item.staged_deletions = d;
                item.is_binary |= bin;
            }
            if let Some(&(a, d, bin)) = unstaged_map.get(&item.path) {
                item.unstaged_additions = a;
                item.unstaged_deletions = d;
                item.is_binary |= bin;
            }
            if item.is_untracked() && untracked_budget > 0 {
                untracked_budget -= 1;
                let full = worktree_path.join(&item.path);
                if let Ok(meta) = std::fs::metadata(&full)
                    && meta.is_file()
                    && meta.len() <= 1_048_576
                    && let Ok(bytes) = std::fs::read(&full)
                {
                    let probe_len = bytes.len().min(8192);
                    if bytes[..probe_len].contains(&0) {
                        item.is_binary = true;
                    } else {
                        let nl = bytes.iter().filter(|&&b| b == b'\n').count();
                        let lines = if bytes.is_empty() {
                            0
                        } else if bytes.ends_with(b"\n") {
                            nl
                        } else {
                            nl + 1
                        };
                        item.unstaged_additions = Some(lines as u32);
                        item.unstaged_deletions = Some(0);
                    }
                }
            }
            item.additions = item.unstaged_additions.or(item.staged_additions);
            item.deletions = item.unstaged_deletions.or(item.staged_deletions);
        }
    }

    async fn read_head_commit_summary(
        &self,
        worktree_path: &Path,
        cancel: Option<CancelReceiver>,
    ) -> Result<Option<CommitSummary>> {
        let format = "--pretty=format:%H\x1f%h\x1f%P\x1f%an\x1f%ae\x1f%aI\x1f%D\x1f%s";
        let out = self
            .runner
            .run_readonly(
                worktree_path,
                &["log", "-n", "1", "--decorate=short", "-z", format],
                cancel,
            )
            .await?;
        Ok(parse_commit_log_z(&out.stdout).into_iter().next())
    }
}

pub(crate) fn resolve_contained_path(worktree_path: &Path, relative_path: &str) -> Result<PathBuf> {
    use std::path::Component;
    let rel = Path::new(relative_path);
    if relative_path.is_empty()
        || rel.is_absolute()
        || rel.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(GitNestError::Workspace(format!(
            "拒绝访问工作树目录之外的文件路径: {relative_path}"
        )));
    }
    Ok(worktree_path.join(rel))
}
