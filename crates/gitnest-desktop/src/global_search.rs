use crate::app::{
    ActiveMainSurface, GitNestApp, RepoWorkbenchTab, SelectedChangeEntry, SettingsSection,
};
use crate::icons::{
    icon_download, icon_file_code, icon_grid, icon_operations, icon_refresh, icon_repository,
    icon_search, icon_settings, icon_sun,
};
use crate::theme::GitNestPalette;
use crate::ui_primitives::CONTROL_H_LARGE;
use gitnest_core::{
    ChangedPath, GitNestCommand, LastContentView, RepositoryStatusSnapshot,
    RepositoryTabPreference, RepositoryTarget, StagingSection, Workspace,
};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _,
    input::{Input, InputEvent, InputState},
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub const GLOBAL_SEARCH_PLACEHOLDER: &str = "搜索仓库、变更文件、分支或命令…";
const MAX_CHANGE_RESULTS: usize = 20;
const MAX_REPOSITORY_RESULTS: usize = 12;
const MAX_CONCURRENT_CHANGE_READS: usize = 4;
const GROUP_HEADER_H: f32 = 28.0;
const RESULT_ROW_H: f32 = 40.0;
const RESULTS_PAD_Y: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchChangeMode {
    Staged,
    Unstaged,
    Untracked,
}

impl SearchChangeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Staged => "staged",
            Self::Unstaged => "unstaged",
            Self::Untracked => "untracked",
        }
    }

    pub fn to_staging_section(self, is_conflicted: bool) -> StagingSection {
        if is_conflicted {
            return StagingSection::Conflicted;
        }
        match self {
            Self::Staged => StagingSection::Staged,
            Self::Unstaged => StagingSection::Unstaged,
            Self::Untracked => StagingSection::Untracked,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchCommandAction {
    NavigateWorkspace,
    NavigateRepository,
    NavigateOperations,
    NavigateSettings,
    RefreshWorkspace,
    FetchAll,
    ToggleTheme,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlobalSearchResultKind {
    Change,
    Repository,
    Command,
}

impl GlobalSearchResultKind {
    pub fn group_label(self) -> &'static str {
        match self {
            Self::Change => "变更文件",
            Self::Repository => "仓库与 Worktree",
            Self::Command => "命令",
        }
    }
}

#[derive(Debug, Clone)]
pub enum GlobalSearchResult {
    Change {
        id: String,
        title: String,
        subtitle: String,
        status: String,
        target: RepositoryTarget,
        worktree_path: String,
        path: String,
        original_path: Option<String>,
        is_conflicted: bool,
        mode: SearchChangeMode,
        searchable: OnceLock<String>,
    },
    Repository {
        id: String,
        title: String,
        subtitle: String,
        status: String,
        target: RepositoryTarget,
        worktree_path: String,
        searchable: OnceLock<String>,
    },
    Command {
        id: &'static str,
        title: &'static str,
        subtitle: &'static str,
        action: SearchCommandAction,
        searchable: OnceLock<String>,
    },
}

impl GlobalSearchResult {
    pub fn id(&self) -> &str {
        match self {
            Self::Change { id, .. } | Self::Repository { id, .. } => id.as_str(),
            Self::Command { id, .. } => id,
        }
    }

    pub fn kind(&self) -> GlobalSearchResultKind {
        match self {
            Self::Change { .. } => GlobalSearchResultKind::Change,
            Self::Repository { .. } => GlobalSearchResultKind::Repository,
            Self::Command { .. } => GlobalSearchResultKind::Command,
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Self::Change { title, .. } | Self::Repository { title, .. } => title.as_str(),
            Self::Command { title, .. } => title,
        }
    }

    pub fn subtitle(&self) -> &str {
        match self {
            Self::Change { subtitle, .. } | Self::Repository { subtitle, .. } => subtitle.as_str(),
            Self::Command { subtitle, .. } => subtitle,
        }
    }

    pub fn status(&self) -> Option<&str> {
        match self {
            Self::Change { status, .. } | Self::Repository { status, .. } => Some(status.as_str()),
            Self::Command { .. } => None,
        }
    }

    pub fn icon(&self) -> Icon {
        match self {
            Self::Change { .. } => icon_file_code(),
            Self::Repository { .. } => icon_repository(),
            Self::Command { action, .. } => match action {
                SearchCommandAction::NavigateWorkspace => icon_grid(),
                SearchCommandAction::NavigateRepository => icon_repository(),
                SearchCommandAction::NavigateOperations => icon_operations(),
                SearchCommandAction::NavigateSettings => icon_settings(),
                SearchCommandAction::RefreshWorkspace => icon_refresh(),
                SearchCommandAction::FetchAll => icon_download(),
                SearchCommandAction::ToggleTheme => icon_sun(),
            },
        }
    }

    pub fn matches_normalized(&self, normalized_query: &str) -> bool {
        if normalized_query.is_empty() {
            return true;
        }
        let hay = match self {
            Self::Change {
                title,
                subtitle,
                status,
                worktree_path,
                path,
                original_path,
                mode,
                searchable,
                ..
            } => searchable.get_or_init(|| {
                let full_new = join_search_path(worktree_path, path);
                let full_orig = original_path
                    .as_deref()
                    .map(|orig| join_search_path(worktree_path, orig))
                    .unwrap_or_default();
                let orig_rel = original_path.as_deref().unwrap_or_default();
                let mode_str = mode.as_str();
                normalize_search_text(&format!(
                    "{title} {subtitle} {status} {orig_rel} {mode_str} {full_new} {full_orig}"
                ))
            }),
            Self::Repository {
                title,
                subtitle,
                status,
                searchable,
                ..
            } => searchable
                .get_or_init(|| normalize_search_text(&format!("{title} {subtitle} {status}"))),
            Self::Command {
                title,
                subtitle,
                searchable,
                ..
            } => searchable.get_or_init(|| normalize_search_text(&format!("{title} {subtitle}"))),
        };
        hay.contains(normalized_query)
    }
}

pub fn normalize_search_text(value: &str) -> String {
    let mut s = value.trim().to_lowercase().replace('\\', "/");
    let trimmed = s.trim_start_matches('/');
    if trimmed.len() < s.len() {
        let b = trimmed.as_bytes();
        if b.len() >= 3 && b[0].is_ascii_lowercase() && b[1] == b':' && b[2] == b'/' {
            s = trimmed.to_string();
        }
    }
    s
}

pub fn join_search_path(worktree_path: &str, relative_path: &str) -> String {
    let left = worktree_path.trim_end_matches(['/', '\\']);
    let right = relative_path.trim_start_matches(['/', '\\']);
    format!("{left}/{right}")
}

pub fn format_target_status(snap: Option<&RepositoryStatusSnapshot>) -> String {
    let Some(s) = snap else {
        return "未读取".into();
    };
    if s.error.is_some() {
        return "读取失败".into();
    }
    let changes = s.total_changes();
    if changes > 0 {
        return format!("{changes} 项变更");
    }
    let mut sync = Vec::with_capacity(2);
    if s.ahead > 0 {
        sync.push(format!("↑{}", s.ahead));
    }
    if s.behind > 0 {
        sync.push(format!("↓{}", s.behind));
    }
    if !sync.is_empty() {
        return sync.join(" ");
    }
    if s.refresh_pending || s.stale {
        return "待刷新".into();
    }
    "干净".into()
}

pub fn format_change_status(c: &ChangedPath, mode: SearchChangeMode) -> String {
    let label = match mode {
        SearchChangeMode::Staged => "已暂存",
        SearchChangeMode::Untracked => "未跟踪",
        SearchChangeMode::Unstaged => "未暂存",
    };
    let stats = match mode {
        SearchChangeMode::Staged => c.section_line_stats(true),
        SearchChangeMode::Unstaged => c.section_line_stats(false),
        SearchChangeMode::Untracked => c.additions.zip(c.deletions),
    };
    if let Some((add, del)) = stats {
        format!("{label} · +{add} −{del}")
    } else {
        label.into()
    }
}

pub fn build_repository_results(
    ws: Option<&Workspace>,
    snapshots: &HashMap<String, RepositoryStatusSnapshot>,
) -> Vec<GlobalSearchResult> {
    let Some(ws) = ws else {
        return Vec::new();
    };
    let mut repos_by_id = HashMap::with_capacity(ws.repositories.len());
    for repo in &ws.repositories {
        repos_by_id.entry(repo.id.as_str()).or_insert(repo);
    }
    let mut wts_by_id = HashMap::with_capacity(ws.worktrees.len());
    for wt in &ws.worktrees {
        wts_by_id.entry(wt.id.as_str()).or_insert(wt);
    }
    ws.targets()
        .into_iter()
        .map(|target| {
            let repo = repos_by_id.get(target.repository_id.as_str()).copied();
            let wt = wts_by_id.get(target.worktree_id.as_str()).copied();
            let snap = snapshots.get(&target.key());
            let repo_name = repo
                .map(|r| r.name.as_str())
                .unwrap_or(target.repository_id.as_str());
            let title = match wt.map(|w| w.name.as_str()) {
                Some(wn) if !wn.is_empty() && wn != repo_name => format!("{repo_name} / {wn}"),
                _ => repo_name.to_string(),
            };
            let branch = snap
                .and_then(|s| s.branch.clone())
                .or_else(|| wt.and_then(|w| w.branch.clone()))
                .unwrap_or_else(|| {
                    if wt.is_some_and(|w| w.is_detached) {
                        "detached".into()
                    } else {
                        "未知分支".into()
                    }
                });
            let path = wt
                .map(|w| w.path.clone())
                .unwrap_or_else(|| target.worktree_id.clone());
            let subtitle = format!("{branch} · {path}");
            let status = format_target_status(snap);
            let id = format!("repository:{}:{}", target.repository_id, target.worktree_id);
            GlobalSearchResult::Repository {
                id,
                title,
                subtitle,
                status,
                target,
                worktree_path: path,
                searchable: OnceLock::new(),
            }
        })
        .collect()
}

fn expand_viewer_modes(c: &ChangedPath) -> Vec<SearchChangeMode> {
    if c.is_untracked() {
        return vec![SearchChangeMode::Untracked];
    }
    let mut modes = Vec::with_capacity(2);
    if c.index_status != "." && c.index_status != "?" {
        modes.push(SearchChangeMode::Staged);
    }
    if c.worktree_status != "." && c.worktree_status != "?" {
        modes.push(SearchChangeMode::Unstaged);
    }
    modes
}

pub fn build_change_results(
    repository_results: &[GlobalSearchResult],
    indexed_changes: &[(RepositoryTarget, Vec<ChangedPath>)],
) -> Vec<GlobalSearchResult> {
    let mut repo_by_key = HashMap::with_capacity(repository_results.len());
    for item in repository_results {
        if let GlobalSearchResult::Repository { target, .. } = item {
            repo_by_key.entry(target.key()).or_insert(item);
        }
    }
    let mut out = Vec::new();
    for (target, changes) in indexed_changes {
        let Some(GlobalSearchResult::Repository {
            id: repo_res_id,
            title: repo_title,
            subtitle: repo_sub,
            target: repo_target,
            worktree_path,
            ..
        }) = repo_by_key.get(&target.key()).copied()
        else {
            continue;
        };
        let mut staged = Vec::new();
        let mut unstaged = Vec::new();
        let mut untracked = Vec::new();
        for c in changes {
            for mode in expand_viewer_modes(c) {
                let bucket = match mode {
                    SearchChangeMode::Staged => &mut staged,
                    SearchChangeMode::Unstaged => &mut unstaged,
                    SearchChangeMode::Untracked => &mut untracked,
                };
                bucket.push((c, mode));
            }
        }
        for (c, mode) in staged.into_iter().chain(unstaged).chain(untracked) {
            let mode_str = mode.as_str();
            out.push(GlobalSearchResult::Change {
                id: format!("change:{repo_res_id}:{mode_str}\u{0001}{}", c.path),
                title: c.path.clone(),
                subtitle: format!("{repo_title} · {repo_sub}"),
                status: format_change_status(c, mode),
                target: repo_target.clone(),
                worktree_path: worktree_path.clone(),
                path: c.path.clone(),
                original_path: c.original_path.clone(),
                is_conflicted: c.is_conflicted(),
                mode,
                searchable: OnceLock::new(),
            });
        }
    }
    out.sort_by(|a, b| {
        a.subtitle()
            .cmp(b.subtitle())
            .then_with(|| a.title().cmp(b.title()))
            .then_with(|| {
                let ma = match a {
                    GlobalSearchResult::Change { mode, .. } => mode.as_str(),
                    _ => "",
                };
                let mb = match b {
                    GlobalSearchResult::Change { mode, .. } => mode.as_str(),
                    _ => "",
                };
                ma.cmp(mb)
            })
    });
    out
}

pub fn build_command_results(
    has_selected_target: bool,
    has_repositories: bool,
) -> Vec<GlobalSearchResult> {
    let mut cmds = Vec::with_capacity(7);
    cmds.push(GlobalSearchResult::Command {
        id: "command:workspace",
        title: "打开 Workspace 总览",
        subtitle: "查看全部仓库状态",
        action: SearchCommandAction::NavigateWorkspace,
        searchable: OnceLock::new(),
    });
    if has_selected_target {
        cmds.push(GlobalSearchResult::Command {
            id: "command:repository",
            title: "打开当前仓库",
            subtitle: "查看所选仓库的状态、变更与历史",
            action: SearchCommandAction::NavigateRepository,
            searchable: OnceLock::new(),
        });
    }
    cmds.push(GlobalSearchResult::Command {
        id: "command:operations",
        title: "打开操作中心",
        subtitle: "查看批量 Git 操作进度",
        action: SearchCommandAction::NavigateOperations,
        searchable: OnceLock::new(),
    });
    cmds.push(GlobalSearchResult::Command {
        id: "command:settings",
        title: "打开设置",
        subtitle: "账号、Git 与终端配置",
        action: SearchCommandAction::NavigateSettings,
        searchable: OnceLock::new(),
    });
    cmds.push(GlobalSearchResult::Command {
        id: "command:refresh",
        title: "重新扫描 Workspace",
        subtitle: "重新读取仓库状态",
        action: SearchCommandAction::RefreshWorkspace,
        searchable: OnceLock::new(),
    });
    if has_repositories {
        cmds.push(GlobalSearchResult::Command {
            id: "command:fetch-all",
            title: "Fetch 全部仓库",
            subtitle: "获取 Workspace 中所有远程引用",
            action: SearchCommandAction::FetchAll,
            searchable: OnceLock::new(),
        });
    }
    cmds.push(GlobalSearchResult::Command {
        id: "command:theme",
        title: "切换深色 / 浅色主题",
        subtitle: "修改当前界面外观",
        action: SearchCommandAction::ToggleTheme,
        searchable: OnceLock::new(),
    });
    cmds
}

fn take_matching_results(
    candidates: &[GlobalSearchResult],
    normalized_query: &str,
    limit: usize,
) -> Vec<GlobalSearchResult> {
    let mut out = Vec::with_capacity(limit.min(candidates.len()));
    for item in candidates {
        if item.matches_normalized(normalized_query) {
            out.push(item.clone());
            if out.len() == limit {
                break;
            }
        }
    }
    out
}

pub fn filter_global_search_results(
    change_candidates: &[GlobalSearchResult],
    repository_candidates: &[GlobalSearchResult],
    command_candidates: &[GlobalSearchResult],
    raw_query: &str,
) -> (String, Vec<GlobalSearchResult>) {
    let normalized = normalize_search_text(raw_query);
    let changes = if normalized.is_empty() {
        Vec::new()
    } else {
        take_matching_results(change_candidates, &normalized, MAX_CHANGE_RESULTS)
    };
    let repos = take_matching_results(repository_candidates, &normalized, MAX_REPOSITORY_RESULTS);
    let commands: Vec<GlobalSearchResult> = command_candidates
        .iter()
        .filter(|c| c.matches_normalized(&normalized))
        .cloned()
        .collect();

    let mut combined = Vec::with_capacity(changes.len() + repos.len() + commands.len());
    combined.extend(changes);
    combined.extend(repos);
    combined.extend(commands);
    (normalized, combined)
}

pub fn resolve_selected_index(results: &[GlobalSearchResult], selected_id: Option<&str>) -> usize {
    if let Some(sel) = selected_id
        && let Some(pos) = results.iter().position(|r| r.id() == sel)
    {
        return pos;
    }
    0
}

pub fn step_selected_index(len: usize, current_ix: usize, delta: i32) -> usize {
    if len == 0 {
        return 0;
    }
    if delta > 0 {
        (current_ix + 1).min(len - 1)
    } else if current_ix == 0 {
        len - 1
    } else {
        current_ix - 1
    }
}

pub fn should_show_global_search_skeleton(
    normalized_query: &str,
    changes_loading: bool,
    changes_loaded: bool,
    results_len: usize,
) -> bool {
    !normalized_query.is_empty() && changes_loading && !changes_loaded && results_len == 0
}

pub fn resolve_global_search_empty_copy(
    normalized_query: &str,
    failed_change_target_count: usize,
) -> String {
    if normalized_query.is_empty() {
        "当前 Workspace 暂无可搜索内容。".into()
    } else if failed_change_target_count > 0 {
        format!(
            "已读取的仓库中没有匹配结果；{failed_change_target_count} 个仓库的变更文件未能读取。"
        )
    } else {
        "没有匹配的仓库、变更文件或命令。".into()
    }
}

pub fn resolve_global_search_index_status(
    normalized_query: &str,
    changes_loaded: bool,
    results_len: usize,
    changes_loading: bool,
    failed_change_target_count: usize,
) -> Option<(bool, String)> {
    if normalized_query.is_empty()
        || (!changes_loaded && results_len == 0)
        || (!changes_loading && failed_change_target_count == 0)
    {
        return None;
    }
    let is_warning = failed_change_target_count > 0;
    let text = if changes_loading {
        "正在继续读取其他有变更仓库…".into()
    } else {
        format!("{failed_change_target_count} 个仓库的变更文件未能读取。")
    };
    Some((is_warning, text))
}

pub fn compute_result_row_offset(results: &[GlobalSearchResult], target_ix: usize) -> (f32, f32) {
    let mut y = RESULTS_PAD_Y;
    for (ix, item) in results.iter().enumerate() {
        if ix == 0 || item.kind() != results[ix - 1].kind() {
            y += GROUP_HEADER_H;
        }
        if ix == target_ix {
            return (y, y + RESULT_ROW_H);
        }
        y += RESULT_ROW_H;
    }
    (y, y + RESULT_ROW_H)
}

pub fn compute_scroll_into_view_y(
    current_scroll_top: f32,
    viewport_h: f32,
    item_top: f32,
    item_bottom: f32,
) -> f32 {
    if viewport_h <= 1.0 {
        return current_scroll_top.max(0.0);
    }
    let padded_top = (item_top - RESULTS_PAD_Y).max(0.0);
    let padded_bottom = item_bottom + RESULTS_PAD_Y;
    if padded_top < current_scroll_top {
        padded_top
    } else if padded_bottom > current_scroll_top + viewport_h {
        (padded_bottom - viewport_h).max(0.0)
    } else {
        current_scroll_top.max(0.0)
    }
}

#[derive(Debug, Clone)]
pub struct CachedTargetChanges {
    pub revision: String,
    pub changes: Option<Vec<ChangedPath>>,
}

#[derive(Debug, Clone)]
struct TargetLoadPlan {
    key: String,
    revision: String,
    skip_read: bool,
    target: RepositoryTarget,
    worktree_path: Option<PathBuf>,
}

pub struct GlobalSearchUiState {
    pub selected_result_id: Option<String>,
    pub scroll_handle: ScrollHandle,
    pub ignore_backdrop_click: Cell<bool>,
    pub backdrop_pressed_outside: Cell<bool>,
    pub cached_workspace_id: String,
    pub active_scope_key: String,
    pub cache: HashMap<String, CachedTargetChanges>,
    pub indexed_changes: Vec<(RepositoryTarget, Vec<ChangedPath>)>,
    pub changes_loading: bool,
    pub changes_loaded: bool,
    pub failed_target_count: usize,
    pub generation: u64,
    pub test_read_delay_ms: u64,
    pub(crate) _index_task: Option<Task<()>>,
}

impl GlobalSearchUiState {
    pub fn new(
        quick_jump_input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<GitNestApp>,
    ) -> (Self, Vec<Subscription>) {
        let sub = cx.subscribe_in(
            quick_jump_input,
            window,
            |app, _, ev: &InputEvent, win, cx| match ev {
                InputEvent::Change => {
                    if app.global_search_open {
                        let (_, res) = app.current_global_search_results(cx);
                        app.gs_ui.selected_result_id = res.first().map(|r| r.id().to_string());
                        app.gs_ui.scroll_handle.set_offset(point(px(0.), px(0.)));
                        cx.notify();
                    }
                }
                InputEvent::PressEnter { .. } => {
                    if app.global_search_open {
                        app.activate_selected_global_search_result(win, cx);
                    }
                }
                _ => {}
            },
        );
        (
            Self {
                selected_result_id: None,
                scroll_handle: ScrollHandle::new(),
                ignore_backdrop_click: Cell::new(false),
                backdrop_pressed_outside: Cell::new(false),
                cached_workspace_id: String::new(),
                active_scope_key: String::new(),
                cache: HashMap::new(),
                indexed_changes: Vec::new(),
                changes_loading: false,
                changes_loaded: false,
                failed_target_count: 0,
                generation: 0,
                test_read_delay_ms: std::env::var("GITNEST_GLOBAL_SEARCH_READ_DELAY_MS")
                    .ok()
                    .and_then(|v| v.trim().parse::<u64>().ok())
                    .unwrap_or(0),
                _index_task: None,
            },
            vec![sub],
        )
    }

    pub fn cancel_indexing(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self._index_task = None;
        self.active_scope_key.clear();
        self.changes_loading = false;
    }

    pub fn reset_for_workspace(&mut self, workspace_id: &str) {
        self.cancel_indexing();
        if self.cached_workspace_id != workspace_id {
            self.cached_workspace_id = workspace_id.to_string();
            self.cache.clear();
            self.indexed_changes.clear();
            self.changes_loaded = false;
            self.failed_target_count = 0;
        }
    }
}

fn snapshot_content_revision(snap: Option<&RepositoryStatusSnapshot>) -> String {
    let Some(s) = snap else {
        return "unloaded".into();
    };
    format!(
        "{}:{}:{}:{}:{}:{}:{}:{}:{}:{}",
        s.head,
        s.branch.as_deref().unwrap_or(""),
        s.staged,
        s.unstaged,
        s.untracked,
        s.conflicted,
        s.stale,
        s.refresh_pending,
        s.error.as_deref().unwrap_or(""),
        s.changes_revision.as_deref().unwrap_or(""),
    )
}

impl GitNestApp {
    pub fn open_quick_jump_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.global_search_open = true;
        self.gs_ui.ignore_backdrop_click.set(false);
        self.gs_ui.backdrop_pressed_outside.set(false);
        self.gs_ui.scroll_handle.set_offset(point(px(0.), px(0.)));
        self.quick_jump_input.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        self.sync_global_search_index(window, cx);
        let (_, res) = self.current_global_search_results(cx);
        self.gs_ui.selected_result_id = res.first().map(|r| r.id().to_string());
        cx.notify();
    }

    pub fn close_global_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.global_search_open {
            return;
        }
        self.global_search_open = false;
        self.gs_ui.ignore_backdrop_click.set(false);
        self.gs_ui.backdrop_pressed_outside.set(false);
        self.gs_ui.cancel_indexing();
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    fn effective_global_search_workspace(&self) -> Option<&Workspace> {
        let ws = &self.runtime_snap.workspace;
        if ws.roots().is_empty() && ws.repositories.is_empty() && ws.worktrees.is_empty() {
            None
        } else {
            Some(ws)
        }
    }

    pub fn current_global_search_results(&self, cx: &App) -> (String, Vec<GlobalSearchResult>) {
        let ws_opt = self.effective_global_search_workspace();
        let repo_results = build_repository_results(ws_opt, &self.runtime_snap.snapshots);
        let change_results = build_change_results(&repo_results, &self.gs_ui.indexed_changes);
        let has_selected = ws_opt.is_some_and(|w| w.selected_target.is_some());
        let cmd_results = build_command_results(has_selected, !repo_results.is_empty());
        let raw_q = self.quick_jump_input.read(cx).value().to_string();
        filter_global_search_results(&change_results, &repo_results, &cmd_results, &raw_q)
    }

    fn scroll_global_search_index_into_view(
        &self,
        results: &[GlobalSearchResult],
        selected_ix: usize,
    ) {
        if results.is_empty() {
            return;
        }
        let vp_h = f32::from(self.gs_ui.scroll_handle.bounds().size.height);
        let effective_vp_h = if vp_h > 1.0 { vp_h } else { 420.0 };
        let cur_top = (-f32::from(self.gs_ui.scroll_handle.offset().y)).max(0.0);
        let (item_top, item_bottom) = compute_result_row_offset(results, selected_ix);
        let next_top = compute_scroll_into_view_y(cur_top, effective_vp_h, item_top, item_bottom);
        if (next_top - cur_top).abs() > 0.5 {
            self.gs_ui
                .scroll_handle
                .set_offset(point(px(0.), px(-next_top)));
        }
    }

    pub fn step_global_search_selection(
        &mut self,
        delta: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.global_search_open {
            return;
        }
        let (_, results) = self.current_global_search_results(cx);
        if !results.is_empty() {
            let cur_ix = resolve_selected_index(&results, self.gs_ui.selected_result_id.as_deref());
            let next_ix = step_selected_index(results.len(), cur_ix, delta);
            self.gs_ui.selected_result_id = Some(results[next_ix].id().to_string());
            self.scroll_global_search_index_into_view(&results, next_ix);
        }
        self.quick_jump_input
            .update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    pub fn activate_selected_global_search_result(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.global_search_open {
            return;
        }
        let (_, results) = self.current_global_search_results(cx);
        if results.is_empty() {
            return;
        }
        let ix = resolve_selected_index(&results, self.gs_ui.selected_result_id.as_deref());
        let chosen = results[ix].clone();
        self.activate_global_search_result(chosen, window, cx);
    }

    pub fn activate_global_search_result(
        &mut self,
        result: GlobalSearchResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_global_search(window, cx);
        match result {
            GlobalSearchResult::Change {
                target,
                path,
                is_conflicted,
                mode,
                ..
            } => {
                let section = mode.to_staging_section(is_conflicted);
                self.open_change_from_global_search(target, path, section, window, cx);
            }
            GlobalSearchResult::Repository { target, .. } => {
                self.activate_repository_target(target, window, cx);
            }
            GlobalSearchResult::Command { action, .. } => match action {
                SearchCommandAction::NavigateWorkspace => {
                    self.set_main_surface(ActiveMainSurface::WorkspaceMatrix, cx);
                }
                SearchCommandAction::NavigateRepository => {
                    self.set_main_surface(ActiveMainSurface::RepositoryWorkbench, cx);
                }
                SearchCommandAction::NavigateOperations => {
                    self.set_main_surface(ActiveMainSurface::Operations, cx);
                }
                SearchCommandAction::NavigateSettings => {
                    self.navigate_to_settings_section(SettingsSection::General, cx);
                }
                SearchCommandAction::RefreshWorkspace => {
                    self.trigger_manual_refresh(window, cx);
                }
                SearchCommandAction::FetchAll => {
                    let targets = self.runtime_snap.workspace.targets();
                    let prune = self.runtime_snap.settings.git.prune_on_fetch;
                    if !targets.is_empty() {
                        self.request_command_with_preflight(
                            GitNestCommand::BatchFetch {
                                targets,
                                remote: None,
                                prune,
                            },
                            window,
                            cx,
                        );
                    }
                }
                SearchCommandAction::ToggleTheme => {
                    self.toggle_theme_polarity(cx);
                }
            },
        }
    }

    fn open_change_from_global_search(
        &mut self,
        target: RepositoryTarget,
        path: String,
        section: StagingSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.changes_stash_mode = false;
        self.file_content_matches.clear();
        self.changes_file_filter_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.diff_collapsed_sections.remove(&section);
        self.expand_tree_ancestors_for_change(&target.repository_id, section, &path);

        self.repo_tab = RepoWorkbenchTab::Changes;
        self.activate_repository_target(target.clone(), window, cx);
        if self.repo_tab != RepoWorkbenchTab::Changes {
            self.repo_tab = RepoWorkbenchTab::Changes;
            let mut next = self.runtime_snap.settings.clone();
            next.navigation.last_content_view = LastContentView::Repository;
            next.navigation.repository_tab = RepositoryTabPreference::Changes;
            let _ = self.runtime.update_settings(next, None);
            self.runtime_snap = self.runtime.snapshot();
        }
        self.diff_collapsed_sections.remove(&section);
        self.expand_tree_ancestors_for_change(&target.repository_id, section, &path);
        self.select_change_file(target, SelectedChangeEntry { path, section }, window, cx);
    }

    fn expand_tree_ancestors_for_change(
        &mut self,
        repository_id: &str,
        section: StagingSection,
        file_path: &str,
    ) {
        let tree_directories_collapsed = self
            .runtime_snap
            .settings
            .repository_file_browsing
            .get(repository_id)
            .map(|fp| fp.tree_directories_collapsed)
            .unwrap_or(self.runtime_snap.settings.diff.tree_directories_collapsed);
        let norm = file_path.replace('\\', "/");
        let parts: Vec<&str> = norm.split('/').filter(|s| !s.is_empty()).collect();
        if parts.len() <= 1 {
            return;
        }
        let mut prefix = String::new();
        for seg in &parts[..parts.len() - 1] {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(seg);
            let key = format!("{section:?}:{prefix}");
            if tree_directories_collapsed {
                self.tree_collapsed_dirs.insert(key);
            } else {
                self.tree_collapsed_dirs.remove(&key);
            }
        }
    }

    pub fn sync_global_search_index(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ws_id = self.runtime_snap.workspace.id.clone();
        if self.gs_ui.cached_workspace_id != ws_id {
            self.gs_ui.reset_for_workspace(&ws_id);
        }
        if !self.global_search_open {
            if self.gs_ui.changes_loading || self.gs_ui._index_task.is_some() {
                self.gs_ui.cancel_indexing();
            }
            return;
        }
        let Some(ws) = self.effective_global_search_workspace().cloned() else {
            self.gs_ui.cancel_indexing();
            self.gs_ui.indexed_changes.clear();
            self.gs_ui.changes_loaded = true;
            self.gs_ui.failed_target_count = 0;
            return;
        };

        let plans = self.build_global_search_load_plans(&ws);
        let sig = plans
            .iter()
            .map(|p| format!("{}\0{}\0{}", p.key, p.revision, p.skip_read))
            .collect::<Vec<_>>()
            .join("\x01");
        let scope_key = format!("{}\x02{sig}", ws.id);
        if self.gs_ui.active_scope_key == scope_key {
            return;
        }
        self.start_global_search_index_plans(scope_key, plans, window, cx);
    }

    fn build_global_search_load_plans(&self, ws: &Workspace) -> Vec<TargetLoadPlan> {
        let mut wts_by_id = HashMap::with_capacity(ws.worktrees.len());
        for wt in &ws.worktrees {
            wts_by_id.entry(wt.id.as_str()).or_insert(wt);
        }
        ws.targets()
            .into_iter()
            .map(|target| {
                let wt = wts_by_id.get(target.worktree_id.as_str()).copied();
                let wt_path_str = wt.map(|w| w.path.as_str()).unwrap_or("");
                let snap = self.runtime_snap.snapshots.get(&target.key());
                let fresh_and_clean =
                    snap.is_some_and(|s| s.error.is_none() && !s.stale && s.total_changes() == 0);
                TargetLoadPlan {
                    key: format!(
                        "{}\0{}\0{}\0{}",
                        ws.id, target.repository_id, target.worktree_id, wt_path_str
                    ),
                    revision: snapshot_content_revision(snap),
                    skip_read: fresh_and_clean,
                    target,
                    worktree_path: wt.map(|w| PathBuf::from(&w.path)),
                }
            })
            .collect()
    }

    fn publish_cached_global_search_changes(&mut self, plans: &[TargetLoadPlan], cx: &App) {
        let mut next_changes = Vec::new();
        let mut all_present = true;
        for plan in plans {
            if let Some(entry) = self.gs_ui.cache.get(&plan.key) {
                if let Some(ch) = &entry.changes
                    && !ch.is_empty()
                {
                    next_changes.push((plan.target.clone(), ch.clone()));
                }
            } else {
                all_present = false;
            }
        }
        self.gs_ui.indexed_changes = next_changes;
        self.gs_ui.changes_loaded = all_present;
        let (_, results) = self.current_global_search_results(cx);
        if !results.is_empty() {
            let ix = resolve_selected_index(&results, self.gs_ui.selected_result_id.as_deref());
            if self.gs_ui.selected_result_id.is_some() {
                self.scroll_global_search_index_into_view(&results, ix);
            }
        }
    }

    fn start_global_search_index_plans(
        &mut self,
        scope_key: String,
        plans: Vec<TargetLoadPlan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.gs_ui.generation = self.gs_ui.generation.wrapping_add(1);
        let generation = self.gs_ui.generation;
        self.gs_ui.active_scope_key = scope_key;

        let desired: HashSet<String> = plans.iter().map(|p| p.key.clone()).collect();
        self.gs_ui.cache.retain(|k, _| desired.contains(k));
        for plan in &plans {
            if plan.skip_read {
                self.gs_ui.cache.insert(
                    plan.key.clone(),
                    CachedTargetChanges {
                        revision: plan.revision.clone(),
                        changes: Some(Vec::new()),
                    },
                );
            }
        }

        let pending: Vec<TargetLoadPlan> = plans
            .iter()
            .filter(|p| {
                if p.skip_read {
                    return false;
                }
                match self.gs_ui.cache.get(&p.key) {
                    Some(c) => c.revision != p.revision || c.changes.is_none(),
                    None => true,
                }
            })
            .cloned()
            .collect();

        if pending.is_empty() {
            self.gs_ui.changes_loading = false;
            self.gs_ui.failed_target_count = 0;
            self.gs_ui._index_task = None;
            self.publish_cached_global_search_changes(&plans, cx);
            return;
        }

        self.gs_ui.changes_loading = true;
        self.gs_ui.failed_target_count = 0;
        self.publish_cached_global_search_changes(&plans, cx);

        let rt = Arc::clone(&self.runtime);
        let delay_ms = self.gs_ui.test_read_delay_ms;
        let (tx, mut rx) =
            tokio::sync::mpsc::unbounded_channel::<(String, String, Option<Vec<ChangedPath>>)>();

        self.gs_ui._index_task = Some(cx.spawn_in(window, async move |this, cx| {
            let _bg = cx.background_spawn(async move {
                let rt_inner = Arc::clone(&rt);
                rt.block_on(async move {
                    let sem = Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_CHANGE_READS));
                    let mut handles = Vec::with_capacity(pending.len());
                    for plan in pending {
                        let sem_c = Arc::clone(&sem);
                        let rt_c = Arc::clone(&rt_inner);
                        let tx_c = tx.clone();
                        handles.push(tokio::spawn(async move {
                            let Ok(_permit) = sem_c.acquire_owned().await else {
                                return;
                            };
                            if delay_ms > 0 {
                                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                            }
                            let res = match &plan.worktree_path {
                                Some(path) => rt_c
                                    .git()
                                    .read_status_snapshot(
                                        Path::new(path),
                                        &plan.target.repository_id,
                                        &plan.target.worktree_id,
                                        0,
                                        None,
                                    )
                                    .await
                                    .ok()
                                    .map(|s| s.changes),
                                None => None,
                            };
                            let _ = tx_c.send((plan.key, plan.revision, res));
                        }));
                    }
                    drop(tx);
                    for h in handles {
                        let _ = h.await;
                    }
                });
            });

            let mut failed = 0usize;
            while let Some((first_k, first_rev, first_res)) = rx.recv().await {
                let mut batch = vec![(first_k, first_rev, first_res)];
                while let Ok(more) = rx.try_recv() {
                    batch.push(more);
                }
                let ok = this
                    .update_in(cx, |app, _win, cx| {
                        if !app.global_search_open || app.gs_ui.generation != generation {
                            return false;
                        }
                        for (k, rev, changes_opt) in batch {
                            if changes_opt.is_none() {
                                failed += 1;
                            }
                            app.gs_ui.cache.insert(
                                k,
                                CachedTargetChanges {
                                    revision: rev,
                                    changes: changes_opt,
                                },
                            );
                        }
                        app.gs_ui.failed_target_count = failed;
                        app.publish_cached_global_search_changes(&plans, cx);
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !ok {
                    return;
                }
            }

            let _ = this.update_in(cx, |app, _win, cx| {
                if app.global_search_open && app.gs_ui.generation == generation {
                    app.gs_ui.changes_loading = false;
                    app.gs_ui.failed_target_count = failed;
                    app.publish_cached_global_search_changes(&plans, cx);
                    cx.notify();
                }
            });
        }));
    }

    pub fn render_global_search_modal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let is_dark = cx.theme().mode.is_dark();
        let vp = window.viewport_size();
        let vp_w = f32::from(vp.width).max(360.0);
        let vp_h = f32::from(vp.height).max(320.0);
        let dialog_w = (vp_w - 40.0).clamp(320.0, 610.0);
        let dialog_max_h = (vp_h - 48.0).clamp(240.0, 680.0);
        let results_max_h = (vp_h - 132.0).clamp(160.0, 520.0);
        let top_pad = (vp_h * 0.12).round();

        let (normalized_query, results) = self.current_global_search_results(cx);
        let selected_ix =
            resolve_selected_index(&results, self.gs_ui.selected_result_id.as_deref());
        if !results.is_empty() {
            let resolved_id = results[selected_ix].id().to_string();
            if self.gs_ui.selected_result_id.as_deref() != Some(resolved_id.as_str()) {
                self.gs_ui.selected_result_id = Some(resolved_id);
            }
        }
        let input_focused = self
            .quick_jump_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let overlay_bg = if is_dark {
            gpui_kit::rgba(0x03060ca0)
        } else {
            gpui_kit::rgba(0x0f172a52)
        };

        div()
            .id("global-search-backdrop")
            .test_support()
            .absolute()
            .inset_0()
            .pt(px(top_pad))
            .flex()
            .flex_col()
            .items_center()
            .justify_start()
            .bg(overlay_bg)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.gs_ui.backdrop_pressed_outside.set(true);
                    this.gs_ui.ignore_backdrop_click.set(false);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    let started_outside = this.gs_ui.backdrop_pressed_outside.replace(false);
                    let ignored = this.gs_ui.ignore_backdrop_click.replace(false);
                    cx.stop_propagation();
                    if started_outside && !ignored {
                        this.close_global_search(window, cx);
                    }
                }),
            )
            .child(
                div()
                    .id("global-search-dialog")
                    .test_support()
                    .aria_label("全局搜索")
                    .w(px(dialog_w))
                    .max_h(px(dialog_max_h))
                    .overflow_hidden()
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border)
                    .rounded(px(12.))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.gs_ui.ignore_backdrop_click.set(true);
                            this.gs_ui.backdrop_pressed_outside.set(false);
                            cx.stop_propagation();
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.gs_ui.ignore_backdrop_click.set(true);
                            this.gs_ui.backdrop_pressed_outside.set(false);
                            cx.stop_propagation();
                        }),
                    )
                    .child(self.render_global_search_header(input_focused, p))
                    .child(self.render_global_search_body(
                        &normalized_query,
                        &results,
                        selected_ix,
                        results_max_h,
                        p,
                        cx,
                    )),
            )
    }

    fn render_global_search_header(
        &self,
        input_focused: bool,
        p: GitNestPalette,
    ) -> impl IntoElement {
        div()
            .id("global-search-input-wrap")
            .test_support()
            .h(px(CONTROL_H_LARGE))
            .px_4()
            .flex()
            .items_center()
            .gap_3()
            .bg(if input_focused {
                p.surface_2
            } else {
                p.surface
            })
            .border_b_1()
            .border_color(if input_focused {
                p.accent
            } else {
                p.border_soft
            })
            .text_color(if input_focused { p.accent } else { p.muted })
            .child(icon_search().with_size(px(18.)))
            .child(
                div()
                    .id("global-search-input")
                    .test_support()
                    .aria_label("搜索仓库、变更文件、分支或命令")
                    .flex_1()
                    .min_w_0()
                    .child(
                        Input::new(&self.quick_jump_input)
                            .appearance(false)
                            .cleanable(false)
                            .h(px(CONTROL_H_LARGE - 2.0)),
                    ),
            )
            .child(
                div()
                    .id("global-search-esc-badge")
                    .test_support()
                    .min_w(px(32.))
                    .h(px(24.))
                    .px_2()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .bg(p.surface_2)
                    .border_1()
                    .border_color(p.border)
                    .text_xs()
                    .font_medium()
                    .text_color(p.muted)
                    .child("Esc"),
            )
    }

    fn render_global_search_body(
        &self,
        normalized_query: &str,
        results: &[GlobalSearchResult],
        selected_ix: usize,
        results_max_h: f32,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let show_skeleton = should_show_global_search_skeleton(
            normalized_query,
            self.gs_ui.changes_loading,
            self.gs_ui.changes_loaded,
            results.len(),
        );
        let status_footer = resolve_global_search_index_status(
            normalized_query,
            self.gs_ui.changes_loaded,
            results.len(),
            self.gs_ui.changes_loading,
            self.gs_ui.failed_target_count,
        );

        let mut rows: Vec<AnyElement> = Vec::new();
        if show_skeleton {
            rows.push(self.render_global_search_skeleton(p).into_any_element());
        } else if results.is_empty() {
            let empty_copy =
                resolve_global_search_empty_copy(normalized_query, self.gs_ui.failed_target_count);
            rows.push(
                div()
                    .id("global-search-empty")
                    .test_support()
                    .aria_label(empty_copy.clone())
                    .py_5()
                    .px_3()
                    .text_center()
                    .text_xs()
                    .text_color(p.muted)
                    .child(empty_copy)
                    .into_any_element(),
            );
        } else {
            for (ix, item) in results.iter().enumerate() {
                if ix == 0 || item.kind() != results[ix - 1].kind() {
                    rows.push(
                        div()
                            .id(SharedString::from(format!("global-search-group-{ix}")))
                            .test_support()
                            .pt_2()
                            .pb_1()
                            .px_2()
                            .text_xs()
                            .font_semibold()
                            .text_color(p.muted)
                            .child(item.kind().group_label())
                            .into_any_element(),
                    );
                }
                rows.push(
                    self.render_global_search_result_row(ix, item, ix == selected_ix, p, cx)
                        .into_any_element(),
                );
            }
        }

        if !show_skeleton && let Some((is_warning, status_text)) = status_footer {
            rows.push(
                div()
                    .id("global-search-index-status")
                    .test_support()
                    .aria_label(status_text.clone())
                    .py_2()
                    .px_3()
                    .text_center()
                    .text_xs()
                    .text_color(if is_warning { p.yellow } else { p.muted })
                    .child(status_text)
                    .into_any_element(),
            );
        }

        div()
            .id("global-search-results-wrap")
            .relative()
            .w_full()
            .max_h(px(results_max_h))
            .overflow_hidden()
            .child(
                div()
                    .id("global-search-results")
                    .test_support()
                    .aria_label("搜索结果")
                    .w_full()
                    .max_h(px(results_max_h))
                    .p_2()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.gs_ui.scroll_handle)
                    .children(rows),
            )
            .vertical_scrollbar(&self.gs_ui.scroll_handle)
    }

    fn render_global_search_skeleton(&self, p: GitNestPalette) -> impl IntoElement {
        let widths = [0.74_f32, 0.58, 0.82, 0.66];
        div()
            .id("global-search-results-skeleton")
            .test_support()
            .aria_label("正在读取有变更仓库的文件")
            .min_h(px(224.))
            .flex()
            .flex_col()
            .gap_1()
            .children(widths.into_iter().enumerate().map(|(ix, w_frac)| {
                let sub_frac = (w_frac - 0.18).max(0.46);
                div()
                    .id(("global-search-result-skeleton", ix))
                    .min_h(px(CONTROL_H_LARGE))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(32.))
                            .h(px(32.))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(p.surface_2),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .h(px(10.))
                                    .w(relative(w_frac))
                                    .rounded(px(4.))
                                    .bg(p.surface_2),
                            )
                            .child(
                                div()
                                    .h(px(8.))
                                    .w(relative(sub_frac))
                                    .rounded(px(4.))
                                    .bg(p.surface_3),
                            ),
                    )
                    .child(
                        div()
                            .h(px(10.))
                            .w(px(58.))
                            .flex_shrink_0()
                            .rounded(px(4.))
                            .bg(p.surface_3),
                    )
            }))
    }

    fn render_global_search_result_row(
        &self,
        ix: usize,
        item: &GlobalSearchResult,
        is_selected: bool,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let hover_id = item.id().to_string();
        let click_item = item.clone();
        let status_opt = item.status().map(ToOwned::to_owned);

        div()
            .id(SharedString::from(format!("global-search-result-{ix}")))
            .test_support()
            .w_full()
            .min_h(px(CONTROL_H_LARGE))
            .px_2()
            .rounded(px(8.))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_2()
            .bg(if is_selected {
                p.accent_soft
            } else {
                gpui_kit::transparent_black()
            })
            .hover(move |s| s.bg(p.accent_soft))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered && this.gs_ui.selected_result_id.as_deref() != Some(hover_id.as_str()) {
                    this.gs_ui.selected_result_id = Some(hover_id.clone());
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.activate_global_search_result(click_item.clone(), window, cx);
            }))
            .child(
                div()
                    .w(px(32.))
                    .h(px(32.))
                    .flex_shrink_0()
                    .rounded(px(8.))
                    .bg(p.accent_soft)
                    .text_color(p.accent)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(item.icon().with_size(px(16.))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .text_color(p.text)
                            .truncate()
                            .child(item.title().to_string()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.muted)
                            .truncate()
                            .child(item.subtitle().to_string()),
                    ),
            )
            .when_some(status_opt, |el, st| {
                el.child(
                    div()
                        .max_w(px(120.))
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(p.muted)
                        .truncate()
                        .child(st),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitnest_core::{
        ChangeKind, RepositoryGroup, WorkflowProgress, WorkspaceRepository, WorkspaceWorktree,
    };

    fn sample_workspace() -> (Workspace, HashMap<String, RepositoryStatusSnapshot>) {
        let target = RepositoryTarget::new("repository-a", "worktree-a");
        let mut ws = Workspace::empty("ws-1", "Workspace");
        ws.path = Some("C:\\workspace".into());
        ws.canonical_path = Some("c:\\workspace".into());
        ws.selected_target = Some(target.clone());
        ws.groups = vec![RepositoryGroup {
            id: "g-1".into(),
            name: "Group".into(),
            collapsed: false,
            targets: vec![target.clone()],
        }];
        ws.repositories = vec![WorkspaceRepository {
            id: "repository-a".into(),
            name: "repository-a".into(),
            common_dir: "C:\\workspace\\repository-a\\.git".into(),
            canonical_common_dir: "c:\\workspace\\repository-a\\.git".into(),
            primary_worktree_id: Some("worktree-a".into()),
            worktree_ids: vec!["worktree-a".into()],
        }];
        ws.worktrees = vec![WorkspaceWorktree {
            id: "worktree-a".into(),
            repository_id: "repository-a".into(),
            name: "repository-a".into(),
            path: "C:\\workspace\\repository-a".into(),
            canonical_path: "c:\\workspace\\repository-a".into(),
            git_dir: Some("C:\\workspace\\repository-a\\.git".into()),
            branch: Some("main".into()),
            head: "1111111".into(),
            is_bare: false,
            is_detached: false,
            is_locked: false,
            lock_reason: None,
            is_prunable: false,
            prune_reason: None,
            is_primary: true,
        }];
        let snap = RepositoryStatusSnapshot {
            repository_id: "repository-a".into(),
            worktree_id: "worktree-a".into(),
            branch: Some("main".into()),
            head: "1111111".into(),
            upstream: None,
            ahead: 0,
            behind: 0,
            staged: 1,
            unstaged: 1,
            untracked: 0,
            conflicted: 0,
            changes: Vec::new(),
            workflow: WorkflowProgress::default(),
            operation_state: None,
            changes_revision: None,
            refresh_pending: false,
            stale: false,
            recent_commit: None,
            refreshed_at: "2026-12-26T00:00:00Z".into(),
            content_version: 1,
            error: None,
        };
        let mut snaps = HashMap::new();
        snaps.insert(target.key(), snap);
        (ws, snaps)
    }

    #[::core::prelude::v1::test]
    fn normalizes_windows_and_unc_and_drive_prefixed_paths() {
        assert_eq!(
            normalize_search_text("/D:/code/ScResTagSvr/src/App.ts"),
            "d:/code/screstagsvr/src/app.ts"
        );
        assert_eq!(
            normalize_search_text("D:\\code\\ScResTagSvr\\src\\App.ts"),
            "d:/code/screstagsvr/src/app.ts"
        );
        assert_eq!(
            normalize_search_text("/home/user/ScResTagSvr/src/App.ts"),
            "/home/user/screstagsvr/src/app.ts"
        );
        assert_eq!(
            normalize_search_text("\\\\server\\workspace\\ScResTagSvr\\src\\App.ts"),
            "//server/workspace/screstagsvr/src/app.ts"
        );
    }

    #[::core::prelude::v1::test]
    fn empty_query_shows_only_repositories_and_commands_in_strict_groups() {
        let (ws, snaps) = sample_workspace();
        let repos = build_repository_results(Some(&ws), &snaps);
        let changed = ChangedPath {
            path: "src/changed.ts".into(),
            original_path: Some("src/old-name.ts".into()),
            index_status: "R".into(),
            worktree_status: "M".into(),
            kind: ChangeKind::Renamed,
            additions: Some(5),
            deletions: Some(2),
            staged_additions: Some(3),
            staged_deletions: Some(1),
            unstaged_additions: Some(2),
            unstaged_deletions: Some(1),
            is_binary: false,
        };
        let changes = build_change_results(
            &repos,
            &[(
                RepositoryTarget::new("repository-a", "worktree-a"),
                vec![changed],
            )],
        );
        let cmds = build_command_results(true, !repos.is_empty());

        let (norm, empty_res) = filter_global_search_results(&changes, &repos, &cmds, "   ");
        assert!(norm.is_empty());
        assert_eq!(empty_res.len(), 1 + 7);
        assert_eq!(empty_res[0].kind(), GlobalSearchResultKind::Repository);
        assert_eq!(empty_res[0].status(), Some("2 项变更"));
        assert!(
            empty_res[1..]
                .iter()
                .all(|r| r.kind() == GlobalSearchResultKind::Command)
        );
        assert!(empty_res[1..].iter().all(|r| r.status().is_none()));
    }

    #[::core::prelude::v1::test]
    fn matches_dual_mode_changed_files_backslashes_and_original_renamed_path() {
        let (ws, snaps) = sample_workspace();
        let repos = build_repository_results(Some(&ws), &snaps);
        let changed = ChangedPath {
            path: "src/changed.ts".into(),
            original_path: Some("src/old-name.ts".into()),
            index_status: "R".into(),
            worktree_status: "M".into(),
            kind: ChangeKind::Renamed,
            additions: None,
            deletions: None,
            staged_additions: Some(4),
            staged_deletions: Some(1),
            unstaged_additions: Some(2),
            unstaged_deletions: Some(0),
            is_binary: false,
        };
        let changes = build_change_results(
            &repos,
            &[(
                RepositoryTarget::new("repository-a", "worktree-a"),
                vec![changed],
            )],
        );
        let cmds = build_command_results(true, true);

        let (_, by_win_sep) =
            filter_global_search_results(&changes, &repos, &cmds, "src\\changed.ts");
        assert_eq!(by_win_sep.len(), 2);
        assert_eq!(by_win_sep[0].status(), Some("已暂存 · +4 −1"));
        assert_eq!(by_win_sep[1].status(), Some("未暂存 · +2 −0"));

        let (_, by_orig_full) = filter_global_search_results(
            &changes,
            &repos,
            &cmds,
            "/C:/workspace/repository-a/src/old-name.ts",
        );
        assert_eq!(by_orig_full.len(), 2);
        assert_eq!(by_orig_full[0].title(), "src/changed.ts");
    }

    #[::core::prelude::v1::test]
    fn keyboard_selection_clamps_down_wraps_up_and_preserves_id_on_late_changes() {
        assert_eq!(step_selected_index(5, 0, -1), 4);
        assert_eq!(step_selected_index(5, 4, 1), 4);
        assert_eq!(step_selected_index(5, 2, 1), 3);

        let (ws, snaps) = sample_workspace();
        let repos = build_repository_results(Some(&ws), &snaps);
        let cmds = build_command_results(true, true);
        let (_, before) = filter_global_search_results(&[], &repos, &cmds, "repository-a");
        assert_eq!(before.len(), 1);
        let preserved_id = before[0].id().to_string();

        let late_change = ChangedPath {
            path: "docs/repository-a-guide.md".into(),
            original_path: None,
            index_status: ".".into(),
            worktree_status: "?".into(),
            kind: ChangeKind::Untracked,
            additions: None,
            deletions: None,
            staged_additions: None,
            staged_deletions: None,
            unstaged_additions: None,
            unstaged_deletions: None,
            is_binary: false,
        };
        let changes = build_change_results(
            &repos,
            &[(
                RepositoryTarget::new("repository-a", "worktree-a"),
                vec![late_change],
            )],
        );
        let (_, after) = filter_global_search_results(&changes, &repos, &cmds, "repository-a");
        assert_eq!(after.len(), 2);
        assert_eq!(after[0].kind(), GlobalSearchResultKind::Change);
        assert_eq!(after[1].kind(), GlobalSearchResultKind::Repository);
        assert_eq!(resolve_selected_index(&after, Some(&preserved_id)), 1);
    }

    #[::core::prelude::v1::test]
    fn four_states_skeleton_empty_no_match_and_partial_failures_match_legacy_copy() {
        assert!(should_show_global_search_skeleton(
            "src/pending.ts",
            true,
            false,
            0
        ));
        assert!(!should_show_global_search_skeleton(
            "src/pending.ts",
            true,
            true,
            0
        ));
        assert!(!should_show_global_search_skeleton("", true, false, 0));

        assert_eq!(
            resolve_global_search_empty_copy("", 0),
            "当前 Workspace 暂无可搜索内容。"
        );
        assert_eq!(
            resolve_global_search_empty_copy("missing", 0),
            "没有匹配的仓库、变更文件或命令。"
        );
        assert_eq!(
            resolve_global_search_empty_copy("missing", 2),
            "已读取的仓库中没有匹配结果；2 个仓库的变更文件未能读取。"
        );

        assert_eq!(
            resolve_global_search_index_status("src", false, 1, true, 0),
            Some((false, "正在继续读取其他有变更仓库…".into()))
        );
        assert_eq!(
            resolve_global_search_index_status("src", true, 1, false, 2),
            Some((true, "2 个仓库的变更文件未能读取。".into()))
        );
    }
}
