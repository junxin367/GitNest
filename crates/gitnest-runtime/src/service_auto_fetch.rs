use chrono::Utc;
use gitnest_core::{OperationState, RepositoryTarget, Result, WorkspaceOperation};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

use crate::service::WorkspaceRuntime;

/// 对齐旧版 `repository-auto-fetch.ts:5`：固定 5 分钟（300,000 ms）单仓节流窗口
pub const AUTO_FETCH_INTERVAL_MS: i64 = 5 * 60_000;
pub const AUTO_FETCH_CHECK_INTERVAL_MS: u64 = 30_000;
pub const AUTO_FETCH_REQUEST_DELAY_MS: u64 = 500;

pub fn effective_auto_fetch_interval_ms() -> i64 {
    std::env::var("GITNEST_AUTO_FETCH_INTERVAL_MS")
        .ok()
        .and_then(|v| v.trim().parse::<i64>().ok())
        .filter(|&ms| ms >= 500)
        .unwrap_or(AUTO_FETCH_INTERVAL_MS)
}

/// 1:1 对齐旧版 `RepositoryAutoFetchScheduler`：
/// 仅在启用 `autoFetch`、主窗口处于前台焦点且存在当前选中仓库时触发，手动与后台 Fetch 共享 300s 节流窗口。
pub struct AutoFetchCoordinator {
    foreground: AtomicBool,
    checking: AtomicBool,
    pending_request: AtomicBool,
    last_attempt_ms: Mutex<HashMap<String, i64>>,
    observed_operations: Mutex<HashSet<String>>,
}

impl Default for AutoFetchCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl AutoFetchCoordinator {
    pub fn new() -> Self {
        Self {
            foreground: AtomicBool::new(true),
            checking: AtomicBool::new(false),
            pending_request: AtomicBool::new(false),
            last_attempt_ms: Mutex::new(HashMap::new()),
            observed_operations: Mutex::new(HashSet::new()),
        }
    }

    pub fn is_foreground(&self) -> bool {
        self.foreground.load(Ordering::SeqCst)
    }

    pub fn set_foreground(&self, fg: bool) {
        self.foreground.store(fg, Ordering::SeqCst);
    }

    pub fn last_attempt_for(&self, key: &str) -> Option<i64> {
        self.last_attempt_ms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .copied()
    }

    pub fn record_attempt(&self, key: String, now_ms: i64) {
        self.last_attempt_ms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, now_ms);
    }

    pub fn observe_completed_fetch_operations(
        &self,
        workspace_id: &str,
        repo_ids: &[String],
        operations: &[WorkspaceOperation],
        now_ms: i64,
    ) {
        let live_ids: HashSet<&str> = operations.iter().map(|op| op.id.as_str()).collect();
        let mut observed = self
            .observed_operations
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        observed.retain(|id| live_ids.contains(id.as_str()));

        let mut attempts = self
            .last_attempt_ms
            .lock()
            .unwrap_or_else(|e| e.into_inner());

        for op in operations {
            if !op.kind.eq_ignore_ascii_case("fetch")
                || op.state.is_active()
                || observed.contains(&op.id)
            {
                continue;
            }
            observed.insert(op.id.clone());
            let Some(fin_raw) = op.finished_at.as_deref() else {
                continue;
            };
            let Ok(dt) = chrono::DateTime::parse_from_rfc3339(fin_raw) else {
                continue;
            };
            let completed_ms = dt.timestamp_millis().min(now_ms);
            for tid in &op.target_ids {
                for rid in repo_ids {
                    if tid == rid || tid.starts_with(&format!("{rid}:")) {
                        let key = format!("{workspace_id}:{rid}");
                        let prev = attempts.get(&key).copied().unwrap_or(0);
                        attempts.insert(key, prev.max(completed_ms));
                    }
                }
            }
        }
    }
}

pub fn should_schedule_selected_repo_fetch(
    auto_fetch_enabled: bool,
    foreground: bool,
    workspace_id: &str,
    selected_target: Option<&RepositoryTarget>,
    operations: &[WorkspaceOperation],
    last_attempt_ms: Option<i64>,
    now_ms: i64,
    interval_ms: i64,
) -> Option<(String, RepositoryTarget)> {
    if !auto_fetch_enabled || !foreground {
        return None;
    }
    let target = selected_target?.clone();
    let key = format!("{workspace_id}:{}", target.repository_id);
    if let Some(prev) = last_attempt_ms
        && now_ms.saturating_sub(prev) < interval_ms
    {
        return None;
    }
    let repo_prefix = format!("{}:", target.repository_id);
    let has_conflicting_active_op = operations.iter().any(|op| {
        matches!(
            op.state,
            OperationState::Queued | OperationState::Running | OperationState::Cancelling
        ) && (op.scope.eq_ignore_ascii_case("workspace")
            || op
                .target_ids
                .iter()
                .any(|id| id == &target.repository_id || id.starts_with(&repo_prefix)))
    });
    if has_conflicting_active_op {
        return None;
    }
    Some((key, target))
}

impl WorkspaceRuntime {
    pub fn set_auto_fetch_foreground(self: &Arc<Self>, foreground: bool) {
        self.auto_fetch.set_foreground(foreground);
        if foreground {
            self.request_auto_fetch_check();
        }
    }

    pub fn is_auto_fetch_foreground(&self) -> bool {
        self.auto_fetch.is_foreground()
    }

    pub(crate) fn start_auto_fetch_loop(self: &Arc<Self>) {
        let weak_sub = Arc::downgrade(self);
        let mut rx = self.change_tx.subscribe();
        self.tokio_rt.spawn(async move {
            while rx.changed().await.is_ok() {
                let Some(rt) = weak_sub.upgrade() else {
                    break;
                };
                rt.sync_auto_fetch_observed_operations();
                rt.request_auto_fetch_check();
            }
        });

        let weak_tick = Arc::downgrade(self);
        self.tokio_rt.spawn(async move {
            let mut ticker = tokio::time::interval(std::time::Duration::from_millis(
                AUTO_FETCH_CHECK_INTERVAL_MS,
            ));
            ticker.tick().await;
            loop {
                ticker.tick().await;
                let Some(rt) = weak_tick.upgrade() else {
                    break;
                };
                rt.request_auto_fetch_check();
            }
        });

        self.request_auto_fetch_check();
    }

    fn sync_auto_fetch_observed_operations(&self) {
        let now_ms = Utc::now().timestamp_millis();
        let (ws_id, repo_ids, ops) = {
            let guard = self.read_state();
            let rids: Vec<String> = guard
                .workspace
                .repositories
                .iter()
                .map(|r| r.id.clone())
                .collect();
            (guard.workspace.id.clone(), rids, guard.operations.clone())
        };
        self.auto_fetch
            .observe_completed_fetch_operations(&ws_id, &repo_ids, &ops, now_ms);
    }

    pub fn request_auto_fetch_check(self: &Arc<Self>) {
        if !self.auto_fetch.is_foreground() {
            return;
        }
        if self.auto_fetch.pending_request.swap(true, Ordering::SeqCst) {
            return;
        }
        let weak = Arc::downgrade(self);
        self.tokio_rt.spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(
                AUTO_FETCH_REQUEST_DELAY_MS,
            ))
            .await;
            let Some(rt) = weak.upgrade() else {
                return;
            };
            rt.auto_fetch.pending_request.store(false, Ordering::SeqCst);
            rt.execute_auto_fetch_check_once().await;
        });
    }

    async fn execute_auto_fetch_check_once(self: &Arc<Self>) {
        if !self.auto_fetch.is_foreground() {
            return;
        }
        if self.auto_fetch.checking.swap(true, Ordering::SeqCst) {
            return;
        }
        struct ResetChecking<'a>(&'a AtomicBool);
        impl Drop for ResetChecking<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::SeqCst);
            }
        }
        let _guard = ResetChecking(&self.auto_fetch.checking);

        let now_ms = Utc::now().timestamp_millis();
        let interval_ms = effective_auto_fetch_interval_ms();
        let decision = {
            let st = self.read_state();
            let ws_id = st.workspace.id.clone();
            let sel = st.workspace.selected_target.as_ref();
            let prev = sel.and_then(|t| {
                self.auto_fetch
                    .last_attempt_for(&format!("{ws_id}:{}", t.repository_id))
            });
            should_schedule_selected_repo_fetch(
                st.settings.git.auto_fetch,
                self.auto_fetch.is_foreground(),
                &ws_id,
                sel,
                &st.operations,
                prev,
                now_ms,
                interval_ms,
            )
            .map(|(key, target)| (ws_id, key, target))
        };

        let Some((expected_ws_id, key, target)) = decision else {
            return;
        };
        self.auto_fetch.record_attempt(key, now_ms);
        self.run_selected_repo_background_fetch(&expected_ws_id, &target)
            .await;
    }

    async fn run_selected_repo_background_fetch(
        self: &Arc<Self>,
        expected_ws_id: &str,
        target: &RepositoryTarget,
    ) {
        let Some(path) = self.worktree_path(&target.worktree_id) else {
            return;
        };
        let Ok(_lock) = self.repo_mutex(&target.repository_id).try_lock_owned() else {
            return;
        };
        {
            let st = self.read_state();
            if !st.settings.git.auto_fetch || st.workspace.id != expected_ws_id {
                return;
            }
        }

        let (tx, rx) = watch::channel(false);
        {
            let mut map = self
                .bg_fetch_cancellations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            map.insert(target.repository_id.clone(), tx);
        }

        let remotes = self.git.read_remotes(&path).await.unwrap_or_default();
        let mut any_ok = false;
        for rem in remotes {
            if *rx.borrow() {
                break;
            }
            let cur_ok = {
                let st = self.read_state();
                st.settings.git.auto_fetch && st.workspace.id == expected_ws_id
            };
            if !cur_ok {
                break;
            }
            if self
                .git
                .fetch_background(&path, Some(&rem.name), true, Some(rx.clone()))
                .await
                .is_ok()
            {
                any_ok = true;
            }
        }

        {
            let mut map = self
                .bg_fetch_cancellations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            map.remove(&target.repository_id);
        }
        if any_ok {
            let _ = self.refresh_single_target(target).await;
        }
    }

    /// 兼容启动入口：不再对全量仓库遍历 Fetch，严格委托给旧版单仓 `request_auto_fetch_check`
    pub(crate) fn trigger_background_fetch_if_startup(self: &Arc<Self>) {
        self.request_auto_fetch_check();
    }

    /// 当用户对仓库发起主动操作时，立即抢占并取消后台正在进行的自动 Fetch，防止 .git 锁争用
    pub fn yield_background_fetch(&self, repo_id: &str) {
        if let Ok(mut map) = self.bg_fetch_cancellations.lock()
            && let Some(tx) = map.remove(repo_id)
        {
            let _ = tx.send(true);
        }
    }

    /// 对应 `git:inspect-repository`：检验给定目录是否为合法 Git 仓库/Worktree（M11-10）
    pub async fn inspect_repository_structure(&self, dir: &Path) -> Result<bool> {
        if !dir.is_dir() {
            return Ok(false);
        }
        Ok(dir.join(".git").exists() || self.git.read_remotes(dir).await.is_ok())
    }

    /// 供桌面端更新服务通过六边形运行时边界拉取清单与安装包字节流
    pub async fn http_get_bytes(
        &self,
        url: &str,
        timeout_secs: u64,
    ) -> std::result::Result<Vec<u8>, String> {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(timeout_secs))
            .user_agent("GitNest-Desktop/0.0.3")
            .build()
            .map_err(|e| format!("初始化网络请求失败：{e}"))?;
        let resp = client
            .get(url)
            .send()
            .await
            .map_err(|e| format!("网络请求失败：{e}"))?;
        if !resp.status().is_success() {
            return Err(format!("请求失败（HTTP {}）。", resp.status()));
        }
        resp.bytes()
            .await
            .map(|b| b.to_vec())
            .map_err(|e| format!("读取响应字节流失败：{e}"))
    }

    /// 异步流式下载更新安装包并落盘到临时文件（避免整包常驻内存或同步 `std::fs::write` 阻塞）
    pub async fn http_download_to_file_streaming(
        &self,
        url: &str,
        part_path: &Path,
        timeout_secs: u64,
        mut on_chunk: impl FnMut(&[u8], u64) + Send,
    ) -> std::result::Result<u64, String> {
        use tokio::io::AsyncWriteExt as _;
        if let Some(parent) = part_path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| format!("创建更新下载目录失败：{e}"))?;
        }
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(timeout_secs))
            .user_agent("GitNest-Desktop/0.0.3")
            .build()
            .map_err(|e| format!("初始化网络请求失败：{e}"))?;
        let mut resp = client
            .get(url)
            .send()
            .await
            .map_err(|e| format!("网络请求失败：{e}"))?;
        if !resp.status().is_success() {
            return Err(format!("请求失败（HTTP {}）。", resp.status()));
        }
        let mut file = tokio::fs::File::create(part_path)
            .await
            .map_err(|e| format!("创建临时安装包失败：{e}"))?;
        let mut written: u64 = 0;
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("读取安装包数据块失败：{e}"))?
        {
            file.write_all(&chunk)
                .await
                .map_err(|e| format!("写入临时安装包失败：{e}"))?;
            written += chunk.len() as u64;
            on_chunk(&chunk, written);
        }
        file.flush()
            .await
            .map_err(|e| format!("刷新临时安装包缓冲失败：{e}"))?;
        file.sync_all()
            .await
            .map_err(|e| format!("同步临时安装包到磁盘失败：{e}"))?;
        Ok(written)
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

#[cfg(test)]
mod tests {
    use super::{
        AUTO_FETCH_INTERVAL_MS, AutoFetchCoordinator, should_schedule_selected_repo_fetch,
    };
    use gitnest_core::{OperationState, RepositoryTarget, WorkspaceOperation};

    #[test]
    fn throttles_selected_repo_to_300s_and_pauses_when_backgrounded() {
        assert_eq!(AUTO_FETCH_INTERVAL_MS, 300_000);
        let t = RepositoryTarget::new("repo_alpha", "wt_1");

        // 1. Backgrounded -> paused
        assert!(
            should_schedule_selected_repo_fetch(
                true,
                false,
                "ws_1",
                Some(&t),
                &[],
                None,
                1_000_000,
                AUTO_FETCH_INTERVAL_MS
            )
            .is_none()
        );

        // 2. No selected target -> does NOT poll workspace repos
        assert!(
            should_schedule_selected_repo_fetch(
                true,
                true,
                "ws_1",
                None,
                &[],
                None,
                1_000_000,
                AUTO_FETCH_INTERVAL_MS
            )
            .is_none()
        );

        // 3. Within 300s throttle window -> skipped; >= 300s -> triggers
        assert!(
            should_schedule_selected_repo_fetch(
                true,
                true,
                "ws_1",
                Some(&t),
                &[],
                Some(1_000_000),
                1_299_999,
                AUTO_FETCH_INTERVAL_MS
            )
            .is_none()
        );
        assert!(
            should_schedule_selected_repo_fetch(
                true,
                true,
                "ws_1",
                Some(&t),
                &[],
                Some(1_000_000),
                1_300_000,
                AUTO_FETCH_INTERVAL_MS
            )
            .is_some()
        );

        // 4. Manual completed fetch updates shared throttle window
        let coord = AutoFetchCoordinator::new();
        let completed_op = WorkspaceOperation {
            id: "op_manual_fetch".into(),
            kind: "fetch".into(),
            scope: "repository".into(),
            background: false,
            target_ids: vec!["repo_alpha:wt_1".into()],
            state: OperationState::Succeeded,
            progress: 100,
            succeeded: 1,
            failed: 0,
            message: String::new(),
            started_at: Some("2026-12-25T10:00:00Z".into()),
            finished_at: Some("2026-12-25T10:00:10Z".into()),
            retry_command: None,
        };
        coord.observe_completed_fetch_operations(
            "ws_1",
            &["repo_alpha".into()],
            &[completed_op],
            i64::MAX,
        );
        assert!(coord.last_attempt_for("ws_1:repo_alpha").is_some());
    }
}
