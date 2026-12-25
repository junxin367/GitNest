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

/// 两阶段 `Preflight -> Execute` 预检签发与 60s 有效期核验引擎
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

        let target_summary = match &command {
            GitNestCommand::BatchFetch { targets, prune, .. } => {
                for t in targets {
                    impacts.push(CommandImpact {
                        target_label: target_label(t),
                        summary: "更新远程跟踪分支引用".into(),
                        detail: if *prune {
                            "同步远程分支并自动清理远程已删除的失效引用 (--prune)".into()
                        } else {
                            "仅拉取远程最新对象与引用，不改动本地工作区文件".into()
                        },
                    });
                }
                format!("共 {} 个仓库目标", targets.len())
            }
            GitNestCommand::BatchPullFfOnly { targets } => {
                confirmation_required = targets.len() > 1;
                for t in targets {
                    let label = target_label(t);
                    if let Some(snap) = snapshots.get(&t.key()) {
                        if snap.conflicted > 0 {
                            warnings.push(CommandWarning {
                                code: "CONFLICTED_WORKTREE".into(),
                                severity: WarningSeverity::Danger,
                                message: format!("{label} 存在未解决冲突，快进拉取将跳过或失败"),
                            });
                        } else if snap.is_dirty() {
                            warnings.push(CommandWarning {
                                code: "DIRTY_WORKTREE".into(),
                                severity: WarningSeverity::Warning,
                                message: format!("{label} 含 {} 项本地未提交变更", snap.total_changes()),
                            });
                        }
                    }
                    impacts.push(CommandImpact {
                        target_label: label,
                        summary: "快进更新本地当前分支 (--ff-only)".into(),
                        detail: "若本地存在分叉提交则安全中止，绝不自动产生合并提交".into(),
                    });
                }
                format!("共 {} 个工作区目标", targets.len())
            }
            GitNestCommand::BatchPush {
                targets,
                force_with_lease,
                ..
            } => {
                confirmation_required = *force_with_lease || targets.len() > 1;
                for t in targets {
                    let label = target_label(t);
                    if let Some(snap) = snapshots.get(&t.key())
                        && snap.upstream.is_none()
                    {
                        warnings.push(CommandWarning {
                            code: "SET_UPSTREAM".into(),
                            severity: WarningSeverity::Info,
                            message: format!("{label} 当前分支尚未绑定上游，将自动设置 --set-upstream"),
                        });
                    }
                    if *force_with_lease {
                        warnings.push(CommandWarning {
                            code: "FORCE_WITH_LEASE".into(),
                            severity: WarningSeverity::Danger,
                            message: format!("{label} 将以 --force-with-lease 覆盖远程分支历史"),
                        });
                    }
                    impacts.push(CommandImpact {
                        target_label: label,
                        summary: "推送本地提交至远程主机".into(),
                        detail: "触发远程仓库引用更新".into(),
                    });
                }
                format!("共 {} 个推送目标", targets.len())
            }
            GitNestCommand::AmendLastCommit { target, .. }
            | GitNestCommand::SoftUndoLastCommit { target } => {
                let label = target_label(target);
                if let Some(snap) = snapshots.get(&target.key())
                    && snap.upstream.is_some()
                    && snap.ahead == 0
                {
                    warnings.push(CommandWarning {
                        code: "PUBLISHED_HISTORY_REWRITE".into(),
                        severity: WarningSeverity::Danger,
                        message: format!(
                            "{label} 的最近一次提交已发布到远程 ({})，改写或撤销后需要强制推送",
                            snap.upstream.as_deref().unwrap_or("origin")
                        ),
                    });
                }
                impacts.push(CommandImpact {
                    target_label: label.clone(),
                    summary: "改写本地 HEAD 提交历史".into(),
                    detail: "保留所有工作区和暂存区代码改动不丢失".into(),
                });
                label
            }
            GitNestCommand::RemoveWorktree { target, force } => {
                let label = target_label(target);
                if let Some(wt) = workspace.find_worktree(&target.worktree_id) {
                    if wt.is_primary {
                        blocked_reason =
                            Some("主工作树 (Primary Worktree) 不可通过 Worktree 移除命令删除".into());
                    } else if wt.is_locked && !*force {
                        blocked_reason = Some(format!(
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
            GitNestCommand::AppendGitignore {
                target,
                relative_path,
                scope,
                target_file,
            } => {
                let label = target_label(target);
                let rule = scope.build_pattern(relative_path);
                confirmation_required = true;
                impacts.push(CommandImpact {
                    target_label: label.clone(),
                    summary: format!("向 {} 追加规则: {rule}", target_file.label()),
                    detail: format!("源路径: {relative_path}"),
                });
                label
            }
            GitNestCommand::ResetBranch {
                target,
                commit_hash,
                mode,
            } => {
                let label = target_label(target);
                let short: String = commit_hash.chars().take(7).collect();
                if *mode == gitnest_core::ResetMode::Hard {
                    confirmation_required = true;
                    warnings.push(CommandWarning {
                        code: "RESET_HARD".into(),
                        severity: WarningSeverity::Danger,
                        message: "Hard Reset 将永久丢弃工作区与暂存区未提交修改！".into(),
                    });
                } else {
                    confirmation_required = true;
                }
                impacts.push(CommandImpact {
                    target_label: label.clone(),
                    summary: format!("重置当前分支至 {short} ({})", mode.flag()),
                    detail: mode.label().into(),
                });
                label
            }
            GitNestCommand::BatchRemoveWorktrees { targets, force } => {
                confirmation_required = true;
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
                let summary_label = describe_other_command_target(
                    other,
                    snapshots,
                    &target_label,
                    &mut warnings,
                    &mut confirmation_required,
                );
                impacts.push(CommandImpact {
                    target_label: summary_label.clone(),
                    summary: other.kind_label().to_string(),
                    detail: "执行前已完成仓库最新状态快照核验".into(),
                });
                summary_label
            }
        };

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
            return Err(GitNestError::PreflightExpired(preflight_id.to_string()));
        };
        if let Some(reason) = pf.blocked_reason {
            return Err(GitNestError::Workspace(reason));
        }
        if pf.expires_at_ms < now_ms {
            return Err(GitNestError::PreflightExpired(
                "预检令牌已超过 60 秒有效期".into(),
            ));
        }
        Ok(pf)
    }
}

fn describe_other_command_target<F>(
    other: &GitNestCommand,
    snapshots: &HashMap<String, RepositoryStatusSnapshot>,
    target_label: &F,
    warnings: &mut Vec<CommandWarning>,
    confirmation_required: &mut bool,
) -> String
where
    F: Fn(&gitnest_core::RepositoryTarget) -> String,
{
    match other {
        GitNestCommand::SwitchBranch { target, branch } => {
            if let Some(snap) = snapshots.get(&target.key())
                && snap.is_dirty()
            {
                warnings.push(CommandWarning {
                    code: "DIRTY_SWITCH".into(),
                    severity: WarningSeverity::Warning,
                    message: "当前工作区有未提交修改，若与目标分支冲突切换将中止".into(),
                });
                *confirmation_required = true;
            }
            format!("{} → {branch}", target_label(target))
        }
        GitNestCommand::DeleteBranch { target, branch, .. } => {
            format!("{} (删除分支 {branch})", target_label(target))
        }
        GitNestCommand::CreateBranch { target, branch, .. } => {
            format!("{} (新建分支 {branch})", target_label(target))
        }
        GitNestCommand::CreateWorktree {
            new_path, branch, ..
        } => format!("{branch} @ {new_path}"),
        GitNestCommand::WorkflowStep { target, .. }
        | GitNestCommand::CherryPickCommit { target, .. }
        | GitNestCommand::RevertCommit { target, .. }
        | GitNestCommand::CheckoutDetached { target, .. }
        | GitNestCommand::MergeRef { target, .. }
        | GitNestCommand::RebaseOnto { target, .. }
        | GitNestCommand::DeleteRemoteBranch { target, .. }
        | GitNestCommand::SetBranchUpstream { target, .. }
        | GitNestCommand::LockWorktree { target, .. }
        | GitNestCommand::UnlockWorktree { target }
        | GitNestCommand::MoveWorktree { target, .. }
        | GitNestCommand::RepairWorktrees { target }
        | GitNestCommand::RenameBranch { target, .. }
        | GitNestCommand::AddRemote { target, .. }
        | GitNestCommand::SetRemoteUrl { target, .. }
        | GitNestCommand::RenameRemote { target, .. }
        | GitNestCommand::RemoveRemote { target, .. }
        | GitNestCommand::CreateTag { target, .. }
        | GitNestCommand::DeleteTag { target, .. }
        | GitNestCommand::PushTag { target, .. } => target_label(target),
        GitNestCommand::BatchPruneWorktrees { repository_ids } => {
            format!("{} 个仓库清理失效 Worktree", repository_ids.len())
        }
        _ => "当前选中目标".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitnest_core::WorkspaceWorktree;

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

        let expired = engine.build_preflight(
            GitNestCommand::BatchFetch {
                targets: vec![RepositoryTarget::new("repo_1", "wt_primary")],
                remote: None,
                prune: false,
            },
            &ws,
            &snaps,
        );
        if let Ok(mut guard) = engine.issued.lock() {
            if let Some(entry) = guard.get_mut(&expired.preflight_id) {
                entry.expires_at_ms = Utc::now().timestamp_millis() - 1;
            }
        }
        assert!(matches!(
            engine.consume_verified(&expired.preflight_id),
            Err(GitNestError::PreflightExpired(_))
        ));
    }
}
