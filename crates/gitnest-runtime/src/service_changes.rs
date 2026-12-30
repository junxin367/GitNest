use crate::service::WorkspaceRuntime;
use gitnest_core::{
    CommitFileStat, DiffBlameSource, DiffBlameTargetSide, DiffMediaPreview, FileDiffBlameMap,
    FileDiffBlamePreloadRequest, FileHistoryEntry, GitIgnoreScope, IgnoreTargetFile, LineBlameInfo,
    LineBlameRequest, RepositoryTarget, Result, StashAction,
};
use gitnest_git::{ConflictWholeFileSide, IgnorePreflightPreview};

use std::sync::Arc;

impl WorkspaceRuntime {
    pub async fn resolve_conflict_whole_file(
        self: &Arc<Self>,
        target: &RepositoryTarget,
        relative_path: &str,
        side: ConflictWholeFileSide,
    ) -> Result<()> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.yield_background_fetch(&target.repository_id);
        let lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        self.git
            .resolve_conflict_whole_file(&path, relative_path, side)
            .await?;
        drop(lock);
        self.refresh_single_target(target).await
    }

    pub async fn stage_files(
        self: &Arc<Self>,
        target: &RepositoryTarget,
        paths: &[String],
    ) -> Result<()> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.yield_background_fetch(&target.repository_id);
        let lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        self.git.stage_paths(&path, paths).await?;
        drop(lock);
        if self
            .try_project_snapshot_and_reconcile_bg(target, |s| s.project_stage_paths(Some(paths)))
        {
            return Ok(());
        }
        self.refresh_single_target(target).await
    }

    pub async fn stage_all(self: &Arc<Self>, target: &RepositoryTarget) -> Result<()> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.yield_background_fetch(&target.repository_id);
        let lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        self.git.stage_all(&path).await?;
        drop(lock);
        if self.try_project_snapshot_and_reconcile_bg(target, |s| s.project_stage_paths(None)) {
            return Ok(());
        }
        self.refresh_single_target(target).await
    }

    pub async fn unstage_files(
        self: &Arc<Self>,
        target: &RepositoryTarget,
        paths: &[String],
    ) -> Result<()> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.yield_background_fetch(&target.repository_id);
        let lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        self.git.unstage_paths(&path, paths).await?;
        drop(lock);
        if self
            .try_project_snapshot_and_reconcile_bg(target, |s| s.project_unstage_paths(Some(paths)))
        {
            return Ok(());
        }
        self.refresh_single_target(target).await
    }

    pub async fn unstage_all(self: &Arc<Self>, target: &RepositoryTarget) -> Result<()> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.yield_background_fetch(&target.repository_id);
        let lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        self.git.unstage_all(&path).await?;
        drop(lock);
        if self.try_project_snapshot_and_reconcile_bg(target, |s| s.project_unstage_paths(None)) {
            return Ok(());
        }
        self.refresh_single_target(target).await
    }

    pub async fn discard_files(
        self: &Arc<Self>,
        target: &RepositoryTarget,
        tracked: &[String],
        untracked: &[String],
    ) -> Result<()> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.yield_background_fetch(&target.repository_id);
        let lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        self.git.discard_paths(&path, tracked, untracked).await?;
        drop(lock);
        if self.try_project_snapshot_and_reconcile_bg(target, |s| {
            s.project_discard_paths(tracked, untracked)
        }) {
            return Ok(());
        }
        self.refresh_single_target(target).await
    }

    fn try_project_snapshot_and_reconcile_bg(
        self: &Arc<Self>,
        target: &RepositoryTarget,
        mutate: impl FnOnce(&mut gitnest_core::RepositoryStatusSnapshot),
    ) -> bool {
        let projected = {
            let mut guard = self.write_state();
            if let Some(snap) = guard.snapshots.get_mut(&target.key())
                && snap.error.is_none()
            {
                mutate(snap);
                true
            } else {
                false
            }
        };
        if projected {
            self.bump_revision();
            let mut wts = std::collections::HashSet::with_capacity(1);
            wts.insert(target.worktree_id.clone());
            self.enqueue_worktree_refresh_ids(wts);
        }
        projected
    }

    pub async fn commit_staged(
        &self,
        target: &RepositoryTarget,
        subject: &str,
        body: Option<&str>,
    ) -> Result<String> {
        self.commit_staged_or_all(target, false, subject, body)
            .await
    }

    pub async fn commit_staged_or_all(
        &self,
        target: &RepositoryTarget,
        auto_stage_all: bool,
        subject: &str,
        body: Option<&str>,
    ) -> Result<String> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.yield_background_fetch(&target.repository_id);
        let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        if auto_stage_all {
            self.git.stage_all(&path).await?;
        }
        let short_sha = self.git.create_commit(&path, subject, body).await?;
        self.refresh_single_target(target).await?;
        Ok(short_sha)
    }

    pub async fn resolve_conflict_file(
        &self,
        target: &RepositoryTarget,
        relative_path: &str,
        resolved_content: &str,
    ) -> Result<()> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.yield_background_fetch(&target.repository_id);
        let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        self.git
            .write_resolved_conflict_and_stage(&path, relative_path, resolved_content)
            .await?;
        self.refresh_single_target(target).await
    }

    pub async fn stash_push(
        &self,
        target: &RepositoryTarget,
        message: Option<&str>,
        include_untracked: bool,
        single_path: Option<&str>,
    ) -> Result<()> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.yield_background_fetch(&target.repository_id);
        let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        self.git
            .stash_push(&path, message, include_untracked, single_path)
            .await?;
        self.refresh_single_target(target).await
    }

    pub async fn stash_mutate(
        &self,
        target: &RepositoryTarget,
        stash_ref: &str,
        action: StashAction,
    ) -> Result<()> {
        self.stash_mutate_checked(target, stash_ref, None, action)
            .await
    }

    pub async fn stash_mutate_checked(
        &self,
        target: &RepositoryTarget,
        stash_ref: &str,
        expected_hash: Option<&str>,
        action: StashAction,
    ) -> Result<()> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.yield_background_fetch(&target.repository_id);
        let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        self.git
            .stash_mutate_checked(&path, stash_ref, expected_hash, action)
            .await?;
        self.refresh_single_target(target).await
    }

    pub async fn load_diff_patch(
        &self,
        target: &RepositoryTarget,
        relative_path: Option<&str>,
        staged: bool,
        untracked: bool,
        context_lines: usize,
    ) -> Result<String> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git
            .read_working_diff_patch(&path, relative_path, staged, untracked, context_lines)
            .await
    }

    pub async fn load_diff_line_blame(
        &self,
        target: &RepositoryTarget,
        request: &LineBlameRequest,
    ) -> Result<LineBlameInfo> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        let cache_key = match &request.source {
            DiffBlameSource::Revision { commit_oid } => format!(
                "rev:{}:{}:{:?}:{}:{}",
                target.repository_id,
                commit_oid,
                request.side,
                request.file_path,
                request.line_number
            ),
            _ => {
                let rev_stamp = self
                    .read_state()
                    .snapshots
                    .get(&target.key())
                    .map(|s| {
                        format!(
                            "{}:{}:{}",
                            s.head,
                            s.changes_revision.as_deref().unwrap_or(""),
                            s.content_version
                        )
                    })
                    .unwrap_or_default();
                format!(
                    "wt:{}:{}:{:?}:{:?}:{}:{}",
                    target.key(),
                    rev_stamp,
                    request.source,
                    request.side,
                    request.file_path,
                    request.line_number
                )
            }
        };
        if let Ok(guard) = self.blame_cache.lock()
            && let Some(hit) = guard.get(&cache_key)
        {
            return Ok(hit.clone());
        }
        let info = self.git.read_line_blame(&path, request, None).await?;
        if let Ok(mut guard) = self.blame_cache.lock() {
            if guard.len() >= 2048 {
                guard.clear();
            }
            guard.insert(cache_key, info.clone());
        }
        Ok(info)
    }

    pub async fn preload_diff_file_blame(
        &self,
        target: &RepositoryTarget,
        req: &FileDiffBlamePreloadRequest,
    ) -> Result<FileDiffBlameMap> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        let map = self.git.preload_file_diff_blame(&path, req, None).await?;
        let rev_stamp = self
            .read_state()
            .snapshots
            .get(&target.key())
            .map(|s| {
                format!(
                    "{}:{}:{}",
                    s.head,
                    s.changes_revision.as_deref().unwrap_or(""),
                    s.content_version
                )
            })
            .unwrap_or_default();
        if let Ok(mut guard) = self.blame_cache.lock() {
            if guard.len() + map.original_lines.len() + map.modified_lines.len() >= 4096 {
                guard.clear();
            }
            let store = |g: &mut std::collections::HashMap<String, LineBlameInfo>,
                         side: DiffBlameTargetSide,
                         ln: u32,
                         info: &LineBlameInfo| {
                let key = match &req.source {
                    DiffBlameSource::Revision { commit_oid } => format!(
                        "rev:{}:{}:{side:?}:{}:{ln}",
                        target.repository_id, commit_oid, req.file_path
                    ),
                    _ => format!(
                        "wt:{}:{}:{:?}:{side:?}:{}:{ln}",
                        target.key(),
                        rev_stamp,
                        req.source,
                        req.file_path
                    ),
                };
                g.insert(key, info.clone());
            };
            for (&ln, info) in &map.original_lines {
                store(&mut guard, DiffBlameTargetSide::Original, ln, info);
            }
            for (&ln, info) in &map.modified_lines {
                store(&mut guard, DiffBlameTargetSide::Modified, ln, info);
            }
        }
        Ok(map)
    }

    pub fn peek_local_user_name(&self, target: &RepositoryTarget) -> Option<String> {
        let path = self.require_worktree_path(&target.worktree_id).ok()?;
        self.git.peek_cached_user_name(&path)
    }

    pub fn spawn_preload_diff_file_blame(
        self: &Arc<Self>,
        target: RepositoryTarget,
        req: FileDiffBlamePreloadRequest,
        scope_key: String,
        sink: Arc<std::sync::Mutex<Option<(String, FileDiffBlameMap)>>>,
    ) {
        let rt = Arc::clone(self);
        self.tokio_rt.spawn(async move {
            if let Ok(map) = rt.preload_diff_file_blame(&target, &req).await
                && let Ok(mut guard) = sink.lock()
            {
                *guard = Some((scope_key, map));
            }
        });
    }

    pub async fn search_working_diff_content(
        &self,
        target: &RepositoryTarget,
        has_staged: bool,
        has_unstaged: bool,
        untracked_paths: &[String],
        query: &str,
    ) -> Result<std::collections::HashMap<String, String>> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        Ok(self
            .git
            .search_working_diff_content(&path, has_staged, has_unstaged, untracked_paths, query)
            .await)
    }

    pub async fn inspect_media_preview(
        &self,
        target: &RepositoryTarget,
        relative_path: &str,
    ) -> Option<DiffMediaPreview> {
        let path = self.require_worktree_path(&target.worktree_id).ok()?;
        self.git
            .inspect_change_media_preview(&path, relative_path)
            .await
    }

    pub async fn load_conflict_source(
        &self,
        target: &RepositoryTarget,
        relative_path: &str,
    ) -> Result<String> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git.read_conflicted_file(&path, relative_path).await
    }

    pub async fn load_stash_files(
        &self,
        target: &RepositoryTarget,
        stash_ref: &str,
    ) -> Result<Vec<CommitFileStat>> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git.read_stash_files(&path, stash_ref).await
    }

    pub async fn load_stash_patch(
        &self,
        target: &RepositoryTarget,
        stash_ref: &str,
    ) -> Result<String> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git.read_stash_patch(&path, stash_ref).await
    }

    pub async fn load_file_history(
        &self,
        target: &RepositoryTarget,
        relative_path: &str,
    ) -> Result<Vec<FileHistoryEntry>> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git.read_file_history(&path, relative_path, 80).await
    }

    pub async fn load_file_history_page(
        &self,
        target: &RepositoryTarget,
        relative_path: &str,
        offset: usize,
        limit: usize,
    ) -> Result<(String, Vec<FileHistoryEntry>, bool)> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git
            .read_file_history_page(&path, relative_path, offset, limit)
            .await
    }

    pub async fn load_file_commit_diff(
        &self,
        target: &RepositoryTarget,
        commit_hash: &str,
        file_path: &str,
        previous_path: Option<&str>,
    ) -> Result<String> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git
            .read_file_commit_diff(&path, commit_hash, file_path, previous_path)
            .await
    }

    pub async fn preflight_ignore_rule(
        &self,
        target: &RepositoryTarget,
        relative_path: &str,
        scope: GitIgnoreScope,
    ) -> Result<IgnorePreflightPreview> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git
            .preflight_ignore_rule(&path, relative_path, scope)
            .await
    }

    pub async fn execute_ignore_rule(
        &self,
        target: &RepositoryTarget,
        relative_path: &str,
        scope: GitIgnoreScope,
    ) -> Result<String> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        let rule = self
            .git
            .append_ignore_rule(&path, relative_path, scope, IgnoreTargetFile::Gitignore)
            .await?;
        self.refresh_single_target(target).await?;
        Ok(rule)
    }

    pub async fn generate_ai_commit_draft(&self, target: &RepositoryTarget) -> Result<String> {
        self.generate_ai_commit_draft_streaming(target, None, |_| {})
            .await
    }

    pub async fn generate_ai_commit_draft_streaming(
        &self,
        target: &RepositoryTarget,
        cancel: Option<tokio::sync::watch::Receiver<bool>>,
        on_progress: impl FnMut(&str) + Send,
    ) -> Result<String> {
        let (ai_cfg, api_key, untracked_paths) = {
            let guard = self.read_state();
            let cfg = guard.settings.ai.clone();
            let key = self
                .storage
                .read_ai_api_key(&guard.settings)
                .unwrap_or_default();
            let unt: Vec<String> = guard
                .snapshots
                .get(&target.key())
                .map(|s| {
                    s.changes
                        .iter()
                        .filter(|c| c.is_untracked())
                        .take(25)
                        .map(|c| c.path.clone())
                        .collect()
                })
                .unwrap_or_default();
            (cfg, key, unt)
        };
        let path = self.require_worktree_path(&target.worktree_id)?;
        let mut patch = self
            .git
            .read_working_diff_patch(&path, None, true, false, 3)
            .await?;
        if patch.trim().is_empty() {
            patch = self
                .git
                .read_working_diff_patch(&path, None, false, false, 3)
                .await?;
            for rel in &untracked_paths {
                if let Ok(up) = self
                    .git
                    .read_working_diff_patch(&path, Some(rel), false, true, 3)
                    .await
                {
                    if !patch.is_empty() && !patch.ends_with('\n') {
                        patch.push('\n');
                    }
                    patch.push_str(&up);
                }
            }
        }
        self.ai
            .generate_draft_streaming(&ai_cfg, &api_key, &patch, cancel, on_progress)
            .await
    }
}
