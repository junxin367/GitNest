use crate::client::GitCliAdapter;
use crate::encoding::decode_git_slice_lossless;
use crate::process::CancelReceiver;
use chrono::{DateTime, Datelike, FixedOffset, Local, Offset};
use gitnest_core::{
    DiffBlameSource, DiffBlameTargetSide, FileDiffBlameMap, FileDiffBlamePreloadRequest,
    GitNestError, LineBlameInfo, LineBlameRequest, Result,
};
use std::collections::HashMap;
use std::path::Path;

const UNCOMMITTED_SHORT_OID: &str = "未提交";
const ZERO_OID_40: &str = "0000000000000000000000000000000000000000";

fn normalize_repo_rel_path(raw: &str) -> String {
    raw.replace('\\', "/")
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_string()
}

fn parse_git_tz_offset(tz_str: &str) -> Option<FixedOffset> {
    let s = tz_str.trim();
    if s.len() != 5 {
        return None;
    }
    let sign = match &s[0..1] {
        "+" => 1,
        "-" => -1,
        _ => return None,
    };
    let hours: i32 = s[1..3].parse().ok()?;
    let mins: i32 = s[3..5].parse().ok()?;
    FixedOffset::east_opt(sign * (hours * 3600 + mins * 60))
}

pub fn format_blame_timestamp(epoch_secs: i64, tz_raw: Option<&str>) -> (String, String) {
    let offset = tz_raw
        .and_then(parse_git_tz_offset)
        .unwrap_or_else(|| Local::now().offset().fix());
    let Some(utc_dt) = DateTime::from_timestamp(epoch_secs, 0) else {
        return ("未知日期".to_string(), "未知时间".to_string());
    };
    let dt = utc_dt.with_timezone(&offset);
    (
        format!("{}年{}月{}日", dt.year(), dt.month(), dt.day()),
        dt.format("%Y-%m-%d %H:%M:%S %:z").to_string(),
    )
}

pub fn build_uncommitted_blame(author: &str, summary: &str) -> LineBlameInfo {
    let trimmed = author.trim();
    let clean_author = if trimmed.is_empty() { "你" } else { trimmed };
    LineBlameInfo {
        commit_oid: ZERO_OID_40.to_string(),
        short_oid: UNCOMMITTED_SHORT_OID.to_string(),
        author: clean_author.to_string(),
        author_email: None,
        date_text: "尚未提交".to_string(),
        full_datetime_text: None,
        summary: summary.to_string(),
        is_uncommitted: true,
    }
}

pub fn parse_porcelain_line_blame(
    raw_stdout: &[u8],
    fallback_uncommitted_author: &str,
    uncommitted_summary: &str,
) -> Result<LineBlameInfo> {
    let decoded = decode_git_slice_lossless(raw_stdout);
    let mut lines = decoded.lines();
    let header = lines.next().ok_or_else(|| GitNestError::Git {
        code: "BLAME_EMPTY".to_string(),
        message: "Git Blame 未返回任何行记录".to_string(),
        stderr: None,
    })?;
    let commit_oid = header
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if commit_oid.len() < 7 || !commit_oid.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(GitNestError::Git {
            code: "BLAME_PARSE_ERROR".to_string(),
            message: format!("无法解析 Git Blame 提交哈希: {header}"),
            stderr: None,
        });
    }
    if commit_oid.chars().all(|c| c == '0') {
        return Ok(build_uncommitted_blame(
            fallback_uncommitted_author,
            uncommitted_summary,
        ));
    }

    let mut author = String::new();
    let mut author_email: Option<String> = None;
    let mut author_time: Option<i64> = None;
    let mut author_tz: Option<String> = None;
    let mut summary = String::new();

    for line in lines {
        if line.starts_with('\t') {
            break;
        }
        if let Some(val) = line.strip_prefix("author ") {
            author = val.trim().to_string();
        } else if let Some(val) = line.strip_prefix("author-mail ") {
            let mail = val.trim().trim_start_matches('<').trim_end_matches('>');
            if !mail.is_empty() {
                author_email = Some(mail.to_string());
            }
        } else if let Some(val) = line.strip_prefix("author-time ") {
            author_time = val.trim().parse::<i64>().ok();
        } else if let Some(val) = line.strip_prefix("author-tz ") {
            author_tz = Some(val.trim().to_string());
        } else if let Some(val) = line.strip_prefix("summary ") {
            summary = val.trim().to_string();
        }
    }

    let (date_text, full_dt) = match author_time {
        Some(secs) => {
            let (d, f) = format_blame_timestamp(secs, author_tz.as_deref());
            (d, Some(f))
        }
        None => ("未知日期".to_string(), None),
    };
    let short_oid = commit_oid[..commit_oid.len().min(8)].to_string();
    if author.is_empty() {
        author = "未知作者".to_string();
    }

    Ok(LineBlameInfo {
        commit_oid,
        short_oid,
        author,
        author_email,
        date_text,
        full_datetime_text: full_dt,
        summary,
        is_uncommitted: false,
    })
}

/// 单次解析多行 / 多区间 `git blame --porcelain -L s1,e1 -L s2,e2 ...` 输出（O(1) 复用相同提交元数据）
pub fn parse_porcelain_multi_line_blame(
    raw_stdout: &[u8],
    fallback_uncommitted_author: &str,
    uncommitted_summary: &str,
) -> HashMap<u32, LineBlameInfo> {
    let decoded = decode_git_slice_lossless(raw_stdout);
    let mut result = HashMap::new();
    let mut seen_commits: HashMap<String, LineBlameInfo> = HashMap::new();
    let mut lines = decoded.lines().peekable();

    while let Some(header) = lines.next() {
        let mut parts = header.split_whitespace();
        let Some(oid) = parts.next() else { continue };
        let _orig_line = parts.next();
        let Some(final_line) = parts.next().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        if oid.len() < 7 || !oid.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let mut author = String::new();
        let mut author_email: Option<String> = None;
        let mut author_time: Option<i64> = None;
        let mut author_tz: Option<String> = None;
        let mut summary = String::new();
        let mut has_meta = false;

        for line in lines.by_ref() {
            if line.starts_with('\t') {
                break;
            }
            if let Some(v) = line.strip_prefix("author ") {
                author = v.trim().to_string();
                has_meta = true;
            } else if let Some(v) = line.strip_prefix("author-mail ") {
                let m = v.trim().trim_start_matches('<').trim_end_matches('>');
                if !m.is_empty() {
                    author_email = Some(m.to_string());
                }
            } else if let Some(v) = line.strip_prefix("author-time ") {
                author_time = v.trim().parse::<i64>().ok();
            } else if let Some(v) = line.strip_prefix("author-tz ") {
                author_tz = Some(v.trim().to_string());
            } else if let Some(v) = line.strip_prefix("summary ") {
                summary = v.trim().to_string();
            }
        }

        if oid.chars().all(|c| c == '0') {
            result.insert(
                final_line,
                build_uncommitted_blame(fallback_uncommitted_author, uncommitted_summary),
            );
            continue;
        }
        if !has_meta && let Some(cached) = seen_commits.get(oid) {
            result.insert(final_line, cached.clone());
            continue;
        }
        let (date_text, full_dt) = match author_time {
            Some(secs) => {
                let (d, f) = format_blame_timestamp(secs, author_tz.as_deref());
                (d, Some(f))
            }
            None => ("未知日期".to_string(), None),
        };
        let info = LineBlameInfo {
            commit_oid: oid.to_string(),
            short_oid: oid[..oid.len().min(8)].to_string(),
            author: if author.is_empty() {
                "未知作者".to_string()
            } else {
                author
            },
            author_email,
            date_text,
            full_datetime_text: full_dt,
            summary,
            is_uncommitted: false,
        };
        seen_commits.insert(oid.to_string(), info.clone());
        result.insert(final_line, info);
    }
    result
}

pub struct IncrementalBlameParser {
    fallback_author: String,
    uncommitted_summary: String,
    seen_commits: HashMap<String, LineBlameInfo>,
    cur_oid: Option<(String, u32, u32)>,
    author: String,
    author_email: Option<String>,
    author_time: Option<i64>,
    author_tz: Option<String>,
    summary: String,
    has_meta: bool,
}

impl IncrementalBlameParser {
    pub fn new(fallback_author: &str, uncommitted_summary: &str) -> Self {
        Self {
            fallback_author: fallback_author.to_string(),
            uncommitted_summary: uncommitted_summary.to_string(),
            seen_commits: HashMap::new(),
            cur_oid: None,
            author: String::new(),
            author_email: None,
            author_time: None,
            author_tz: None,
            summary: String::new(),
            has_meta: false,
        }
    }

    pub fn feed_line(
        &mut self,
        raw_line: &[u8],
        mut on_chunk: impl FnMut(u32, u32, &LineBlameInfo),
    ) {
        let line = decode_git_slice_lossless(raw_line);
        let line = line.trim_end_matches(['\r', '\n']);
        if self.cur_oid.is_none() {
            let mut p = line.split_whitespace();
            if let (Some(oid), Some(_), Some(fl), Some(cnt)) = (
                p.next(),
                p.next().and_then(|s| s.parse::<u32>().ok()),
                p.next().and_then(|s| s.parse::<u32>().ok()),
                p.next().and_then(|s| s.parse::<u32>().ok()),
            ) && oid.len() >= 7
                && oid.chars().all(|c| c.is_ascii_hexdigit())
            {
                self.cur_oid = Some((oid.to_string(), fl, cnt.max(1)));
                self.author.clear();
                self.author_email = None;
                self.author_time = None;
                self.author_tz = None;
                self.summary.clear();
                self.has_meta = false;
            }
            return;
        }
        if let Some(v) = line.strip_prefix("author ") {
            self.author = v.trim().to_string();
            self.has_meta = true;
        } else if let Some(v) = line.strip_prefix("author-mail ") {
            let m = v.trim().trim_start_matches('<').trim_end_matches('>');
            if !m.is_empty() {
                self.author_email = Some(m.to_string());
            }
        } else if let Some(v) = line.strip_prefix("author-time ") {
            self.author_time = v.trim().parse::<i64>().ok();
        } else if let Some(v) = line.strip_prefix("author-tz ") {
            self.author_tz = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("summary ") {
            self.summary = v.trim().to_string();
        } else if line.starts_with("filename ")
            && let Some((oid, fl, cnt)) = self.cur_oid.take()
        {
            let info = if oid.chars().all(|c| c == '0') {
                build_uncommitted_blame(&self.fallback_author, &self.uncommitted_summary)
            } else if !self.has_meta
                && let Some(c) = self.seen_commits.get(&oid)
            {
                c.clone()
            } else {
                let (d, f) = match self.author_time {
                    Some(s) => {
                        let (d, f) = format_blame_timestamp(s, self.author_tz.as_deref());
                        (d, Some(f))
                    }
                    None => ("未知日期".to_string(), None),
                };
                let built = LineBlameInfo {
                    short_oid: oid[..oid.len().min(8)].to_string(),
                    commit_oid: oid.clone(),
                    author: if self.author.is_empty() {
                        "未知作者".into()
                    } else {
                        self.author.clone()
                    },
                    author_email: self.author_email.clone(),
                    date_text: d,
                    full_datetime_text: f,
                    summary: self.summary.clone(),
                    is_uncommitted: false,
                };
                self.seen_commits.insert(oid, built.clone());
                built
            };
            on_chunk(fl, cnt, &info);
        }
    }
}

impl GitCliAdapter {
    pub fn peek_cached_user_name(&self, worktree_path: &Path) -> Option<String> {
        self.user_name_cache
            .lock()
            .ok()
            .and_then(|g| g.get(worktree_path).cloned())
    }

    pub async fn read_local_git_user_name(
        &self,
        worktree_path: &Path,
        cancel: Option<CancelReceiver>,
    ) -> String {
        let key = worktree_path.to_path_buf();
        if let Ok(guard) = self.user_name_cache.lock()
            && let Some(cached) = guard.get(&key)
        {
            return cached.clone();
        }
        let resolved = if let Ok(out) = self
            .runner
            .run_readonly(worktree_path, &["config", "--get", "user.name"], cancel)
            .await
        {
            let name = decode_git_slice_lossless(&out.stdout).trim().to_string();
            if name.is_empty() {
                "你".to_string()
            } else {
                name
            }
        } else {
            "你".to_string()
        };
        if let Ok(mut guard) = self.user_name_cache.lock() {
            guard.insert(key, resolved.clone());
        }
        resolved
    }

    async fn path_exists_in_rev(
        &self,
        worktree_path: &Path,
        rev: &str,
        rel_path: &str,
        cancel: Option<CancelReceiver>,
    ) -> bool {
        if rel_path.is_empty() {
            return false;
        }
        let spec = format!("{rev}:{rel_path}");
        self.runner
            .run_readonly(worktree_path, &["cat-file", "-e", &spec], cancel)
            .await
            .is_ok()
    }

    async fn blame_index_blob_against_head(
        &self,
        worktree_path: &Path,
        index_path: &str,
        orig_path: &str,
        line_range: &str,
        user_name: &str,
        uncommitted_summary: &str,
        cancel: Option<CancelReceiver>,
    ) -> Result<LineBlameInfo> {
        let index_spec = format!(":0:{index_path}");
        let blob = match self
            .runner
            .run_readonly(
                worktree_path,
                &["cat-file", "blob", &index_spec],
                cancel.clone(),
            )
            .await
        {
            Ok(out) => out.stdout,
            Err(_) if orig_path != index_path => {
                let alt_spec = format!(":0:{orig_path}");
                self.runner
                    .run_readonly(
                        worktree_path,
                        &["cat-file", "blob", &alt_spec],
                        cancel.clone(),
                    )
                    .await?
                    .stdout
            }
            Err(err) => return Err(err),
        };

        let head_anchor = if self
            .path_exists_in_rev(worktree_path, "HEAD", orig_path, cancel.clone())
            .await
        {
            Some(orig_path)
        } else if orig_path != index_path
            && self
                .path_exists_in_rev(worktree_path, "HEAD", index_path, cancel.clone())
                .await
        {
            Some(index_path)
        } else {
            None
        };

        let Some(anchor_path) = head_anchor else {
            return Ok(build_uncommitted_blame(user_name, uncommitted_summary));
        };

        let out = self
            .runner
            .run_readonly_with_stdin(
                worktree_path,
                &[
                    "blame",
                    "--porcelain",
                    "-L",
                    line_range,
                    "--contents",
                    "-",
                    "--",
                    anchor_path,
                ],
                &blob,
                cancel,
            )
            .await?;
        parse_porcelain_line_blame(&out.stdout, user_name, uncommitted_summary)
    }

    pub async fn read_line_blame(
        &self,
        worktree_path: &Path,
        request: &LineBlameRequest,
        cancel: Option<CancelReceiver>,
    ) -> Result<LineBlameInfo> {
        let line_no = request.line_number.max(1);
        let lr = format!("{line_no},{line_no}");
        let fp = normalize_repo_rel_path(&request.file_path);
        let op = request
            .original_path
            .as_deref()
            .map(normalize_repo_rel_path)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| fp.clone());

        if matches!(request.source, DiffBlameSource::WorkingUntracked) {
            let user = self.read_local_git_user_name(worktree_path, cancel).await;
            return Ok(build_uncommitted_blame(&user, "未跟踪的新文件"));
        }

        match (&request.source, request.side) {
            (
                DiffBlameSource::WorkingUnstaged | DiffBlameSource::WorkingConflicted,
                DiffBlameTargetSide::Modified,
            ) => {
                let user = self
                    .read_local_git_user_name(worktree_path, cancel.clone())
                    .await;
                let hint = if matches!(request.source, DiffBlameSource::WorkingConflicted) {
                    "合并冲突待解决"
                } else {
                    "未提交的本地修改"
                };
                match self
                    .runner
                    .run_readonly(
                        worktree_path,
                        &["blame", "--porcelain", "-L", &lr, "--", &fp],
                        cancel,
                    )
                    .await
                {
                    Ok(out) => parse_porcelain_line_blame(&out.stdout, &user, hint),
                    Err(_) => Ok(build_uncommitted_blame(&user, hint)),
                }
            }
            (DiffBlameSource::WorkingUnstaged, DiffBlameTargetSide::Original) => {
                let user = self
                    .read_local_git_user_name(worktree_path, cancel.clone())
                    .await;
                if let Ok(info) = self
                    .blame_index_blob_against_head(
                        worktree_path,
                        &fp,
                        &op,
                        &lr,
                        &user,
                        "已暂存待提交的修改",
                        cancel.clone(),
                    )
                    .await
                {
                    return Ok(info);
                }
                let out = self
                    .runner
                    .run_readonly(
                        worktree_path,
                        &["blame", "--porcelain", "-L", &lr, "HEAD", "--", &op],
                        cancel,
                    )
                    .await?;
                parse_porcelain_line_blame(&out.stdout, &user, "未提交的本地修改")
            }
            (DiffBlameSource::WorkingConflicted, DiffBlameTargetSide::Original) => {
                let user = self
                    .read_local_git_user_name(worktree_path, cancel.clone())
                    .await;
                match self
                    .runner
                    .run_readonly(
                        worktree_path,
                        &["blame", "--porcelain", "-L", &lr, "HEAD", "--", &op],
                        cancel,
                    )
                    .await
                {
                    Ok(out) => parse_porcelain_line_blame(&out.stdout, &user, "合并冲突待解决"),
                    Err(_) => Ok(build_uncommitted_blame(&user, "合并冲突待解决")),
                }
            }
            (DiffBlameSource::WorkingStaged, DiffBlameTargetSide::Original) => {
                let out = self
                    .runner
                    .run_readonly(
                        worktree_path,
                        &["blame", "--porcelain", "-L", &lr, "HEAD", "--", &op],
                        cancel,
                    )
                    .await?;
                parse_porcelain_line_blame(&out.stdout, "你", "已暂存待提交的修改")
            }
            (DiffBlameSource::WorkingStaged, DiffBlameTargetSide::Modified) => {
                let user = self
                    .read_local_git_user_name(worktree_path, cancel.clone())
                    .await;
                self.blame_index_blob_against_head(
                    worktree_path,
                    &fp,
                    &op,
                    &lr,
                    &user,
                    "已暂存待提交的修改",
                    cancel,
                )
                .await
            }
            (DiffBlameSource::Revision { commit_oid }, DiffBlameTargetSide::Modified) => {
                let out = self
                    .runner
                    .run_readonly(
                        worktree_path,
                        &["blame", "--porcelain", "-L", &lr, commit_oid, "--", &fp],
                        cancel,
                    )
                    .await?;
                parse_porcelain_line_blame(&out.stdout, "未知作者", "")
            }
            (DiffBlameSource::Revision { commit_oid }, DiffBlameTargetSide::Original) => {
                let parent_rev = format!("{commit_oid}^1");
                let out = self
                    .runner
                    .run_readonly(
                        worktree_path,
                        &["blame", "--porcelain", "-L", &lr, &parent_rev, "--", &op],
                        cancel,
                    )
                    .await?;
                parse_porcelain_line_blame(&out.stdout, "未知作者", "")
            }
            (DiffBlameSource::WorkingUntracked, _) => unreachable!(),
        }
    }

    async fn run_multi_range_rev_blame(
        &self,
        worktree_path: &Path,
        rev: &str,
        rel_path: &str,
        ranges: &[(u32, u32)],
        fallback_author: &str,
        uncommitted_summary: &str,
        cancel: Option<CancelReceiver>,
    ) -> HashMap<u32, LineBlameInfo> {
        if ranges.is_empty() || rel_path.is_empty() {
            return HashMap::new();
        }
        let mut args: Vec<String> = Vec::with_capacity(6 + ranges.len() * 2);
        args.push("blame".to_string());
        args.push("--porcelain".to_string());
        for (s, e) in ranges {
            args.push("-L".to_string());
            args.push(format!("{s},{e}"));
        }
        args.push(rev.to_string());
        args.push("--".to_string());
        args.push(rel_path.to_string());
        match self.runner.run_readonly(worktree_path, &args, cancel).await {
            Ok(out) => {
                parse_porcelain_multi_line_blame(&out.stdout, fallback_author, uncommitted_summary)
            }
            Err(_) => HashMap::new(),
        }
    }

    async fn run_multi_range_index_blame(
        &self,
        worktree_path: &Path,
        index_path: &str,
        orig_path: &str,
        ranges: &[(u32, u32)],
        user_name: &str,
        uncommitted_summary: &str,
        cancel: Option<CancelReceiver>,
    ) -> HashMap<u32, LineBlameInfo> {
        if ranges.is_empty() {
            return HashMap::new();
        }
        let spec = format!(":0:{index_path}");
        let Ok(out_blob) = self
            .runner
            .run_readonly(worktree_path, &["cat-file", "blob", &spec], cancel.clone())
            .await
        else {
            return self
                .run_multi_range_rev_blame(
                    worktree_path,
                    "HEAD",
                    orig_path,
                    ranges,
                    user_name,
                    uncommitted_summary,
                    cancel,
                )
                .await;
        };
        let anchor = if self
            .path_exists_in_rev(worktree_path, "HEAD", orig_path, cancel.clone())
            .await
        {
            orig_path
        } else if orig_path != index_path
            && self
                .path_exists_in_rev(worktree_path, "HEAD", index_path, cancel.clone())
                .await
        {
            index_path
        } else {
            let mut all_new = HashMap::new();
            let info = build_uncommitted_blame(user_name, uncommitted_summary);
            for &(s, e) in ranges {
                for ln in s..=e {
                    all_new.insert(ln, info.clone());
                }
            }
            return all_new;
        };
        let mut args: Vec<String> = Vec::with_capacity(7 + ranges.len() * 2);
        args.extend(["blame".into(), "--porcelain".into()]);
        for (s, e) in ranges {
            args.push("-L".into());
            args.push(format!("{s},{e}"));
        }
        args.extend(["--contents".into(), "-".into(), "--".into(), anchor.into()]);
        match self
            .runner
            .run_readonly_with_stdin(worktree_path, &args, &out_blob.stdout, cancel)
            .await
        {
            Ok(out) => {
                parse_porcelain_multi_line_blame(&out.stdout, user_name, uncommitted_summary)
            }
            Err(_) => HashMap::new(),
        }
    }

    /// 预热整个文件当前 Diff 全部可见 Hunk 行的修改人映射（单进程批量区间查询 + 新增行零开销直出）
    pub async fn preload_file_diff_blame(
        &self,
        worktree_path: &Path,
        req: &FileDiffBlamePreloadRequest,
        cancel: Option<CancelReceiver>,
    ) -> Result<FileDiffBlameMap> {
        let fp = normalize_repo_rel_path(&req.file_path);
        let op = req
            .original_path
            .as_deref()
            .map(normalize_repo_rel_path)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| fp.clone());
        let mut map = FileDiffBlameMap::default();

        match &req.source {
            DiffBlameSource::WorkingUntracked => {
                let user = self.read_local_git_user_name(worktree_path, cancel).await;
                let info = build_uncommitted_blame(&user, "未跟踪的新文件");
                for &(s, e) in &req.plan.mod_ranges {
                    for ln in s..=e {
                        map.modified_lines.insert(ln, info.clone());
                    }
                }
                for &ln in &req.plan.added_mod_lines {
                    map.modified_lines.insert(ln, info.clone());
                }
            }
            DiffBlameSource::WorkingStaged => {
                let user = self
                    .read_local_git_user_name(worktree_path, cancel.clone())
                    .await;
                let added_info = build_uncommitted_blame(&user, "已暂存待提交的修改");
                for &ln in &req.plan.added_mod_lines {
                    map.modified_lines.insert(ln, added_info.clone());
                }
                let orig_map = self
                    .run_multi_range_rev_blame(
                        worktree_path,
                        "HEAD",
                        &op,
                        &req.plan.orig_ranges,
                        &user,
                        "已暂存待提交的修改",
                        cancel,
                    )
                    .await;
                for &(o_ln, m_ln) in &req.plan.unchanged_orig_to_mod {
                    if let Some(info) = orig_map.get(&o_ln) {
                        map.modified_lines.insert(m_ln, info.clone());
                    }
                }
                map.original_lines = orig_map;
            }
            DiffBlameSource::WorkingUnstaged => {
                let user = self
                    .read_local_git_user_name(worktree_path, cancel.clone())
                    .await;
                let added_info = build_uncommitted_blame(&user, "未提交的本地修改");
                for &ln in &req.plan.added_mod_lines {
                    map.modified_lines.insert(ln, added_info.clone());
                }
                let orig_map = if req.has_staged_and_unstaged {
                    self.run_multi_range_index_blame(
                        worktree_path,
                        &fp,
                        &op,
                        &req.plan.orig_ranges,
                        &user,
                        "已暂存待提交的修改",
                        cancel,
                    )
                    .await
                } else {
                    self.run_multi_range_rev_blame(
                        worktree_path,
                        "HEAD",
                        &op,
                        &req.plan.orig_ranges,
                        &user,
                        "未提交的本地修改",
                        cancel,
                    )
                    .await
                };
                for &(o_ln, m_ln) in &req.plan.unchanged_orig_to_mod {
                    if let Some(info) = orig_map.get(&o_ln) {
                        map.modified_lines.insert(m_ln, info.clone());
                    }
                }
                map.original_lines = orig_map;
            }
            DiffBlameSource::Revision { commit_oid } => {
                let parent_rev = format!("{commit_oid}^1");
                let orig_fut = self.run_multi_range_rev_blame(
                    worktree_path,
                    &parent_rev,
                    &op,
                    &req.plan.orig_ranges,
                    "未知作者",
                    "",
                    cancel.clone(),
                );
                let need_mod =
                    !req.plan.added_mod_lines.is_empty() || req.plan.orig_ranges.is_empty();
                let mod_fut = async {
                    if need_mod {
                        self.run_multi_range_rev_blame(
                            worktree_path,
                            commit_oid,
                            &fp,
                            &req.plan.mod_ranges,
                            "未知作者",
                            "",
                            cancel,
                        )
                        .await
                    } else {
                        HashMap::new()
                    }
                };
                let (orig_map, mut mod_map) = tokio::join!(orig_fut, mod_fut);
                for &(o_ln, m_ln) in &req.plan.unchanged_orig_to_mod {
                    if !mod_map.contains_key(&m_ln)
                        && let Some(info) = orig_map.get(&o_ln)
                    {
                        mod_map.insert(m_ln, info.clone());
                    }
                }
                map.original_lines = orig_map;
                map.modified_lines = mod_map;
            }
            DiffBlameSource::WorkingConflicted => {}
        }
        Ok(map)
    }

    /// 基于 `git blame --incremental` 的实时流式预热：每命中一个提交块即刻回调写入缓存，最新修改行 10~30ms 内直达内存
    pub async fn stream_file_diff_blame<F>(
        &self,
        worktree_path: &Path,
        req: &FileDiffBlamePreloadRequest,
        mut on_entry: F,
    ) -> Result<()>
    where
        F: FnMut(DiffBlameTargetSide, u32, &LineBlameInfo) + Send,
    {
        let fp = normalize_repo_rel_path(&req.file_path);
        let op = req
            .original_path
            .as_deref()
            .map(normalize_repo_rel_path)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| fp.clone());
        let orig_to_mod: HashMap<u32, u32> =
            req.plan.unchanged_orig_to_mod.iter().copied().collect();

        match &req.source {
            DiffBlameSource::WorkingUntracked => {
                let user = self.read_local_git_user_name(worktree_path, None).await;
                let info = build_uncommitted_blame(&user, "未跟踪的新文件");
                for &(s, e) in &req.plan.mod_ranges {
                    for ln in s..=e {
                        on_entry(DiffBlameTargetSide::Modified, ln, &info);
                    }
                }
                for &ln in &req.plan.added_mod_lines {
                    on_entry(DiffBlameTargetSide::Modified, ln, &info);
                }
            }
            DiffBlameSource::WorkingStaged
            | DiffBlameSource::WorkingUnstaged
            | DiffBlameSource::WorkingConflicted => {
                let is_staged = matches!(req.source, DiffBlameSource::WorkingStaged);
                let hint = match req.source {
                    DiffBlameSource::WorkingStaged => "已暂存待提交的修改",
                    DiffBlameSource::WorkingConflicted => "合并冲突待解决",
                    _ => "未提交的本地修改",
                };
                let user = self.read_local_git_user_name(worktree_path, None).await;
                let added_info = build_uncommitted_blame(&user, hint);
                for &ln in &req.plan.added_mod_lines {
                    on_entry(DiffBlameTargetSide::Modified, ln, &added_info);
                }
                if req.plan.orig_ranges.is_empty() {
                    return Ok(());
                }
                let mut parser = IncrementalBlameParser::new(&user, hint);
                if !is_staged && req.has_staged_and_unstaged {
                    let spec = format!(":0:{fp}");
                    if let Ok(blob) = self
                        .runner
                        .run_readonly(worktree_path, &["cat-file", "blob", &spec], None)
                        .await
                        && self
                            .path_exists_in_rev(worktree_path, "HEAD", &op, None)
                            .await
                    {
                        let mut args = vec!["blame".to_string(), "--incremental".to_string()];
                        for (s, e) in &req.plan.orig_ranges {
                            args.push("-L".into());
                            args.push(format!("{s},{e}"));
                        }
                        args.extend(["--contents".into(), "-".into(), "--".into(), op]);
                        let _ = self
                            .runner
                            .run_readonly_streaming_lines(
                                worktree_path,
                                &args,
                                Some(&blob.stdout),
                                |raw| {
                                    parser.feed_line(raw, |fl, cnt, info| {
                                        for ln in fl..fl.saturating_add(cnt) {
                                            on_entry(DiffBlameTargetSide::Original, ln, info);
                                            if let Some(&m_ln) = orig_to_mod.get(&ln) {
                                                on_entry(DiffBlameTargetSide::Modified, m_ln, info);
                                            }
                                        }
                                    });
                                },
                            )
                            .await;
                        return Ok(());
                    }
                }
                let mut args = vec!["blame".to_string(), "--incremental".to_string()];
                for (s, e) in &req.plan.orig_ranges {
                    args.push("-L".into());
                    args.push(format!("{s},{e}"));
                }
                args.extend(["HEAD".into(), "--".into(), op]);
                let mut emitted_any = false;
                let res = self
                    .runner
                    .run_readonly_streaming_lines(worktree_path, &args, None, |raw| {
                        parser.feed_line(raw, |fl, cnt, info| {
                            emitted_any = true;
                            for ln in fl..fl.saturating_add(cnt) {
                                on_entry(DiffBlameTargetSide::Original, ln, info);
                                if let Some(&m_ln) = orig_to_mod.get(&ln) {
                                    on_entry(DiffBlameTargetSide::Modified, m_ln, info);
                                }
                            }
                        });
                    })
                    .await;
                if res.is_err() || !emitted_any {
                    let fallback = build_uncommitted_blame(&user, hint);
                    for &(s, e) in &req.plan.orig_ranges {
                        for ln in s..=e {
                            on_entry(DiffBlameTargetSide::Original, ln, &fallback);
                            if let Some(&m_ln) = orig_to_mod.get(&ln) {
                                on_entry(DiffBlameTargetSide::Modified, m_ln, &fallback);
                            }
                        }
                    }
                }
            }
            DiffBlameSource::Revision { .. } => {
                if let Ok(map) = self.preload_file_diff_blame(worktree_path, req, None).await {
                    for (ln, info) in &map.original_lines {
                        on_entry(DiffBlameTargetSide::Original, *ln, info);
                    }
                    for (ln, info) in &map.modified_lines {
                        on_entry(DiffBlameTargetSide::Modified, *ln, info);
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::GitProcessRunner;

    #[test]
    fn parses_committed_and_uncommitted_porcelain_blame_matching_figure2_format() {
        let sample = concat!(
            "3a9f8c7d1234567890abcdef1234567890abcdef 18 20 1\n",
            "author 俊鑫\n",
            "author-mail <junxin@example.com>\n",
            "author-time 1754020800\n",
            "author-tz +0800\n",
            "summary refactor(fai-entity-sc):优化 ScWorkDataModel 类的代码格式\n",
            "filename src/main/java/ScWorkDataModel.java\n",
            "\tprivate Integer originWorkId;\n"
        );
        let info = parse_porcelain_line_blame(sample.as_bytes(), "俊鑫", "未提交的本地修改")
            .expect("parse committed blame");
        assert!(!info.is_uncommitted);
        assert_eq!(info.short_oid, "3a9f8c7d");
        assert_eq!(info.author, "俊鑫");
        assert_eq!(info.date_text, "2025年8月1日");
        assert_eq!(
            info.inline_label(),
            "俊鑫, 2025年8月1日 · refactor(fai-entity-sc):优化 ScWorkDataModel 类的代码格式"
        );

        let dirty = concat!(
            "0000000000000000000000000000000000000000 86 86 1\n",
            "author Not Yet Committed\n",
            "author-time 1767052800\n",
            "author-tz +0800\n",
            "summary Version of ScWorkServiceImpl.java\n",
            "\t * @Update: 俊鑫 2026-12-30\n"
        );
        let dirty_info = parse_porcelain_line_blame(dirty.as_bytes(), "俊鑫", "未提交的本地修改")
            .expect("parse uncommitted blame");
        assert!(dirty_info.is_uncommitted);
        assert_eq!(
            dirty_info.inline_label(),
            "俊鑫, 尚未提交 · 未提交的本地修改"
        );
    }

    #[tokio::test]
    async fn resolves_committed_staged_deleted_and_uncommitted_lines_in_real_repo() {
        let dir = std::env::temp_dir().join(format!("gitnest-blame-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp repo");
        let adapter = GitCliAdapter::new(GitProcessRunner::new());
        let r = adapter.runner();
        r.run_writable(&dir, &["init"], None, None).await.unwrap();
        r.run_writable(&dir, &["config", "user.name", "wuyanting"], None, None)
            .await
            .unwrap();
        r.run_writable(&dir, &["config", "user.email", "w@test.local"], None, None)
            .await
            .unwrap();

        let fp = dir.join("Demo.java");
        std::fs::write(&fp, "line1_base\nline2_old\nline3_keep\n").unwrap();
        r.run_writable(&dir, &["add", "Demo.java"], None, None)
            .await
            .unwrap();
        r.run_writable(&dir, &["commit", "-m", "feat: 初始版本"], None, None)
            .await
            .unwrap();

        r.run_writable(&dir, &["config", "user.name", "俊鑫"], None, None)
            .await
            .unwrap();
        std::fs::write(&fp, "line1_base\nline2_staged\nline3_keep\n").unwrap();
        r.run_writable(&dir, &["add", "Demo.java"], None, None)
            .await
            .unwrap();

        let req = |source, side, line_number| LineBlameRequest {
            source,
            side,
            file_path: "Demo.java".to_string(),
            original_path: None,
            line_number,
        };

        let s_orig = adapter
            .read_line_blame(
                &dir,
                &req(
                    DiffBlameSource::WorkingStaged,
                    DiffBlameTargetSide::Original,
                    2,
                ),
                None,
            )
            .await
            .unwrap();
        assert_eq!(s_orig.author, "wuyanting");
        assert_eq!(s_orig.summary, "feat: 初始版本");

        let s_ctx = adapter
            .read_line_blame(
                &dir,
                &req(
                    DiffBlameSource::WorkingStaged,
                    DiffBlameTargetSide::Modified,
                    1,
                ),
                None,
            )
            .await
            .unwrap();
        assert_eq!(s_ctx.author, "wuyanting");

        let s_add = adapter
            .read_line_blame(
                &dir,
                &req(
                    DiffBlameSource::WorkingStaged,
                    DiffBlameTargetSide::Modified,
                    2,
                ),
                None,
            )
            .await
            .unwrap();
        assert_eq!(s_add.inline_label(), "俊鑫, 尚未提交 · 已暂存待提交的修改");

        std::fs::write(&fp, "line1_base\nline2_staged\nline3_dirty\n").unwrap();
        let u_orig = adapter
            .read_line_blame(
                &dir,
                &req(
                    DiffBlameSource::WorkingUnstaged,
                    DiffBlameTargetSide::Original,
                    3,
                ),
                None,
            )
            .await
            .unwrap();
        assert_eq!(u_orig.author, "wuyanting");

        let u_mod = adapter
            .read_line_blame(
                &dir,
                &req(
                    DiffBlameSource::WorkingUnstaged,
                    DiffBlameTargetSide::Modified,
                    3,
                ),
                None,
            )
            .await
            .unwrap();
        assert_eq!(u_mod.inline_label(), "俊鑫, 尚未提交 · 未提交的本地修改");

        let patch = "@@ -1,3 +1,3 @@\n line1_base\n-line2_staged\n+line2_worktree\n line3_dirty\n";
        let plan = gitnest_core::extract_patch_blame_plan(patch);
        assert_eq!(plan.orig_ranges, vec![(1, 3)]);
        assert_eq!(plan.unchanged_orig_to_mod, vec![(1, 1), (3, 3)]);
        assert_eq!(plan.added_mod_lines, vec![2]);

        let mut streamed = HashMap::new();
        adapter
            .stream_file_diff_blame(
                &dir,
                &FileDiffBlamePreloadRequest {
                    source: DiffBlameSource::WorkingUnstaged,
                    file_path: "Demo.java".to_string(),
                    original_path: None,
                    has_staged_and_unstaged: false,
                    plan,
                },
                |side, ln, info| {
                    streamed.insert((side, ln), info.clone());
                },
            )
            .await
            .unwrap();
        assert_eq!(
            streamed
                .get(&(DiffBlameTargetSide::Modified, 1))
                .unwrap()
                .author,
            "wuyanting"
        );
        assert!(
            streamed
                .get(&(DiffBlameTargetSide::Modified, 2))
                .unwrap()
                .is_uncommitted
        );
        assert_eq!(
            streamed
                .get(&(DiffBlameTargetSide::Original, 3))
                .unwrap()
                .author,
            "wuyanting"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_deduplicated_multi_line_porcelain_stream_reusing_seen_commit_metadata() {
        let multi = concat!(
            "3a9f8c7d1234567890abcdef1234567890abcdef 83 83 2\n",
            "author 俊鑫\n",
            "author-time 1754020800\n",
            "author-tz +0800\n",
            "summary refactor: 优化代码格式\n",
            "filename Demo.java\n",
            "\tline 83\n",
            "3a9f8c7d1234567890abcdef1234567890abcdef 84 84\n",
            "\tline 84\n"
        );
        let map = parse_porcelain_multi_line_blame(multi.as_bytes(), "俊鑫", "未提交");
        assert_eq!(map.get(&83).unwrap().author, "俊鑫");
        assert_eq!(
            map.get(&84).unwrap().inline_label(),
            "俊鑫, 2025年8月1日 · refactor: 优化代码格式"
        );
    }
}
