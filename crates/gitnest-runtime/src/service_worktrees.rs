use chrono::{Duration as ChronoDuration, Utc};
use gitnest_core::{
    GitNestCommand, GitNestError, OperationState, RepositoryTarget, Result, Workspace,
    WorkspaceRepository, WorkspaceWorktree, normalize_path_identity,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::service::WorkspaceRuntime;

pub const DEFAULT_WORKTREE_PREFLIGHT_TTL_MS: i64 = 60_000;
const MAX_WORKTREE_PREFLIGHTS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WorktreeCommandKind {
    Create,
    Lock,
    Unlock,
    Move,
    Repair,
    Prune,
    Remove,
}

impl WorktreeCommandKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Create => "创建 Worktree",
            Self::Lock => "锁定 Worktree",
            Self::Unlock => "解锁 Worktree",
            Self::Move => "移动 Worktree",
            Self::Repair => "修复 Worktree 登记",
            Self::Prune => "清除失效 Worktree 登记",
            Self::Remove => "删除 Worktree",
        }
    }

    pub fn operation_kind(self) -> &'static str {
        match self {
            Self::Create => "worktree-create",
            Self::Lock => "worktree-lock",
            Self::Unlock => "worktree-unlock",
            Self::Move => "worktree-move",
            Self::Repair => "worktree-repair",
            Self::Prune => "worktree-prune",
            Self::Remove => "worktree-remove",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum WorktreeCommandReq {
    Create {
        repository_id: String,
        path: String,
        branch: Option<String>,
        start_point: Option<String>,
    },
    Lock {
        worktree_id: String,
        reason: Option<String>,
    },
    Unlock {
        worktree_id: String,
    },
    Move {
        worktree_id: String,
        destination: String,
    },
    Repair {
        worktree_id: String,
    },
    Prune {
        repository_id: String,
    },
    Remove {
        worktree_id: String,
    },
}

impl WorktreeCommandReq {
    pub fn kind(&self) -> WorktreeCommandKind {
        match self {
            Self::Create { .. } => WorktreeCommandKind::Create,
            Self::Lock { .. } => WorktreeCommandKind::Lock,
            Self::Unlock { .. } => WorktreeCommandKind::Unlock,
            Self::Move { .. } => WorktreeCommandKind::Move,
            Self::Repair { .. } => WorktreeCommandKind::Repair,
            Self::Prune { .. } => WorktreeCommandKind::Prune,
            Self::Remove { .. } => WorktreeCommandKind::Remove,
        }
    }

    pub fn normalized(&self) -> Result<Self> {
        match self {
            Self::Create {
                repository_id,
                path,
                branch,
                start_point,
            } => Ok(Self::Create {
                repository_id: clean_req_text(repository_id, "Repository id", 512)?,
                path: clean_path_text(path, "Worktree path")?,
                branch: clean_opt_text(branch.as_deref(), "Branch", 255)?,
                start_point: clean_opt_text(start_point.as_deref(), "Start point", 512)?,
            }),
            Self::Lock {
                worktree_id,
                reason,
            } => Ok(Self::Lock {
                worktree_id: clean_req_text(worktree_id, "Worktree id", 512)?,
                reason: clean_opt_text(reason.as_deref(), "Lock reason", 512)?,
            }),
            Self::Unlock { worktree_id } => Ok(Self::Unlock {
                worktree_id: clean_req_text(worktree_id, "Worktree id", 512)?,
            }),
            Self::Move {
                worktree_id,
                destination,
            } => Ok(Self::Move {
                worktree_id: clean_req_text(worktree_id, "Worktree id", 512)?,
                destination: clean_path_text(destination, "Worktree destination")?,
            }),
            Self::Repair { worktree_id } => Ok(Self::Repair {
                worktree_id: clean_req_text(worktree_id, "Worktree id", 512)?,
            }),
            Self::Prune { repository_id } => Ok(Self::Prune {
                repository_id: clean_req_text(repository_id, "Repository id", 512)?,
            }),
            Self::Remove { worktree_id } => Ok(Self::Remove {
                worktree_id: clean_req_text(worktree_id, "Worktree id", 512)?,
            }),
        }
    }

    fn command_key(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorktreeWarningSeverity {
    Info,
    Warning,
    Danger,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeCommandWarningItem {
    pub code: &'static str,
    pub severity: WorktreeWarningSeverity,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeCommandImpactItem {
    pub kind: &'static str,
    pub target: RepositoryTarget,
    pub summary: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeCommandPreflightItem {
    pub preflight_id: String,
    pub expires_at: String,
    pub command: WorktreeCommandReq,
    pub target_summary: String,
    pub impacts: Vec<WorktreeCommandImpactItem>,
    pub warnings: Vec<WorktreeCommandWarningItem>,
    pub confirmation_required: bool,
}

#[derive(Debug, Clone)]
enum WorktreeExecPlan {
    Create {
        destination: String,
        start_point: String,
        branch: Option<String>,
        create_branch: bool,
    },
    Lock {
        worktree_path: String,
        reason: Option<String>,
    },
    Unlock {
        worktree_path: String,
    },
    Move {
        worktree_path: String,
        destination: String,
    },
    Repair {
        worktree_paths: Vec<String>,
    },
    Prune,
    Remove {
        worktree_path: String,
    },
}

#[derive(Debug, Clone)]
struct BuiltWorktreePlan {
    repository_id: String,
    anchor_target: RepositoryTarget,
    anchor_path: PathBuf,
    target_summary: String,
    impacts: Vec<WorktreeCommandImpactItem>,
    warnings: Vec<WorktreeCommandWarningItem>,
    confirmation_required: bool,
    fingerprint: String,
    comparison_key: String,
    exec: WorktreeExecPlan,
}

#[derive(Debug, Clone)]
struct StoredWorktreePreflight {
    preflight_id: String,
    expires_at_ms: i64,
    workspace_id: String,
    command_key: String,
    plan: BuiltWorktreePlan,
}

pub struct WorktreeCommandCoordinator {
    preflights: Mutex<Vec<StoredWorktreePreflight>>,
    selected_dirs: Mutex<Vec<String>>,
    seq: AtomicU64,
}

impl Default for WorktreeCommandCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl WorktreeCommandCoordinator {
    pub fn new() -> Self {
        Self {
            preflights: Mutex::new(Vec::new()),
            selected_dirs: Mutex::new(Vec::new()),
            seq: AtomicU64::new(1),
        }
    }

    pub fn record_selected_directory(&self, path: &Path) {
        let canonical = normalize_path_identity(path);
        let mut guard = self.selected_dirs.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.iter().any(|p| p == &canonical) {
            guard.push(canonical);
        }
    }

    pub fn is_explicitly_selected(&self, dest_canonical: &str) -> bool {
        let guard = self.selected_dirs.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .iter()
            .any(|sel| is_canonical_within(sel, dest_canonical))
    }

    fn store_preflight(
        &self,
        workspace_id: String,
        req: &WorktreeCommandReq,
        plan: BuiltWorktreePlan,
    ) -> WorktreeCommandPreflightItem {
        let now = Utc::now();
        let now_ms = now.timestamp_millis();
        let expires = now + ChronoDuration::milliseconds(DEFAULT_WORKTREE_PREFLIGHT_TTL_MS);
        let expires_at = expires.to_rfc3339();
        let expires_at_ms = expires.timestamp_millis();
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let preflight_id = format!("worktree_preflight_{now_ms}_{seq}");

        let mut guard = self.preflights.lock().unwrap_or_else(|e| e.into_inner());
        guard.retain(|item| item.expires_at_ms > now_ms);
        guard.push(StoredWorktreePreflight {
            preflight_id: preflight_id.clone(),
            expires_at_ms,
            workspace_id,
            command_key: req.command_key(),
            plan: plan.clone(),
        });
        while guard.len() > MAX_WORKTREE_PREFLIGHTS {
            guard.remove(0);
        }

        WorktreeCommandPreflightItem {
            preflight_id,
            expires_at,
            command: req.clone(),
            target_summary: plan.target_summary,
            impacts: plan.impacts,
            warnings: plan.warnings,
            confirmation_required: plan.confirmation_required,
        }
    }

    fn claim_preflight(
        &self,
        preflight_id: &str,
        req: &WorktreeCommandReq,
        confirmed: bool,
    ) -> Result<StoredWorktreePreflight> {
        let id = preflight_id.trim();
        if id.is_empty()
            || id.len() > 160
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(GitNestError::Workspace("无效的 Worktree 预检标识。".into()));
        }
        let now_ms = Utc::now().timestamp_millis();
        let mut guard = self.preflights.lock().unwrap_or_else(|e| e.into_inner());
        let Some(pos) = guard.iter().position(|p| p.preflight_id == id) else {
            return Err(GitNestError::PreflightExpired(
                "The Worktree command preflight expired. Run preflight again.".into(),
            ));
        };
        let stored = guard.remove(pos);
        if stored.expires_at_ms <= now_ms {
            return Err(GitNestError::PreflightExpired(
                "The Worktree command preflight expired. Run preflight again.".into(),
            ));
        }
        if stored.command_key != req.command_key() {
            return Err(GitNestError::Workspace(
                "Worktree 命令参数在预检后发生变化，请重新预检。".into(),
            ));
        }
        if stored.plan.confirmation_required && !confirmed {
            return Err(GitNestError::Workspace(
                "该 Worktree 操作需要显式确认后才能执行。".into(),
            ));
        }
        Ok(stored)
    }
}

struct RepoWorktreeCtx {
    workspace: Workspace,
    repository: WorkspaceRepository,
    anchor_target: RepositoryTarget,
    anchor_path: PathBuf,
    git_worktrees: Vec<WorkspaceWorktree>,
}

fn clean_req_text(raw: &str, label: &str, max_len: usize) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > max_len
        || trimmed.contains('\0')
        || trimmed.contains('\r')
        || trimmed.contains('\n')
    {
        return Err(GitNestError::Workspace(format!(
            "{label} 必须是单行非空文本（不超过 {max_len} 字符）。"
        )));
    }
    Ok(trimmed.to_string())
}

fn clean_opt_text(raw: Option<&str>, label: &str, max_len: usize) -> Result<Option<String>> {
    let Some(val) = raw else {
        return Ok(None);
    };
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    clean_req_text(trimmed, label, max_len).map(Some)
}

fn clean_path_text(raw: &str, label: &str) -> Result<String> {
    if raw.trim().is_empty() || raw.contains('\0') || raw.contains('\r') || raw.contains('\n') {
        return Err(GitNestError::Workspace(format!(
            "{label} 必须是有效的单行路径。"
        )));
    }
    Ok(raw.trim().to_string())
}

pub fn is_canonical_within(parent_canonical: &str, child_canonical: &str) -> bool {
    let p = parent_canonical.trim_end_matches(['/', '\\']);
    let c = child_canonical.trim_end_matches(['/', '\\']);
    if p.is_empty() || c.is_empty() {
        return false;
    }
    if p == c {
        return true;
    }
    c.strip_prefix(p)
        .is_some_and(|rest| rest.starts_with('/') || rest.starts_with('\\'))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum DestAuth {
    WorkspaceRoot,
    Selected,
}

fn inspect_destination_for_create(path: &Path) -> Result<()> {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return Ok(());
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(GitNestError::Workspace(
            "Worktree creation requires a missing path or an existing empty non-link directory."
                .into(),
        ));
    }
    let mut rd =
        std::fs::read_dir(path).map_err(|e| GitNestError::Io(format!("读取目标目录失败: {e}")))?;
    if rd.next().is_some() {
        return Err(GitNestError::Workspace(
            "Worktree creation requires a missing path or an existing empty non-link directory."
                .into(),
        ));
    }
    Ok(())
}

fn assert_no_worktree_overlap(dest_canonical: &str, ctx: &RepoWorktreeCtx) -> Result<()> {
    let mut existing = HashSet::new();
    for wt in &ctx.workspace.worktrees {
        existing.insert(wt.canonical_path.clone());
    }
    for wt in &ctx.git_worktrees {
        existing.insert(wt.canonical_path.clone());
    }
    for ex in existing {
        if is_canonical_within(&ex, dest_canonical) || is_canonical_within(dest_canonical, &ex) {
            return Err(GitNestError::Workspace(
                "The destination overlaps an existing Worktree path.".into(),
            ));
        }
    }
    Ok(())
}

fn resolve_target_worktree<'a>(
    worktree_id: &str,
    ctx: &'a RepoWorktreeCtx,
) -> Result<(
    RepositoryTarget,
    &'a WorkspaceWorktree,
    &'a WorkspaceWorktree,
)> {
    let matches: Vec<&WorkspaceWorktree> = ctx
        .workspace
        .worktrees
        .iter()
        .filter(|w| w.id == worktree_id)
        .collect();
    if matches.len() != 1 {
        return Err(GitNestError::Workspace(
            "The requested Worktree is not uniquely registered in the current Workspace.".into(),
        ));
    }
    let ws_wt = matches[0];
    if ws_wt.repository_id != ctx.repository.id {
        return Err(GitNestError::Workspace(
            "The Worktree does not belong to the requested repository.".into(),
        ));
    }
    let git_matches: Vec<&WorkspaceWorktree> = ctx
        .git_worktrees
        .iter()
        .filter(|w| w.canonical_path == ws_wt.canonical_path)
        .collect();
    if git_matches.len() != 1 {
        return Err(GitNestError::Workspace(
            "The Worktree is no longer registered at its exact Workspace path.".into(),
        ));
    }
    Ok((
        RepositoryTarget::new(&ws_wt.repository_id, &ws_wt.id),
        ws_wt,
        git_matches[0],
    ))
}

fn assert_linked_worktree(ws_wt: &WorkspaceWorktree, git_wt: &WorkspaceWorktree) -> Result<()> {
    if ws_wt.is_primary || git_wt.is_primary {
        return Err(GitNestError::Workspace(
            "Primary Worktrees cannot be managed by this linked Worktree command.".into(),
        ));
    }
    if ws_wt.is_bare || git_wt.is_bare {
        return Err(GitNestError::Workspace(
            "Bare repositories do not support this Worktree command.".into(),
        ));
    }
    Ok(())
}

fn assert_mutable_linked_worktree(git_wt: &WorkspaceWorktree, op: &str) -> Result<()> {
    if git_wt.is_locked {
        return Err(GitNestError::Workspace(format!(
            "Locked Worktrees must be unlocked before {op}."
        )));
    }
    if git_wt.is_prunable {
        return Err(GitNestError::Workspace(format!(
            "Prunable Worktree registrations must use Prune instead of {op}."
        )));
    }
    Ok(())
}

impl WorkspaceRuntime {
    pub fn authorize_selected_worktree_directory(&self, path: &Path) {
        self.worktree_cmds.record_selected_directory(path);
    }

    pub async fn preflight_worktree_command(
        self: &Arc<Self>,
        req: WorktreeCommandReq,
    ) -> Result<WorktreeCommandPreflightItem> {
        let normalized = req.normalized()?;
        let ws_before = self.read_state().workspace.id.clone();
        let plan = self.build_worktree_plan(&normalized).await?;
        let ws_after = self.read_state().workspace.id.clone();
        if ws_before != ws_after {
            return Err(GitNestError::Workspace(
                "The active Workspace changed. Run preflight again.".into(),
            ));
        }
        Ok(self
            .worktree_cmds
            .store_preflight(ws_after, &normalized, plan))
    }

    pub async fn execute_worktree_command(
        self: &Arc<Self>,
        req: WorktreeCommandReq,
        preflight_id: &str,
        confirmed: bool,
    ) -> Result<(String, String)> {
        let normalized = req.normalized()?;
        let stored = self
            .worktree_cmds
            .claim_preflight(preflight_id, &normalized, confirmed)?;

        let current_ws_id = self.read_state().workspace.id.clone();
        if current_ws_id != stored.workspace_id {
            return Err(GitNestError::Workspace(
                "The active Workspace changed. Run preflight again.".into(),
            ));
        }

        let current_plan = self.build_worktree_plan(&normalized).await.map_err(|e| {
            GitNestError::Workspace(format!(
                "Worktree state or path validity changed after preflight: {e}"
            ))
        })?;
        if current_plan.comparison_key != stored.plan.comparison_key {
            return Err(GitNestError::Workspace(
                "Worktree state, path authorization, or command impacts changed after preflight."
                    .into(),
            ));
        }

        let op_kind = normalized.kind().operation_kind();
        let mut target_keys: Vec<String> = current_plan
            .impacts
            .iter()
            .map(|imp| imp.target.key())
            .collect();
        if target_keys.is_empty() {
            target_keys.push(current_plan.anchor_target.key());
        }
        target_keys.dedup();

        let op_id = self.record_operation_start(
            op_kind,
            "worktree",
            false,
            target_keys,
            format!(
                "正在执行: {} ({})",
                normalized.kind().label(),
                current_plan.target_summary
            ),
        );

        self.yield_background_fetch(&current_plan.repository_id);
        let _repo_guard = self
            .repo_mutex(&current_plan.repository_id)
            .lock_owned()
            .await;

        let exec_res = async {
            let latest = self.build_worktree_plan(&normalized).await.map_err(|e| {
                GitNestError::Workspace(format!(
                    "Worktree state changed while the command was queued: {e}"
                ))
            })?;
            if latest.fingerprint != stored.plan.fingerprint {
                return Err(GitNestError::Workspace(
                    "Worktree state changed while the command was queued.".into(),
                ));
            }
            let done_msg = self
                .execute_worktree_plan_inner(&latest.exec, &latest.anchor_path)
                .await?;
            self.rescan_current_workspace().await?;
            let _ = self.refresh_all_targets(true).await;
            Ok::<String, GitNestError>(done_msg)
        }
        .await;

        match &exec_res {
            Ok(msg) => {
                self.finish_operation(&op_id, OperationState::Succeeded, 1, 0, msg.clone());
            }
            Err(err) => {
                self.finish_operation(&op_id, OperationState::Failed, 0, 1, err.to_string());
            }
        }

        exec_res.map(|msg| (op_id, msg))
    }

    async fn execute_worktree_plan_inner(
        &self,
        exec: &WorktreeExecPlan,
        anchor_path: &Path,
    ) -> Result<String> {
        match exec {
            WorktreeExecPlan::Create {
                destination,
                start_point,
                branch,
                create_branch,
            } => {
                self.git
                    .create_worktree(
                        anchor_path,
                        Path::new(destination),
                        branch.as_deref().unwrap_or(""),
                        *create_branch,
                        Some(start_point.as_str()),
                    )
                    .await?;
                Ok("创建 Worktree 已完成。".into())
            }
            WorktreeExecPlan::Lock {
                worktree_path,
                reason,
            } => {
                self.git
                    .lock_worktree(anchor_path, Path::new(worktree_path), reason.as_deref())
                    .await?;
                Ok("锁定 Worktree 已完成。".into())
            }
            WorktreeExecPlan::Unlock { worktree_path } => {
                self.git
                    .unlock_worktree(anchor_path, Path::new(worktree_path))
                    .await?;
                Ok("解锁 Worktree 已完成。".into())
            }
            WorktreeExecPlan::Move {
                worktree_path,
                destination,
            } => {
                self.git
                    .move_worktree(
                        anchor_path,
                        Path::new(worktree_path),
                        Path::new(destination),
                    )
                    .await?;
                Ok("移动 Worktree 已完成。".into())
            }
            WorktreeExecPlan::Repair { worktree_paths } => {
                self.git
                    .repair_worktrees_with_paths(anchor_path, worktree_paths)
                    .await?;
                Ok("修复 Worktree 登记 已完成。".into())
            }
            WorktreeExecPlan::Prune => {
                self.git.prune_worktrees(anchor_path).await?;
                Ok("清除失效 Worktree 登记 已完成。".into())
            }
            WorktreeExecPlan::Remove { worktree_path } => {
                self.git
                    .remove_worktree(anchor_path, Path::new(worktree_path), false)
                    .await?;
                Ok("删除 Worktree 已完成。".into())
            }
        }
    }

    async fn read_repo_worktree_context(
        &self,
        repository_id: &str,
        excluded_anchor_worktree_id: Option<&str>,
    ) -> Result<RepoWorktreeCtx> {
        let workspace = self.read_state().workspace.clone();
        let repository = workspace
            .find_repository(repository_id)
            .cloned()
            .ok_or_else(|| {
                GitNestError::Workspace(
                    "The requested repository is not registered in the current Workspace.".into(),
                )
            })?;

        let mut targets: Vec<RepositoryTarget> = workspace
            .targets()
            .into_iter()
            .filter(|t| t.repository_id == repository_id)
            .collect();
        for wt in &workspace.worktrees {
            if wt.repository_id == repository_id {
                let candidate = RepositoryTarget::new(&wt.repository_id, &wt.id);
                if !targets.iter().any(|t| t.worktree_id == wt.id) {
                    targets.push(candidate);
                }
            }
        }
        targets.sort_by_key(|t| {
            if repository.primary_worktree_id.as_deref() == Some(t.worktree_id.as_str()) {
                0usize
            } else {
                1usize
            }
        });

        let mut anchor_pair: Option<(RepositoryTarget, PathBuf)> = None;
        for target in targets {
            if excluded_anchor_worktree_id == Some(target.worktree_id.as_str()) {
                continue;
            }
            let Some(wt) = workspace
                .worktrees
                .iter()
                .find(|w| w.id == target.worktree_id && w.repository_id == repository_id)
            else {
                continue;
            };
            if wt.is_bare || wt.is_prunable {
                continue;
            }
            let p = PathBuf::from(&wt.path);
            if p.is_dir() {
                anchor_pair = Some((target, p));
                break;
            }
        }

        let (anchor_target, anchor_path) = anchor_pair.ok_or_else(|| {
            GitNestError::Workspace(
                "Worktree commands require an accessible non-bare repository Worktree.".into(),
            )
        })?;

        let probed = self.git.probe_repository(&anchor_path).await?;
        Ok(RepoWorktreeCtx {
            workspace,
            repository,
            anchor_target,
            anchor_path,
            git_worktrees: probed.worktrees,
        })
    }

    fn authorize_destination(
        &self,
        workspace: &Workspace,
        dest_canonical: &str,
    ) -> Result<DestAuth> {
        let in_root = workspace
            .roots()
            .iter()
            .any(|root| is_canonical_within(&root.canonical_path, dest_canonical));
        if in_root {
            return Ok(DestAuth::WorkspaceRoot);
        }
        if self.worktree_cmds.is_explicitly_selected(dest_canonical) {
            return Ok(DestAuth::Selected);
        }
        Err(GitNestError::Workspace(
            "Worktree destinations must be inside a configured Workspace root or covered by a recent Main-process directory selection.".into(),
        ))
    }

    async fn build_worktree_plan(&self, req: &WorktreeCommandReq) -> Result<BuiltWorktreePlan> {
        let (repo_id, excluded_wt) = match req {
            WorktreeCommandReq::Create { repository_id, .. }
            | WorktreeCommandReq::Prune { repository_id } => (repository_id.clone(), None),
            WorktreeCommandReq::Move { worktree_id, .. }
            | WorktreeCommandReq::Remove { worktree_id } => {
                let repo = self.resolve_worktree_repo_id(worktree_id)?;
                (repo, Some(worktree_id.as_str()))
            }
            WorktreeCommandReq::Lock { worktree_id, .. }
            | WorktreeCommandReq::Unlock { worktree_id }
            | WorktreeCommandReq::Repair { worktree_id } => {
                let repo = self.resolve_worktree_repo_id(worktree_id)?;
                (repo, None)
            }
        };

        let ctx = self
            .read_repo_worktree_context(&repo_id, excluded_wt)
            .await?;
        match req {
            WorktreeCommandReq::Create {
                path,
                branch,
                start_point,
                ..
            } => {
                self.build_create_plan(req, &ctx, path, branch.as_deref(), start_point.as_deref())
                    .await
            }
            WorktreeCommandReq::Lock {
                worktree_id,
                reason,
            } => self.build_lock_plan(req, &ctx, worktree_id, reason.as_deref()),
            WorktreeCommandReq::Unlock { worktree_id } => {
                self.build_unlock_plan(req, &ctx, worktree_id)
            }
            WorktreeCommandReq::Move {
                worktree_id,
                destination,
            } => self.build_move_plan(req, &ctx, worktree_id, destination),
            WorktreeCommandReq::Repair { worktree_id } => {
                self.build_repair_plan(req, &ctx, worktree_id)
            }
            WorktreeCommandReq::Prune { .. } => self.build_prune_plan(req, &ctx).await,
            WorktreeCommandReq::Remove { worktree_id } => {
                self.build_remove_plan(req, &ctx, worktree_id).await
            }
        }
    }

    fn resolve_worktree_repo_id(&self, worktree_id: &str) -> Result<String> {
        let guard = self.read_state();
        let matches: Vec<&WorkspaceWorktree> = guard
            .workspace
            .worktrees
            .iter()
            .filter(|w| w.id == worktree_id)
            .collect();
        if matches.len() != 1 {
            return Err(GitNestError::Workspace(
                "The requested Worktree is not uniquely registered in the current Workspace."
                    .into(),
            ));
        }
        Ok(matches[0].repository_id.clone())
    }

    async fn build_create_plan(
        &self,
        req: &WorktreeCommandReq,
        ctx: &RepoWorktreeCtx,
        raw_path: &str,
        branch: Option<&str>,
        start_point: Option<&str>,
    ) -> Result<BuiltWorktreePlan> {
        let dest_path = PathBuf::from(raw_path);
        inspect_destination_for_create(&dest_path)?;
        let dest_canonical = normalize_path_identity(&dest_path);
        let auth = self.authorize_destination(&ctx.workspace, &dest_canonical)?;
        assert_no_worktree_overlap(&dest_canonical, ctx)?;

        let mut wt_branch_map = HashMap::new();
        for wt in &ctx.git_worktrees {
            if let Some(ref b) = wt.branch {
                wt_branch_map.insert(b.clone(), wt.path.clone());
            }
        }
        let branches = self
            .git
            .read_branches(&ctx.anchor_path, &wt_branch_map)
            .await?;
        let anchor_snap = self
            .git
            .read_status_snapshot(
                &ctx.anchor_path,
                &ctx.repository.id,
                &ctx.anchor_target.worktree_id,
                0,
                None,
            )
            .await?;

        let dest_display = dest_path.to_string_lossy().into_owned();
        let mut impacts = vec![WorktreeCommandImpactItem {
            kind: "worktree-directory",
            target: ctx.anchor_target.clone(),
            summary: "创建 Worktree 目录".into(),
            detail: dest_display.clone(),
        }];
        let mut warnings = Vec::new();
        if auth == DestAuth::Selected {
            warnings.push(WorktreeCommandWarningItem {
                code: "OUTSIDE_WORKSPACE",
                severity: WorktreeWarningSeverity::Info,
                message: "目标位于当前 Workspace 根之外，已使用本次目录选择授权。".into(),
            });
        }

        let exec = if let Some(br) = branch {
            if !self
                .git
                .check_worktree_branch_name(&ctx.anchor_path, br)
                .await
            {
                return Err(GitNestError::Workspace(format!(
                    "Invalid branch name: {br}"
                )));
            }
            if let Some(occupied) = ctx
                .git_worktrees
                .iter()
                .find(|w| w.branch.as_deref() == Some(br))
            {
                return Err(GitNestError::Workspace(format!(
                    "Branch {br} is already checked out at {}.",
                    occupied.path
                )));
            }
            let local_branch = branches.iter().find(|b| !b.is_remote && b.name == br);
            if let Some(existing_br) = local_branch {
                if start_point.is_some() {
                    return Err(GitNestError::Workspace(
                        "A start point cannot be supplied when creating a Worktree for an existing branch.".into(),
                    ));
                }
                WorktreeExecPlan::Create {
                    destination: dest_display,
                    start_point: existing_br.head_hash.clone(),
                    branch: Some(br.to_string()),
                    create_branch: false,
                }
            } else {
                let resolved_sp = self
                    .resolve_create_start_point(&ctx.anchor_path, start_point, &anchor_snap.head)
                    .await?;
                impacts.push(WorktreeCommandImpactItem {
                    kind: "local-branch",
                    target: ctx.anchor_target.clone(),
                    summary: format!("创建本地分支 {br}"),
                    detail: format!("起点 {resolved_sp}"),
                });
                warnings.push(WorktreeCommandWarningItem {
                    code: "CREATE_BRANCH",
                    severity: WorktreeWarningSeverity::Info,
                    message: format!("本地分支 {br} 尚不存在，将随 Worktree 一并创建。"),
                });
                WorktreeExecPlan::Create {
                    destination: dest_display,
                    start_point: resolved_sp,
                    branch: Some(br.to_string()),
                    create_branch: true,
                }
            }
        } else {
            let resolved_sp = self
                .resolve_create_start_point(&ctx.anchor_path, start_point, &anchor_snap.head)
                .await?;
            warnings.push(WorktreeCommandWarningItem {
                code: "DETACHED_HEAD",
                severity: WorktreeWarningSeverity::Warning,
                message: "未指定分支，将创建 detached HEAD Worktree。".into(),
            });
            WorktreeExecPlan::Create {
                destination: dest_display,
                start_point: resolved_sp,
                branch: None,
                create_branch: false,
            }
        };

        let mut br_sig: Vec<String> = branches
            .iter()
            .filter(|b| !b.is_remote)
            .map(|b| format!("{}:{}", b.name, b.head_hash))
            .collect();
        br_sig.sort();
        let evidence = format!(
            "create|dest:{dest_canonical}|auth:{auth:?}|head:{}|br:{}",
            anchor_snap.head,
            br_sig.join(",")
        );
        Ok(finalize_worktree_plan(
            req,
            ctx,
            format!("仓库 {}", ctx.repository.name),
            impacts,
            warnings,
            true,
            exec,
            &evidence,
        ))
    }

    async fn resolve_create_start_point(
        &self,
        anchor_path: &Path,
        requested: Option<&str>,
        anchor_head: &str,
    ) -> Result<String> {
        if let Some(sp) = requested {
            return self.git.resolve_worktree_revision(anchor_path, sp).await;
        }
        let trimmed = anchor_head.trim();
        if trimmed.is_empty() || trimmed == "UNBORN" {
            return Err(GitNestError::Workspace(
                "Worktree creation requires an explicit start point when the repository has no HEAD.".into(),
            ));
        }
        Ok(trimmed.to_string())
    }

    fn build_lock_plan(
        &self,
        req: &WorktreeCommandReq,
        ctx: &RepoWorktreeCtx,
        worktree_id: &str,
        reason: Option<&str>,
    ) -> Result<BuiltWorktreePlan> {
        let (target, ws_wt, git_wt) = resolve_target_worktree(worktree_id, ctx)?;
        assert_linked_worktree(ws_wt, git_wt)?;
        if git_wt.is_locked {
            return Err(GitNestError::Workspace(
                "The selected Worktree is already locked.".into(),
            ));
        }
        let detail = match reason {
            Some(r) => format!("{}；原因：{r}", git_wt.path),
            None => git_wt.path.clone(),
        };
        let evidence = format!("lock|{}|locked:{}", git_wt.canonical_path, git_wt.is_locked);
        Ok(finalize_worktree_plan(
            req,
            ctx,
            format!("Worktree {}", git_wt.path),
            vec![WorktreeCommandImpactItem {
                kind: "worktree-lock",
                target,
                summary: "锁定 Worktree".into(),
                detail,
            }],
            Vec::new(),
            false,
            WorktreeExecPlan::Lock {
                worktree_path: git_wt.path.clone(),
                reason: reason.map(str::to_string),
            },
            &evidence,
        ))
    }

    fn build_unlock_plan(
        &self,
        req: &WorktreeCommandReq,
        ctx: &RepoWorktreeCtx,
        worktree_id: &str,
    ) -> Result<BuiltWorktreePlan> {
        let (target, ws_wt, git_wt) = resolve_target_worktree(worktree_id, ctx)?;
        assert_linked_worktree(ws_wt, git_wt)?;
        if !git_wt.is_locked {
            return Err(GitNestError::Workspace(
                "The selected Worktree is not locked.".into(),
            ));
        }
        let detail = match git_wt.lock_reason.as_deref() {
            Some(r) if !r.trim().is_empty() => format!("{}；原锁定原因：{r}", git_wt.path),
            _ => git_wt.path.clone(),
        };
        let evidence = format!(
            "unlock|{}|reason:{:?}",
            git_wt.canonical_path, git_wt.lock_reason
        );
        Ok(finalize_worktree_plan(
            req,
            ctx,
            format!("Worktree {}", git_wt.path),
            vec![WorktreeCommandImpactItem {
                kind: "worktree-lock",
                target,
                summary: "解锁 Worktree".into(),
                detail,
            }],
            Vec::new(),
            false,
            WorktreeExecPlan::Unlock {
                worktree_path: git_wt.path.clone(),
            },
            &evidence,
        ))
    }

    fn build_move_plan(
        &self,
        req: &WorktreeCommandReq,
        ctx: &RepoWorktreeCtx,
        worktree_id: &str,
        raw_destination: &str,
    ) -> Result<BuiltWorktreePlan> {
        let (target, ws_wt, git_wt) = resolve_target_worktree(worktree_id, ctx)?;
        assert_linked_worktree(ws_wt, git_wt)?;
        assert_mutable_linked_worktree(git_wt, "move")?;
        let dest_path = PathBuf::from(raw_destination);
        if std::fs::symlink_metadata(&dest_path).is_ok() {
            return Err(GitNestError::Workspace(
                "Worktree move destinations must not already exist.".into(),
            ));
        }
        let dest_canonical = normalize_path_identity(&dest_path);
        let auth = self.authorize_destination(&ctx.workspace, &dest_canonical)?;
        assert_no_worktree_overlap(&dest_canonical, ctx)?;

        let dest_display = dest_path.to_string_lossy().into_owned();
        let warnings = if auth == DestAuth::Selected {
            vec![WorktreeCommandWarningItem {
                code: "OUTSIDE_WORKSPACE",
                severity: WorktreeWarningSeverity::Info,
                message: "目标位于当前 Workspace 根之外，已使用本次目录选择授权。".into(),
            }]
        } else {
            Vec::new()
        };
        let evidence = format!(
            "move|{}|dest:{dest_canonical}|auth:{auth:?}",
            git_wt.canonical_path
        );
        Ok(finalize_worktree_plan(
            req,
            ctx,
            format!("Worktree {}", git_wt.path),
            vec![WorktreeCommandImpactItem {
                kind: "worktree-directory",
                target,
                summary: "移动 Worktree".into(),
                detail: format!("{} → {dest_display}", git_wt.path),
            }],
            warnings,
            true,
            WorktreeExecPlan::Move {
                worktree_path: git_wt.path.clone(),
                destination: dest_display,
            },
            &evidence,
        ))
    }

    fn build_repair_plan(
        &self,
        req: &WorktreeCommandReq,
        ctx: &RepoWorktreeCtx,
        worktree_id: &str,
    ) -> Result<BuiltWorktreePlan> {
        let (target, ws_wt, git_wt) = resolve_target_worktree(worktree_id, ctx)?;
        if ws_wt.is_bare || git_wt.is_bare {
            return Err(GitNestError::Workspace(
                "Bare repositories do not support Worktree repair.".into(),
            ));
        }
        let evidence = format!("repair|{}|head:{}", git_wt.canonical_path, git_wt.head);
        Ok(finalize_worktree_plan(
            req,
            ctx,
            format!("Worktree {}", git_wt.path),
            vec![WorktreeCommandImpactItem {
                kind: "worktree-registration",
                target,
                summary: "修复 Worktree 登记".into(),
                detail: format!(
                    "{}；Git 元数据将重新关联，工作目录内容不会被删除。",
                    git_wt.path
                ),
            }],
            Vec::new(),
            true,
            WorktreeExecPlan::Repair {
                worktree_paths: vec![git_wt.path.clone()],
            },
            &evidence,
        ))
    }

    async fn build_prune_plan(
        &self,
        req: &WorktreeCommandReq,
        ctx: &RepoWorktreeCtx,
    ) -> Result<BuiltWorktreePlan> {
        let preview = self.git.preview_prune_worktrees(&ctx.anchor_path).await?;
        let mut prunable_wts: Vec<(&WorkspaceWorktree, Option<String>)> = ctx
            .git_worktrees
            .iter()
            .filter(|w| w.is_prunable && !w.is_locked)
            .map(|w| {
                let reason = w.prune_reason.clone().or_else(|| {
                    preview.iter().find_map(|p| {
                        w.git_dir
                            .as_deref()
                            .is_some_and(|gd| gd.ends_with(&p.git_dir_name))
                            .then(|| (!p.reason.is_empty()).then_some(p.reason.clone()))
                            .flatten()
                    })
                });
                (w, reason)
            })
            .collect();

        if prunable_wts.is_empty() {
            return Err(GitNestError::Workspace(
                "No prunable Worktree registrations were found.".into(),
            ));
        }
        prunable_wts.sort_by(|a, b| a.0.canonical_path.cmp(&b.0.canonical_path));

        let mut ev_parts = Vec::with_capacity(prunable_wts.len());
        let impacts: Vec<WorktreeCommandImpactItem> = prunable_wts
            .into_iter()
            .map(|(git_wt, reason)| {
                ev_parts.push(format!("{}:{reason:?}", git_wt.canonical_path));
                let ws_match = ctx
                    .workspace
                    .worktrees
                    .iter()
                    .find(|w| w.canonical_path == git_wt.canonical_path);
                let target = ws_match
                    .map(|w| RepositoryTarget::new(&w.repository_id, &w.id))
                    .unwrap_or_else(|| ctx.anchor_target.clone());
                let detail = match reason.as_deref() {
                    Some(r) if !r.trim().is_empty() => format!("{}；原因：{r}", git_wt.path),
                    _ => git_wt.path.clone(),
                };
                WorktreeCommandImpactItem {
                    kind: "worktree-registration",
                    target,
                    summary: "清除失效 Worktree 登记".into(),
                    detail,
                }
            })
            .collect();

        let evidence = format!("prune|{}", ev_parts.join("|"));
        Ok(finalize_worktree_plan(
            req,
            ctx,
            format!("仓库 {}", ctx.repository.name),
            impacts,
            vec![WorktreeCommandWarningItem {
                code: "PRUNE_REGISTRATION",
                severity: WorktreeWarningSeverity::Warning,
                message: "清除只会移除上方列出的失效 Git 登记，不会递归删除仍存在的目录。".into(),
            }],
            true,
            WorktreeExecPlan::Prune,
            &evidence,
        ))
    }

    async fn build_remove_plan(
        &self,
        req: &WorktreeCommandReq,
        ctx: &RepoWorktreeCtx,
        worktree_id: &str,
    ) -> Result<BuiltWorktreePlan> {
        let (target, ws_wt, git_wt) = resolve_target_worktree(worktree_id, ctx)?;
        assert_linked_worktree(ws_wt, git_wt)?;
        assert_mutable_linked_worktree(git_wt, "remove")?;

        let wt_path = PathBuf::from(&git_wt.path);
        let Ok(meta) = std::fs::symlink_metadata(&wt_path) else {
            return Err(GitNestError::Workspace(
                "The selected Worktree directory is unavailable; use Prune for stale registrations.".into(),
            ));
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(GitNestError::Workspace(
                "The selected Worktree directory is unavailable; use Prune for stale registrations.".into(),
            ));
        }

        let snap = self
            .git
            .read_status_snapshot(
                &wt_path,
                &target.repository_id,
                &target.worktree_id,
                0,
                None,
            )
            .await?;
        if snap.staged > 0 || snap.unstaged > 0 || snap.untracked > 0 || snap.conflicted > 0 {
            return Err(GitNestError::Workspace(
                "Worktree removal requires a clean, conflict-free Worktree; force removal is not supported.".into(),
            ));
        }

        let evidence = format!("remove|{}|head:{}|clean", git_wt.canonical_path, snap.head);
        Ok(finalize_worktree_plan(
            req,
            ctx,
            format!("Worktree {}", git_wt.path),
            vec![WorktreeCommandImpactItem {
                kind: "worktree-directory",
                target,
                summary: "移除 linked Worktree".into(),
                detail: format!(
                    "{}；Git 将移除该干净工作目录与登记，不使用 --force。",
                    git_wt.path
                ),
            }],
            vec![WorktreeCommandWarningItem {
                code: "REMOVE_DIRECTORY",
                severity: WorktreeWarningSeverity::Danger,
                message:
                    "确认后 Git 会移除这个 linked Worktree 目录；Primary Worktree 和脏目录始终被拒绝。"
                        .into(),
            }],
            true,
            WorktreeExecPlan::Remove {
                worktree_path: git_wt.path.clone(),
            },
            &evidence,
        ))
    }

    pub(crate) async fn dispatch_worktree_command(
        self: &Arc<Self>,
        cmd: GitNestCommand,
    ) -> Result<(usize, usize, String)> {
        match cmd {
            GitNestCommand::CreateWorktree {
                repository_id,
                new_path,
                branch,
                create_new_branch,
                start_point,
            } => {
                self.yield_background_fetch(&repository_id);
                let _lock = self.repo_mutex(&repository_id).lock_owned().await;
                let anchor = self.require_repo_primary_path(&repository_id)?;
                self.git
                    .create_worktree(
                        &anchor,
                        Path::new(&new_path),
                        &branch,
                        create_new_branch,
                        start_point.as_deref(),
                    )
                    .await?;
                self.rescan_current_workspace().await?;
                Ok((1, 0, format!("已创建 Worktree: {new_path}")))
            }
            GitNestCommand::LockWorktree { target, reason } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let anchor = self.require_repo_primary_path(&target.repository_id)?;
                let wt_path = self.require_worktree_path(&target.worktree_id)?;
                self.git
                    .lock_worktree(&anchor, &wt_path, reason.as_deref())
                    .await?;
                self.rescan_current_workspace().await?;
                Ok((1, 0, "锁定 Worktree 已完成。".into()))
            }
            GitNestCommand::UnlockWorktree { target } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let anchor = self.require_repo_primary_path(&target.repository_id)?;
                let wt_path = self.require_worktree_path(&target.worktree_id)?;
                self.git.unlock_worktree(&anchor, &wt_path).await?;
                self.rescan_current_workspace().await?;
                Ok((1, 0, "解锁 Worktree 已完成。".into()))
            }
            GitNestCommand::MoveWorktree { target, new_path } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let anchor = self.require_repo_primary_path(&target.repository_id)?;
                let wt_path = self.require_worktree_path(&target.worktree_id)?;
                self.git
                    .move_worktree(&anchor, &wt_path, Path::new(&new_path))
                    .await?;
                self.rescan_current_workspace().await?;
                Ok((1, 0, format!("已移动 Worktree 至 {new_path}")))
            }
            GitNestCommand::RemoveWorktree { target, .. } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let anchor = self.require_repo_primary_path(&target.repository_id)?;
                let wt_path = self.require_worktree_path(&target.worktree_id)?;
                self.git.remove_worktree(&anchor, &wt_path, false).await?;
                self.rescan_current_workspace().await?;
                Ok((1, 0, "删除 Worktree 已完成。".into()))
            }
            GitNestCommand::BatchRemoveWorktrees { targets, .. } => {
                let mut succ = 0usize;
                let mut fail = 0usize;
                for wt_target in &targets {
                    self.yield_background_fetch(&wt_target.repository_id);
                    let _lock = self.repo_mutex(&wt_target.repository_id).lock_owned().await;
                    let res = async {
                        let anchor = self.require_repo_primary_path(&wt_target.repository_id)?;
                        let wt_path = self.require_worktree_path(&wt_target.worktree_id)?;
                        self.git.remove_worktree(&anchor, &wt_path, false).await
                    }
                    .await;
                    if res.is_ok() {
                        succ += 1;
                    } else {
                        fail += 1;
                    }
                }
                self.rescan_current_workspace().await?;
                Ok((
                    succ,
                    fail,
                    format!("批量移除 Worktree: {succ} 成功, {fail} 失败"),
                ))
            }
            GitNestCommand::RepairWorktrees { target } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let anchor = self.require_repo_primary_path(&target.repository_id)?;
                self.git.repair_worktrees(&anchor).await?;
                self.rescan_current_workspace().await?;
                Ok((1, 0, "修复 Worktree 登记 已完成。".into()))
            }
            GitNestCommand::BatchPruneWorktrees { repository_ids } => {
                let mut count = 0usize;
                for repo_id in &repository_ids {
                    self.yield_background_fetch(repo_id);
                    let _lock = self.repo_mutex(repo_id).lock_owned().await;
                    if let Ok(anchor) = self.require_repo_primary_path(repo_id)
                        && self.git.prune_worktrees(&anchor).await.is_ok()
                    {
                        count += 1;
                    }
                }
                self.rescan_current_workspace().await?;
                Ok((
                    count,
                    0,
                    format!("已清理 {count} 个仓库的失效 Worktree 登记"),
                ))
            }
            _ => Ok((0, 0, "无需执行".into())),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn finalize_worktree_plan(
    req: &WorktreeCommandReq,
    ctx: &RepoWorktreeCtx,
    target_summary: String,
    impacts: Vec<WorktreeCommandImpactItem>,
    warnings: Vec<WorktreeCommandWarningItem>,
    confirmation_required: bool,
    exec: WorktreeExecPlan,
    evidence: &str,
) -> BuiltWorktreePlan {
    let topology_sensitive = matches!(
        req,
        WorktreeCommandReq::Create { .. }
            | WorktreeCommandReq::Move { .. }
            | WorktreeCommandReq::Repair { .. }
            | WorktreeCommandReq::Prune { .. }
            | WorktreeCommandReq::Remove { .. }
    );
    let topo_sig = if topology_sensitive {
        let mut wt_sigs: Vec<String> = ctx
            .git_worktrees
            .iter()
            .map(|w| {
                format!(
                    "{}:{}:{}:{}:{}",
                    w.canonical_path, w.head, w.is_locked, w.is_prunable, w.is_detached
                )
            })
            .collect();
        wt_sigs.sort();
        format!(
            "topo:{}|anchor:{}",
            wt_sigs.join(";"),
            ctx.anchor_target.key()
        )
    } else {
        String::new()
    };

    let fingerprint = format!(
        "repo:{}|common:{}|{topo_sig}|cmd:{}|ev:{evidence}",
        ctx.repository.id,
        ctx.repository.canonical_common_dir,
        req.command_key()
    );
    let imp_json = serde_json::to_string(&impacts).unwrap_or_default();
    let warn_json = serde_json::to_string(&warnings).unwrap_or_default();
    let comparison_key = format!(
        "ws:{}|fp:{fingerprint}|imp:{imp_json}|warn:{warn_json}|confirm:{confirmation_required}",
        ctx.workspace.id
    );

    BuiltWorktreePlan {
        repository_id: ctx.repository.id.clone(),
        anchor_target: ctx.anchor_target.clone(),
        anchor_path: ctx.anchor_path.clone(),
        target_summary,
        impacts,
        warnings,
        confirmation_required,
        fingerprint,
        comparison_key,
        exec,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitnest_storage::{DataRegistry, GitNestStorage};
    use std::process::Command;
    use uuid::Uuid;

    fn run_git_sync(cwd: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .output()
            .expect("spawn git");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn preflights_and_executes_create_lock_unlock_move_repair_prune_and_remove_safely() {
        let base = std::env::temp_dir().join(format!("gitnest-wt-svc-{}", Uuid::new_v4()));
        let data_root = base.join("data");
        let ws_root = base.join("ws");
        let outside_root = base.join("outside");
        let repo_dir = ws_root.join("alpha");
        std::fs::create_dir_all(&repo_dir).expect("mkdir repo");
        std::fs::create_dir_all(&outside_root).expect("mkdir outside");

        run_git_sync(&repo_dir, &["init", "-b", "main"]);
        run_git_sync(&repo_dir, &["config", "user.name", "Tester"]);
        run_git_sync(&repo_dir, &["config", "user.email", "tester@local"]);
        std::fs::write(repo_dir.join("README.md"), "hello\n").expect("write readme");
        run_git_sync(&repo_dir, &["add", "README.md"]);
        run_git_sync(&repo_dir, &["commit", "-m", "initial"]);

        let reg = DataRegistry::from_root(data_root).expect("registry");
        let storage = GitNestStorage::from_registry(reg);
        let rt = WorkspaceRuntime::bootstrap_with_storage(storage).expect("bootstrap");

        let ws = rt
            .block_on(rt.create_workspace("WTTest".into(), Some(ws_root.clone())))
            .expect("create ws");
        let repo_id = ws.repositories[0].id.clone();
        let primary_wt_id = ws.worktrees[0].id.clone();

        // 1. Primary Worktree remove MUST fail
        let primary_rm = rt.block_on(rt.preflight_worktree_command(WorktreeCommandReq::Remove {
            worktree_id: primary_wt_id,
        }));
        assert!(primary_rm.is_err());

        // 2. Outside-workspace create fails before authorization, succeeds after selection
        let ext_wt_path = outside_root.join("ext-linked");
        let unauth_res = rt.block_on(rt.preflight_worktree_command(WorktreeCommandReq::Create {
            repository_id: repo_id.clone(),
            path: ext_wt_path.to_string_lossy().into_owned(),
            branch: Some("feat/ext".into()),
            start_point: None,
        }));
        assert!(unauth_res.is_err());

        rt.authorize_selected_worktree_directory(&outside_root);
        let pf_create = rt
            .block_on(rt.preflight_worktree_command(WorktreeCommandReq::Create {
                repository_id: repo_id.clone(),
                path: ext_wt_path.to_string_lossy().into_owned(),
                branch: Some("feat/ext".into()),
                start_point: None,
            }))
            .expect("authorized create preflight");
        assert!(pf_create.confirmation_required);
        assert!(
            pf_create
                .warnings
                .iter()
                .any(|w| w.code == "OUTSIDE_WORKSPACE")
        );
        assert!(pf_create.warnings.iter().any(|w| w.code == "CREATE_BRANCH"));
        rt.block_on(rt.execute_worktree_command(
            pf_create.command.clone(),
            &pf_create.preflight_id,
            true,
        ))
        .expect("execute create");
        assert!(ext_wt_path.is_dir());

        let linked_id = rt
            .snapshot()
            .workspace
            .worktrees
            .iter()
            .find(|w| w.branch.as_deref() == Some("feat/ext"))
            .expect("linked wt registered")
            .id
            .clone();

        // 3. Lock & Unlock require confirmationRequired == false
        let pf_lock = rt
            .block_on(rt.preflight_worktree_command(WorktreeCommandReq::Lock {
                worktree_id: linked_id.clone(),
                reason: Some("build".into()),
            }))
            .expect("lock preflight");
        assert!(!pf_lock.confirmation_required);
        rt.block_on(rt.execute_worktree_command(pf_lock.command, &pf_lock.preflight_id, false))
            .expect("exec lock");

        let pf_unlock = rt
            .block_on(rt.preflight_worktree_command(WorktreeCommandReq::Unlock {
                worktree_id: linked_id.clone(),
            }))
            .expect("unlock preflight");
        assert!(!pf_unlock.confirmation_required);
        rt.block_on(rt.execute_worktree_command(pf_unlock.command, &pf_unlock.preflight_id, false))
            .expect("exec unlock");

        // 4. Dirty linked worktree remove MUST fail; clean linked worktree remove succeeds
        std::fs::write(ext_wt_path.join("dirty.txt"), "wip").expect("write dirty");
        assert!(
            rt.block_on(rt.preflight_worktree_command(WorktreeCommandReq::Remove {
                worktree_id: linked_id.clone(),
            }))
            .is_err()
        );
        std::fs::remove_file(ext_wt_path.join("dirty.txt")).expect("clean dirty");

        let pf_rm = rt
            .block_on(rt.preflight_worktree_command(WorktreeCommandReq::Remove {
                worktree_id: linked_id,
            }))
            .expect("clean remove preflight");
        rt.block_on(rt.execute_worktree_command(pf_rm.command, &pf_rm.preflight_id, true))
            .expect("exec remove");
        assert!(!ext_wt_path.exists());

        // 5. Detached create + directory missing -> Prune stale registration
        let det_path = ws_root.join("alpha-detached");
        let pf_det = rt
            .block_on(rt.preflight_worktree_command(WorktreeCommandReq::Create {
                repository_id: repo_id.clone(),
                path: det_path.to_string_lossy().into_owned(),
                branch: None,
                start_point: None,
            }))
            .expect("detached preflight");
        assert!(pf_det.warnings.iter().any(|w| w.code == "DETACHED_HEAD"));
        rt.block_on(rt.execute_worktree_command(pf_det.command, &pf_det.preflight_id, true))
            .expect("exec detached");
        std::fs::remove_dir_all(&det_path).expect("delete detached dir on disk");
        rt.block_on(rt.rescan_current_workspace()).expect("rescan");

        let pf_prune = rt
            .block_on(rt.preflight_worktree_command(WorktreeCommandReq::Prune {
                repository_id: repo_id,
            }))
            .expect("prune preflight");
        assert_eq!(pf_prune.impacts.len(), 1);
        rt.block_on(rt.execute_worktree_command(pf_prune.command, &pf_prune.preflight_id, true))
            .expect("exec prune");
        assert_eq!(rt.snapshot().workspace.worktrees.len(), 1);

        let _ = std::fs::remove_dir_all(&base);
    }
}
