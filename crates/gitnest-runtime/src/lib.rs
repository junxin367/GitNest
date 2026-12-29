pub mod external;
pub mod preflight;
pub mod scanner;
pub mod service;
mod service_auto_fetch;
pub mod service_branches;
mod service_changes;
mod service_commands;
mod service_history;
pub mod service_operations;
mod service_refresh;
mod service_settings;
mod service_workspace;
pub mod service_worktrees;
pub mod watcher;

pub use external::{
    AiCommitService, DiscoveredExternalTool, ExternalToolLauncher, GitEnvironmentDetails,
};
pub use gitnest_git::ConflictWholeFileSide;
pub use preflight::PreflightEngine;
pub use scanner::WorkspaceScanner;
pub use service::{RuntimeSnapshot, WorkspaceRuntime};
pub use service_branches::{
    DEFAULT_REPO_MGMT_PREFLIGHT_TTL_MS, RepoCreationJobState, RepoCreationKind, RepoCreationStatus,
    RepoManagementAction, RepoManagementCoordinator, RepoManagementPreflight,
};
pub use service_worktrees::{
    DEFAULT_WORKTREE_PREFLIGHT_TTL_MS, WorktreeCommandCoordinator, WorktreeCommandImpactItem,
    WorktreeCommandKind, WorktreeCommandPreflightItem, WorktreeCommandReq,
    WorktreeCommandWarningItem, WorktreeWarningSeverity, is_canonical_within,
};
pub use watcher::WorkspaceWatcherManager;
