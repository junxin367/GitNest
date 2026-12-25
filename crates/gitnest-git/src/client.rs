use crate::dag::layout_commit_dag;
use crate::parsers::{
    detect_workflow_progress, parse_commit_detail, parse_commit_log_z,
    parse_for_each_ref_branches, parse_stash_list_z, parse_diff_numstat_z, parse_status_porcelain_v2_z,
    parse_worktree_list_porcelain_z, resolve_git_dir,
};
use crate::process::{CancelReceiver, GitProcessRunner};
use gitnest_core::{
    BranchInfo, CommitDetail, CommitGraphRow, CommitSummary, FileHistoryEntry, GitIgnoreScope,
    GitNestError, ManagedRemote, ManagedTag, RepositoryStatusSnapshot, Result, StashAction,
    StashEntry, WorkflowAction, WorkflowKind, WorkspaceRepository, WorkspaceWorktree,
    deterministic_id, normalize_path_identity,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct DiscoveredWorktreeSet {
    pub repository: WorkspaceRepository,
    pub worktrees: Vec<WorkspaceWorktree>,
}

#[derive(Debug, Clone, Default)]
pub struct GitCliAdapter {
    runner: GitProcessRunner,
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
        let common_raw = String::from_utf8_lossy(&common_out.stdout).trim().to_string();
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
            let git_dir = resolve_git_dir(&item.path)
                .map(|p| p.to_string_lossy().into_owned());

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

    /// 读取工作区 Unified Git Patch（可直接喂给 `gpui_kit::component::diff::DiffFile::parse`）
    pub async fn read_working_diff_patch(
        &self,
        worktree_path: &Path,
        relative_path: Option<&str>,
        staged: bool,
        untracked: bool,
        context_lines: usize,
    ) -> Result<String> {
        if untracked {
            if let Some(rel) = relative_path {
                return self.synthesize_untracked_patch(worktree_path, rel).await;
            }
        }
        let ctx_arg = format!("-U{context_lines}");
        let mut args: Vec<String> = vec![
            "diff".into(),
            "--no-ext-diff".into(),
            "--src-prefix=a/".into(),
            "--dst-prefix=b/".into(),
            ctx_arg,
        ];
        if staged {
            args.push("--cached".into());
        }
        if let Some(rel) = relative_path {
            args.push("--".into());
            args.push(rel.into());
        }
        let out = self.runner.run_readonly(worktree_path, &args, None).await?;
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    async fn synthesize_untracked_patch(
        &self,
        worktree_path: &Path,
        relative_path: &str,
    ) -> Result<String> {
        let full = resolve_contained_path(worktree_path, relative_path)?;
        let bytes = tokio::fs::read(&full).await?;
        if bytes.iter().take(8000).any(|&b| b == 0) {
            return Ok(format!(
                "diff --git a/{relative_path} b/{relative_path}\nnew file mode 100644\nBinary files /dev/null and b/{relative_path} differ\n"
            ));
        }
        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        let count = lines.len();
        let mut patch = format!(
            "diff --git a/{relative_path} b/{relative_path}\nnew file mode 100644\n--- /dev/null\n+++ b/{relative_path}\n@@ -0,0 +1,{count} @@\n"
        );
        for line in lines {
            patch.push('+');
            patch.push_str(line);
            patch.push('\n');
        }
        Ok(patch)
    }

    /// 读取冲突工作区文件原文（供 `DiffFile::parse_conflicts` 可视化三路解决）
    pub async fn read_conflicted_file(&self, worktree_path: &Path, relative_path: &str) -> Result<String> {
        let full = resolve_contained_path(worktree_path, relative_path)?;
        let bytes = tokio::fs::read(&full).await?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// 将 `gpui-kit` Diff 组件可视化解决后的冲突结果写回磁盘并自动 `git add` 标记已解决
    pub async fn write_resolved_conflict_and_stage(
        &self,
        worktree_path: &Path,
        relative_path: &str,
        resolved_content: &str,
    ) -> Result<()> {
        let full = resolve_contained_path(worktree_path, relative_path)?;
        tokio::fs::write(&full, resolved_content.as_bytes()).await?;
        self.stage_paths(worktree_path, &[relative_path.to_string()])
            .await
    }

    /// 读取带连续 2D DAG 轨道布局的提交历史页（显式携带 `--decorate=short` 并支持单关键词同时匹配说明/作者/邮箱）
    pub async fn read_commit_history(
        &self,
        worktree_path: &Path,
        limit: usize,
        skip: usize,
        branch_scope: Option<&str>,
        keyword: Option<&str>,
        author: Option<&str>,
        file_path: Option<&str>,
        cancel: Option<CancelReceiver>,
    ) -> Result<Vec<CommitGraphRow>> {
        let format = "--pretty=format:%H\x1f%h\x1f%P\x1f%an\x1f%ae\x1f%aI\x1f%D\x1f%s";
        let kw_trim = keyword.map(str::trim).filter(|s| !s.is_empty());
        let au_trim = author.map(str::trim).filter(|s| !s.is_empty());
        let fp_trim = file_path.map(str::trim).filter(|s| !s.is_empty());

        let build_args = |grep_opt: Option<&str>, author_opt: Option<&str>| -> Vec<String> {
            let mut args: Vec<String> = Vec::new();
            if fp_trim.is_some() {
                args.push("--literal-pathspecs".into());
            }
            args.extend([
                "log".into(),
                "--date-order".into(),
                "--decorate=short".into(),
                "-z".into(),
                format!("-n{limit}"),
                format!("--skip={skip}"),
                format.into(),
            ]);
            if grep_opt.is_some() || author_opt.is_some() {
                args.push("--fixed-strings".into());
                args.push("--regexp-ignore-case".into());
            }
            if let Some(g) = grep_opt {
                args.push(format!("--grep={g}"));
            }
            if let Some(a) = author_opt {
                args.push(format!("--author={a}"));
            }
            if let Some(scope) = branch_scope.filter(|s| !s.is_empty() && *s != "all") {
                args.push(scope.to_string());
            } else {
                args.push("--all".into());
            }
            if let Some(fp) = fp_trim {
                args.push("--".into());
                args.push(fp.to_string());
            }
            args
        };

        let mut commits = if let (Some(kw), None) = (kw_trim, au_trim) {
            let out_msg = self
                .runner
                .run_readonly(worktree_path, &build_args(Some(kw), None), cancel.clone())
                .await?;
            let out_au = self
                .runner
                .run_readonly(worktree_path, &build_args(None, Some(kw)), cancel)
                .await?;
            let mut merged = parse_commit_log_z(&out_msg.stdout);
            let mut seen: std::collections::HashSet<String> =
                merged.iter().map(|c| c.hash.clone()).collect();
            for c in parse_commit_log_z(&out_au.stdout) {
                if seen.insert(c.hash.clone()) {
                    merged.push(c);
                }
            }
            merged.sort_by(|a, b| b.authored_at.cmp(&a.authored_at));
            merged.truncate(limit);
            merged
        } else {
            let args = build_args(kw_trim, au_trim);
            let out = self.runner.run_readonly(worktree_path, &args, cancel).await?;
            parse_commit_log_z(&out.stdout)
        };

        let hidden_hashes: std::collections::HashSet<String> = commits
            .iter()
            .filter(|c| {
                !c.is_stash
                    && (c.subject.starts_with("index on ")
                        || c.subject.starts_with("untracked files on "))
            })
            .map(|c| c.hash.clone())
            .collect();
        commits.retain(|c| !hidden_hashes.contains(&c.hash));
        for c in &mut commits {
            if c.is_stash {
                c.parent_hashes.retain(|ph| !hidden_hashes.contains(ph));
                for r in &mut c.refs {
                    if r == "refs/stash" || r == "stash" {
                        *r = "stash@{0}".to_string();
                    }
                }
            }
        }
        Ok(layout_commit_dag(commits))
    }

    pub async fn read_commit_detail(
        &self,
        worktree_path: &Path,
        commit_hash: &str,
    ) -> Result<CommitDetail> {
        let format = "--pretty=format:%H\x1f%h\x1f%P\x1f%an\x1f%ae\x1f%aI\x1f%cn\x1f%ce\x1f%cI\x1f%D\x1f%s\x1f%b";
        let meta = self
            .runner
            .run_readonly(
                worktree_path,
                &["show", "-s", "--decorate=short", format, commit_hash],
                None,
            )
            .await?;
        let stats = self
            .runner
            .run_readonly(
                worktree_path,
                &[
                    "show",
                    "-m",
                    "--first-parent",
                    "--numstat",
                    "--format=",
                    "-z",
                    "-M",
                    commit_hash,
                ],
                None,
            )
            .await?;
        parse_commit_detail(&meta.stdout, &stats.stdout).ok_or_else(|| GitNestError::Git {
            code: "COMMIT_NOT_FOUND".into(),
            message: format!("未找到提交 {commit_hash}"),
            stderr: None,
        })
    }

    pub async fn read_commit_patch(
        &self,
        worktree_path: &Path,
        commit_hash: &str,
        file_path: Option<&str>,
        context_lines: usize,
    ) -> Result<String> {
        let mut args = vec![
            "show".to_string(),
            "-m".to_string(),
            "--first-parent".to_string(),
            "--format=".to_string(),
            "--patch".to_string(),
            "-M".to_string(),
            format!("-U{context_lines}"),
            commit_hash.to_string(),
        ];
        if let Some(fp) = file_path {
            args.push("--".to_string());
            args.push(fp.to_string());
        }
        let out = self.runner.run_readonly(worktree_path, &args, None).await?;
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// 跨重命名追溯单文件提交历史 (`git log --follow`)
    pub async fn read_file_history(
        &self,
        worktree_path: &Path,
        relative_path: &str,
        limit: usize,
    ) -> Result<Vec<FileHistoryEntry>> {
        let format = "--pretty=format:%H\x1f%h\x1f%P\x1f%an\x1f%ae\x1f%aI\x1f%D\x1f%s";
        let out = self
            .runner
            .run_readonly(
                worktree_path,
                &[
                    "log",
                    "--follow",
                    "-z",
                    &format!("-n{limit}"),
                    format,
                    "--",
                    relative_path,
                ],
                None,
            )
            .await?;
        Ok(parse_commit_log_z(&out.stdout)
            .into_iter()
            .map(|commit| FileHistoryEntry {
                commit,
                file_path: relative_path.to_string(),
                previous_path: None,
            })
            .collect())
    }

    pub async fn read_branches(
        &self,
        worktree_path: &Path,
        worktree_branch_map: &HashMap<String, String>,
    ) -> Result<Vec<BranchInfo>> {
        let fmt = "%(refname)\x1f%(refname:short)\x1f%(HEAD)\x1f%(objectname)\x1f%(upstream:short)\x1f%(upstream:track)\x1f%(contents:subject)";
        let out = self
            .runner
            .run_readonly(
                worktree_path,
                &[
                    "for-each-ref",
                    "--sort=-HEAD",
                    "--sort=-committerdate",
                    &format!("--format={fmt}"),
                    "refs/heads",
                    "refs/remotes",
                ],
                None,
            )
            .await?;
        Ok(parse_for_each_ref_branches(&out.stdout, worktree_branch_map))
    }

    pub async fn read_stashes(&self, worktree_path: &Path) -> Result<Vec<StashEntry>> {
        let fmt = "--pretty=format:%gd\x1f%H\x1f%aI\x1f%gs";
        let out = self
            .runner
            .run_readonly(worktree_path, &["stash", "list", "-z", fmt], None)
            .await?;
        Ok(parse_stash_list_z(&out.stdout))
    }

    pub async fn read_stash_patch(&self, worktree_path: &Path, stash_ref: &str) -> Result<String> {
        let out = self
            .runner
            .run_readonly(worktree_path, &["stash", "show", "-p", "-u", stash_ref], None)
            .await?;
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    pub async fn read_remotes(&self, worktree_path: &Path) -> Result<Vec<ManagedRemote>> {
        let out = self
            .runner
            .run_readonly(worktree_path, &["remote", "-v"], None)
            .await?;
        let text = String::from_utf8_lossy(&out.stdout);
        let mut map: HashMap<String, ManagedRemote> = HashMap::new();
        for line in text.lines() {
            let mut parts = line.split_whitespace();
            let (Some(name), Some(url), Some(kind)) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let entry = map.entry(name.to_string()).or_insert_with(|| ManagedRemote {
                name: name.to_string(),
                fetch_url: url.to_string(),
                push_url: url.to_string(),
            });
            if kind == "(fetch)" {
                entry.fetch_url = url.to_string();
            } else if kind == "(push)" {
                entry.push_url = url.to_string();
            }
        }
        let mut list: Vec<ManagedRemote> = map.into_values().collect();
        list.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(list)
    }

    pub async fn read_tags(&self, worktree_path: &Path) -> Result<Vec<ManagedTag>> {
        let fmt = "%(refname:short)\x1f%(objectname:short)\x1f%(creatordate:iso-strict)\x1f%(contents:subject)";
        let out = self
            .runner
            .run_readonly(
                worktree_path,
                &["for-each-ref", "--sort=-creatordate", &format!("--format={fmt}"), "refs/tags"],
                None,
            )
            .await?;
        let text = String::from_utf8_lossy(&out.stdout);
        Ok(text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|line| {
                let mut p = line.trim_end_matches('\r').split('\x1f');
                Some(ManagedTag {
                    name: p.next()?.to_string(),
                    target_hash: p.next().unwrap_or("").to_string(),
                    created_at: p.next().unwrap_or("").to_string(),
                    subject: p.next().unwrap_or("").to_string(),
                })
            })
            .collect())
    }

    pub async fn stage_paths(&self, worktree_path: &Path, paths: &[String]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        let mut args = vec!["add".to_string(), "--".to_string()];
        args.extend(paths.iter().cloned());
        self.runner
            .run_writable(worktree_path, &args, None, None)
            .await
            .map(|_| ())
    }

    pub async fn stage_all(&self, worktree_path: &Path) -> Result<()> {
        self.runner
            .run_writable(worktree_path, &["add", "-A"], None, None)
            .await
            .map(|_| ())
    }

    pub async fn unstage_paths(&self, worktree_path: &Path, paths: &[String]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        let mut args = vec!["restore".to_string(), "--staged".to_string(), "--".to_string()];
        args.extend(paths.iter().cloned());
        if self
            .runner
            .run_writable(worktree_path, &args, None, None)
            .await
            .is_err()
        {
            let mut fallback = vec!["rm".to_string(), "--cached".to_string(), "--".to_string()];
            fallback.extend(paths.iter().cloned());
            self.runner
                .run_writable(worktree_path, &fallback, None, None)
                .await?;
        }
        Ok(())
    }

    pub async fn unstage_all(&self, worktree_path: &Path) -> Result<()> {
        let _ = self
            .runner
            .run_writable(worktree_path, &["reset"], None, None)
            .await?;
        Ok(())
    }

    pub async fn discard_paths(
        &self,
        worktree_path: &Path,
        tracked: &[String],
        untracked: &[String],
    ) -> Result<()> {
        if !tracked.is_empty() {
            let mut args = vec![
                "restore".to_string(),
                "--source=HEAD".to_string(),
                "--staged".to_string(),
                "--worktree".to_string(),
                "--".to_string(),
            ];
            args.extend(tracked.iter().cloned());
            self.runner
                .run_writable(worktree_path, &args, None, None)
                .await?;
        }
        if !untracked.is_empty() {
            let mut args = vec!["clean".to_string(), "-f".to_string(), "-d".to_string(), "--".to_string()];
            args.extend(untracked.iter().cloned());
            self.runner
                .run_writable(worktree_path, &args, None, None)
                .await?;
        }
        Ok(())
    }

    pub async fn create_commit(
        &self,
        worktree_path: &Path,
        subject: &str,
        body: Option<&str>,
    ) -> Result<String> {
        let mut args = vec!["commit".to_string(), "-m".to_string(), subject.trim().to_string()];
        if let Some(b) = body.map(str::trim).filter(|s| !s.is_empty()) {
            args.push("-m".to_string());
            args.push(b.to_string());
        }
        self.runner
            .run_writable(worktree_path, &args, None, None)
            .await?;
        let head = self
            .runner
            .run_readonly(worktree_path, &["rev-parse", "--short", "HEAD"], None)
            .await?;
        Ok(String::from_utf8_lossy(&head.stdout).trim().to_string())
    }

    pub async fn stash_push(
        &self,
        worktree_path: &Path,
        message: Option<&str>,
        include_untracked: bool,
        single_path: Option<&str>,
    ) -> Result<()> {
        let mut args = vec!["stash".to_string(), "push".to_string()];
        if include_untracked {
            args.push("-u".to_string());
        }
        if let Some(msg) = message.map(str::trim).filter(|s| !s.is_empty()) {
            args.push("-m".to_string());
            args.push(msg.to_string());
        }
        if let Some(p) = single_path {
            args.push("--".to_string());
            args.push(p.to_string());
        }
        self.runner
            .run_writable(worktree_path, &args, None, None)
            .await
            .map(|_| ())
    }

    pub async fn stash_mutate(
        &self,
        worktree_path: &Path,
        stash_ref: &str,
        action: StashAction,
    ) -> Result<()> {
        let sub = match action {
            StashAction::Apply => "apply",
            StashAction::Pop => "pop",
            StashAction::Drop => "drop",
        };
        self.runner
            .run_writable(worktree_path, &["stash", sub, stash_ref], None, None)
            .await
            .map(|_| ())
    }

    pub async fn fetch(
        &self,
        worktree_path: &Path,
        remote: Option<&str>,
        prune: bool,
        cancel: Option<CancelReceiver>,
    ) -> Result<()> {
        let mut args = vec!["fetch".to_string()];
        if prune {
            args.push("--prune".to_string());
        }
        if let Some(r) = remote {
            args.push(r.to_string());
        } else {
            args.push("--all".to_string());
        }
        self.runner
            .run_writable(worktree_path, &args, None, cancel)
            .await
            .map(|_| ())
    }

    pub async fn pull_ff_only(
        &self,
        worktree_path: &Path,
        cancel: Option<CancelReceiver>,
    ) -> Result<()> {
        self.runner
            .run_writable(worktree_path, &["pull", "--ff-only"], None, cancel)
            .await
            .map(|_| ())
    }

    pub async fn push(
        &self,
        worktree_path: &Path,
        remote: Option<&str>,
        branch: Option<&str>,
        set_upstream: bool,
        force_with_lease: bool,
        cancel: Option<CancelReceiver>,
    ) -> Result<()> {
        let mut args = vec!["push".to_string()];
        if set_upstream {
            args.push("--set-upstream".to_string());
        }
        if force_with_lease {
            args.push("--force-with-lease".to_string());
        }
        if let Some(r) = remote {
            args.push(r.to_string());
            if let Some(b) = branch {
                args.push(b.to_string());
            }
        }
        self.runner
            .run_writable(worktree_path, &args, None, cancel)
            .await
            .map(|_| ())
    }

    pub async fn switch_branch(&self, worktree_path: &Path, branch: &str) -> Result<()> {
        self.runner
            .run_writable(worktree_path, &["switch", branch], None, None)
            .await
            .map(|_| ())
    }

    pub async fn create_branch(
        &self,
        worktree_path: &Path,
        branch: &str,
        start_point: Option<&str>,
        checkout: bool,
    ) -> Result<()> {
        let mut args = if checkout {
            vec!["switch".to_string(), "-c".to_string(), branch.to_string()]
        } else {
            vec!["branch".to_string(), branch.to_string()]
        };
        if let Some(sp) = start_point.filter(|s| !s.is_empty()) {
            args.push(sp.to_string());
        }
        self.runner
            .run_writable(worktree_path, &args, None, None)
            .await
            .map(|_| ())
    }

    pub async fn rename_branch(&self, worktree_path: &Path, old: &str, new_name: &str) -> Result<()> {
        self.runner
            .run_writable(worktree_path, &["branch", "-m", old, new_name], None, None)
            .await
            .map(|_| ())
    }

    pub async fn delete_branch(&self, worktree_path: &Path, branch: &str, force: bool) -> Result<()> {
        let flag = if force { "-D" } else { "-d" };
        self.runner
            .run_writable(worktree_path, &["branch", flag, branch], None, None)
            .await
            .map(|_| ())
    }

    pub async fn delete_remote_branch(
        &self,
        worktree_path: &Path,
        remote: &str,
        branch: &str,
    ) -> Result<()> {
        self.runner
            .run_writable(worktree_path, &["push", remote, "--delete", branch], None, None)
            .await
            .map(|_| ())
    }

    pub async fn set_branch_upstream(
        &self,
        worktree_path: &Path,
        branch: &str,
        upstream: &str,
    ) -> Result<()> {
        let spec = format!("--set-upstream-to={upstream}");
        self.runner
            .run_writable(worktree_path, &["branch", &spec, branch], None, None)
            .await
            .map(|_| ())
    }

    pub async fn checkout_detached(&self, worktree_path: &Path, commit_hash: &str) -> Result<()> {
        self.runner
            .run_writable(worktree_path, &["switch", "--detach", commit_hash], None, None)
            .await
            .map(|_| ())
    }

    pub async fn reset_branch(
        &self,
        worktree_path: &Path,
        commit_hash: &str,
        mode: gitnest_core::ResetMode,
    ) -> Result<()> {
        self.runner
            .run_writable(worktree_path, &["reset", mode.flag(), commit_hash], None, None)
            .await
            .map(|_| ())
    }

    pub async fn merge_ref(&self, worktree_path: &Path, target_ref: &str) -> Result<()> {
        self.runner
            .run_writable(worktree_path, &["merge", target_ref], None, None)
            .await
            .map(|_| ())
    }

    pub async fn rebase_onto(&self, worktree_path: &Path, target_ref: &str) -> Result<()> {
        self.runner
            .run_writable(worktree_path, &["rebase", target_ref], None, None)
            .await
            .map(|_| ())
    }

    pub async fn pull_with_strategy(
        &self,
        worktree_path: &Path,
        strategy: gitnest_core::GitPushStrategy,
        cancel: Option<CancelReceiver>,
    ) -> Result<()> {
        let args: &[&str] = match strategy {
            gitnest_core::GitPushStrategy::Rebase => &["pull", "--rebase"],
            gitnest_core::GitPushStrategy::Merge => &["pull", "--no-rebase"],
        };
        self.runner
            .run_writable(worktree_path, args, None, cancel)
            .await
            .map(|_| ())
    }

    pub async fn cherry_pick(
        &self,
        worktree_path: &Path,
        commit_hash: &str,
        no_commit: bool,
        mainline: Option<u32>,
    ) -> Result<()> {
        let mut args = vec!["cherry-pick".to_string()];
        if no_commit {
            args.push("--no-commit".to_string());
        }
        if let Some(m) = mainline.filter(|v| *v > 0) {
            args.push("-m".to_string());
            args.push(m.to_string());
        }
        args.push(commit_hash.to_string());
        self.runner
            .run_writable(worktree_path, &args, None, None)
            .await
            .map(|_| ())
    }

    pub async fn revert_commit(
        &self,
        worktree_path: &Path,
        commit_hash: &str,
        no_commit: bool,
    ) -> Result<()> {
        let mut args = vec!["revert".to_string()];
        if no_commit {
            args.push("--no-commit".to_string());
        } else {
            args.push("--no-edit".to_string());
        }
        args.push(commit_hash.to_string());
        self.runner
            .run_writable(worktree_path, &args, None, None)
            .await
            .map(|_| ())
    }

    pub async fn amend_last_commit(&self, worktree_path: &Path, new_message: &str) -> Result<()> {
        self.runner
            .run_writable(worktree_path, &["commit", "--amend", "-m", new_message], None, None)
            .await
            .map(|_| ())
    }

    pub async fn soft_undo_last_commit(&self, worktree_path: &Path) -> Result<()> {
        self.runner
            .run_writable(worktree_path, &["reset", "--soft", "HEAD~1"], None, None)
            .await
            .map(|_| ())
    }

    pub async fn read_workflow_message(&self, worktree_path: &Path) -> Result<Option<String>> {
        let Some(git_dir) = resolve_git_dir(worktree_path) else {
            return Ok(None);
        };
        let candidates = [
            git_dir.join("MERGE_MSG"),
            git_dir.join("rebase-merge").join("message"),
            git_dir.join("SQUASH_MSG"),
        ];
        for path in candidates {
            if path.is_file()
                && let Ok(content) = tokio::fs::read_to_string(&path).await
            {
                let trimmed = content.trim().to_string();
                if !trimmed.is_empty() {
                    return Ok(Some(trimmed));
                }
            }
        }
        Ok(None)
    }

    pub async fn workflow_step(
        &self,
        worktree_path: &Path,
        kind: WorkflowKind,
        action: WorkflowAction,
        message: Option<&str>,
    ) -> Result<()> {
        let cmd = match kind {
            WorkflowKind::Merge => "merge",
            WorkflowKind::RebaseInteractive | WorkflowKind::RebaseApply => "rebase",
            WorkflowKind::CherryPick => "cherry-pick",
            WorkflowKind::Revert => "revert",
            WorkflowKind::Am => "am",
            WorkflowKind::Bisect => "bisect",
            _ => {
                return Err(GitNestError::Git {
                    code: "NO_ACTIVE_WORKFLOW".into(),
                    message: "当前没有进行中的合并或变基流程".into(),
                    stderr: None,
                })
            }
        };
        if kind == WorkflowKind::Bisect {
            let sub = match action {
                WorkflowAction::Abort => "reset",
                WorkflowAction::Skip => "skip",
                WorkflowAction::Continue => "good",
            };
            return self
                .runner
                .run_writable(worktree_path, &["bisect", sub], None, None)
                .await
                .map(|_| ());
        }
        let flag = match action {
            WorkflowAction::Continue => "--continue",
            WorkflowAction::Skip => "--skip",
            WorkflowAction::Abort => "--abort",
        };
        if flag == "--continue" {
            if let Some(msg) = message.map(str::trim).filter(|m| !m.is_empty())
                && let Some(git_dir) = resolve_git_dir(worktree_path)
            {
                let msg_path = match kind {
                    WorkflowKind::Merge => git_dir.join("MERGE_MSG"),
                    WorkflowKind::RebaseInteractive | WorkflowKind::RebaseApply => {
                        git_dir.join("rebase-merge").join("message")
                    }
                    _ => git_dir.join("MERGE_MSG"),
                };
                if msg_path.parent().is_some_and(Path::is_dir) {
                    let _ = tokio::fs::write(&msg_path, format!("{msg}\n").as_bytes()).await;
                }
            }
            return self
                .runner
                .run_writable_with_env(
                    worktree_path,
                    &["-c", "core.editor=true", cmd, "--continue"],
                    None,
                    &[("GIT_EDITOR", "true")],
                    None,
                )
                .await
                .map(|_| ());
        }
        self.runner
            .run_writable(worktree_path, &[cmd, flag], None, None)
            .await
            .map(|_| ())
    }

    pub async fn create_worktree(
        &self,
        anchor_worktree: &Path,
        new_path: &Path,
        branch: &str,
        create_new_branch: bool,
        start_point: Option<&str>,
    ) -> Result<()> {
        let path_str = new_path.to_string_lossy().into_owned();
        let mut args = vec!["worktree".to_string(), "add".to_string()];
        if create_new_branch {
            args.push("-b".to_string());
            args.push(branch.to_string());
            args.push(path_str);
            if let Some(sp) = start_point.filter(|s| !s.is_empty()) {
                args.push(sp.to_string());
            }
        } else {
            args.push(path_str);
            args.push(branch.to_string());
        }
        self.runner
            .run_writable(anchor_worktree, &args, None, None)
            .await
            .map(|_| ())
    }

    pub async fn lock_worktree(
        &self,
        anchor_worktree: &Path,
        target_path: &Path,
        reason: Option<&str>,
    ) -> Result<()> {
        let path_str = target_path.to_string_lossy().into_owned();
        let mut args = vec!["worktree".to_string(), "lock".to_string()];
        if let Some(r) = reason.filter(|s| !s.is_empty()) {
            args.push("--reason".to_string());
            args.push(r.to_string());
        }
        args.push(path_str);
        self.runner
            .run_writable(anchor_worktree, &args, None, None)
            .await
            .map(|_| ())
    }

    pub async fn unlock_worktree(&self, anchor_worktree: &Path, target_path: &Path) -> Result<()> {
        let path_str = target_path.to_string_lossy().into_owned();
        self.runner
            .run_writable(anchor_worktree, &["worktree", "unlock", &path_str], None, None)
            .await
            .map(|_| ())
    }

    pub async fn move_worktree(
        &self,
        anchor_worktree: &Path,
        old_path: &Path,
        new_path: &Path,
    ) -> Result<()> {
        let old_s = old_path.to_string_lossy().into_owned();
        let new_s = new_path.to_string_lossy().into_owned();
        self.runner
            .run_writable(anchor_worktree, &["worktree", "move", &old_s, &new_s], None, None)
            .await
            .map(|_| ())
    }

    pub async fn remove_worktree(
        &self,
        anchor_worktree: &Path,
        target_path: &Path,
        force: bool,
    ) -> Result<()> {
        let path_str = target_path.to_string_lossy().into_owned();
        let mut args = vec!["worktree".to_string(), "remove".to_string()];
        if force {
            args.push("--force".to_string());
        }
        args.push(path_str);
        self.runner
            .run_writable(anchor_worktree, &args, None, None)
            .await
            .map(|_| ())
    }

    pub async fn prune_worktrees(&self, anchor_worktree: &Path) -> Result<()> {
        self.runner
            .run_writable(anchor_worktree, &["worktree", "prune"], None, None)
            .await
            .map(|_| ())
    }

    pub async fn repair_worktrees(&self, anchor_worktree: &Path) -> Result<()> {
        self.runner
            .run_writable(anchor_worktree, &["worktree", "repair"], None, None)
            .await
            .map(|_| ())
    }

    pub async fn append_ignore_rule(
        &self,
        worktree_path: &Path,
        relative_path: &str,
        scope: GitIgnoreScope,
        target_file: gitnest_core::IgnoreTargetFile,
    ) -> Result<String> {
        let rule = scope.build_pattern(relative_path);
        let ignore_path = match target_file {
            gitnest_core::IgnoreTargetFile::Gitignore => worktree_path.join(".gitignore"),
            gitnest_core::IgnoreTargetFile::LocalExclude => {
                let git_dir = resolve_git_dir(worktree_path).ok_or_else(|| {
                    GitNestError::Workspace("无法定位当前工作树的 .git 目录".into())
                })?;
                let exclude = git_dir.join("info").join("exclude");
                if let Some(parent) = exclude.parent() {
                    let _ = tokio::fs::create_dir_all(parent).await;
                }
                exclude
            }
        };
        let existing = tokio::fs::read_to_string(&ignore_path)
            .await
            .unwrap_or_default();
        if existing.lines().any(|line| line.trim() == rule) {
            return Ok(rule);
        }
        let mut updated = existing;
        if !updated.is_empty() && !updated.ends_with('\n') {
            updated.push('\n');
        }
        updated.push_str(&rule);
        updated.push('\n');
        tokio::fs::write(&ignore_path, updated.as_bytes()).await?;
        Ok(rule)
    }

    pub async fn add_remote(&self, worktree_path: &Path, name: &str, url: &str) -> Result<()> {
        self.runner
            .run_writable(worktree_path, &["remote", "add", name, url], None, None)
            .await
            .map(|_| ())
    }

    pub async fn set_remote_url(&self, worktree_path: &Path, name: &str, url: &str) -> Result<()> {
        self.runner
            .run_writable(worktree_path, &["remote", "set-url", name, url], None, None)
            .await
            .map(|_| ())
    }

    pub async fn rename_remote(
        &self,
        worktree_path: &Path,
        old_name: &str,
        new_name: &str,
    ) -> Result<()> {
        self.runner
            .run_writable(worktree_path, &["remote", "rename", old_name, new_name], None, None)
            .await
            .map(|_| ())
    }

    pub async fn remove_remote(&self, worktree_path: &Path, name: &str) -> Result<()> {
        self.runner
            .run_writable(worktree_path, &["remote", "remove", name], None, None)
            .await
            .map(|_| ())
    }

    pub async fn create_tag(
        &self,
        worktree_path: &Path,
        tag_name: &str,
        start_point: Option<&str>,
        message: Option<&str>,
    ) -> Result<()> {
        let mut args = vec!["tag".to_string()];
        if let Some(msg) = message.map(str::trim).filter(|m| !m.is_empty()) {
            args.push("-a".to_string());
            args.push(tag_name.to_string());
            args.push("-m".to_string());
            args.push(msg.to_string());
        } else {
            args.push(tag_name.to_string());
        }
        if let Some(sp) = start_point.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(sp.to_string());
        }
        self.runner
            .run_writable(worktree_path, &args, None, None)
            .await
            .map(|_| ())
    }

    pub async fn delete_tag(&self, worktree_path: &Path, tag_name: &str) -> Result<()> {
        self.runner
            .run_writable(worktree_path, &["tag", "-d", tag_name], None, None)
            .await
            .map(|_| ())
    }

    pub async fn push_tag(
        &self,
        worktree_path: &Path,
        remote: &str,
        tag_name: &str,
    ) -> Result<()> {
        self.runner
            .run_writable(worktree_path, &["push", remote, tag_name], None, None)
            .await
            .map(|_| ())
    }

    pub async fn clone_repository(
        &self,
        url: &str,
        destination: &Path,
        cancel: Option<CancelReceiver>,
    ) -> Result<()> {
        if destination.exists() {
            let mut rd = tokio::fs::read_dir(destination).await?;
            if rd.next_entry().await?.is_some() {
                return Err(GitNestError::Workspace(
                    "克隆目标目录已存在且非空，请选择空目录或新路径".into(),
                ));
            }
        } else if let Some(parent) = destination.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let dest_str = destination.to_string_lossy().into_owned();
        let cwd = destination.parent().unwrap_or_else(|| Path::new("."));
        self.runner
            .run_writable(cwd, &["clone", url, &dest_str], None, cancel)
            .await
            .map(|_| ())
    }

    pub async fn init_repository(&self, destination: &Path) -> Result<()> {
        tokio::fs::create_dir_all(destination).await?;
        self.runner
            .run_writable(destination, &["init"], None, None)
            .await
            .map(|_| ())
    }
}

fn resolve_contained_path(worktree_path: &Path, relative_path: &str) -> Result<PathBuf> {
    use std::path::Component;
    let rel = Path::new(relative_path);
    if relative_path.is_empty()
        || rel.is_absolute()
        || rel
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
    {
        return Err(GitNestError::Workspace(format!(
            "拒绝访问工作树目录之外的文件路径: {relative_path}"
        )));
    }
    Ok(worktree_path.join(rel))
}

/// 解析常见代码托管平台 Remote URL 并拼接提交详情页链接（兼容 GitHub / GitLab / Gitee / Bitbucket）
pub fn resolve_remote_commit_url(remote_url: &str, commit_hash: &str) -> Option<String> {
    let trimmed = remote_url.trim().trim_end_matches('/');
    let hash = commit_hash.trim();
    if trimmed.is_empty() || hash.is_empty() {
        return None;
    }

    let (host, repo_path) = if let Some(rest) = trimmed.strip_prefix("git@") {
        let (h, p) = rest.split_once(':')?;
        (h, p)
    } else if let Some(rest) = trimmed.strip_prefix("ssh://") {
        let without_user = rest.split_once('@').map_or(rest, |(_, after)| after);
        let (host_port, p) = without_user.split_once('/')?;
        let host = host_port.split_once(':').map_or(host_port, |(h, _)| h);
        (host, p)
    } else if let Some(rest) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
    {
        let without_auth = rest.split_once('@').map_or(rest, |(_, after)| after);
        let (host_port, p) = without_auth.split_once('/')?;
        let host = host_port.split_once(':').map_or(host_port, |(h, _)| h);
        (host, p)
    } else {
        return None;
    };

    let clean_path = repo_path
        .trim_start_matches('/')
        .strip_suffix(".git")
        .unwrap_or(repo_path.trim_start_matches('/'))
        .trim_end_matches('/');
    if host.is_empty() || clean_path.is_empty() {
        return None;
    }
    let host_lower = host.to_ascii_lowercase();
    let commit_segment = if host_lower.contains("bitbucket") {
        "commits"
    } else if host_lower.contains("gitlab") {
        "-/commit"
    } else {
        "commit"
    };
    Some(format!("https://{host}/{clean_path}/{commit_segment}/{hash}"))
}

#[cfg(test)]
mod remote_url_tests {
    use super::resolve_remote_commit_url;

    #[test]
    fn resolves_ssh_and_https_commit_urls() {
        assert_eq!(
            resolve_remote_commit_url("git@github.com:org/repo.git", "abc1234"),
            Some("https://github.com/org/repo/commit/abc1234".into())
        );
        assert_eq!(
            resolve_remote_commit_url("https://gitee.com/team/app.git", "deadbeef"),
            Some("https://gitee.com/team/app/commit/deadbeef".into())
        );
        assert_eq!(
            resolve_remote_commit_url("git@gitlab.com:group/sub/proj.git", "99887766"),
            Some("https://gitlab.com/group/sub/proj/-/commit/99887766".into())
        );
        assert_eq!(
            resolve_remote_commit_url("https://bitbucket.org/team/repo.git", "cafebabe"),
            Some("https://bitbucket.org/team/repo/commits/cafebabe".into())
        );
    }
}
