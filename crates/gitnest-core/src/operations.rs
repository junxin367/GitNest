use crate::git::{GitIgnoreScope, IgnoreTargetFile, ResetMode};
use crate::workspace::RepositoryTarget;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StashAction {
    Apply,
    Pop,
    Drop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WorkflowAction {
    Continue,
    Skip,
    KeepEmpty,
    Abort,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MergeMode {
    #[default]
    FastForward,
    NoFf,
    Squash,
}

/// 统一涵盖多仓库批量命令与单仓库/单工作树高风险操作的两阶段预检命令模型
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum GitNestCommand {
    BatchFetch {
        targets: Vec<RepositoryTarget>,
        remote: Option<String>,
        prune: bool,
    },
    BatchPullFfOnly {
        targets: Vec<RepositoryTarget>,
    },
    BatchPush {
        targets: Vec<RepositoryTarget>,
        remote: Option<String>,
        force_with_lease: bool,
    },
    BatchPruneWorktrees {
        repository_ids: Vec<String>,
    },
    SwitchBranch {
        target: RepositoryTarget,
        branch: String,
    },
    CreateBranch {
        target: RepositoryTarget,
        branch: String,
        start_point: Option<String>,
        checkout: bool,
    },
    RenameBranch {
        target: RepositoryTarget,
        old_name: String,
        new_name: String,
    },
    DeleteBranch {
        target: RepositoryTarget,
        branch: String,
        force: bool,
    },
    DeleteRemoteBranch {
        target: RepositoryTarget,
        remote: String,
        branch: String,
    },
    SetBranchUpstream {
        target: RepositoryTarget,
        branch: String,
        upstream: String,
    },
    CheckoutDetached {
        target: RepositoryTarget,
        commit_hash: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_head: Option<String>,
    },
    ResetBranch {
        target: RepositoryTarget,
        commit_hash: String,
        mode: ResetMode,
        #[serde(default)]
        confirm_discard: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_branch: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_head: Option<String>,
    },
    MergeRef {
        target: RepositoryTarget,
        target_ref: String,
        #[serde(default)]
        mode: MergeMode,
        #[serde(default)]
        no_commit: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_branch: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_head: Option<String>,
    },
    RebaseOnto {
        target: RepositoryTarget,
        target_ref: String,
        #[serde(default)]
        rebase_merges: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_branch: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_head: Option<String>,
    },
    CherryPickCommit {
        target: RepositoryTarget,
        commit_hash: String,
        #[serde(default)]
        no_commit: bool,
        #[serde(default)]
        record_origin: bool,
        #[serde(default)]
        mainline: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_branch: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_head: Option<String>,
    },
    RevertCommit {
        target: RepositoryTarget,
        commit_hash: String,
        #[serde(default)]
        no_commit: bool,
        #[serde(default)]
        mainline: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_branch: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_head: Option<String>,
    },
    AmendLastCommit {
        target: RepositoryTarget,
        new_message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_head: Option<String>,
    },
    SoftUndoLastCommit {
        target: RepositoryTarget,
        #[serde(default)]
        unstage: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_head: Option<String>,
    },
    MarkConflictsResolved {
        target: RepositoryTarget,
        paths: Vec<String>,
    },
    CreateStash {
        target: RepositoryTarget,
        #[serde(default)]
        paths: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        #[serde(default)]
        include_untracked: bool,
    },
    WorkflowStep {
        target: RepositoryTarget,
        action: WorkflowAction,
        #[serde(default)]
        message: Option<String>,
    },
    CreateWorktree {
        repository_id: String,
        new_path: String,
        branch: String,
        create_new_branch: bool,
        start_point: Option<String>,
    },
    LockWorktree {
        target: RepositoryTarget,
        reason: Option<String>,
    },
    UnlockWorktree {
        target: RepositoryTarget,
    },
    MoveWorktree {
        target: RepositoryTarget,
        new_path: String,
    },
    RemoveWorktree {
        target: RepositoryTarget,
        force: bool,
    },
    BatchRemoveWorktrees {
        targets: Vec<RepositoryTarget>,
        force: bool,
    },
    RepairWorktrees {
        target: RepositoryTarget,
    },
    AppendGitignore {
        target: RepositoryTarget,
        relative_path: String,
        scope: GitIgnoreScope,
        #[serde(default)]
        target_file: IgnoreTargetFile,
    },
    AddRemote {
        target: RepositoryTarget,
        name: String,
        url: String,
    },
    SetRemoteUrl {
        target: RepositoryTarget,
        name: String,
        url: String,
    },
    RenameRemote {
        target: RepositoryTarget,
        old_name: String,
        new_name: String,
    },
    RemoveRemote {
        target: RepositoryTarget,
        name: String,
    },
    CreateTag {
        target: RepositoryTarget,
        tag_name: String,
        start_point: Option<String>,
        #[serde(default)]
        message: Option<String>,
        #[serde(default)]
        push_remote: Option<String>,
    },
    DeleteTag {
        target: RepositoryTarget,
        tag_name: String,
    },
    PushTag {
        target: RepositoryTarget,
        remote: String,
        tag_name: String,
    },
}

impl GitNestCommand {
    pub fn kind_label(&self) -> &'static str {
        match self {
            Self::BatchFetch { .. } => "批量获取远程引用 (Fetch)",
            Self::BatchPullFfOnly { .. } => "批量快进拉取 (Pull --ff-only)",
            Self::BatchPush { .. } => "批量推送到远程 (Push)",
            Self::BatchPruneWorktrees { .. } => "批量清理失效 Worktree 登记",
            Self::SwitchBranch { .. } => "切换分支",
            Self::CreateBranch { .. } => "新建分支",
            Self::RenameBranch { .. } => "重命名分支",
            Self::DeleteBranch { .. } => "删除本地分支",
            Self::DeleteRemoteBranch { .. } => "删除远程分支",
            Self::SetBranchUpstream { .. } => "设置分支上游跟踪",
            Self::CheckoutDetached { .. } => "检出提交 (Detached HEAD)",
            Self::ResetBranch { mode, .. } => match mode {
                ResetMode::Soft => "软重置分支 (Reset --soft)",
                ResetMode::Mixed => "混合重置分支 (Reset --mixed)",
                ResetMode::Hard => "硬重置分支 (Reset --hard)",
            },
            Self::MergeRef { .. } => "合并引用到当前分支 (Merge)",
            Self::RebaseOnto { .. } => "变基当前分支 (Rebase)",
            Self::CherryPickCommit { .. } => "挑选提交 (Cherry-pick)",
            Self::RevertCommit { .. } => "反向撤销提交 (Revert)",
            Self::AmendLastCommit { .. } => "改写最近一次提交 (Amend)",
            Self::SoftUndoLastCommit { .. } => "撤销最近提交并保留改动 (Soft Reset)",
            Self::MarkConflictsResolved { .. } => "标记已解决并暂存",
            Self::CreateStash { .. } => "创建储藏",
            Self::WorkflowStep { action, .. } => match action {
                WorkflowAction::Continue => "继续合并/变基流程 (Continue)",
                WorkflowAction::Skip => "跳过当前冲突提交 (Skip)",
                WorkflowAction::KeepEmpty => "保留空提交并继续",
                WorkflowAction::Abort => "中止并回滚流程 (Abort)",
            },
            Self::CreateWorktree { .. } => "创建关联工作树 (Linked Worktree)",
            Self::LockWorktree { .. } => "锁定 Worktree",
            Self::UnlockWorktree { .. } => "解锁 Worktree",
            Self::MoveWorktree { .. } => "迁移 Worktree 目录",
            Self::RemoveWorktree { .. } => "移除 Worktree",
            Self::BatchRemoveWorktrees { .. } => "批量移除 Worktree",
            Self::RepairWorktrees { .. } => "修复 Worktree 关联路径",
            Self::AppendGitignore { .. } => "追加忽略规则",
            Self::AddRemote { .. } => "添加远程仓库 (Remote)",
            Self::SetRemoteUrl { .. } => "修改远程仓库地址",
            Self::RenameRemote { .. } => "重命名远程仓库",
            Self::RemoveRemote { .. } => "移除远程仓库",
            Self::CreateTag { .. } => "创建本地标签",
            Self::DeleteTag { .. } => "删除本地标签",
            Self::PushTag { .. } => "推送标签至远程",
        }
    }

    pub fn is_destructive(&self) -> bool {
        matches!(
            self,
            Self::DeleteBranch { .. }
                | Self::DeleteRemoteBranch { .. }
                | Self::ResetBranch {
                    mode: ResetMode::Hard,
                    ..
                }
                | Self::AmendLastCommit { .. }
                | Self::SoftUndoLastCommit { .. }
                | Self::RemoveWorktree { .. }
                | Self::BatchRemoveWorktrees { .. }
                | Self::RemoveRemote { .. }
                | Self::DeleteTag { .. }
                | Self::WorkflowStep {
                    action: WorkflowAction::Abort,
                    ..
                }
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WarningSeverity {
    Info,
    Warning,
    Danger,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandImpact {
    pub target_label: String,
    pub summary: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandWarning {
    pub code: String,
    pub severity: WarningSeverity,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandPreflight {
    pub preflight_id: String,
    pub issued_at_ms: i64,
    pub expires_at_ms: i64,
    pub command: GitNestCommand,
    pub target_summary: String,
    pub impacts: Vec<CommandImpact>,
    pub warnings: Vec<CommandWarning>,
    pub confirmation_required: bool,
    pub blocked_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OperationState {
    Queued,
    Running,
    Cancelling,
    Succeeded,
    Failed,
    Cancelled,
    Interrupted,
}

impl OperationState {
    pub fn is_active(self) -> bool {
        matches!(self, Self::Queued | Self::Running | Self::Cancelling)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Queued => "排队中",
            Self::Running => "执行中",
            Self::Cancelling => "正在取消",
            Self::Succeeded => "已完成",
            Self::Failed => "失败",
            Self::Cancelled => "已取消",
            Self::Interrupted => "已中断",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceOperation {
    pub id: String,
    pub kind: String,
    pub scope: String,
    #[serde(default)]
    pub background: bool,
    pub target_ids: Vec<String>,
    pub state: OperationState,
    pub progress: u8,
    pub succeeded: usize,
    pub failed: usize,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_command: Option<GitNestCommand>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MonitorMode {
    #[default]
    Inactive,
    Watching,
    Polling,
}

impl MonitorMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Inactive => "未激活监听",
            Self::Watching => "实时文件监听 (Watching)",
            Self::Polling => "轮询降级保护 (Polling)",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorStatus {
    pub mode: MonitorMode,
    pub watched_targets: usize,
    pub message: String,
    pub last_event_at: Option<String>,
}
