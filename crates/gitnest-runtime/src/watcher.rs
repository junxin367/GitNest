use chrono::Utc;
use gitnest_core::{MonitorMode, MonitorStatus, Workspace};
use gitnest_git::resolve_git_dir;
use notify_debouncer_mini::notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{DebounceEventResult, DebouncedEventBatch, Debouncer, new_debouncer};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MAX_WATCHED_TARGETS: usize = 32;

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
        self.status
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    /// 绑定当前 Workspace 下各 Worktree 的 `.git` 目录监听；若超出句柄阈值或网络盘失败则自动降级为 Polling
    pub fn reconfigure<F>(&self, workspace: &Workspace, on_change: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        if let Ok(mut slot) = self.active_debouncer.lock() {
            *slot = None;
        }

        if workspace.worktrees.is_empty() {
            self.set_status(MonitorMode::Inactive, 0, "当前 Workspace 暂无仓库");
            return;
        }

        if workspace.worktrees.len() > MAX_WATCHED_TARGETS {
            self.set_status(
                MonitorMode::Polling,
                workspace.worktrees.len(),
                format!(
                    "目标数 ({}) 超过句柄保护阈值 ({MAX_WATCHED_TARGETS})，已自动切换为智能轮询",
                    workspace.worktrees.len()
                ),
            );
            return;
        }

        let status_ref = Arc::clone(&self.status);
        let cb = Arc::new(on_change);
        let debouncer_res = new_debouncer(
            Duration::from_millis(450),
            move |res: DebounceEventResult| match res {
                Ok(DebouncedEventBatch::Events(events)) => {
                    let relevant = events.iter().any(|ev| !is_transient_git_lock(&ev.path));
                    if relevant {
                        if let Ok(mut st) = status_ref.lock() {
                            st.last_event_at = Some(Utc::now().to_rfc3339());
                        }
                        cb();
                    }
                }
                Ok(DebouncedEventBatch::Rescan) => {
                    cb();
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

        let mut watched_count = 0usize;
        for wt in &workspace.worktrees {
            if wt.is_bare {
                continue;
            }
            let wt_path = Path::new(&wt.path);
            if let Some(git_dir) = resolve_git_dir(wt_path)
                && debouncer
                    .watcher()
                    .watch(&git_dir, RecursiveMode::Recursive)
                    .is_ok()
            {
                let _ = debouncer
                    .watcher()
                    .watch(wt_path, RecursiveMode::NonRecursive);
                watched_count += 1;
            }
        }

        if watched_count == 0 {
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
            watched_count,
            format!("实时监听 {watched_count} 个工作目录"),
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

fn is_transient_git_lock(path: &Path) -> bool {
    if path.extension().is_some_and(|ext| ext == "lock") {
        return true;
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    name.starts_with("tmp_obj_") || name.starts_with("tmp_pack_") || name.ends_with(".tmp")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_transient_git_lock_and_tmp_pack_events() {
        assert!(is_transient_git_lock(Path::new("E:/repo/.git/index.lock")));
        assert!(is_transient_git_lock(Path::new("E:/repo/.git/HEAD.lock")));
        assert!(is_transient_git_lock(Path::new(
            "E:/repo/.git/objects/pack/tmp_pack_abc"
        )));
        assert!(is_transient_git_lock(Path::new("E:/repo/.git/config.tmp")));
        assert!(!is_transient_git_lock(Path::new("E:/repo/.git/HEAD")));
        assert!(!is_transient_git_lock(Path::new("E:/repo/.git/index")));
    }
}
