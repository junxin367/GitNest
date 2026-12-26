use gitnest_core::{
    CommandPreflight, GitNestCommand, GitNestError, OperationState, RepositoryTarget, Result,
};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tokio::sync::{Semaphore, watch};

use crate::preflight::{
    command_needs_remote_ads, command_targets, compute_command_state_fingerprint,
};
use crate::service::{BATCH_COMMAND_CONCURRENCY, WorkspaceRuntime};

impl WorkspaceRuntime {
    /// 签发两阶段操作预检令牌（同步缓存快照版本）
    pub fn preflight_command(&self, command: GitNestCommand) -> CommandPreflight {
        let guard = self.read_state();
        self.preflight
            .build_preflight(command, &guard.workspace, &guard.snapshots)
    }

    /// 签发两阶段操作预检令牌（实时刷新目标快照与远程广告引用指纹，对齐旧版 `RepositoryCommandService.preflight`）
    pub async fn preflight_command_live(
        self: &Arc<Self>,
        command: GitNestCommand,
    ) -> CommandPreflight {
        let targets = command_targets(&command);
        for t in &targets {
            self.yield_background_fetch(&t.repository_id);
            let _ = self.refresh_single_target(t).await;
        }
        let remote_heads = self
            .collect_remote_fingerprints_for(&command, &targets)
            .await;
        let guard = self.read_state();
        self.preflight.build_preflight_with_remotes(
            command,
            &guard.workspace,
            &guard.snapshots,
            &remote_heads,
        )
    }

    async fn collect_remote_fingerprints_for(
        &self,
        command: &GitNestCommand,
        targets: &[RepositoryTarget],
    ) -> HashMap<String, String> {
        let mut map = HashMap::new();
        let Some(rem_opt) = command_needs_remote_ads(command) else {
            return map;
        };
        for t in targets {
            if map.contains_key(&t.repository_id) {
                continue;
            }
            if let Some(path) = self.worktree_path(&t.worktree_id)
                && let Some(fp) = self
                    .git
                    .read_remote_heads_fingerprint(&path, rem_opt.as_deref())
                    .await
            {
                map.insert(t.repository_id.clone(), fp);
            }
        }
        map
    }

    async fn revalidate_preflight_before_execution(
        self: &Arc<Self>,
        pf: &CommandPreflight,
    ) -> Result<()> {
        let Some(ref expected_fp) = pf.state_fingerprint else {
            return Ok(());
        };
        {
            let guard = self.read_state();
            if let Some(ref exp_ws) = pf.workspace_id
                && &guard.workspace.id != exp_ws
            {
                return Err(GitNestError::Workspace(
                    "仓库状态已变化，请重新预检。".into(),
                ));
            }
        }
        let targets = command_targets(&pf.command);
        for t in &targets {
            let _ = self.refresh_single_target(t).await;
        }
        let remote_heads = if expected_fp.contains("||rem:") {
            self.collect_remote_fingerprints_for(&pf.command, &targets)
                .await
        } else {
            HashMap::new()
        };
        let latest_fp = {
            let guard = self.read_state();
            compute_command_state_fingerprint(
                &pf.command,
                &guard.workspace,
                &guard.snapshots,
                &remote_heads,
            )
        };
        if &latest_fp != expected_fp {
            return Err(GitNestError::Workspace(
                "仓库状态已变化，请重新预检。".into(),
            ));
        }
        Ok(())
    }

    /// 消费并执行通过预检确认的单仓或多仓批量命令，执行前二次比对仓库状态，自动写入操作中心并支持取消
    pub async fn execute_preflighted(self: &Arc<Self>, preflight_id: &str) -> Result<String> {
        let pf = self.preflight.consume_verified(preflight_id)?;
        let kind_label = pf.command.kind_label().to_string();

        let (cancel_tx, cancel_rx) = watch::channel(false);
        let op_id = self.record_operation_start(
            &kind_label,
            "command",
            false,
            vec![pf.target_summary.clone()],
            format!("正在执行: {} ({})", kind_label, pf.target_summary),
        );
        if let Ok(mut map) = self.active_cancellations.lock() {
            map.insert(op_id.clone(), cancel_tx);
        }

        let exec_res = match self.revalidate_preflight_before_execution(&pf).await {
            Ok(()) => self.dispatch_command(&op_id, pf.command, cancel_rx).await,
            Err(e) => Err(e),
        };

        if let Ok(mut map) = self.active_cancellations.lock() {
            map.remove(&op_id);
        }

        match &exec_res {
            Ok((succ, fail, msg)) => {
                let st = if *fail > 0 && *succ == 0 {
                    OperationState::Failed
                } else {
                    OperationState::Succeeded
                };
                self.finish_operation(&op_id, st, *succ, *fail, msg);
            }
            Err(GitNestError::Cancelled) => {
                self.finish_operation(&op_id, OperationState::Cancelled, 0, 0, "用户已取消操作");
            }
            Err(err) => {
                self.finish_operation(&op_id, OperationState::Failed, 0, 1, err.to_string());
            }
        }

        exec_res.map(|(_, _, msg)| msg)
    }

    pub(crate) async fn dispatch_command(
        self: &Arc<Self>,
        op_id: &str,
        cmd: GitNestCommand,
        cancel_rx: watch::Receiver<bool>,
    ) -> Result<(usize, usize, String)> {
        match cmd {
            GitNestCommand::BatchFetch {
                targets,
                remote,
                prune,
            } => {
                self.run_batch_fetch_deduped(op_id, targets, remote, prune, cancel_rx)
                    .await
            }
            GitNestCommand::BatchPullFfOnly { targets } => {
                self.run_batch_targets_concurrent(
                    op_id,
                    targets,
                    cancel_rx,
                    "快进拉取完成",
                    |rt, t, rx| async move {
                        let Some(path) = rt.worktree_path(&t.worktree_id) else {
                            return Ok(false);
                        };
                        rt.git.pull_ff_only(&path, Some(rx)).await?;
                        let _ = rt.refresh_single_target(&t).await;
                        Ok(true)
                    },
                )
                .await
            }
            GitNestCommand::BatchPush {
                targets,
                remote,
                force_with_lease,
            } => {
                let remote_arc = Arc::new(remote);
                self.run_batch_targets_concurrent(
                    op_id,
                    targets,
                    cancel_rx,
                    "推送完成",
                    move |rt, t, rx| {
                        let rem = Arc::clone(&remote_arc);
                        async move {
                            let (Some(path), branch_opt, needs_upstream) = rt.target_push_meta(&t)
                            else {
                                return Ok(false);
                            };
                            let remote_ref = rem.as_deref().or(needs_upstream.then_some("origin"));
                            let push_strategy = rt.read_state().settings.git.push_strategy;
                            let first_try = rt
                                .git
                                .push(
                                    &path,
                                    remote_ref,
                                    branch_opt.as_deref(),
                                    needs_upstream,
                                    force_with_lease,
                                    Some(rx.clone()),
                                )
                                .await;
                            if let Err(err) = first_try {
                                let msg = err.to_string().to_ascii_lowercase();
                                let rejected = msg.contains("non-fast-forward")
                                    || msg.contains("fetch first")
                                    || msg.contains("rejected");
                                if rejected && !force_with_lease {
                                    rt.git
                                        .pull_with_strategy(&path, push_strategy, Some(rx.clone()))
                                        .await?;
                                    rt.git
                                        .push(
                                            &path,
                                            remote_ref,
                                            branch_opt.as_deref(),
                                            needs_upstream,
                                            false,
                                            Some(rx),
                                        )
                                        .await?;
                                } else {
                                    return Err(err);
                                }
                            }
                            let _ = rt.refresh_single_target(&t).await;
                            Ok(true)
                        }
                    },
                )
                .await
            }
            other => self.dispatch_single_command(other).await,
        }
    }

    /// 多仓库/多 Worktree 智能并发 Fetch：同一父仓库共享 common_dir 仅执行一次远程网络拉取，随后刷新其全部关联 Worktree
    pub(crate) async fn run_batch_fetch_deduped(
        self: &Arc<Self>,
        op_id: &str,
        targets: Vec<RepositoryTarget>,
        remote: Option<String>,
        prune: bool,
        cancel_rx: watch::Receiver<bool>,
    ) -> Result<(usize, usize, String)> {
        let mut by_repo: Vec<(String, Vec<RepositoryTarget>)> = Vec::new();
        for t in targets {
            if let Some((_, list)) = by_repo.iter_mut().find(|(rid, _)| rid == &t.repository_id) {
                list.push(t);
            } else {
                by_repo.push((t.repository_id.clone(), vec![t]));
            }
        }
        let total = by_repo.len().max(1);
        let sem = Arc::new(Semaphore::new(BATCH_COMMAND_CONCURRENCY));
        let done_n = Arc::new(AtomicUsize::new(0));
        let succ_n = Arc::new(AtomicUsize::new(0));
        let fail_n = Arc::new(AtomicUsize::new(0));
        let cancelled = Arc::new(AtomicBool::new(false));
        let remote_arc = Arc::new(remote);

        let mut handles = Vec::with_capacity(by_repo.len());
        for (repo_id, repo_targets) in by_repo {
            let rt = Arc::clone(self);
            let sem_c = Arc::clone(&sem);
            let rx = cancel_rx.clone();
            let rem = Arc::clone(&remote_arc);
            let op = op_id.to_string();
            let (done_c, succ_c, fail_c, cancel_c) = (
                Arc::clone(&done_n),
                Arc::clone(&succ_n),
                Arc::clone(&fail_n),
                Arc::clone(&cancelled),
            );
            handles.push(tokio::spawn(async move {
                let Ok(_permit) = sem_c.acquire_owned().await else {
                    return;
                };
                if *rx.borrow() {
                    cancel_c.store(true, Ordering::SeqCst);
                    return;
                }
                rt.yield_background_fetch(&repo_id);
                let _lock = rt.repo_mutex(&repo_id).lock_owned().await;
                if let Some(anchor) = repo_targets
                    .first()
                    .and_then(|t| rt.worktree_path(&t.worktree_id))
                {
                    match rt
                        .git
                        .fetch(&anchor, rem.as_deref(), prune, Some(rx.clone()))
                        .await
                    {
                        Ok(()) => {
                            succ_c.fetch_add(repo_targets.len(), Ordering::SeqCst);
                        }
                        Err(GitNestError::Cancelled) => {
                            cancel_c.store(true, Ordering::SeqCst);
                            return;
                        }
                        Err(_) => {
                            fail_c.fetch_add(repo_targets.len(), Ordering::SeqCst);
                        }
                    }
                    for wt_target in &repo_targets {
                        let _ = rt.refresh_single_target(wt_target).await;
                    }
                }
                let finished = done_c.fetch_add(1, Ordering::SeqCst) + 1;
                let pct = ((finished * 100) / total) as u8;
                rt.update_operation_progress(
                    &op,
                    pct,
                    succ_c.load(Ordering::SeqCst),
                    fail_c.load(Ordering::SeqCst),
                );
            }));
        }
        for h in handles {
            let _ = h.await;
        }
        if cancelled.load(Ordering::SeqCst) {
            return Err(GitNestError::Cancelled);
        }
        let succ = succ_n.load(Ordering::SeqCst);
        let fail = fail_n.load(Ordering::SeqCst);
        Ok((
            succ,
            fail,
            format!("并发 Fetch 完成: {succ} 成功, {fail} 失败"),
        ))
    }

    pub(crate) async fn run_batch_targets_concurrent<F, Fut>(
        self: &Arc<Self>,
        op_id: &str,
        targets: Vec<RepositoryTarget>,
        cancel_rx: watch::Receiver<bool>,
        summary_prefix: &str,
        worker: F,
    ) -> Result<(usize, usize, String)>
    where
        F: Fn(Arc<Self>, RepositoryTarget, watch::Receiver<bool>) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = Result<bool>> + Send + 'static,
    {
        let total = targets.len().max(1);
        let sem = Arc::new(Semaphore::new(BATCH_COMMAND_CONCURRENCY));
        let worker = Arc::new(worker);
        let done_n = Arc::new(AtomicUsize::new(0));
        let succ_n = Arc::new(AtomicUsize::new(0));
        let fail_n = Arc::new(AtomicUsize::new(0));
        let cancelled = Arc::new(AtomicBool::new(false));

        let mut handles = Vec::with_capacity(targets.len());
        for t in targets {
            let rt = Arc::clone(self);
            let sem_c = Arc::clone(&sem);
            let w = Arc::clone(&worker);
            let rx = cancel_rx.clone();
            let op = op_id.to_string();
            let (done_c, succ_c, fail_c, cancel_c) = (
                Arc::clone(&done_n),
                Arc::clone(&succ_n),
                Arc::clone(&fail_n),
                Arc::clone(&cancelled),
            );
            handles.push(tokio::spawn(async move {
                let Ok(_permit) = sem_c.acquire_owned().await else {
                    return;
                };
                if *rx.borrow() {
                    cancel_c.store(true, Ordering::SeqCst);
                    return;
                }
                rt.yield_background_fetch(&t.repository_id);
                let _lock = rt.repo_mutex(&t.repository_id).lock_owned().await;
                match w(Arc::clone(&rt), t, rx).await {
                    Ok(true) => {
                        succ_c.fetch_add(1, Ordering::SeqCst);
                    }
                    Ok(false) => {}
                    Err(GitNestError::Cancelled) => {
                        cancel_c.store(true, Ordering::SeqCst);
                        return;
                    }
                    Err(_) => {
                        fail_c.fetch_add(1, Ordering::SeqCst);
                    }
                }
                let finished = done_c.fetch_add(1, Ordering::SeqCst) + 1;
                let pct = ((finished * 100) / total) as u8;
                rt.update_operation_progress(
                    &op,
                    pct,
                    succ_c.load(Ordering::SeqCst),
                    fail_c.load(Ordering::SeqCst),
                );
            }));
        }
        for h in handles {
            let _ = h.await;
        }
        if cancelled.load(Ordering::SeqCst) {
            return Err(GitNestError::Cancelled);
        }
        let succ = succ_n.load(Ordering::SeqCst);
        let fail = fail_n.load(Ordering::SeqCst);
        Ok((
            succ,
            fail,
            format!("{summary_prefix}: {succ} 成功, {fail} 失败"),
        ))
    }

    pub(crate) async fn dispatch_single_command(
        self: &Arc<Self>,
        cmd: GitNestCommand,
    ) -> Result<(usize, usize, String)> {
        match cmd {
            GitNestCommand::SwitchBranch { .. }
            | GitNestCommand::CreateBranch { .. }
            | GitNestCommand::RenameBranch { .. }
            | GitNestCommand::DeleteBranch { .. }
            | GitNestCommand::DeleteRemoteBranch { .. }
            | GitNestCommand::SetBranchUpstream { .. }
            | GitNestCommand::CheckoutDetached { .. }
            | GitNestCommand::ResetBranch { .. }
            | GitNestCommand::MergeRef { .. }
            | GitNestCommand::RebaseOnto { .. }
            | GitNestCommand::CherryPickCommit { .. }
            | GitNestCommand::RevertCommit { .. }
            | GitNestCommand::AmendLastCommit { .. }
            | GitNestCommand::SoftUndoLastCommit { .. }
            | GitNestCommand::WorkflowStep { .. } => {
                self.dispatch_branch_and_commit_command(cmd).await
            }
            GitNestCommand::CreateWorktree { .. }
            | GitNestCommand::LockWorktree { .. }
            | GitNestCommand::UnlockWorktree { .. }
            | GitNestCommand::MoveWorktree { .. }
            | GitNestCommand::RemoveWorktree { .. }
            | GitNestCommand::BatchRemoveWorktrees { .. }
            | GitNestCommand::RepairWorktrees { .. }
            | GitNestCommand::BatchPruneWorktrees { .. } => {
                self.dispatch_worktree_command(cmd).await
            }
            other => self.dispatch_misc_command(other).await,
        }
    }
}
