use crate::client::{
    GitCliAdapter, is_windows_reserved_device_path, resolve_contained_path, to_verbatim_disk_path,
};
use crate::encoding::{
    decode_git_stream_lossless, decode_raw_file_bytes_lossless, is_probably_binary_bytes,
};
use crate::parsers::{parse_commit_log_z, parse_stash_list_z, resolve_git_dir};
use gitnest_core::{
    CommitFileStat, CommitSummary, ConflictDiffBasis, ConflictDiffPreview, DiffMediaPreview,
    FileHistoryEntry, GitIgnoreScope, GitNestError, MediaPreviewKind, Result, StashAction,
    StashEntry, count_conflict_markers,
};
use std::path::Path;

const PATH_BATCH_CHUNK_SIZE: usize = 150;
pub const MAX_MEDIA_PREVIEW_BYTES: u64 = 50 * 1024 * 1024;
pub const MAX_UNTRACKED_TEXT_DIFF_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictWholeFileSide {
    Ours,
    Theirs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnorePreflightPreview {
    pub relative_path: String,
    pub scope: GitIgnoreScope,
    pub summary: String,
    pub ignore_file_path: String,
    pub rule: String,
    pub warnings: Vec<String>,
    pub existing_fingerprint: u64,
}

pub fn escape_gitignore_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 4);
    for (idx, ch) in raw.chars().enumerate() {
        let special =
            matches!(ch, '\\' | '*' | '?' | '[' | ']') || (idx == 0 && matches!(ch, '#' | '!'));
        if special {
            out.push('\\');
        }
        out.push(ch);
    }
    if out.ends_with(' ') {
        let trimmed_len = out.len() - 1;
        out.insert(trimmed_len, '\\');
    }
    out
}

pub fn build_escaped_gitignore_rule(scope: GitIgnoreScope, relative_path: &str) -> Result<String> {
    let clean = relative_path.replace('\\', "/");
    let clean = clean.trim_matches('/');
    if clean.is_empty() {
        return Err(GitNestError::Workspace("忽略目标路径不能为空".into()));
    }
    match scope {
        GitIgnoreScope::ExactFile => {
            let escaped = clean
                .split('/')
                .map(escape_gitignore_segment)
                .collect::<Vec<_>>()
                .join("/");
            Ok(format!("/{escaped}"))
        }
        GitIgnoreScope::ParentDirectory => {
            let Some((dir, _)) = clean.rsplit_once('/') else {
                return Err(GitNestError::Workspace(
                    "根目录文件没有可忽略的父目录".into(),
                ));
            };
            let escaped = dir
                .split('/')
                .map(escape_gitignore_segment)
                .collect::<Vec<_>>()
                .join("/");
            Ok(format!("/{escaped}/"))
        }
        GitIgnoreScope::Extension => {
            let file_name = clean.rsplit('/').next().unwrap_or(clean);
            let Some(dot_ix) = file_name.rfind('.') else {
                return Err(GitNestError::Workspace("此文件没有扩展名".into()));
            };
            if dot_ix == 0 || dot_ix + 1 >= file_name.len() {
                return Err(GitNestError::Workspace("此文件没有扩展名".into()));
            }
            let ext = &file_name[dot_ix + 1..];
            Ok(format!("*.{}", escape_gitignore_segment(ext)))
        }
    }
}

pub fn classify_media_extension(relative_path: &str) -> Option<(MediaPreviewKind, &'static str)> {
    let ext = relative_path
        .rsplit('/')
        .next()
        .unwrap_or(relative_path)
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())?;
    match ext.as_str() {
        "png" => Some((MediaPreviewKind::Image, "image/png")),
        "jpg" | "jpeg" => Some((MediaPreviewKind::Image, "image/jpeg")),
        "gif" => Some((MediaPreviewKind::Image, "image/gif")),
        "webp" => Some((MediaPreviewKind::Image, "image/webp")),
        "bmp" => Some((MediaPreviewKind::Image, "image/bmp")),
        "ico" => Some((MediaPreviewKind::Image, "image/x-icon")),
        "svg" => Some((MediaPreviewKind::Image, "image/svg+xml")),
        "mp4" => Some((MediaPreviewKind::Video, "video/mp4")),
        "webm" => Some((MediaPreviewKind::Video, "video/webm")),
        "mov" => Some((MediaPreviewKind::Video, "video/quicktime")),
        "mp3" => Some((MediaPreviewKind::Audio, "audio/mpeg")),
        "wav" => Some((MediaPreviewKind::Audio, "audio/wav")),
        "ogg" => Some((MediaPreviewKind::Audio, "audio/ogg")),
        "flac" => Some((MediaPreviewKind::Audio, "audio/flac")),
        "m4a" => Some((MediaPreviewKind::Audio, "audio/mp4")),
        _ => None,
    }
}

fn simple_bytes_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

impl GitCliAdapter {
    /// 读取工作区 Unified Git Patch（供 Diff 组件渲染）
    pub async fn read_working_diff_patch(
        &self,
        worktree_path: &Path,
        relative_path: Option<&str>,
        staged: bool,
        untracked: bool,
        context_lines: usize,
    ) -> Result<String> {
        if untracked && let Some(rel) = relative_path {
            return self.synthesize_untracked_patch(worktree_path, rel).await;
        }
        let ctx_arg = format!("-U{context_lines}");
        let mut args: Vec<String> = vec![
            "-c".into(),
            "core.quotepath=false".into(),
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
        Ok(decode_git_stream_lossless(out.stdout))
    }

    /// 单次全仓批量检索已暂存 / 未暂存 Unified Diff 与未跟踪文本内容，避免按文件循环派生上百个 `git.exe` 子进程
    pub async fn search_working_diff_content(
        &self,
        worktree_path: &Path,
        has_staged: bool,
        has_unstaged: bool,
        untracked_paths: &[String],
        query: &str,
    ) -> std::collections::HashMap<String, String> {
        let kw = query.trim().to_lowercase();
        let mut out = std::collections::HashMap::new();
        if kw.is_empty() {
            return out;
        }
        let staged_fut = async {
            if has_staged {
                self.read_working_diff_patch(worktree_path, None, true, false, 1)
                    .await
                    .ok()
            } else {
                None
            }
        };
        let unstaged_fut = async {
            if has_unstaged {
                self.read_working_diff_patch(worktree_path, None, false, false, 1)
                    .await
                    .ok()
            } else {
                None
            }
        };
        let (staged_patch, unstaged_patch) = tokio::join!(staged_fut, unstaged_fut);
        if let Some(ref patch) = staged_patch {
            collect_unified_diff_search_matches("Staged", patch, &kw, &mut out);
        }
        if let Some(ref patch) = unstaged_patch {
            collect_unified_diff_search_matches("Unstaged", patch, &kw, &mut out);
        }
        for rel in untracked_paths.iter().take(150) {
            if classify_media_extension(rel).is_some() {
                continue;
            }
            let Ok(full) = resolve_contained_path(worktree_path, rel) else {
                continue;
            };
            let verbatim = to_verbatim_disk_path(&full);
            let Ok(meta) = tokio::fs::symlink_metadata(&verbatim).await else {
                continue;
            };
            if !meta.is_file() || meta.len() > 1_048_576 {
                continue;
            }
            let Ok(bytes) = tokio::fs::read(&verbatim).await else {
                continue;
            };
            if is_probably_binary_bytes(&bytes) {
                continue;
            }
            let text = decode_raw_file_bytes_lossless(&bytes);
            for line in text.lines() {
                if line.to_lowercase().contains(&kw) {
                    let snippet: String = line.trim().chars().take(64).collect();
                    out.insert(format!("Untracked:{rel}"), snippet);
                    break;
                }
            }
        }
        out
    }

    pub async fn inspect_change_media_preview(
        &self,
        worktree_path: &Path,
        relative_path: &str,
    ) -> Option<DiffMediaPreview> {
        let (media_kind, mime) = classify_media_extension(relative_path)?;
        let Ok(full) = resolve_contained_path(worktree_path, relative_path) else {
            return Some(DiffMediaPreview {
                kind: MediaPreviewKind::Unavailable,
                mime_type: mime.into(),
                byte_size: 0,
                temp_file_path: None,
                error_message: Some("unsupported".into()),
            });
        };
        let verbatim = to_verbatim_disk_path(&full);
        match tokio::fs::symlink_metadata(&verbatim).await {
            Err(_) => Some(DiffMediaPreview {
                kind: MediaPreviewKind::Unavailable,
                mime_type: mime.into(),
                byte_size: 0,
                temp_file_path: None,
                error_message: Some("missing".into()),
            }),
            Ok(meta) if !meta.is_file() => Some(DiffMediaPreview {
                kind: MediaPreviewKind::Unavailable,
                mime_type: mime.into(),
                byte_size: 0,
                temp_file_path: None,
                error_message: Some("unsupported".into()),
            }),
            Ok(meta) if meta.len() > MAX_MEDIA_PREVIEW_BYTES => Some(DiffMediaPreview {
                kind: MediaPreviewKind::Oversized,
                mime_type: mime.into(),
                byte_size: meta.len(),
                temp_file_path: None,
                error_message: Some("too-large".into()),
            }),
            Ok(meta) => Some(DiffMediaPreview {
                kind: media_kind,
                mime_type: mime.into(),
                byte_size: meta.len(),
                temp_file_path: Some(full.to_string_lossy().into_owned()),
                error_message: None,
            }),
        }
    }

    async fn synthesize_untracked_patch(
        &self,
        worktree_path: &Path,
        relative_path: &str,
    ) -> Result<String> {
        let full = resolve_contained_path(worktree_path, relative_path)?;
        let verbatim = to_verbatim_disk_path(&full);
        let meta = tokio::fs::symlink_metadata(&verbatim).await?;
        if meta.len() > MAX_UNTRACKED_TEXT_DIFF_BYTES {
            return Ok(format!(
                "diff --git a/{relative_path} b/{relative_path}\nnew file mode 100644\nBinary files /dev/null and b/{relative_path} differ\n"
            ));
        }
        let bytes = tokio::fs::read(&verbatim).await?;
        if is_probably_binary_bytes(&bytes) {
            return Ok(format!(
                "diff --git a/{relative_path} b/{relative_path}\nnew file mode 100644\nBinary files /dev/null and b/{relative_path} differ\n"
            ));
        }
        let text = decode_raw_file_bytes_lossless(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        let count = lines.len();
        if count == 0 {
            return Ok(format!(
                "diff --git a/{relative_path} b/{relative_path}\nnew file mode 100644\n--- /dev/null\n+++ b/{relative_path}\n"
            ));
        }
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

    /// 读取冲突工作区文件原文
    pub async fn read_conflicted_file(
        &self,
        worktree_path: &Path,
        relative_path: &str,
    ) -> Result<String> {
        let full = resolve_contained_path(worktree_path, relative_path)?;
        let verbatim = to_verbatim_disk_path(&full);
        let bytes = tokio::fs::read(&verbatim).await?;
        Ok(decode_raw_file_bytes_lossless(&bytes))
    }

    fn synthesize_deleted_blob_patch(rel: &str, bytes: &[u8]) -> String {
        if is_probably_binary_bytes(bytes) {
            return format!(
                "diff --git a/{rel} b/{rel}\ndeleted file mode 100644\nBinary files a/{rel} and /dev/null differ\n"
            );
        }
        let text = decode_raw_file_bytes_lossless(bytes);
        let lines: Vec<&str> = text.lines().collect();
        let count = lines.len();
        if count == 0 {
            return format!(
                "diff --git a/{rel} b/{rel}\ndeleted file mode 100644\n--- a/{rel}\n+++ /dev/null\n"
            );
        }
        let mut patch = format!(
            "diff --git a/{rel} b/{rel}\ndeleted file mode 100644\n--- a/{rel}\n+++ /dev/null\n@@ -1,{count} +0,0 @@\n"
        );
        for line in lines {
            patch.push('-');
            patch.push_str(line);
            patch.push('\n');
        }
        patch
    }

    /// 构建冲突文件标准 Unified Diff 预览（兼容含冲突标记、外部编辑器已保存待标记解决、双侧新增及删除/修改冲突）
    pub async fn read_conflict_diff_preview(
        &self,
        worktree_path: &Path,
        relative_path: &str,
        context_lines: usize,
    ) -> Result<ConflictDiffPreview> {
        let full = resolve_contained_path(worktree_path, relative_path)?;
        let verbatim = to_verbatim_disk_path(&full);
        let rel = relative_path.replace('\\', "/");
        let ctx_arg = format!("--unified={context_lines}");

        let (exists_on_disk, marker_count) = match tokio::fs::read(&verbatim).await {
            Ok(bytes) => {
                let cnt = if is_probably_binary_bytes(&bytes) {
                    0
                } else {
                    count_conflict_markers(&decode_raw_file_bytes_lossless(&bytes))
                };
                (true, cnt)
            }
            Err(_) => (false, 0),
        };

        if exists_on_disk
            && let Ok(out) = self
                .runner
                .run_readonly(
                    worktree_path,
                    &[
                        "diff",
                        "--no-color",
                        "--no-ext-diff",
                        "--src-prefix=a/",
                        "--dst-prefix=b/",
                        &ctx_arg,
                        "HEAD",
                        "--",
                        &rel,
                    ],
                    None,
                )
                .await
        {
            let patch = decode_git_stream_lossless(out.stdout);
            if !patch.trim().is_empty() {
                return Ok(ConflictDiffPreview {
                    patch,
                    marker_count,
                    basis: ConflictDiffBasis::WorkingVsOurs,
                });
            }
        }

        let s2 = format!(":2:{rel}");
        let s3 = format!(":3:{rel}");
        if let Ok(out) = self
            .runner
            .run_readonly(
                worktree_path,
                &[
                    "diff",
                    "--no-color",
                    "--no-ext-diff",
                    "--src-prefix=a/",
                    "--dst-prefix=b/",
                    &ctx_arg,
                    &s2,
                    &s3,
                ],
                None,
            )
            .await
        {
            let patch = decode_git_stream_lossless(out.stdout);
            if !patch.trim().is_empty() {
                return Ok(ConflictDiffPreview {
                    patch,
                    marker_count,
                    basis: ConflictDiffBasis::OursVsTheirs,
                });
            }
        }

        if exists_on_disk {
            let patch = self.synthesize_untracked_patch(worktree_path, &rel).await?;
            return Ok(ConflictDiffPreview {
                patch,
                marker_count,
                basis: ConflictDiffBasis::WholeFileSnapshot,
            });
        }

        for stage in [2u8, 3, 1] {
            let spec = format!(":{stage}:{rel}");
            if let Ok(out) = self
                .runner
                .run_readonly(worktree_path, &["cat-file", "blob", &spec], None)
                .await
            {
                return Ok(ConflictDiffPreview {
                    patch: Self::synthesize_deleted_blob_patch(&rel, &out.stdout),
                    marker_count: 0,
                    basis: ConflictDiffBasis::WholeFileSnapshot,
                });
            }
        }

        Ok(ConflictDiffPreview {
            patch: String::new(),
            marker_count: 0,
            basis: ConflictDiffBasis::WholeFileSnapshot,
        })
    }

    /// 将冲突解决结果写回磁盘并自动 `git add` 标记已解决
    pub async fn write_resolved_conflict_and_stage(
        &self,
        worktree_path: &Path,
        relative_path: &str,
        resolved_content: &str,
    ) -> Result<()> {
        let full = resolve_contained_path(worktree_path, relative_path)?;
        let verbatim = to_verbatim_disk_path(&full);
        tokio::fs::write(&verbatim, resolved_content.as_bytes()).await?;
        self.stage_paths(worktree_path, &[relative_path.to_string()])
            .await
    }

    /// 整文件级冲突解决（采用当前分支 Ours `:2:` 或采用传入分支 Theirs `:3:`，兼容修改/删除冲突）
    pub async fn resolve_conflict_whole_file(
        &self,
        worktree_path: &Path,
        relative_path: &str,
        side: ConflictWholeFileSide,
    ) -> Result<()> {
        let _ = resolve_contained_path(worktree_path, relative_path)?;
        let (stage_num, checkout_flag) = match side {
            ConflictWholeFileSide::Ours => (2, "--ours"),
            ConflictWholeFileSide::Theirs => (3, "--theirs"),
        };
        let stage_spec = format!(":{stage_num}:{relative_path}");
        let stage_exists = self
            .runner
            .run_readonly(worktree_path, &["cat-file", "-e", &stage_spec], None)
            .await
            .is_ok();
        if stage_exists {
            self.runner
                .run_writable(
                    worktree_path,
                    &["checkout", checkout_flag, "--", relative_path],
                    None,
                    None,
                )
                .await?;
            self.stage_paths(worktree_path, &[relative_path.to_string()])
                .await
        } else {
            self.runner
                .run_writable(
                    worktree_path,
                    &["rm", "--force", "--ignore-unmatch", "--", relative_path],
                    None,
                    None,
                )
                .await
                .map(|_| ())
        }
    }

    /// 兼容旧调用签名的单文件历史读取
    pub async fn read_file_history(
        &self,
        worktree_path: &Path,
        relative_path: &str,
        limit: usize,
    ) -> Result<Vec<FileHistoryEntry>> {
        let (_, entries, _) = self
            .read_file_history_page(worktree_path, relative_path, 0, limit)
            .await?;
        Ok(entries)
    }

    /// 分页跨重命名读取单文件提交历史（锚定完整 HEAD revision，每次 50 条）
    pub async fn read_file_history_page(
        &self,
        worktree_path: &Path,
        relative_path: &str,
        offset: usize,
        limit: usize,
    ) -> Result<(String, Vec<FileHistoryEntry>, bool)> {
        let Ok(head_out) = self
            .runner
            .run_readonly(worktree_path, &["rev-parse", "--verify", "HEAD"], None)
            .await
        else {
            return Ok(("HEAD".into(), Vec::new(), false));
        };
        let revision = String::from_utf8_lossy(&head_out.stdout).trim().to_string();
        if revision.is_empty() {
            return Ok(("HEAD".into(), Vec::new(), false));
        }

        let fetch_n = limit.max(1) + 1;
        let format = "--pretty=format:\x1e%H\x1f%h\x1f%P\x1f%an\x1f%ae\x1f%aI\x1f%D\x1f%s";
        let args = [
            "log".to_string(),
            "--follow".to_string(),
            "--name-status".to_string(),
            "-z".to_string(),
            format!("--skip={offset}"),
            format!("-n{fetch_n}"),
            format.to_string(),
            revision.clone(),
            "--".to_string(),
            relative_path.to_string(),
        ];
        let out = self.runner.run_readonly(worktree_path, &args, None).await?;
        let mut entries = parse_followed_file_history_z(&out.stdout, relative_path);
        if entries.is_empty() && offset == 0 {
            let fallback_fmt = "--pretty=format:%H\x1f%h\x1f%P\x1f%an\x1f%ae\x1f%aI\x1f%D\x1f%s";
            let fb_out = self
                .runner
                .run_readonly(
                    worktree_path,
                    &[
                        "log",
                        "--follow",
                        "-z",
                        &format!("-n{fetch_n}"),
                        fallback_fmt,
                        &revision,
                        "--",
                        relative_path,
                    ],
                    None,
                )
                .await?;
            entries = parse_commit_log_z(&fb_out.stdout)
                .into_iter()
                .map(|commit| FileHistoryEntry {
                    commit,
                    file_path: relative_path.to_string(),
                    previous_path: None,
                })
                .collect();
        }
        let has_more = entries.len() > limit;
        if has_more {
            entries.truncate(limit);
        }
        Ok((revision, entries, has_more))
    }

    /// 读取单文件历史中某次提交的差异 Patch
    pub async fn read_file_commit_diff(
        &self,
        worktree_path: &Path,
        commit_hash: &str,
        file_path: &str,
        previous_path: Option<&str>,
    ) -> Result<String> {
        let mut args = vec![
            "show".to_string(),
            "--format=".to_string(),
            "--find-renames".to_string(),
            "--no-ext-diff".to_string(),
            "--src-prefix=a/".to_string(),
            "--dst-prefix=b/".to_string(),
            "-U3".to_string(),
            commit_hash.to_string(),
            "--".to_string(),
            file_path.to_string(),
        ];
        if let Some(prev) = previous_path.filter(|p| !p.is_empty() && *p != file_path) {
            args.push(prev.to_string());
        }
        let out = self.runner.run_readonly(worktree_path, &args, None).await?;
        Ok(decode_git_stream_lossless(out.stdout))
    }

    pub async fn read_stashes(&self, worktree_path: &Path) -> Result<Vec<StashEntry>> {
        let fmt = "--pretty=format:%gd\x1f%H\x1f%aI\x1f%gs";
        let out = self
            .runner
            .run_readonly(worktree_path, &["stash", "list", "-z", fmt], None)
            .await?;
        Ok(parse_stash_list_z(&out.stdout))
    }

    pub async fn read_stash_files(
        &self,
        worktree_path: &Path,
        stash_ref: &str,
    ) -> Result<Vec<CommitFileStat>> {
        let out = self
            .runner
            .run_readonly(
                worktree_path,
                &["stash", "show", "--numstat", "-u", "-z", stash_ref],
                None,
            )
            .await;
        let out = match out {
            Ok(o) => o,
            Err(_) => {
                self.runner
                    .run_readonly(
                        worktree_path,
                        &["stash", "show", "--numstat", "-z", stash_ref],
                        None,
                    )
                    .await?
            }
        };
        Ok(parse_numstat_z(&out.stdout))
    }

    pub async fn read_stash_patch(&self, worktree_path: &Path, stash_ref: &str) -> Result<String> {
        let out = match self
            .runner
            .run_readonly(
                worktree_path,
                &["stash", "show", "-p", "-u", stash_ref],
                None,
            )
            .await
        {
            Ok(o) => o,
            Err(_) => {
                self.runner
                    .run_readonly(worktree_path, &["stash", "show", "-p", stash_ref], None)
                    .await?
            }
        };
        Ok(decode_git_stream_lossless(out.stdout))
    }

    pub async fn stage_paths(&self, worktree_path: &Path, paths: &[String]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        for chunk in paths.chunks(PATH_BATCH_CHUNK_SIZE) {
            let mut args = vec!["add".to_string(), "-A".to_string(), "--".to_string()];
            args.extend(chunk.iter().cloned());
            self.runner
                .run_writable(worktree_path, &args, None, None)
                .await?;
        }
        Ok(())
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
        let mut head_exists = true;
        for chunk in paths.chunks(PATH_BATCH_CHUNK_SIZE) {
            if head_exists {
                let mut args = vec![
                    "restore".to_string(),
                    "--staged".to_string(),
                    "--".to_string(),
                ];
                args.extend(chunk.iter().cloned());
                if self
                    .runner
                    .run_writable(worktree_path, &args, None, None)
                    .await
                    .is_ok()
                {
                    continue;
                }
                head_exists = false;
            }
            let mut fallback = vec![
                "rm".to_string(),
                "--cached".to_string(),
                "-r".to_string(),
                "--ignore-unmatch".to_string(),
                "--".to_string(),
            ];
            fallback.extend(chunk.iter().cloned());
            self.runner
                .run_writable(worktree_path, &fallback, None, None)
                .await?;
        }
        Ok(())
    }

    pub async fn unstage_all(&self, worktree_path: &Path) -> Result<()> {
        if self
            .runner
            .run_writable(worktree_path, &["reset"], None, None)
            .await
            .is_err()
        {
            self.runner
                .run_writable(
                    worktree_path,
                    &["rm", "--cached", "-r", "--ignore-unmatch", "--", "."],
                    None,
                    None,
                )
                .await?;
        }
        Ok(())
    }

    pub async fn discard_paths(
        &self,
        worktree_path: &Path,
        tracked: &[String],
        untracked: &[String],
    ) -> Result<()> {
        for chunk in tracked.chunks(PATH_BATCH_CHUNK_SIZE) {
            let mut args = vec![
                "restore".to_string(),
                "--source=HEAD".to_string(),
                "--staged".to_string(),
                "--worktree".to_string(),
                "--".to_string(),
            ];
            args.extend(chunk.iter().cloned());
            self.runner
                .run_writable(worktree_path, &args, None, None)
                .await?;
        }

        // 原生逐字路径直接移除未跟踪文件/目录（无需启动 ~90ms git clean 子进程，同时原生兼容 CON/NUL 等 Windows 保留设备名）
        for rel in untracked {
            if let Err(native_err) = remove_untracked_worktree_entry(worktree_path, rel) {
                if is_windows_reserved_device_path(rel) {
                    return Err(native_err);
                }
                let args = [
                    "clean".to_string(),
                    "-f".to_string(),
                    "-d".to_string(),
                    "--".to_string(),
                    rel.clone(),
                ];
                self.runner
                    .run_writable(worktree_path, &args, None, None)
                    .await?;
            }
        }
        Ok(())
    }

    pub async fn create_commit(
        &self,
        worktree_path: &Path,
        subject: &str,
        body: Option<&str>,
    ) -> Result<String> {
        let mut args = vec![
            "commit".to_string(),
            "-m".to_string(),
            subject.trim().to_string(),
        ];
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
        self.stash_mutate_checked(worktree_path, stash_ref, None, action)
            .await
    }

    pub async fn stash_mutate_checked(
        &self,
        worktree_path: &Path,
        stash_ref: &str,
        expected_hash: Option<&str>,
        action: StashAction,
    ) -> Result<()> {
        if let Some(exp) = expected_hash.filter(|s| !s.trim().is_empty()) {
            let rev = self
                .runner
                .run_readonly(worktree_path, &["rev-parse", "--verify", stash_ref], None)
                .await?;
            let actual = String::from_utf8_lossy(&rev.stdout).trim().to_string();
            if actual != exp {
                return Err(GitNestError::Git {
                    code: "STASH_HASH_MISMATCH".into(),
                    message: format!("储藏列表已变化（{stash_ref} 哈希不再匹配），请刷新后重试。"),
                    stderr: None,
                });
            }
        }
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

    pub async fn preflight_ignore_rule(
        &self,
        worktree_path: &Path,
        relative_path: &str,
        scope: GitIgnoreScope,
    ) -> Result<IgnorePreflightPreview> {
        let full = resolve_contained_path(worktree_path, relative_path)?;
        let verbatim = to_verbatim_disk_path(&full);
        if tokio::fs::symlink_metadata(&verbatim).await.is_err() {
            return Err(GitNestError::Workspace(format!(
                "目标文件不存在或已被移除：{relative_path}"
            )));
        }
        let rule = build_escaped_gitignore_rule(scope, relative_path)?;
        let ignore_path = worktree_path.join(".gitignore");
        let existing_bytes = tokio::fs::read(&ignore_path).await.unwrap_or_default();
        let existing_text = String::from_utf8_lossy(&existing_bytes);
        let already_exists = existing_text.lines().any(|line| line.trim() == rule);

        let summary = match scope {
            GitIgnoreScope::ExactFile => format!("忽略当前工作区中的单个文件：{relative_path}"),
            GitIgnoreScope::ParentDirectory => {
                let dir = relative_path
                    .replace('\\', "/")
                    .rsplit_once('/')
                    .map_or("", |(d, _)| d)
                    .to_string();
                format!("忽略所在目录及其下所有未跟踪文件：{dir}/")
            }
            GitIgnoreScope::Extension => {
                format!("忽略所有同扩展名文件：{rule}")
            }
        };

        let mut warnings = Vec::new();
        if already_exists {
            warnings.push("根 .gitignore 中已包含相同规则，确认后将保持幂等不重复追加。".into());
        }
        let clean = relative_path.replace('\\', "/");
        let segments: Vec<&str> = clean.split('/').collect();
        if segments.len() > 1 {
            let mut accum = worktree_path.to_path_buf();
            let mut rel_accum = String::new();
            for seg in &segments[..segments.len() - 1] {
                accum.push(seg);
                if !rel_accum.is_empty() {
                    rel_accum.push('/');
                }
                rel_accum.push_str(seg);
                if tokio::fs::metadata(accum.join(".gitignore")).await.is_ok() {
                    warnings.push(format!(
                        "检测到子目录存在嵌套 {rel_accum}/.gitignore，其中若有负向规则（!）可能覆盖根 .gitignore。"
                    ));
                }
            }
        }

        Ok(IgnorePreflightPreview {
            relative_path: clean,
            scope,
            summary,
            ignore_file_path: ".gitignore".into(),
            rule,
            warnings,
            existing_fingerprint: simple_bytes_hash(&existing_bytes),
        })
    }

    pub async fn append_ignore_rule(
        &self,
        worktree_path: &Path,
        relative_path: &str,
        scope: GitIgnoreScope,
        target_file: gitnest_core::IgnoreTargetFile,
    ) -> Result<String> {
        let rule = build_escaped_gitignore_rule(scope, relative_path)?;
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
}

fn unquote_git_header_path(raw: &str) -> String {
    let trimmed = raw.trim_end_matches('\r').trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        trimmed[1..trimmed.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
    } else {
        trimmed.to_string()
    }
}

pub fn collect_unified_diff_search_matches(
    section_prefix: &str,
    unified_patch: &str,
    query_lower: &str,
    out: &mut std::collections::HashMap<String, String>,
) {
    if query_lower.is_empty() {
        return;
    }
    let mut current_path: Option<String> = None;
    let mut old_header_path: Option<String> = None;
    let mut in_hunk = false;
    let mut matched_current = false;

    for raw_line in unified_patch.lines() {
        let line = raw_line.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix("diff --git ") {
            in_hunk = false;
            matched_current = false;
            old_header_path = None;
            current_path = rest
                .rsplit_once(" b/")
                .map(|(_, b)| unquote_git_header_path(b))
                .filter(|p| !p.is_empty());
            continue;
        }
        if !in_hunk {
            if let Some(rest) = line.strip_prefix("--- ") {
                let clean = unquote_git_header_path(rest);
                if clean != "/dev/null" {
                    old_header_path = Some(
                        clean
                            .strip_prefix("a/")
                            .unwrap_or(clean.as_str())
                            .to_string(),
                    );
                }
            } else if let Some(rest) = line.strip_prefix("+++ ") {
                let clean = unquote_git_header_path(rest);
                if clean == "/dev/null" {
                    if old_header_path.is_some() {
                        current_path = old_header_path.clone();
                    }
                } else {
                    current_path = Some(
                        clean
                            .strip_prefix("b/")
                            .unwrap_or(clean.as_str())
                            .to_string(),
                    );
                }
            } else if line.starts_with("@@ ") {
                in_hunk = true;
            }
            continue;
        }
        if matched_current {
            continue;
        }
        if (line.starts_with('+') || line.starts_with('-') || line.starts_with(' '))
            && let Some(ref rel) = current_path
        {
            if classify_media_extension(rel).is_some() {
                matched_current = true;
                continue;
            }
            let content = &line[1..];
            if content.to_lowercase().contains(query_lower) {
                let snippet: String = content.trim().chars().take(64).collect();
                out.insert(format!("{section_prefix}:{rel}"), snippet);
                matched_current = true;
            }
        }
    }
}

fn parse_numstat_z(raw: &[u8]) -> Vec<CommitFileStat> {
    let text = String::from_utf8_lossy(raw);
    let mut tokens = text.split('\0').peekable();
    let mut out = Vec::new();
    while let Some(tok) = tokens.next() {
        let tok = tok.trim_matches(|c| c == '\n' || c == '\r');
        if tok.is_empty() {
            continue;
        }
        let mut parts = tok.splitn(3, '\t');
        let Some(add_s) = parts.next() else {
            continue;
        };
        let Some(del_s) = parts.next() else {
            continue;
        };
        let Some(path_part) = parts.next() else {
            continue;
        };
        let binary = add_s.trim() == "-" || del_s.trim() == "-";
        let additions = (!binary).then(|| add_s.trim().parse::<u32>().unwrap_or(0));
        let deletions = (!binary).then(|| del_s.trim().parse::<u32>().unwrap_or(0));
        let path = if path_part.is_empty() {
            let _old = tokens.next().unwrap_or_default();
            tokens.next().unwrap_or_default().to_string()
        } else {
            path_part.to_string()
        };
        if !path.is_empty() {
            out.push(CommitFileStat {
                path,
                additions,
                deletions,
                binary,
                status: "M".into(),
            });
        }
    }
    out
}

fn parse_followed_file_history_z(raw: &[u8], default_path: &str) -> Vec<FileHistoryEntry> {
    let text = String::from_utf8_lossy(raw);
    let mut out = Vec::new();
    for record in text.split('\x1e') {
        let record = record.trim_matches(|c| c == '\0' || c == '\n' || c == '\r');
        if record.is_empty() {
            continue;
        }
        let mut nul_parts = record.split('\0');
        let Some(header) = nul_parts.next() else {
            continue;
        };
        let fields: Vec<&str> = header.split('\x1f').collect();
        if fields.len() < 8 {
            continue;
        }
        let parent_hashes: Vec<String> = fields[2]
            .split_whitespace()
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();
        let refs: Vec<String> = fields[6]
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();
        let commit = CommitSummary {
            hash: fields[0].trim().to_string(),
            short_hash: fields[1].trim().to_string(),
            parent_hashes,
            author_name: fields[3].to_string(),
            author_email: fields[4].to_string(),
            authored_at: fields[5].trim().to_string(),
            committed_at: None,
            refs,
            subject: fields[7].to_string(),
            is_stash: false,
            stash_ref: None,
        };
        let status_tok = nul_parts
            .next()
            .unwrap_or("")
            .trim_matches(|c| c == '\n' || c == '\r');
        let mut file_path = default_path.to_string();
        let mut previous_path = None;
        if status_tok.starts_with('R') || status_tok.starts_with('C') {
            let old_p = nul_parts.next().unwrap_or("").trim();
            let new_p = nul_parts.next().unwrap_or("").trim();
            if !new_p.is_empty() {
                file_path = new_p.to_string();
            }
            if !old_p.is_empty() && old_p != file_path {
                previous_path = Some(old_p.to_string());
            }
        } else if !status_tok.is_empty() {
            let p = nul_parts.next().unwrap_or("").trim();
            if !p.is_empty() {
                file_path = p.to_string();
            }
        }
        out.push(FileHistoryEntry {
            commit,
            file_path,
            previous_path,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_gitignore_special_chars_and_validates_scopes() {
        assert_eq!(
            build_escaped_gitignore_rule(GitIgnoreScope::ExactFile, "src/[draft]*?.md").unwrap(),
            "/src/\\[draft\\]\\*\\?.md"
        );
        assert_eq!(
            build_escaped_gitignore_rule(GitIgnoreScope::ParentDirectory, "src/sub/a.ts").unwrap(),
            "/src/sub/"
        );
        assert!(build_escaped_gitignore_rule(GitIgnoreScope::ParentDirectory, "root.ts").is_err());
        assert_eq!(
            build_escaped_gitignore_rule(GitIgnoreScope::Extension, "notes/demo.log").unwrap(),
            "*.log"
        );
        assert!(build_escaped_gitignore_rule(GitIgnoreScope::Extension, "Makefile").is_err());
        assert!(build_escaped_gitignore_rule(GitIgnoreScope::Extension, ".env").is_err());
    }

    #[test]
    fn parses_stash_numstat_z_and_media_extensions() {
        let raw = b"12\t3\tsrc/app.ts\0-\t-\tassets/logo.png\0";
        let parsed = parse_numstat_z(raw);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].path, "src/app.ts");
        assert_eq!(parsed[0].additions, Some(12));
        assert_eq!(parsed[0].deletions, Some(3));
        assert!(!parsed[0].binary);
        assert!(parsed[1].binary);
        assert_eq!(
            classify_media_extension("assets/banner.svg"),
            Some((MediaPreviewKind::Image, "image/svg+xml"))
        );
        assert_eq!(
            classify_media_extension("clips/demo.mp4"),
            Some((MediaPreviewKind::Video, "video/mp4"))
        );
    }

    #[tokio::test]
    async fn discards_windows_reserved_con_file_and_updates_changes_revision() {
        let tmp_dir =
            std::env::temp_dir().join(format!("gitnest_git_con_rev_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&to_verbatim_disk_path(&tmp_dir));
        std::fs::create_dir_all(&tmp_dir).expect("create temp repo");

        let adapter = GitCliAdapter::default();
        adapter
            .runner
            .run_writable(&tmp_dir, &["init"], None, None)
            .await
            .expect("git init");

        let nested_dir = tmp_dir.join("src").join("util");
        std::fs::create_dir_all(&nested_dir).expect("create nested dir");
        let nested_file = nested_dir.join("Agent.java");
        std::fs::write(&nested_file, "line1\nline2\n").expect("write nested file");

        let snap1 = adapter
            .read_status_snapshot(&tmp_dir, "repo1", "wt1", 1, None)
            .await
            .expect("snap1");
        let rev1 = snap1.changes_revision.clone().expect("changes_revision 1");
        let snap1_repeat = adapter
            .read_status_snapshot(&tmp_dir, "repo1", "wt1", 2, None)
            .await
            .expect("snap1 repeat");
        assert_eq!(
            snap1_repeat.changes_revision.as_deref(),
            Some(rev1.as_str())
        );

        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&nested_file, "line1\nlineX\n").expect("in-place same-length edit");
        let snap2 = adapter
            .read_status_snapshot(&tmp_dir, "repo1", "wt1", 3, None)
            .await
            .expect("snap2");
        assert_ne!(snap2.changes_revision, snap1.changes_revision);

        let con_verbatim = to_verbatim_disk_path(&tmp_dir.join("CON"));
        std::fs::write(&con_verbatim, "accidental con file\n").expect("create literal CON");
        let patch = adapter
            .synthesize_untracked_patch(&tmp_dir, "CON")
            .await
            .expect("read CON patch safely via verbatim path");
        assert!(patch.contains("+accidental con file"));

        adapter
            .discard_paths(&tmp_dir, &[], &["CON".to_string()])
            .await
            .expect("discard literal CON untracked file");
        assert!(std::fs::symlink_metadata(&con_verbatim).is_err());

        let _ = std::fs::remove_dir_all(&to_verbatim_disk_path(&tmp_dir));
    }

    #[test]
    fn collect_unified_diff_search_matches_handles_multi_file_deleted_and_utf8_paths() {
        let patch = concat!(
            "diff --git a/src/main.rs b/src/main.rs\n",
            "index 1111111..2222222 100644\n",
            "--- a/src/main.rs\n",
            "+++ b/src/main.rs\n",
            "@@ -1,2 +1,3 @@\n",
            " fn init() {}\n",
            "+    let token_secret = compute_token();\n",
            "diff --git a/docs/旧说明.md b/docs/旧说明.md\n",
            "deleted file mode 100644\n",
            "--- a/docs/旧说明.md\n",
            "+++ /dev/null\n",
            "@@ -1,2 +0,0 @@\n",
            "-legacy TOKEN_SECRET migration note\n"
        );
        let mut map = std::collections::HashMap::new();
        collect_unified_diff_search_matches("Unstaged", patch, "token_secret", &mut map);
        assert_eq!(
            map.get("Unstaged:src/main.rs").map(String::as_str),
            Some("let token_secret = compute_token();")
        );
        assert_eq!(
            map.get("Unstaged:docs/旧说明.md").map(String::as_str),
            Some("legacy TOKEN_SECRET migration note")
        );
    }

    #[tokio::test]
    async fn read_conflict_diff_preview_renders_markers_and_editor_saved_conflicts() {
        let tmp = std::env::temp_dir().join(format!(
            "gitnest_conflict_preview_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&to_verbatim_disk_path(&tmp));
        std::fs::create_dir_all(&tmp).expect("create temp repo");
        let g = GitCliAdapter::default();
        g.runner
            .run_writable(&tmp, &["init"], None, None)
            .await
            .unwrap();
        g.runner
            .run_writable(&tmp, &["config", "user.name", "T"], None, None)
            .await
            .unwrap();
        g.runner
            .run_writable(&tmp, &["config", "user.email", "t@t"], None, None)
            .await
            .unwrap();

        let f = tmp.join("GraySchemeEnum.java");
        std::fs::write(&f, "enum E {\n    BASE,\n}\n").unwrap();
        g.runner
            .run_writable(&tmp, &["add", "."], None, None)
            .await
            .unwrap();
        g.runner
            .run_writable(&tmp, &["commit", "-m", "base"], None, None)
            .await
            .unwrap();
        g.runner
            .run_writable(&tmp, &["checkout", "-b", "incoming"], None, None)
            .await
            .unwrap();
        std::fs::write(&f, "enum E {\n    INCOMING_VAL,\n}\n").unwrap();
        g.runner
            .run_writable(&tmp, &["commit", "-am", "theirs"], None, None)
            .await
            .unwrap();
        if g.runner
            .run_writable(&tmp, &["checkout", "master"], None, None)
            .await
            .is_err()
        {
            g.runner
                .run_writable(&tmp, &["checkout", "main"], None, None)
                .await
                .unwrap();
        }
        std::fs::write(&f, "enum E {\n    CURRENT_VAL,\n}\n").unwrap();
        g.runner
            .run_writable(&tmp, &["commit", "-am", "ours"], None, None)
            .await
            .unwrap();
        let _ = g
            .runner
            .run_writable(&tmp, &["merge", "incoming"], None, None)
            .await;

        let p1 = g
            .read_conflict_diff_preview(&tmp, "GraySchemeEnum.java", 3)
            .await
            .unwrap();
        assert_eq!(p1.marker_count, 1);
        assert_eq!(p1.basis, ConflictDiffBasis::WorkingVsOurs);
        assert!(p1.patch.contains("+<<<<<<<"));
        assert!(p1.patch.contains("+    INCOMING_VAL"));

        // 模拟用户在外部编辑器清理冲突标记并保存为与当前分支一致，仍能看到 Ours vs Theirs 冲突对比而不折叠为空白
        std::fs::write(&f, "enum E {\n    CURRENT_VAL,\n}\n").unwrap();
        let p2 = g
            .read_conflict_diff_preview(&tmp, "GraySchemeEnum.java", 3)
            .await
            .unwrap();
        assert_eq!(p2.marker_count, 0);
        assert_eq!(p2.basis, ConflictDiffBasis::OursVsTheirs);
        assert!(p2.patch.contains("-    CURRENT_VAL"));
        assert!(p2.patch.contains("+    INCOMING_VAL"));

        let _ = std::fs::remove_dir_all(&to_verbatim_disk_path(&tmp));
    }
}

fn clear_readonly_recursive(verbatim_path: &Path) {
    if let Ok(meta) = std::fs::symlink_metadata(verbatim_path) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            let _ = std::fs::set_permissions(verbatim_path, perms);
        }
        if meta.is_dir()
            && !meta.file_type().is_symlink()
            && let Ok(entries) = std::fs::read_dir(verbatim_path)
        {
            for entry in entries.flatten() {
                clear_readonly_recursive(&entry.path());
            }
        }
    }
}

fn remove_untracked_worktree_entry(worktree_path: &Path, relative_path: &str) -> Result<()> {
    let clean_rel = relative_path.trim_matches(['/', '\\']);
    if clean_rel.eq_ignore_ascii_case(".git")
        || clean_rel
            .split(['/', '\\'])
            .next()
            .is_some_and(|first| first.eq_ignore_ascii_case(".git"))
    {
        return Err(GitNestError::Workspace("拒绝删除 .git 元数据目录".into()));
    }
    let contained = resolve_contained_path(worktree_path, clean_rel)?;
    let verbatim = to_verbatim_disk_path(&contained);
    let Ok(meta) = std::fs::symlink_metadata(&verbatim) else {
        return Ok(());
    };
    clear_readonly_recursive(&verbatim);
    if meta.is_dir() && !meta.file_type().is_symlink() {
        std::fs::remove_dir_all(&verbatim)
            .map_err(|e| GitNestError::Io(format!("删除未跟踪目录 {relative_path} 失败: {e}")))?;
    } else if std::fs::remove_file(&verbatim).is_err() {
        std::fs::remove_dir(&verbatim)
            .map_err(|e| GitNestError::Io(format!("删除未跟踪文件 {relative_path} 失败: {e}")))?;
    }

    let root_verbatim = to_verbatim_disk_path(worktree_path);
    let mut parent_opt = verbatim.parent();
    while let Some(parent) = parent_opt {
        if parent == root_verbatim || !parent.starts_with(&root_verbatim) {
            break;
        }
        if std::fs::remove_dir(parent).is_err() {
            break;
        }
        parent_opt = parent.parent();
    }
    Ok(())
}
