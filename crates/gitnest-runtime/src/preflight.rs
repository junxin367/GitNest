use chrono::Utc;
use gitnest_core::{
    CommandImpact, CommandPreflight, CommandWarning, GitNestCommand, GitNestError,
    RepositoryStatusSnapshot, RepositoryTarget, Result, WarningSeverity, Workspace,
};
use std::collections::HashMap;
use std::sync::Mutex;
use uuid::Uuid;

const DEFAULT_PREFLIGHT_TTL_MS: i64 = 60_000;
const MAX_STORED_PREFLIGHTS: usize = 64;

pub fn command_targets(command: &GitNestCommand) -> Vec<RepositoryTarget> {
    match command {
        GitNestCommand::BatchFetch { targets, .. }
        | GitNestCommand::BatchPullFfOnly { targets }
        | GitNestCommand::BatchPush { targets, .. }
        | GitNestCommand::BatchRemoveWorktrees { targets, .. } => targets.clone(),
        GitNestCommand::SwitchBranch { target, .. }
        | GitNestCommand::CreateBranch { target, .. }
        | GitNestCommand::RenameBranch { target, .. }
        | GitNestCommand::DeleteBranch { target, .. }
        | GitNestCommand::DeleteRemoteBranch { target, .. }
        | GitNestCommand::SetBranchUpstream { target, .. }
        | GitNestCommand::AmendLastCommit { target, .. }
        | GitNestCommand::SoftUndoLastCommit { target, .. }
        | GitNestCommand::MarkConflictsResolved { target, .. }
        | GitNestCommand::CreateStash { target, .. }
        | GitNestCommand::RemoveWorktree { target, .. }
        | GitNestCommand::LockWorktree { target, .. }
        | GitNestCommand::UnlockWorktree { target }
        | GitNestCommand::MoveWorktree { target, .. }
        | GitNestCommand::RepairWorktrees { target }
        | GitNestCommand::AppendGitignore { target, .. }
        | GitNestCommand::ResetBranch { target, .. }
        | GitNestCommand::WorkflowStep { target, .. }
        | GitNestCommand::CherryPickCommit { target, .. }
        | GitNestCommand::RevertCommit { target, .. }
        | GitNestCommand::CheckoutDetached { target, .. }
        | GitNestCommand::MergeRef { target, .. }
        | GitNestCommand::RebaseOnto { target, .. }
        | GitNestCommand::AddRemote { target, .. }
        | GitNestCommand::SetRemoteUrl { target, .. }
        | GitNestCommand::RenameRemote { target, .. }
        | GitNestCommand::RemoveRemote { target, .. }
        | GitNestCommand::CreateTag { target, .. }
        | GitNestCommand::DeleteTag { target, .. }
        | GitNestCommand::PushTag { target, .. } => vec![target.clone()],
        GitNestCommand::BatchPruneWorktrees { .. } | GitNestCommand::CreateWorktree { .. } => {
            Vec::new()
        }
    }
}

pub fn command_needs_remote_ads(command: &GitNestCommand) -> Option<Option<String>> {
    match command {
        GitNestCommand::BatchPullFfOnly { .. } => Some(None),
        GitNestCommand::BatchPush { remote, .. } => Some(remote.clone()),
        _ => None,
    }
}

pub fn compute_command_state_fingerprint(
    command: &GitNestCommand,
    workspace: &Workspace,
    snapshots: &HashMap<String, RepositoryStatusSnapshot>,
    remote_heads: &HashMap<String, String>,
) -> String {
    let mut parts = vec![format!("ws={}", workspace.id)];
    for t in command_targets(command) {
        let key = t.key();
        let wt_path = workspace
            .find_worktree(&t.worktree_id)
            .map(|w| w.canonical_path.as_str())
            .unwrap_or("missing");
        if let Some(s) = snapshots.get(&key) {
            let dirty_sig = format!(
                "{}:{}:{}:{}:{}",
                s.is_dirty(),
                s.staged,
                s.unstaged,
                s.untracked,
                s.conflicted
            );
            parts.push(format!(
                "t={key}|p={wt_path}|h={}|b={}|d={dirty_sig}|u={}|ab={}:{}",
                s.head,
                s.branch.as_deref().unwrap_or("(detached)"),
                s.upstream.as_deref().unwrap_or(""),
                s.ahead,
                s.behind
            ));
        } else {
            parts.push(format!("t={key}|p={wt_path}|snap=none"));
        }
        if let Some(rem_fp) = remote_heads.get(&t.repository_id) {
            parts.push(format!("rem:{}={rem_fp}", t.repository_id));
        }
    }
    parts.join("||")
}

/// 两阶段 `Preflight -> Execute` 预检签发、60s 有效期与出队二次状态指纹核验引擎
#[derive(Debug, Default)]
pub struct PreflightEngine {
    issued: Mutex<HashMap<String, CommandPreflight>>,
}

impl PreflightEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn build_preflight(
        &self,
        command: GitNestCommand,
        workspace: &Workspace,
        snapshots: &HashMap<String, RepositoryStatusSnapshot>,
    ) -> CommandPreflight {
        self.build_preflight_with_remotes(command, workspace, snapshots, &HashMap::new())
    }

    pub fn build_preflight_with_remotes(
        &self,
        command: GitNestCommand,
        workspace: &Workspace,
        snapshots: &HashMap<String, RepositoryStatusSnapshot>,
        remote_heads: &HashMap<String, String>,
    ) -> CommandPreflight {
        let now_ms = Utc::now().timestamp_millis();
        let expires_at_ms = now_ms + DEFAULT_PREFLIGHT_TTL_MS;
        let mut impacts = Vec::new();
        let mut warnings = Vec::new();
        let mut blocked_reason = None;
        let mut confirmation_required = command.is_destructive();

        let target_label = |t: &RepositoryTarget| -> String {
            let repo = workspace
                .find_repository(&t.repository_id)
                .map_or("未知仓库", |r| r.name.as_str());
            let wt = workspace
                .find_worktree(&t.worktree_id)
                .map_or("主目录", |w| w.name.as_str());
            if repo == wt {
                repo.to_string()
            } else {
                format!("{repo} [{wt}]")
            }
        };

        let target_summary = build_command_impacts_and_summary(
            &command,
            workspace,
            snapshots,
            &target_label,
            &mut impacts,
            &mut warnings,
            &mut confirmation_required,
            &mut blocked_reason,
        );
        let state_fp =
            compute_command_state_fingerprint(&command, workspace, snapshots, remote_heads);

        let preflight = CommandPreflight {
            preflight_id: format!("pf_{}", Uuid::new_v4()),
            issued_at_ms: now_ms,
            expires_at_ms,
            command,
            target_summary,
            impacts,
            warnings,
            confirmation_required,
            blocked_reason,
            state_fingerprint: Some(state_fp),
            workspace_id: Some(workspace.id.clone()),
        };

        if let Ok(mut guard) = self.issued.lock() {
            guard.retain(|_, v| v.expires_at_ms > now_ms);
            if guard.len() >= MAX_STORED_PREFLIGHTS
                && let Some(oldest_key) = guard
                    .iter()
                    .min_by_key(|(_, v)| v.issued_at_ms)
                    .map(|(k, _)| k.clone())
            {
                guard.remove(&oldest_key);
            }
            guard.insert(preflight.preflight_id.clone(), preflight.clone());
        }

        preflight
    }

    pub fn consume_verified(&self, preflight_id: &str) -> Result<CommandPreflight> {
        let now_ms = Utc::now().timestamp_millis();
        let mut guard = self
            .issued
            .lock()
            .map_err(|_| GitNestError::Workspace("预检锁状态异常".into()))?;
        let Some(pf) = guard.remove(preflight_id) else {
            return Err(GitNestError::PreflightExpired(
                "仓库状态已变化，请重新预检。".into(),
            ));
        };
        if let Some(reason) = pf.blocked_reason {
            return Err(GitNestError::Workspace(reason));
        }
        if pf.expires_at_ms < now_ms {
            return Err(GitNestError::PreflightExpired(
                "仓库状态已变化，请重新预检。".into(),
            ));
        }
        Ok(pf)
    }
}

#[allow(clippy::too_many_arguments)]
fn build_command_impacts_and_summary<F>(
    command: &GitNestCommand,
    workspace: &Workspace,
    snapshots: &HashMap<String, RepositoryStatusSnapshot>,
    target_label: &F,
    impacts: &mut Vec<CommandImpact>,
    warnings: &mut Vec<CommandWarning>,
    confirmation_required: &mut bool,
    blocked_reason: &mut Option<String>,
) -> String
where
    F: Fn(&RepositoryTarget) -> String,
{
    match command {
        GitNestCommand::BatchFetch {
            targets,
            remote,
            prune,
        } => {
            *confirmation_required = false;
            let rem = remote.as_deref().unwrap_or("origin");
            for t in targets {
                impacts.push(CommandImpact {
                    target_label: target_label(t),
                    summary: format!("Fetch {rem}"),
                    detail: if *prune {
                        "按远程服务器广告更新跟踪分支引用，并自动清理失效远程引用 (--prune)。"
                            .into()
                    } else {
                        "仅获取远程最新对象与跟踪分支引用，不会修改本地工作目录。".into()
                    },
                });
            }
            warnings.push(CommandWarning {
                code: "REMOTE_CONTACT".into(),
                severity: WarningSeverity::Info,
                message: "Fetch 将连接远程仓库读取最新引用，不会改动本地工作区。".into(),
            });
            format!("{} 个仓库目标", targets.len())
        }
        GitNestCommand::BatchPullFfOnly { targets } => {
            *confirmation_required = true;
            for t in targets {
                let label = target_label(t);
                if let Some(snap) = snapshots.get(&t.key()) {
                    if snap.conflicted > 0 {
                        warnings.push(CommandWarning {
                            code: "CONFLICTED_WORKTREE".into(),
                            severity: WarningSeverity::Danger,
                            message: format!("{label} 存在未解决冲突，快进拉取将停止执行。"),
                        });
                    } else if snap.is_dirty() {
                        warnings.push(CommandWarning {
                            code: "DIRTY_WORKTREE".into(),
                            severity: WarningSeverity::Warning,
                            message: format!(
                                "{label} 含 {} 项本地未提交变更；仅在无冲突时允许快进更新。",
                                snap.total_changes()
                            ),
                        });
                    }
                }
                impacts.push(CommandImpact {
                    target_label: label,
                    summary: "Pull --ff-only".into(),
                    detail: "仅允许 fast-forward 快进更新当前分支；不自动 Merge、Rebase 或 Stash。"
                        .into(),
                });
            }
            format!("{} 个仓库目标", targets.len())
        }
        GitNestCommand::BatchPush {
            targets,
            remote,
            force_with_lease,
        } => {
            *confirmation_required = true;
            let rem = remote.as_deref().unwrap_or("origin");
            for t in targets {
                let label = target_label(t);
                let branch = snapshots
                    .get(&t.key())
                    .and_then(|s| s.branch.as_deref())
                    .unwrap_or("HEAD");
                if let Some(snap) = snapshots.get(&t.key())
                    && snap.upstream.is_none()
                {
                    warnings.push(CommandWarning {
                        code: "SET_UPSTREAM".into(),
                        severity: WarningSeverity::Info,
                        message: format!(
                            "{label} 当前分支 {branch} 尚未配置上游，将自动设置跟踪 {rem}/{branch}。"
                        ),
                    });
                }
                if *force_with_lease {
                    warnings.push(CommandWarning {
                        code: "FORCE_WITH_LEASE".into(),
                        severity: WarningSeverity::Danger,
                        message: format!("{label} 将以 --force-with-lease 覆盖远程分支历史。"),
                    });
                }
                impacts.push(CommandImpact {
                    target_label: label,
                    summary: format!("Push {rem}/{branch}"),
                    detail: "将本地提交推送至远程仓库；若远程有更新将按同步设置先行拉取。".into(),
                });
            }
            format!("{} 个仓库目标", targets.len())
        }
        other => build_single_command_impacts(
            other,
            workspace,
            snapshots,
            target_label,
            impacts,
            warnings,
            confirmation_required,
            blocked_reason,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn build_single_command_impacts<F>(
    command: &GitNestCommand,
    workspace: &Workspace,
    snapshots: &HashMap<String, RepositoryStatusSnapshot>,
    target_label: &F,
    impacts: &mut Vec<CommandImpact>,
    warnings: &mut Vec<CommandWarning>,
    confirmation_required: &mut bool,
    blocked_reason: &mut Option<String>,
) -> String
where
    F: Fn(&RepositoryTarget) -> String,
{
    match command {
        GitNestCommand::SwitchBranch { target, branch } => {
            *confirmation_required = true;
            let label = target_label(target);
            if let Some(snap) = snapshots.get(&target.key())
                && snap.is_dirty()
            {
                warnings.push(CommandWarning {
                    code: "DIRTY_SWITCH".into(),
                    severity: WarningSeverity::Warning,
                    message: "当前工作区存在未提交修改；若与目标分支文件冲突，切换将安全中止。"
                        .into(),
                });
            }
            impacts.push(CommandImpact {
                target_label: label,
                summary: format!("切换到分支 {branch}"),
                detail: format!("更新当前工作树检出引用至本地分支 {branch}。"),
            });
            "1 个仓库目标".into()
        }
        GitNestCommand::CreateBranch {
            target,
            branch,
            start_point,
            checkout,
        } => {
            *confirmation_required = true;
            let label = target_label(target);
            let sp = start_point.as_deref().unwrap_or("HEAD");
            impacts.push(CommandImpact {
                target_label: label,
                summary: if *checkout {
                    format!("创建并切换到 {branch}")
                } else {
                    format!("创建本地分支 {branch}")
                },
                detail: format!("基于起点 {sp} 创建新分支引用。"),
            });
            "1 个仓库目标".into()
        }
        GitNestCommand::RenameBranch {
            target,
            old_name,
            new_name,
        } => {
            *confirmation_required = true;
            let label = target_label(target);
            impacts.push(CommandImpact {
                target_label: label,
                summary: format!("重命名分支 {old_name} → {new_name}"),
                detail: "更新本地分支名称及关联跟踪配置。".into(),
            });
            "1 个仓库目标".into()
        }
        GitNestCommand::DeleteBranch {
            target,
            branch,
            force,
        } => {
            *confirmation_required = true;
            let label = target_label(target);
            if *force {
                warnings.push(CommandWarning {
                    code: "FORCE_DELETE_BRANCH".into(),
                    severity: WarningSeverity::Danger,
                    message: format!("强制删除本地分支 {branch}（即使包含未合并提交）。"),
                });
            }
            impacts.push(CommandImpact {
                target_label: label,
                summary: format!("删除本地分支 {branch}"),
                detail: "移除本地 refs/heads 分支引用，不影响远程分支。".into(),
            });
            "1 个仓库目标".into()
        }
        GitNestCommand::RemoveWorktree { target, force } => {
            let label = target_label(target);
            if let Some(wt) = workspace.find_worktree(&target.worktree_id) {
                if wt.is_primary {
                    *blocked_reason =
                        Some("主工作树 (Primary Worktree) 不可通过 Worktree 移除命令删除".into());
                } else if wt.is_locked && !*force {
                    *blocked_reason = Some(format!(
                        "该 Worktree 已处于锁定状态 ({})，请先解锁或显式启用强制移除",
                        wt.lock_reason.as_deref().unwrap_or("无备注")
                    ));
                }
            }
            if let Some(snap) = snapshots.get(&target.key())
                && snap.is_dirty()
            {
                warnings.push(CommandWarning {
                    code: "WORKTREE_HAS_CHANGES".into(),
                    severity: WarningSeverity::Danger,
                    message: format!(
                        "{label} 内仍有 {} 项未提交或未跟踪文件，强制移除会永久丢弃这些修改",
                        snap.total_changes()
                    ),
                });
            }
            impacts.push(CommandImpact {
                target_label: label.clone(),
                summary: "解除关联工作树登记并清理磁盘目录".into(),
                detail: "不影响主仓库及其他 Worktree 分支提交".into(),
            });
            label
        }
        GitNestCommand::BatchRemoveWorktrees { targets, force } => {
            *confirmation_required = true;
            if *force {
                warnings.push(CommandWarning {
                    code: "FORCE_BATCH_REMOVE_WT".into(),
                    severity: WarningSeverity::Danger,
                    message: "将强制移除选中的 Worktree，包含未提交改动！".into(),
                });
            }
            for wt_t in targets {
                impacts.push(CommandImpact {
                    target_label: target_label(wt_t),
                    summary: if *force {
                        "强制移除 Worktree"
                    } else {
                        "安全移除 Worktree"
                    }
                    .into(),
                    detail: "物理目录与登记记录将被移除".into(),
                });
            }
            format!("批量移除 {} 个 Worktree", targets.len())
        }
        other => {
            let label = command_targets(other)
                .first()
                .map(target_label)
                .unwrap_or_else(|| "当前选中目标".into());
            impacts.push(CommandImpact {
                target_label: label.clone(),
                summary: other.kind_label().to_string(),
                detail: "执行前将核验仓库最新状态快照。".into(),
            });
            label
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{PreflightEngine, compute_command_state_fingerprint};
    use gitnest_core::{
        GitNestCommand, GitNestError, RepositoryStatusSnapshot, RepositoryTarget, Workspace,
        WorkspaceWorktree,
    };
    use std::collections::HashMap;

    fn sample_workspace() -> Workspace {
        let mut ws = Workspace::empty("ws_test", "测试工作区");
        ws.worktrees.push(WorkspaceWorktree {
            id: "wt_primary".into(),
            repository_id: "repo_1".into(),
            name: "demo".into(),
            path: "E:/demo".into(),
            canonical_path: "e:/demo".into(),
            git_dir: None,
            head: "abc".into(),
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
            id: "wt_locked".into(),
            repository_id: "repo_1".into(),
            name: "demo-wt".into(),
            path: "E:/demo-wt".into(),
            canonical_path: "e:/demo-wt".into(),
            git_dir: None,
            head: "def".into(),
            branch: Some("feat".into()),
            is_primary: false,
            is_bare: false,
            is_detached: false,
            is_locked: true,
            lock_reason: Some("review".into()),
            is_prunable: false,
            prune_reason: None,
        });
        ws
    }

    #[test]
    fn consumes_preflight_token_once_and_rejects_expired_or_blocked() {
        let engine = PreflightEngine::new();
        let ws = sample_workspace();
        let snaps = HashMap::new();

        let pf = engine.build_preflight(
            GitNestCommand::BatchFetch {
                targets: vec![RepositoryTarget::new("repo_1", "wt_primary")],
                remote: None,
                prune: true,
            },
            &ws,
            &snaps,
        );
        assert!(!pf.confirmation_required);
        assert!(pf.state_fingerprint.is_some());
        assert!(engine.consume_verified(&pf.preflight_id).is_ok());
        assert!(matches!(
            engine.consume_verified(&pf.preflight_id),
            Err(GitNestError::PreflightExpired(_))
        ));

        let blocked = engine.build_preflight(
            GitNestCommand::RemoveWorktree {
                target: RepositoryTarget::new("repo_1", "wt_primary"),
                force: true,
            },
            &ws,
            &snaps,
        );
        assert!(blocked.blocked_reason.is_some());
        assert!(engine.consume_verified(&blocked.preflight_id).is_err());

        let locked = engine.build_preflight(
            GitNestCommand::RemoveWorktree {
                target: RepositoryTarget::new("repo_1", "wt_locked"),
                force: false,
            },
            &ws,
            &snaps,
        );
        assert!(locked.blocked_reason.is_some());
    }

    #[test]
    fn detects_head_branch_dirty_and_remote_ref_drift_in_fingerprint() {
        let ws = sample_workspace();
        let target = RepositoryTarget::new("repo_1", "wt_primary");
        let cmd = GitNestCommand::BatchPush {
            targets: vec![target.clone()],
            remote: Some("origin".into()),
            force_with_lease: false,
        };
        let mut snap = RepositoryStatusSnapshot {
            repository_id: "repo_1".into(),
            worktree_id: "wt_primary".into(),
            branch: Some("main".into()),
            head: "1111aaaa".into(),
            upstream: None,
            ahead: 0,
            behind: 0,
            staged: 0,
            unstaged: 0,
            untracked: 0,
            conflicted: 0,
            changes: Vec::new(),
            workflow: Default::default(),
            operation_state: None,
            changes_revision: None,
            refresh_pending: false,
            stale: false,
            recent_commit: None,
            refreshed_at: String::new(),
            content_version: 0,
            error: None,
        };

        let mut snaps = HashMap::from([(target.key(), snap.clone())]);
        let mut rem = HashMap::from([("repo_1".to_string(), "refs/heads/main=1111aaaa".into())]);
        let fp_base = compute_command_state_fingerprint(&cmd, &ws, &snaps, &rem);

        // 1. HEAD change
        snap.head = "2222bbbb".into();
        snaps.insert(target.key(), snap.clone());
        assert_ne!(
            fp_base,
            compute_command_state_fingerprint(&cmd, &ws, &snaps, &rem)
        );

        // 2. Dirty working tree change
        snap.head = "1111aaaa".into();
        snap.unstaged = 1;
        snaps.insert(target.key(), snap.clone());
        assert_ne!(
            fp_base,
            compute_command_state_fingerprint(&cmd, &ws, &snaps, &rem)
        );

        // 3. Remote advertised ref change
        snap.unstaged = 0;
        snaps.insert(target.key(), snap);
        rem.insert("repo_1".to_string(), "refs/heads/main=9999ffff".into());
        assert_ne!(
            fp_base,
            compute_command_state_fingerprint(&cmd, &ws, &snaps, &rem)
        );
    }
}
