use crate::external::AiCommitService;
use crate::preflight::PreflightEngine;
use crate::scanner::WorkspaceScanner;
use crate::watcher::WorkspaceWatcherManager;
use chrono::Utc;
use gitnest_core::{
    AppSettings, BranchInfo, CommandPreflight, CommitDetail, CommitGraphRow, FileHistoryEntry,
    GitFetchMode, GitNestCommand, GitNestError, MonitorMode, MonitorStatus, OperationState,
    RepositoryStatusSnapshot, RepositoryTarget, Result, StashAction, StashEntry,
    WORKSPACE_CATALOG_SCHEMA_VERSION, Workspace, WorkspaceCatalog, WorkspaceOperation,
    WorkspaceRoot, normalize_path_identity,
};
use gitnest_git::GitCliAdapter;
use gitnest_storage::GitNestStorage;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use tokio::sync::{Semaphore, watch};
use uuid::Uuid;

const STATUS_REFRESH_CONCURRENCY: usize = 6;
const BATCH_COMMAND_CONCURRENCY: usize = 4;

#[derive(Debug, Clone)]
pub struct RuntimeSnapshot {
    pub catalog: WorkspaceCatalog,
    pub workspace: Workspace,
    pub snapshots: HashMap<String, RepositoryStatusSnapshot>,
    pub operations: Vec<WorkspaceOperation>,
    pub monitor: MonitorStatus,
    pub settings: AppSettings,
    pub settings_write_blocked: Option<String>,
    pub git_version: Option<String>,
    pub revision: u64,
}

struct MutableState {
    catalog: WorkspaceCatalog,
    workspace: Workspace,
    snapshots: HashMap<String, RepositoryStatusSnapshot>,
    operations: Vec<WorkspaceOperation>,
    settings: AppSettings,
    settings_write_blocked: Option<String>,
}

/// GitNest 核心多仓库运行时（线程安全，供 GPUI 视图在后台线程池无阻塞调用）
pub struct WorkspaceRuntime {
    tokio_rt: tokio::runtime::Runtime,
    git: GitCliAdapter,
    storage: GitNestStorage,
    scanner: WorkspaceScanner,
    preflight: PreflightEngine,
    watcher: WorkspaceWatcherManager,
    ai: AiCommitService,
    git_version: Option<String>,
    state: RwLock<MutableState>,
    refresh_limiter: Arc<Semaphore>,
    repo_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    active_cancellations: Mutex<HashMap<String, watch::Sender<bool>>>,
    bg_fetch_cancellations: Mutex<HashMap<String, watch::Sender<bool>>>,
    revision: AtomicU64,
    change_tx: watch::Sender<u64>,
}

impl WorkspaceRuntime {
    pub fn bootstrap() -> Result<Arc<Self>> {
        let storage = GitNestStorage::open_default()?;
        Self::bootstrap_with_storage(storage)
    }

    pub fn bootstrap_with_storage(storage: GitNestStorage) -> Result<Arc<Self>> {
        let tokio_rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .thread_name("gitnest-runtime")
            .build()
            .map_err(|e| GitNestError::Io(format!("初始化异步运行时失败: {e}")))?;

        let (catalog, workspace) = storage.load_or_init_workspaces()?;
        let cached_snapshots = storage.load_snapshots(&workspace.id);
        let operations = storage.load_operations(&workspace.id);
        let (settings, settings_write_blocked) = storage.load_settings_checked();

        let mut snapshots = HashMap::with_capacity(cached_snapshots.len());
        for snap in cached_snapshots {
            let key = format!("{}:{}", snap.repository_id, snap.worktree_id);
            snapshots.insert(key, snap);
        }

        let git = GitCliAdapter::default();
        let git_version = probe_git_version_fast();
        let scanner = WorkspaceScanner::new(git.clone());
        let (change_tx, _) = watch::channel(1u64);

        let runtime = Arc::new(Self {
            tokio_rt,
            git,
            storage,
            scanner,
            preflight: PreflightEngine::new(),
            watcher: WorkspaceWatcherManager::new(),
            ai: AiCommitService::new(),
            git_version,
            state: RwLock::new(MutableState {
                catalog,
                workspace,
                snapshots,
                operations,
                settings,
                settings_write_blocked,
            }),
            refresh_limiter: Arc::new(Semaphore::new(STATUS_REFRESH_CONCURRENCY)),
            repo_locks: Mutex::new(HashMap::new()),
            active_cancellations: Mutex::new(HashMap::new()),
            bg_fetch_cancellations: Mutex::new(HashMap::new()),
            revision: AtomicU64::new(1),
            change_tx,
        });

        runtime.rebind_watchers();
        runtime.start_polling_fallback_loop();
        runtime.start_auto_fetch_loop();
        runtime.trigger_background_fetch_if_startup();
        Ok(runtime)
    }

    fn read_state(&self) -> std::sync::RwLockReadGuard<'_, MutableState> {
        self.state.read().unwrap_or_else(|e| e.into_inner())
    }

    fn write_state(&self) -> std::sync::RwLockWriteGuard<'_, MutableState> {
        self.state.write().unwrap_or_else(|e| e.into_inner())
    }

    pub fn subscribe_changes(&self) -> watch::Receiver<u64> {
        self.change_tx.subscribe()
    }

    pub fn git(&self) -> &GitCliAdapter {
        &self.git
    }

    pub fn storage(&self) -> &GitNestStorage {
        &self.storage
    }

    /// 在内置 Tokio 多线程运行时中执行异步任务（避免与 GPUI 前台线程冲突）
    pub fn block_on<F: std::future::Future>(&self, fut: F) -> F::Output {
        self.tokio_rt.block_on(fut)
    }

    pub fn snapshot(&self) -> RuntimeSnapshot {
        let guard = self.read_state();
        RuntimeSnapshot {
            catalog: guard.catalog.clone(),
            workspace: guard.workspace.clone(),
            snapshots: guard.snapshots.clone(),
            operations: guard.operations.clone(),
            monitor: self.watcher.status(),
            settings: guard.settings.clone(),
            settings_write_blocked: guard.settings_write_blocked.clone(),
            git_version: self.git_version.clone(),
            revision: self.revision.load(Ordering::Relaxed),
        }
    }

    fn bump_revision(&self) {
        let next = self.revision.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.change_tx.send(next);
    }

    fn rebind_watchers(self: &Arc<Self>) {
        let ws = {
            let guard = self.read_state();
            guard.workspace.clone()
        };
        let weak = Arc::downgrade(self);
        self.watcher.reconfigure(&ws, move || {
            if let Some(rt) = weak.upgrade() {
                let rt_clone = Arc::clone(&rt);
                rt.tokio_rt.spawn(async move {
                    let _ = rt_clone.refresh_all_targets(true).await;
                });
            }
        });
        self.bump_revision();
    }

    fn repo_mutex(&self, repo_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut guard = self.repo_locks.lock().unwrap_or_else(|e| e.into_inner());
        Arc::clone(
            guard
                .entry(repo_id.to_string())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
        )
    }

    fn start_polling_fallback_loop(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        self.tokio_rt.spawn(async move {
            let mut ticker = tokio::time::interval(std::time::Duration::from_secs(30));
            ticker.tick().await;
            loop {
                ticker.tick().await;
                let Some(rt) = weak.upgrade() else {
                    break;
                };
                if rt.watcher.status().mode == MonitorMode::Polling {
                    let _ = rt.refresh_all_targets(true).await;
                }
            }
        });
    }

    fn start_auto_fetch_loop(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        self.tokio_rt.spawn(async move {
            let mut last_run = std::time::Instant::now();
            let mut ticker = tokio::time::interval(std::time::Duration::from_secs(30));
            ticker.tick().await;
            loop {
                ticker.tick().await;
                let Some(rt) = weak.upgrade() else {
                    break;
                };
                let (enabled, interval_mins, targets, prune) = {
                    let guard = rt.read_state();
                    (
                        guard.settings.git.auto_fetch,
                        guard.settings.git.auto_fetch_interval_minutes.max(1) as u64,
                        guard.workspace.targets(),
                        guard.settings.git.prune_on_fetch,
                    )
                };
                if !enabled || targets.is_empty() {
                    continue;
                }
                if last_run.elapsed() < std::time::Duration::from_secs(interval_mins * 60) {
                    continue;
                }
                last_run = std::time::Instant::now();
                let mut seen_repos = std::collections::HashSet::new();
                for target in targets {
                    if !seen_repos.insert(target.repository_id.clone()) {
                        continue;
                    }
                    rt.run_background_fetch_if_idle(&target, prune).await;
                }
            }
        });
    }

    async fn run_background_fetch_if_idle(
        self: &Arc<Self>,
        target: &RepositoryTarget,
        prune: bool,
    ) {
        let Some(path) = self.worktree_path(&target.worktree_id) else {
            return;
        };
        let Ok(_lock) = self.repo_mutex(&target.repository_id).try_lock_owned() else {
            return;
        };
        let (tx, rx) = watch::channel(false);
        {
            let mut map = self
                .bg_fetch_cancellations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            map.insert(target.repository_id.clone(), tx);
        }
        let fetched = self.git.fetch(&path, None, prune, Some(rx)).await;
        {
            let mut map = self
                .bg_fetch_cancellations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            map.remove(&target.repository_id);
        }
        if fetched.is_ok() {
            let _ = self.refresh_single_target(target).await;
        }
    }

    fn trigger_background_fetch_if_startup(self: &Arc<Self>) {
        let (enabled, targets, prune) = {
            let guard = self.read_state();
            let auto = guard.settings.git.auto_fetch
                && guard.settings.git.fetch_mode == GitFetchMode::Startup;
            (auto, guard.workspace.targets(), guard.settings.git.prune_on_fetch)
        };
        if !enabled || targets.is_empty() {
            return;
        }
        let rt = Arc::clone(self);
        self.tokio_rt.spawn(async move {
            for target in targets {
                rt.run_background_fetch_for_target(&target, prune).await;
            }
        });
    }

    async fn run_background_fetch_for_target(
        self: &Arc<Self>,
        target: &RepositoryTarget,
        prune: bool,
    ) {
        let Some(path) = self.worktree_path(&target.worktree_id) else {
            return;
        };
        let (tx, rx) = watch::channel(false);
        {
            let mut map = self
                .bg_fetch_cancellations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            map.insert(target.repository_id.clone(), tx);
        }
        let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        let fetched = self.git.fetch(&path, None, prune, Some(rx)).await;
        {
            let mut map = self
                .bg_fetch_cancellations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            map.remove(&target.repository_id);
        }
        if fetched.is_ok() {
            let _ = self.refresh_single_target(target).await;
        }
    }

    /// 当用户对仓库发起主动操作时，立即抢占并取消后台正在进行的自动 Fetch，防止 .git 锁争用
    pub fn yield_background_fetch(&self, repo_id: &str) {
        if let Ok(mut map) = self.bg_fetch_cancellations.lock()
            && let Some(tx) = map.remove(repo_id)
        {
            let _ = tx.send(true);
        }
    }

    pub fn select_target(&self, target: RepositoryTarget) -> Result<()> {
        let ws_to_save = {
            let mut guard = self.write_state();
            guard.workspace.selected_target = Some(target);
            guard.workspace.updated_at = Utc::now().to_rfc3339();
            guard.workspace.clone()
        };
        self.storage.save_workspace(&ws_to_save)?;
        self.bump_revision();
        Ok(())
    }

    pub fn set_group_collapsed(&self, group_id: &str, collapsed: bool) -> Result<()> {
        let ws_to_save = {
            let mut guard = self.write_state();
            if let Some(grp) = guard.workspace.groups.iter_mut().find(|g| g.id == group_id) {
                grp.collapsed = collapsed;
            }
            guard.workspace.clone()
        };
        self.storage.save_workspace(&ws_to_save)?;
        self.bump_revision();
        Ok(())
    }

    pub fn set_all_groups_collapsed(&self, collapsed: bool) -> Result<()> {
        let ws_to_save = {
            let mut guard = self.write_state();
            for grp in &mut guard.workspace.groups {
                grp.collapsed = collapsed;
            }
            guard.workspace.clone()
        };
        self.storage.save_workspace(&ws_to_save)?;
        self.bump_revision();
        Ok(())
    }

    pub fn move_group(&self, group_id: &str, delta: isize) -> Result<()> {
        let ws_to_save = {
            let mut guard = self.write_state();
            let Some(pos) = guard.workspace.groups.iter().position(|g| g.id == group_id) else {
                return Ok(());
            };
            let new_pos = pos as isize + delta;
            if new_pos < 0 || new_pos >= guard.workspace.groups.len() as isize {
                return Ok(());
            }
            guard.workspace.groups.swap(pos, new_pos as usize);
            guard.workspace.updated_at = Utc::now().to_rfc3339();
            guard.workspace.clone()
        };
        self.storage.save_workspace(&ws_to_save)?;
        self.bump_revision();
        Ok(())
    }

    pub fn rename_group(&self, group_id: &str, new_name: &str) -> Result<()> {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return Err(GitNestError::Workspace("分组名称不能为空".into()));
        }
        let ws_to_save = {
            let mut guard = self.write_state();
            if let Some(grp) = guard.workspace.groups.iter_mut().find(|g| g.id == group_id) {
                grp.name = trimmed.to_string();
            }
            guard.workspace.updated_at = Utc::now().to_rfc3339();
            guard.workspace.clone()
        };
        self.storage.save_workspace(&ws_to_save)?;
        self.bump_revision();
        Ok(())
    }

    pub fn remove_repository_from_workspace(self: &Arc<Self>, repository_id: &str) -> Result<()> {
        let ws_to_save = {
            let mut guard = self.write_state();
            guard.workspace.repositories.retain(|r| r.id != repository_id);
            guard.workspace.worktrees.retain(|w| w.repository_id != repository_id);
            for grp in &mut guard.workspace.groups {
                grp.targets.retain(|t| t.repository_id != repository_id);
            }
            if guard
                .workspace
                .selected_target
                .as_ref()
                .is_some_and(|t| t.repository_id == repository_id)
            {
                guard.workspace.selected_target = guard.workspace.targets().into_iter().next();
            }
            guard.snapshots.retain(|k, _| !k.starts_with(&format!("{repository_id}:")));
            guard.workspace.updated_at = Utc::now().to_rfc3339();
            guard.workspace.clone()
        };
        self.storage.save_workspace(&ws_to_save)?;
        self.rebind_watchers();
        Ok(())
    }

    pub async fn create_workspace(
        self: &Arc<Self>,
        name: String,
        root_dir: Option<PathBuf>,
    ) -> Result<Workspace> {
        let id = format!("ws_{}", &Uuid::new_v4().simple().to_string()[..12]);
        let mut ws = Workspace::empty(&id, name.trim());
        if let Some(dir) = root_dir {
            ws.canonical_path = Some(normalize_path_identity(&dir));
            ws.path = Some(dir.to_string_lossy().into_owned());
            self.scanner.rescan_workspace(&mut ws).await?;
        }

        let catalog_to_save = {
            let mut guard = self.write_state();
            guard.catalog.active_workspace_id = ws.id.clone();
            guard.catalog.workspaces.push(ws.summary());
            guard.catalog.updated_at = Utc::now().to_rfc3339();
            guard.catalog.schema_version = WORKSPACE_CATALOG_SCHEMA_VERSION;
            guard.workspace = ws.clone();
            guard.snapshots.clear();
            guard.operations.clear();
            guard.catalog.clone()
        };

        self.storage.save_workspace(&ws)?;
        self.storage.save_catalog(&catalog_to_save)?;
        self.rebind_watchers();
        let _ = self.refresh_all_targets(true).await;
        Ok(ws)
    }

    pub async fn switch_workspace(self: &Arc<Self>, workspace_id: &str) -> Result<()> {
        let Some(ws) = self.storage.load_workspace(workspace_id)? else {
            return Err(GitNestError::Workspace(format!(
                "未找到 Workspace: {workspace_id}"
            )));
        };
        let cached = self.storage.load_snapshots(&ws.id);
        let ops = self.storage.load_operations(&ws.id);

        let catalog_to_save = {
            let mut guard = self.write_state();
            guard.catalog.active_workspace_id = ws.id.clone();
            guard.catalog.updated_at = Utc::now().to_rfc3339();
            guard.workspace = ws;
            guard.snapshots = cached
                .into_iter()
                .map(|s| (format!("{}:{}", s.repository_id, s.worktree_id), s))
                .collect();
            guard.operations = ops;
            guard.catalog.clone()
        };

        self.storage.save_catalog(&catalog_to_save)?;
        self.rebind_watchers();
        let _ = self.refresh_all_targets(true).await;
        Ok(())
    }

    pub fn rename_workspace(&self, workspace_id: &str, new_name: &str) -> Result<()> {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return Err(GitNestError::Workspace("Workspace 名称不能为空".into()));
        }
        let (ws_to_save, catalog_to_save) = {
            let mut guard = self.write_state();
            let now = Utc::now().to_rfc3339();
            let mut target_ws = if guard.workspace.id == workspace_id {
                guard.workspace.name = trimmed.to_string();
                guard.workspace.updated_at = now.clone();
                Some(guard.workspace.clone())
            } else {
                None
            };
            if target_ws.is_none()
                && let Some(mut loaded) = self.storage.load_workspace(workspace_id)?
            {
                loaded.name = trimmed.to_string();
                loaded.updated_at = now.clone();
                target_ws = Some(loaded);
            }
            let Some(ws) = target_ws else {
                return Err(GitNestError::Workspace(format!(
                    "未找到 Workspace: {workspace_id}"
                )));
            };
            if let Some(entry) = guard
                .catalog
                .workspaces
                .iter_mut()
                .find(|s| s.id == workspace_id)
            {
                *entry = ws.summary();
            }
            guard.catalog.updated_at = now;
            (ws, guard.catalog.clone())
        };
        self.storage.save_workspace(&ws_to_save)?;
        self.storage.save_catalog(&catalog_to_save)?;
        self.bump_revision();
        Ok(())
    }

    pub async fn delete_workspace(self: &Arc<Self>, workspace_id: &str) -> Result<()> {
        let next_active_id = {
            let guard = self.read_state();
            if guard.catalog.workspaces.len() <= 1 {
                return Err(GitNestError::Workspace(
                    "至少需要保留一个 Workspace，无法删除最后一个工作区".into(),
                ));
            }
            if !guard.catalog.workspaces.iter().any(|w| w.id == workspace_id) {
                return Err(GitNestError::Workspace(format!(
                    "未找到 Workspace: {workspace_id}"
                )));
            }
            if guard.catalog.active_workspace_id == workspace_id {
                guard
                    .catalog
                    .workspaces
                    .iter()
                    .find(|w| w.id != workspace_id)
                    .map(|w| w.id.clone())
            } else {
                None
            }
        };

        if let Some(next_id) = next_active_id {
            self.switch_workspace(&next_id).await?;
        }

        let catalog_to_save = {
            let mut guard = self.write_state();
            guard.catalog.workspaces.retain(|w| w.id != workspace_id);
            guard.catalog.updated_at = Utc::now().to_rfc3339();
            guard.catalog.clone()
        };
        self.storage.save_catalog(&catalog_to_save)?;
        self.storage.delete_workspace_files(workspace_id)?;
        self.bump_revision();
        Ok(())
    }

    pub async fn add_directory_to_workspace(
        self: &Arc<Self>,
        directory: PathBuf,
    ) -> Result<usize> {
        if !directory.is_dir() {
            return Err(GitNestError::Workspace("所选路径不是有效文件夹".into()));
        }
        let canonical = normalize_path_identity(&directory);
        let mut ws = {
            let guard = self.read_state();
            guard.workspace.clone()
        };

        let before_count = ws.worktrees.len();
        if ws.path.is_none() {
            ws.path = Some(directory.to_string_lossy().into_owned());
            ws.canonical_path = Some(canonical);
        } else if ws.canonical_path.as_deref() != Some(canonical.as_str())
            && !ws
                .additional_roots
                .iter()
                .any(|r| r.canonical_path == canonical)
        {
            ws.additional_roots.push(WorkspaceRoot {
                path: directory.to_string_lossy().into_owned(),
                canonical_path: canonical,
                excludes: Vec::new(),
            });
        }

        self.scanner.rescan_workspace(&mut ws).await?;
        let added = ws.worktrees.len().saturating_sub(before_count);
        self.commit_workspace_update(ws)?;
        self.rebind_watchers();
        let _ = self.refresh_all_targets(true).await;
        Ok(added)
    }

    pub async fn rescan_current_workspace(self: &Arc<Self>) -> Result<()> {
        let mut ws = {
            let guard = self.read_state();
            guard.workspace.clone()
        };
        self.scanner.rescan_workspace(&mut ws).await?;
        self.commit_workspace_update(ws)?;
        self.rebind_watchers();
        let _ = self.refresh_all_targets(true).await;
        Ok(())
    }

    fn commit_workspace_update(&self, ws: Workspace) -> Result<()> {
        let catalog_to_save = {
            let mut guard = self.write_state();
            if let Some(item) = guard
                .catalog
                .workspaces
                .iter_mut()
                .find(|s| s.id == ws.id)
            {
                *item = ws.summary();
            }
            guard.catalog.updated_at = Utc::now().to_rfc3339();
            guard.workspace = ws.clone();
            guard.catalog.clone()
        };
        self.storage.save_workspace(&ws)?;
        self.storage.save_catalog(&catalog_to_save)?;
        self.bump_revision();
        Ok(())
    }

    /// 并发限流刷新全部仓库状态快照；`background = true` 时绝不挤占用户操作中心历史
    pub async fn refresh_all_targets(&self, background: bool) -> Result<()> {
        let (workspace_id, worktrees) = {
            let guard = self.read_state();
            (guard.workspace.id.clone(), guard.workspace.worktrees.clone())
        };
        if worktrees.is_empty() {
            return Ok(());
        }

        let op_id = (!background).then(|| {
            self.record_operation_start(
                "status-refresh",
                "workspace",
                false,
                worktrees.iter().map(|w| w.id.clone()).collect(),
                format!("正在刷新 {} 个工作目录状态...", worktrees.len()),
            )
        });

        let mut handles = Vec::with_capacity(worktrees.len());
        for wt in worktrees {
            if wt.is_bare {
                continue;
            }
            let git = self.git.clone();
            let sem = Arc::clone(&self.refresh_limiter);
            let next_ver = self.revision.load(Ordering::Relaxed) + 1;
            handles.push(tokio::spawn(async move {
                let _permit = sem.acquire_owned().await.ok()?;
                let path = PathBuf::from(&wt.path);
                if !path.exists() {
                    return None;
                }
                git.read_status_snapshot(&path, &wt.repository_id, &wt.id, next_ver, None)
                    .await
                    .ok()
            }));
        }

        let mut refreshed = Vec::new();
        for handle in handles {
            if let Ok(Some(snap)) = handle.await {
                refreshed.push(snap);
            }
        }

        let all_snapshots: Vec<RepositoryStatusSnapshot> = {
            let mut guard = self.write_state();
            for snap in refreshed {
                let key = format!("{}:{}", snap.repository_id, snap.worktree_id);
                guard.snapshots.insert(key, snap);
            }
            guard.snapshots.values().cloned().collect()
        };

        let _ = self.storage.save_snapshots(&workspace_id, &all_snapshots);
        if let Some(id) = op_id {
            self.finish_operation(&id, OperationState::Succeeded, all_snapshots.len(), 0, "全部仓库状态刷新完成");
        }
        self.bump_revision();
        Ok(())
    }

    pub async fn refresh_single_target(&self, target: &RepositoryTarget) -> Result<()> {
        let wt = {
            let guard = self.read_state();
            guard.workspace.find_worktree(&target.worktree_id).cloned()
        };
        let Some(wt) = wt else {
            return Ok(());
        };
        let next_ver = self.revision.load(Ordering::Relaxed) + 1;
        let snap = self
            .git
            .read_status_snapshot(
                Path::new(&wt.path),
                &wt.repository_id,
                &wt.id,
                next_ver,
                None,
            )
            .await?;

        let (ws_id, list) = {
            let mut guard = self.write_state();
            guard.snapshots.insert(target.key(), snap);
            (
                guard.workspace.id.clone(),
                guard.snapshots.values().cloned().collect::<Vec<_>>(),
            )
        };
        let _ = self.storage.save_snapshots(&ws_id, &list);
        self.bump_revision();
        Ok(())
    }

    /// 签发两阶段操作预检令牌
    pub fn preflight_command(&self, command: GitNestCommand) -> CommandPreflight {
        let guard = self.read_state();
        self.preflight
            .build_preflight(command, &guard.workspace, &guard.snapshots)
    }

    /// 消费并执行通过预检确认的单仓或多仓批量命令，自动写入操作中心并支持取消
    pub async fn execute_preflighted(self: &Arc<Self>, preflight_id: &str) -> Result<String> {
        let pf = self.preflight.consume_verified(preflight_id)?;
        let cmd = pf.command;
        let kind_label = cmd.kind_label().to_string();

        let (cancel_tx, cancel_rx) = watch::channel(false);
        let op_id = self.record_operation_start(
            &kind_label,
            "command",
            false,
            vec![pf.target_summary.clone()],
            format!("正在执行: {} ({})", kind_label, pf.target_summary),
        );
        if let Ok(mut map) = self.active_cancellations.lock() {
            map.insert(op_id.clone(), cancel_tx);
        }

        let exec_res = self.dispatch_command(&op_id, cmd, cancel_rx).await;

        if let Ok(mut map) = self.active_cancellations.lock() {
            map.remove(&op_id);
        }

        match &exec_res {
            Ok((succ, fail, msg)) => {
                let st = if *fail > 0 && *succ == 0 {
                    OperationState::Failed
                } else {
                    OperationState::Succeeded
                };
                self.finish_operation(&op_id, st, *succ, *fail, msg);
            }
            Err(GitNestError::Cancelled) => {
                self.finish_operation(&op_id, OperationState::Cancelled, 0, 0, "用户已取消操作");
            }
            Err(err) => {
                self.finish_operation(&op_id, OperationState::Failed, 0, 1, err.to_string());
            }
        }

        exec_res.map(|(_, _, msg)| msg)
    }

    pub fn cancel_operation(&self, operation_id: &str) {
        if let Ok(mut map) = self.active_cancellations.lock()
            && let Some(tx) = map.remove(operation_id)
        {
            let _ = tx.send(true);
        }
        let mut guard = self.write_state();
        if let Some(op) = guard.operations.iter_mut().find(|o| o.id == operation_id)
            && op.state.is_active()
        {
            op.state = OperationState::Cancelling;
            op.message = "正在中止子进程...".into();
        }
        drop(guard);
        self.bump_revision();
    }

    async fn dispatch_command(
        self: &Arc<Self>,
        op_id: &str,
        cmd: GitNestCommand,
        cancel_rx: watch::Receiver<bool>,
    ) -> Result<(usize, usize, String)> {
        match cmd {
            GitNestCommand::BatchFetch {
                targets,
                remote,
                prune,
            } => {
                self.run_batch_fetch_deduped(op_id, targets, remote, prune, cancel_rx)
                    .await
            }
            GitNestCommand::BatchPullFfOnly { targets } => {
                self.run_batch_targets_concurrent(
                    op_id,
                    targets,
                    cancel_rx,
                    "快进拉取完成",
                    |rt, t, rx| async move {
                        let Some(path) = rt.worktree_path(&t.worktree_id) else {
                            return Ok(false);
                        };
                        rt.git.pull_ff_only(&path, Some(rx)).await?;
                        let _ = rt.refresh_single_target(&t).await;
                        Ok(true)
                    },
                )
                .await
            }
            GitNestCommand::BatchPush {
                targets,
                remote,
                force_with_lease,
            } => {
                let remote_arc = Arc::new(remote);
                self.run_batch_targets_concurrent(
                    op_id,
                    targets,
                    cancel_rx,
                    "推送完成",
                    move |rt, t, rx| {
                        let rem = Arc::clone(&remote_arc);
                        async move {
                            let (Some(path), branch_opt, needs_upstream) = rt.target_push_meta(&t)
                            else {
                                return Ok(false);
                            };
                            let remote_ref =
                                rem.as_deref().or(needs_upstream.then_some("origin"));
                            let push_strategy = rt.read_state().settings.git.push_strategy;
                            let first_try = rt
                                .git
                                .push(
                                    &path,
                                    remote_ref,
                                    branch_opt.as_deref(),
                                    needs_upstream,
                                    force_with_lease,
                                    Some(rx.clone()),
                                )
                                .await;
                            if let Err(err) = first_try {
                                let msg = err.to_string().to_ascii_lowercase();
                                let rejected = msg.contains("non-fast-forward")
                                    || msg.contains("fetch first")
                                    || msg.contains("rejected");
                                if rejected && !force_with_lease {
                                    rt.git
                                        .pull_with_strategy(&path, push_strategy, Some(rx.clone()))
                                        .await?;
                                    rt.git
                                        .push(
                                            &path,
                                            remote_ref,
                                            branch_opt.as_deref(),
                                            needs_upstream,
                                            false,
                                            Some(rx),
                                        )
                                        .await?;
                                } else {
                                    return Err(err);
                                }
                            }
                            let _ = rt.refresh_single_target(&t).await;
                            Ok(true)
                        }
                    },
                )
                .await
            }
            other => self.dispatch_single_command(other).await,
        }
    }

    /// 多仓库/多 Worktree 智能并发 Fetch：同一父仓库共享 common_dir 仅执行一次远程网络拉取，随后刷新其全部关联 Worktree
    async fn run_batch_fetch_deduped(
        self: &Arc<Self>,
        op_id: &str,
        targets: Vec<RepositoryTarget>,
        remote: Option<String>,
        prune: bool,
        cancel_rx: watch::Receiver<bool>,
    ) -> Result<(usize, usize, String)> {
        let mut by_repo: Vec<(String, Vec<RepositoryTarget>)> = Vec::new();
        for t in targets {
            if let Some((_, list)) = by_repo.iter_mut().find(|(rid, _)| rid == &t.repository_id) {
                list.push(t);
            } else {
                by_repo.push((t.repository_id.clone(), vec![t]));
            }
        }
        let total = by_repo.len().max(1);
        let sem = Arc::new(Semaphore::new(BATCH_COMMAND_CONCURRENCY));
        let done_n = Arc::new(AtomicUsize::new(0));
        let succ_n = Arc::new(AtomicUsize::new(0));
        let fail_n = Arc::new(AtomicUsize::new(0));
        let cancelled = Arc::new(AtomicBool::new(false));
        let remote_arc = Arc::new(remote);

        let mut handles = Vec::with_capacity(by_repo.len());
        for (repo_id, repo_targets) in by_repo {
            let rt = Arc::clone(self);
            let sem_c = Arc::clone(&sem);
            let rx = cancel_rx.clone();
            let rem = Arc::clone(&remote_arc);
            let op = op_id.to_string();
            let (done_c, succ_c, fail_c, cancel_c) = (
                Arc::clone(&done_n),
                Arc::clone(&succ_n),
                Arc::clone(&fail_n),
                Arc::clone(&cancelled),
            );
            handles.push(tokio::spawn(async move {
                let Ok(_permit) = sem_c.acquire_owned().await else {
                    return;
                };
                if *rx.borrow() {
                    cancel_c.store(true, Ordering::SeqCst);
                    return;
                }
                rt.yield_background_fetch(&repo_id);
                let _lock = rt.repo_mutex(&repo_id).lock_owned().await;
                if let Some(anchor) = repo_targets
                    .first()
                    .and_then(|t| rt.worktree_path(&t.worktree_id))
                {
                    match rt
                        .git
                        .fetch(&anchor, rem.as_deref(), prune, Some(rx.clone()))
                        .await
                    {
                        Ok(()) => {
                            succ_c.fetch_add(repo_targets.len(), Ordering::SeqCst);
                        }
                        Err(GitNestError::Cancelled) => {
                            cancel_c.store(true, Ordering::SeqCst);
                            return;
                        }
                        Err(_) => {
                            fail_c.fetch_add(repo_targets.len(), Ordering::SeqCst);
                        }
                    }
                    for wt_target in &repo_targets {
                        let _ = rt.refresh_single_target(wt_target).await;
                    }
                }
                let finished = done_c.fetch_add(1, Ordering::SeqCst) + 1;
                let pct = ((finished * 100) / total) as u8;
                rt.update_operation_progress(
                    &op,
                    pct,
                    succ_c.load(Ordering::SeqCst),
                    fail_c.load(Ordering::SeqCst),
                );
            }));
        }
        for h in handles {
            let _ = h.await;
        }
        if cancelled.load(Ordering::SeqCst) {
            return Err(GitNestError::Cancelled);
        }
        let succ = succ_n.load(Ordering::SeqCst);
        let fail = fail_n.load(Ordering::SeqCst);
        Ok((succ, fail, format!("并发 Fetch 完成: {succ} 成功, {fail} 失败")))
    }

    async fn run_batch_targets_concurrent<F, Fut>(
        self: &Arc<Self>,
        op_id: &str,
        targets: Vec<RepositoryTarget>,
        cancel_rx: watch::Receiver<bool>,
        summary_prefix: &str,
        worker: F,
    ) -> Result<(usize, usize, String)>
    where
        F: Fn(Arc<Self>, RepositoryTarget, watch::Receiver<bool>) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = Result<bool>> + Send + 'static,
    {
        let total = targets.len().max(1);
        let sem = Arc::new(Semaphore::new(BATCH_COMMAND_CONCURRENCY));
        let worker = Arc::new(worker);
        let done_n = Arc::new(AtomicUsize::new(0));
        let succ_n = Arc::new(AtomicUsize::new(0));
        let fail_n = Arc::new(AtomicUsize::new(0));
        let cancelled = Arc::new(AtomicBool::new(false));

        let mut handles = Vec::with_capacity(targets.len());
        for t in targets {
            let rt = Arc::clone(self);
            let sem_c = Arc::clone(&sem);
            let w = Arc::clone(&worker);
            let rx = cancel_rx.clone();
            let op = op_id.to_string();
            let (done_c, succ_c, fail_c, cancel_c) = (
                Arc::clone(&done_n),
                Arc::clone(&succ_n),
                Arc::clone(&fail_n),
                Arc::clone(&cancelled),
            );
            handles.push(tokio::spawn(async move {
                let Ok(_permit) = sem_c.acquire_owned().await else {
                    return;
                };
                if *rx.borrow() {
                    cancel_c.store(true, Ordering::SeqCst);
                    return;
                }
                rt.yield_background_fetch(&t.repository_id);
                let _lock = rt.repo_mutex(&t.repository_id).lock_owned().await;
                match w(Arc::clone(&rt), t, rx).await {
                    Ok(true) => {
                        succ_c.fetch_add(1, Ordering::SeqCst);
                    }
                    Ok(false) => {}
                    Err(GitNestError::Cancelled) => {
                        cancel_c.store(true, Ordering::SeqCst);
                        return;
                    }
                    Err(_) => {
                        fail_c.fetch_add(1, Ordering::SeqCst);
                    }
                }
                let finished = done_c.fetch_add(1, Ordering::SeqCst) + 1;
                let pct = ((finished * 100) / total) as u8;
                rt.update_operation_progress(
                    &op,
                    pct,
                    succ_c.load(Ordering::SeqCst),
                    fail_c.load(Ordering::SeqCst),
                );
            }));
        }
        for h in handles {
            let _ = h.await;
        }
        if cancelled.load(Ordering::SeqCst) {
            return Err(GitNestError::Cancelled);
        }
        let succ = succ_n.load(Ordering::SeqCst);
        let fail = fail_n.load(Ordering::SeqCst);
        Ok((succ, fail, format!("{summary_prefix}: {succ} 成功, {fail} 失败")))
    }

    async fn dispatch_single_command(
        self: &Arc<Self>,
        cmd: GitNestCommand,
    ) -> Result<(usize, usize, String)> {
        match cmd {
            GitNestCommand::SwitchBranch { .. }
            | GitNestCommand::CreateBranch { .. }
            | GitNestCommand::RenameBranch { .. }
            | GitNestCommand::DeleteBranch { .. }
            | GitNestCommand::DeleteRemoteBranch { .. }
            | GitNestCommand::SetBranchUpstream { .. }
            | GitNestCommand::CheckoutDetached { .. }
            | GitNestCommand::ResetBranch { .. }
            | GitNestCommand::MergeRef { .. }
            | GitNestCommand::RebaseOnto { .. }
            | GitNestCommand::CherryPickCommit { .. }
            | GitNestCommand::RevertCommit { .. }
            | GitNestCommand::AmendLastCommit { .. }
            | GitNestCommand::SoftUndoLastCommit { .. }
            | GitNestCommand::WorkflowStep { .. } => self.dispatch_branch_and_commit_command(cmd).await,
            GitNestCommand::CreateWorktree { .. }
            | GitNestCommand::LockWorktree { .. }
            | GitNestCommand::UnlockWorktree { .. }
            | GitNestCommand::MoveWorktree { .. }
            | GitNestCommand::RemoveWorktree { .. }
            | GitNestCommand::BatchRemoveWorktrees { .. }
            | GitNestCommand::RepairWorktrees { .. }
            | GitNestCommand::BatchPruneWorktrees { .. } => self.dispatch_worktree_command(cmd).await,
            other => self.dispatch_misc_command(other).await,
        }
    }

    async fn dispatch_branch_and_commit_command(
        self: &Arc<Self>,
        cmd: GitNestCommand,
    ) -> Result<(usize, usize, String)> {
        match cmd {
            GitNestCommand::SwitchBranch { target, branch } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git.switch_branch(&path, &branch).await?;
                self.refresh_single_target(&target).await?;
                Ok((1, 0, format!("已切换至分支 {branch}")))
            }
            GitNestCommand::CreateBranch {
                target,
                branch,
                start_point,
                checkout,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git
                    .create_branch(&path, &branch, start_point.as_deref(), checkout)
                    .await?;
                self.refresh_single_target(&target).await?;
                Ok((1, 0, format!("已创建分支 {branch}")))
            }
            GitNestCommand::RenameBranch {
                target,
                old_name,
                new_name,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git.rename_branch(&path, &old_name, &new_name).await?;
                self.refresh_single_target(&target).await?;
                Ok((1, 0, format!("已将分支 {old_name} 重命名为 {new_name}")))
            }
            GitNestCommand::DeleteBranch {
                target,
                branch,
                force,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git.delete_branch(&path, &branch, force).await?;
                self.refresh_single_target(&target).await?;
                Ok((1, 0, format!("已删除分支 {branch}")))
            }
            GitNestCommand::DeleteRemoteBranch {
                target,
                remote,
                branch,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git
                    .delete_remote_branch(&path, &remote, &branch)
                    .await?;
                self.refresh_single_target(&target).await?;
                Ok((1, 0, format!("已删除远程分支 {remote}/{branch}")))
            }
            GitNestCommand::SetBranchUpstream {
                target,
                branch,
                upstream,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git
                    .set_branch_upstream(&path, &branch, &upstream)
                    .await?;
                self.refresh_single_target(&target).await?;
                Ok((1, 0, format!("已将 {branch} 上游设为 {upstream}")))
            }
            GitNestCommand::CheckoutDetached {
                target,
                commit_hash,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git.checkout_detached(&path, &commit_hash).await?;
                self.refresh_single_target(&target).await?;
                let short: String = commit_hash.chars().take(7).collect();
                Ok((1, 0, format!("已检出游离提交 {short}")))
            }
            GitNestCommand::ResetBranch {
                target,
                commit_hash,
                mode,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git.reset_branch(&path, &commit_hash, mode).await?;
                self.refresh_single_target(&target).await?;
                let short: String = commit_hash.chars().take(7).collect();
                Ok((1, 0, format!("已重置分支至 {short} ({})", mode.flag())))
            }
            GitNestCommand::MergeRef { target, target_ref } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                let res = self.git.merge_ref(&path, &target_ref).await;
                let _ = self.refresh_single_target(&target).await;
                res?;
                Ok((1, 0, format!("已合并 {target_ref} 到当前分支")))
            }
            GitNestCommand::RebaseOnto { target, target_ref } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                let res = self.git.rebase_onto(&path, &target_ref).await;
                let _ = self.refresh_single_target(&target).await;
                res?;
                Ok((1, 0, format!("已变基当前分支至 {target_ref}")))
            }
            GitNestCommand::CherryPickCommit {
                target,
                commit_hash,
                no_commit,
                mainline,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                let res = self
                    .git
                    .cherry_pick(&path, &commit_hash, no_commit, mainline)
                    .await;
                let _ = self.refresh_single_target(&target).await;
                res?;
                let short: String = commit_hash.chars().take(7).collect();
                Ok((1, 0, format!("已挑选提交 {short}")))
            }
            GitNestCommand::RevertCommit {
                target,
                commit_hash,
                no_commit,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                let res = self.git.revert_commit(&path, &commit_hash, no_commit).await;
                let _ = self.refresh_single_target(&target).await;
                res?;
                let short: String = commit_hash.chars().take(7).collect();
                Ok((1, 0, format!("已反向撤销提交 {short}")))
            }
            GitNestCommand::AmendLastCommit {
                target,
                new_message,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git.amend_last_commit(&path, &new_message).await?;
                self.refresh_single_target(&target).await?;
                Ok((1, 0, "已改写最近一次提交".into()))
            }
            GitNestCommand::SoftUndoLastCommit { target } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                self.git.soft_undo_last_commit(&path).await?;
                self.refresh_single_target(&target).await?;
                Ok((1, 0, "已撤销最近一次提交，变更保留在暂存区".into()))
            }
            GitNestCommand::WorkflowStep {
                target,
                action,
                message,
            } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let path = self.require_worktree_path(&target.worktree_id)?;
                let wf_kind = {
                    let guard = self.read_state();
                    guard
                        .snapshots
                        .get(&target.key())
                        .map(|s| s.workflow.kind)
                        .unwrap_or_default()
                };
                let res = self
                    .git
                    .workflow_step(&path, wf_kind, action, message.as_deref())
                    .await;
                let _ = self.refresh_single_target(&target).await;
                res?;
                Ok((1, 0, "工作流步骤执行成功".into()))
            }
            _ => Ok((0, 0, "无需执行".into())),
        }
    }

    async fn dispatch_worktree_command(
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
                Ok((1, 0, "已锁定 Worktree".into()))
            }
            GitNestCommand::UnlockWorktree { target } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let anchor = self.require_repo_primary_path(&target.repository_id)?;
                let wt_path = self.require_worktree_path(&target.worktree_id)?;
                self.git.unlock_worktree(&anchor, &wt_path).await?;
                self.rescan_current_workspace().await?;
                Ok((1, 0, "已解锁 Worktree".into()))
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
            GitNestCommand::RemoveWorktree { target, force } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let anchor = self.require_repo_primary_path(&target.repository_id)?;
                let wt_path = self.require_worktree_path(&target.worktree_id)?;
                self.git.remove_worktree(&anchor, &wt_path, force).await?;
                self.rescan_current_workspace().await?;
                Ok((1, 0, "已移除关联 Worktree".into()))
            }
            GitNestCommand::BatchRemoveWorktrees { targets, force } => {
                let mut succ = 0usize;
                let mut fail = 0usize;
                for wt_target in &targets {
                    self.yield_background_fetch(&wt_target.repository_id);
                    let _lock = self.repo_mutex(&wt_target.repository_id).lock_owned().await;
                    let res = async {
                        let anchor = self.require_repo_primary_path(&wt_target.repository_id)?;
                        let wt_path = self.require_worktree_path(&wt_target.worktree_id)?;
                        self.git.remove_worktree(&anchor, &wt_path, force).await
                    }
                    .await;
                    if res.is_ok() {
                        succ += 1;
                    } else {
                        fail += 1;
                    }
                }
                self.rescan_current_workspace().await?;
                Ok((succ, fail, format!("批量移除 Worktree: {succ} 成功, {fail} 失败")))
            }
            GitNestCommand::RepairWorktrees { target } => {
                self.yield_background_fetch(&target.repository_id);
                let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
                let anchor = self.require_repo_primary_path(&target.repository_id)?;
                self.git.repair_worktrees(&anchor).await?;
                self.rescan_current_workspace().await?;
                Ok((1, 0, "已修复 Worktree 登记".into()))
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
                Ok((count, 0, format!("已清理 {count} 个仓库的失效 Worktree 登记")))
            }
            _ => Ok((0, 0, "无需执行".into())),
        }
    }

    async fn dispatch_misc_command(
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
                Ok((1, 0, format!("已向 {} 追加规则 {rule}", target_file.label())))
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

    // --- 高频单工作树直接查询与轻量暂存操作 ---

    pub async fn stage_files(&self, target: &RepositoryTarget, paths: &[String]) -> Result<()> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        self.git.stage_paths(&path, paths).await?;
        self.refresh_single_target(target).await
    }

    pub async fn stage_all(&self, target: &RepositoryTarget) -> Result<()> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        self.git.stage_all(&path).await?;
        self.refresh_single_target(target).await
    }

    pub async fn unstage_files(&self, target: &RepositoryTarget, paths: &[String]) -> Result<()> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        self.git.unstage_paths(&path, paths).await?;
        self.refresh_single_target(target).await
    }

    pub async fn unstage_all(&self, target: &RepositoryTarget) -> Result<()> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        self.git.unstage_all(&path).await?;
        self.refresh_single_target(target).await
    }

    pub async fn discard_files(
        &self,
        target: &RepositoryTarget,
        tracked: &[String],
        untracked: &[String],
    ) -> Result<()> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        self.git.discard_paths(&path, tracked, untracked).await?;
        self.refresh_single_target(target).await
    }

    pub async fn commit_staged(
        &self,
        target: &RepositoryTarget,
        subject: &str,
        body: Option<&str>,
    ) -> Result<String> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        let short_sha = self.git.create_commit(&path, subject, body).await?;
        self.refresh_single_target(target).await?;
        Ok(short_sha)
    }

    pub async fn resolve_conflict_file(
        &self,
        target: &RepositoryTarget,
        relative_path: &str,
        resolved_content: &str,
    ) -> Result<()> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        self.git
            .write_resolved_conflict_and_stage(&path, relative_path, resolved_content)
            .await?;
        self.refresh_single_target(target).await
    }

    pub async fn stash_push(
        &self,
        target: &RepositoryTarget,
        message: Option<&str>,
        include_untracked: bool,
        single_path: Option<&str>,
    ) -> Result<()> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        self.git
            .stash_push(&path, message, include_untracked, single_path)
            .await?;
        self.refresh_single_target(target).await
    }

    pub async fn stash_mutate(
        &self,
        target: &RepositoryTarget,
        stash_ref: &str,
        action: StashAction,
    ) -> Result<()> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        let _lock = self.repo_mutex(&target.repository_id).lock_owned().await;
        self.git.stash_mutate(&path, stash_ref, action).await?;
        self.refresh_single_target(target).await
    }

    pub async fn load_diff_patch(
        &self,
        target: &RepositoryTarget,
        relative_path: Option<&str>,
        staged: bool,
        untracked: bool,
        context_lines: usize,
    ) -> Result<String> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git
            .read_working_diff_patch(&path, relative_path, staged, untracked, context_lines)
            .await
    }

    pub async fn load_conflict_source(
        &self,
        target: &RepositoryTarget,
        relative_path: &str,
    ) -> Result<String> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git.read_conflicted_file(&path, relative_path).await
    }

    pub async fn load_history(
        &self,
        target: &RepositoryTarget,
        limit: usize,
        skip: usize,
        branch_scope: Option<&str>,
        keyword: Option<&str>,
        author: Option<&str>,
        file_path: Option<&str>,
    ) -> Result<Vec<CommitGraphRow>> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git
            .read_commit_history(&path, limit, skip, branch_scope, keyword, author, file_path, None)
            .await
    }

    pub async fn load_commit_detail(
        &self,
        target: &RepositoryTarget,
        commit_hash: &str,
    ) -> Result<(CommitDetail, String)> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        let detail = self.git.read_commit_detail(&path, commit_hash).await?;
        let patch = self.git.read_commit_patch(&path, commit_hash, None, 3).await?;
        Ok((detail, patch))
    }

    pub async fn load_commit_file_patch(
        &self,
        target: &RepositoryTarget,
        commit_hash: &str,
        relative_path: &str,
        context_lines: usize,
    ) -> Result<String> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git
            .read_commit_patch(&path, commit_hash, Some(relative_path), context_lines)
            .await
    }

    pub async fn load_workflow_message(&self, target: &RepositoryTarget) -> Result<Option<String>> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git.read_workflow_message(&path).await
    }

    pub async fn load_remotes_and_tags(
        &self,
        target: &RepositoryTarget,
    ) -> Result<(Vec<gitnest_core::ManagedRemote>, Vec<gitnest_core::ManagedTag>)> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        let remotes = self.git.read_remotes(&path).await?;
        let tags = self.git.read_tags(&path).await?;
        Ok((remotes, tags))
    }

    pub async fn resolve_origin_commit_url(
        &self,
        target: &RepositoryTarget,
        commit_hash: &str,
    ) -> Result<Option<String>> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        let remotes = self.git.read_remotes(&path).await?;
        let origin = remotes
            .iter()
            .find(|r| r.name == "origin")
            .or_else(|| remotes.first());
        Ok(origin.and_then(|r| gitnest_git::resolve_remote_commit_url(&r.fetch_url, commit_hash)))
    }

    pub async fn load_stash_patch(
        &self,
        target: &RepositoryTarget,
        stash_ref: &str,
    ) -> Result<String> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git.read_stash_patch(&path, stash_ref).await
    }

    pub async fn test_ai_connection(
        &self,
        api_url: &str,
        model: &str,
        api_key_override: Option<&str>,
    ) -> Result<String> {
        let (mut cfg, stored_key) = {
            let guard = self.read_state();
            (
                guard.settings.ai.clone(),
                self.storage.read_ai_api_key(&guard.settings).unwrap_or_default(),
            )
        };
        cfg.api_url = api_url.to_string();
        cfg.model = model.to_string();
        let key = api_key_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(stored_key.as_str());
        self.ai.test_connection(&cfg, key).await
    }

    pub async fn load_file_history(
        &self,
        target: &RepositoryTarget,
        relative_path: &str,
    ) -> Result<Vec<FileHistoryEntry>> {
        let path = self.require_worktree_path(&target.worktree_id)?;
        self.git.read_file_history(&path, relative_path, 80).await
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

    pub async fn generate_ai_commit_draft(&self, target: &RepositoryTarget) -> Result<String> {
        let (ai_cfg, api_key) = {
            let guard = self.read_state();
            let cfg = guard.settings.ai.clone();
            let key = self.storage.read_ai_api_key(&guard.settings).unwrap_or_default();
            (cfg, key)
        };
        let path = self.require_worktree_path(&target.worktree_id)?;
        let mut patch = self
            .git
            .read_working_diff_patch(&path, None, true, false, 3)
            .await?;
        if patch.trim().is_empty() {
            patch = self
                .git
                .read_working_diff_patch(&path, None, false, false, 3)
                .await?;
        }
        self.ai.generate_draft(&ai_cfg, &api_key, &patch).await
    }

    pub fn update_settings(&self, mut settings: AppSettings, new_ai_key: Option<&str>) -> Result<()> {
        if let Some(reason) = self.read_state().settings_write_blocked.clone() {
            return Err(GitNestError::Storage(reason));
        }
        settings.normalize();
        settings.updated_at = Utc::now().to_rfc3339();
        if let Some(key) = new_ai_key {
            self.storage.save_ai_api_key(key, &mut settings)?;
        } else {
            self.storage.save_settings(&settings)?;
        }
        {
            let mut guard = self.write_state();
            guard.settings = settings;
        }
        self.bump_revision();
        Ok(())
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
                self.finish_operation(&op_id, OperationState::Succeeded, 1, 0, "克隆成功并加入当前 Workspace");
                let _ = self.add_directory_to_workspace(destination).await?;
                Ok(())
            }
            Err(err) => {
                self.finish_operation(&op_id, OperationState::Failed, 0, 1, err.to_string());
                Err(err)
            }
        }
    }

    pub async fn init_and_add_to_workspace(
        self: &Arc<Self>,
        destination: PathBuf,
    ) -> Result<()> {
        self.git.init_repository(&destination).await?;
        let _ = self.add_directory_to_workspace(destination).await?;
        Ok(())
    }

    // --- 内部辅助 ---

    fn worktree_path(&self, worktree_id: &str) -> Option<PathBuf> {
        let guard = self.read_state();
        guard
            .workspace
            .find_worktree(worktree_id)
            .map(|w| PathBuf::from(&w.path))
    }

    fn require_worktree_path(&self, worktree_id: &str) -> Result<PathBuf> {
        self.worktree_path(worktree_id)
            .ok_or_else(|| GitNestError::Workspace(format!("找不到工作目录: {worktree_id}")))
    }

    fn require_repo_primary_path(&self, repository_id: &str) -> Result<PathBuf> {
        let guard = self.read_state();
        guard
            .workspace
            .worktrees
            .iter()
            .find(|w| w.repository_id == repository_id && !w.is_bare)
            .map(|w| PathBuf::from(&w.path))
            .ok_or_else(|| GitNestError::Workspace(format!("找不到仓库工作目录: {repository_id}")))
    }

    fn target_push_meta(
        &self,
        target: &RepositoryTarget,
    ) -> (Option<PathBuf>, Option<String>, bool) {
        let guard = self.read_state();
        let path = guard
            .workspace
            .find_worktree(&target.worktree_id)
            .map(|w| PathBuf::from(&w.path));
        let snap = guard.snapshots.get(&target.key());
        let branch = snap.and_then(|s| s.branch.clone());
        let needs_upstream = snap.is_some_and(|s| s.upstream.is_none());
        (path, branch, needs_upstream)
    }

    fn record_operation_start(
        &self,
        kind: &str,
        scope: &str,
        background: bool,
        target_ids: Vec<String>,
        message: String,
    ) -> String {
        let id = format!("op_{}", &Uuid::new_v4().simple().to_string()[..12]);
        if background {
            return id;
        }
        let op = WorkspaceOperation {
            id: id.clone(),
            kind: kind.to_string(),
            scope: scope.to_string(),
            background,
            target_ids,
            state: OperationState::Running,
            progress: 5,
            succeeded: 0,
            failed: 0,
            message,
            started_at: Some(Utc::now().to_rfc3339()),
            finished_at: None,
        };
        let (ws_id, ops_clone) = {
            let mut guard = self.write_state();
            guard.operations.insert(0, op);
            guard.operations.truncate(80);
            (guard.workspace.id.clone(), guard.operations.clone())
        };
        let _ = self.storage.save_operations(&ws_id, &ops_clone);
        self.bump_revision();
        id
    }

    fn update_operation_progress(&self, op_id: &str, progress: u8, succ: usize, fail: usize) {
        {
            let mut guard = self.write_state();
            if let Some(op) = guard.operations.iter_mut().find(|o| o.id == op_id) {
                op.progress = progress.clamp(5, 99);
                op.succeeded = succ;
                op.failed = fail;
            }
        }
        self.bump_revision();
    }

    fn finish_operation(
        &self,
        op_id: &str,
        state: OperationState,
        succ: usize,
        fail: usize,
        message: impl Into<String>,
    ) {
        let (ws_id, ops_clone) = {
            let mut guard = self.write_state();
            if let Some(op) = guard.operations.iter_mut().find(|o| o.id == op_id) {
                op.state = state;
                op.progress = 100;
                op.succeeded = succ;
                op.failed = fail;
                op.message = message.into();
                op.finished_at = Some(Utc::now().to_rfc3339());
            }
            (guard.workspace.id.clone(), guard.operations.clone())
        };
        let _ = self.storage.save_operations(&ws_id, &ops_clone);
        self.bump_revision();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitnest_storage::DataRegistry;

    #[test]
    fn yield_background_fetch_signals_cancel_channel() {
        let root = std::env::temp_dir().join(format!("gitnest-rt-test-{}", Uuid::new_v4()));
        let reg = DataRegistry::from_root(root.clone()).expect("temp reg");
        let storage = GitNestStorage::from_registry(reg);
        let rt = WorkspaceRuntime::bootstrap_with_storage(storage).expect("bootstrap");

        let (tx, rx) = watch::channel(false);
        rt.bg_fetch_cancellations
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert("repo_bg".into(), tx);
        assert!(!*rx.borrow());
        rt.yield_background_fetch("repo_bg");
        assert!(*rx.borrow());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn blocks_settings_overwrite_when_disk_settings_are_corrupted() {
        let root = std::env::temp_dir().join(format!("gitnest-rt-cfg-{}", Uuid::new_v4()));
        let reg = DataRegistry::from_root(root.clone()).expect("temp reg");
        std::fs::create_dir_all(reg.app_settings.parent().expect("p")).expect("mkdir");
        std::fs::write(&reg.app_settings, "{ broken").expect("write");

        let storage = GitNestStorage::from_registry(reg.clone());
        let rt = WorkspaceRuntime::bootstrap_with_storage(storage).expect("bootstrap");
        assert!(rt.snapshot().settings_write_blocked.is_some());
        assert!(rt.update_settings(AppSettings::default(), None).is_err());
        assert_eq!(
            std::fs::read_to_string(&reg.app_settings).expect("read"),
            "{ broken"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// 快速探测本机 Git 版本号（Windows 下使用 CREATE_NO_WINDOW 避免闪现控制台窗口）
pub fn probe_git_version_fast() -> Option<String> {
    let mut cmd = std::process::Command::new("git");
    cmd.arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    let trimmed = raw.trim();
    let version = trimmed
        .strip_prefix("git version ")
        .unwrap_or(trimmed)
        .trim();
    (!version.is_empty()).then(|| version.to_string())
}
