use crate::service::WorkspaceRuntime;
use gitnest_core::{
    CommitFileStat, ConflictDiffPreview, DiffBlameSource, DiffBlameTargetSide, DiffMediaPreview,
    FileDiffBlameMap, FileDiffBlamePreloadRequest, FileHistoryEntry, GitIgnoreScope,
    IgnoreTargetFile, LineBlameInfo, LineBlameRequest, RepositoryTarget, Result, StashAction,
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
        let patch = self
            .git
            .read_working_diff_patch(&path, relative_path, staged, untracked, context_lines)
            .await?;
        if let Some(rel) = relative_path {
            let source = if untracked {
                DiffBlameSource::WorkingUntracked
            } else if staged {
                DiffBlameSource::WorkingStaged
            } else {
                DiffBlameSource::WorkingUnstaged
            };
            let (orig, both) = self
                .read_state()
                .snapshots
                .get(&target.key())
                .and_then(|s| s.changes.iter().find(|c| c.path == rel))
                .map(|c| (c.original_path.clone(), c.is_staged() && c.is_unstaged()))
                .unwrap_or((None, false));
            self.warm_patch_blame_streaming(target, source, rel, orig, both, &patch);
        }
        Ok(patch)
    }

    pub(crate) fn current_head_oid(&self, target: &RepositoryTarget) -> String {
        self.read_state()
            .snapshots
            .get(&target.key())
            .map(|s| s.head.clone())
            .unwrap_or_default()
    }

    pub(crate) fn make_blame_line_key(
        target: &RepositoryTarget,
        head_oid: &str,
        source: &DiffBlameSource,
        side: DiffBlameTargetSide,
        file_path: &str,
        line_number: u32,
    ) -> String {
        let norm = file_path.replace('\\', "/");
        match source {
            DiffBlameSource::Revision { commit_oid } => format!(
                "rev:{}:{commit_oid}:{side:?}:{norm}:{line_number}",
                target.repository_id
            ),
            _ => format!(
                "wt:{}:{head_oid}:{source:?}:{side:?}:{norm}:{line_number}",
                target.key()
            ),
        }
    }

    pub fn peek_diff_line_blame(
        &self,
        target: &RepositoryTarget,
        request: &LineBlameRequest,
    ) -> Option<LineBlameInfo> {
        let head = self.current_head_oid(target);
        let key = Self::make_blame_line_key(
            target,
            &head,
            &request.source,
            request.side,
            &request.file_path,
            request.line_number,
        );
        self.blame_cache.lock().ok()?.get(&key).cloned()
    }

    pub fn subscribe_blame_updates(&self) -> tokio::sync::watch::Receiver<u64> {
        self.blame_tx.subscribe()
    }

    pub async fn load_diff_line_blame(
        &self,
        target: &RepositoryTarget,
        request: &LineBlameRequest,
    ) -> Result<LineBlameInfo> {
        if let Some(hit) = self.peek_diff_line_blame(target, request) {
            return Ok(hit);
        }
        let path = self.require_worktree_path(&target.worktree_id)?;
        let head = self.current_head_oid(target);
        let key = Self::make_blame_line_key(
            target,
            &head,
            &request.source,
            request.side,
            &request.file_path,
            request.line_number,
        );
        let info = self.git.read_line_blame(&path, request, None).await?;
        if let Ok(mut guard) = self.blame_cache.lock() {
            if guard.len() >= 16_384 {
                guard.clear();
            }
            guard.insert(key, info.clone());
        }
        let _ = self.blame_tx.send_modify(|v| *v = v.wrapping_add(1));
        Ok(info)
    }

    pub async fn preload_diff_file_blame(
        &self,
        target: &RepositoryTarget,
        req: &FileDiffBlamePreloadRequest,
    ) -> Result<FileDiffBlameMap> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        let map = self.git.preload_file_diff_blame(&path, req, None).await?;
        let head = self.current_head_oid(target);
        if let Ok(mut guard) = self.blame_cache.lock() {
            if guard.len() + map.original_lines.len() + map.modified_lines.len() >= 16_384 {
                guard.clear();
            }
            for (&ln, info) in &map.original_lines {
                let k = Self::make_blame_line_key(
                    target,
                    &head,
                    &req.source,
                    DiffBlameTargetSide::Original,
                    &req.file_path,
                    ln,
                );
                guard.insert(k, info.clone());
            }
            for (&ln, info) in &map.modified_lines {
                let k = Self::make_blame_line_key(
                    target,
                    &head,
                    &req.source,
                    DiffBlameTargetSide::Modified,
                    &req.file_path,
                    ln,
                );
                guard.insert(k, info.clone());
            }
        }
        let _ = self.blame_tx.send_modify(|v| *v = v.wrapping_add(1));
        Ok(map)
    }

    pub fn peek_local_user_name(&self, target: &RepositoryTarget) -> Option<String> {
        let path = self.require_worktree_path(&target.worktree_id).ok()?;
        self.git.peek_cached_user_name(&path)
    }

    pub fn warm_patch_blame_streaming(
        &self,
        target: &RepositoryTarget,
        source: DiffBlameSource,
        file_path: &str,
        original_path: Option<String>,
        has_staged_and_unstaged: bool,
        raw_patch: &str,
    ) {
        let Ok(wt_path) = self.require_worktree_path(&target.worktree_id) else {
            return;
        };
        let plan = gitnest_core::extract_patch_blame_plan(raw_patch);
        let head = self.current_head_oid(target);
        if matches!(
            source,
            DiffBlameSource::WorkingUnstaged
                | DiffBlameSource::WorkingStaged
                | DiffBlameSource::WorkingUntracked
        ) {
            let user = self
                .git
                .peek_cached_user_name(&wt_path)
                .unwrap_or_else(|| "你".to_string());
            let hint = match source {
                DiffBlameSource::WorkingStaged => "已暂存待提交的修改",
                DiffBlameSource::WorkingUntracked => "未跟踪的新文件",
                _ => "未提交的本地修改",
            };
            let added = gitnest_git::blame::build_uncommitted_blame(&user, hint);
            if let Ok(mut g) = self.blame_cache.lock() {
                for &ln in &plan.added_mod_lines {
                    let k = Self::make_blame_line_key(
                        target,
                        &head,
                        &source,
                        DiffBlameTargetSide::Modified,
                        file_path,
                        ln,
                    );
                    g.insert(k, added.clone());
                }
            }
        }
        let req = FileDiffBlamePreloadRequest {
            source,
            file_path: file_path.to_string(),
            original_path,
            has_staged_and_unstaged,
            plan,
        };
        let git = self.git.clone();
        let cache = Arc::clone(&self.blame_cache);
        let tx = self.blame_tx.clone();
        let tgt = target.clone();
        self.tokio_rt.spawn(async move {
            let _ = git
                .stream_file_diff_blame(&wt_path, &req, |side, ln, info| {
                    if let Ok(mut g) = cache.lock() {
                        if g.len() >= 16_384 {
                            g.clear();
                        }
                        let k = Self::make_blame_line_key(
                            &tgt,
                            &head,
                            &req.source,
                            side,
                            &req.file_path,
                            ln,
                        );
                        g.insert(k, info.clone());
                    }
                    let _ = tx.send_modify(|v| *v = v.wrapping_add(1));
                })
                .await;
        });
    }

    pub fn warm_default_target_blame_bg(self: &Arc<Self>) {
        let tgt_opt = self.read_state().workspace.default_target();
        if let Some(t) = tgt_opt {
            self.warm_target_changes_blame_bg(&t);
        }
    }

    /// 后台预热当前 Worktree 前 12 个变更文件的行级修改人缓存，使用户进入「变更」或点击任意文件前即已全部就绪
    pub fn warm_target_changes_blame_bg(self: &Arc<Self>, target: &RepositoryTarget) {
        let Ok(wt_path) = self.require_worktree_path(&target.worktree_id) else {
            return;
        };
        let (head, changes, ctx_lines) = {
            let guard = self.read_state();
            let ctx = guard.settings.diff.context_lines;
            match guard.snapshots.get(&target.key()) {
                Some(s) => (s.head.clone(), s.changes.clone(), ctx),
                None => return,
            }
        };
        let rt = Arc::clone(self);
        let tgt = target.clone();
        self.tokio_rt.spawn(async move {
            let _ = rt.git.read_local_git_user_name(&wt_path, None).await;
            for c in changes.into_iter().take(12) {
                let stamp = format!(
                    "{}:{head}:{}:{}:{}",
                    tgt.key(),
                    c.path,
                    c.index_status,
                    c.worktree_status
                );
                let should_run = rt.warmed_blame_files.lock().ok().is_some_and(|mut set| {
                    if set.len() >= 1024 {
                        set.clear();
                    }
                    set.insert(stamp)
                });
                if !should_run {
                    continue;
                }
                if c.is_conflicted() {
                    let _ = rt
                        .load_conflict_diff_preview(&tgt, &c.path, ctx_lines)
                        .await;
                    continue;
                }
                if c.is_staged() {
                    let _ = rt
                        .load_diff_patch(&tgt, Some(&c.path), true, false, ctx_lines)
                        .await;
                }
                if c.is_unstaged() || c.is_untracked() {
                    let _ = rt
                        .load_diff_patch(&tgt, Some(&c.path), false, c.is_untracked(), ctx_lines)
                        .await;
                }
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

    pub async fn load_conflict_diff_preview(
        self: &Arc<Self>,
        target: &RepositoryTarget,
        relative_path: &str,
        context_lines: usize,
    ) -> Result<ConflictDiffPreview> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        let preview = self
            .git
            .read_conflict_diff_preview(&path, relative_path, context_lines)
            .await?;
        if !preview.patch.is_empty() {
            self.warm_patch_blame_streaming(
                target,
                DiffBlameSource::WorkingConflicted,
                relative_path,
                None,
                false,
                &preview.patch,
            );
        }
        Ok(preview)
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
        let patch = self
            .git
            .read_file_commit_diff(&path, commit_hash, file_path, previous_path)
            .await?;
        self.warm_patch_blame_streaming(
            target,
            DiffBlameSource::Revision {
                commit_oid: commit_hash.to_string(),
            },
            file_path,
            previous_path.map(str::to_string),
            false,
            &patch,
        );
        Ok(patch)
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
