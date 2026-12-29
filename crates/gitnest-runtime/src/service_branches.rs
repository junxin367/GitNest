use chrono::{Duration as ChronoDuration, Utc};
use gitnest_core::{
    BranchInfo, GitNestCommand, GitNestError, ManagedRemote, ManagedTag, OperationState,
    RepositoryTarget, Result, StashEntry,
};
use gitnest_git::{
    InspectedManagementState, resolve_remote_commit_url_checked, validate_remote_name,
    validate_remote_url, validate_text_field,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

use crate::service::WorkspaceRuntime;

pub const DEFAULT_REPO_MGMT_PREFLIGHT_TTL_MS: i64 = 60_000;
const MAX_REPO_MGMT_PREFLIGHTS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum RepoManagementAction {
    RemoteAdd {
        name: String,
        url: String,
    },
    RemoteSetUrl {
        name: String,
        url: String,
    },
    RemoteRemove {
        name: String,
    },
    TagCreate {
        name: String,
        revision: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    TagDelete {
        name: String,
    },
    TagPush {
        name: String,
        remote: String,
    },
}

impl RepoManagementAction {
    pub fn kind_slug(&self) -> &'static str {
        match self {
            Self::RemoteAdd { .. } => "remote-add",
            Self::RemoteSetUrl { .. } => "remote-set-url",
            Self::RemoteRemove { .. } => "remote-remove",
            Self::TagCreate { .. } => "tag-create",
            Self::TagDelete { .. } => "tag-delete",
            Self::TagPush { .. } => "tag-push",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::RemoteAdd { .. } => "添加远程",
            Self::RemoteSetUrl { .. } => "修改远程地址",
            Self::RemoteRemove { .. } => "删除远程配置",
            Self::TagCreate { .. } => "创建本地标签",
            Self::TagDelete { .. } => "删除本地标签",
            Self::TagPush { .. } => "推送标签到远程",
        }
    }

    pub fn name_str(&self) -> &str {
        match self {
            Self::RemoteAdd { name, .. }
            | Self::RemoteSetUrl { name, .. }
            | Self::RemoteRemove { name }
            | Self::TagCreate { name, .. }
            | Self::TagDelete { name }
            | Self::TagPush { name, .. } => name.as_str(),
        }
    }

    pub fn summary(&self) -> String {
        let base = format!("{}：{}", self.label(), self.name_str());
        match self {
            Self::TagPush { remote, .. } => format!("{base} → {remote}（会联系远程）"),
            Self::RemoteRemove { .. } => {
                format!("{base}（仅删除本地配置，可能同时移除对应远程跟踪引用）")
            }
            _ => base,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoManagementPreflight {
    pub preflight_id: String,
    pub expires_at: String,
    pub target: RepositoryTarget,
    pub action: RepoManagementAction,
    pub summary: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepoCreationKind {
    Clone,
    Init,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepoCreationJobState {
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoCreationStatus {
    pub operation_id: String,
    pub kind: RepoCreationKind,
    pub destination: String,
    pub state: RepoCreationJobState,
    pub message: String,
    pub origin_workspace_id: String,
}

#[derive(Debug, Clone)]
struct StoredMgmtPreflight {
    preflight: RepoManagementPreflight,
    expires_at_ms: i64,
    workspace_id: String,
    fingerprint: String,
}

struct CreationEntry {
    status: RepoCreationStatus,
    cancel_tx: watch::Sender<bool>,
}

pub struct RepoManagementCoordinator {
    preflights: Mutex<Vec<StoredMgmtPreflight>>,
    creations: Mutex<HashMap<String, CreationEntry>>,
    seq: AtomicU64,
}

impl Default for RepoManagementCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl RepoManagementCoordinator {
    pub fn new() -> Self {
        Self {
            preflights: Mutex::new(Vec::new()),
            creations: Mutex::new(HashMap::new()),
            seq: AtomicU64::new(1),
        }
    }

    fn next_id(&self, prefix: &str) -> String {
        let n = self.seq.fetch_add(1, Ordering::Relaxed);
        format!("{prefix}_{}_{n}", Utc::now().timestamp_millis())
    }

    fn store_preflight(
        &self,
        workspace_id: String,
        target: RepositoryTarget,
        action: RepoManagementAction,
        fingerprint: String,
    ) -> RepoManagementPreflight {
        let now = Utc::now();
        let now_ms = now.timestamp_millis();
        let exp = now + ChronoDuration::milliseconds(DEFAULT_REPO_MGMT_PREFLIGHT_TTL_MS);
        let pf = RepoManagementPreflight {
            preflight_id: self.next_id("rmpf"),
            expires_at: exp.to_rfc3339(),
            summary: action.summary(),
            target,
            action,
        };
        let mut guard = self.preflights.lock().unwrap_or_else(|e| e.into_inner());
        guard.retain(|item| item.expires_at_ms >= now_ms);
        if guard.len() >= MAX_REPO_MGMT_PREFLIGHTS {
            guard.remove(0);
        }
        guard.push(StoredMgmtPreflight {
            preflight: pf.clone(),
            expires_at_ms: exp.timestamp_millis(),
            workspace_id,
            fingerprint,
        });
        pf
    }

    fn take_preflight(&self, preflight_id: &str) -> Result<StoredMgmtPreflight> {
        let now_ms = Utc::now().timestamp_millis();
        let mut guard = self.preflights.lock().unwrap_or_else(|e| e.into_inner());
        let Some(pos) = guard
            .iter()
            .position(|item| item.preflight.preflight_id == preflight_id)
        else {
            return Err(GitNestError::PreflightExpired(
                "预检已过期，请重新检查。".into(),
            ));
        };
        let entry = guard.remove(pos);
        if entry.expires_at_ms < now_ms {
            return Err(GitNestError::PreflightExpired(
                "预检已过期，请重新检查。".into(),
            ));
        }
        Ok(entry)
    }
}

impl WorkspaceRuntime {
    fn require_non_bare_target(&self, target: &RepositoryTarget) -> Result<(String, PathBuf)> {
        let guard = self.read_state();
        let ws_id = guard.workspace.id.clone();
        let wt = guard
            .workspace
            .worktrees
            .iter()
            .find(|w| w.id == target.worktree_id && w.repository_id == target.repository_id);
        let Some(wt) = wt.filter(|w| !w.is_bare) else {
            return Err(GitNestError::Workspace(
                "所选仓库不可用，请刷新后重试。".into(),
            ));
        };
        Ok((ws_id, PathBuf::from(&wt.path)))
    }

    pub async fn inspect_repo_management(
        &self,
        target: &RepositoryTarget,
    ) -> Result<InspectedManagementState> {
        let (_, path) = self.require_non_bare_target(target)?;
        self.git.inspect_repository_management(&path).await
    }

    async fn validate_and_fingerprint_mgmt(
        &self,
        path: &std::path::Path,
        action: &RepoManagementAction,
    ) -> Result<String> {
        let state = self.git.inspect_repository_management(path).await?;
        let mut resolved_rev = None;
        match action {
            RepoManagementAction::RemoteAdd { name, url } => {
                validate_remote_name(name)?;
                if state.remotes.iter().any(|r| &r.name == name) {
                    return Err(GitNestError::Workspace("同名远程已存在。".into()));
                }
                validate_remote_url(url)?;
            }
            RepoManagementAction::RemoteSetUrl { name, url } => {
                validate_remote_name(name)?;
                if !state.remotes.iter().any(|r| &r.name == name) {
                    return Err(GitNestError::Workspace("远程已不存在。".into()));
                }
                validate_remote_url(url)?;
            }
            RepoManagementAction::RemoteRemove { name } => {
                validate_remote_name(name)?;
                if !state.remotes.iter().any(|r| &r.name == name) {
                    return Err(GitNestError::Workspace("远程已不存在。".into()));
                }
            }
            RepoManagementAction::TagCreate {
                name,
                revision,
                message,
            } => {
                self.git.validate_tag_ref_format(path, name).await?;
                if state.tags.iter().any(|t| &t.name == name) {
                    return Err(GitNestError::Workspace(
                        "同名标签已存在，不会覆盖现有标签。".into(),
                    ));
                }
                let commit = self.git.resolve_commit_revision(path, revision).await?;
                if let Some(msg) = message {
                    validate_text_field(msg, "标签说明", 10_000)?;
                }
                resolved_rev = Some(commit);
            }
            RepoManagementAction::TagDelete { name } => {
                self.git.validate_tag_ref_format(path, name).await?;
                if !state.tags.iter().any(|t| &t.name == name) {
                    return Err(GitNestError::Workspace("标签已不存在。".into()));
                }
            }
            RepoManagementAction::TagPush { name, remote } => {
                self.git.validate_tag_ref_format(path, name).await?;
                if !state.tags.iter().any(|t| &t.name == name) {
                    return Err(GitNestError::Workspace("标签已不存在。".into()));
                }
                validate_remote_name(remote)?;
                let Some(rem) = state.remotes.iter().find(|r| &r.name == remote) else {
                    return Err(GitNestError::Workspace("推送远程已不存在。".into()));
                };
                if rem.push_urls.len() != 1 {
                    return Err(GitNestError::Workspace(
                        "此远程配置了多个推送地址，请先使用 Git 配置确认单一推送目标。".into(),
                    ));
                }
            }
        }
        Ok(format!("{state:?}|{resolved_rev:?}"))
    }

    pub async fn preflight_repo_management(
        &self,
        target: RepositoryTarget,
        action: RepoManagementAction,
    ) -> Result<RepoManagementPreflight> {
        let (ws_id, path) = self.require_non_bare_target(&target)?;
        let fp = self.validate_and_fingerprint_mgmt(&path, &action).await?;
        Ok(self.repo_mgmt.store_preflight(ws_id, target, action, fp))
    }

    pub async fn execute_repo_management(
        self: &Arc<Self>,
        preflight_id: &str,
        confirmed: bool,
    ) -> Result<String> {
        if !confirmed {
            return Err(GitNestError::Workspace("请确认操作范围。".into()));
        }
        let entry = self.repo_mgmt.take_preflight(preflight_id)?;
        let (cur_ws_id, _) = self.require_non_bare_target(&entry.preflight.target)?;
        if cur_ws_id != entry.workspace_id {
            return Err(GitNestError::Workspace(
                "当前 Workspace 已切换，请重新确认；未执行写操作。".into(),
            ));
        }

        let target = entry.preflight.target.clone();
        let action = entry.preflight.action.clone();
        let op_id = self.record_operation_start(
            action.kind_slug(),
            "repository",
            false,
            vec![target.key()],
            format!("正在执行{}...", entry.preflight.summary),
        );

        let rt = Arc::clone(self);
        self.tokio_rt.spawn({
            let op_id_bg = op_id.clone();
            async move {
                rt.yield_background_fetch(&target.repository_id);
                let _lock = rt.repo_mutex(&target.repository_id).lock_owned().await;
                let outcome: Result<String> = async {
                    if Utc::now().timestamp_millis() > entry.expires_at_ms {
                        return Err(GitNestError::PreflightExpired(
                            "排队期间预检已过期，请重新检查。".into(),
                        ));
                    }
                    let (ws_now, path) = rt.require_non_bare_target(&target)?;
                    if ws_now != entry.workspace_id {
                        return Err(GitNestError::Workspace(
                            "仓库、远程地址或标签已变化，请重新确认；未执行写操作。".into(),
                        ));
                    }
                    let now_fp = rt.validate_and_fingerprint_mgmt(&path, &action).await?;
                    if now_fp != entry.fingerprint {
                        return Err(GitNestError::Workspace(
                            "仓库、远程地址或标签已变化，请重新确认；未执行写操作。".into(),
                        ));
                    }
                    match &action {
                        RepoManagementAction::RemoteAdd { name, url } => {
                            rt.git.add_remote(&path, name, url).await?;
                            Ok(format!("已添加远程 {name}。"))
                        }
                        RepoManagementAction::RemoteSetUrl { name, url } => {
                            rt.git.set_remote_url(&path, name, url).await?;
                            Ok(format!("已修改远程 {name} 地址。"))
                        }
                        RepoManagementAction::RemoteRemove { name } => {
                            rt.git.remove_remote(&path, name).await?;
                            Ok(format!("已删除远程 {name}。"))
                        }
                        RepoManagementAction::TagCreate {
                            name,
                            revision,
                            message,
                        } => {
                            rt.git
                                .create_tag(&path, name, Some(revision), message.as_deref())
                                .await?;
                            Ok(format!("已创建标签 {name}。"))
                        }
                        RepoManagementAction::TagDelete { name } => {
                            rt.git.delete_tag(&path, name).await?;
                            Ok(format!("已删除本地标签 {name}。"))
                        }
                        RepoManagementAction::TagPush { name, remote } => {
                            rt.git.push_tag(&path, remote, name).await?;
                            Ok(format!("已将标签 {name} 推送至 {remote}。"))
                        }
                    }
                }
                .await;

                match outcome {
                    Ok(msg) => {
                        let _ = rt.refresh_single_target(&target).await;
                        rt.finish_operation(&op_id_bg, OperationState::Succeeded, 1, 0, msg);
                    }
                    Err(err) => {
                        rt.finish_operation(
                            &op_id_bg,
                            OperationState::Failed,
                            0,
                            1,
                            err.to_string(),
                        );
                    }
                }
            }
        });

        Ok(op_id)
    }
}

impl WorkspaceRuntime {
    pub fn start_repository_creation(
        self: &Arc<Self>,
        kind: RepoCreationKind,
        destination: String,
        url: Option<String>,
        initial_branch: Option<String>,
    ) -> Result<RepoCreationStatus> {
        let dest_trimmed = destination.trim().to_string();
        if dest_trimmed.is_empty() {
            return Err(GitNestError::Workspace("请选择新的目标目录。".into()));
        }
        let origin_ws_id = self.read_state().workspace.id.clone();
        let op_id = self.repo_mgmt.next_id("create_repo");
        let init_msg = match kind {
            RepoCreationKind::Clone => {
                "正在准备克隆，认证使用系统 Git 凭据助手或 SSH 配置…".to_string()
            }
            RepoCreationKind::Init => "正在初始化仓库…".to_string(),
        };
        let status = RepoCreationStatus {
            operation_id: op_id.clone(),
            kind,
            destination: dest_trimmed.clone(),
            state: RepoCreationJobState::Running,
            message: init_msg,
            origin_workspace_id: origin_ws_id,
        };
        let (cancel_tx, cancel_rx) = watch::channel(false);

        {
            let mut guard = self
                .repo_mgmt
                .creations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            guard.retain(|_, v| v.status.state == RepoCreationJobState::Running);
            if guard
                .values()
                .any(|v| v.status.state == RepoCreationJobState::Running)
            {
                return Err(GitNestError::Workspace(
                    "请先等待或取消当前仓库创建。".into(),
                ));
            }
            guard.insert(
                op_id.clone(),
                CreationEntry {
                    status: status.clone(),
                    cancel_tx,
                },
            );
        }

        let rt = Arc::clone(self);
        self.tokio_rt.spawn(async move {
            let pb = PathBuf::from(&dest_trimmed);
            let res = match kind {
                RepoCreationKind::Clone => {
                    let u = url.unwrap_or_default();
                    rt.git
                        .clone_repository(&u, &pb, Some(cancel_rx.clone()))
                        .await
                }
                RepoCreationKind::Init => {
                    rt.git
                        .init_repository_with_branch(&pb, initial_branch.as_deref())
                        .await
                }
            };
            let was_cancelled = *cancel_rx.borrow();
            {
                let mut guard = rt
                    .repo_mgmt
                    .creations
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if let Some(entry) = guard.get_mut(&op_id) {
                    if was_cancelled {
                        entry.status.state = RepoCreationJobState::Cancelled;
                        entry.status.message = "操作已取消。如目标目录已产生文件，将保留供检查；重试请使用新的空目录。".into();
                    } else {
                        match res {
                            Ok(()) => {
                                entry.status.state = RepoCreationJobState::Succeeded;
                                entry.status.message = "仓库已创建，可以加入 Workspace。".into();
                            }
                            Err(err) => {
                                entry.status.state = RepoCreationJobState::Failed;
                                entry.status.message = format!(
                                    "{err}。如目标目录已产生文件，将保留供检查；重试请使用新的空目录。"
                                );
                            }
                        }
                    }
                }
            }
            rt.bump_revision();
        });

        Ok(status)
    }

    pub fn repository_creation_status(&self, operation_id: &str) -> Result<RepoCreationStatus> {
        let guard = self
            .repo_mgmt
            .creations
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard
            .get(operation_id)
            .map(|e| e.status.clone())
            .ok_or_else(|| GitNestError::Workspace("创建任务不存在。".into()))
    }

    pub fn cancel_repository_creation(&self, operation_id: &str) -> Result<()> {
        let guard = self
            .repo_mgmt
            .creations
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(entry) = guard.get(operation_id) else {
            return Err(GitNestError::Workspace("创建任务不存在。".into()));
        };
        if entry.status.state == RepoCreationJobState::Running {
            let _ = entry.cancel_tx.send(true);
        }
        Ok(())
    }

    pub async fn register_created_repository(self: &Arc<Self>, operation_id: &str) -> Result<()> {
        let st = self.repository_creation_status(operation_id)?;
        if st.state != RepoCreationJobState::Succeeded {
            return Err(GitNestError::Workspace(
                "创建尚未完成，暂时无法加入 Workspace。".into(),
            ));
        }
        let current_ws_id = self.read_state().workspace.id.clone();
        if current_ws_id != st.origin_workspace_id {
            self.switch_workspace(&st.origin_workspace_id).await?;
        }
        let _ = self
            .add_directory_to_workspace(PathBuf::from(&st.destination))
            .await?;
        Ok(())
    }

    pub async fn resolve_origin_commit_url_checked(
        &self,
        target: &RepositoryTarget,
        commit_hash: &str,
        remote: Option<&str>,
    ) -> Result<String> {
        let hash = commit_hash.trim();
        if !(40..=64).contains(&hash.len()) || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(GitNestError::Workspace("请选择完整的提交哈希。".into()));
        }
        let (_, path) = self.require_non_bare_target(target)?;
        self.git.resolve_commit_revision(&path, hash).await?;
        let state = self.git.inspect_repository_management(&path).await?;
        let selected = match remote.map(str::trim).filter(|s| !s.is_empty()) {
            Some(rem_name) => state.remotes.iter().find(|r| r.name == rem_name),
            None => state
                .remotes
                .iter()
                .find(|r| r.name == "origin")
                .or_else(|| (state.remotes.len() == 1).then(|| &state.remotes[0])),
        };
        let Some(selected) = selected else {
            return Err(GitNestError::Workspace("请选择一个有效远程。".into()));
        };
        resolve_remote_commit_url_checked(&selected.fetch_url, hash)
    }

    pub async fn resolve_origin_commit_url(
        &self,
        target: &RepositoryTarget,
        commit_hash: &str,
    ) -> Result<Option<String>> {
        match self
            .resolve_origin_commit_url_checked(target, commit_hash, None)
            .await
        {
            Ok(u) => Ok(Some(u)),
            Err(_) => Ok(None),
        }
    }

    pub async fn load_remotes_and_tags(
        &self,
        target: &RepositoryTarget,
    ) -> Result<(Vec<ManagedRemote>, Vec<ManagedTag>)> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        let remotes = self.git.read_remotes(&path).await?;
        let tags = self.git.read_tags(&path).await?;
        Ok((remotes, tags))
    }

    pub async fn load_branches_and_stashes(
        &self,
        target: &RepositoryTarget,
    ) -> Result<(Vec<BranchInfo>, Vec<StashEntry>)> {
        let (path, branch_map) = {
            let guard = self.read_state();
            let mut map = HashMap::new();
            for wt in &guard.workspace.worktrees {
                if wt.repository_id == target.repository_id
                    && let Some(b) = &wt.branch
                {
                    map.insert(b.clone(), wt.path.clone());
                }
            }
            let p = guard
                .workspace
                .find_worktree(&target.worktree_id)
                .map(|w| PathBuf::from(&w.path))
                .ok_or_else(|| GitNestError::Workspace("未找到对应 Worktree 路径".into()))?;
            (p, map)
        };
        let branches = self.git.read_branches(&path, &branch_map).await?;
        let stashes = self.git.read_stashes(&path).await?;
        Ok((branches, stashes))
    }

    pub async fn clone_and_add_to_workspace(
        self: &Arc<Self>,
        url: &str,
        destination: PathBuf,
    ) -> Result<()> {
        let op_id = self.record_operation_start(
            "clone",
            "workspace",
            false,
            vec![destination.to_string_lossy().into_owned()],
            format!("正在克隆 {url} ..."),
        );
        let (tx, rx) = watch::channel(false);
        if let Ok(mut map) = self.active_cancellations.lock() {
            map.insert(op_id.clone(), tx);
        }
        let res = self.git.clone_repository(url, &destination, Some(rx)).await;
        if let Ok(mut map) = self.active_cancellations.lock() {
            map.remove(&op_id);
        }
        match res {
            Ok(()) => {
                self.finish_operation(
                    &op_id,
                    OperationState::Succeeded,
                    1,
                    0,
                    "克隆成功并加入当前 Workspace",
                );
                let _ = self.add_directory_to_workspace(destination).await?;
                Ok(())
            }
            Err(err) => {
                self.finish_operation(&op_id, OperationState::Failed, 0, 1, err.to_string());
                Err(err)
            }
        }
    }

    pub async fn init_and_add_to_workspace(self: &Arc<Self>, destination: PathBuf) -> Result<()> {
        self.git.init_repository(&destination).await?;
        let _ = self.add_directory_to_workspace(destination).await?;
        Ok(())
    }

    pub(crate) async fn dispatch_misc_command(
        self: &Arc<Self>,
        cmd: GitNestCommand,
    ) -> Result<(usize, usize, String)> {
        match cmd {
            GitNestCommand::AppendGitignore {
                target,
                relative_path,
                scope,
                target_file,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                let rule = self
                    .git
                    .append_ignore_rule(&path, &relative_path, scope, target_file)
                    .await?;
                self.refresh_single_target(&target).await?;
                Ok((
                    1,
                    0,
                    format!("已向 {} 追加规则 {rule}", target_file.label()),
                ))
            }
            GitNestCommand::AddRemote { target, name, url } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git.add_remote(&path, &name, &url).await?;
                Ok((1, 0, format!("已添加远程 {name}")))
            }
            GitNestCommand::SetRemoteUrl { target, name, url } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git.set_remote_url(&path, &name, &url).await?;
                Ok((1, 0, format!("已更新远程 {name} 地址")))
            }
            GitNestCommand::RenameRemote {
                target,
                old_name,
                new_name,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git.rename_remote(&path, &old_name, &new_name).await?;
                Ok((1, 0, format!("已将远程 {old_name} 重命名为 {new_name}")))
            }
            GitNestCommand::RemoveRemote { target, name } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git.remove_remote(&path, &name).await?;
                Ok((1, 0, format!("已移除远程 {name}")))
            }
            GitNestCommand::CreateTag {
                target,
                tag_name,
                start_point,
                message,
                push_remote,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git
                    .create_tag(&path, &tag_name, start_point.as_deref(), message.as_deref())
                    .await?;
                if let Some(rem) = push_remote.as_deref().filter(|r| !r.trim().is_empty()) {
                    self.git.push_tag(&path, rem, &tag_name).await?;
                    Ok((1, 0, format!("已创建并推送标签 {tag_name} 至 {rem}")))
                } else {
                    Ok((1, 0, format!("已创建标签 {tag_name}")))
                }
            }
            GitNestCommand::DeleteTag { target, tag_name } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git.delete_tag(&path, &tag_name).await?;
                Ok((1, 0, format!("已删除本地标签 {tag_name}")))
            }
            GitNestCommand::PushTag {
                target,
                remote,
                tag_name,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git.push_tag(&path, &remote, &tag_name).await?;
                Ok((1, 0, format!("已推送标签 {tag_name} 至 {remote}")))
            }
            _ => Ok((0, 0, "无需执行".into())),
        }
    }
}

#[cfg(test)]
mod service_branches_parity_tests {
    use super::{RepoCreationJobState, RepoCreationKind, RepoManagementAction};
    use crate::service::WorkspaceRuntime;
    use gitnest_storage::{DataRegistry, GitNestStorage};
    use std::process::Command;
    use uuid::Uuid;

    fn run_git(dir: &std::path::Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git command");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    #[test]
    fn preflights_and_executes_remote_tag_and_creation_safely() {
        let tmp_base = std::env::temp_dir().join(format!("gitnest-m4-svc-{}", Uuid::new_v4()));
        let storage_dir = tmp_base.join("storage");
        let ws_root = tmp_base.join("ws");
        let repo_dir = ws_root.join("alpha");
        let bare_remote = tmp_base.join("remote-repo");
        std::fs::create_dir_all(&repo_dir).unwrap();
        std::fs::create_dir_all(&bare_remote).unwrap();

        run_git(&bare_remote, &["init", "--bare"]);
        run_git(&repo_dir, &["init", "--initial-branch=main"]);
        run_git(&repo_dir, &["config", "user.name", "Parity"]);
        run_git(&repo_dir, &["config", "user.email", "parity-user"]);
        std::fs::write(repo_dir.join("README.txt"), "# alpha\n").unwrap();
        run_git(&repo_dir, &["add", "."]);
        run_git(&repo_dir, &["commit", "-m", "init"]);

        let reg = DataRegistry::from_root(storage_dir).unwrap();
        let storage = GitNestStorage::from_registry(reg);
        let rt = WorkspaceRuntime::bootstrap_with_storage(storage).unwrap();
        rt.block_on(async {
            rt.create_workspace("WS".into(), Some(ws_root.clone()))
                .await
                .unwrap();
        });
        let target = rt.snapshot().workspace.selected_target.unwrap();

        let pf_add = rt
            .block_on(rt.preflight_repo_management(
                target.clone(),
                RepoManagementAction::RemoteAdd {
                    name: "origin".into(),
                    url: bare_remote.to_string_lossy().into_owned(),
                },
            ))
            .unwrap();
        assert!(pf_add.summary.contains("添加远程：origin"));
        let op_add = rt
            .block_on(rt.execute_repo_management(&pf_add.preflight_id, true))
            .unwrap();
        assert!(!op_add.is_empty());
        assert!(
            rt.block_on(rt.execute_repo_management(&pf_add.preflight_id, true))
                .is_err(),
            "preflight_id must be one-shot"
        );

        for _ in 0..160 {
            if rt
                .snapshot()
                .operations
                .iter()
                .find(|o| o.id == op_add)
                .is_some_and(|o| !o.state.is_active())
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }

        let pf_tag = rt
            .block_on(rt.preflight_repo_management(
                target.clone(),
                RepoManagementAction::TagCreate {
                    name: "v1.0.0".into(),
                    revision: "HEAD".into(),
                    message: Some("annotated release".into()),
                },
            ))
            .unwrap();
        let op_tag = rt
            .block_on(rt.execute_repo_management(&pf_tag.preflight_id, true))
            .unwrap();
        for _ in 0..160 {
            if rt
                .snapshot()
                .operations
                .iter()
                .find(|o| o.id == op_tag)
                .is_some_and(|o| !o.state.is_active())
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let inspected = rt.block_on(rt.inspect_repo_management(&target)).unwrap();
        assert_eq!(inspected.remotes.len(), 1);
        assert_eq!(inspected.tags.len(), 1);
        assert!(inspected.tags[0].is_annotated);

        let init_dest = ws_root.join("newly-inited");
        let job = rt
            .start_repository_creation(
                RepoCreationKind::Init,
                init_dest.to_string_lossy().into_owned(),
                None,
                Some("trunk".into()),
            )
            .unwrap();
        for _ in 0..160 {
            if rt
                .repository_creation_status(&job.operation_id)
                .unwrap()
                .state
                != RepoCreationJobState::Running
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert_eq!(
            rt.repository_creation_status(&job.operation_id)
                .unwrap()
                .state,
            RepoCreationJobState::Succeeded
        );
        rt.block_on(rt.register_created_repository(&job.operation_id))
            .unwrap();
        assert!(
            rt.snapshot()
                .workspace
                .repositories
                .iter()
                .any(|r| r.name == "newly-inited")
        );
    }
}
