use chrono::Utc;
use gitnest_core::{
    OperationState, RepositoryStatusSnapshot, RepositoryTarget, Result, WorkflowProgress,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::service::WorkspaceRuntime;

fn build_error_snapshot(
    repository_id: &str,
    worktree_id: &str,
    branch: Option<String>,
    head: &str,
    content_version: u64,
    err_msg: String,
) -> RepositoryStatusSnapshot {
    RepositoryStatusSnapshot {
        repository_id: repository_id.to_string(),
        worktree_id: worktree_id.to_string(),
        branch,
        head: head.to_string(),
        upstream: None,
        ahead: 0,
        behind: 0,
        staged: 0,
        unstaged: 0,
        untracked: 0,
        conflicted: 0,
        changes: Vec::new(),
        workflow: WorkflowProgress::default(),
        operation_state: None,
        changes_revision: None,
        refresh_pending: false,
        stale: false,
        recent_commit: None,
        refreshed_at: Utc::now().to_rfc3339(),
        content_version,
        error: Some(err_msg),
    }
}

impl WorkspaceRuntime {
    /// 1:1 对齐旧版 `workspace:refresh`：
    /// 按跨分组去重后的非裸 Worktree 目标并发限流刷新状态快照；失败或目录缺失记录 `error` 快照供概览页统计 `freshCount` 与 `读取失败`
    pub async fn refresh_all_targets(&self, background: bool) -> Result<()> {
        let (workspace_id, blocked, worktrees) = {
            let guard = self.read_state();
            let mut seen_wt = HashSet::new();
            let mut deduped = Vec::new();
            for target in guard.workspace.targets() {
                if seen_wt.insert(target.worktree_id.clone())
                    && let Some(wt) = guard.workspace.find_worktree(&target.worktree_id)
                    && !wt.is_bare
                {
                    deduped.push(wt.clone());
                }
            }
            (
                guard.workspace.id.clone(),
                guard.workspace_data_blocked.is_some(),
                deduped,
            )
        };
        if blocked || worktrees.is_empty() {
            return Ok(());
        }

        let op_id = (!background).then(|| {
            self.record_operation_start(
                "status-refresh",
                "workspace",
                false,
                worktrees.iter().map(|w| w.id.clone()).collect(),
                format!("正在刷新 {} 个工作目录状态...", worktrees.len()),
            )
        });

        let mut handles = Vec::with_capacity(worktrees.len());
        for wt in worktrees {
            let git = self.git.clone();
            let sem = Arc::clone(&self.refresh_limiter);
            let next_ver = self.revision.load(Ordering::Relaxed) + 1;
            handles.push(tokio::spawn(async move {
                let _permit = sem.acquire_owned().await.ok()?;
                let path = PathBuf::from(&wt.path);
                if !path.exists() {
                    return Some(build_error_snapshot(
                        &wt.repository_id,
                        &wt.id,
                        wt.branch.clone(),
                        &wt.head,
                        next_ver,
                        format!("工作目录不存在: {}", wt.path),
                    ));
                }
                match git
                    .read_status_snapshot(&path, &wt.repository_id, &wt.id, next_ver, None)
                    .await
                {
                    Ok(mut snap) => {
                        snap.stale = false;
                        snap.refresh_pending = false;
                        Some(snap)
                    }
                    Err(err) => Some(build_error_snapshot(
                        &wt.repository_id,
                        &wt.id,
                        wt.branch.clone(),
                        &wt.head,
                        next_ver,
                        err.to_string(),
                    )),
                }
            }));
        }

        let mut refreshed = Vec::new();
        let mut err_count = 0usize;
        for handle in handles {
            if let Ok(Some(snap)) = handle.await {
                if snap.error.is_some() {
                    err_count += 1;
                }
                refreshed.push(snap);
            }
        }

        let all_snapshots: Vec<RepositoryStatusSnapshot> = {
            let mut guard = self.write_state();
            let valid_keys: HashSet<String> =
                guard.workspace.targets().iter().map(|t| t.key()).collect();
            guard.snapshots.retain(|k, _| valid_keys.contains(k));
            for snap in refreshed {
                let key = format!("{}:{}", snap.repository_id, snap.worktree_id);
                guard.snapshots.insert(key, snap);
            }
            guard.snapshots.values().cloned().collect()
        };

        let _ = self.storage.save_snapshots(&workspace_id, &all_snapshots);
        if let Some(id) = op_id {
            let ok_count = all_snapshots.len().saturating_sub(err_count);
            self.finish_operation(
                &id,
                if err_count == 0 || ok_count > 0 {
                    OperationState::Succeeded
                } else {
                    OperationState::Failed
                },
                ok_count,
                err_count,
                "全部仓库状态刷新完成",
            );
        }
        self.bump_revision();
        Ok(())
    }

    pub async fn refresh_single_target(&self, target: &RepositoryTarget) -> Result<()> {
        let (wt, blocked) = {
            let guard = self.read_state();
            (
                guard.workspace.find_worktree(&target.worktree_id).cloned(),
                guard.workspace_data_blocked.is_some(),
            )
        };
        if blocked {
            return Ok(());
        }
        let Some(wt) = wt else {
            return Ok(());
        };
        let next_ver = self.revision.load(Ordering::Relaxed) + 1;
        let path = Path::new(&wt.path);
        let snap = if !path.exists() {
            build_error_snapshot(
                &wt.repository_id,
                &wt.id,
                wt.branch.clone(),
                &wt.head,
                next_ver,
                format!("工作目录不存在: {}", wt.path),
            )
        } else {
            match self
                .git
                .read_status_snapshot(path, &wt.repository_id, &wt.id, next_ver, None)
                .await
            {
                Ok(mut s) => {
                    s.stale = false;
                    s.refresh_pending = false;
                    s
                }
                Err(err) => build_error_snapshot(
                    &wt.repository_id,
                    &wt.id,
                    wt.branch.clone(),
                    &wt.head,
                    next_ver,
                    err.to_string(),
                ),
            }
        };

        let (ws_id, list) = {
            let mut guard = self.write_state();
            guard.snapshots.insert(target.key(), snap);
            (
                guard.workspace.id.clone(),
                guard.snapshots.values().cloned().collect::<Vec<_>>(),
            )
        };
        let _ = self.storage.save_snapshots(&ws_id, &list);
        self.bump_revision();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_non_stale_error_snapshot_for_missing_worktree_directory() {
        let snap = build_error_snapshot(
            "repo_1",
            "wt_1",
            Some("main".into()),
            "abc1234",
            7,
            "missing dir".into(),
        );
        assert_eq!(snap.repository_id, "repo_1");
        assert_eq!(snap.worktree_id, "wt_1");
        assert!(!snap.stale);
        assert!(!snap.refresh_pending);
        assert_eq!(snap.error.as_deref(), Some("missing dir"));
    }
}
