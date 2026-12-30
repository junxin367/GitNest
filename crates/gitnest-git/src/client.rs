use crate::parsers::{
    detect_workflow_progress, parse_commit_log_z, parse_diff_numstat_z,
    parse_status_porcelain_v2_z, parse_worktree_list_porcelain_z, resolve_git_dir,
};
use crate::process::{CancelReceiver, GitProcessRunner};
use gitnest_core::{
    CommitSummary, GitNestError, RepositoryStatusSnapshot, Result, WorkspaceRepository,
    WorkspaceWorktree, deterministic_id, normalize_path_identity,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const MAX_UNTRACKED_STAT_CACHE_ENTRIES: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CachedUntrackedLineStat {
    pub len: u64,
    pub mtime_ns: u64,
    pub lines: Option<u32>,
    pub is_binary: bool,
}

#[derive(Debug, Clone)]
pub struct DiscoveredWorktreeSet {
    pub repository: WorkspaceRepository,
    pub worktrees: Vec<WorkspaceWorktree>,
}

#[derive(Debug, Clone, Default)]
pub struct GitCliAdapter {
    pub(crate) runner: GitProcessRunner,
    pub(crate) untracked_stat_cache: Arc<Mutex<HashMap<PathBuf, CachedUntrackedLineStat>>>,
    pub(crate) user_name_cache: Arc<Mutex<HashMap<PathBuf, String>>>,
}

impl GitCliAdapter {
    pub fn new(runner: GitProcessRunner) -> Self {
        Self {
            runner,
            untracked_stat_cache: Arc::new(Mutex::new(HashMap::new())),
            user_name_cache: Arc::new(Mutex::new(HashMap::new())),
        }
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
        let common_raw = String::from_utf8_lossy(&common_out.stdout)
            .trim()
            .to_string();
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
            let git_dir = resolve_git_dir(&item.path).map(|p| p.to_string_lossy().into_owned());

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
        let status_fut = self.runner.run_readonly(
            worktree_path,
            &["status", "--porcelain=v2", "--branch", "-z", "-uall"],
            cancel.clone(),
        );
        let head_fut = self.read_head_commit_summary(worktree_path, cancel.clone());
        let (status_res, head_res) = tokio::join!(status_fut, head_fut);
        let status_out = status_res?;
        let recent_commit = head_res.ok().flatten();

        let workflow = resolve_git_dir(worktree_path)
            .map(|gd| detect_workflow_progress(&gd))
            .unwrap_or_default();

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
        snap.changes_revision = Some(compute_changes_revision(worktree_path, &snap));
        Ok(snap)
    }

    async fn populate_snapshot_line_stats(
        &self,
        worktree_path: &Path,
        snap: &mut RepositoryStatusSnapshot,
        cancel: Option<CancelReceiver>,
    ) {
        let has_staged = snap.staged > 0;
        let has_unstaged = snap.unstaged > 0;
        let staged_cancel = cancel.clone();
        let staged_fut = async move {
            if has_staged {
                self.runner
                    .run_readonly(
                        worktree_path,
                        &["diff", "--cached", "--numstat", "-z"],
                        staged_cancel,
                    )
                    .await
                    .map(|o| parse_diff_numstat_z(&o.stdout))
                    .unwrap_or_default()
            } else {
                std::collections::HashMap::new()
            }
        };
        let unstaged_fut = async move {
            if has_unstaged {
                self.runner
                    .run_readonly(worktree_path, &["diff", "--numstat", "-z"], cancel)
                    .await
                    .map(|o| parse_diff_numstat_z(&o.stdout))
                    .unwrap_or_default()
            } else {
                std::collections::HashMap::new()
            }
        };
        let (staged_map, unstaged_map) = tokio::join!(staged_fut, unstaged_fut);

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
                let full = to_verbatim_disk_path(&worktree_path.join(&item.path));
                if let Some((lines_opt, is_bin)) =
                    read_or_cached_untracked_line_stat(&self.untracked_stat_cache, &full)
                {
                    if is_bin {
                        item.is_binary = true;
                    } else if let Some(lines) = lines_opt {
                        item.unstaged_additions = Some(lines);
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
}

pub(crate) fn resolve_contained_path(worktree_path: &Path, relative_path: &str) -> Result<PathBuf> {
    use std::path::Component;
    let rel = Path::new(relative_path);
    if relative_path.is_empty()
        || rel.is_absolute()
        || rel.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(GitNestError::Workspace(format!(
            "拒绝访问工作树目录之外的文件路径: {relative_path}"
        )));
    }
    Ok(worktree_path.join(rel))
}

/// 将本地路径规范化为 Windows 逐字扩展路径（`\\?\D:\...`），绕过 `CON`/`NUL`/`AUX` 等 DOS 设备名与尾部空格/句点限制
pub(crate) fn to_verbatim_disk_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        };
        let raw = abs.to_string_lossy().replace('/', "\\");
        if let Some(rest) = raw.strip_prefix(r"\\?\") {
            return PathBuf::from(format!(r"\\?\{}", collapse_win_segments(rest)));
        }
        if raw.starts_with(r"\\.\") {
            return PathBuf::from(raw);
        }
        if let Some(unc) = raw.strip_prefix(r"\\") {
            return PathBuf::from(format!(r"\\?\UNC\{}", collapse_win_segments(unc)));
        }
        let cleaned = collapse_win_segments(&raw);
        if cleaned.as_bytes().get(1) == Some(&b':') {
            return PathBuf::from(format!(r"\\?\{cleaned}"));
        }
        PathBuf::from(cleaned)
    }
    #[cfg(not(windows))]
    {
        path.to_path_buf()
    }
}

#[cfg(windows)]
fn collapse_win_segments(input: &str) -> String {
    let mut prefix = String::new();
    let rest = if input.as_bytes().get(1) == Some(&b':') {
        prefix.push_str(&input[..2]);
        &input[2..]
    } else {
        input
    };
    let mut stack: Vec<&str> = Vec::new();
    for seg in rest.split('\\') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            let _ = stack.pop();
        } else {
            stack.push(seg);
        }
    }
    if !prefix.is_empty() {
        if stack.is_empty() {
            format!(r"{prefix}\")
        } else {
            format!(r"{prefix}\{}", stack.join(r"\"))
        }
    } else {
        stack.join(r"\")
    }
}

/// 检测路径是否包含 Windows 保留设备名（如 `CON`、`PRN`、`AUX`、`NUL`、`COM1..9`、`LPT1..9`）或末尾空格/句点
pub(crate) fn is_windows_reserved_device_path(relative_path: &str) -> bool {
    for seg in relative_path.split(['/', '\\']) {
        if seg.is_empty() {
            continue;
        }
        if seg.ends_with(' ') || seg.ends_with('.') {
            return true;
        }
        let stem = seg
            .split('.')
            .next()
            .unwrap_or(seg)
            .trim_end_matches([' ', '.']);
        let upper = stem.to_ascii_uppercase();
        if matches!(
            upper.as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "CONIN$"
                | "CONOUT$"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "COM\u{00b9}"
                | "COM\u{00b2}"
                | "COM\u{00b3}"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
                | "LPT\u{00b9}"
                | "LPT\u{00b2}"
                | "LPT\u{00b3}"
        ) {
            return true;
        }
    }
    false
}

struct DualFnvHasher {
    h1: u64,
    h2: u64,
}

impl DualFnvHasher {
    fn new() -> Self {
        Self {
            h1: 0xcbf2_9ce4_8422_2325,
            h2: 0x8422_2325_cbf2_9ce4,
        }
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.h1 ^= b as u64;
            self.h1 = self.h1.wrapping_mul(0x0000_0100_0000_01b3);
            self.h2 = self.h2.wrapping_mul(0x0000_0100_0000_01b3) ^ (b as u64);
        }
        self.h1 ^= 0xff;
        self.h1 = self.h1.wrapping_mul(0x0000_0100_0000_01b3);
    }

    fn write_str(&mut self, s: &str) {
        self.write_u64(s.len() as u64);
        self.write_bytes(s.as_bytes());
    }

    fn write_opt_str(&mut self, opt: Option<&str>) {
        match opt {
            Some(s) => {
                self.write_bytes(&[1]);
                self.write_str(s);
            }
            None => self.write_bytes(&[0]),
        }
    }

    fn write_u64(&mut self, v: u64) {
        self.write_bytes(&v.to_le_bytes());
    }

    fn write_opt_u32(&mut self, opt: Option<u32>) {
        match opt {
            Some(v) => {
                self.write_bytes(&[1]);
                self.write_u64(v as u64);
            }
            None => self.write_bytes(&[0]),
        }
    }

    fn write_file_stamp(&mut self, path: &Path) {
        let verbatim = to_verbatim_disk_path(path);
        match std::fs::symlink_metadata(&verbatim) {
            Ok(meta) => {
                let kind_tag = if meta.is_file() {
                    1u8
                } else if meta.is_dir() {
                    2u8
                } else {
                    3u8
                };
                let mtime_ns = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(0);
                self.write_bytes(&[kind_tag]);
                self.write_u64(meta.len());
                self.write_u64(mtime_ns);
            }
            Err(_) => {
                self.write_bytes(&[0]);
            }
        }
    }

    fn finish_hex(&self) -> String {
        format!("rev-{:016x}{:016x}", self.h1, self.h2)
    }
}

fn compute_changes_revision(worktree_path: &Path, snap: &RepositoryStatusSnapshot) -> String {
    let mut h = DualFnvHasher::new();
    h.write_opt_str(snap.branch.as_deref());
    h.write_str(&snap.head);
    h.write_u64(snap.staged as u64);
    h.write_u64(snap.unstaged as u64);
    h.write_u64(snap.untracked as u64);
    h.write_u64(snap.conflicted as u64);
    h.write_str(&format!("{:?}", snap.workflow));

    if (snap.staged > 0 || snap.conflicted > 0)
        && let Some(git_dir) = resolve_git_dir(worktree_path)
    {
        h.write_file_stamp(&git_dir.join("index"));
    }

    h.write_u64(snap.changes.len() as u64);
    for item in &snap.changes {
        h.write_str(&item.path);
        h.write_opt_str(item.original_path.as_deref());
        h.write_str(&format!(
            "{:?}:{:?}",
            item.index_status, item.worktree_status
        ));
        h.write_opt_u32(item.staged_additions);
        h.write_opt_u32(item.staged_deletions);
        h.write_opt_u32(item.unstaged_additions);
        h.write_opt_u32(item.unstaged_deletions);
        h.write_bytes(&[u8::from(item.is_binary)]);
        h.write_file_stamp(&worktree_path.join(&item.path));
    }
    h.finish_hex()
}

fn read_or_cached_untracked_line_stat(
    cache: &Mutex<HashMap<PathBuf, CachedUntrackedLineStat>>,
    verbatim_path: &Path,
) -> Option<(Option<u32>, bool)> {
    let meta = std::fs::symlink_metadata(verbatim_path).ok()?;
    if !meta.is_file() || meta.len() > 1_048_576 {
        return None;
    }
    let len = meta.len();
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    if let Ok(guard) = cache.lock()
        && let Some(hit) = guard.get(verbatim_path)
        && hit.len == len
        && hit.mtime_ns == mtime_ns
    {
        return Some((hit.lines, hit.is_binary));
    }
    let bytes = std::fs::read(verbatim_path).ok()?;
    let (lines, is_binary) = if crate::encoding::is_probably_binary_bytes(&bytes) {
        (None, true)
    } else if crate::encoding::has_utf16_bom(&bytes) {
        let decoded = crate::encoding::decode_raw_file_bytes_lossless(&bytes);
        (Some(decoded.lines().count() as u32), false)
    } else {
        let nl = bytes.iter().filter(|&&b| b == b'\n').count();
        let count = if bytes.is_empty() {
            0
        } else if bytes.ends_with(b"\n") {
            nl
        } else {
            nl + 1
        };
        (Some(count as u32), false)
    };
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= MAX_UNTRACKED_STAT_CACHE_ENTRIES && !guard.contains_key(verbatim_path) {
            guard.clear();
        }
        guard.insert(
            verbatim_path.to_path_buf(),
            CachedUntrackedLineStat {
                len,
                mtime_ns,
                lines,
                is_binary,
            },
        );
    }
    Some((lines, is_binary))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untracked_line_stat_cache_hits_and_invalidates_on_change() {
        let cache: Mutex<HashMap<PathBuf, CachedUntrackedLineStat>> = Mutex::new(HashMap::new());
        let dir = std::env::temp_dir().join(format!(
            "gitnest-untracked-cache-test-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let file_a = to_verbatim_disk_path(&dir.join("sample.rs"));
        std::fs::write(&file_a, "fn a() {}\nfn b() {}\n").unwrap();

        let first = read_or_cached_untracked_line_stat(&cache, &file_a);
        assert_eq!(first, Some((Some(2), false)));
        assert_eq!(cache.lock().unwrap().len(), 1);

        // Same metadata hits cache cleanly
        let second = read_or_cached_untracked_line_stat(&cache, &file_a);
        assert_eq!(second, Some((Some(2), false)));

        // Modifying content changes file length/mtime and invalidates cached count
        std::fs::write(&file_a, "fn a() {}\nfn b() {}\nfn c() {}\n").unwrap();
        let updated = read_or_cached_untracked_line_stat(&cache, &file_a);
        assert_eq!(updated, Some((Some(3), false)));

        // Binary NUL byte detection
        let bin_file = to_verbatim_disk_path(&dir.join("logo.bin"));
        std::fs::write(&bin_file, [0x89, b'P', b'N', b'G', 0x00, 0x01]).unwrap();
        assert_eq!(
            read_or_cached_untracked_line_stat(&cache, &bin_file),
            Some((None, true))
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
