use crate::client::GitCliAdapter;
use crate::dag::layout_commit_dag;
use crate::parsers::{parse_commit_detail, parse_commit_log_z, resolve_git_dir};
use crate::process::CancelReceiver;
use gitnest_core::{
    CommitDetail, CommitGraphRow, CommitSummary, GitNestError, HistoryQueryOptions, MergeMode,
    Result, WorkflowAction, WorkflowKind,
};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct WorkflowInspectContext {
    pub branch: Option<String>,
    pub head: Option<String>,
    pub head_message: String,
    pub parent_count: usize,
    pub has_staged_changes: bool,
    pub changed_paths: Vec<String>,
    pub remote_branches_containing_head: Vec<String>,
}

impl GitCliAdapter {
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
        let all_refs = matches!(branch_scope, None | Some("") | Some("all"));
        let refs = branch_scope
            .filter(|s| !s.is_empty() && *s != "all")
            .map(|s| vec![s.to_string()])
            .unwrap_or_default();
        let opts = HistoryQueryOptions {
            refs,
            all_refs,
            keyword: keyword.map(ToString::to_string),
            author: author.map(ToString::to_string),
            since: None,
            until: None,
            file_path: file_path.map(ToString::to_string),
            ..Default::default()
        };
        let commits = self
            .read_commit_history_page(worktree_path, limit, skip, &opts, cancel)
            .await?;
        Ok(layout_commit_dag(commits))
    }

    pub async fn read_commit_history_page(
        &self,
        worktree_path: &Path,
        limit: usize,
        skip: usize,
        opts: &HistoryQueryOptions,
        cancel: Option<CancelReceiver>,
    ) -> Result<Vec<CommitSummary>> {
        let fmt = "--pretty=format:%H\x1f%h\x1f%P\x1f%an\x1f%ae\x1f%aI\x1f%cI\x1f%D\x1f%s";
        let kw = opts
            .keyword
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let au = opts
            .author
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let fp = opts
            .file_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let since_arg = normalize_date_bound(opts.since.as_deref(), false);
        let until_arg = normalize_date_bound(opts.until.as_deref(), true);
        let stash_map = if opts.all_refs {
            self.read_stash_hash_map(worktree_path).await
        } else {
            HashMap::new()
        };

        let build_args = |grep_opt: Option<&str>, author_opt: Option<&str>| -> Vec<String> {
            let mut args = Vec::new();
            if fp.is_some() {
                args.push("--literal-pathspecs".into());
            }
            args.extend([
                "log".into(),
                "--date-order".into(),
                "--decorate=short".into(),
                "-z".into(),
                format!("-n{limit}"),
                format!("--skip={skip}"),
                fmt.into(),
            ]);
            if grep_opt.is_some() || author_opt.is_some() {
                args.extend(["--fixed-strings".into(), "--regexp-ignore-case".into()]);
            }
            if let Some(g) = grep_opt {
                args.push(format!("--grep={g}"));
            }
            if let Some(a) = author_opt {
                args.push(format!("--author={a}"));
            }
            if let Some(ref s) = since_arg {
                args.push(format!("--since={s}"));
            }
            if let Some(ref u) = until_arg {
                args.push(format!("--until={u}"));
            }
            if opts.all_refs {
                args.push("--all".into());
                args.extend(stash_map.keys().cloned());
            } else if !opts.refs.is_empty() {
                args.extend(
                    opts.refs
                        .iter()
                        .map(|r| r.trim().to_string())
                        .filter(|r| !r.is_empty()),
                );
            } else {
                args.push("HEAD".into());
            }
            if let Some(p) = fp {
                args.extend(["--".into(), p.to_string()]);
            }
            args
        };

        let run_log = |args: Vec<String>, c: Option<CancelReceiver>| async move {
            match self.runner.run_readonly(worktree_path, &args, c).await {
                Ok(o) => Ok(parse_commit_log_z(&o.stdout)),
                Err(e) if is_unborn_head_err(&e) => Ok(Vec::new()),
                Err(e) => Err(e),
            }
        };

        let mut commits = if let (Some(k), None) = (kw, au) {
            let mut merged = run_log(build_args(Some(k), None), cancel.clone()).await?;
            let mut seen: HashSet<String> = merged.iter().map(|c| c.hash.clone()).collect();
            for c in run_log(build_args(None, Some(k)), cancel).await? {
                if seen.insert(c.hash.clone()) {
                    merged.push(c);
                }
            }
            merged.sort_by(|a, b| {
                let ta = a.committed_at.as_deref().unwrap_or(&a.authored_at);
                let tb = b.committed_at.as_deref().unwrap_or(&b.authored_at);
                tb.cmp(ta)
            });
            merged.truncate(limit);
            merged
        } else {
            run_log(build_args(kw, au), cancel).await?
        };

        post_process_stash_commits(&mut commits, &stash_map);
        Ok(commits)
    }

    async fn read_stash_hash_map(&self, worktree_path: &Path) -> HashMap<String, String> {
        let mut map = HashMap::new();
        if let Ok(out) = self
            .runner
            .run_readonly(
                worktree_path,
                &["stash", "list", "--format=%H\x1f%gd"],
                None,
            )
            .await
        {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                if let Some((h, r)) = line.trim().split_once('\x1f')
                    && !h.is_empty()
                    && !r.is_empty()
                {
                    map.insert(h.to_string(), r.to_string());
                }
            }
        }
        map
    }

    pub async fn inspect_workflow_context(
        &self,
        worktree_path: &Path,
    ) -> Result<WorkflowInspectContext> {
        let (head, parent_count, head_message) = match self
            .runner
            .run_readonly(
                worktree_path,
                &["log", "-1", "--pretty=format:%H\x1f%P\x1f%B", "HEAD"],
                None,
            )
            .await
        {
            Ok(o) => {
                let raw = String::from_utf8_lossy(&o.stdout);
                let mut sp = raw.splitn(3, '\x1f');
                let h = sp.next().unwrap_or("").trim().to_string();
                let pc = sp.next().unwrap_or("").split_whitespace().count();
                let msg = sp.next().unwrap_or("").trim_end().to_string();
                ((!h.is_empty()).then_some(h), pc, msg)
            }
            Err(e) if is_unborn_head_err(&e) => (None, 0, String::new()),
            Err(e) => return Err(e),
        };
        let branch = self
            .runner
            .run_readonly(
                worktree_path,
                &["symbolic-ref", "--quiet", "--short", "HEAD"],
                None,
            )
            .await
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty());

        let mut has_staged_changes = false;
        let mut changed_paths = Vec::new();
        if let Ok(st) = self
            .runner
            .run_readonly(worktree_path, &["status", "--porcelain=v1", "-z"], None)
            .await
        {
            let mut it = st.stdout.split(|&b| b == 0);
            while let Some(rec) = it.next() {
                if rec.len() < 4 {
                    continue;
                }
                let text = String::from_utf8_lossy(rec);
                let mut ch = text.chars();
                let ix = ch.next().unwrap_or(' ');
                let _ = (ch.next(), ch.next());
                let path = ch.as_str().to_string();
                if ix != ' ' && ix != '?' {
                    has_staged_changes = true;
                }
                if matches!(ix, 'R' | 'C') {
                    let _ = it.next();
                }
                if !path.is_empty() {
                    changed_paths.push(path);
                }
            }
        }
        let mut remote_branches_containing_head = Vec::new();
        if let Some(ref h) = head
            && let Ok(rb) = self
                .runner
                .run_readonly(
                    worktree_path,
                    &["branch", "-r", "--contains", h, "--format=%(refname:short)"],
                    None,
                )
                .await
        {
            for l in String::from_utf8_lossy(&rb.stdout).lines().map(str::trim) {
                if !l.is_empty() && !l.ends_with("/HEAD") {
                    remote_branches_containing_head.push(l.to_string());
                }
            }
        }
        Ok(WorkflowInspectContext {
            branch,
            head,
            head_message,
            parent_count,
            has_staged_changes,
            changed_paths,
            remote_branches_containing_head,
        })
    }

    async fn verify_expected_head(
        &self,
        worktree_path: &Path,
        expected_head: Option<&str>,
    ) -> Result<()> {
        let Some(exp) = expected_head.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(());
        };
        let out = self
            .runner
            .run_readonly(worktree_path, &["rev-parse", "HEAD"], None)
            .await?;
        if String::from_utf8_lossy(&out.stdout).trim() != exp {
            return Err(GitNestError::Git {
                code: "HEAD_CHANGED".into(),
                message: "当前分支或 HEAD 已变化，请关闭对话框并刷新提交历史后重新选择。".into(),
                stderr: None,
            });
        }
        Ok(())
    }

    pub async fn read_commit_detail(
        &self,
        worktree_path: &Path,
        commit_hash: &str,
    ) -> Result<CommitDetail> {
        let fmt = "--pretty=format:%H\x1f%h\x1f%P\x1f%an\x1f%ae\x1f%aI\x1f%cn\x1f%ce\x1f%cI\x1f%D\x1f%s\x1f%b";
        let meta = self
            .runner
            .run_readonly(
                worktree_path,
                &["show", "-s", "--decorate=short", fmt, commit_hash],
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
            "show".into(),
            "-m".into(),
            "--first-parent".into(),
            "--format=".into(),
            "--patch".into(),
            "-M".into(),
            format!("-U{context_lines}"),
            commit_hash.into(),
        ];
        if let Some(fp) = file_path {
            args.extend(["--".into(), fp.into()]);
        }
        let out = self.runner.run_readonly(worktree_path, &args, None).await?;
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    pub async fn checkout_detached(
        &self,
        worktree_path: &Path,
        commit_hash: &str,
        expected_head: Option<&str>,
    ) -> Result<()> {
        self.verify_expected_head(worktree_path, expected_head)
            .await?;
        self.runner
            .run_writable(
                worktree_path,
                &["switch", "--detach", commit_hash],
                None,
                None,
            )
            .await
            .map(|_| ())
    }

    pub async fn reset_branch(
        &self,
        worktree_path: &Path,
        commit_hash: &str,
        mode: gitnest_core::ResetMode,
        expected_head: Option<&str>,
    ) -> Result<()> {
        self.verify_expected_head(worktree_path, expected_head)
            .await?;
        self.runner
            .run_writable(
                worktree_path,
                &["reset", mode.flag(), commit_hash],
                None,
                None,
            )
            .await
            .map(|_| ())
    }

    pub async fn merge_ref(
        &self,
        worktree_path: &Path,
        target_ref: &str,
        mode: MergeMode,
        no_commit: bool,
        expected_head: Option<&str>,
    ) -> Result<()> {
        self.verify_expected_head(worktree_path, expected_head)
            .await?;
        let args = build_merge_cli_args(target_ref, mode, no_commit);
        self.runner
            .run_writable(worktree_path, &args, None, None)
            .await
            .map(|_| ())
    }

    pub async fn rebase_onto(
        &self,
        worktree_path: &Path,
        target_ref: &str,
        rebase_merges: bool,
        expected_head: Option<&str>,
    ) -> Result<()> {
        self.verify_expected_head(worktree_path, expected_head)
            .await?;
        let args = build_rebase_cli_args(target_ref, rebase_merges);
        self.runner
            .run_writable(worktree_path, &args, None, None)
            .await
            .map(|_| ())
    }

    pub async fn cherry_pick(
        &self,
        worktree_path: &Path,
        commit_hash: &str,
        no_commit: bool,
        record_origin: bool,
        mainline: Option<u32>,
        expected_head: Option<&str>,
    ) -> Result<()> {
        self.verify_expected_head(worktree_path, expected_head)
            .await?;
        let args = build_cherry_pick_cli_args(commit_hash, no_commit, record_origin, mainline);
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
        mainline: Option<u32>,
        expected_head: Option<&str>,
    ) -> Result<()> {
        self.verify_expected_head(worktree_path, expected_head)
            .await?;
        let args = build_revert_cli_args(commit_hash, no_commit, mainline);
        self.runner
            .run_writable(worktree_path, &args, None, None)
            .await
            .map(|_| ())
    }

    pub async fn amend_last_commit(
        &self,
        worktree_path: &Path,
        new_message: &str,
        expected_head: Option<&str>,
    ) -> Result<()> {
        self.verify_expected_head(worktree_path, expected_head)
            .await?;
        self.runner
            .run_writable(
                worktree_path,
                &["commit", "--amend", "-m", new_message],
                None,
                None,
            )
            .await
            .map(|_| ())
    }

    pub async fn undo_last_commit(
        &self,
        worktree_path: &Path,
        unstage: bool,
        expected_head: Option<&str>,
    ) -> Result<()> {
        self.verify_expected_head(worktree_path, expected_head)
            .await?;
        if self
            .runner
            .run_readonly(worktree_path, &["rev-parse", "--verify", "HEAD~1"], None)
            .await
            .is_err()
        {
            return Err(GitNestError::Git {
                code: "ROOT_COMMIT_UNDO_BLOCKED".into(),
                message: "初始提交没有父提交，无法撤销。".into(),
                stderr: None,
            });
        }
        let flag = if unstage { "--mixed" } else { "--soft" };
        self.runner
            .run_writable(worktree_path, &["reset", flag, "HEAD~1"], None, None)
            .await
            .map(|_| ())
    }

    pub async fn read_workflow_message(&self, worktree_path: &Path) -> Result<Option<String>> {
        let Some(git_dir) = resolve_git_dir(worktree_path) else {
            return Ok(None);
        };
        for path in [
            git_dir.join("MERGE_MSG"),
            git_dir.join("rebase-merge").join("message"),
            git_dir.join("SQUASH_MSG"),
        ] {
            if path.is_file()
                && let Ok(c) = tokio::fs::read_to_string(&path).await
                && !c.trim().is_empty()
            {
                return Ok(Some(c.trim().to_string()));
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
        if kind == WorkflowKind::Am {
            return Err(GitNestError::Git {
                code: "AM_TERMINAL_ONLY".into(),
                message: "检测到 git am 补丁应用进行中，请在终端中继续或中止操作。".into(),
                stderr: None,
            });
        }
        let cmd = match kind {
            WorkflowKind::Merge => "merge",
            WorkflowKind::RebaseInteractive | WorkflowKind::RebaseApply => "rebase",
            WorkflowKind::CherryPick => "cherry-pick",
            WorkflowKind::Revert => "revert",
            WorkflowKind::Bisect => "bisect",
            _ => {
                return Err(GitNestError::Git {
                    code: "NO_ACTIVE_WORKFLOW".into(),
                    message: "当前没有进行中的合并或变基流程".into(),
                    stderr: None,
                });
            }
        };
        if kind == WorkflowKind::Bisect {
            let sub = match action {
                WorkflowAction::Abort => "reset",
                WorkflowAction::Skip => "skip",
                _ => "good",
            };
            return self
                .runner
                .run_writable(worktree_path, &["bisect", sub], None, None)
                .await
                .map(|_| ());
        }
        if action == WorkflowAction::KeepEmpty {
            if kind == WorkflowKind::RebaseApply {
                return Err(GitNestError::Git {
                    code: "KEEP_EMPTY_UNSUPPORTED".into(),
                    message: "此重放方式仅支持跳过空提交；如需保留，请在终端处理。".into(),
                    stderr: None,
                });
            }
            let args: &[&str] = if matches!(kind, WorkflowKind::CherryPick | WorkflowKind::Revert) {
                &["commit", "--allow-empty", "--no-edit"]
            } else {
                &["rebase", "--continue"]
            };
            return self
                .runner
                .run_writable_with_env(
                    worktree_path,
                    args,
                    None,
                    &[
                        ("GIT_EDITOR", ":"),
                        ("GIT_SEQUENCE_EDITOR", ":"),
                        ("GIT_MERGE_AUTOEDIT", "no"),
                    ],
                    None,
                )
                .await
                .map(|_| ());
        }
        let flag = match action {
            WorkflowAction::Continue | WorkflowAction::KeepEmpty => "--continue",
            WorkflowAction::Skip => "--skip",
            WorkflowAction::Abort => "--abort",
        };
        if flag == "--continue" {
            if let Some(msg) = message.map(str::trim).filter(|m| !m.is_empty())
                && let Some(git_dir) = resolve_git_dir(worktree_path)
            {
                let msg_path = if matches!(
                    kind,
                    WorkflowKind::RebaseInteractive | WorkflowKind::RebaseApply
                ) {
                    git_dir.join("rebase-merge").join("message")
                } else {
                    git_dir.join("MERGE_MSG")
                };
                if msg_path.parent().is_some_and(Path::is_dir) {
                    let _ = tokio::fs::write(&msg_path, format!("{msg}\n").as_bytes()).await;
                }
            }
            return self
                .runner
                .run_writable_with_env(
                    worktree_path,
                    &[cmd, "--continue"],
                    None,
                    &[
                        ("GIT_EDITOR", ":"),
                        ("GIT_SEQUENCE_EDITOR", ":"),
                        ("GIT_MERGE_AUTOEDIT", "no"),
                    ],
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
}

fn is_unborn_head_err(err: &GitNestError) -> bool {
    let msg = err.to_string().to_lowercase();
    msg.contains("does not have any commits yet")
        || msg.contains("unknown revision")
        || msg.contains("bad default revision")
}

fn normalize_date_bound(raw: Option<&str>, is_end_of_day: bool) -> Option<String> {
    let s = raw.map(str::trim).filter(|v| !v.is_empty())?;
    if s.len() == 10 && s.as_bytes().get(4) == Some(&b'-') && s.as_bytes().get(7) == Some(&b'-') {
        Some(format!(
            "{s} {}",
            if is_end_of_day {
                "23:59:59"
            } else {
                "00:00:00"
            }
        ))
    } else {
        Some(s.to_string())
    }
}

fn post_process_stash_commits(
    commits: &mut Vec<CommitSummary>,
    stash_map: &HashMap<String, String>,
) {
    for c in commits.iter_mut() {
        if let Some(sr) = stash_map.get(&c.hash) {
            c.is_stash = true;
            c.stash_ref = Some(sr.clone());
            for r in &mut c.refs {
                if r == "refs/stash" || r == "stash" {
                    *r = sr.clone();
                }
            }
            if !c.refs.iter().any(|r| r == sr) {
                c.refs.insert(0, sr.clone());
            }
        }
    }
    let mut helpers = HashSet::new();
    for c in commits.iter() {
        if c.is_stash {
            helpers.extend(c.parent_hashes.iter().skip(1).cloned());
        } else if c.subject.starts_with("index on ") || c.subject.starts_with("untracked files on ")
        {
            helpers.insert(c.hash.clone());
        }
    }
    commits.retain(|c| !helpers.contains(&c.hash));
    for c in commits.iter_mut().filter(|c| c.is_stash) {
        c.parent_hashes.retain(|ph| !helpers.contains(ph));
    }
}

pub fn build_merge_cli_args(target_ref: &str, mode: MergeMode, no_commit: bool) -> Vec<String> {
    let mut args = vec!["merge".to_string()];
    match mode {
        MergeMode::FastForward => args.extend(if no_commit {
            vec!["--no-commit".into(), "--no-ff".into()]
        } else {
            vec!["--no-edit".into()]
        }),
        MergeMode::NoFf => {
            args.push("--no-ff".into());
            args.push(if no_commit {
                "--no-commit".into()
            } else {
                "--no-edit".into()
            });
        }
        MergeMode::Squash => args.push("--squash".into()),
    }
    args.push(target_ref.to_string());
    args
}

pub fn build_rebase_cli_args(target_ref: &str, rebase_merges: bool) -> Vec<String> {
    let mut args = vec!["rebase".into(), "--no-update-refs".into()];
    if rebase_merges {
        args.push("--rebase-merges".into());
    }
    args.push(target_ref.into());
    args
}

pub fn build_cherry_pick_cli_args(
    commit_hash: &str,
    no_commit: bool,
    record_origin: bool,
    mainline: Option<u32>,
) -> Vec<String> {
    let mut args = vec!["cherry-pick".into()];
    if no_commit {
        args.push("--no-commit".into());
    } else if record_origin {
        args.push("-x".into());
    }
    if let Some(m) = mainline.filter(|v| *v > 0) {
        args.extend(["-m".into(), m.to_string()]);
    }
    args.push(commit_hash.into());
    args
}

pub fn build_revert_cli_args(
    commit_hash: &str,
    no_commit: bool,
    mainline: Option<u32>,
) -> Vec<String> {
    let mut args = vec![
        "revert".into(),
        if no_commit {
            "--no-commit".into()
        } else {
            "--no-edit".into()
        },
    ];
    if let Some(m) = mainline.filter(|v| *v > 0) {
        args.extend(["-m".into(), m.to_string()]);
    }
    args.push(commit_hash.into());
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_legacy_merge_rebase_cherry_pick_and_revert_flags() {
        assert_eq!(
            build_merge_cli_args("feature/a", MergeMode::FastForward, true),
            vec!["merge", "--no-commit", "--no-ff", "feature/a"]
        );
        assert_eq!(
            build_merge_cli_args("feature/a", MergeMode::Squash, true),
            vec!["merge", "--squash", "feature/a"]
        );
        assert_eq!(
            build_rebase_cli_args("origin/main", true),
            vec![
                "rebase",
                "--no-update-refs",
                "--rebase-merges",
                "origin/main"
            ]
        );
        assert_eq!(
            build_cherry_pick_cli_args("abc1234", false, true, Some(2)),
            vec!["cherry-pick", "-x", "-m", "2", "abc1234"]
        );
        assert_eq!(
            build_cherry_pick_cli_args("abc1234", true, true, None),
            vec!["cherry-pick", "--no-commit", "abc1234"]
        );
        assert_eq!(
            build_revert_cli_args("def5678", false, Some(1)),
            vec!["revert", "--no-edit", "-m", "1", "def5678"]
        );
    }
}
