use crate::app::{
    ActiveMainSurface, CommitInspectorView, GitNestApp, OperationFilterTab, RepoWorkbenchTab,
    SettingsSection,
};
use crate::history_dialogs::HistoryOpDialogKind;
use crate::theme::{GitNestPalette, THEME_PRESETS, hsla_to_hex};
use gitnest_core::{
    ApplicationUpdateState, DiffFileView, RepositoryTarget, Workspace, WorkspaceFacetFilter,
    WorkspaceTabPreference,
};
use gpui_kit::component::WindowExt as _;
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, RwLock, mpsc as std_mpsc};
use std::time::Duration;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DebugWindowMetrics {
    pub title: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub maximized: bool,
    pub hidden_to_tray: bool,
    pub standalone_diff_window_count: usize,
    pub auto_fetch_foreground: bool,
    pub has_active_dialog: bool,
    pub has_active_sheet: bool,
    pub notification_count: usize,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DebugZonesSnapshot {
    pub show_title_bar: bool,
    pub show_activity_rail: bool,
    pub show_sidebar: bool,
    pub show_context_header: bool,
    pub show_inspector: bool,
    pub show_commit_drawer: bool,
    pub show_status_bar: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DebugNavigationSnapshot {
    pub surface: String,
    pub workspace_tab: String,
    pub repo_tab: String,
    pub settings_section: String,
    pub operations_filter: String,
    pub inspector_commit_view: String,
    pub facet_filter: String,
    pub changes_stash_mode: bool,
    pub file_view: String,
    pub tree_directories_collapsed: bool,
    pub workspace_root_collapsed: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DebugPaletteSnapshot {
    pub is_dark: bool,
    pub preset_name: String,
    pub titlebar: String,
    pub rail: String,
    pub sidebar: String,
    pub canvas: String,
    pub surface: String,
    pub surface2: String,
    pub surface3: String,
    pub surface_hover: String,
    pub border: String,
    pub border_soft: String,
    pub text: String,
    pub text_soft: String,
    pub muted: String,
    pub accent: String,
    pub on_accent: String,
    pub blue: String,
    pub green: String,
    pub yellow: String,
    pub red: String,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DebugWorkspaceSummary {
    pub id: String,
    pub name: String,
    pub path: Option<String>,
    pub data_root: String,
    pub workspace_count: usize,
    pub repo_count: usize,
    pub worktree_count: usize,
    pub group_count: usize,
    pub group_names: Vec<String>,
    pub excludes: Vec<String>,
    pub scan_issue_count: usize,
    pub workspace_data_blocked: Option<String>,
    pub selected_target: Option<RepositoryTarget>,
    pub targets: Vec<RepositoryTarget>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DebugCurrentRepoSnapshot {
    pub branch: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub staged: u32,
    pub unstaged: u32,
    pub untracked: u32,
    pub conflicted: u32,
    pub total_changes: u32,
    pub workflow_kind: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DebugWorkbenchSummary {
    pub selected_change_path: Option<String>,
    pub branches_count: usize,
    pub local_branches: Vec<String>,
    pub stashes_count: usize,
    pub history_count: usize,
    pub history_limit: usize,
    pub history_has_more: bool,
    pub history_loading: bool,
    pub selected_commit_hash: Option<String>,
    pub commit_drawer_file: Option<(String, String)>,
    pub discovered_tools: Vec<String>,
    pub sidebar_search: String,
    pub changes_file_filter: String,
    pub changes_diff_filter: String,
    pub commit_subject: String,
    pub push_after_commit: bool,
    pub operations_total: usize,
    pub operations_active: usize,
    pub worktree_create_open: bool,
    pub worktree_filter_open: bool,
    pub worktree_facet: Option<String>,
    pub worktree_only_dirty: bool,
    pub worktree_query: String,
    pub worktree_repo_filter: String,
    pub worktree_filter_btn_focused: bool,
    pub worktree_last_opened_dir: Option<String>,
    pub branch_create_open: bool,
    pub branch_checkout_new: bool,
    pub branch_renaming: Option<String>,
    pub last_opened_commit_url: Option<String>,
    pub last_open_commit_error: Option<String>,
    pub last_branch_cmd_error: Option<String>,
    pub sidebar_changed_only: bool,
    pub sidebar_scroll_y: f32,
    pub tapd_keyword: String,
    pub overview_status_collapsed: bool,
    pub overview_commits_collapsed: bool,
    pub activity_filter_open: bool,
    pub activity_filter_query: String,
    pub activity_filter_btn_focused: bool,
    pub settings_card: String,
    pub settings_scroll_y: f32,
    pub settings_loaded: bool,
    pub settings_blocked: Option<String>,
    pub settings_close_behavior: String,
    pub settings_restore_last_view: bool,
    pub settings_default_terminal: Option<String>,
    pub settings_terminal_count: usize,
    pub settings_ui_color: Option<String>,
    pub settings_bg_color: Option<String>,
    pub settings_ai_enabled: bool,
    pub settings_ai_enabled_draft: bool,
    pub settings_ai_key_configured: bool,
    pub settings_ai_key_visible: bool,
    pub settings_ai_key_display: String,
    pub settings_ai_feedback: Option<(bool, String, String)>,
    pub settings_notice: Option<(bool, String, String)>,
    pub settings_auto_fetch: bool,
    pub settings_fetch_mode: String,
    pub settings_push_strategy: String,
    pub settings_git_exe: Option<String>,
    pub operations_visible: usize,
    pub operations_timer_active: bool,
    pub operations_tick_count: u64,
    pub operations_feedback: Option<(bool, String, String)>,
    pub selected_change_section: Option<String>,
    pub global_search_open: bool,
    pub global_search_query: String,
    pub global_search_input_focused: bool,
    pub global_search_result_count: usize,
    pub global_search_selected_index: usize,
    pub global_search_selected_id: Option<String>,
    pub global_search_selected_title: Option<String>,
    pub global_search_group_labels: Vec<String>,
    pub global_search_scroll_y: f32,
    pub global_search_loading: bool,
    pub global_search_loaded: bool,
    pub global_search_failed_count: usize,
    pub global_search_indexed_targets: usize,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DebugUiSnapshot {
    pub pid: u32,
    pub git_version: Option<String>,
    pub window: DebugWindowMetrics,
    pub zones: DebugZonesSnapshot,
    pub navigation: DebugNavigationSnapshot,
    pub palette: DebugPaletteSnapshot,
    pub workspace: DebugWorkspaceSummary,
    pub current_repo: Option<DebugCurrentRepoSnapshot>,
    pub workbench: DebugWorkbenchSummary,
    pub update_state: Option<ApplicationUpdateState>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum DebugAction {
    Ping,
    SetSurface {
        surface: String,
    },
    SetWorkspaceTab {
        tab: String,
    },
    SetRepoTab {
        tab: String,
    },
    SetSettingsSection {
        section: String,
    },
    SetOperationsFilter {
        filter: String,
    },
    SetFacetFilter {
        filter: String,
    },
    SelectTarget {
        index: Option<usize>,
        repository_id: Option<String>,
        worktree_id: Option<String>,
    },
    SetSidebarCollapsed {
        collapsed: Option<bool>,
    },
    SetInspectorOpen {
        open: Option<bool>,
    },
    SetInspectorCommitView {
        view: String,
    },
    SetChangesStashMode {
        enabled: bool,
    },
    ToggleFileView,
    SetInput {
        field: String,
        value: String,
    },
    ApplyThemePreset {
        id: String,
    },
    ToggleTheme,
    OpenCommitDrawer {
        commit_hash: Option<String>,
        file_path: Option<String>,
    },
    CloseCommitDrawer,
    OpenDialog {
        kind: String,
    },
    CloseDialog,
    AddDirectory {
        path: String,
    },
    Refresh,
    Quit,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DebugActionReply {
    ok: bool,
    message: String,
    state: DebugUiSnapshot,
}

pub struct DebugEnvelope {
    pub action: DebugAction,
    pub reply_tx: std_mpsc::SyncSender<Result<String, String>>,
}

pub struct DebugBridgeHandle {
    pub window_title: String,
    pub latest_state: Arc<RwLock<DebugUiSnapshot>>,
}

pub fn maybe_start_debug_server(
    window_title: String,
) -> Option<(
    Arc<DebugBridgeHandle>,
    mpsc::UnboundedReceiver<DebugEnvelope>,
)> {
    let port: u16 = std::env::var("GITNEST_DEBUG_PORT")
        .ok()
        .and_then(|raw| raw.trim().parse::<u16>().ok())
        .filter(|p| *p > 0)?;

    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => l,
        Err(err) => {
            eprintln!("[GitNest DebugBridge] 绑定 127.0.0.1:{port} 失败: {err}");
            return None;
        }
    };

    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel::<DebugEnvelope>();
    let handle = Arc::new(DebugBridgeHandle {
        window_title,
        latest_state: Arc::new(RwLock::new(DebugUiSnapshot {
            pid: std::process::id(),
            ..DebugUiSnapshot::default()
        })),
    });

    let server_handle = Arc::clone(&handle);
    std::thread::Builder::new()
        .name("gitnest-debug-http".into())
        .spawn(move || run_http_accept_loop(listener, server_handle, cmd_tx))
        .ok()?;

    Some((handle, cmd_rx))
}

fn run_http_accept_loop(
    listener: TcpListener,
    handle: Arc<DebugBridgeHandle>,
    cmd_tx: mpsc::UnboundedSender<DebugEnvelope>,
) {
    for incoming in listener.incoming() {
        let Ok(mut stream) = incoming else {
            continue;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
        handle_single_http_conn(&mut stream, &handle, &cmd_tx);
    }
}

fn handle_single_http_conn(
    stream: &mut TcpStream,
    handle: &Arc<DebugBridgeHandle>,
    cmd_tx: &mpsc::UnboundedSender<DebugEnvelope>,
) {
    let Some((method, path, body)) = read_http_request(stream) else {
        write_json_response(
            stream,
            400,
            r#"{"ok":false,"error":"malformed_http_request"}"#,
        );
        return;
    };

    if method == "OPTIONS" {
        write_json_response(stream, 200, r#"{"ok":true}"#);
        return;
    }

    if method == "GET" && path == "/debug/health" {
        let snap = handle
            .latest_state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let payload = serde_json::json!({
            "ok": true,
            "pid": snap.pid,
            "windowTitle": handle.window_title,
            "dataRoot": snap.workspace.data_root,
            "gitVersion": snap.git_version,
        });
        write_json_response(stream, 200, &payload.to_string());
        return;
    }

    if method == "GET" && path == "/debug/ui-state" {
        let snap = handle
            .latest_state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let json = serde_json::to_string(&snap).unwrap_or_else(|_| "{}".into());
        write_json_response(stream, 200, &json);
        return;
    }

    if method == "POST" && path == "/debug/action" {
        let action: DebugAction = match serde_json::from_slice(&body) {
            Ok(act) => act,
            Err(err) => {
                let msg = serde_json::json!({ "ok": false, "error": err.to_string() });
                write_json_response(stream, 400, &msg.to_string());
                return;
            }
        };
        let (reply_tx, reply_rx) = std_mpsc::sync_channel(1);
        if cmd_tx.send(DebugEnvelope { action, reply_tx }).is_err() {
            write_json_response(stream, 503, r#"{"ok":false,"error":"ui_channel_closed"}"#);
            return;
        }
        match reply_rx.recv_timeout(Duration::from_secs(25)) {
            Ok(Ok(message)) => {
                let snap = handle
                    .latest_state
                    .read()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                let resp = DebugActionReply {
                    ok: true,
                    message,
                    state: snap,
                };
                let json = serde_json::to_string(&resp).unwrap_or_else(|_| r#"{"ok":true}"#.into());
                write_json_response(stream, 200, &json);
            }
            Ok(Err(err)) => {
                let msg = serde_json::json!({ "ok": false, "error": err });
                write_json_response(stream, 400, &msg.to_string());
            }
            Err(_) => {
                write_json_response(stream, 504, r#"{"ok":false,"error":"action_timeout"}"#);
            }
        }
        return;
    }

    write_json_response(stream, 404, r#"{"ok":false,"error":"not_found"}"#);
}

fn read_http_request(stream: &mut TcpStream) -> Option<(String, String, Vec<u8>)> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 2048];
    let header_end = loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find_header_end(&buf) {
            break pos;
        }
        if buf.len() > 65536 {
            return None;
        }
    };

    let header_str = std::str::from_utf8(&buf[..header_end]).ok()?;
    let mut lines = header_str.lines();
    let req_line = lines.next()?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next()?.to_uppercase();
    let raw_path = parts.next()?;
    let path = raw_path.split('?').next().unwrap_or(raw_path).to_string();

    let mut content_len = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
        {
            content_len = v.trim().parse::<usize>().unwrap_or(0);
        }
    }

    let body_start = header_end + 4;
    while buf.len() < body_start + content_len {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let body = if buf.len() >= body_start {
        buf[body_start..buf.len().min(body_start + content_len)].to_vec()
    } else {
        Vec::new()
    };
    Some((method, path, body))
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn write_json_response(stream: &mut TcpStream, status: u16, body: &str) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Error",
    };
    let bytes = body.as_bytes();
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        bytes.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(bytes);
    let _ = stream.flush();
}

impl GitNestApp {
    pub fn refresh_debug_snapshot(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(handle) = &self.debug_bridge else {
            return;
        };
        let snap = self.capture_debug_ui_snapshot(&handle.window_title, window, cx);
        if let Ok(mut guard) = handle.latest_state.write() {
            *guard = snap;
        }
    }

    fn capture_debug_ui_snapshot(
        &self,
        window_title: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> DebugUiSnapshot {
        let wb = window.window_bounds();
        let (b, maximized) = match wb {
            WindowBounds::Windowed(b) => (b, false),
            WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => (b, true),
        };
        let vp = window.viewport_size();
        let has_dialog = window.has_active_dialog(cx) || self.global_search_open;
        let has_sheet = window.has_active_sheet(cx);
        let note_count = window.notifications(cx).len();
        let p = GitNestPalette::from_cx(cx);
        let full_page = self.surface.is_full_page();
        let target_opt = self.current_target();
        let repo_id_for_view = target_opt
            .as_ref()
            .map(|t| t.repository_id.as_str())
            .unwrap_or("");
        let file_pref = self
            .runtime_snap
            .settings
            .repository_file_browsing
            .get(repo_id_for_view);
        let file_view = file_pref
            .map(|fp| fp.file_view)
            .unwrap_or(self.runtime_snap.settings.diff.file_view);
        let tree_collapsed = file_pref
            .map(|fp| fp.tree_directories_collapsed)
            .unwrap_or(self.runtime_snap.settings.diff.tree_directories_collapsed);

        let cur_repo_snap = target_opt
            .as_ref()
            .and_then(|t| self.runtime_snap.snapshots.get(&t.key()))
            .map(|s| DebugCurrentRepoSnapshot {
                branch: s.branch.clone(),
                upstream: s.upstream.clone(),
                ahead: s.ahead,
                behind: s.behind,
                staged: s.staged,
                unstaged: s.unstaged,
                untracked: s.untracked,
                conflicted: s.conflicted,
                total_changes: s.total_changes(),
                workflow_kind: format!("{:?}", s.workflow.kind),
                error: s.error.clone(),
            });

        let ws = &self.runtime_snap.workspace;
        let ops_active = self
            .runtime_snap
            .operations
            .iter()
            .filter(|o| o.state.is_active() && !o.background)
            .count();

        DebugUiSnapshot {
            pid: std::process::id(),
            git_version: self.runtime_snap.git_version.clone(),
            window: DebugWindowMetrics {
                title: window_title.to_string(),
                x: f32::from(b.origin.x).round() as i32,
                y: f32::from(b.origin.y).round() as i32,
                width: f32::from(b.size.width).round().max(0.0) as u32,
                height: f32::from(b.size.height).round().max(0.0) as u32,
                viewport_width: f32::from(vp.width),
                viewport_height: f32::from(vp.height),
                maximized,
                hidden_to_tray: self.hidden_to_tray,
                standalone_diff_window_count: self.standalone_diff_windows.len(),
                auto_fetch_foreground: self.runtime.is_auto_fetch_foreground(),
                has_active_dialog: has_dialog,
                has_active_sheet: has_sheet,
                notification_count: note_count,
            },
            zones: DebugZonesSnapshot {
                show_title_bar: true,
                show_activity_rail: true,
                show_sidebar: !full_page && !self.sidebar_collapsed,
                show_context_header: !full_page,
                show_inspector: !full_page && self.inspector_open,
                show_commit_drawer: self.commit_drawer_file.is_some(),
                show_status_bar: true,
            },
            navigation: DebugNavigationSnapshot {
                surface: format!("{:?}", self.surface),
                workspace_tab: format!("{:?}", self.workspace_tab),
                repo_tab: format!("{:?}", self.repo_tab),
                settings_section: format!("{:?}", self.settings_section),
                operations_filter: format!("{:?}", self.operations_filter),
                inspector_commit_view: format!("{:?}", self.inspector_commit_view),
                facet_filter: format!("{:?}", self.facet_filter),
                changes_stash_mode: self.changes_stash_mode,
                file_view: match file_view {
                    DiffFileView::List => "list".into(),
                    DiffFileView::Tree => "tree".into(),
                },
                tree_directories_collapsed: tree_collapsed,
                workspace_root_collapsed: self.workspace_root_collapsed,
            },
            palette: build_debug_palette(p, &self.runtime_snap.settings.appearance.theme_preset),
            workspace: DebugWorkspaceSummary {
                id: ws.id.clone(),
                name: ws.name.clone(),
                path: ws.path.clone(),
                data_root: self
                    .runtime
                    .storage()
                    .registry()
                    .root
                    .to_string_lossy()
                    .into_owned(),
                workspace_count: self.runtime_snap.catalog.workspaces.len(),
                repo_count: ws.repositories.len(),
                worktree_count: ws.worktrees.len(),
                group_count: ws.groups.len(),
                group_names: ws
                    .groups
                    .iter()
                    .map(|g| self.sidebar_group_display_name(g))
                    .collect(),
                excludes: ws
                    .excludes
                    .iter()
                    .cloned()
                    .chain(
                        ws.additional_roots
                            .iter()
                            .flat_map(|r| r.excludes.iter().cloned()),
                    )
                    .collect(),
                scan_issue_count: ws.scan_issues.len(),
                workspace_data_blocked: self.runtime_snap.workspace_data_blocked.clone(),
                selected_target: target_opt,
                targets: ws.targets(),
            },
            current_repo: cur_repo_snap,
            workbench: self.build_debug_workbench_summary(ws, ops_active, window, cx),
            update_state: Some(self.update_state.clone()),
        }
    }

    fn build_debug_workbench_summary(
        &self,
        ws: &Workspace,
        ops_active: usize,
        window: &Window,
        cx: &App,
    ) -> DebugWorkbenchSummary {
        let (_, gs_res) = self.current_global_search_results(cx);
        let gs_ix = crate::global_search::resolve_selected_index(
            &gs_res,
            self.gs_ui.selected_result_id.as_deref(),
        );
        let mut gs_groups = Vec::new();
        for (i, item) in gs_res.iter().enumerate() {
            if i == 0 || item.kind() != gs_res[i - 1].kind() {
                gs_groups.push(item.kind().group_label().to_string());
            }
        }
        DebugWorkbenchSummary {
            selected_change_path: self.selected_change.as_ref().map(|c| c.path.clone()),
            branches_count: self.branches.len(),
            local_branches: self
                .branches
                .iter()
                .filter(|b| !b.is_remote)
                .map(|b| b.name.clone())
                .collect(),
            stashes_count: self.stashes.len(),
            history_count: self.history_rows.len(),
            history_limit: self.history_limit,
            history_has_more: self.history_has_more,
            history_loading: self.history_loading,
            selected_commit_hash: self.selected_commit_hash.clone(),
            commit_drawer_file: self.commit_drawer_file.clone(),
            discovered_tools: self
                .discovered_tools
                .iter()
                .map(|t| t.kind.label().to_string())
                .collect(),
            sidebar_search: self.sidebar_search_input.read(cx).value().to_string(),
            changes_file_filter: self.changes_file_filter_input.read(cx).value().to_string(),
            changes_diff_filter: self.changes_diff_filter_input.read(cx).value().to_string(),
            commit_subject: self
                .composed_commit_message(cx)
                .lines()
                .next()
                .unwrap_or_default()
                .trim()
                .to_string(),
            push_after_commit: self.push_after_commit,
            operations_total: self.runtime_snap.operations.len(),
            operations_active: ops_active,
            worktree_create_open: self.wt_ui.create_open,
            worktree_filter_open: if self.surface == ActiveMainSurface::WorkspaceMatrix {
                self.wt_ui.ws_filter_open
            } else {
                self.wt_ui.repo_filter_open
            },
            worktree_facet: if self.surface == ActiveMainSurface::WorkspaceMatrix {
                self.wt_ui.ws_filters.facet.map(|f| f.slug().to_string())
            } else {
                self.wt_ui.repo_filters.facet.map(|f| f.slug().to_string())
            },
            worktree_only_dirty: if self.surface == ActiveMainSurface::WorkspaceMatrix {
                self.wt_ui.ws_filters.only_dirty
            } else {
                self.wt_ui.repo_filters.only_dirty
            },
            worktree_query: if self.surface == ActiveMainSurface::WorkspaceMatrix {
                self.wt_ui.ws_filters.query.clone()
            } else {
                self.wt_ui.repo_filters.query.clone()
            },
            worktree_repo_filter: self.wt_ui.ws_filters.repository_id.clone(),
            worktree_filter_btn_focused: if self.surface == ActiveMainSurface::WorkspaceMatrix {
                self.wt_ui.ws_filter_btn_focus.is_focused(window)
            } else {
                self.wt_ui.repo_filter_btn_focus.is_focused(window)
            },
            worktree_last_opened_dir: self.wt_ui.last_opened_dir.clone(),
            branch_create_open: self.br_ui.create_open,
            branch_checkout_new: self.br_ui.checkout_new_branch,
            branch_renaming: self.br_ui.renaming_branch.clone(),
            last_opened_commit_url: self.br_ui.last_opened_commit_url.clone(),
            last_open_commit_error: self.br_ui.last_open_commit_error.clone(),
            last_branch_cmd_error: self.br_ui.last_branch_cmd_error.clone(),
            sidebar_changed_only: self
                .runtime_snap
                .settings
                .changed_repositories_only_for_workspace(&ws.id),
            sidebar_scroll_y: self.current_sidebar_scroll_y(),
            tapd_keyword: self
                .runtime_snap
                .settings
                .tapd_keyword_for_workspace(&ws.id),
            overview_status_collapsed: self.ws_ui.overview_status_collapsed,
            overview_commits_collapsed: self.ws_ui.overview_commits_collapsed,
            activity_filter_open: self.ws_ui.activity_filter_open,
            activity_filter_query: self
                .ws_ui
                .activity_filter_input
                .read(cx)
                .value()
                .to_string(),
            activity_filter_btn_focused: self.ws_ui.activity_filter_btn_focus.is_focused(window),
            settings_card: self.settings_ui.active_card.to_string(),
            settings_scroll_y: f32::from(self.settings_ui.scroll_handle.offset().y),
            settings_loaded: self.runtime_snap.settings_write_blocked.is_none(),
            settings_blocked: self.runtime_snap.settings_write_blocked.clone(),
            settings_close_behavior: format!(
                "{:?}",
                self.runtime_snap.settings.general.close_behavior
            ),
            settings_restore_last_view: self.runtime_snap.settings.general.restore_last_view,
            settings_default_terminal: self
                .runtime_snap
                .settings
                .general
                .default_terminal_kind
                .map(|k| format!("{k:?}")),
            settings_terminal_count: self.available_terminal_profiles().len(),
            settings_ui_color: self.runtime_snap.settings.appearance.ui_color.clone(),
            settings_bg_color: self
                .runtime_snap
                .settings
                .appearance
                .background_color
                .clone(),
            settings_ai_enabled: self.runtime_snap.settings.ai.enabled,
            settings_ai_enabled_draft: self.settings_ui.ai_enabled_draft,
            settings_ai_key_configured: self
                .runtime_snap
                .settings
                .ai
                .api_key_credential_ref
                .is_some(),
            settings_ai_key_visible: self.settings_ai_key_visible,
            settings_ai_key_display: self.current_ai_key_display_value(cx),
            settings_ai_feedback: self.settings_ui.ai_feedback.clone(),
            settings_notice: self.settings_ui.settings_feedback.clone(),
            settings_auto_fetch: self.runtime_snap.settings.git.auto_fetch,
            settings_fetch_mode: format!("{:?}", self.runtime_snap.settings.git.fetch_mode),
            settings_push_strategy: format!("{:?}", self.runtime_snap.settings.git.push_strategy),
            settings_git_exe: self.runtime_snap.git_executable_path.clone(),
            operations_visible: self.visible_operations().len(),
            operations_timer_active: self.ops_ui.timer_active,
            operations_tick_count: self.ops_ui.tick_count,
            operations_feedback: self.ops_ui.feedback.clone(),
            selected_change_section: self
                .selected_change
                .as_ref()
                .map(|c| format!("{:?}", c.section)),
            global_search_open: self.global_search_open,
            global_search_query: self.quick_jump_input.read(cx).value().to_string(),
            global_search_input_focused: self
                .quick_jump_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window),
            global_search_result_count: gs_res.len(),
            global_search_selected_index: gs_ix,
            global_search_selected_id: self.gs_ui.selected_result_id.clone(),
            global_search_selected_title: gs_res.get(gs_ix).map(|r| r.title().to_string()),
            global_search_group_labels: gs_groups,
            global_search_scroll_y: -f32::from(self.gs_ui.scroll_handle.offset().y),
            global_search_loading: self.gs_ui.changes_loading,
            global_search_loaded: self.gs_ui.changes_loaded,
            global_search_failed_count: self.gs_ui.failed_target_count,
            global_search_indexed_targets: self.gs_ui.indexed_changes.len(),
        }
    }

    pub fn attach_debug_bridge(
        &mut self,
        handle: Arc<DebugBridgeHandle>,
        mut cmd_rx: mpsc::UnboundedReceiver<DebugEnvelope>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.debug_bridge = Some(handle);
        let rt = Arc::clone(&self.runtime);

        self._debug_task = Some(cx.spawn_in(window, async move |this, cx| {
            let _ = this.update_in(cx, |app, window, cx| {
                app.refresh_debug_snapshot(window, cx);
            });
            loop {
                let maybe_env = cx
                    .background_spawn({
                        let rt_wait = Arc::clone(&rt);
                        async move {
                            let next = rt_wait.block_on(async { cmd_rx.recv().await });
                            (next, cmd_rx)
                        }
                    })
                    .await;
                cmd_rx = maybe_env.1;
                let Some(env) = maybe_env.0 else {
                    break;
                };

                let async_prep: Result<Option<String>, String> = match &env.action {
                    DebugAction::AddDirectory { path } => {
                        let rt_bg = Arc::clone(&rt);
                        let dir = PathBuf::from(path);
                        cx.background_spawn(async move {
                            rt_bg.block_on(async {
                                let added = rt_bg.add_directory_to_workspace(dir).await?;
                                let _ = rt_bg.refresh_all_targets(false).await;
                                Ok::<usize, gitnest_core::GitNestError>(added)
                            })
                        })
                        .await
                        .map(|n| Some(format!("added_directory_worktrees={n}")))
                        .map_err(|e| e.to_string())
                    }
                    DebugAction::Refresh => {
                        let rt_bg = Arc::clone(&rt);
                        cx.background_spawn(async move {
                            rt_bg.block_on(async { rt_bg.refresh_all_targets(false).await })
                        })
                        .await
                        .map(|()| Some("refreshed_all_targets".into()))
                        .map_err(|e| e.to_string())
                    }
                    _ => Ok(None),
                };
                let reply_tx = env.reply_tx;
                let action = env.action;
                let update_res = this.update_in(cx, |app, window, cx| {
                    let result = match async_prep {
                        Ok(Some(msg)) => {
                            app.sync_from_runtime(cx);
                            app.sync_inspector_ws_name(window, cx);
                            Ok(msg)
                        }
                        Ok(None) => app.execute_sync_debug_action(action, window, cx),
                        Err(err) => Err(err),
                    };
                    app.refresh_debug_snapshot(window, cx);
                    let _ = reply_tx.send(result);
                });
                if update_res.is_err() {
                    break;
                }
            }
        }));
    }

    fn execute_sync_debug_action(
        &mut self,
        action: DebugAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        match action {
            DebugAction::Ping => Ok("pong".into()),
            DebugAction::SetSurface { surface } => self.debug_set_surface(&surface, cx),
            DebugAction::SetWorkspaceTab { tab } => self.debug_set_ws_tab(&tab, cx),
            DebugAction::SetRepoTab { tab } => self.debug_set_repo_tab(&tab, window, cx),
            DebugAction::SetSettingsSection { section } => self.debug_set_settings(&section, cx),
            DebugAction::SetOperationsFilter { filter } => self.debug_set_ops_filter(&filter, cx),
            DebugAction::SetFacetFilter { filter } => self.debug_set_facet(&filter, cx),
            DebugAction::SelectTarget {
                index,
                repository_id,
                worktree_id,
            } => self.debug_select_target(index, repository_id, worktree_id, window, cx),
            DebugAction::SetSidebarCollapsed { collapsed } => {
                let target_val = collapsed.unwrap_or(!self.sidebar_collapsed);
                if self.sidebar_collapsed != target_val {
                    self.toggle_sidebar_collapsed(cx);
                }
                Ok(format!("sidebar_collapsed={}", self.sidebar_collapsed))
            }
            DebugAction::SetInspectorOpen { open } => {
                let target_val = open.unwrap_or(!self.inspector_open);
                if self.inspector_open != target_val {
                    self.toggle_inspector_open(cx);
                }
                Ok(format!("inspector_open={}", self.inspector_open))
            }
            DebugAction::SetInspectorCommitView { view } => {
                self.history_detail_open = true;
                self.inspector_open = true;
                self.inspector_commit_view = if view.eq_ignore_ascii_case("files") {
                    CommitInspectorView::Files
                } else {
                    CommitInspectorView::Details
                };
                cx.notify();
                Ok("updated inspector_commit_view".into())
            }
            DebugAction::SetChangesStashMode { enabled } => {
                self.changes_stash_mode = enabled;
                cx.notify();
                Ok(format!("changes_stash_mode={enabled}"))
            }
            DebugAction::ToggleFileView => {
                let Some(t) = self.current_target() else {
                    return Err("no_selected_target".into());
                };
                self.toggle_repo_file_view(&t.repository_id, cx);
                Ok("toggled file_view".into())
            }
            DebugAction::SetInput { field, value } => {
                self.debug_set_input_field(&field, value, window, cx)
            }
            DebugAction::ApplyThemePreset { id } => {
                let Some(preset) = THEME_PRESETS
                    .iter()
                    .find(|p| p.id.eq_ignore_ascii_case(&id) || p.name.eq_ignore_ascii_case(&id))
                else {
                    return Err(format!("unknown_theme_preset: {id}"));
                };
                self.apply_theme_preset(
                    preset.mode,
                    preset.name,
                    preset.accent_hex,
                    preset.bg_hex,
                    window,
                    cx,
                );
                Ok(format!("applied preset {}", preset.id))
            }
            DebugAction::ToggleTheme => {
                self.toggle_theme_polarity(cx);
                Ok("toggled theme polarity".into())
            }
            DebugAction::OpenCommitDrawer {
                commit_hash,
                file_path,
            } => self.debug_open_commit_drawer(commit_hash, file_path, window, cx),
            DebugAction::CloseCommitDrawer => {
                self.commit_drawer_file = None;
                cx.notify();
                Ok("closed commit drawer".into())
            }
            DebugAction::OpenDialog { kind } => self.debug_open_dialog(&kind, window, cx),
            DebugAction::CloseDialog => {
                window.close_all_dialogs(cx);
                cx.notify();
                Ok("closed all dialogs".into())
            }
            DebugAction::Quit => {
                self.request_force_quit(cx);
                Ok("quitting".into())
            }
            DebugAction::AddDirectory { .. } | DebugAction::Refresh => Ok("handled_async".into()),
        }
    }

    fn debug_set_surface(&mut self, raw: &str, cx: &mut Context<Self>) -> Result<String, String> {
        let s = match raw.to_ascii_lowercase().as_str() {
            "workspace" | "workspace_matrix" => ActiveMainSurface::WorkspaceMatrix,
            "repository" | "repo" | "workbench" => ActiveMainSurface::RepositoryWorkbench,
            "operations" | "ops" => ActiveMainSurface::Operations,
            "settings" => ActiveMainSurface::Settings,
            other => return Err(format!("unknown surface: {other}")),
        };
        self.set_main_surface(s, cx);
        Ok(format!("surface={s:?}"))
    }

    fn debug_set_ws_tab(&mut self, raw: &str, cx: &mut Context<Self>) -> Result<String, String> {
        let tab = match raw.to_ascii_lowercase().as_str() {
            "overview" => WorkspaceTabPreference::Overview,
            "repositories" | "repos" => WorkspaceTabPreference::Repositories,
            "activity" => WorkspaceTabPreference::Activity,
            "worktrees" => WorkspaceTabPreference::Worktrees,
            other => return Err(format!("unknown workspace tab: {other}")),
        };
        self.set_main_surface(ActiveMainSurface::WorkspaceMatrix, cx);
        self.set_workspace_tab(tab, cx);
        Ok(format!("workspace_tab={tab:?}"))
    }

    fn debug_set_repo_tab(
        &mut self,
        raw: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let tab = match raw.to_ascii_lowercase().as_str() {
            "overview" => RepoWorkbenchTab::Overview,
            "changes" => RepoWorkbenchTab::Changes,
            "history" => RepoWorkbenchTab::History,
            "branches" | "stashes" | "branches_and_stashes" => RepoWorkbenchTab::BranchesAndStashes,
            "worktrees" => RepoWorkbenchTab::Worktrees,
            other => return Err(format!("unknown repo tab: {other}")),
        };
        let Some(target) = self.current_target() else {
            return Err("no_selected_target".into());
        };
        self.surface = ActiveMainSurface::RepositoryWorkbench;
        self.switch_repo_tab(tab, target, window, cx);
        Ok(format!("repo_tab={tab:?}"))
    }

    fn debug_set_settings(&mut self, raw: &str, cx: &mut Context<Self>) -> Result<String, String> {
        let sec = match raw.to_ascii_lowercase().as_str() {
            "general" => SettingsSection::General,
            "appearance" | "theme" => SettingsSection::Appearance,
            "ai" => SettingsSection::Ai,
            "git" => SettingsSection::Git,
            "account" | "auth" => SettingsSection::Account,
            other => return Err(format!("unknown settings section: {other}")),
        };
        self.navigate_to_settings_section(sec, cx);
        Ok(format!("settings_section={sec:?}"))
    }

    fn debug_set_ops_filter(
        &mut self,
        raw: &str,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        self.operations_filter = match raw.to_ascii_lowercase().as_str() {
            "all" => OperationFilterTab::All,
            "active" => OperationFilterTab::Active,
            "failed" => OperationFilterTab::Failed,
            "completed" | "succeeded" => OperationFilterTab::Completed,
            other => return Err(format!("unknown operations filter: {other}")),
        };
        self.set_main_surface(ActiveMainSurface::Operations, cx);
        Ok(format!("operations_filter={:?}", self.operations_filter))
    }

    fn debug_set_facet(&mut self, raw: &str, cx: &mut Context<Self>) -> Result<String, String> {
        self.facet_filter = match raw.to_ascii_lowercase().as_str() {
            "all" => WorkspaceFacetFilter::All,
            "dirty" => WorkspaceFacetFilter::Dirty,
            "sync" | "needs_sync" => WorkspaceFacetFilter::NeedsSync,
            "conflict" | "conflicted" => WorkspaceFacetFilter::Conflicted,
            "multi_worktree" | "multi" | "linked" | "linked_worktrees" => {
                WorkspaceFacetFilter::LinkedWorktrees
            }
            other => return Err(format!("unknown facet filter: {other}")),
        };
        cx.notify();
        Ok(format!("facet_filter={:?}", self.facet_filter))
    }

    fn debug_select_target(
        &mut self,
        index: Option<usize>,
        repository_id: Option<String>,
        worktree_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let targets = self.runtime_snap.workspace.targets();
        let chosen = if let (Some(rid), Some(wid)) = (repository_id, worktree_id) {
            Some(RepositoryTarget {
                repository_id: rid,
                worktree_id: wid,
            })
        } else if let Some(ix) = index {
            targets.get(ix).cloned()
        } else {
            targets.first().cloned()
        };
        let Some(target) = chosen else {
            return Err("target_not_found".into());
        };
        let key = target.key();
        self.activate_repository_target(target, window, cx);
        Ok(format!("selected target {key}"))
    }

    fn debug_set_input_field(
        &mut self,
        field: &str,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        match field {
            "sidebar_search" => self
                .sidebar_search_input
                .update(cx, |s, cx| s.set_value(value, window, cx)),
            "changes_file_filter" => self
                .changes_file_filter_input
                .update(cx, |s, cx| s.set_value(value, window, cx)),
            "changes_diff_filter" => self
                .changes_diff_filter_input
                .update(cx, |s, cx| s.set_value(value, window, cx)),
            "commit_subject" => self
                .commit_subject_input
                .update(cx, |s, cx| s.set_value(value, window, cx)),
            "commit_body" => self
                .commit_body_input
                .update(cx, |s, cx| s.set_value(value, window, cx)),
            "history_keyword" => self
                .history_keyword_input
                .update(cx, |s, cx| s.set_value(value, window, cx)),
            "history_author" => self
                .history_author_input
                .update(cx, |s, cx| s.set_value(value, window, cx)),
            "history_path" => self
                .history_path_input
                .update(cx, |s, cx| s.set_value(value, window, cx)),
            other => return Err(format!("unknown input field: {other}")),
        }
        cx.notify();
        Ok(format!("set input {field}"))
    }

    fn debug_open_commit_drawer(
        &mut self,
        commit_hash: Option<String>,
        file_path: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let Some(target) = self.current_target() else {
            return Err("no_selected_target".into());
        };
        let hash = commit_hash
            .or_else(|| self.selected_commit_hash.clone())
            .or_else(|| self.history_rows.first().map(|r| r.commit.hash.clone()))
            .ok_or_else(|| "no_commit_available".to_string())?;
        let fp = file_path
            .or_else(|| {
                self.selected_commit_detail
                    .as_ref()
                    .and_then(|d| d.files.first().map(|f| f.path.clone()))
            })
            .unwrap_or_else(|| "README.md".into());
        self.history_detail_open = true;
        self.inspector_open = true;
        self.inspector_commit_view = CommitInspectorView::Files;
        self.open_commit_diff_drawer(target, hash, fp, window, cx);
        Ok("opened commit diff drawer".into())
    }

    fn debug_open_dialog(
        &mut self,
        kind: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        window.close_all_dialogs(cx);
        let target = self.current_target();
        let sample_file = target
            .as_ref()
            .and_then(|t| self.runtime_snap.snapshots.get(&t.key()))
            .and_then(|s| s.changes.first().map(|c| c.path.clone()))
            .unwrap_or_else(|| "README.md".into());
        let sample_hash = self
            .selected_commit_hash
            .clone()
            .or_else(|| self.history_rows.first().map(|r| r.commit.hash.clone()))
            .unwrap_or_else(|| "HEAD".into());

        match kind.to_ascii_lowercase().as_str() {
            "global_search" | "search" => self.open_quick_jump_dialog(window, cx),
            "diff_search" => self.open_diff_search(window, cx),
            "standalone_diff" => {
                let t = target.ok_or_else(|| "no_selected_target".to_string())?;
                self.open_standalone_diff_viewer(t, window, cx);
            }
            "clone_or_init" | "clone" => self.open_clone_or_init_dialog(window, cx),
            "create_workspace" => self.open_create_workspace_dialog(window, cx),
            "rename_workspace" => self.open_rename_workspace_dialog(window, cx),
            "tapd_keyword" | "tapd" => self.open_tapd_keyword_dialog(window, cx),
            "version_about" | "about" => self.open_version_about_dialog(window, cx),
            "branch_switch" => {
                let t = target.ok_or_else(|| "no_selected_target".to_string())?;
                self.open_branch_switch_dialog(t, window, cx);
            }
            "repo_management" | "remotes_tags" => {
                let t = target.ok_or_else(|| "no_selected_target".to_string())?;
                self.open_repository_management_dialog(t, window, cx);
            }
            "create_stash" => {
                let t = target.ok_or_else(|| "no_selected_target".to_string())?;
                self.open_create_stash_dialog(t, window, cx);
            }
            "create_tag" => {
                let t = target.ok_or_else(|| "no_selected_target".to_string())?;
                self.open_create_tag_dialog(t, None, window, cx);
            }
            "ignore" => {
                let t = target.ok_or_else(|| "no_selected_target".to_string())?;
                self.open_ignore_dialog(t, sample_file, window, cx);
            }
            "file_history" => {
                let t = target.ok_or_else(|| "no_selected_target".to_string())?;
                self.open_file_history_dialog(t, sample_file, window, cx);
            }
            "history_reset" => {
                let t = target.ok_or_else(|| "no_selected_target".to_string())?;
                self.open_history_operation_dialog(
                    HistoryOpDialogKind::Reset,
                    t,
                    sample_hash,
                    false,
                    window,
                    cx,
                );
            }
            "history_cherry_pick" => {
                let t = target.ok_or_else(|| "no_selected_target".to_string())?;
                self.open_history_operation_dialog(
                    HistoryOpDialogKind::CherryPick,
                    t,
                    sample_hash,
                    false,
                    window,
                    cx,
                );
            }
            "history_revert" => {
                let t = target.ok_or_else(|| "no_selected_target".to_string())?;
                self.open_history_operation_dialog(
                    HistoryOpDialogKind::Revert,
                    t,
                    sample_hash,
                    false,
                    window,
                    cx,
                );
            }
            "create_branch" => {
                let t = target.ok_or_else(|| "no_selected_target".to_string())?;
                self.open_create_branch_dialog(t, None, window, cx);
            }
            "create_worktree" => {
                let t = target.ok_or_else(|| "no_selected_target".to_string())?;
                self.open_create_worktree_dialog(t.repository_id, window, cx);
            }
            "lock_worktree" => {
                let t = target.ok_or_else(|| "no_selected_target".to_string())?;
                self.open_lock_worktree_dialog(t, window, cx);
            }
            other => return Err(format!("unknown dialog kind: {other}")),
        }
        Ok(format!("opened dialog {kind}"))
    }
}

fn build_debug_palette(p: GitNestPalette, preset_name: &str) -> DebugPaletteSnapshot {
    DebugPaletteSnapshot {
        is_dark: p.canvas.l < 0.5,
        preset_name: preset_name.to_string(),
        titlebar: hsla_to_hex(p.titlebar),
        rail: hsla_to_hex(p.rail),
        sidebar: hsla_to_hex(p.sidebar),
        canvas: hsla_to_hex(p.canvas),
        surface: hsla_to_hex(p.surface),
        surface2: hsla_to_hex(p.surface_2),
        surface3: hsla_to_hex(p.surface_3),
        surface_hover: hsla_to_hex(p.surface_hover),
        border: hsla_to_hex(p.border),
        border_soft: hsla_to_hex(p.border_soft),
        text: hsla_to_hex(p.text),
        text_soft: hsla_to_hex(p.text_soft),
        muted: hsla_to_hex(p.muted),
        accent: hsla_to_hex(p.accent),
        on_accent: hsla_to_hex(p.on_accent),
        blue: hsla_to_hex(p.blue),
        green: hsla_to_hex(p.green),
        yellow: hsla_to_hex(p.yellow),
        red: hsla_to_hex(p.red),
    }
}
