use crate::external::AiCommitService;
use crate::preflight::PreflightEngine;
use crate::scanner::WorkspaceScanner;
use crate::service_auto_fetch::{AutoFetchCoordinator, probe_git_version_fast};
use crate::service_branches::RepoManagementCoordinator;
use crate::service_worktrees::WorktreeCommandCoordinator;
use crate::watcher::WorkspaceWatcherManager;
use gitnest_core::{
    AppSettings, GitNestError, MonitorMode, MonitorStatus, RepositoryStatusSnapshot,
    RepositoryTarget, Result, Workspace, WorkspaceCatalog, WorkspaceOperation,
};
use gitnest_git::GitCliAdapter;
use gitnest_storage::GitNestStorage;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use tokio::sync::{Semaphore, watch};

pub(crate) const STATUS_REFRESH_CONCURRENCY: usize = 6;
pub(crate) const BATCH_COMMAND_CONCURRENCY: usize = 4;

#[derive(Debug, Clone)]
pub struct RuntimeSnapshot {
    pub catalog: WorkspaceCatalog,
    pub workspace: Workspace,
    pub snapshots: HashMap<String, RepositoryStatusSnapshot>,
    pub operations: Vec<WorkspaceOperation>,
    pub monitor: MonitorStatus,
    pub settings: AppSettings,
    pub settings_write_blocked: Option<String>,
    pub workspace_data_blocked: Option<String>,
    pub git_version: Option<String>,
    pub git_executable_path: Option<String>,
    pub git_error: Option<String>,
    pub cleanup_warning: Option<String>,
    pub revision: u64,
}

pub(crate) struct MutableState {
    pub(crate) catalog: WorkspaceCatalog,
    pub(crate) workspace: Workspace,
    pub(crate) snapshots: HashMap<String, RepositoryStatusSnapshot>,
    pub(crate) operations: Vec<WorkspaceOperation>,
    pub(crate) settings: AppSettings,
    pub(crate) settings_write_blocked: Option<String>,
    pub(crate) workspace_data_blocked: Option<String>,
    pub(crate) cleanup_warning: Option<String>,
}

/// GitNest 核心多仓库运行时（线程安全，供 GPUI 视图在后台线程池无阻塞调用）
pub struct WorkspaceRuntime {
    pub(crate) tokio_rt: tokio::runtime::Runtime,
    pub(crate) git: GitCliAdapter,
    pub(crate) storage: GitNestStorage,
    pub(crate) scanner: WorkspaceScanner,
    pub(crate) preflight: PreflightEngine,
    pub(crate) worktree_cmds: WorktreeCommandCoordinator,
    pub(crate) repo_mgmt: RepoManagementCoordinator,
    pub(crate) watcher: WorkspaceWatcherManager,
    pub(crate) ai: AiCommitService,
    pub(crate) git_version: Option<String>,
    pub(crate) git_executable_path: Option<String>,
    pub(crate) git_error: Option<String>,
    pub(crate) state: RwLock<MutableState>,
    pub(crate) refresh_limiter: Arc<Semaphore>,
    pub(crate) repo_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    pub(crate) active_cancellations: Mutex<HashMap<String, watch::Sender<bool>>>,
    pub(crate) bg_fetch_cancellations: Mutex<HashMap<String, watch::Sender<bool>>>,
    pub(crate) auto_fetch: AutoFetchCoordinator,
    pub(crate) watcher_queue: Mutex<crate::service_refresh::WatcherRefreshQueue>,
    pub(crate) blame_cache: Arc<Mutex<HashMap<String, gitnest_core::LineBlameInfo>>>,
    pub(crate) warmed_blame_files: Arc<Mutex<std::collections::HashSet<String>>>,
    pub(crate) blame_tx: watch::Sender<u64>,
    pub(crate) revision: AtomicU64,
    pub(crate) change_tx: watch::Sender<u64>,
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

        let (catalog, mut workspace, workspace_data_blocked) =
            match storage.load_or_init_workspaces() {
                Ok((cat, ws)) => (cat, ws, None),
                Err(err) => (
                    WorkspaceCatalog::default(),
                    Workspace::empty("blocked", "Workspace"),
                    Some(err.to_string()),
                ),
            };
        if workspace_data_blocked.is_none()
            && crate::scanner::sanitize_workspace_groups_to_roots(&mut workspace)
        {
            let _ = storage.save_workspace(&workspace);
        }
        let cached_snapshots = if workspace_data_blocked.is_none() {
            storage.load_snapshots(&workspace.id)
        } else {
            Vec::new()
        };
        let operations = if workspace_data_blocked.is_none() {
            crate::service_operations::normalize_recovered_operations(
                storage.load_operations(&workspace.id),
                &workspace,
            )
        } else {
            Vec::new()
        };
        let (settings, settings_write_blocked) = storage.load_settings_checked();

        let mut snapshots = HashMap::with_capacity(cached_snapshots.len());
        for snap in cached_snapshots {
            let key = format!("{}:{}", snap.repository_id, snap.worktree_id);
            snapshots.insert(key, snap);
        }

        let git = GitCliAdapter::default();
        let git_version = probe_git_version_fast();
        let git_executable_path = if git_version.is_some() {
            crate::service_settings::probe_git_executable_path()
        } else {
            None
        };
        let git_error = if git_version.is_none() {
            Some("未在系统 PATH 中检测到可用的 Git 可执行程序".to_string())
        } else {
            None
        };
        let scanner = WorkspaceScanner::new(git.clone());
        let (change_tx, _) = watch::channel(1u64);

        let runtime = Arc::new(Self {
            tokio_rt,
            git,
            storage,
            scanner,
            preflight: PreflightEngine::new(),
            worktree_cmds: WorktreeCommandCoordinator::new(),
            repo_mgmt: RepoManagementCoordinator::new(),
            watcher: WorkspaceWatcherManager::new(),
            ai: AiCommitService::new(),
            git_version,
            git_executable_path,
            git_error,
            state: RwLock::new(MutableState {
                catalog,
                workspace,
                snapshots,
                operations,
                settings,
                settings_write_blocked,
                workspace_data_blocked,
                cleanup_warning: None,
            }),
            refresh_limiter: Arc::new(Semaphore::new(STATUS_REFRESH_CONCURRENCY)),
            repo_locks: Mutex::new(HashMap::new()),
            active_cancellations: Mutex::new(HashMap::new()),
            bg_fetch_cancellations: Mutex::new(HashMap::new()),
            auto_fetch: AutoFetchCoordinator::new(),
            watcher_queue: Mutex::new(crate::service_refresh::WatcherRefreshQueue::default()),
            blame_cache: Arc::new(Mutex::new(HashMap::new())),
            warmed_blame_files: Arc::new(Mutex::new(std::collections::HashSet::new())),
            blame_tx: watch::channel(0).0,
            revision: AtomicU64::new(1),
            change_tx,
        });

        runtime.rebind_watchers();
        runtime.warm_default_target_blame_bg();
        runtime.start_polling_fallback_loop();
        runtime.start_auto_fetch_loop();
        runtime.trigger_background_fetch_if_startup();
        let needs_boot_rescan = {
            let guard = runtime.read_state();
            guard.workspace_data_blocked.is_none()
                && !guard.workspace.roots().is_empty()
                && guard.workspace.targets().is_empty()
        };
        if needs_boot_rescan {
            let rt_clone = Arc::clone(&runtime);
            runtime.tokio_rt.spawn(async move {
                let _ = rt_clone.rescan_current_workspace().await;
            });
        }
        Ok(runtime)
    }

    pub(crate) fn read_state(&self) -> std::sync::RwLockReadGuard<'_, MutableState> {
        self.state.read().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn write_state(&self) -> std::sync::RwLockWriteGuard<'_, MutableState> {
        self.state.write().unwrap_or_else(|e| e.into_inner())
    }

    pub fn subscribe_changes(&self) -> watch::Receiver<u64> {
        self.change_tx.subscribe()
    }

    /// 在内置 Tokio 反应器上异步监听变更，不阻塞 GPUI 后台线程池
    pub fn spawn_change_listener(&self, mut on_change: impl FnMut() -> bool + Send + 'static) {
        let mut rx = self.change_tx.subscribe();
        self.tokio_rt.spawn(async move {
            while rx.changed().await.is_ok() {
                let _ = *rx.borrow_and_update();
                if !on_change() {
                    break;
                }
            }
        });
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

    pub fn set_cleanup_warning(&self, warning: Option<String>) {
        self.write_state().cleanup_warning = warning;
        self.bump_revision();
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
            workspace_data_blocked: guard.workspace_data_blocked.clone(),
            git_version: self.git_version.clone(),
            git_executable_path: self.git_executable_path.clone(),
            git_error: self.git_error.clone(),
            cleanup_warning: guard.cleanup_warning.clone(),
            revision: self.revision.load(Ordering::Relaxed),
        }
    }

    pub(crate) fn bump_revision(&self) {
        let next = self.revision.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.change_tx.send(next);
    }

    pub(crate) fn rebind_watchers(self: &Arc<Self>) {
        let ws = {
            let guard = self.read_state();
            guard.workspace.clone()
        };
        let weak = Arc::downgrade(self);
        self.watcher.reconfigure(&ws, move |changed_paths| {
            if let Some(rt) = weak.upgrade() {
                rt.schedule_watcher_refresh(changed_paths);
            }
        });
        self.bump_revision();
    }

    pub(crate) fn repo_mutex(&self, repo_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut guard = self.repo_locks.lock().unwrap_or_else(|e| e.into_inner());
        Arc::clone(
            guard
                .entry(repo_id.to_string())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
        )
    }

    pub(crate) fn start_polling_fallback_loop(self: &Arc<Self>) {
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

    pub(crate) fn worktree_path(&self, worktree_id: &str) -> Option<PathBuf> {
        self.bind_active_operation_worktree(worktree_id);
        let guard = self.read_state();
        guard
            .workspace
            .find_worktree(worktree_id)
            .map(|w| PathBuf::from(&w.path))
    }

    pub(crate) fn require_worktree_path(&self, worktree_id: &str) -> Result<PathBuf> {
        self.worktree_path(worktree_id)
            .ok_or_else(|| GitNestError::Workspace(format!("找不到工作目录: {worktree_id}")))
    }

    pub(crate) fn require_repo_primary_path(&self, repository_id: &str) -> Result<PathBuf> {
        self.bind_active_operation_repository(repository_id);
        let guard = self.read_state();
        guard
            .workspace
            .worktrees
            .iter()
            .find(|w| w.repository_id == repository_id && !w.is_bare)
            .map(|w| PathBuf::from(&w.path))
            .ok_or_else(|| GitNestError::Workspace(format!("找不到仓库工作目录: {repository_id}")))
    }

    pub(crate) fn target_push_meta(
        &self,
        target: &RepositoryTarget,
    ) -> (Option<PathBuf>, Option<String>, bool) {
        self.bind_active_operation_worktree(&target.worktree_id);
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitnest_storage::DataRegistry;
    use uuid::Uuid;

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

    #[test]
    fn surfaces_workspace_data_blocked_when_catalog_is_corrupted_without_overwriting() {
        let root = std::env::temp_dir().join(format!("gitnest-rt-wscfg-{}", Uuid::new_v4()));
        let reg = DataRegistry::from_root(root.clone()).expect("temp reg");
        std::fs::create_dir_all(reg.workspace_catalog.parent().expect("p")).expect("mkdir");
        std::fs::write(&reg.workspace_catalog, "{ corrupted_catalog").expect("write");

        let storage = GitNestStorage::from_registry(reg.clone());
        let rt = WorkspaceRuntime::bootstrap_with_storage(storage).expect("bootstrap");
        assert!(rt.snapshot().workspace_data_blocked.is_some());
        assert_eq!(
            std::fs::read_to_string(&reg.workspace_catalog).expect("read"),
            "{ corrupted_catalog"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
