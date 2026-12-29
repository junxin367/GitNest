use chrono::Utc;
use gitnest_core::{
    BranchInfo, ChangeKind, ChangedPath, CommitDetail, CommitFileStat, CommitSummary,
    RepositoryStatusSnapshot, StashEntry, WorkflowKind, WorkflowProgress,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct ParsedWorktreeEntry {
    pub path: PathBuf,
    pub head: String,
    pub branch: Option<String>,
    pub is_bare: bool,
    pub is_detached: bool,
    pub is_locked: bool,
    pub lock_reason: Option<String>,
    pub is_prunable: bool,
    pub prune_reason: Option<String>,
}

/// 解析关联工作树 `.git` 文件或主工作树 `.git` 目录
pub fn resolve_git_dir(worktree_path: &Path) -> Option<PathBuf> {
    let dot_git = worktree_path.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    let content = std::fs::read_to_string(&dot_git).ok()?;
    let line = content.lines().next()?.trim_end_matches('\r');
    let raw = line.strip_prefix("gitdir:")?.trim();
    let parsed = PathBuf::from(raw);
    Some(if parsed.is_absolute() {
        parsed
    } else {
        worktree_path.join(parsed)
    })
}

/// 检测 Merge / Rebase / Cherry-pick / Revert 实时步骤与冲突上下文
pub fn detect_workflow_progress(git_dir: &Path) -> WorkflowProgress {
    let read_trimmed = |rel: &str| -> Option<String> {
        std::fs::read_to_string(git_dir.join(rel))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let first_line = |rel: &str| -> Option<String> {
        read_trimmed(rel).and_then(|s| {
            s.lines()
                .map(str::trim)
                .find(|l| !l.is_empty() && !l.starts_with('#'))
                .map(ToString::to_string)
        })
    };

    if git_dir.join("rebase-merge").is_dir() {
        let cur_hash = read_trimmed("rebase-merge/stopped-sha")
            .or_else(|| read_trimmed("rebase-merge/orig-head"));
        return WorkflowProgress {
            kind: WorkflowKind::RebaseInteractive,
            current_step: read_trimmed("rebase-merge/msgnum").and_then(|v| v.parse().ok()),
            total_steps: read_trimmed("rebase-merge/end").and_then(|v| v.parse().ok()),
            head_name: read_trimmed("rebase-merge/head-name")
                .map(|r| r.strip_prefix("refs/heads/").unwrap_or(&r).to_string()),
            onto_commit: read_trimmed("rebase-merge/onto"),
            current_commit_hash: cur_hash,
            current_commit_subject: first_line("rebase-merge/message"),
            can_keep_empty: true,
            ..Default::default()
        };
    }
    if git_dir.join("rebase-apply").is_dir() {
        let is_am = git_dir.join("rebase-apply/applying").exists();
        let kind = if is_am {
            WorkflowKind::Am
        } else {
            WorkflowKind::RebaseApply
        };
        return WorkflowProgress {
            kind,
            current_step: read_trimmed("rebase-apply/next").and_then(|v| v.parse().ok()),
            total_steps: read_trimmed("rebase-apply/last").and_then(|v| v.parse().ok()),
            head_name: read_trimmed("rebase-apply/head-name")
                .map(|r| r.strip_prefix("refs/heads/").unwrap_or(&r).to_string()),
            onto_commit: read_trimmed("rebase-apply/onto"),
            current_commit_hash: read_trimmed("rebase-apply/original-commit"),
            current_commit_subject: first_line("rebase-apply/msg-clean")
                .or_else(|| first_line("rebase-apply/msg")),
            can_keep_empty: false,
            continue_blocked_reason: is_am
                .then(|| "检测到 git am 补丁应用进行中，请在终端中继续或中止操作。".to_string()),
            ..Default::default()
        };
    }
    if let Some(merge_head) = read_trimmed("MERGE_HEAD") {
        let head_hash = merge_head
            .lines()
            .next()
            .map(str::trim)
            .map(ToString::to_string);
        return WorkflowProgress {
            kind: WorkflowKind::Merge,
            onto_commit: head_hash.clone(),
            current_commit_hash: head_hash,
            current_commit_subject: first_line("MERGE_MSG"),
            no_commit_replay: git_dir.join("SQUASH_MSG").exists(),
            ..Default::default()
        };
    }
    if let Some(cp_head) = read_trimmed("CHERRY_PICK_HEAD") {
        return WorkflowProgress {
            kind: WorkflowKind::CherryPick,
            onto_commit: Some(cp_head.clone()),
            current_commit_hash: Some(cp_head),
            current_commit_subject: first_line("MERGE_MSG"),
            can_keep_empty: true,
            ..Default::default()
        };
    }
    if let Some(rev_head) = read_trimmed("REVERT_HEAD") {
        return WorkflowProgress {
            kind: WorkflowKind::Revert,
            onto_commit: Some(rev_head.clone()),
            current_commit_hash: Some(rev_head),
            current_commit_subject: first_line("MERGE_MSG"),
            can_keep_empty: true,
            ..Default::default()
        };
    }
    if git_dir.join("BISECT_LOG").exists() {
        return WorkflowProgress {
            kind: WorkflowKind::Bisect,
            ..Default::default()
        };
    }
    WorkflowProgress::default()
}

/// 解析 `git status --porcelain=v2 --branch -z` 输出
pub fn parse_status_porcelain_v2_z(
    bytes: &[u8],
    repository_id: &str,
    worktree_id: &str,
    workflow: WorkflowProgress,
    recent_commit: Option<CommitSummary>,
    content_version: u64,
) -> RepositoryStatusSnapshot {
    let mut branch: Option<String> = None;
    let mut head = String::new();
    let mut upstream: Option<String> = None;
    let mut ahead: u32 = 0;
    let mut behind: u32 = 0;
    let mut staged: u32 = 0;
    let mut unstaged: u32 = 0;
    let mut untracked: u32 = 0;
    let mut conflicted: u32 = 0;
    let mut changes = Vec::new();

    let mut iter = bytes.split(|&b| b == 0);
    while let Some(raw) = iter.next() {
        if raw.is_empty() {
            continue;
        }
        let rec = String::from_utf8_lossy(raw);
        let rec = rec.trim_end_matches(['\r', '\n']);

        if let Some(header) = rec.strip_prefix("# ") {
            if let Some(oid) = header.strip_prefix("branch.oid ") {
                head = if oid == "(initial)" {
                    String::new()
                } else {
                    oid.to_string()
                };
            } else if let Some(b) = header.strip_prefix("branch.head ") {
                branch = (b != "(detached)").then(|| b.to_string());
            } else if let Some(up) = header.strip_prefix("branch.upstream ") {
                upstream = Some(up.to_string());
            } else if let Some(ab) = header.strip_prefix("branch.ab ") {
                for token in ab.split_whitespace() {
                    if let Some(a) = token.strip_prefix('+') {
                        ahead = a.parse().unwrap_or(0);
                    } else if let Some(b) = token.strip_prefix('-') {
                        behind = b.parse().unwrap_or(0);
                    }
                }
            }
            continue;
        }

        if let Some(rest) = rec.strip_prefix("1 ") {
            let mut parts = rest.splitn(8, ' ');
            let xy = parts.next().unwrap_or("..");
            for _ in 0..6 {
                let _ = parts.next();
            }
            let Some(path) = parts.next() else { continue };
            let (ix, wt) = split_xy(xy);
            staged += u32::from(ix != ".");
            unstaged += u32::from(wt != ".");
            changes.push(ChangedPath {
                path: path.to_string(),
                original_path: None,
                index_status: ix,
                worktree_status: wt,
                kind: ChangeKind::Ordinary,
                additions: None,
                deletions: None,
                staged_additions: None,
                staged_deletions: None,
                unstaged_additions: None,
                unstaged_deletions: None,
                is_binary: false,
            });
        } else if let Some(rest) = rec.strip_prefix("2 ") {
            let mut parts = rest.splitn(9, ' ');
            let xy = parts.next().unwrap_or("..");
            for _ in 0..7 {
                let _ = parts.next();
            }
            let Some(path) = parts.next() else { continue };
            let orig = iter
                .next()
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .filter(|s| !s.is_empty());
            let (ix, wt) = split_xy(xy);
            staged += u32::from(ix != ".");
            unstaged += u32::from(wt != ".");
            changes.push(ChangedPath {
                path: path.to_string(),
                original_path: orig,
                index_status: ix,
                worktree_status: wt,
                kind: ChangeKind::Renamed,
                additions: None,
                deletions: None,
                staged_additions: None,
                staged_deletions: None,
                unstaged_additions: None,
                unstaged_deletions: None,
                is_binary: false,
            });
        } else if let Some(rest) = rec.strip_prefix("u ") {
            let mut parts = rest.splitn(10, ' ');
            let xy = parts.next().unwrap_or("UU");
            for _ in 0..8 {
                let _ = parts.next();
            }
            let Some(path) = parts.next() else { continue };
            let (ix, wt) = split_xy(xy);
            conflicted += 1;
            changes.push(ChangedPath {
                path: path.to_string(),
                original_path: None,
                index_status: ix,
                worktree_status: wt,
                kind: ChangeKind::Unmerged,
                additions: None,
                deletions: None,
                staged_additions: None,
                staged_deletions: None,
                unstaged_additions: None,
                unstaged_deletions: None,
                is_binary: false,
            });
        } else if let Some(path) = rec.strip_prefix("? ") {
            untracked += 1;
            changes.push(ChangedPath {
                path: path.to_string(),
                original_path: None,
                index_status: "?".to_string(),
                worktree_status: "?".to_string(),
                kind: ChangeKind::Untracked,
                additions: None,
                deletions: None,
                staged_additions: None,
                staged_deletions: None,
                unstaged_additions: None,
                unstaged_deletions: None,
                is_binary: false,
            });
        }
    }

    let mut workflow = workflow;
    if matches!(
        workflow.kind,
        WorkflowKind::RebaseInteractive
            | WorkflowKind::RebaseApply
            | WorkflowKind::CherryPick
            | WorkflowKind::Revert
    ) && staged == 0
        && unstaged == 0
        && conflicted == 0
    {
        workflow.is_empty_replay = true;
    }

    RepositoryStatusSnapshot {
        repository_id: repository_id.to_string(),
        worktree_id: worktree_id.to_string(),
        branch,
        head,
        upstream,
        ahead,
        behind,
        staged,
        unstaged,
        untracked,
        conflicted,
        changes,
        workflow,
        operation_state: None,
        changes_revision: None,
        refresh_pending: false,
        stale: false,
        recent_commit,
        refreshed_at: Utc::now().to_rfc3339(),
        content_version,
        error: None,
    }
}

fn split_xy(xy: &str) -> (String, String) {
    let mut chars = xy.chars();
    let ix = chars.next().unwrap_or('.').to_string();
    let wt = chars.next().unwrap_or('.').to_string();
    (ix, wt)
}

/// 解析 `git worktree list --porcelain -z`
pub fn parse_worktree_list_porcelain_z(bytes: &[u8]) -> Vec<ParsedWorktreeEntry> {
    let mut entries = Vec::new();
    let mut current: Option<ParsedWorktreeEntry> = None;

    for raw in bytes.split(|&b| b == 0) {
        let token = String::from_utf8_lossy(raw);
        let token = token.trim_end_matches(['\r', '\n']);
        if token.is_empty() {
            if let Some(entry) = current.take() {
                entries.push(entry);
            }
            continue;
        }
        if let Some(path) = token.strip_prefix("worktree ") {
            if let Some(prev) = current.take() {
                entries.push(prev);
            }
            current = Some(ParsedWorktreeEntry {
                path: PathBuf::from(path),
                head: String::new(),
                branch: None,
                is_bare: false,
                is_detached: false,
                is_locked: false,
                lock_reason: None,
                is_prunable: false,
                prune_reason: None,
            });
        } else if let Some(entry) = current.as_mut() {
            if let Some(head) = token.strip_prefix("HEAD ") {
                entry.head = head.to_string();
            } else if let Some(branch) = token.strip_prefix("branch ") {
                entry.branch = Some(
                    branch
                        .strip_prefix("refs/heads/")
                        .unwrap_or(branch)
                        .to_string(),
                );
            } else if token == "bare" {
                entry.is_bare = true;
            } else if token == "detached" {
                entry.is_detached = true;
            } else if token == "locked" {
                entry.is_locked = true;
            } else if let Some(reason) = token.strip_prefix("locked ") {
                entry.is_locked = true;
                entry.lock_reason = Some(reason.to_string());
            } else if token == "prunable" {
                entry.is_prunable = true;
            } else if let Some(reason) = token.strip_prefix("prunable ") {
                entry.is_prunable = true;
                entry.prune_reason = Some(reason.to_string());
            }
        }
    }
    if let Some(entry) = current {
        entries.push(entry);
    }
    entries
}

/// 解析 `git log -z`（格式字段以 `\x1f` 分隔，记录以 `\0` 分隔）
pub fn parse_commit_log_z(bytes: &[u8]) -> Vec<CommitSummary> {
    let mut out = Vec::new();
    for raw in bytes.split(|&b| b == 0) {
        if raw.is_empty() {
            continue;
        }
        let text = crate::encoding::decode_git_slice_lossless(raw);
        let parts: Vec<&str> = text.split('\x1f').collect();
        let Some(hash) = parts.first().map(|s| s.trim()).filter(|s| !s.is_empty()) else {
            continue;
        };
        let short_hash = parts.get(1).copied().unwrap_or("").trim().to_string();
        let parents_raw = parts.get(2).copied().unwrap_or("").trim();
        let author_name = parts.get(3).copied().unwrap_or("").trim().to_string();
        let author_email = parts.get(4).copied().unwrap_or("").trim().to_string();
        let authored_at = parts.get(5).copied().unwrap_or("").trim().to_string();
        let (committed_at, refs_raw, subject) = if parts.len() >= 9 {
            (
                Some(parts[6].trim().to_string()).filter(|s| !s.is_empty()),
                parts[7].trim(),
                parts[8..].join("\x1f").trim().to_string(),
            )
        } else {
            (
                None,
                parts.get(6).copied().unwrap_or("").trim(),
                parts.get(7).copied().unwrap_or("").trim().to_string(),
            )
        };

        let parent_hashes: Vec<String> = parents_raw
            .split_whitespace()
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();
        let refs: Vec<String> = refs_raw
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();
        let stash_ref = refs.iter().find_map(|r| {
            if r == "refs/stash" || r == "stash" {
                Some("stash@{0}".to_string())
            } else if r.starts_with("stash@{") {
                Some(r.clone())
            } else {
                None
            }
        });
        let is_stash = stash_ref.is_some()
            || refs
                .iter()
                .any(|r| r.contains("refs/stash") || r == "stash");

        out.push(CommitSummary {
            hash: hash.to_string(),
            short_hash: if short_hash.is_empty() {
                hash.chars().take(7).collect()
            } else {
                short_hash
            },
            subject,
            author_name,
            author_email,
            authored_at,
            committed_at,
            parent_hashes,
            refs,
            is_stash,
            stash_ref,
        });
    }
    out
}

/// 解析 `git for-each-ref` 分支列表
pub fn parse_for_each_ref_branches(
    bytes: &[u8],
    worktree_branches: &HashMap<String, String>,
) -> Vec<BranchInfo> {
    let text = crate::encoding::decode_git_slice_lossless(bytes);
    let mut branches = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split('\x1f');
        let full_ref = parts.next().unwrap_or("");
        let short_name = parts.next().unwrap_or("");
        let head_marker = parts.next().unwrap_or("");
        let oid = parts.next().unwrap_or("");
        let upstream = parts.next().unwrap_or("");
        let track = parts.next().unwrap_or("");
        let subject = parts.next().unwrap_or("");

        if full_ref.ends_with("/HEAD") || short_name.ends_with("/HEAD") {
            continue;
        }
        let is_remote = full_ref.starts_with("refs/remotes/");
        let (ahead, behind) = parse_track_counts(track);

        branches.push(BranchInfo {
            name: short_name.to_string(),
            is_remote,
            is_current: head_marker == "*",
            head_hash: oid.to_string(),
            upstream: (!upstream.is_empty()).then(|| upstream.to_string()),
            ahead,
            behind,
            subject: subject.to_string(),
            full_name: (!full_ref.is_empty()).then(|| full_ref.to_string()),
            checked_out_worktree_path: if !is_remote {
                worktree_branches.get(short_name).cloned()
            } else {
                None
            },
            ..Default::default()
        });
    }
    branches
}

fn parse_track_counts(track: &str) -> (u32, u32) {
    let trimmed = track.trim_matches(['[', ']']);
    let mut ahead = 0;
    let mut behind = 0;
    for seg in trimmed.split(',') {
        let seg = seg.trim();
        if let Some(n) = seg.strip_prefix("ahead ") {
            ahead = n.parse().unwrap_or(0);
        } else if let Some(n) = seg.strip_prefix("behind ") {
            behind = n.parse().unwrap_or(0);
        }
    }
    (ahead, behind)
}

/// 解析 `git stash list -z`
pub fn parse_stash_list_z(bytes: &[u8]) -> Vec<StashEntry> {
    let mut out = Vec::new();
    for raw in bytes.split(|&b| b == 0) {
        if raw.is_empty() {
            continue;
        }
        let text = crate::encoding::decode_git_slice_lossless(raw);
        let mut parts = text.split('\x1f');
        let Some(stash_ref) = parts.next().filter(|s| !s.is_empty()) else {
            continue;
        };
        let hash = parts.next().unwrap_or("").to_string();
        let authored_at = parts.next().unwrap_or("").to_string();
        let subject = parts.next().unwrap_or("").to_string();
        out.push(StashEntry {
            stash_ref: stash_ref.to_string(),
            hash,
            subject,
            authored_at,
            ..Default::default()
        });
    }
    out
}

/// 解析单次提交详情元数据与 `--numstat -z` 文件统计
pub fn parse_commit_detail(meta_bytes: &[u8], numstat_bytes: &[u8]) -> Option<CommitDetail> {
    let meta = crate::encoding::decode_git_slice_lossless(meta_bytes);
    let mut fields = meta.split('\x1f');
    let hash = fields.next()?.trim().to_string();
    if hash.is_empty() {
        return None;
    }
    let short_hash = fields.next().unwrap_or("").trim().to_string();
    let parents_raw = fields.next().unwrap_or("").trim();
    let author_name = fields.next().unwrap_or("").trim().to_string();
    let author_email = fields.next().unwrap_or("").trim().to_string();
    let authored_at = fields.next().unwrap_or("").trim().to_string();
    let committer_name = fields.next().unwrap_or("").trim().to_string();
    let committer_email = fields.next().unwrap_or("").trim().to_string();
    let committed_at = fields.next().unwrap_or("").trim().to_string();
    let refs_raw = fields.next().unwrap_or("").trim();
    let subject = fields.next().unwrap_or("").trim().to_string();
    let body = fields.next().unwrap_or("").trim().to_string();

    let mut files = Vec::new();
    let mut total_additions = 0u32;
    let mut total_deletions = 0u32;
    let mut tokens = numstat_bytes.split(|&b| b == 0).peekable();
    while let Some(raw) = tokens.next() {
        if raw.is_empty() {
            continue;
        }
        let line = String::from_utf8_lossy(raw);
        let mut cols = line.splitn(3, '\t');
        let Some(add_s) = cols.next() else { continue };
        let Some(del_s) = cols.next() else { continue };
        let path_part = cols.next().unwrap_or("");
        let binary = add_s == "-" || del_s == "-";
        let additions = add_s.parse::<u32>().ok();
        let deletions = del_s.parse::<u32>().ok();
        total_additions += additions.unwrap_or(0);
        total_deletions += deletions.unwrap_or(0);

        let path = if path_part.is_empty() {
            let _orig = tokens.next();
            tokens
                .next()
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .unwrap_or_default()
        } else {
            path_part.to_string()
        };
        if !path.is_empty() {
            files.push(CommitFileStat {
                path,
                additions,
                deletions,
                binary,
                status: if binary { "BIN" } else { "MOD" }.to_string(),
            });
        }
    }

    Some(CommitDetail {
        summary: CommitSummary {
            hash,
            short_hash,
            subject,
            author_name,
            author_email,
            authored_at,
            parent_hashes: parents_raw
                .split_whitespace()
                .map(ToString::to_string)
                .collect(),
            refs: refs_raw
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .collect(),
            committed_at: Some(committed_at.clone()),
            is_stash: false,
            ..Default::default()
        },
        committer_name,
        committer_email,
        committed_at,
        body,
        files,
        total_additions,
        total_deletions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_porcelain_v2_status_with_renames_and_conflicts() {
        let sample = b"# branch.oid 9f8e7d6c\0# branch.head feat/gpui\0# branch.upstream origin/feat/gpui\0# branch.ab +3 -1\01 M. N... 100644 100644 100644 aaaa bbbb src/main.rs\02 R. N... 100644 100644 100644 cccc dddd R100 src/new.rs\0src/old.rs\0u UU N... 100644 100644 100644 100644 eeee ffff gggg src/conflict.rs\0? notes.md\0";
        let snap = parse_status_porcelain_v2_z(
            sample,
            "repo_1",
            "wt_1",
            WorkflowProgress::default(),
            None,
            1,
        );
        assert_eq!(snap.branch.as_deref(), Some("feat/gpui"));
        assert_eq!(snap.ahead, 3);
        assert_eq!(snap.behind, 1);
        assert_eq!(snap.staged, 2);
        assert_eq!(snap.unstaged, 0);
        assert_eq!(snap.conflicted, 1);
        assert_eq!(snap.untracked, 1);
        assert_eq!(snap.changes[1].original_path.as_deref(), Some("src/old.rs"));
    }

    #[test]
    fn parses_all_unmerged_conflict_codes() {
        let codes = ["UU", "AA", "DD", "AU", "UA", "DU", "UD"];
        let mut raw = String::new();
        for (i, code) in codes.iter().enumerate() {
            raw.push_str(&format!(
                "u {code} N... 100644 100644 100644 100644 a1 b2 c3 file_{i}.rs\0"
            ));
        }
        let snap = parse_status_porcelain_v2_z(
            raw.as_bytes(),
            "repo_c",
            "wt_c",
            WorkflowProgress::default(),
            None,
            2,
        );
        assert_eq!(snap.conflicted, codes.len() as u32);
        assert_eq!(snap.changes.len(), codes.len());
        for (i, code) in codes.iter().enumerate() {
            assert_eq!(snap.changes[i].kind, ChangeKind::Unmerged);
            assert_eq!(
                format!(
                    "{}{}",
                    snap.changes[i].index_status, snap.changes[i].worktree_status
                ),
                *code
            );
        }
    }

    #[test]
    fn parses_worktree_list_porcelain_z_with_locked_detached_prunable() {
        let sample = b"worktree E:/repos/main\0HEAD 1111111\0branch refs/heads/main\0\0worktree E:/repos/wt-feat\0HEAD 2222222\0detached\0locked review in progress\0\0worktree E:/repos/wt-stale\0HEAD 3333333\0branch refs/heads/old\0prunable gitdir file points to non-existent location\0\0";
        let entries = parse_worktree_list_porcelain_z(sample);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].branch.as_deref(), Some("main"));
        assert!(!entries[0].is_detached);
        assert!(entries[1].is_detached);
        assert!(entries[1].is_locked);
        assert_eq!(
            entries[1].lock_reason.as_deref(),
            Some("review in progress")
        );
        assert!(entries[2].is_prunable);
        assert!(entries[2].prune_reason.is_some());
    }

    #[test]
    fn resolves_linked_worktree_gitdir_and_detects_rebase_and_merge() {
        let temp = std::env::temp_dir().join(format!("gitnest-wt-test-{}", uuid::Uuid::new_v4()));
        let git_dir = temp.join("main-git").join("worktrees").join("feat");
        let wt_dir = temp.join("wt-feat");
        std::fs::create_dir_all(git_dir.join("rebase-merge")).expect("mkdir rebase-merge");
        std::fs::create_dir_all(&wt_dir).expect("mkdir wt");
        std::fs::write(
            wt_dir.join(".git"),
            format!("gitdir: {}\n", git_dir.display()),
        )
        .expect("write .git file");
        std::fs::write(git_dir.join("rebase-merge/msgnum"), "2\n").expect("msgnum");
        std::fs::write(git_dir.join("rebase-merge/end"), "5\n").expect("end");
        std::fs::write(
            git_dir.join("rebase-merge/head-name"),
            "refs/heads/feat/x\n",
        )
        .expect("head-name");

        let resolved = resolve_git_dir(&wt_dir).expect("resolve linked gitdir");
        assert_eq!(resolved, git_dir);
        let wf = detect_workflow_progress(&resolved);
        assert_eq!(wf.kind, WorkflowKind::RebaseInteractive);
        assert_eq!(wf.current_step, Some(2));
        assert_eq!(wf.total_steps, Some(5));
        assert_eq!(wf.head_name.as_deref(), Some("feat/x"));

        std::fs::remove_dir_all(git_dir.join("rebase-merge")).expect("rm rebase");
        std::fs::write(git_dir.join("MERGE_HEAD"), "deadbeef\n").expect("merge head");
        let merge_wf = detect_workflow_progress(&resolved);
        assert_eq!(merge_wf.kind, WorkflowKind::Merge);
        assert_eq!(merge_wf.onto_commit.as_deref(), Some("deadbeef"));

        let _ = std::fs::remove_dir_all(&temp);
    }
}

pub fn parse_diff_numstat_z(
    bytes: &[u8],
) -> std::collections::HashMap<String, (Option<u32>, Option<u32>, bool)> {
    let raw = String::from_utf8_lossy(bytes);
    let mut map = std::collections::HashMap::new();
    let tokens: Vec<&str> = raw.split('\0').collect();
    let mut i = 0;
    while i < tokens.len() {
        let entry = tokens[i];
        if entry.is_empty() {
            i += 1;
            continue;
        }
        let mut parts = entry.splitn(3, '\t');
        let (Some(a_raw), Some(d_raw), Some(p_raw)) = (parts.next(), parts.next(), parts.next())
        else {
            i += 1;
            continue;
        };
        let is_bin = a_raw.trim() == "-" || d_raw.trim() == "-";
        let adds = a_raw.trim().parse::<u32>().ok();
        let dels = d_raw.trim().parse::<u32>().ok();
        let target_path = if p_raw.is_empty() && i + 2 < tokens.len() {
            let new_p = tokens[i + 2];
            i += 3;
            new_p.replace('\\', "/")
        } else {
            i += 1;
            p_raw.replace('\\', "/")
        };
        if !target_path.is_empty() {
            map.insert(target_path, (adds, dels, is_bin));
        }
    }
    map
}
