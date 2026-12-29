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
        self.bump_revision();
        let storage = self.storage.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let _ = storage.save_snapshots(&ws_id, &list);
        })
        .await;
        Ok(())
    }

    /// 将指定 Worktree ID 集排入单航道合并式刷新队列，供暂存/取消暂存/丢弃乐观投影后异步精确对账
    pub(crate) fn enqueue_worktree_refresh_ids(self: &Arc<Self>, ids: HashSet<String>) {
        if ids.is_empty() {
            return;
        }
        let should_spawn = {
            let mut q = self.watcher_queue.lock().unwrap_or_else(|e| e.into_inner());
            q.pending_worktree_ids.extend(ids);
            if q.in_flight {
                false
            } else {
                q.in_flight = true;
                true
            }
        };
        if should_spawn {
            self.spawn_watcher_drain_loop();
        }
    }

    /// 合并式文件监听刷新调度：将高频磁盘事件按受影响 Worktree 合并，若刷新正在飞行则追加到待跑集合，完成后自动补跑一轮
    pub(crate) fn schedule_watcher_refresh(self: &Arc<Self>, changed_paths: Option<Vec<PathBuf>>) {
        let matched_wts = changed_paths.as_deref().map(|paths| {
            let guard = self.read_state();
            match_affected_worktree_ids(&guard.workspace, paths)
        });

        let should_spawn = {
            let mut q = self.watcher_queue.lock().unwrap_or_else(|e| e.into_inner());
            match matched_wts {
                Some(ids) if !ids.is_empty() => {
                    q.pending_worktree_ids.extend(ids);
                }
                _ => {
                    q.pending_all = true;
                }
            }
            if q.in_flight {
                false
            } else {
                q.in_flight = true;
                true
            }
        };

        if should_spawn {
            self.spawn_watcher_drain_loop();
        }
    }

    fn spawn_watcher_drain_loop(self: &Arc<Self>) {
        let rt = Arc::clone(self);
        self.tokio_rt.spawn(async move {
            loop {
                let (run_all, batch_wts) = {
                    let mut q = rt.watcher_queue.lock().unwrap_or_else(|e| e.into_inner());
                    if !q.pending_all && q.pending_worktree_ids.is_empty() {
                        q.in_flight = false;
                        break;
                    }
                    let all = std::mem::replace(&mut q.pending_all, false);
                    let wts = std::mem::take(&mut q.pending_worktree_ids);
                    (all, wts)
                };

                if run_all {
                    let _ = rt.refresh_all_targets(true).await;
                } else {
                    let _ = rt.refresh_worktrees_subset(&batch_wts).await;
                }
            }
        });
    }

    pub async fn refresh_worktrees_subset(&self, worktree_ids: &HashSet<String>) -> Result<()> {
        if worktree_ids.is_empty() {
            return Ok(());
        }
        let (workspace_id, blocked, worktrees) = {
            let guard = self.read_state();
            let mut seen_wt = HashSet::new();
            let mut selected = Vec::new();
            for target in guard.workspace.targets() {
                if worktree_ids.contains(&target.worktree_id)
                    && seen_wt.insert(target.worktree_id.clone())
                    && let Some(wt) = guard.workspace.find_worktree(&target.worktree_id)
                    && !wt.is_bare
                {
                    selected.push(wt.clone());
                }
            }
            (
                guard.workspace.id.clone(),
                guard.workspace_data_blocked.is_some(),
                selected,
            )
        };
        if blocked || worktrees.is_empty() {
            return Ok(());
        }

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
        for handle in handles {
            if let Ok(Some(snap)) = handle.await {
                refreshed.push(snap);
            }
        }

        let all_snapshots: Vec<RepositoryStatusSnapshot> = {
            let mut guard = self.write_state();
            for snap in refreshed {
                let key = format!("{}:{}", snap.repository_id, snap.worktree_id);
                guard.snapshots.insert(key, snap);
            }
            guard.snapshots.values().cloned().collect()
        };
        self.bump_revision();
        let storage = self.storage.clone();
        tokio::task::spawn_blocking(move || {
            let _ = storage.save_snapshots(&workspace_id, &all_snapshots);
        });
        Ok(())
    }
}

#[derive(Debug, Default)]
pub(crate) struct WatcherRefreshQueue {
    pub(crate) in_flight: bool,
    pub(crate) pending_all: bool,
    pub(crate) pending_worktree_ids: HashSet<String>,
}

fn match_affected_worktree_ids(
    workspace: &gitnest_core::Workspace,
    changed_paths: &[PathBuf],
) -> HashSet<String> {
    use crate::watcher::is_same_or_descendant_dir;
    let mut matched = HashSet::new();
    for target in workspace.targets() {
        let Some(wt) = workspace.find_worktree(&target.worktree_id) else {
            continue;
        };
        if wt.is_bare {
            continue;
        }
        let wt_dir = Path::new(&wt.path);
        let git_dir = wt.git_dir.as_deref().map(Path::new);
        let common_dir = workspace
            .find_repository(&wt.repository_id)
            .map(|r| Path::new(&r.common_dir));

        let hit = changed_paths.iter().any(|ev_path| {
            is_same_or_descendant_dir(wt_dir, ev_path)
                || is_same_or_descendant_dir(ev_path, wt_dir)
                || git_dir.is_some_and(|gd| is_same_or_descendant_dir(gd, ev_path))
                || common_dir.is_some_and(|cd| is_same_or_descendant_dir(cd, ev_path))
        });
        if hit {
            matched.insert(wt.id.clone());
        }
    }
    matched
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitnest_core::{RepositoryGroup, Workspace, WorkspaceRepository, WorkspaceWorktree};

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

    #[test]
    fn maps_nested_file_event_only_to_matching_worktree_target() {
        let mut ws = Workspace::empty("ws_1", "WS");
        ws.repositories.push(WorkspaceRepository {
            id: "r1".into(),
            name: "ScCutSvr".into(),
            common_dir: r"D:\code\sc\svr\ScCutSvr\.git".into(),
            canonical_common_dir: "d:/code/sc/svr/sccutsvr/.git".into(),
            primary_worktree_id: Some("w1".into()),
            worktree_ids: vec!["w1".into()],
        });
        ws.repositories.push(WorkspaceRepository {
            id: "r2".into(),
            name: "OtherRepo".into(),
            common_dir: r"D:\code\sc\svr\OtherRepo\.git".into(),
            canonical_common_dir: "d:/code/sc/svr/otherrepo/.git".into(),
            primary_worktree_id: Some("w2".into()),
            worktree_ids: vec!["w2".into()],
        });
        ws.worktrees.push(WorkspaceWorktree {
            id: "w1".into(),
            repository_id: "r1".into(),
            name: "ScCutSvr".into(),
            path: "D:/code/sc/svr/ScCutSvr".into(),
            canonical_path: "d:/code/sc/svr/sccutsvr".into(),
            git_dir: Some("D:/code/sc/svr/ScCutSvr/.git".into()),
            head: "a".into(),
            branch: Some("main".into()),
            is_primary: true,
            is_bare: false,
            is_detached: false,
            is_locked: false,
            lock_reason: None,
            is_prunable: false,
            prune_reason: None,
        });
        ws.worktrees.push(WorkspaceWorktree {
            id: "w2".into(),
            repository_id: "r2".into(),
            name: "OtherRepo".into(),
            path: "D:/code/sc/svr/OtherRepo".into(),
            canonical_path: "d:/code/sc/svr/otherrepo".into(),
            git_dir: Some("D:/code/sc/svr/OtherRepo/.git".into()),
            head: "b".into(),
            branch: Some("main".into()),
            is_primary: true,
            is_bare: false,
            is_detached: false,
            is_locked: false,
            lock_reason: None,
            is_prunable: false,
            prune_reason: None,
        });
        ws.groups.push(RepositoryGroup {
            id: "g1".into(),
            name: "Root".into(),
            targets: vec![
                RepositoryTarget::new("r1", "w1"),
                RepositoryTarget::new("r2", "w2"),
            ],
            collapsed: false,
        });

        let matched = match_affected_worktree_ids(
            &ws,
            &[PathBuf::from(
                r"D:\code\sc\svr\ScCutSvr\src\main\java\fai\svr\ScAiEditAgentUtil.java",
            )],
        );
        assert_eq!(matched.len(), 1);
        assert!(matched.contains("w1"));
    }
}
