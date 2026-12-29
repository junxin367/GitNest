use crate::ui_primitives::GnButtonCursorExt as _;
use crate::ui_primitives::gn_input_small_p;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use chrono::{DateTime, Local};
use gitnest_core::{
    CommitSummary, RepositoryStatusSnapshot, RepositoryTarget, Workspace, WorkspaceRepository,
    WorkspaceTabPreference, WorkspaceWorktree,
};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    Icon, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    input::{InputEvent, InputState},
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::{ActiveMainSurface, GitNestApp};
use crate::app_icons::{OpenInEntry, build_open_in_entries};
use crate::icons::{
    icon_branch, icon_check, icon_commit, icon_filter, icon_folder, icon_history, icon_plus,
    icon_repository, icon_warning, icon_worktree,
};
use crate::menu_popover::GnContextMenuExt as _;
use crate::sidebar::{build_sidebar_row_context_menu, is_workspace_root_repository};
use crate::theme::GitNestPalette;
use crate::ui_primitives::{
    CONTROL_H_COMPACT, CONTROL_H_LARGE, CONTROL_H_REGULAR, RADIUS_LG, RADIUS_MD,
    flat_ghost_variant, metric_card, primary_button_variant, style_rect_button, viewport_width_px,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceRowTone {
    Clean,
    Idle,
    Pending,
    Warning,
    Danger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspacePillTone {
    Blue,
    Green,
    Yellow,
    Red,
}

#[derive(Debug, Clone)]
pub struct OverviewTargetRow {
    pub target: RepositoryTarget,
    pub display_name: String,
    pub worktree_path: Option<String>,
    pub branch: String,
    pub snapshot: Option<RepositoryStatusSnapshot>,
}

#[derive(Debug, Clone)]
pub struct CollectionRepositoryRow {
    pub repository: WorkspaceRepository,
    pub target: Option<RepositoryTarget>,
    pub worktree: Option<WorkspaceWorktree>,
    pub snapshot: Option<RepositoryStatusSnapshot>,
}

pub struct WorkspaceViewUiState {
    pub scope_ws_id: String,
    pub overview_status_collapsed: bool,
    pub overview_commits_collapsed: bool,
    pub activity_filter_open: bool,
    pub activity_filter_input: Entity<InputState>,
    pub activity_filter_btn_focus: FocusHandle,
    pub activity_filter_btn_focused: bool,
    pub cached_head_commits: HashMap<(String, String), Option<CommitSummary>>,
    pub inflight_head_commits: HashSet<(String, String)>,
}

impl WorkspaceViewUiState {
    pub fn new(window: &mut Window, cx: &mut Context<GitNestApp>) -> (Self, Vec<Subscription>) {
        let activity_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("筛选仓库、分支或 Hash"));
        let activity_filter_btn_focus = cx.focus_handle();
        let mut subs = Vec::new();
        subs.push(
            cx.subscribe(&activity_filter_input, |_, _, _: &InputEvent, cx| {
                cx.notify();
            }),
        );
        (
            Self {
                scope_ws_id: String::new(),
                overview_status_collapsed: false,
                overview_commits_collapsed: false,
                activity_filter_open: false,
                activity_filter_input,
                activity_filter_btn_focus,
                activity_filter_btn_focused: false,
                cached_head_commits: HashMap::new(),
                inflight_head_commits: HashSet::new(),
            },
            subs,
        )
    }
}

pub fn format_workspace_timestamp(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "时间未知".to_string();
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return dt
            .with_timezone(&Local)
            .format("%Y/%m/%d %H:%M")
            .to_string();
    }
    "时间未知".to_string()
}

pub fn parse_timestamp_millis(raw: Option<&str>) -> i64 {
    raw.and_then(|s| DateTime::parse_from_rfc3339(s.trim()).ok())
        .map_or(i64::MIN, |dt| dt.timestamp_millis())
}

pub fn short_head_label(head: &str) -> String {
    let trimmed = head.trim();
    if trimmed.is_empty() {
        "—".to_string()
    } else {
        trimmed.chars().take(7).collect()
    }
}

/// 1:1 对齐 `WorkspaceOverviewPage.tsx::workspaceStatusLabel` / `WorkspaceCollectionPage.tsx::workspaceStatusLabel`
pub fn workspace_status_label(snap: Option<&RepositoryStatusSnapshot>) -> String {
    let Some(s) = snap else {
        return "缓存".to_string();
    };
    if s.error.is_some() {
        return "读取失败".to_string();
    }
    if s.refresh_pending {
        return "刷新中".to_string();
    }
    if s.stale {
        return "缓存".to_string();
    }
    if s.conflicted > 0 {
        return format!("{} 冲突", s.conflicted);
    }
    let changes = s.total_changes();
    if changes > 0 {
        format!("{changes} 变更")
    } else {
        "干净".to_string()
    }
}

/// 1:1 对齐 `WorkspaceOverviewPage.tsx::syncLabel`
pub fn workspace_sync_label(snap: Option<&RepositoryStatusSnapshot>) -> String {
    let Some(s) = snap else {
        return "无上游".to_string();
    };
    if s.upstream.is_none() {
        return "无上游".to_string();
    }
    if s.ahead == 0 && s.behind == 0 {
        "已同步".to_string()
    } else {
        format!("↑{} ↓{}", s.ahead, s.behind)
    }
}

pub fn workspace_activity_status(snap: &RepositoryStatusSnapshot) -> String {
    if snap.error.is_some() {
        return "读取失败".to_string();
    }
    if snap.refresh_pending {
        return "正在刷新".to_string();
    }
    let br = snap.branch.as_deref().unwrap_or("detached");
    format!("{br} · {}", workspace_sync_label(Some(snap)))
}

pub fn snapshot_row_tone(snap: Option<&RepositoryStatusSnapshot>) -> WorkspaceRowTone {
    let Some(s) = snap else {
        return WorkspaceRowTone::Idle;
    };
    if s.refresh_pending {
        return WorkspaceRowTone::Pending;
    }
    if s.error.is_some() || s.conflicted > 0 {
        return WorkspaceRowTone::Danger;
    }
    if s.stale {
        return WorkspaceRowTone::Idle;
    }
    if s.total_changes() > 0 {
        WorkspaceRowTone::Warning
    } else {
        WorkspaceRowTone::Clean
    }
}

pub fn snapshot_pill_tone(snap: Option<&RepositoryStatusSnapshot>) -> WorkspacePillTone {
    let Some(s) = snap else {
        return WorkspacePillTone::Blue;
    };
    if s.error.is_some() || s.conflicted > 0 {
        return WorkspacePillTone::Red;
    }
    if s.refresh_pending || s.stale {
        return WorkspacePillTone::Blue;
    }
    if s.total_changes() > 0 {
        WorkspacePillTone::Yellow
    } else {
        WorkspacePillTone::Green
    }
}

pub fn overview_status_priority(snap: Option<&RepositoryStatusSnapshot>) -> u8 {
    let Some(s) = snap else {
        return 1;
    };
    if s.error.is_some() {
        return 5;
    }
    if s.conflicted > 0 {
        return 4;
    }
    if s.total_changes() > 0 {
        return 3;
    }
    if s.ahead > 0 || s.behind > 0 {
        return 2;
    }
    if s.stale || s.refresh_pending {
        return 1;
    }
    0
}

pub fn collection_repo_priority(snap: Option<&RepositoryStatusSnapshot>) -> u8 {
    let Some(s) = snap else {
        return 1;
    };
    if s.error.is_some() || s.conflicted > 0 {
        return 4;
    }
    if s.total_changes() > 0 {
        return 3;
    }
    if s.ahead > 0 || s.behind > 0 {
        return 2;
    }
    if s.stale {
        return 1;
    }
    0
}

/// 1:1 对齐 `entities/workspace/model.ts::listWorkspaceTargets`（跨分组去重；无分组时回退非裸 Worktrees）
pub fn list_deduped_workspace_targets(ws: &Workspace) -> Vec<RepositoryTarget> {
    if !ws.groups.is_empty() {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for grp in &ws.groups {
            for t in &grp.targets {
                if seen.insert(t.key()) {
                    out.push(t.clone());
                }
            }
        }
        out
    } else {
        ws.targets()
    }
}

pub fn build_overview_status_rows(
    ws: &Workspace,
    snapshots: &HashMap<String, RepositoryStatusSnapshot>,
) -> Vec<OverviewTargetRow> {
    let targets = list_deduped_workspace_targets(ws);
    let mut rows: Vec<OverviewTargetRow> = targets
        .into_iter()
        .map(|target| {
            let repo = ws.find_repository(&target.repository_id);
            let wt = ws.find_worktree(&target.worktree_id);
            let snap = snapshots.get(&target.key()).cloned();
            let display_name = wt
                .map(|w| w.name.clone())
                .filter(|s| !s.trim().is_empty())
                .or_else(|| repo.map(|r| r.name.clone()))
                .unwrap_or_else(|| "未知仓库".to_string());
            let branch = snap
                .as_ref()
                .and_then(|s| s.branch.clone())
                .or_else(|| wt.and_then(|w| w.branch.clone()))
                .unwrap_or_else(|| "detached".to_string());
            OverviewTargetRow {
                target,
                display_name,
                worktree_path: wt.map(|w| w.path.clone()),
                branch,
                snapshot: snap,
            }
        })
        .collect();

    rows.sort_by(|a, b| {
        overview_status_priority(b.snapshot.as_ref())
            .cmp(&overview_status_priority(a.snapshot.as_ref()))
            .then_with(|| {
                a.display_name
                    .to_lowercase()
                    .cmp(&b.display_name.to_lowercase())
            })
    });
    rows
}

pub fn build_collection_repository_rows(
    ws: &Workspace,
    snapshots: &HashMap<String, RepositoryStatusSnapshot>,
) -> Vec<CollectionRepositoryRow> {
    let valid_keys: HashSet<String> = list_deduped_workspace_targets(ws)
        .into_iter()
        .map(|t| t.key())
        .collect();

    let mut rows: Vec<CollectionRepositoryRow> = ws
        .repositories
        .iter()
        .map(|repo| {
            let wt = repo
                .worktree_ids
                .iter()
                .filter_map(|wid| ws.find_worktree(wid))
                .find(|w| w.is_primary)
                .or_else(|| {
                    repo.worktree_ids
                        .iter()
                        .filter_map(|wid| ws.find_worktree(wid))
                        .next()
                })
                .cloned();
            let target = wt.as_ref().map(|w| RepositoryTarget::new(&repo.id, &w.id));
            let snapshot = target.as_ref().and_then(|t| {
                let k = t.key();
                valid_keys
                    .contains(&k)
                    .then(|| snapshots.get(&k).cloned())
                    .flatten()
            });
            CollectionRepositoryRow {
                repository: repo.clone(),
                target,
                worktree: wt,
                snapshot,
            }
        })
        .collect();

    rows.sort_by(|a, b| {
        let name_a = a
            .worktree
            .as_ref()
            .map_or(a.repository.name.as_str(), |w| w.name.as_str());
        let name_b = b
            .worktree
            .as_ref()
            .map_or(b.repository.name.as_str(), |w| w.name.as_str());
        collection_repo_priority(b.snapshot.as_ref())
            .cmp(&collection_repo_priority(a.snapshot.as_ref()))
            .then_with(|| name_a.to_lowercase().cmp(&name_b.to_lowercase()))
    });
    rows
}

pub fn matches_activity_filter(row: &CollectionRepositoryRow, query_raw: &str) -> bool {
    let q = query_raw.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let wt_name = row.worktree.as_ref().map_or("", |w| w.name.as_str());
    let br = row
        .snapshot
        .as_ref()
        .and_then(|s| s.branch.as_deref())
        .unwrap_or("");
    let head = row.snapshot.as_ref().map_or("", |s| s.head.as_str());
    let upstream = row
        .snapshot
        .as_ref()
        .and_then(|s| s.upstream.as_deref())
        .unwrap_or("");
    row.repository.name.to_lowercase().contains(&q)
        || wt_name.to_lowercase().contains(&q)
        || br.to_lowercase().contains(&q)
        || head.to_lowercase().contains(&q)
        || upstream.to_lowercase().contains(&q)
}

fn skeleton_bar(w: f32, h: f32, r: f32, p: GitNestPalette) -> Div {
    div().w(px(w)).h(px(h)).rounded(px(r)).bg(p.surface_3)
}

fn pill_colors(tone: WorkspacePillTone, p: GitNestPalette) -> (Hsla, Hsla) {
    match tone {
        WorkspacePillTone::Blue => (p.blue_soft, p.blue),
        WorkspacePillTone::Green => (p.green_soft, p.green),
        WorkspacePillTone::Yellow => (p.yellow_soft, p.yellow),
        WorkspacePillTone::Red => (p.red_soft, p.red),
    }
}

fn row_dot_color(tone: WorkspaceRowTone, p: GitNestPalette) -> Option<Hsla> {
    match tone {
        WorkspaceRowTone::Clean => Some(p.green),
        WorkspaceRowTone::Warning => Some(p.yellow),
        WorkspaceRowTone::Danger => Some(p.red),
        WorkspaceRowTone::Pending => Some(p.blue),
        WorkspaceRowTone::Idle => None,
    }
}

fn activity_marker_colors(tone: WorkspaceRowTone, p: GitNestPalette) -> (Hsla, Hsla) {
    match tone {
        WorkspaceRowTone::Clean => (p.accent_soft, p.accent),
        WorkspaceRowTone::Warning => (p.yellow_soft, p.yellow),
        WorkspaceRowTone::Danger => (p.red_soft, p.red),
        WorkspaceRowTone::Pending | WorkspaceRowTone::Idle => (p.blue_soft, p.blue),
    }
}

impl GitNestApp {
    pub fn handle_workspace_view_escape(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.surface == ActiveMainSurface::WorkspaceMatrix
            && self.workspace_tab == WorkspaceTabPreference::Activity
            && self.ws_ui.activity_filter_open
        {
            self.ws_ui.activity_filter_open = false;
            self.ws_ui
                .activity_filter_input
                .update(cx, |s, cx| s.set_value("", window, cx));
            window.focus(&self.ws_ui.activity_filter_btn_focus, cx);
            self.ws_ui.activity_filter_btn_focused = true;
            cx.notify();
            return true;
        }
        false
    }

    pub fn sync_workspace_view_scope(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ws_id = self.runtime_snap.workspace.id.clone();
        if self.ws_ui.scope_ws_id != ws_id {
            self.ws_ui.scope_ws_id = ws_id;
            self.ws_ui.overview_status_collapsed = false;
            self.ws_ui.overview_commits_collapsed = false;
            self.ws_ui.activity_filter_open = false;
            self.ws_ui.activity_filter_btn_focused = false;
            self.ws_ui.cached_head_commits.clear();
            self.ws_ui.inflight_head_commits.clear();
            if !self.ws_ui.activity_filter_input.read(cx).value().is_empty() {
                self.ws_ui
                    .activity_filter_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
            }
        }
        self.ws_ui.activity_filter_btn_focused =
            self.ws_ui.activity_filter_btn_focus.is_focused(window);

        if self.surface != ActiveMainSurface::WorkspaceMatrix
            || self.workspace_tab != WorkspaceTabPreference::Overview
            || self.runtime_snap.workspace_data_blocked.is_some()
        {
            return;
        }

        let ws = &self.runtime_snap.workspace;
        let targets = list_deduped_workspace_targets(ws);
        let mut to_load: Vec<((String, String), PathBuf)> = Vec::new();

        for target in targets {
            let t_key = target.key();
            let snap = self.runtime_snap.snapshots.get(&t_key);
            let wt = ws.find_worktree(&target.worktree_id);
            let head = snap
                .map(|s| s.head.trim().to_string())
                .filter(|h| !h.is_empty())
                .or_else(|| {
                    wt.map(|w| w.head.trim().to_string())
                        .filter(|h| !h.is_empty())
                })
                .unwrap_or_default();
            if head.is_empty() {
                continue;
            }
            let cache_key = (t_key, head.clone());
            if self.ws_ui.cached_head_commits.contains_key(&cache_key)
                || self.ws_ui.inflight_head_commits.contains(&cache_key)
            {
                continue;
            }
            if let Some(rc) = snap.and_then(|s| s.recent_commit.clone())
                && (rc.hash == head || head.starts_with(&rc.short_hash))
            {
                self.ws_ui.cached_head_commits.insert(cache_key, Some(rc));
                continue;
            }
            if let Some(w) = wt
                && !w.is_bare
            {
                self.ws_ui.inflight_head_commits.insert(cache_key.clone());
                to_load.push((cache_key, PathBuf::from(&w.path)));
            }
        }

        if to_load.is_empty() {
            return;
        }
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let loaded = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let opts = gitnest_core::HistoryQueryOptions::default();
                        let mut out = Vec::with_capacity(to_load.len());
                        for (ck, path) in to_load {
                            let commit = rt
                                .git()
                                .read_commit_history_page(&path, 1, 0, &opts, None)
                                .await
                                .ok()
                                .and_then(|mut v| v.pop());
                            out.push((ck, commit));
                        }
                        out
                    })
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                for (ck, commit_opt) in loaded {
                    app.ws_ui.inflight_head_commits.remove(&ck);
                    app.ws_ui.cached_head_commits.insert(ck, commit_opt);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn render_workspace_matrix_view(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let vw = viewport_width_px(window);
        let narrow = vw <= 1240.0;
        let two_col = !narrow;
        let p = GitNestPalette::from_cx(cx);

        if let Some(err_msg) = &self.runtime_snap.workspace_data_blocked {
            return self
                .render_workspace_blocking_error(err_msg.clone(), narrow, p)
                .into_any_element();
        }

        let ws = &self.runtime_snap.workspace;
        let is_loading = !self.workspace_restored && self.workspace_busy_op.is_some();
        let has_configured_root = ws.path.is_some() || !ws.additional_roots.is_empty();

        if is_loading && ws.repositories.is_empty() {
            return match self.workspace_tab {
                WorkspaceTabPreference::Overview => {
                    render_workspace_overview_skeleton(two_col, narrow, p).into_any_element()
                }
                _ => render_workspace_collection_skeleton(narrow, p).into_any_element(),
            };
        }

        match self.workspace_tab {
            WorkspaceTabPreference::Overview => self
                .render_workspace_overview_tab(two_col, narrow, p, cx)
                .into_any_element(),
            WorkspaceTabPreference::Repositories => {
                if !has_configured_root {
                    self.render_unconfigured_collection_page(narrow, p, cx)
                        .into_any_element()
                } else {
                    self.render_workspace_repositories_tab(narrow, p, cx)
                        .into_any_element()
                }
            }
            WorkspaceTabPreference::Activity => {
                if !has_configured_root {
                    self.render_unconfigured_collection_page(narrow, p, cx)
                        .into_any_element()
                } else {
                    self.render_workspace_activity_tab(narrow, p, cx)
                        .into_any_element()
                }
            }
            WorkspaceTabPreference::Worktrees => {
                if !has_configured_root {
                    self.render_unconfigured_collection_page(narrow, p, cx)
                        .into_any_element()
                } else {
                    self.render_workspace_worktrees_tab(cx).into_any_element()
                }
            }
        }
    }

    fn render_workspace_blocking_error(
        &self,
        err_msg: String,
        narrow: bool,
        p: GitNestPalette,
    ) -> impl IntoElement {
        let title = if self.workspace_tab == WorkspaceTabPreference::Overview {
            "Workspace 概览"
        } else {
            "Workspace"
        };
        let pad = if narrow { 16.0 } else { 20.0 };
        div()
            .id("ws-blocking-error-scroll")
            .test_support()
            .size_full()
            .p(px(pad))
            .flex()
            .flex_col()
            .gap_4()
            .bg(p.canvas)
            .overflow_y_scrollbar()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xl()
                            .font_semibold()
                            .text_color(p.text)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.muted)
                            .child("本地 Workspace 配置存在问题，当前数据有效性无法确认。"),
                    ),
            )
            .child(
                div()
                    .id("ws-blocking-error-panel")
                    .test_support()
                    .aria_label("Workspace 数据无法恢复")
                    .min_h(px(150.))
                    .p_5()
                    .rounded(px(RADIUS_LG))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border_soft)
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .w(px(CONTROL_H_LARGE))
                            .h(px(CONTROL_H_LARGE))
                            .flex_shrink_0()
                            .rounded(px(RADIUS_LG))
                            .bg(p.yellow_soft)
                            .text_color(p.yellow)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon_warning().with_size(px(20.))),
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
                                    .id("ws-blocking-error-title")
                                    .test_support()
                                    .aria_label("Workspace 数据无法恢复")
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child("Workspace 数据无法恢复"),
                            )
                            .child(div().text_xs().text_color(p.muted).child(err_msg))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child("为避免把损坏配置误显示为空 Workspace，当前不会展示指标或空数据占位。"),
                            ),
                    ),
            )
    }

    fn render_unconfigured_collection_page(
        &self,
        narrow: bool,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let pad = if narrow { 16.0 } else { 20.0 };
        let busy = self.workspace_busy_op.is_some();
        div()
            .id("ws-unconfigured-scroll")
            .test_support()
            .size_full()
            .p(px(pad))
            .flex()
            .flex_col()
            .gap_4()
            .bg(p.canvas)
            .overflow_y_scrollbar()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xl()
                            .font_semibold()
                            .text_color(p.text)
                            .child("Workspace"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.muted)
                            .child("当前没有可展示的 Workspace 数据。"),
                    ),
            )
            .child(
                div()
                    .rounded(px(RADIUS_LG))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border_soft)
                    .child(render_unconfigured_or_empty_block(
                        false,
                        "创建 Workspace 并选择根目录后即可查看仓库和 Worktree。",
                        busy,
                        p,
                        cx,
                    )),
            )
    }

    /// 1:1 对齐 `WorkspaceOverviewPage.tsx`（`M7-01`, `M7-02`, `M7-03`, `M7-06`, `M7-07`）
    fn render_workspace_overview_tab(
        &self,
        two_col: bool,
        narrow: bool,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let snap = &self.runtime_snap;
        let ws = &snap.workspace;
        let pad = if narrow { 16.0 } else { 20.0 };
        let root_desc = ws
            .path
            .clone()
            .or_else(|| ws.additional_roots.first().map(|r| r.path.clone()))
            .unwrap_or_else(|| "尚未设置".to_string());

        let targets = list_deduped_workspace_targets(ws);
        let target_total = targets.len();
        let fresh_count = targets
            .iter()
            .filter(|t| {
                snap.snapshots
                    .get(&t.key())
                    .is_some_and(|s| !s.stale && s.error.is_none())
            })
            .count();

        let repo_total = ws.repositories.len();
        let wt_total = ws.worktrees.len();
        let grp_total = ws.groups.len();
        let issue_total = ws.scan_issues.len();
        let prunable_count = ws.worktrees.iter().filter(|w| w.is_prunable).count();
        let detached_count = ws.worktrees.iter().filter(|w| w.is_detached).count();

        let repo_foot = if target_total > 0 {
            format!("{fresh_count}/{target_total} 个状态已刷新")
        } else {
            "等待 Workspace 扫描".to_string()
        };
        let wt_foot = format!("{prunable_count} 个可清理 · {detached_count} 个游离 HEAD");
        let grp_foot = format!("{target_total} 个仓库目标");
        let issue_foot = if issue_total > 0 {
            "部分路径未能完成扫描"
        } else if ws.last_scanned_at.is_some() {
            "最近扫描已完成"
        } else {
            "尚未执行扫描"
        };
        let (issue_fg, issue_bg, issue_icon) = if issue_total > 0 {
            (p.yellow, p.yellow_soft, icon_warning())
        } else {
            (p.blue, p.blue_soft, icon_check())
        };

        let status_rows = build_overview_status_rows(ws, &snap.snapshots);
        let mut branch_counts: HashMap<String, usize> = HashMap::new();
        for row in &status_rows {
            *branch_counts.entry(row.branch.clone()).or_insert(0) += 1;
        }
        let mut branch_dist: Vec<(String, usize)> = branch_counts.into_iter().collect();
        branch_dist.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
        });

        let mut recent_rows = status_rows.clone();
        recent_rows.sort_by(|a, b| {
            let commit_a = self.lookup_overview_head_commit(&a.target, a.snapshot.as_ref());
            let commit_b = self.lookup_overview_head_commit(&b.target, b.snapshot.as_ref());
            let ts_a = commit_a
                .as_ref()
                .map(|c| parse_timestamp_millis(Some(&c.authored_at)))
                .filter(|t| *t != i64::MIN)
                .unwrap_or_else(|| {
                    parse_timestamp_millis(a.snapshot.as_ref().map(|s| s.refreshed_at.as_str()))
                });
            let ts_b = commit_b
                .as_ref()
                .map(|c| parse_timestamp_millis(Some(&c.authored_at)))
                .filter(|t| *t != i64::MIN)
                .unwrap_or_else(|| {
                    parse_timestamp_millis(b.snapshot.as_ref().map(|s| s.refreshed_at.as_str()))
                });
            ts_b.cmp(&ts_a).then_with(|| {
                a.display_name
                    .to_lowercase()
                    .cmp(&b.display_name.to_lowercase())
            })
        });
        recent_rows.truncate(6);

        div()
            .id("ws-overview-scroll")
            .test_support()
            .flex()
            .flex_col()
            .size_full()
            .p(px(pad))
            .gap_4()
            .bg(p.canvas)
            .overflow_y_scrollbar()
            .child(render_workspace_page_heading(
                "Workspace 概览",
                "集中查看仓库变更、同步状态和后台操作；只有在你明确执行操作时，GitNest 才会修改仓库。",
                &root_desc,
                p,
            ))
            .child(
                div()
                    .id("ws-overview-metric-grid")
                    .test_support()
                    .flex()
                    .items_stretch()
                    .gap_3()
                    .w_full()
                    .child(metric_card(
                        "仓库",
                        repo_total,
                        repo_foot,
                        p.blue,
                        p.blue_soft,
                        icon_repository(),
                        p,
                    ))
                    .child(metric_card(
                        "Worktrees",
                        wt_total,
                        wt_foot,
                        p.purple,
                        p.purple_soft,
                        icon_worktree(),
                        p,
                    ))
                    .child(metric_card(
                        "分组",
                        grp_total,
                        grp_foot,
                        p.accent,
                        p.accent_soft,
                        icon_folder(),
                        p,
                    ))
                    .child(metric_card(
                        "扫描问题",
                        issue_total,
                        issue_foot,
                        issue_fg,
                        issue_bg,
                        issue_icon,
                        p,
                    )),
            )
            .child(
                div()
                    .flex()
                    .when(two_col, |el| el.flex_row().items_start())
                    .when(!two_col, |el| el.flex_col())
                    .gap_4()
                    .w_full()
                    .child(
                        div()
                            .when(two_col, |el| el.flex_1().min_w_0())
                            .when(!two_col, |el| el.w_full())
                            .child(self.render_overview_status_panel(
                                status_rows,
                                fresh_count,
                                p,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .when(two_col, |el| el.w(px(336.)).flex_shrink_0())
                            .when(!two_col, |el| el.w_full())
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(self.render_overview_recent_commits_panel(recent_rows, p, cx))
                            .child(render_overview_branch_distribution_panel(
                                branch_dist,
                                target_total,
                                p,
                            )),
                    ),
            )
    }

    fn lookup_overview_head_commit(
        &self,
        target: &RepositoryTarget,
        snap: Option<&RepositoryStatusSnapshot>,
    ) -> Option<CommitSummary> {
        let head = snap
            .map(|s| s.head.trim().to_string())
            .filter(|h| !h.is_empty())
            .or_else(|| {
                self.runtime_snap
                    .workspace
                    .find_worktree(&target.worktree_id)
                    .map(|w| w.head.trim().to_string())
                    .filter(|h| !h.is_empty())
            })?;
        let ck = (target.key(), head);
        if let Some(cached) = self.ws_ui.cached_head_commits.get(&ck) {
            return cached.clone();
        }
        snap.and_then(|s| s.recent_commit.clone())
    }

    fn render_overview_status_panel(
        &self,
        rows: Vec<OverviewTargetRow>,
        fresh_count: usize,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ws = &self.runtime_snap.workspace;
        let collapsed = self.ws_ui.overview_status_collapsed;
        let caption = if !rows.is_empty() {
            format!("{fresh_count}/{} 已刷新", rows.len())
        } else {
            format!("{} 个仓库", ws.repositories.len())
        };
        let has_configured_root = ws.path.is_some() || !ws.additional_roots.is_empty();
        let busy = self.workspace_busy_op.is_some();
        let selected_target = ws.selected_target.clone();

        div()
            .id("ws-overview-status-panel")
            .test_support()
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(RADIUS_LG))
            .bg(p.surface)
            .border_1()
            .border_color(p.border_soft)
            .overflow_hidden()
            .child(
                div()
                    .id("ws-ov-status-toggle")
                    .test_support()
                    .aria_label("仓库状态")
                    .min_h(px(CONTROL_H_LARGE))
                    .px_4()
                    .when(!collapsed, |el| el.border_b_1().border_color(p.border_soft))
                    .hover(|s| s.bg(p.surface_hover))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_2()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.ws_ui.overview_status_collapsed =
                            !this.ws_ui.overview_status_collapsed;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_sm()
                            .font_semibold()
                            .text_color(p.text)
                            .child(div().text_color(p.muted).child(icon_repository().small()))
                            .child("仓库状态"),
                    )
                    .child(div().flex_1().text_xs().text_color(p.muted).child(caption))
                    .child(div().text_color(p.muted).child(if collapsed {
                        Icon::new(IconName::ChevronRight).xsmall()
                    } else {
                        Icon::new(IconName::ChevronDown).xsmall()
                    })),
            )
            .when(!collapsed, |el| {
                if rows.is_empty() {
                    el.child(render_unconfigured_or_empty_block(
                        has_configured_root,
                        "创建 Workspace 并选择根目录后，GitNest 会扫描其中的仓库和 Worktree。",
                        busy,
                        p,
                        cx,
                    ))
                } else {
                    el.child(self.render_repository_status_table(
                        "ws-ov-row",
                        rows,
                        selected_target,
                        p,
                        cx,
                    ))
                }
            })
    }

    fn render_overview_recent_commits_panel(
        &self,
        rows: Vec<OverviewTargetRow>,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let collapsed = self.ws_ui.overview_commits_collapsed;
        let total_rows = rows.len();

        div()
            .id("ws-overview-commits-panel")
            .test_support()
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(RADIUS_LG))
            .bg(p.surface)
            .border_1()
            .border_color(p.border_soft)
            .overflow_hidden()
            .child(
                div()
                    .id("ws-ov-commits-toggle")
                    .test_support()
                    .aria_label("各仓库最近提交")
                    .min_h(px(CONTROL_H_LARGE))
                    .px_4()
                    .when(!collapsed, |el| el.border_b_1().border_color(p.border_soft))
                    .hover(|s| s.bg(p.surface_hover))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_2()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.ws_ui.overview_commits_collapsed =
                            !this.ws_ui.overview_commits_collapsed;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_sm()
                            .font_semibold()
                            .text_color(p.text)
                            .child(div().text_color(p.muted).child(icon_history().small()))
                            .child("各仓库最近提交"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .text_color(p.muted)
                            .child("每仓库采集 1 条"),
                    )
                    .child(div().text_color(p.muted).child(if collapsed {
                        Icon::new(IconName::ChevronRight).xsmall()
                    } else {
                        Icon::new(IconName::ChevronDown).xsmall()
                    })),
            )
            .when(!collapsed, |el| {
                if rows.is_empty() {
                    el.child(render_small_panel_empty_state(
                        icon_history().with_size(px(20.)),
                        "暂无最近提交",
                        "完成 Workspace 扫描后，这里会显示各仓库的 HEAD 提交。",
                        p,
                    ))
                } else {
                    let items: Vec<_> = rows
                        .into_iter()
                        .enumerate()
                        .map(|(ix, row)| {
                            let commit = self
                                .lookup_overview_head_commit(&row.target, row.snapshot.as_ref());
                            let tone = snapshot_row_tone(row.snapshot.as_ref());
                            let is_last = ix + 1 == total_rows;
                            let disabled = row.snapshot.is_none() && commit.is_none();
                            let (sub_line, ts_line) = if let Some(c) = &commit {
                                (
                                    format!("{} · {}", c.short_hash, c.subject),
                                    format_workspace_timestamp(&c.authored_at),
                                )
                            } else if let Some(s) = &row.snapshot {
                                (
                                    format!(
                                        "{} · {}",
                                        short_head_label(&s.head),
                                        workspace_activity_status(s)
                                    ),
                                    format_workspace_timestamp(&s.refreshed_at),
                                )
                            } else {
                                ("等待状态刷新".to_string(), "—".to_string())
                            };
                            render_timeline_activity_row(
                                format!("ws-ov-commit-{ix}"),
                                row.display_name,
                                sub_line,
                                ts_line,
                                tone,
                                is_last,
                                disabled,
                                Some(row.target),
                                p,
                                cx,
                            )
                        })
                        .collect();
                    el.child(div().px_4().pt_1().pb_3().flex().flex_col().children(items))
                }
            })
    }

    /// 1:1 对齐 `WorkspaceCollectionPage.tsx`（`tab === "repositories"`, `M7-04`, `M7-07`）
    fn render_workspace_repositories_tab(
        &self,
        narrow: bool,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ws = &self.runtime_snap.workspace;
        let pad = if narrow { 16.0 } else { 20.0 };
        let root_desc = ws
            .path
            .clone()
            .or_else(|| ws.additional_roots.first().map(|r| r.path.clone()))
            .unwrap_or_else(|| "尚未设置".to_string());

        let repo_rows = build_collection_repository_rows(ws, &self.runtime_snap.snapshots);
        let status_rows: Vec<OverviewTargetRow> = repo_rows
            .into_iter()
            .filter_map(|r| {
                let target = r.target?;
                let display_name = r
                    .worktree
                    .as_ref()
                    .map(|w| w.name.clone())
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| r.repository.name.clone());
                let branch = r
                    .snapshot
                    .as_ref()
                    .and_then(|s| s.branch.clone())
                    .or_else(|| r.worktree.as_ref().and_then(|w| w.branch.clone()))
                    .unwrap_or_else(|| "detached".to_string());
                Some(OverviewTargetRow {
                    target,
                    display_name,
                    worktree_path: r.worktree.map(|w| w.path),
                    branch,
                    snapshot: r.snapshot,
                })
            })
            .collect();

        div()
            .id("ws-repositories-scroll")
            .test_support()
            .flex()
            .flex_col()
            .size_full()
            .p(px(pad))
            .gap_4()
            .bg(p.canvas)
            .overflow_y_scrollbar()
            .child(render_workspace_page_heading(
                "仓库管理",
                "统一查看实际仓库路径、当前分支、工作区状态与本地远程跟踪引用差异。",
                &root_desc,
                p,
            ))
            .child(render_collection_summary_cards(ws, p))
            .child(
                div()
                    .id("ws-all-repos-panel")
                    .test_support()
                    .w_full()
                    .flex()
                    .flex_col()
                    .rounded(px(RADIUS_LG))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border_soft)
                    .overflow_hidden()
                    .child(
                        div()
                            .min_h(px(CONTROL_H_LARGE))
                            .px_4()
                            .border_b_1()
                            .border_color(p.border_soft)
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child(
                                        div().text_color(p.muted).child(icon_repository().small()),
                                    )
                                    .child("全部仓库"),
                            )
                            .child(div().text_xs().text_color(p.muted).child(format!(
                                "{} 个仓库 · {} 个 Worktree",
                                ws.repositories.len(),
                                ws.worktrees.len()
                            ))),
                    )
                    .child(if status_rows.is_empty() {
                        render_configured_empty_scan_state(p).into_any_element()
                    } else {
                        self.render_repository_status_table("ws-repo-row", status_rows, None, p, cx)
                            .into_any_element()
                    }),
            )
    }

    /// 1:1 对齐 `WorkspaceCollectionPage.tsx`（`tab === "activity"`, `M7-05`, `M7-07`）
    fn render_workspace_activity_tab(
        &self,
        narrow: bool,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ws = &self.runtime_snap.workspace;
        let pad = if narrow { 16.0 } else { 20.0 };
        let root_desc = ws
            .path
            .clone()
            .or_else(|| ws.additional_roots.first().map(|r| r.path.clone()))
            .unwrap_or_else(|| "尚未设置".to_string());

        let mut activity_rows = build_collection_repository_rows(ws, &self.runtime_snap.snapshots);
        activity_rows.sort_by(|a, b| {
            let ts_a = parse_timestamp_millis(a.snapshot.as_ref().map(|s| s.refreshed_at.as_str()));
            let ts_b = parse_timestamp_millis(b.snapshot.as_ref().map(|s| s.refreshed_at.as_str()));
            ts_b.cmp(&ts_a).then_with(|| {
                collection_repo_priority(b.snapshot.as_ref())
                    .cmp(&collection_repo_priority(a.snapshot.as_ref()))
            })
        });

        let filter_open = self.ws_ui.activity_filter_open;
        let query = self
            .ws_ui
            .activity_filter_input
            .read(cx)
            .value()
            .to_string();
        let total_len = activity_rows.len();
        let visible_rows: Vec<CollectionRepositoryRow> = if filter_open && !query.trim().is_empty()
        {
            activity_rows
                .iter()
                .filter(|r| matches_activity_filter(r, &query))
                .cloned()
                .collect()
        } else {
            activity_rows.clone()
        };
        let visible_len = visible_rows.len();
        let snapshot_at = activity_rows
            .iter()
            .find_map(|r| r.snapshot.as_ref().map(|s| s.refreshed_at.as_str()));
        let count_part = if visible_len == total_len {
            format!("{total_len} 条")
        } else {
            format!("{visible_len}/{total_len} 条")
        };
        let caption = if let Some(ts) = snapshot_at {
            format!("{count_part} · 快照 {}", format_workspace_timestamp(ts))
        } else {
            count_part
        };

        div()
            .id("ws-activity-scroll")
            .test_support()
            .flex()
            .flex_col()
            .size_full()
            .p(px(pad))
            .gap_4()
            .bg(p.canvas)
            .overflow_y_scrollbar()
            .child(render_workspace_page_heading(
                "Workspace 活动",
                "按本次只读快照汇总各仓库当前 HEAD、分支与远程同步状态。",
                &root_desc,
                p,
            ))
            .child(render_collection_summary_cards(ws, p))
            .child(
                div()
                    .id("ws-activity-panel")
                    .test_support()
                    .w_full()
                    .flex()
                    .flex_col()
                    .rounded(px(RADIUS_LG))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border_soft)
                    .overflow_hidden()
                    .child(
                        div()
                            .min_h(px(CONTROL_H_LARGE))
                            .px_4()
                            .border_b_1()
                            .border_color(p.border_soft)
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child(div().text_color(p.muted).child(icon_history().small()))
                                    .child("最近 HEAD 提交"),
                            )
                            .child(
                                div()
                                    .id("ws-activity-count-caption")
                                    .test_support()
                                    .aria_label(caption.clone())
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child(caption),
                            )
                            .when(filter_open, |el| {
                                el.child(
                                    div()
                                        .id("ws-activity-filter-field")
                                        .test_support()
                                        .w(px(220.))
                                        .child(
                                            gn_input_small_p(&self.ws_ui.activity_filter_input, p)
                                                .cleanable(true)
                                                .prefix(Icon::new(IconName::Search).xsmall()),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .track_focus(&self.ws_ui.activity_filter_btn_focus)
                                    .child(
                                        style_rect_button(
                                            Button::new("ws-activity-filter-btn").custom(
                                                flat_ghost_variant(
                                                    cx,
                                                    if filter_open {
                                                        p.accent
                                                    } else {
                                                        p.text_soft
                                                    },
                                                ),
                                            ),
                                            CONTROL_H_COMPACT,
                                            true,
                                            1200.0,
                                        )
                                        .icon(icon_filter())
                                        .label("筛选")
                                        .on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.ws_ui.activity_filter_open =
                                                    !this.ws_ui.activity_filter_open;
                                                if this.ws_ui.activity_filter_open {
                                                    this.ws_ui.activity_filter_input.update(
                                                        cx,
                                                        |s, cx| {
                                                            s.focus(window, cx);
                                                        },
                                                    );
                                                } else {
                                                    this.ws_ui.activity_filter_input.update(
                                                        cx,
                                                        |s, cx| {
                                                            s.set_value("", window, cx);
                                                        },
                                                    );
                                                }
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                            ),
                    )
                    .child(if total_len == 0 {
                        render_configured_empty_scan_state(p).into_any_element()
                    } else if visible_len == 0 {
                        div()
                            .id("ws-activity-filter-empty")
                            .test_support()
                            .aria_label("没有匹配的 HEAD 快照")
                            .p_5()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .text_color(p.muted)
                            .child("没有匹配的 HEAD 快照")
                            .into_any_element()
                    } else {
                        let items: Vec<_> = visible_rows
                            .into_iter()
                            .enumerate()
                            .map(|(ix, row)| {
                                let name = row
                                    .worktree
                                    .as_ref()
                                    .map(|w| w.name.clone())
                                    .filter(|n| !n.trim().is_empty())
                                    .unwrap_or_else(|| row.repository.name.clone());
                                let tone = snapshot_row_tone(row.snapshot.as_ref());
                                let is_last = ix + 1 == visible_len;
                                let disabled = row.target.is_none();
                                let (sub_line, ts_line) = if let Some(s) = &row.snapshot {
                                    (
                                        format!(
                                            "{} · {}",
                                            short_head_label(&s.head),
                                            workspace_activity_status(s)
                                        ),
                                        format_workspace_timestamp(&s.refreshed_at),
                                    )
                                } else {
                                    ("等待状态刷新".to_string(), "—".to_string())
                                };
                                render_timeline_activity_row(
                                    format!("ws-act-row-{ix}"),
                                    name,
                                    sub_line,
                                    ts_line,
                                    tone,
                                    is_last,
                                    disabled,
                                    row.target,
                                    p,
                                    cx,
                                )
                            })
                            .collect();
                        div()
                            .px_4()
                            .pt_1()
                            .pb_3()
                            .flex()
                            .flex_col()
                            .children(items)
                            .into_any_element()
                    }),
            )
    }
}

fn render_workspace_page_heading(
    title: &'static str,
    description: &'static str,
    workspace_path: &str,
    p: GitNestPalette,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .id(SharedString::from(format!("ws-page-h1-{title}")))
                .test_support()
                .aria_label(title)
                .text_xl()
                .font_semibold()
                .text_color(p.text)
                .child(title),
        )
        .child(div().text_xs().text_color(p.muted).child(description))
        .child(
            div()
                .font_family("Cascadia Code")
                .text_xs()
                .truncate()
                .text_color(p.muted)
                .child(format!("根目录：{workspace_path}")),
        )
}

fn render_collection_summary_cards(ws: &Workspace, p: GitNestPalette) -> impl IntoElement {
    let scan_foot = ws
        .last_scanned_at
        .as_deref()
        .map(|ts| format!("最近扫描 {}", format_workspace_timestamp(ts)))
        .unwrap_or_else(|| "尚未执行扫描".to_string());

    div()
        .id("ws-collection-metric-grid")
        .test_support()
        .flex()
        .items_stretch()
        .gap_3()
        .w_full()
        .child(metric_card(
            "仓库",
            ws.repositories.len(),
            "Workspace 已发现仓库",
            p.blue,
            p.blue_soft,
            icon_repository(),
            p,
        ))
        .child(metric_card(
            "Worktrees",
            ws.worktrees.len(),
            "Git 已登记工作目录",
            p.purple,
            p.purple_soft,
            icon_worktree(),
            p,
        ))
        .child(metric_card(
            "分组",
            ws.groups.len(),
            "侧栏仓库分组",
            p.accent,
            p.accent_soft,
            icon_folder(),
            p,
        ))
        .child(metric_card(
            "扫描问题",
            ws.scan_issues.len(),
            scan_foot,
            p.yellow,
            p.yellow_soft,
            icon_warning(),
            p,
        ))
}

impl GitNestApp {
    fn render_repository_status_table(
        &self,
        id_prefix: &'static str,
        rows: Vec<OverviewTargetRow>,
        selected_target: Option<RepositoryTarget>,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let total = rows.len();
        let ws = &self.runtime_snap.workspace;
        let busy = self.workspace_busy_op.is_some();
        let tools = Arc::new(build_open_in_entries(&self.discovered_tools));
        let root_wt_ids: HashSet<String> = ws
            .worktrees
            .iter()
            .filter(|wt| is_workspace_root_repository(ws, wt))
            .map(|wt| wt.id.clone())
            .collect();
        let root_wt_ids = Arc::new(root_wt_ids);
        let entity = cx.entity().clone();

        let header = div()
            .min_h(px(CONTROL_H_REGULAR))
            .px_4()
            .bg(p.surface_2)
            .border_b_1()
            .border_color(p.border_soft)
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .font_semibold()
            .text_color(p.muted)
            .child(div().flex_1().min_w_0().child("仓库"))
            .child(div().flex_1().min_w_0().child("分支"))
            .child(div().w(px(104.)).flex_shrink_0().child("工作区"))
            .child(div().w(px(104.)).flex_shrink_0().child("远程同步"));

        if total > 24 {
            let rows_arc = Arc::new(rows);
            let scroll_handle = self.workspace_matrix_scroll_handle.clone();
            div().w_full().flex().flex_col().child(header).child(
                div()
                    .relative()
                    .w_full()
                    .h(px(648.))
                    .overflow_hidden()
                    .child(
                        uniform_list(
                            SharedString::from(format!("{id_prefix}-uniform-list")),
                            total,
                            move |range: std::ops::Range<usize>, _window, _cx| {
                                range
                                    .filter_map(|ix| {
                                        let row = rows_arc.get(ix)?;
                                        Some(render_single_repository_status_row(
                                            id_prefix,
                                            ix,
                                            total,
                                            row,
                                            selected_target.as_ref(),
                                            root_wt_ids.contains(&row.target.worktree_id),
                                            busy,
                                            &tools,
                                            entity.clone(),
                                            p,
                                        ))
                                    })
                                    .collect()
                            },
                        )
                        .size_full()
                        .track_scroll(&scroll_handle),
                    )
                    .vertical_scrollbar(&scroll_handle),
            )
        } else {
            div()
                .w_full()
                .flex()
                .flex_col()
                .child(header)
                .children(rows.iter().enumerate().map(|(ix, row)| {
                    render_single_repository_status_row(
                        id_prefix,
                        ix,
                        total,
                        row,
                        selected_target.as_ref(),
                        root_wt_ids.contains(&row.target.worktree_id),
                        busy,
                        &tools,
                        entity.clone(),
                        p,
                    )
                }))
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_single_repository_status_row(
    id_prefix: &'static str,
    ix: usize,
    total: usize,
    row: &OverviewTargetRow,
    selected_target: Option<&RepositoryTarget>,
    is_root_repo: bool,
    busy: bool,
    tools: &Arc<Vec<OpenInEntry>>,
    entity: Entity<GitNestApp>,
    p: GitNestPalette,
) -> AnyElement {
    let is_sel = selected_target == Some(&row.target);
    let is_last = ix + 1 == total;
    let state_label = workspace_status_label(row.snapshot.as_ref());
    let sync_text = workspace_sync_label(row.snapshot.as_ref());
    let row_tone = snapshot_row_tone(row.snapshot.as_ref());
    let pill_tone = snapshot_pill_tone(row.snapshot.as_ref());
    let (pill_bg, pill_fg) = pill_colors(pill_tone, p);
    let dot_opt = row_dot_color(row_tone, p);
    let wt_path_opt = row.worktree_path.clone();
    let path_label = row
        .worktree_path
        .clone()
        .unwrap_or_else(|| "路径不可用".to_string());
    let target_click = row.target.clone();
    let target_menu = row.target.clone();
    let repo_name_menu = row.display_name.clone();
    let tools_menu = (**tools).clone();
    let ent_click = entity.clone();
    let ent_menu = entity;
    let row_aria = format!(
        "{}，分支 {}，工作区 {}，同步 {}",
        row.display_name, row.branch, state_label, sync_text
    );

    let base_row = div()
        .id(SharedString::from(format!("{id_prefix}-{ix}")))
        .test_support()
        .aria_label(row_aria)
        .relative()
        .w_full()
        .h(px(54.))
        .px_4()
        .when(!is_last, |el| el.border_b_1().border_color(p.border_soft))
        .bg(if is_sel {
            p.accent_soft
        } else {
            transparent_black()
        })
        .when(!is_sel, |el| el.hover(|s| s.bg(p.surface_hover)))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_2()
        .on_click(move |_, window, cx| {
            let tgt = target_click.clone();
            ent_click.update(cx, |app, cx| {
                app.activate_repository_target(tgt, window, cx);
            });
        })
        .when(is_sel, |el| {
            el.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(2.))
                    .bg(p.accent),
            )
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pr_2()
                .flex()
                .items_center()
                .gap_2()
                .overflow_hidden()
                .child(
                    div()
                        .relative()
                        .w(px(24.))
                        .h(px(24.))
                        .flex_shrink_0()
                        .rounded(px(RADIUS_MD))
                        .bg(p.surface_2)
                        .border_1()
                        .border_color(p.border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(p.text_soft)
                        .child(icon_repository().xsmall())
                        .when_some(dot_opt, |el, dot_bg| {
                            el.child(
                                div()
                                    .absolute()
                                    .right(px(-2.))
                                    .bottom(px(-2.))
                                    .w(px(7.))
                                    .h(px(7.))
                                    .rounded(px(999.))
                                    .bg(dot_bg)
                                    .border_2()
                                    .border_color(p.surface),
                            )
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .truncate()
                                .text_color(p.text)
                                .child(row.display_name.clone()),
                        )
                        .child(
                            div()
                                .font_family("Cascadia Code")
                                .text_xs()
                                .truncate()
                                .text_color(p.muted)
                                .child(path_label),
                        ),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pr_2()
                .font_family("Cascadia Code")
                .text_xs()
                .truncate()
                .text_color(p.text_soft)
                .child(row.branch.clone()),
        )
        .child(
            div()
                .w(px(104.))
                .flex_shrink_0()
                .pr_2()
                .flex()
                .items_center()
                .child(
                    div()
                        .min_h(px(22.))
                        .px_2()
                        .rounded(px(999.))
                        .bg(pill_bg)
                        .flex()
                        .items_center()
                        .text_xs()
                        .font_semibold()
                        .whitespace_nowrap()
                        .text_color(pill_fg)
                        .child(state_label),
                ),
        )
        .child(
            div()
                .w(px(104.))
                .flex_shrink_0()
                .text_xs()
                .truncate()
                .text_color(p.text_soft)
                .child(sync_text),
        );
    if let Some(wt_path) = wt_path_opt {
        base_row
            .context_menu(move |menu, window, cx| {
                build_sidebar_row_context_menu(
                    menu,
                    ent_menu.clone(),
                    target_menu.clone(),
                    repo_name_menu.clone(),
                    wt_path.clone(),
                    is_root_repo,
                    busy,
                    tools_menu.clone(),
                    window,
                    cx,
                )
            })
            .into_any_element()
    } else {
        base_row.into_any_element()
    }
}

#[allow(clippy::too_many_arguments)]
fn render_timeline_activity_row(
    row_id: String,
    name: String,
    sub_line: String,
    ts_line: String,
    tone: WorkspaceRowTone,
    is_last: bool,
    disabled: bool,
    target_opt: Option<RepositoryTarget>,
    p: GitNestPalette,
    cx: &mut Context<GitNestApp>,
) -> impl IntoElement + use<> {
    let (marker_bg, marker_fg) = activity_marker_colors(tone, p);
    let aria = format!("{name} 的 HEAD 最近提交，{sub_line}，{ts_line}");

    div()
        .id(SharedString::from(row_id))
        .test_support()
        .aria_label(aria)
        .relative()
        .w_full()
        .min_h(px(56.))
        .py_2()
        .px_1()
        .rounded(px(RADIUS_MD))
        .when(!disabled, |el| {
            el.cursor_pointer().hover(|s| s.bg(p.surface_hover))
        })
        .when(disabled, |el| el.opacity(0.72))
        .flex()
        .items_start()
        .gap_2p5()
        .when_some(target_opt.filter(|_| !disabled), |el, tgt| {
            el.on_click(cx.listener(move |this, _, window, cx| {
                this.activate_repository_target(tgt.clone(), window, cx);
            }))
        })
        .when(!is_last, |el| {
            el.child(
                div()
                    .absolute()
                    .left(px(15.))
                    .top(px(33.))
                    .bottom(px(-9.))
                    .w(px(1.))
                    .bg(p.border),
            )
        })
        .child(
            div()
                .w(px(23.))
                .h(px(23.))
                .flex_shrink_0()
                .rounded(px(999.))
                .bg(marker_bg)
                .text_color(marker_fg)
                .flex()
                .items_center()
                .justify_center()
                .child(icon_commit().with_size(px(12.))),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .overflow_hidden()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .truncate()
                        .text_color(p.text_soft)
                        .child(div().font_semibold().text_color(p.text).child(name))
                        .child("的 HEAD 最近提交"),
                )
                .child(
                    div()
                        .font_family("Cascadia Code")
                        .text_xs()
                        .truncate()
                        .text_color(p.muted)
                        .child(sub_line),
                ),
        )
        .child(
            div()
                .pt_0p5()
                .flex_shrink_0()
                .text_xs()
                .whitespace_nowrap()
                .text_color(p.muted)
                .child(ts_line),
        )
}

fn render_overview_branch_distribution_panel(
    distribution: Vec<(String, usize)>,
    total_rows: usize,
    p: GitNestPalette,
) -> impl IntoElement {
    div()
        .id("ws-overview-branch-dist-panel")
        .test_support()
        .w_full()
        .flex()
        .flex_col()
        .rounded(px(RADIUS_LG))
        .bg(p.surface)
        .border_1()
        .border_color(p.border_soft)
        .overflow_hidden()
        .child(
            div()
                .min_h(px(CONTROL_H_LARGE))
                .px_4()
                .border_b_1()
                .border_color(p.border_soft)
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_sm()
                        .font_semibold()
                        .text_color(p.text)
                        .child(div().text_color(p.muted).child(icon_branch().small()))
                        .child("分支分布"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.muted)
                        .child(format!("{total_rows} 个当前分支")),
                ),
        )
        .child(if distribution.is_empty() {
            render_small_panel_empty_state(
                icon_branch().with_size(px(20.)),
                "暂无分支数据",
                "完成 Workspace 扫描后，这里会显示当前分支分布。",
                p,
            )
            .into_any_element()
        } else {
            let mut rows = Vec::new();
            for chunk in distribution.chunks(3) {
                let mut row_div = div().w_full().flex().items_stretch().gap_2();
                for (name, count) in chunk {
                    row_div = row_div.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .p_3()
                            .rounded(px(RADIUS_MD))
                            .bg(p.surface_2)
                            .border_1()
                            .border_color(p.border_soft)
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .truncate()
                                    .text_color(p.muted)
                                    .child(name.clone()),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child(format!("{count}")),
                            ),
                    );
                }
                for _ in chunk.len()..3 {
                    row_div = row_div.child(div().flex_1().min_w_0());
                }
                rows.push(row_div);
            }
            div()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .children(rows)
                .into_any_element()
        })
}

fn render_configured_empty_scan_state(p: GitNestPalette) -> AnyElement {
    render_small_panel_empty_state(
        icon_folder().with_size(px(20.)),
        "当前 Workspace 暂无扫描结果",
        "请确认根目录可访问，并重新扫描 Workspace。",
        p,
    )
    .into_any_element()
}

fn render_small_panel_empty_state(
    icon: Icon,
    title: &'static str,
    subtitle: &'static str,
    p: GitNestPalette,
) -> impl IntoElement {
    div()
        .id(SharedString::from(format!("ws-empty-{title}")))
        .test_support()
        .aria_label(title)
        .min_h(px(112.))
        .p_5()
        .flex()
        .items_start()
        .gap_3()
        .child(
            div()
                .w(px(CONTROL_H_LARGE))
                .h(px(CONTROL_H_LARGE))
                .flex_shrink_0()
                .rounded(px(RADIUS_LG))
                .bg(p.green_soft)
                .text_color(p.green)
                .flex()
                .items_center()
                .justify_center()
                .child(icon),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(p.text)
                        .child(title),
                )
                .child(div().text_xs().text_color(p.muted).child(subtitle)),
        )
}

fn render_unconfigured_or_empty_block(
    has_configured_root: bool,
    unconfigured_desc: &'static str,
    busy: bool,
    p: GitNestPalette,
    cx: &mut Context<GitNestApp>,
) -> AnyElement {
    if has_configured_root {
        return render_configured_empty_scan_state(p);
    }
    div()
        .id("ws-empty-尚未创建 Workspace")
        .test_support()
        .aria_label("尚未创建 Workspace")
        .min_h(px(112.))
        .p_5()
        .flex()
        .items_start()
        .gap_3()
        .child(
            div()
                .w(px(CONTROL_H_LARGE))
                .h(px(CONTROL_H_LARGE))
                .flex_shrink_0()
                .rounded(px(RADIUS_LG))
                .bg(p.green_soft)
                .text_color(p.green)
                .flex()
                .items_center()
                .justify_center()
                .child(icon_folder().with_size(px(20.))),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .items_start()
                .gap_1p5()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(p.text)
                        .child("尚未创建 Workspace"),
                )
                .child(div().text_xs().text_color(p.muted).child(unconfigured_desc))
                .child(
                    div().mt_1p5().child(
                        style_rect_button(
                            Button::new("ws-create-primary-btn").custom(primary_button_variant(cx)),
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                        )
                        .gn_disabled(busy)
                        .icon(icon_plus())
                        .label("创建 Workspace")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.pick_and_create_workspace(window, cx);
                        })),
                    ),
                ),
        )
        .into_any_element()
}

fn render_workspace_overview_skeleton(
    two_col: bool,
    narrow: bool,
    p: GitNestPalette,
) -> impl IntoElement {
    let pad = if narrow { 16.0 } else { 20.0 };
    div()
        .id("ws-overview-skeleton")
        .test_support()
        .aria_label("正在读取 Workspace 概览")
        .size_full()
        .p(px(pad))
        .flex()
        .flex_col()
        .gap_4()
        .bg(p.canvas)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(skeleton_bar(210.0, 22.0, 6.0, p))
                .child(skeleton_bar(420.0, 12.0, 4.0, p))
                .child(skeleton_bar(260.0, 12.0, 4.0, p)),
        )
        .child(div().flex().gap_3().w_full().children((0..4).map(|_| {
            div()
                .flex_1()
                .min_h(px(104.))
                .p_4()
                .rounded(px(14.))
                .bg(p.surface)
                .border_1()
                .border_color(p.border_soft)
                .flex()
                .flex_col()
                .justify_between()
                .child(skeleton_bar(84.0, 12.0, 4.0, p))
                .child(skeleton_bar(56.0, 28.0, 6.0, p))
                .child(skeleton_bar(136.0, 10.0, 4.0, p))
        })))
        .child(
            div()
                .flex()
                .when(two_col, |el| el.flex_row())
                .when(!two_col, |el| el.flex_col())
                .gap_4()
                .w_full()
                .children((0..2).map(|_| {
                    div()
                        .flex_1()
                        .p_4()
                        .rounded(px(RADIUS_LG))
                        .bg(p.surface)
                        .border_1()
                        .border_color(p.border_soft)
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(skeleton_bar(140.0, 14.0, 4.0, p))
                        .children((0..4).map(|_| skeleton_bar(260.0, 36.0, 6.0, p)))
                })),
        )
}

fn render_workspace_collection_skeleton(narrow: bool, p: GitNestPalette) -> impl IntoElement {
    let pad = if narrow { 16.0 } else { 20.0 };
    div()
        .id("ws-collection-skeleton")
        .test_support()
        .aria_label("正在读取 Workspace")
        .size_full()
        .p(px(pad))
        .flex()
        .flex_col()
        .gap_4()
        .bg(p.canvas)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(skeleton_bar(180.0, 22.0, 6.0, p))
                .child(skeleton_bar(360.0, 12.0, 4.0, p)),
        )
        .child(
            div()
                .p_4()
                .rounded(px(RADIUS_LG))
                .bg(p.surface)
                .border_1()
                .border_color(p.border_soft)
                .flex()
                .flex_col()
                .gap_3()
                .child(skeleton_bar(160.0, 14.0, 4.0, p))
                .children((0..6).map(|_| skeleton_bar(320.0, 40.0, 6.0, p))),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitnest_core::RepositoryGroup;

    fn sample_snap(repo_id: &str, wt_id: &str) -> RepositoryStatusSnapshot {
        serde_json::from_value(serde_json::json!({
            "repositoryId": repo_id,
            "worktreeId": wt_id,
            "branch": "main",
            "head": "1234567890abcdef",
            "ahead": 0,
            "behind": 0,
            "staged": 0,
            "unstaged": 0,
            "untracked": 0,
            "conflicted": 0,
            "refreshedAt": "2026-12-26T00:00:00Z"
        }))
        .expect("valid snapshot")
    }

    #[::core::prelude::v1::test]
    fn status_labels_priorities_dedup_and_activity_filters_match_legacy() {
        assert_eq!(workspace_status_label(None), "缓存");
        let mut clean = sample_snap("r1", "w1");
        assert_eq!(workspace_status_label(Some(&clean)), "干净");
        assert_eq!(workspace_sync_label(Some(&clean)), "无上游");

        clean.upstream = Some("origin/main".into());
        assert_eq!(workspace_sync_label(Some(&clean)), "已同步");
        clean.ahead = 2;
        clean.behind = 1;
        assert_eq!(workspace_sync_label(Some(&clean)), "↑2 ↓1");

        let mut dirty = clean.clone();
        dirty.unstaged = 3;
        assert_eq!(workspace_status_label(Some(&dirty)), "3 变更");

        let mut conflicted = clean.clone();
        conflicted.conflicted = 2;
        assert_eq!(workspace_status_label(Some(&conflicted)), "2 冲突");

        let mut errored = clean.clone();
        errored.error = Some("failed".into());
        assert_eq!(workspace_status_label(Some(&errored)), "读取失败");
        assert!(
            overview_status_priority(Some(&errored)) > overview_status_priority(Some(&conflicted))
        );
        assert!(
            overview_status_priority(Some(&conflicted)) > overview_status_priority(Some(&dirty))
        );

        let mut ws = Workspace::empty("ws1", "Demo");
        let t1 = RepositoryTarget::new("r1", "w1");
        let t2 = RepositoryTarget::new("r1", "w2");
        ws.groups = vec![
            RepositoryGroup {
                id: "g1".into(),
                name: "原/根仓库".into(),
                targets: vec![t1.clone(), t2.clone()],
                collapsed: false,
            },
            RepositoryGroup {
                id: "g2".into(),
                name: "duplicate".into(),
                targets: vec![t1.clone()],
                collapsed: false,
            },
        ];
        assert_eq!(list_deduped_workspace_targets(&ws), vec![t1, t2]);

        let row = CollectionRepositoryRow {
            repository: WorkspaceRepository {
                id: "r1".into(),
                name: "alpha-core".into(),
                common_dir: "e:/ws/alpha/.git".into(),
                canonical_common_dir: "e:/ws/alpha/.git".into(),
                primary_worktree_id: Some("w1".into()),
                worktree_ids: vec!["w1".into()],
            },
            target: Some(RepositoryTarget::new("r1", "w1")),
            worktree: None,
            snapshot: Some(clean),
        };
        assert!(matches_activity_filter(&row, "alpha"));
        assert!(matches_activity_filter(&row, "1234567"));
        assert!(matches_activity_filter(&row, "origin/main"));
        assert!(!matches_activity_filter(&row, "nonexistent"));
    }
}
