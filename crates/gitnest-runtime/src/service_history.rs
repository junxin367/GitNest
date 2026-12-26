use crate::preflight::command_targets;
use crate::service::WorkspaceRuntime;
use gitnest_core::{
    CommitDetail, CommitGraphRow, CommitSummary, GitNestCommand, HistoryQueryOptions,
    OperationState, RepositoryTarget, Result,
};
use gitnest_git::WorkflowInspectContext;
use std::sync::Arc;

impl WorkspaceRuntime {
    pub async fn load_history(
        &self,
        target: &RepositoryTarget,
        limit: usize,
        skip: usize,
        branch_scope: Option<&str>,
        keyword: Option<&str>,
        author: Option<&str>,
        file_path: Option<&str>,
    ) -> Result<Vec<CommitGraphRow>> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git
            .read_commit_history(
                &path,
                limit,
                skip,
                branch_scope,
                keyword,
                author,
                file_path,
                None,
            )
            .await
    }

    pub async fn load_history_page(
        &self,
        target: &RepositoryTarget,
        limit: usize,
        skip: usize,
        opts: &HistoryQueryOptions,
    ) -> Result<Vec<CommitSummary>> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git
            .read_commit_history_page(&path, limit, skip, opts, None)
            .await
    }

    pub async fn inspect_workflow_context(
        &self,
        target: &RepositoryTarget,
    ) -> Result<WorkflowInspectContext> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git.inspect_workflow_context(&path).await
    }

    pub async fn load_commit_detail(
        &self,
        target: &RepositoryTarget,
        commit_hash: &str,
    ) -> Result<(CommitDetail, String)> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        let detail = self.git.read_commit_detail(&path, commit_hash).await?;
        let patch = self
            .git
            .read_commit_patch(&path, commit_hash, None, 3)
            .await?;
        Ok((detail, patch))
    }

    pub async fn load_commit_file_patch(
        &self,
        target: &RepositoryTarget,
        commit_hash: &str,
        relative_path: &str,
        context_lines: usize,
    ) -> Result<String> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git
            .read_commit_patch(&path, commit_hash, Some(relative_path), context_lines)
            .await
    }

    pub async fn load_workflow_message(&self, target: &RepositoryTarget) -> Result<Option<String>> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git.read_workflow_message(&path).await
    }

    pub async fn mark_conflicts_resolved(
        &self,
        target: &RepositoryTarget,
        paths: &[String],
    ) -> Result<()> {
        self.yield_background_fetch(&target.repository_id);
        let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git.stage_paths(&path, paths).await?;
        self.refresh_single_target(target).await
    }

    pub async fn execute_history_command(self: &Arc<Self>, cmd: GitNestCommand) -> Result<String> {
        let kind_label = cmd.kind_label().to_string();
        let target_ids: Vec<String> = command_targets(&cmd).iter().map(|t| t.key()).collect();
        let op_id = self.record_operation_start(
            &kind_label,
            "repository",
            false,
            target_ids,
            format!("正在执行: {kind_label}"),
        );
        let res = self.dispatch_branch_and_commit_command(cmd).await;
        match &res {
            Ok((succ, fail, msg)) => {
                let st = if *fail > 0 && *succ == 0 {
                    OperationState::Failed
                } else {
                    OperationState::Succeeded
                };
                self.finish_operation(&op_id, st, *succ, *fail, msg);
            }
            Err(err) => {
                self.finish_operation(&op_id, OperationState::Failed, 0, 1, err.to_string());
            }
        }
        res.map(|(_, _, summary)| summary)
    }

    pub(crate) async fn dispatch_branch_and_commit_command(
        self: &Arc<Self>,
        cmd: GitNestCommand,
    ) -> Result<(usize, usize, String)> {
        match cmd {
            GitNestCommand::SwitchBranch { target, branch } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git.switch_branch(&path, &branch).await?;
                self.refresh_single_target(&target).await?;
                Ok((1, 0, format!("已切换至分支 {branch}")))
            }
            GitNestCommand::CreateBranch {
                target,
                branch,
                start_point,
                checkout,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git
                    .create_branch(&path, &branch, start_point.as_deref(), checkout)
                    .await?;
                self.refresh_single_target(&target).await?;
                Ok((1, 0, format!("已创建分支 {branch}")))
            }
            GitNestCommand::RenameBranch {
                target,
                old_name,
                new_name,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git.rename_branch(&path, &old_name, &new_name).await?;
                self.refresh_single_target(&target).await?;
                Ok((1, 0, format!("已将分支 {old_name} 重命名为 {new_name}")))
            }
            GitNestCommand::DeleteBranch {
                target,
                branch,
                force,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git.delete_branch(&path, &branch, force).await?;
                self.refresh_single_target(&target).await?;
                Ok((1, 0, format!("已删除分支 {branch}")))
            }
            GitNestCommand::DeleteRemoteBranch {
                target,
                remote,
                branch,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git
                    .delete_remote_branch(&path, &remote, &branch)
                    .await?;
                self.refresh_single_target(&target).await?;
                Ok((1, 0, format!("已删除远程分支 {remote}/{branch}")))
            }
            GitNestCommand::SetBranchUpstream {
                target,
                branch,
                upstream,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git
                    .set_branch_upstream(&path, &branch, &upstream)
                    .await?;
                self.refresh_single_target(&target).await?;
                Ok((1, 0, format!("已将 {branch} 上游设为 {upstream}")))
            }
            GitNestCommand::CheckoutDetached {
                target,
                commit_hash,
                expected_head,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git
                    .checkout_detached(&path, &commit_hash, expected_head.as_deref())
                    .await?;
                self.refresh_single_target(&target).await?;
                let short: String = commit_hash.chars().take(7).collect();
                Ok((1, 0, format!("已检出游离提交 {short}")))
            }
            GitNestCommand::ResetBranch {
                target,
                commit_hash,
                mode,
                expected_head,
                ..
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git
                    .reset_branch(&path, &commit_hash, mode, expected_head.as_deref())
                    .await?;
                self.refresh_single_target(&target).await?;
                let short: String = commit_hash.chars().take(7).collect();
                Ok((1, 0, format!("已重置分支至 {short} ({})", mode.flag())))
            }
            GitNestCommand::MergeRef {
                target,
                target_ref,
                mode,
                no_commit,
                expected_head,
                ..
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                let res = self
                    .git
                    .merge_ref(
                        &path,
                        &target_ref,
                        mode,
                        no_commit,
                        expected_head.as_deref(),
                    )
                    .await;
                let _ = self.refresh_single_target(&target).await;
                res?;
                Ok((1, 0, format!("已合并 {target_ref} 到当前分支")))
            }
            GitNestCommand::RebaseOnto {
                target,
                target_ref,
                rebase_merges,
                expected_head,
                ..
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                let res = self
                    .git
                    .rebase_onto(&path, &target_ref, rebase_merges, expected_head.as_deref())
                    .await;
                let _ = self.refresh_single_target(&target).await;
                res?;
                Ok((1, 0, format!("已变基当前分支至 {target_ref}")))
            }
            GitNestCommand::CherryPickCommit {
                target,
                commit_hash,
                no_commit,
                record_origin,
                mainline,
                expected_head,
                ..
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                let res = self
                    .git
                    .cherry_pick(
                        &path,
                        &commit_hash,
                        no_commit,
                        record_origin,
                        mainline,
                        expected_head.as_deref(),
                    )
                    .await;
                let _ = self.refresh_single_target(&target).await;
                res?;
                let short: String = commit_hash.chars().take(7).collect();
                Ok((1, 0, format!("已拣选提交 {short}")))
            }
            GitNestCommand::RevertCommit {
                target,
                commit_hash,
                no_commit,
                mainline,
                expected_head,
                ..
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                let res = self
                    .git
                    .revert_commit(
                        &path,
                        &commit_hash,
                        no_commit,
                        mainline,
                        expected_head.as_deref(),
                    )
                    .await;
                let _ = self.refresh_single_target(&target).await;
                res?;
                let short: String = commit_hash.chars().take(7).collect();
                Ok((1, 0, format!("已还原提交 {short}")))
            }
            GitNestCommand::AmendLastCommit {
                target,
                new_message,
                expected_head,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git
                    .amend_last_commit(&path, &new_message, expected_head.as_deref())
                    .await?;
                self.refresh_single_target(&target).await?;
                Ok((1, 0, "已修改最近一次提交".into()))
            }
            GitNestCommand::SoftUndoLastCommit {
                target,
                unstage,
                expected_head,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git
                    .undo_last_commit(&path, unstage, expected_head.as_deref())
                    .await?;
                self.refresh_single_target(&target).await?;
                let msg = if unstage {
                    "已撤销最近一次提交，改动保留为未暂存改动"
                } else {
                    "已撤销最近一次提交，改动保留在暂存区"
                };
                Ok((1, 0, msg.into()))
            }
            GitNestCommand::MarkConflictsResolved { target, paths } => {
                self.mark_conflicts_resolved(&target, &paths).await?;
                Ok((1, 0, "已标记冲突已解决并暂存".into()))
            }
            GitNestCommand::WorkflowStep {
                target,
                action,
                message,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                let wf_kind = {
                    let guard = self.read_state();
                    guard
                        .snapshots
                        .get(&target.key())
                        .map(|s| s.workflow.kind)
                        .unwrap_or_default()
                };
                let res = self
                    .git
                    .workflow_step(&path, wf_kind, action, message.as_deref())
                    .await;
                let _ = self.refresh_single_target(&target).await;
                res?;
                Ok((1, 0, "工作流步骤执行成功".into()))
            }
            _ => Ok((0, 0, "无需执行".into())),
        }
    }
}
