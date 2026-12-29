use crate::external::normalize_windows_display_path;
use chrono::Utc;
use gitnest_core::{MonitorMode, MonitorStatus, Workspace};
use gitnest_git::resolve_git_dir;
use notify_debouncer_mini::notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{DebounceEventResult, DebouncedEventBatch, Debouncer, new_debouncer};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MAX_WATCHED_ROOTS: usize = 256;
const WATCHER_DEBOUNCE_MS: u64 = 250;

pub struct WorkspaceWatcherManager {
    active_debouncer: Mutex<Option<Debouncer<RecommendedWatcher>>>,
    status: Arc<Mutex<MonitorStatus>>,
}

impl Default for WorkspaceWatcherManager {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkspaceWatcherManager {
    pub fn new() -> Self {
        Self {
            active_debouncer: Mutex::new(None),
            status: Arc::new(Mutex::new(MonitorStatus {
                mode: MonitorMode::Inactive,
                watched_targets: 0,
                message: "等待加载 Workspace".into(),
                last_event_at: None,
            })),
        }
    }

    pub fn status(&self) -> MonitorStatus {
        self.status.lock().map(|g| g.clone()).unwrap_or_default()
    }

    /// 1:1 对齐旧版 `createWatchRegistrations`：
    /// 仅针对当前 Workspace 激活的去重 Worktree 目标及其关联 `gitDir` / `commonDir` 建立递归监听，并自动折叠已被祖先目录覆盖的子目录句柄
    pub fn reconfigure<F>(&self, workspace: &Workspace, on_change: F)
    where
        F: Fn(Option<Vec<PathBuf>>) + Send + Sync + 'static,
    {
        if let Ok(mut slot) = self.active_debouncer.lock() {
            *slot = None;
        }

        let (active_targets, watch_roots) = collect_recursive_watch_roots(workspace);
        if active_targets == 0 {
            self.set_status(MonitorMode::Inactive, 0, "当前 Workspace 暂无仓库");
            return;
        }

        if watch_roots.len() > MAX_WATCHED_ROOTS {
            self.set_status(
                MonitorMode::Polling,
                active_targets,
                format!(
                    "监听根目录数 ({}) 超过句柄保护阈值 ({MAX_WATCHED_ROOTS})，已自动切换为智能轮询",
                    watch_roots.len()
                ),
            );
            return;
        }

        let status_ref = Arc::clone(&self.status);
        let cb = Arc::new(on_change);
        let debouncer_res = new_debouncer(
            Duration::from_millis(WATCHER_DEBOUNCE_MS),
            move |res: DebounceEventResult| match res {
                Ok(DebouncedEventBatch::Events(events)) => {
                    let mut relevant_paths = Vec::new();
                    let mut seen = HashSet::new();
                    for ev in events {
                        if !is_transient_watcher_noise(&ev.path) && seen.insert(ev.path.clone()) {
                            relevant_paths.push(ev.path);
                        }
                    }
                    if !relevant_paths.is_empty() {
                        if let Ok(mut st) = status_ref.lock() {
                            st.last_event_at = Some(Utc::now().to_rfc3339());
                        }
                        cb(Some(relevant_paths));
                    }
                }
                Ok(DebouncedEventBatch::Rescan) => {
                    if let Ok(mut st) = status_ref.lock() {
                        st.last_event_at = Some(Utc::now().to_rfc3339());
                    }
                    cb(None);
                }
                Ok(_) => {}
                Err(_) => {}
            },
        );

        let Ok(mut debouncer) = debouncer_res else {
            self.set_status(
                MonitorMode::Polling,
                0,
                "系统文件监听器初始化失败，已降级为定时轮询",
            );
            return;
        };

        let mut watched_roots = 0usize;
        for root in &watch_roots {
            if debouncer
                .watcher()
                .watch(root, RecursiveMode::Recursive)
                .is_ok()
            {
                watched_roots += 1;
            }
        }

        if watched_roots == 0 {
            self.set_status(
                MonitorMode::Polling,
                0,
                "未能建立目录监听句柄，已自动启用后台轮询",
            );
            return;
        }

        if let Ok(mut slot) = self.active_debouncer.lock() {
            *slot = Some(debouncer);
        }
        self.set_status(
            MonitorMode::Watching,
            active_targets,
            format!("实时监听 {active_targets} 个工作目录（{watched_roots} 个递归根句柄）"),
        );
    }

    fn set_status(&self, mode: MonitorMode, watched_targets: usize, message: impl Into<String>) {
        if let Ok(mut guard) = self.status.lock() {
            guard.mode = mode;
            guard.watched_targets = watched_targets;
            guard.message = message.into();
        }
    }
}

pub(crate) fn collect_recursive_watch_roots(workspace: &Workspace) -> (usize, Vec<PathBuf>) {
    let mut seen_wt = HashSet::new();
    let mut active_wts = Vec::new();
    for target in workspace.targets() {
        if seen_wt.insert(target.worktree_id.clone())
            && let Some(wt) = workspace.find_worktree(&target.worktree_id)
            && !wt.is_bare
        {
            active_wts.push(wt);
        }
    }
    if active_wts.is_empty() && workspace.groups.is_empty() {
        for wt in &workspace.worktrees {
            if !wt.is_bare && seen_wt.insert(wt.id.clone()) {
                active_wts.push(wt);
            }
        }
    }

    let active_count = active_wts.len();
    let mut candidate_dirs: Vec<PathBuf> = Vec::new();
    for wt in active_wts {
        let wt_clean = normalize_windows_display_path(Path::new(&wt.path));
        if wt_clean.is_dir() {
            candidate_dirs.push(wt_clean.clone());
        }
        if let Some(gd_str) = &wt.git_dir {
            let gd = normalize_windows_display_path(Path::new(gd_str));
            if gd.is_dir() {
                candidate_dirs.push(gd);
            }
        } else if let Some(gd) = resolve_git_dir(&wt_clean) {
            let gd_clean = normalize_windows_display_path(&gd);
            if gd_clean.is_dir() {
                candidate_dirs.push(gd_clean);
            }
        }
        if let Some(repo) = workspace.find_repository(&wt.repository_id) {
            let cd = normalize_windows_display_path(Path::new(&repo.common_dir));
            if cd.is_dir() {
                candidate_dirs.push(cd);
            }
        }
    }

    candidate_dirs.sort_by_key(|p| p.to_string_lossy().len());
    let mut deduped_roots: Vec<PathBuf> = Vec::new();
    for cand in candidate_dirs {
        if !deduped_roots
            .iter()
            .any(|anc| is_same_or_descendant_dir(anc, &cand))
        {
            deduped_roots.push(cand);
        }
    }
    (active_count, deduped_roots)
}

pub(crate) fn is_same_or_descendant_dir(ancestor: &Path, candidate: &Path) -> bool {
    let anc = normalize_compare_dir_key(ancestor);
    let cand = normalize_compare_dir_key(candidate);
    if anc.is_empty() || cand.is_empty() {
        return false;
    }
    if anc == cand {
        return true;
    }
    cand.starts_with(&anc) && cand.as_bytes().get(anc.len()) == Some(&b'/')
}

pub(crate) fn normalize_compare_dir_key(path: &Path) -> String {
    let clean = normalize_windows_display_path(path);
    clean
        .to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

fn is_transient_watcher_noise(path: &Path) -> bool {
    if path.extension().is_some_and(|ext| {
        let e = ext.to_string_lossy();
        e.eq_ignore_ascii_case("lock")
            || e.eq_ignore_ascii_case("tmp")
            || e.eq_ignore_ascii_case("swp")
            || e.eq_ignore_ascii_case("swo")
    }) {
        return true;
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    name.starts_with("tmp_obj_")
        || name.starts_with("tmp_pack_")
        || name.ends_with('~')
        || name == "4913"
        || name.eq_ignore_ascii_case(".DS_Store")
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitnest_core::{RepositoryGroup, RepositoryTarget, WorkspaceRepository, WorkspaceWorktree};
    use std::sync::mpsc;

    #[test]
    fn filters_transient_git_lock_and_tmp_pack_events() {
        assert!(is_transient_watcher_noise(Path::new(
            "E:/repo/.git/index.lock"
        )));
        assert!(is_transient_watcher_noise(Path::new(
            "E:/repo/.git/HEAD.lock"
        )));
        assert!(is_transient_watcher_noise(Path::new(
            "E:/repo/.git/objects/pack/tmp_pack_abc"
        )));
        assert!(is_transient_watcher_noise(Path::new(
            "E:/repo/.git/config.tmp"
        )));
        assert!(is_transient_watcher_noise(Path::new(
            "E:/repo/src/App.java.swp"
        )));
        assert!(!is_transient_watcher_noise(Path::new("E:/repo/.git/HEAD")));
        assert!(!is_transient_watcher_noise(Path::new("E:/repo/.git/index")));
        assert!(!is_transient_watcher_noise(Path::new(
            "E:/repo/src/main/java/App.java"
        )));
    }

    #[test]
    fn deduplicates_nested_git_dir_and_fires_on_deep_subdirectory_edit() {
        let tmp_root = std::env::temp_dir().join(format!(
            "gitnest_watcher_recursive_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp_root);
        let git_dir = tmp_root.join(".git");
        let deep_dir = tmp_root.join("src").join("main").join("java").join("util");
        std::fs::create_dir_all(&git_dir).expect("create .git");
        std::fs::create_dir_all(&deep_dir).expect("create deep dir");
        std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").expect("write HEAD");
        let deep_file = deep_dir.join("ScAiEditAgentUtil.java");
        std::fs::write(&deep_file, "class ScAiEditAgentUtil {}\n").expect("write initial java");

        let mut ws = Workspace::empty("ws_watch", "WatchTest");
        ws.repositories.push(WorkspaceRepository {
            id: "repo_1".into(),
            name: "ScCutSvr".into(),
            common_dir: git_dir.to_string_lossy().into_owned(),
            canonical_common_dir: normalize_compare_dir_key(&git_dir),
            primary_worktree_id: Some("wt_1".into()),
            worktree_ids: vec!["wt_1".into(), "wt_external_unused".into()],
        });
        ws.worktrees.push(WorkspaceWorktree {
            id: "wt_1".into(),
            repository_id: "repo_1".into(),
            name: "ScCutSvr".into(),
            path: tmp_root.to_string_lossy().into_owned(),
            canonical_path: normalize_compare_dir_key(&tmp_root),
            git_dir: Some(git_dir.to_string_lossy().into_owned()),
            head: "abc".into(),
            branch: Some("main".into()),
            is_primary: true,
            is_bare: false,
            is_detached: false,
            is_locked: false,
            lock_reason: None,
            is_prunable: false,
            prune_reason: None,
        });
        ws.groups.push(RepositoryGroup {
            id: "grp_1".into(),
            name: "Root".into(),
            targets: vec![RepositoryTarget::new("repo_1", "wt_1")],
            collapsed: false,
        });

        let (active_count, roots) = collect_recursive_watch_roots(&ws);
        assert_eq!(active_count, 1);
        assert_eq!(roots.len(), 1);

        let (tx, rx) = mpsc::channel();
        let mgr = WorkspaceWatcherManager::new();
        mgr.reconfigure(&ws, move |paths| {
            let _ = tx.send(paths);
        });
        assert_eq!(mgr.status().mode, MonitorMode::Watching);

        std::thread::sleep(Duration::from_millis(80));
        std::fs::write(&deep_file, "class ScAiEditAgentUtil { int updated = 1; }\n")
            .expect("modify deep file");

        let evt = rx
            .recv_timeout(Duration::from_secs(4))
            .expect("watcher should emit event for deep subdirectory file modification");
        assert!(evt.is_some());

        drop(mgr);
        let _ = std::fs::remove_dir_all(&tmp_root);
    }
}
