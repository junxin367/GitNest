use chrono::Utc;
use gitnest_core::{
    OperationState, RepositoryStatusSnapshot, RepositoryTarget, Result, WorkflowProgress,
    Workspace, WorkspaceWorktree,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::service::WorkspaceRuntime;

static SNAPSHOT_SAVE_SEQ: AtomicU64 = AtomicU64::new(0);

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

/// 三级抢占式刷新优先级排序：
/// - Tier 0 (`0`)：当前激活 Worktree（`selected_target`），抢占最先执行并即时推送 UI；
/// - Tier 1 (`1..=2`)：侧边栏展开分组（视口可见）中的脏仓库/同仓兄弟 Worktree（`1`）及展开分组中的干净仓库（`2`）；
/// - Tier 2 (`3..=4`)：侧边栏折叠分组中的后台脏仓库（`3`）及后台干净仓库（`4`）。
pub(crate) fn order_worktrees_by_refresh_priority(
    workspace: &Workspace,
    snapshots: &HashMap<String, RepositoryStatusSnapshot>,
    filter_ids: Option<&HashSet<String>>,
) -> (Option<String>, Vec<WorkspaceWorktree>) {
    let selected_wt_id = workspace
        .selected_target
        .as_ref()
        .map(|t| t.worktree_id.clone());
    let selected_repo_id = workspace
        .selected_target
        .as_ref()
        .map(|t| t.repository_id.as_str());

    let mut expanded_wt_ids = HashSet::new();
    for group in &workspace.groups {
        if !group.collapsed {
            for target in &group.targets {
                expanded_wt_ids.insert(target.worktree_id.as_str());
            }
        }
    }
    let has_groups = !workspace.groups.is_empty();

    let mut seen_wt = HashSet::new();
    let mut ranked: Vec<(u8, usize, WorkspaceWorktree)> = Vec::new();
    for (scan_ix, target) in workspace.targets().into_iter().enumerate() {
        if let Some(allow) = filter_ids
            && !allow.contains(&target.worktree_id)
        {
            continue;
        }
        if !seen_wt.insert(target.worktree_id.clone()) {
            continue;
        }
        let Some(wt) = workspace.find_worktree(&target.worktree_id) else {
            continue;
        };
        if wt.is_bare {
            continue;
        }
        let is_active_wt = selected_wt_id.as_deref() == Some(wt.id.as_str());
        let is_active_repo = selected_repo_id == Some(wt.repository_id.as_str());
        let is_expanded = !has_groups || expanded_wt_ids.contains(wt.id.as_str());
        let snap_key = format!("{}:{}", wt.repository_id, wt.id);
        let is_dirty_or_err = snapshots
            .get(&snap_key)
            .is_some_and(|s| s.total_changes() > 0 || s.conflicted > 0 || s.error.is_some());

        let tier = if is_active_wt {
            0
        } else if is_expanded && (is_active_repo || is_dirty_or_err) {
            1
        } else if is_expanded {
            2
        } else if is_dirty_or_err {
            3
        } else {
            4
        };
        ranked.push((tier, scan_ix, wt.clone()));
    }

    ranked.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let active_first = ranked
        .first()
        .filter(|(tier, _, _)| *tier == 0)
        .map(|(_, _, wt)| wt.id.clone());
    let ordered = ranked.into_iter().map(|(_, _, wt)| wt).collect();
    (active_first, ordered)
}

async fn read_single_worktree_snapshot(
    git: &gitnest_git::GitCliAdapter,
    wt: &WorkspaceWorktree,
    next_ver: u64,
) -> RepositoryStatusSnapshot {
    let path = Path::new(&wt.path);
    if !path.exists() {
        return build_error_snapshot(
            &wt.repository_id,
            &wt.id,
            wt.branch.clone(),
            &wt.head,
            next_ver,
            format!("工作目录不存在: {}", wt.path),
        );
    }
    match git
        .read_status_snapshot(path, &wt.repository_id, &wt.id, next_ver, None)
        .await
    {
        Ok(mut snap) => {
            snap.stale = false;
            snap.refresh_pending = false;
            snap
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
}

impl WorkspaceRuntime {
    fn persist_snapshots_coalesced(
        &self,
        workspace_id: String,
        snapshots: Vec<RepositoryStatusSnapshot>,
    ) {
        let seq = SNAPSHOT_SAVE_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
        let storage = self.storage.clone();
        tokio::task::spawn_blocking(move || {
            if SNAPSHOT_SAVE_SEQ.load(Ordering::SeqCst) != seq {
                return;
            }
            let _ = storage.save_snapshots(&workspace_id, &snapshots);
        });
    }

    /// 1:1 对齐旧版 `workspace:refresh` 并升级三级抢占式优先级调度：
    /// 当前激活 Worktree (`Tier 0`) 绕过后台排队最先完成并即时推送到 UI，随后并发刷新可见分组与后台折叠分组。
    pub async fn refresh_all_targets(&self, background: bool) -> Result<()> {
        let (workspace_id, blocked, active_wt_id, mut worktrees) = {
            let guard = self.read_state();
            let (active_first, ordered) =
                order_worktrees_by_refresh_priority(&guard.workspace, &guard.snapshots, None);
            (
                guard.workspace.id.clone(),
                guard.workspace_data_blocked.is_some(),
                active_first,
                ordered,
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

        let mut err_count = 0usize;
        if active_wt_id.is_some() && worktrees.len() > 1 {
            let active_wt = worktrees.remove(0);
            let next_ver = self.revision.load(Ordering::Relaxed) + 1;
            let active_snap = read_single_worktree_snapshot(&self.git, &active_wt, next_ver).await;
            if active_snap.error.is_some() {
                err_count += 1;
            }
            {
                let mut guard = self.write_state();
                let key = format!("{}:{}", active_snap.repository_id, active_snap.worktree_id);
                guard.snapshots.insert(key, active_snap);
            }
            self.bump_revision();
        }

        let mut handles = Vec::with_capacity(worktrees.len());
        for wt in worktrees {
            let git = self.git.clone();
            let sem = Arc::clone(&self.refresh_limiter);
            let next_ver = self.revision.load(Ordering::Relaxed) + 1;
            handles.push(tokio::spawn(async move {
                let _permit = sem.acquire_owned().await.ok()?;
                Some(read_single_worktree_snapshot(&git, &wt, next_ver).await)
            }));
        }

        let mut refreshed = Vec::with_capacity(handles.len());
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

        self.persist_snapshots_coalesced(workspace_id, all_snapshots.clone());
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
        let snap = read_single_worktree_snapshot(&self.git, &wt, next_ver).await;

        let (ws_id, list) = {
            let mut guard = self.write_state();
            guard.snapshots.insert(target.key(), snap);
            (
                guard.workspace.id.clone(),
                guard.snapshots.values().cloned().collect::<Vec<_>>(),
            )
        };
        self.bump_revision();
        self.persist_snapshots_coalesced(ws_id, list);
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
        let (workspace_id, blocked, active_wt_id, mut worktrees) = {
            let guard = self.read_state();
            let (active_first, ordered) = order_worktrees_by_refresh_priority(
                &guard.workspace,
                &guard.snapshots,
                Some(worktree_ids),
            );
            (
                guard.workspace.id.clone(),
                guard.workspace_data_blocked.is_some(),
                active_first,
                ordered,
            )
        };
        if blocked || worktrees.is_empty() {
            return Ok(());
        }

        if active_wt_id.is_some() && worktrees.len() > 1 {
            let active_wt = worktrees.remove(0);
            let next_ver = self.revision.load(Ordering::Relaxed) + 1;
            let active_snap = read_single_worktree_snapshot(&self.git, &active_wt, next_ver).await;
            {
                let mut guard = self.write_state();
                let key = format!("{}:{}", active_snap.repository_id, active_snap.worktree_id);
                guard.snapshots.insert(key, active_snap);
            }
            self.bump_revision();
        }

        let mut handles = Vec::with_capacity(worktrees.len());
        for wt in worktrees {
            let git = self.git.clone();
            let sem = Arc::clone(&self.refresh_limiter);
            let next_ver = self.revision.load(Ordering::Relaxed) + 1;
            handles.push(tokio::spawn(async move {
                let _permit = sem.acquire_owned().await.ok()?;
                Some(read_single_worktree_snapshot(&git, &wt, next_ver).await)
            }));
        }

        let mut refreshed = Vec::with_capacity(handles.len());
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
        self.persist_snapshots_coalesced(workspace_id, all_snapshots);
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

    fn dummy_worktree(repo_id: &str, wt_id: &str, path: &str) -> WorkspaceWorktree {
        WorkspaceWorktree {
            id: wt_id.into(),
            repository_id: repo_id.into(),
            name: wt_id.into(),
            path: path.into(),
            canonical_path: path.to_ascii_lowercase(),
            git_dir: Some(format!("{path}/.git")),
            head: "abc1234".into(),
            branch: Some("main".into()),
            is_primary: true,
            is_bare: false,
            is_detached: false,
            is_locked: false,
            lock_reason: None,
            is_prunable: false,
            prune_reason: None,
        }
    }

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
        ws.worktrees
            .push(dummy_worktree("r1", "w1", "D:/code/sc/svr/ScCutSvr"));
        ws.worktrees
            .push(dummy_worktree("r2", "w2", "D:/code/sc/svr/OtherRepo"));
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

    #[test]
    fn orders_worktrees_by_three_tier_preemptive_priority() {
        let mut ws = Workspace::empty("ws_prio", "PriorityWS");
        ws.worktrees
            .push(dummy_worktree("r_collapsed", "w_collapsed", "D:/repos/c"));
        ws.worktrees
            .push(dummy_worktree("r_clean", "w_clean", "D:/repos/clean"));
        ws.worktrees
            .push(dummy_worktree("r_dirty", "w_dirty", "D:/repos/dirty"));
        ws.worktrees
            .push(dummy_worktree("r_active", "w_active", "D:/repos/active"));

        ws.groups.push(RepositoryGroup {
            id: "g_collapsed".into(),
            name: "Collapsed".into(),
            targets: vec![RepositoryTarget::new("r_collapsed", "w_collapsed")],
            collapsed: true,
        });
        ws.groups.push(RepositoryGroup {
            id: "g_open".into(),
            name: "Open".into(),
            targets: vec![
                RepositoryTarget::new("r_clean", "w_clean"),
                RepositoryTarget::new("r_dirty", "w_dirty"),
                RepositoryTarget::new("r_active", "w_active"),
            ],
            collapsed: false,
        });
        ws.selected_target = Some(RepositoryTarget::new("r_active", "w_active"));

        let mut snaps = HashMap::new();
        let mut dirty_snap = build_error_snapshot(
            "r_dirty",
            "w_dirty",
            Some("main".into()),
            "111",
            1,
            "e".into(),
        );
        dirty_snap.error = None;
        dirty_snap.unstaged = 3;
        snaps.insert("r_dirty:w_dirty".into(), dirty_snap);

        let (active_first, ordered) = order_worktrees_by_refresh_priority(&ws, &snaps, None);
        assert_eq!(active_first.as_deref(), Some("w_active"));
        let ids: Vec<&str> = ordered.iter().map(|w| w.id.as_str()).collect();
        assert_eq!(ids, vec!["w_active", "w_dirty", "w_clean", "w_collapsed"]);
    }
}
