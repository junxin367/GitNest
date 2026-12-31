use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChangeKind {
    Ordinary,
    Renamed,
    Unmerged,
    Untracked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StagingSection {
    Conflicted,
    Staged,
    Unstaged,
    Untracked,
}

impl StagingSection {
    pub fn label(self) -> &'static str {
        match self {
            Self::Conflicted => "合并冲突",
            Self::Staged => "已暂存",
            Self::Unstaged => "未暂存",
            Self::Untracked => "未跟踪",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedPath {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_path: Option<String>,
    pub index_status: String,
    pub worktree_status: String,
    pub kind: ChangeKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub additions: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deletions: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staged_additions: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staged_deletions: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unstaged_additions: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unstaged_deletions: Option<u32>,
    #[serde(default)]
    pub is_binary: bool,
}

impl ChangedPath {
    pub fn section_line_stats(&self, for_staged: bool) -> Option<(u32, u32)> {
        if self.is_conflicted() || self.is_binary {
            return None;
        }
        let single_section = !(self.is_staged() && self.is_unstaged());
        if for_staged {
            self.staged_additions
                .zip(self.staged_deletions)
                .or_else(|| {
                    single_section
                        .then(|| self.additions.zip(self.deletions))
                        .flatten()
                })
        } else {
            self.unstaged_additions
                .zip(self.unstaged_deletions)
                .or_else(|| {
                    single_section
                        .then(|| self.additions.zip(self.deletions))
                        .flatten()
                })
        }
    }

    pub fn is_conflicted(&self) -> bool {
        self.kind == ChangeKind::Unmerged
    }

    pub fn is_staged(&self) -> bool {
        !self.is_conflicted()
            && self.kind != ChangeKind::Untracked
            && self.index_status != "."
            && self.index_status != "?"
    }

    pub fn is_unstaged(&self) -> bool {
        !self.is_conflicted()
            && self.kind != ChangeKind::Untracked
            && self.worktree_status != "."
            && self.worktree_status != "?"
    }

    pub fn is_untracked(&self) -> bool {
        self.kind == ChangeKind::Untracked
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WorkflowKind {
    #[default]
    Normal,
    Merge,
    RebaseInteractive,
    RebaseApply,
    Am,
    CherryPick,
    Revert,
    Bisect,
}

impl WorkflowKind {
    pub fn is_active(self) -> bool {
        self != Self::Normal
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "正常",
            Self::Merge => "Merge 合并进行中",
            Self::RebaseInteractive => "交互式 Rebase 进行中",
            Self::RebaseApply => "Rebase 应用进行中",
            Self::Am => "Patch 应用进行中",
            Self::CherryPick => "Cherry-pick 进行中",
            Self::Revert => "Revert 撤销进行中",
            Self::Bisect => "Bisect 二分定位中",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowProgress {
    pub kind: WorkflowKind,
    pub current_step: Option<u32>,
    pub total_steps: Option<u32>,
    pub head_name: Option<String>,
    pub onto_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_commit_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_commit_subject: Option<String>,
    #[serde(default)]
    pub is_empty_replay: bool,
    #[serde(default)]
    pub no_commit_replay: bool,
    #[serde(default)]
    pub can_keep_empty: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continue_blocked_reason: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitSummary {
    pub hash: String,
    pub short_hash: String,
    pub subject: String,
    pub author_name: String,
    pub author_email: String,
    pub authored_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub committed_at: Option<String>,
    pub parent_hashes: Vec<String>,
    #[serde(default)]
    pub refs: Vec<String>,
    #[serde(default)]
    pub is_stash: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stash_ref: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitFileStat {
    pub path: String,
    pub additions: Option<u32>,
    pub deletions: Option<u32>,
    pub binary: bool,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitDetail {
    pub summary: CommitSummary,
    pub committer_name: String,
    pub committer_email: String,
    pub committed_at: String,
    pub body: String,
    pub files: Vec<CommitFileStat>,
    pub total_additions: u32,
    pub total_deletions: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DagEdge {
    pub from_lane: usize,
    pub to_lane: usize,
    pub color_index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitGraphRow {
    pub commit: CommitSummary,
    pub commit_lane: usize,
    pub color_index: usize,
    pub max_lanes: usize,
    pub active_vertical_lanes: Vec<(usize, usize)>,
    pub merge_curves_in: Vec<DagEdge>,
    pub branch_curves_out: Vec<DagEdge>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryStatusSnapshot {
    pub repository_id: String,
    pub worktree_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub head: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub staged: u32,
    pub unstaged: u32,
    pub untracked: u32,
    pub conflicted: u32,
    #[serde(default)]
    pub changes: Vec<ChangedPath>,
    #[serde(default)]
    pub workflow: WorkflowProgress,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes_revision: Option<String>,
    #[serde(default)]
    pub refresh_pending: bool,
    #[serde(default)]
    pub stale: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recent_commit: Option<CommitSummary>,
    pub refreshed_at: String,
    #[serde(default)]
    pub content_version: u64,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_snapshot_error"
    )]
    pub error: Option<String>,
}

fn deserialize_snapshot_error<'de, D>(
    deserializer: D,
) -> std::result::Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum RawSnapError {
        Text(String),
        Obj {
            #[serde(default)]
            code: String,
            #[serde(default)]
            message: String,
        },
    }
    let opt = Option::<RawSnapError>::deserialize(deserializer)?;
    Ok(opt.map(|item| match item {
        RawSnapError::Text(s) => s,
        RawSnapError::Obj { code, message } => {
            if message.is_empty() {
                code
            } else if code.is_empty() {
                message
            } else {
                format!("{code}: {message}")
            }
        }
    }))
}

impl RepositoryStatusSnapshot {
    pub fn total_changes(&self) -> u32 {
        self.staged + self.unstaged + self.untracked + self.conflicted
    }

    pub fn is_dirty(&self) -> bool {
        self.total_changes() > 0 || self.workflow.kind.is_active()
    }

    pub fn needs_sync(&self) -> bool {
        self.ahead > 0 || self.behind > 0
    }

    /// 零延迟乐观投影：将指定（或全部）路径立即转为已暂存状态，供 UI 瞬时响应并在后台异步对齐精确 Git 状态
    pub fn project_stage_paths(&mut self, paths: Option<&[String]>) {
        let filter: Option<std::collections::HashSet<&str>> =
            paths.map(|list| list.iter().map(String::as_str).collect());
        self.changes.retain_mut(|c| {
            if let Some(ref set) = filter
                && !set.contains(c.path.as_str())
            {
                return true;
            }
            if c.is_untracked() {
                c.kind = ChangeKind::Ordinary;
                c.index_status = "A".into();
                c.worktree_status = ".".into();
                if c.is_binary {
                    c.staged_additions = None;
                    c.staged_deletions = None;
                } else {
                    c.staged_additions = c.unstaged_additions.or(c.additions);
                    c.staged_deletions = c.unstaged_deletions.or(c.deletions).or(Some(0));
                }
                c.unstaged_additions = None;
                c.unstaged_deletions = None;
                c.additions = c.staged_additions;
                c.deletions = c.staged_deletions;
                return true;
            }
            if !c.is_conflicted() && c.is_unstaged() {
                if c.index_status == "A" && c.worktree_status == "D" {
                    return false;
                }
                if !c.is_staged() {
                    c.index_status = c.worktree_status.clone();
                    c.staged_additions = c.unstaged_additions.or(c.additions);
                    c.staged_deletions = c.unstaged_deletions.or(c.deletions);
                } else {
                    if c.worktree_status == "D" {
                        c.index_status = "D".into();
                    }
                    if !c.is_binary {
                        c.staged_additions = Some(
                            c.staged_additions.unwrap_or(0) + c.unstaged_additions.unwrap_or(0),
                        );
                        c.staged_deletions = Some(
                            c.staged_deletions.unwrap_or(0) + c.unstaged_deletions.unwrap_or(0),
                        );
                    }
                }
                c.worktree_status = ".".into();
                c.unstaged_additions = None;
                c.unstaged_deletions = None;
                c.additions = c.staged_additions;
                c.deletions = c.staged_deletions;
            }
            true
        });
        self.recompute_counts_and_provisional_revision();
    }

    /// 零延迟乐观投影：将指定（或全部）已暂存路径立即恢复至未暂存/未跟踪状态
    pub fn project_unstage_paths(&mut self, paths: Option<&[String]>) {
        let filter: Option<std::collections::HashSet<&str>> =
            paths.map(|list| list.iter().map(String::as_str).collect());
        self.changes.retain_mut(|c| {
            if let Some(ref set) = filter
                && !set.contains(c.path.as_str())
            {
                return true;
            }
            if !c.is_staged() {
                return true;
            }
            if c.index_status == "A" {
                if c.worktree_status == "D" {
                    return false;
                }
                c.kind = ChangeKind::Untracked;
                c.index_status = "?".into();
                c.worktree_status = "?".into();
                if c.is_binary {
                    c.unstaged_additions = None;
                    c.unstaged_deletions = None;
                } else {
                    c.unstaged_additions =
                        Some(c.staged_additions.unwrap_or(0) + c.unstaged_additions.unwrap_or(0));
                    c.unstaged_deletions = Some(0);
                }
                c.staged_additions = None;
                c.staged_deletions = None;
                c.additions = c.unstaged_additions;
                c.deletions = c.unstaged_deletions;
            } else {
                if c.worktree_status == "." {
                    c.worktree_status = if c.index_status == "R" || c.index_status == "C" {
                        "M".into()
                    } else {
                        c.index_status.clone()
                    };
                }
                c.kind = ChangeKind::Ordinary;
                c.original_path = None;
                c.index_status = ".".into();
                if c.is_binary {
                    c.unstaged_additions = None;
                    c.unstaged_deletions = None;
                } else {
                    c.unstaged_additions =
                        Some(c.staged_additions.unwrap_or(0) + c.unstaged_additions.unwrap_or(0));
                    c.unstaged_deletions =
                        Some(c.staged_deletions.unwrap_or(0) + c.unstaged_deletions.unwrap_or(0));
                }
                c.staged_additions = None;
                c.staged_deletions = None;
                c.additions = c.unstaged_additions;
                c.deletions = c.unstaged_deletions;
            }
            true
        });
        self.recompute_counts_and_provisional_revision();
    }

    /// 零延迟乐观投影：从变更快照中立即移除已丢弃/删除的跟踪与未跟踪路径
    pub fn project_discard_paths(&mut self, tracked: &[String], untracked: &[String]) {
        let mut drop_set: std::collections::HashSet<&str> =
            tracked.iter().map(String::as_str).collect();
        drop_set.extend(untracked.iter().map(String::as_str));
        if drop_set.is_empty() {
            return;
        }
        self.changes.retain(|c| !drop_set.contains(c.path.as_str()));
        self.recompute_counts_and_provisional_revision();
    }

    fn recompute_counts_and_provisional_revision(&mut self) {
        let mut staged = 0u32;
        let mut unstaged = 0u32;
        let mut untracked = 0u32;
        let mut conflicted = 0u32;
        for c in &self.changes {
            if c.is_conflicted() {
                conflicted += 1;
            } else if c.is_untracked() {
                untracked += 1;
            } else {
                if c.is_staged() {
                    staged += 1;
                }
                if c.is_unstaged() {
                    unstaged += 1;
                }
            }
        }
        self.staged = staged;
        self.unstaged = unstaged;
        self.untracked = untracked;
        self.conflicted = conflicted;
        self.content_version = self.content_version.wrapping_add(1);
        self.changes_revision = Some(format!(
            "opt-{}-{staged}-{unstaged}-{untracked}-{conflicted}",
            self.content_version
        ));
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchInfo {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_name: Option<String>,
    pub is_remote: bool,
    pub is_current: bool,
    pub head_hash: String,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub subject: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub is_merged: bool,
    pub checked_out_worktree_path: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StashEntry {
    pub stash_ref: String,
    pub hash: String,
    pub subject: String,
    pub authored_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_commit: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedRemote {
    pub name: String,
    pub fetch_url: String,
    pub push_url: String,
    #[serde(default)]
    pub push_urls: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedTag {
    pub name: String,
    pub target_hash: String,
    pub subject: String,
    pub created_at: String,
    #[serde(default)]
    pub is_annotated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryQueryOptions {
    pub refs: Vec<String>,
    pub all_refs: bool,
    pub keyword: Option<String>,
    pub author: Option<String>,
    pub since: Option<String>,
    pub until: Option<String>,
    pub file_path: Option<String>,
    pub offset: usize,
    pub limit: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MediaPreviewKind {
    Image,
    Video,
    Audio,
    Oversized,
    Unavailable,
    DecodeError,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffMediaPreview {
    pub kind: MediaPreviewKind,
    pub mime_type: String,
    pub byte_size: u64,
    pub temp_file_path: Option<String>,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileHistoryEntry {
    pub commit: CommitSummary,
    pub file_path: String,
    pub previous_path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GitIgnoreScope {
    ExactFile,
    ParentDirectory,
    Extension,
}

impl GitIgnoreScope {
    pub fn build_pattern(self, relative_path: &str) -> String {
        let clean = relative_path.replace('\\', "/");
        match self {
            Self::ExactFile => format!("/{clean}"),
            Self::ParentDirectory => match clean.rsplit_once('/') {
                Some((dir, _)) => format!("/{dir}/"),
                None => format!("/{clean}"),
            },
            Self::Extension => match clean.rsplit_once('.') {
                Some((_, ext)) if !ext.contains('/') => format!("*.{ext}"),
                _ => format!("/{clean}"),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IgnoreTargetFile {
    #[default]
    Gitignore,
    LocalExclude,
}

impl IgnoreTargetFile {
    pub fn label(self) -> &'static str {
        match self {
            Self::Gitignore => ".gitignore（仓库共享）",
            Self::LocalExclude => ".git/info/exclude（仅本机私有）",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ResetMode {
    Soft,
    #[default]
    Mixed,
    Hard,
}

impl ResetMode {
    pub fn flag(self) -> &'static str {
        match self {
            Self::Soft => "--soft",
            Self::Mixed => "--mixed",
            Self::Hard => "--hard",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Soft => "Soft（保留暂存区）",
            Self::Mixed => "Mixed（保留工作区修改）",
            Self::Hard => "Hard（彻底丢弃未提交修改）",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiffBlameTargetSide {
    Original,
    Modified,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiffBlameSource {
    WorkingUnstaged,
    WorkingStaged,
    WorkingUntracked,
    WorkingConflicted,
    Revision { commit_oid: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LineBlameRequest {
    pub source: DiffBlameSource,
    pub side: DiffBlameTargetSide,
    pub file_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_path: Option<String>,
    pub line_number: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LineBlameInfo {
    pub commit_oid: String,
    pub short_oid: String,
    pub author: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_email: Option<String>,
    pub date_text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_datetime_text: Option<String>,
    pub summary: String,
    pub is_uncommitted: bool,
}

impl LineBlameInfo {
    /// 格式化行尾内联 Blame 文案：`<修改人>, <YYYY年M月D日> · <提交摘要>`
    pub fn inline_label(&self) -> String {
        if self.summary.trim().is_empty() {
            format!("{}, {}", self.author, self.date_text)
        } else {
            format!("{}, {} · {}", self.author, self.date_text, self.summary)
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchBlamePlan {
    pub orig_ranges: Vec<(u32, u32)>,
    pub mod_ranges: Vec<(u32, u32)>,
    pub unchanged_orig_to_mod: Vec<(u32, u32)>,
    pub added_mod_lines: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDiffBlamePreloadRequest {
    pub source: DiffBlameSource,
    pub file_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_path: Option<String>,
    #[serde(default)]
    pub has_staged_and_unstaged: bool,
    pub plan: PatchBlamePlan,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDiffBlameMap {
    pub original_lines: std::collections::HashMap<u32, LineBlameInfo>,
    pub modified_lines: std::collections::HashMap<u32, LineBlameInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConflictDiffBasis {
    /// 工作区文件 vs 当前分支 (HEAD / :2: Ours)，展示未解决冲突标记或编辑器修改后的差异
    #[default]
    WorkingVsOurs,
    /// 当前分支 (:2: Ours) vs 传入修改 (:3: Theirs)，用于工作区已与当前分支一致或单侧删除时的对比
    OursVsTheirs,
    /// 单侧完整文件快照（如双侧新增无基线或单侧保留/删除）
    WholeFileSnapshot,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictDiffPreview {
    pub patch: String,
    pub marker_count: usize,
    pub basis: ConflictDiffBasis,
}

pub fn count_conflict_markers(text: &str) -> usize {
    text.lines()
        .enumerate()
        .filter(|(ix, raw)| {
            let clean = if *ix == 0 {
                raw.trim_start_matches('\u{feff}')
            } else {
                *raw
            };
            let trimmed = clean.trim_end_matches(['\r', '\n']);
            trimmed
                .strip_prefix("<<<<<<<")
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
        })
        .count()
}

fn coalesce_blame_ranges(mut raw: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    if raw.len() <= 1 {
        return raw;
    }
    raw.sort_unstable_by_key(|r| r.0);
    let gap = if raw.len() > 20 { 60 } else { 8 };
    let mut merged: Vec<(u32, u32)> = Vec::with_capacity(raw.len());
    for (s, e) in raw {
        if let Some(last) = merged.last_mut()
            && s <= last.1.saturating_add(gap)
        {
            last.1 = last.1.max(e);
        } else {
            merged.push((s, e));
        }
    }
    merged
}

fn parse_hunk_side_spec(spec: &str) -> Option<(u32, u32)> {
    match spec.split_once(',') {
        Some((s, c)) => Some((s.parse().ok()?, c.parse().ok()?)),
        None => Some((spec.parse().ok()?, 1)),
    }
}

pub fn extract_patch_blame_plan(raw_patch: &str) -> PatchBlamePlan {
    let mut orig_ranges = Vec::new();
    let mut mod_ranges = Vec::new();
    let mut unchanged = Vec::new();
    let mut added_mod = Vec::new();
    let mut cur_orig = 0u32;
    let mut cur_mod = 0u32;
    let mut rem_orig = 0u32;
    let mut rem_mod = 0u32;

    for line in raw_patch.lines() {
        if line.starts_with("diff --git ") {
            rem_orig = 0;
            rem_mod = 0;
            continue;
        }
        if rem_orig == 0 && rem_mod == 0 && (line.starts_with("--- ") || line.starts_with("+++ ")) {
            continue;
        }
        if let Some(rest) = line.strip_prefix("@@ -") {
            if let Some((hdr, _)) = rest.split_once(" @@")
                && let Some((o_str, m_str)) = hdr.split_once(" +")
                && let (Some((o_s, o_c)), Some((m_s, m_c))) =
                    (parse_hunk_side_spec(o_str), parse_hunk_side_spec(m_str))
            {
                if o_c > 0 && o_s > 0 {
                    orig_ranges.push((o_s, o_s + o_c - 1));
                }
                if m_c > 0 && m_s > 0 {
                    mod_ranges.push((m_s, m_s + m_c - 1));
                }
                cur_orig = o_s.max(1);
                cur_mod = m_s.max(1);
                rem_orig = o_c;
                rem_mod = m_c;
            }
            continue;
        }
        if rem_orig == 0 && rem_mod == 0 {
            continue;
        }
        if line.starts_with('\\') {
            continue;
        }
        if line.starts_with('-') && rem_orig > 0 {
            cur_orig += 1;
            rem_orig -= 1;
        } else if line.starts_with('+') && rem_mod > 0 {
            added_mod.push(cur_mod);
            cur_mod += 1;
            rem_mod -= 1;
        } else if (line.starts_with(' ') || line.is_empty()) && rem_orig > 0 && rem_mod > 0 {
            unchanged.push((cur_orig, cur_mod));
            cur_orig += 1;
            cur_mod += 1;
            rem_orig -= 1;
            rem_mod -= 1;
        }
    }

    PatchBlamePlan {
        orig_ranges: coalesce_blame_ranges(orig_ranges),
        mod_ranges: coalesce_blame_ranges(mod_ranges),
        unchanged_orig_to_mod: unchanged,
        added_mod_lines: added_mod,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_patch_blame_plan_tracks_empty_context_and_dash_prefix_lines() {
        let patch = concat!(
            "diff --git a/Demo.sql b/Demo.sql\n",
            "--- a/Demo.sql\n",
            "+++ b/Demo.sql\n",
            "@@ -10,5 +10,6 @@\n",
            " SELECT 1;\n",
            "\n",
            "--- old sql comment\n",
            "+-- new sql comment\n",
            "+++ extra header-like line\n",
            " SELECT 2;\n",
            " \n",
        );
        let plan = extract_patch_blame_plan(patch);
        assert_eq!(plan.orig_ranges, vec![(10, 14)]);
        assert_eq!(plan.mod_ranges, vec![(10, 15)]);
        assert_eq!(plan.added_mod_lines, vec![12, 13]);
        assert_eq!(
            plan.unchanged_orig_to_mod,
            vec![(10, 10), (11, 11), (13, 14), (14, 15)]
        );
    }
}
