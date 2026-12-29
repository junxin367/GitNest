use crate::app::{ActiveMainSurface, GitNestApp, RepoWorkbenchTab};
use crate::app_icons::{OpenInEntry, build_open_in_entries};
use crate::icons::{
    icon_activity, icon_branch, icon_check, icon_chevron, icon_close, icon_commit, icon_copy,
    icon_external, icon_filter, icon_folder, icon_plus, icon_refresh, icon_repository, icon_search,
    icon_trash, icon_warning, icon_worktree,
};
use crate::menu_popover::{
    GnContextMenuExt as _, GnMenu as PopupMenu, GnMenuItem as PopupMenuItem, MENU_SURFACE_WIDTH_PX,
    attach_open_in_app_dir_submenu, gitnest_menu_popover, menu_item,
};
use crate::theme::GitNestPalette;
use crate::ui_primitives::GnButtonCursorExt as _;
use crate::ui_primitives::gn_input_small_p;
use crate::ui_primitives::{
    AppToastTone, CONTROL_H_COMPACT, CONTROL_H_LARGE, CONTROL_H_REGULAR, DIALOG_W_COMPLEX,
    RADIUS_LG, RADIUS_MD, RADIUS_SM, configure_busy_dialog, danger_soft_button_variant,
    danger_strong_button_variant, dialog_body_max_h, empty_state_block, flat_bordered_button,
    metric_card, primary_button_variant, push_app_toast, style_rect_button, win_display_path,
};
use chrono::{DateTime, Local};
use gitnest_core::{
    RepositoryStatusSnapshot, RepositoryTarget, Workspace, WorkspaceRepository, WorkspaceWorktree,
};
use gitnest_runtime::{
    ExternalToolLauncher, WorktreeCommandImpactItem, WorktreeCommandKind,
    WorktreeCommandPreflightItem, WorktreeCommandReq, WorktreeCommandWarningItem,
    WorktreeWarningSeverity,
};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    Sizable as _, StyledExt as _, WindowExt as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    dialog::DialogFooter,
    input::{InputEvent, InputState},
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const MAX_WORKTREE_BATCH_COMMANDS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorktreeFacet {
    Primary,
    Linked,
    Detached,
    Locked,
    Prunable,
}

impl WorktreeFacet {
    pub const ALL: [(Self, &'static str); 5] = [
        (Self::Primary, "主工作目录"),
        (Self::Linked, "已登记"),
        (Self::Detached, "游离 HEAD"),
        (Self::Locked, "已锁定"),
        (Self::Prunable, "可清理登记"),
    ];

    pub fn slug(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Linked => "linked",
            Self::Detached => "detached",
            Self::Locked => "locked",
            Self::Prunable => "prunable",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorktreeStatusTone {
    Green,
    Neutral,
    Red,
    Yellow,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorktreeFilterState {
    pub facet: Option<WorktreeFacet>,
    pub only_dirty: bool,
    pub query: String,
    pub repository_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorktreeBlockedCounts {
    pub bare: usize,
    pub dirty: usize,
    pub locked: usize,
    pub primary: usize,
    pub unavailable: usize,
}

impl WorktreeBlockedCounts {
    pub fn total(&self) -> usize {
        self.bare + self.dirty + self.locked + self.primary + self.unavailable
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeDeletePlan {
    pub mode: Option<WorktreeCommandKind>,
    pub commands: Vec<WorktreeCommandReq>,
    pub eligible_count: usize,
    pub blocked: WorktreeBlockedCounts,
}

pub fn worktree_status_label(wt: &WorkspaceWorktree) -> &'static str {
    if wt.is_prunable {
        "可清理登记"
    } else if wt.is_bare {
        "裸仓库"
    } else if wt.is_primary {
        "主工作目录"
    } else if wt.is_locked {
        "已锁定"
    } else if wt.is_detached || wt.branch.is_none() {
        "游离 HEAD"
    } else {
        "已登记"
    }
}

pub fn worktree_status_tone(wt: &WorkspaceWorktree) -> WorktreeStatusTone {
    if wt.is_prunable {
        WorktreeStatusTone::Red
    } else if wt.is_bare {
        WorktreeStatusTone::Neutral
    } else if wt.is_primary {
        WorktreeStatusTone::Green
    } else if wt.is_locked || wt.is_detached || wt.branch.is_none() {
        WorktreeStatusTone::Yellow
    } else {
        WorktreeStatusTone::Neutral
    }
}

pub fn worktree_facet_ids(wt: &WorkspaceWorktree) -> Vec<WorktreeFacet> {
    let mut facets = Vec::with_capacity(4);
    if wt.is_primary {
        facets.push(WorktreeFacet::Primary);
    } else if !wt.is_prunable {
        facets.push(WorktreeFacet::Linked);
    }
    if wt.is_detached || wt.branch.is_none() {
        facets.push(WorktreeFacet::Detached);
    }
    if wt.is_locked {
        facets.push(WorktreeFacet::Locked);
    }
    if wt.is_prunable {
        facets.push(WorktreeFacet::Prunable);
    }
    facets
}

pub fn is_worktree_snapshot_dirty(snap: Option<&RepositoryStatusSnapshot>) -> bool {
    snap.is_some_and(|s| s.staged > 0 || s.unstaged > 0 || s.untracked > 0 || s.conflicted > 0)
}

pub fn is_worktree_snapshot_ready_for_delete(snap: Option<&RepositoryStatusSnapshot>) -> bool {
    snap.is_some_and(|s| {
        !s.stale && !s.refresh_pending && s.error.is_none() && s.operation_state.is_none()
    })
}

pub fn active_worktree_filter_count(filters: &WorktreeFilterState) -> usize {
    usize::from(filters.facet.is_some())
        + usize::from(filters.only_dirty)
        + usize::from(!filters.repository_id.is_empty())
        + usize::from(!filters.query.trim().is_empty())
}

pub fn toggle_worktree_facet(
    selected: Option<WorktreeFacet>,
    facet: WorktreeFacet,
) -> Option<WorktreeFacet> {
    if selected == Some(facet) {
        None
    } else {
        Some(facet)
    }
}

pub fn matches_worktree_filters(
    wt: &WorkspaceWorktree,
    snap: Option<&RepositoryStatusSnapshot>,
    filters: &WorktreeFilterState,
) -> bool {
    if !filters.repository_id.is_empty() && wt.repository_id != filters.repository_id {
        return false;
    }
    if let Some(f) = filters.facet
        && !worktree_facet_ids(wt).contains(&f)
    {
        return false;
    }
    if filters.only_dirty && !is_worktree_snapshot_dirty(snap) {
        return false;
    }
    let q = filters.query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let branch_txt = wt.branch.as_deref().unwrap_or("游离 HEAD");
    let kind_txt = worktree_status_label(wt);
    let loc_txt = if wt.is_prunable {
        "目录不存在 可清理 失效"
    } else {
        "目录存在"
    };
    let lock_txt = wt.lock_reason.as_deref().unwrap_or("");
    let prune_txt = wt.prune_reason.as_deref().unwrap_or("");

    [
        wt.name.as_str(),
        branch_txt,
        wt.path.as_str(),
        wt.head.as_str(),
        kind_txt,
        loc_txt,
        lock_txt,
        prune_txt,
    ]
    .iter()
    .any(|v| v.to_lowercase().contains(&q))
}

pub fn build_worktree_delete_plan(
    worktrees: &[WorkspaceWorktree],
    snapshots: &HashMap<String, RepositoryStatusSnapshot>,
    facet: Option<WorktreeFacet>,
) -> WorktreeDeletePlan {
    let mut blocked = WorktreeBlockedCounts::default();
    let Some(f) = facet else {
        return WorktreeDeletePlan {
            mode: None,
            commands: Vec::new(),
            eligible_count: 0,
            blocked,
        };
    };

    if f == WorktreeFacet::Prunable {
        let mut seen_repos = HashSet::new();
        let mut repo_order = Vec::new();
        let mut eligible_count = 0usize;
        for wt in worktrees {
            if wt.is_bare {
                blocked.bare += 1;
            } else if wt.is_primary {
                blocked.primary += 1;
            } else if wt.is_locked {
                blocked.locked += 1;
            } else if !wt.is_prunable {
                blocked.unavailable += 1;
            } else {
                eligible_count += 1;
                if seen_repos.insert(wt.repository_id.clone()) {
                    repo_order.push(wt.repository_id.clone());
                }
            }
        }
        let commands = repo_order
            .into_iter()
            .map(|repository_id| WorktreeCommandReq::Prune { repository_id })
            .collect();
        return WorktreeDeletePlan {
            mode: Some(WorktreeCommandKind::Prune),
            commands,
            eligible_count,
            blocked,
        };
    }

    let mut commands = Vec::new();
    for wt in worktrees {
        if wt.is_bare {
            blocked.bare += 1;
            continue;
        }
        if wt.is_primary {
            blocked.primary += 1;
            continue;
        }
        let key = format!("{}:{}", wt.repository_id, wt.id);
        let snap = snapshots.get(&key);
        if !is_worktree_snapshot_ready_for_delete(snap) {
            blocked.unavailable += 1;
            continue;
        }
        if is_worktree_snapshot_dirty(snap) {
            blocked.dirty += 1;
            continue;
        }
        if wt.is_locked {
            blocked.locked += 1;
            continue;
        }
        if wt.is_prunable {
            blocked.unavailable += 1;
            continue;
        }
        commands.push(WorktreeCommandReq::Remove {
            worktree_id: wt.id.clone(),
        });
    }
    let eligible_count = commands.len();
    WorktreeDeletePlan {
        mode: Some(WorktreeCommandKind::Remove),
        commands,
        eligible_count,
        blocked,
    }
}

pub fn worktree_delete_action_title(
    plan: &WorktreeDeletePlan,
    facet: Option<WorktreeFacet>,
    busy: bool,
) -> String {
    if plan.commands.len() > MAX_WORKTREE_BATCH_COMMANDS {
        return format!(
            "当前范围需要 {} 个命令，一次最多处理 {} 个；请缩小筛选范围",
            plan.commands.len(),
            MAX_WORKTREE_BATCH_COMMANDS
        );
    }
    if busy {
        return "已有 Worktree 操作正在处理".into();
    }
    let Some(f) = facet else {
        return "选择 Worktree 类型后可删除".into();
    };
    if f == WorktreeFacet::Primary {
        if plan.blocked.bare > 0 && plan.blocked.primary > 0 {
            return "主工作目录和裸仓库不能删除".into();
        }
        if plan.blocked.bare > 0 {
            return "裸仓库没有可删除的 Worktree 工作目录".into();
        }
        return "主工作目录不能删除".into();
    }
    if plan.mode == Some(WorktreeCommandKind::Prune) {
        if plan.commands.is_empty() {
            return if plan.blocked.locked > 0 {
                "锁定的失效登记需先解锁后才能清除".into()
            } else {
                "当前范围没有可安全清除的失效登记".into()
            };
        }
        return format!(
            "当前筛选命中 {} 条失效登记；清除将按 {} 个仓库执行，并以预检范围为准；不会删除目录",
            plan.eligible_count,
            plan.commands.len()
        );
    }
    if !plan.commands.is_empty() {
        let suffix = if plan.blocked.total() > 0 {
            "；不符合安全条件的项会保留"
        } else {
            ""
        };
        return format!(
            "将先预检，再删除当前筛选中的 {} 个干净 Worktree 目录与 Git 登记{suffix}",
            plan.eligible_count
        );
    }
    if plan.blocked.dirty > 0 {
        return "有变更的 Worktree 不能删除".into();
    }
    if plan.blocked.bare > 0 {
        return "裸仓库没有可删除的 Worktree 工作目录".into();
    }
    if plan.blocked.locked > 0 {
        return "锁定 Worktree 需先解锁后才能删除".into();
    }
    if plan.blocked.primary > 0 {
        return "主工作目录不能删除".into();
    }
    if plan.blocked.unavailable > 0 {
        return "Worktree 状态未就绪、正在刷新或登记已失效，暂不能删除".into();
    }
    "当前筛选没有可删除的 Worktree".into()
}

pub struct WorktreeUiState {
    pub create_open: bool,
    pub create_path_input: Entity<InputState>,
    pub create_branch_input: Entity<InputState>,
    pub create_start_point_input: Entity<InputState>,
    pub repo_filter_open: bool,
    pub repo_filters: WorktreeFilterState,
    pub repo_filter_input: Entity<InputState>,
    pub repo_filter_btn_focus: FocusHandle,
    pub repo_scope_id: String,
    pub ws_filter_open: bool,
    pub ws_filters: WorktreeFilterState,
    pub ws_filter_input: Entity<InputState>,
    pub ws_filter_btn_focus: FocusHandle,
    pub ws_repo_trigger_focus: FocusHandle,
    pub ws_scope_id: String,
    pub single_active: Option<WorktreeCommandKind>,
    pub batch_active: Option<WorktreeCommandKind>,
    pub dialog_submitting: bool,
    pub directory_opening: bool,
    pub last_opened_dir: Option<String>,
}

impl WorktreeUiState {
    pub fn new(window: &mut Window, cx: &mut Context<GitNestApp>) -> (Self, Vec<Subscription>) {
        let create_path_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("C:\\worktrees\\feature-name"));
        let create_branch_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("feature/worktree"));
        let create_start_point_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("HEAD 或提交"));
        let repo_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("筛选分支、路径或状态"));
        let ws_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("筛选分支、路径或状态"));

        let mut subs = Vec::new();
        subs.push(cx.subscribe(&create_path_input, |_, _, _: &InputEvent, cx| cx.notify()));
        subs.push(cx.subscribe(&create_branch_input, |_, _, _: &InputEvent, cx| cx.notify()));
        subs.push(
            cx.subscribe(&create_start_point_input, |_, _, _: &InputEvent, cx| {
                cx.notify()
            }),
        );
        subs.push(
            cx.subscribe(&repo_filter_input, |this, inp, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.wt_ui.repo_filters.query = inp.read(cx).value().to_string();
                    cx.notify();
                }
            }),
        );
        subs.push(
            cx.subscribe(&ws_filter_input, |this, inp, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.wt_ui.ws_filters.query = inp.read(cx).value().to_string();
                    cx.notify();
                }
            }),
        );

        let state = Self {
            create_open: false,
            create_path_input,
            create_branch_input,
            create_start_point_input,
            repo_filter_open: false,
            repo_filters: WorktreeFilterState::default(),
            repo_filter_input,
            repo_filter_btn_focus: cx.focus_handle(),
            repo_scope_id: String::new(),
            ws_filter_open: false,
            ws_filters: WorktreeFilterState::default(),
            ws_filter_input,
            ws_filter_btn_focus: cx.focus_handle(),
            ws_repo_trigger_focus: cx.focus_handle(),
            ws_scope_id: String::new(),
            single_active: None,
            batch_active: None,
            dialog_submitting: false,
            directory_opening: false,
            last_opened_dir: None,
        };
        (state, subs)
    }
}

fn short_head_str(head: &str) -> String {
    let trimmed = head.trim();
    if trimmed.is_empty() || trimmed == "UNBORN" {
        "—".into()
    } else {
        trimmed.chars().take(7).collect()
    }
}

fn format_expiry_local(iso: &str) -> String {
    DateTime::parse_from_rfc3339(iso)
        .map(|dt| dt.with_timezone(&Local).format("%H:%M:%S").to_string())
        .unwrap_or_else(|_| "短期内".into())
}

fn earliest_expiry_str(preflights: &[WorktreeCommandPreflightItem]) -> String {
    preflights
        .iter()
        .min_by_key(|pf| {
            DateTime::parse_from_rfc3339(&pf.expires_at)
                .map(|dt| dt.timestamp_millis())
                .unwrap_or(i64::MAX)
        })
        .map(|pf| format_expiry_local(&pf.expires_at))
        .unwrap_or_else(|| "短期内".into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorktreeToastScope {
    SingleCommand,
    SingleRepoBatch,
    CrossRepoBatch,
}

impl WorktreeToastScope {
    fn titles(self) -> (&'static str, &'static str) {
        match self {
            Self::SingleCommand | Self::CrossRepoBatch => {
                ("Worktree 操作状态", "Worktree 操作未完成")
            }
            Self::SingleRepoBatch => ("Worktree 批量操作状态", "Worktree 批量操作未完成"),
        }
    }
}

impl GitNestApp {
    pub fn sync_worktree_ui_scopes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ws = &self.runtime_snap.workspace;
        if self.wt_ui.ws_scope_id != ws.id {
            self.wt_ui.ws_scope_id = ws.id.clone();
            self.wt_ui.ws_filter_open = false;
            self.wt_ui.ws_filters = WorktreeFilterState::default();
            self.wt_ui
                .ws_filter_input
                .update(cx, |s, cx| s.set_value("", window, cx));
        }

        let repo_ids_with_wts: HashSet<&str> = ws
            .worktrees
            .iter()
            .map(|w| w.repository_id.as_str())
            .collect();
        if !self.wt_ui.ws_filters.repository_id.is_empty()
            && !repo_ids_with_wts.contains(self.wt_ui.ws_filters.repository_id.as_str())
        {
            self.wt_ui.ws_filters.repository_id.clear();
        }
        if let Some(f) = self.wt_ui.ws_filters.facet
            && !ws
                .worktrees
                .iter()
                .any(|w| worktree_facet_ids(w).contains(&f))
        {
            self.wt_ui.ws_filters.facet = None;
        }

        if let Some(target) = self.current_target() {
            if self.wt_ui.repo_scope_id != target.repository_id {
                self.wt_ui.repo_scope_id = target.repository_id.clone();
                self.wt_ui.create_open = false;
                self.wt_ui.repo_filter_open = false;
                self.wt_ui.repo_filters = WorktreeFilterState::default();
                self.wt_ui
                    .repo_filter_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.wt_ui
                    .create_path_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.wt_ui
                    .create_branch_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.wt_ui
                    .create_start_point_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
            }
            if let Some(f) = self.wt_ui.repo_filters.facet {
                let any_in_repo = ws
                    .worktrees
                    .iter()
                    .filter(|w| w.repository_id == target.repository_id)
                    .any(|w| worktree_facet_ids(w).contains(&f));
                if !any_in_repo {
                    self.wt_ui.repo_filters.facet = None;
                }
            }
        }
    }

    pub fn handle_worktree_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.surface == ActiveMainSurface::RepositoryWorkbench
            && self.repo_tab == RepoWorkbenchTab::Worktrees
            && self.wt_ui.repo_filter_open
        {
            self.wt_ui.repo_filter_open = false;
            self.wt_ui.repo_filters.query.clear();
            self.wt_ui
                .repo_filter_input
                .update(cx, |s, cx| s.set_value("", window, cx));
            window.focus(&self.wt_ui.repo_filter_btn_focus, cx);
            cx.notify();
            return true;
        }
        if self.surface == ActiveMainSurface::WorkspaceMatrix
            && self.workspace_tab == gitnest_core::WorkspaceTabPreference::Worktrees
            && self.wt_ui.ws_filter_open
        {
            self.wt_ui.ws_filter_open = false;
            self.wt_ui.ws_filters.query.clear();
            self.wt_ui
                .ws_filter_input
                .update(cx, |s, cx| s.set_value("", window, cx));
            window.focus(&self.wt_ui.ws_filter_btn_focus, cx);
            cx.notify();
            return true;
        }
        false
    }

    pub fn is_worktree_single_busy(&self, repository_id: &str) -> bool {
        if self.wt_ui.single_active.is_some() || self.wt_ui.dialog_submitting {
            return true;
        }
        let prefix = format!("{repository_id}:");
        self.runtime_snap.operations.iter().any(|op| {
            op.state.is_active()
                && op.kind.starts_with("worktree-")
                && op.target_ids.iter().any(|id| id.starts_with(&prefix))
        })
    }

    pub fn is_worktree_batch_busy(&self, repository_id: Option<&str>) -> bool {
        if self.wt_ui.batch_active.is_some() || self.wt_ui.dialog_submitting {
            return true;
        }
        let prefix = repository_id.map(|r| format!("{r}:"));
        self.runtime_snap.operations.iter().any(|op| {
            op.state.is_active()
                && (op.kind == "worktree-prune" || op.kind == "worktree-remove")
                && match prefix.as_deref() {
                    Some(p) => op.target_ids.iter().any(|id| id.starts_with(p)),
                    None => true,
                }
        })
    }

    pub fn choose_worktree_directory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(mock_dir) = std::env::var("GITNEST_TEST_PICK_WORKTREE_DIR")
            && !mock_dir.trim().is_empty()
        {
            let picked = PathBuf::from(mock_dir.trim());
            self.runtime.authorize_selected_worktree_directory(&picked);
            let picked_str = picked.to_string_lossy().into_owned();
            self.wt_ui.create_path_input.update(cx, |s, cx| {
                s.set_value(picked_str, window, cx);
            });
            cx.notify();
            return;
        }

        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let folder = rfd::AsyncFileDialog::new().pick_folder().await;
            if let Some(handle) = folder {
                let picked = handle.path().to_path_buf();
                rt.authorize_selected_worktree_directory(&picked);
                let picked_str = picked.to_string_lossy().into_owned();
                let _ = this.update_in(cx, |app, win, cx| {
                    app.wt_ui.create_path_input.update(cx, |s, cx| {
                        s.set_value(picked_str, win, cx);
                    });
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn open_worktree_card_directory(
        &mut self,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.wt_ui.directory_opening {
            return;
        }
        self.wt_ui.last_opened_dir = Some(path.clone());
        let suppress = std::env::var("GITNEST_SUPPRESS_EXPLORER_SPAWN")
            .ok()
            .is_some_and(|v| v.trim() == "1");
        if suppress {
            if !Path::new(&path).is_dir() {
                push_app_toast(
                    window,
                    cx,
                    "无法打开 Worktree 目录",
                    "无法在系统文件管理器中打开该目录。",
                    AppToastTone::Error,
                );
            }
            cx.notify();
            return;
        }

        self.wt_ui.directory_opening = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    ExternalToolLauncher::open_directory(
                        gitnest_core::ExternalToolKind::Explorer,
                        Path::new(&path),
                    )
                })
                .await;
            let _ = this.update_in(cx, |app, win, cx| {
                app.wt_ui.directory_opening = false;
                if let Err(err) = res {
                    push_app_toast(
                        win,
                        cx,
                        "无法打开 Worktree 目录",
                        err.to_string(),
                        AppToastTone::Error,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn request_single_worktree_command(
        &mut self,
        req: WorktreeCommandReq,
        clear_create_form_on_accept: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.wt_ui.single_active.is_some() || self.wt_ui.dialog_submitting {
            return;
        }
        let kind = req.kind();
        self.wt_ui.single_active = Some(kind);
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let pf_res = cx
                .background_spawn({
                    let rt_pf = Arc::clone(&rt);
                    let req_pf = req.clone();
                    async move { rt_pf.block_on(rt_pf.preflight_worktree_command(req_pf)) }
                })
                .await;

            match pf_res {
                Err(err) => {
                    let _ = this.update_in(cx, |app, win, cx| {
                        app.wt_ui.single_active = None;
                        push_app_toast(
                            win,
                            cx,
                            "Worktree 操作未完成",
                            err.to_string(),
                            AppToastTone::Error,
                        );
                        cx.notify();
                    });
                }
                Ok(pf) if pf.confirmation_required => {
                    let _ = this.update_in(cx, |app, win, cx| {
                        app.wt_ui.single_active = None;
                        if clear_create_form_on_accept {
                            app.wt_ui.create_open = false;
                        }
                        app.open_worktree_preflight_dialog(
                            vec![pf],
                            WorktreeToastScope::SingleCommand,
                            win,
                            cx,
                        );
                        cx.notify();
                    });
                }
                Ok(pf) => {
                    let _ = this.update_in(cx, |_, win, cx| {
                        push_app_toast(
                            win,
                            cx,
                            "Worktree 操作状态",
                            format!("{} 已加入操作中心。", kind.label()),
                            AppToastTone::Success,
                        );
                    });
                    let exec_res = cx
                        .background_spawn(async move {
                            rt.block_on(rt.execute_worktree_command(
                                pf.command,
                                &pf.preflight_id,
                                false,
                            ))
                        })
                        .await;
                    let _ = this.update_in(cx, |app, win, cx| {
                        app.wt_ui.single_active = None;
                        app.sync_from_runtime(cx);
                        match exec_res {
                            Ok((_, msg)) => push_app_toast(
                                win,
                                cx,
                                "Worktree 操作状态",
                                msg,
                                AppToastTone::Success,
                            ),
                            Err(err) => push_app_toast(
                                win,
                                cx,
                                "Worktree 操作未完成",
                                err.to_string(),
                                AppToastTone::Error,
                            ),
                        }
                    });
                }
            }
        })
        .detach();
    }

    pub fn request_batch_worktree_commands(
        &mut self,
        commands: Vec<WorktreeCommandReq>,
        scope: WorktreeToastScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if commands.is_empty() || self.wt_ui.batch_active.is_some() || self.wt_ui.dialog_submitting
        {
            return;
        }
        let (_, err_title) = scope.titles();
        if commands.len() > MAX_WORKTREE_BATCH_COMMANDS {
            push_app_toast(
                window,
                cx,
                err_title,
                format!(
                    "一次最多处理 {MAX_WORKTREE_BATCH_COMMANDS} 个 Worktree 命令，请缩小筛选范围后重试。"
                ),
                AppToastTone::Error,
            );
            return;
        }
        let first_kind = commands[0].kind();
        if commands.iter().any(|c| c.kind() != first_kind) {
            push_app_toast(
                window,
                cx,
                err_title,
                "一次只能批量处理同一种 Worktree 操作。",
                AppToastTone::Error,
            );
            return;
        }

        self.wt_ui.batch_active = Some(first_kind);
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let pf_res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let mut out = Vec::with_capacity(commands.len());
                        for cmd in commands {
                            out.push(rt.preflight_worktree_command(cmd).await?);
                        }
                        Ok::<Vec<WorktreeCommandPreflightItem>, gitnest_core::GitNestError>(out)
                    })
                })
                .await;

            let _ = this.update_in(cx, |app, win, cx| {
                app.wt_ui.batch_active = None;
                match pf_res {
                    Ok(pfs) => {
                        app.open_worktree_preflight_dialog(pfs, scope, win, cx);
                    }
                    Err(err) => {
                        push_app_toast(win, cx, err_title, err.to_string(), AppToastTone::Error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_lock_worktree_dialog(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request_single_worktree_command(
            WorktreeCommandReq::Lock {
                worktree_id: target.worktree_id,
                reason: None,
            },
            false,
            window,
            cx,
        );
    }

    pub fn open_create_worktree_dialog(
        &mut self,
        _repository_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(t) = self.current_target() {
            self.switch_repo_tab(RepoWorkbenchTab::Worktrees, t, window, cx);
        }
        self.wt_ui.create_open = true;
        cx.notify();
    }

    pub fn open_worktree_preflight_dialog(
        &mut self,
        preflights: Vec<WorktreeCommandPreflightItem>,
        scope: WorktreeToastScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if preflights.is_empty() {
            return;
        }
        let ent = cx.entity().clone();
        let ws_snapshot = self.runtime_snap.workspace.clone();
        window.open_dialog(cx, move |dialog, window, cx| {
            let p = GitNestPalette::from_cx(cx);
            let body_max_h = dialog_body_max_h(window, true);
            let app_ref = ent.read(cx);
            let busy = app_ref.wt_ui.dialog_submitting;
            let primary_pf = &preflights[0];
            let first_kind = primary_pf.command.kind();
            let batch_type = preflights
                .iter()
                .all(|pf| pf.command.kind() == first_kind)
                .then_some(first_kind);

            let impacts: Vec<&WorktreeCommandImpactItem> =
                preflights.iter().flat_map(|pf| pf.impacts.iter()).collect();
            let mut seen_warn = HashSet::new();
            let mut warnings: Vec<&WorktreeCommandWarningItem> = Vec::new();
            for w in preflights.iter().flat_map(|pf| pf.warnings.iter()) {
                let key = format!("{}:{:?}:{}", w.code, w.severity, w.message);
                if seen_warn.insert(key) {
                    warnings.push(w);
                }
            }

            let dangerous = warnings
                .iter()
                .any(|w| w.severity == WorktreeWarningSeverity::Danger);
            let target_summary = if preflights.len() == 1 {
                primary_pf.target_summary.clone()
            } else if batch_type == Some(WorktreeCommandKind::Prune) {
                format!(
                    "{} 个仓库，共 {} 条失效登记",
                    preflights.len(),
                    impacts.len()
                )
            } else if batch_type == Some(WorktreeCommandKind::Remove) {
                format!("{} 个 Worktree 目录与 Git 登记", preflights.len())
            } else {
                format!("{} 个 Worktree 操作", preflights.len())
            };
            let expiry_txt = earliest_expiry_str(&preflights);
            let confirm_label = if busy {
                "正在提交…".to_string()
            } else if batch_type == Some(WorktreeCommandKind::Remove) {
                if preflights.len() == 1 {
                    "确认删除 Worktree".to_string()
                } else {
                    format!("确认删除 {} 个 Worktree", preflights.len())
                }
            } else {
                "确认并执行".to_string()
            };

            let confirm_btn = {
                let base = style_rect_button(
                    Button::new("wt-cmd-dialog-confirm"),
                    CONTROL_H_COMPACT,
                    true,
                    1200.0,
                )
                .gn_disabled(busy)
                .icon(if busy {
                    icon_refresh().xsmall()
                } else if dangerous {
                    icon_warning().xsmall()
                } else {
                    icon_check().xsmall()
                })
                .label(confirm_label);
                if dangerous {
                    base.custom(danger_strong_button_variant(cx)).bg(p.red)
                } else {
                    base.custom(primary_button_variant(cx)).bg(p.primary_fill)
                }
            };

            let pfs_confirm = preflights.clone();
            let ent_confirm = ent.clone();
            configure_busy_dialog(dialog, DIALOG_W_COMPLEX, busy)
                .title(first_kind.label())
                .centered()
                .child(render_worktree_dialog_body(
                    &target_summary,
                    &expiry_txt,
                    &impacts,
                    &warnings,
                    &ws_snapshot,
                    body_max_h,
                    p,
                ))
                .footer(
                    DialogFooter::new()
                        .child(
                            flat_bordered_button(
                                "wt-cmd-dialog-cancel",
                                CONTROL_H_COMPACT,
                                true,
                                1200.0,
                                cx,
                            )
                            .gn_disabled(busy)
                            .label("取消")
                            .on_click(|_, win, cx| win.close_dialog(cx)),
                        )
                        .child(confirm_btn.on_click(move |_, win, cx| {
                            let items = pfs_confirm.clone();
                            ent_confirm.update(cx, |app, cx| {
                                app.confirm_worktree_preflights(items, scope, win, cx);
                            });
                        })),
                )
        });
    }

    fn confirm_worktree_preflights(
        &mut self,
        preflights: Vec<WorktreeCommandPreflightItem>,
        scope: WorktreeToastScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if preflights.is_empty() || self.wt_ui.dialog_submitting {
            return;
        }
        self.wt_ui.dialog_submitting = true;
        cx.notify();

        let (ok_title, err_title) = scope.titles();
        let first_label = preflights[0].command.kind().label();
        let count = preflights.len();
        let rt = Arc::clone(&self.runtime);

        cx.spawn_in(window, async move |this, cx| {
            let outcomes = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let mut succ_msgs = Vec::new();
                        let mut first_err: Option<String> = None;
                        for pf in preflights {
                            match rt
                                .execute_worktree_command(pf.command, &pf.preflight_id, true)
                                .await
                            {
                                Ok((_, msg)) => succ_msgs.push(msg),
                                Err(e) => {
                                    if first_err.is_none() {
                                        first_err = Some(e.to_string());
                                    }
                                }
                            }
                        }
                        (succ_msgs, first_err)
                    })
                })
                .await;

            let _ = this.update_in(cx, |app, win, cx| {
                app.wt_ui.dialog_submitting = false;
                win.close_dialog(cx);
                app.sync_from_runtime(cx);
                app.sync_worktree_ui_scopes(win, cx);

                let (succ_msgs, first_err) = outcomes;
                if let Some(err) = first_err {
                    let msg = if succ_msgs.is_empty() {
                        err
                    } else {
                        format!("已完成 {} 项，部分失败：{err}", succ_msgs.len())
                    };
                    push_app_toast(win, cx, err_title, msg, AppToastTone::Error);
                } else {
                    let msg = if count == 1 {
                        succ_msgs
                            .into_iter()
                            .next()
                            .unwrap_or_else(|| format!("{first_label} 已完成。"))
                    } else {
                        format!("已完成 {count} 个{first_label}。")
                    };
                    push_app_toast(win, cx, ok_title, msg, AppToastTone::Success);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn render_worktree_dialog_body(
    target_summary: &str,
    expiry_txt: &str,
    impacts: &[&WorktreeCommandImpactItem],
    warnings: &[&WorktreeCommandWarningItem],
    ws: &Workspace,
    body_max_h: f32,
    p: GitNestPalette,
) -> impl IntoElement + use<> {
    div()
        .id("worktree-command-dialog-description")
        .test_support()
        .max_h(px(body_max_h))
        .overflow_y_scrollbar()
        .flex()
        .flex_col()
        .gap_3()
        .text_xs()
        .child(
            div()
                .p_3()
                .rounded(px(RADIUS_MD))
                .bg(p.surface_2)
                .border_1()
                .border_color(p.border_soft)
                .flex()
                .flex_col()
                .gap_0p5()
                .child(div().text_color(p.muted).child("目标"))
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(p.text)
                        .child(target_summary.to_string()),
                )
                .child(
                    div()
                        .text_color(p.muted)
                        .child(format!("预检有效至 {expiry_txt}")),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .font_semibold()
                        .text_color(p.text)
                        .child("精确影响范围"),
                )
                .children(impacts.iter().map(|imp| {
                    let wt_opt = ws.find_worktree(&imp.target.worktree_id);
                    let repo_opt = ws.find_repository(&imp.target.repository_id);
                    let name = wt_opt
                        .map(|w| w.name.clone())
                        .or_else(|| repo_opt.map(|r| r.name.clone()))
                        .unwrap_or_else(|| imp.target.repository_id.clone());
                    let path_txt = wt_opt
                        .map(|w| w.path.clone())
                        .unwrap_or_else(|| imp.target.worktree_id.clone());

                    div()
                        .p_2p5()
                        .rounded(px(RADIUS_MD))
                        .bg(p.surface_2)
                        .border_1()
                        .border_color(p.border_soft)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .font_semibold()
                                        .text_color(p.text)
                                        .child(imp.summary.clone()),
                                )
                                .child(div().text_color(p.muted).child(name)),
                        )
                        .child(
                            div()
                                .font_family("Cascadia Code")
                                .text_color(p.muted)
                                .truncate()
                                .child(path_txt),
                        )
                        .child(div().text_color(p.text_soft).child(imp.detail.clone()))
                })),
        )
        .when(!warnings.is_empty(), |el| {
            el.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .font_semibold()
                            .text_color(p.text)
                            .child("提示与风险"),
                    )
                    .children(warnings.iter().map(|w| {
                        let (fg, bg, bd, is_info) = match w.severity {
                            WorktreeWarningSeverity::Info => (
                                p.text_soft,
                                p.surface_2,
                                p.border_soft,
                                true,
                            ),
                            WorktreeWarningSeverity::Warning => (
                                p.yellow,
                                p.yellow_soft,
                                p.yellow.opacity(0.32),
                                false,
                            ),
                            WorktreeWarningSeverity::Danger => (
                                p.red,
                                p.red_soft,
                                p.red.opacity(0.35),
                                false,
                            ),
                        };
                        div()
                            .p_2p5()
                            .rounded(px(RADIUS_MD))
                            .bg(bg)
                            .border_1()
                            .border_color(bd)
                            .flex()
                            .items_start()
                            .gap_2()
                            .text_color(fg)
                            .child(if is_info {
                                icon_activity().xsmall()
                            } else {
                                icon_warning().xsmall()
                            })
                            .child(div().flex_1().child(w.message.clone()))
                    })),
            )
        })
        .child(
            div()
                .p_2p5()
                .rounded(px(RADIUS_MD))
                .bg(p.surface_2)
                .border_1()
                .border_color(p.border_soft)
                .flex()
                .items_start()
                .gap_2()
                .text_color(p.text_soft)
                .child(icon_activity().xsmall())
                .child(
                    div().flex_1().child(
                        "入队前和实际执行前会重新校验 Git 登记、目录状态与候选集合；任何变化都会使本次确认失效。",
                    ),
                ),
        )
}

fn format_workspace_scan_time(iso: Option<&str>) -> String {
    let Some(raw) = iso else {
        return "尚未执行扫描".into();
    };
    DateTime::parse_from_rfc3339(raw)
        .map(|dt| format!("最近扫描 {}", dt.with_timezone(&Local).format("%H:%M")))
        .unwrap_or_else(|_| "尚未执行扫描".into())
}

impl GitNestApp {
    /// 1:1 还原旧版 `RepositoryWorktrees.tsx` 单仓 Worktrees 视图 (`M5-01`..`M5-08`, `M5-11`)
    pub fn render_worktrees_tab(
        &self,
        target: &RepositoryTarget,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let ws = &self.runtime_snap.workspace;
        let repo_opt = ws.find_repository(&target.repository_id);
        let Some(repo) = repo_opt else {
            return div()
                .id("repo-worktrees-invalid-empty")
                .test_support()
                .size_full()
                .p_6()
                .bg(p.canvas)
                .child(
                    div()
                        .rounded(px(RADIUS_LG))
                        .bg(p.surface)
                        .border_1()
                        .border_color(p.border_soft)
                        .child(empty_state_block(
                            icon_warning(),
                            "仓库实例已不可用",
                            "请从左侧 Workspace 树重新选择一个有效仓库。",
                            None,
                            p,
                        )),
                )
                .into_any_element();
        };

        let repo_id = repo.id.clone();
        let repo_name = repo.name.clone();
        let worktrees: Vec<WorkspaceWorktree> = ws
            .worktrees
            .iter()
            .filter(|w| w.repository_id == repo_id)
            .cloned()
            .collect();
        let total_wt = worktrees.len();
        let prunable_count = worktrees.iter().filter(|w| w.is_prunable).count();
        let present_count = total_wt.saturating_sub(prunable_count);
        let detached_count = worktrees
            .iter()
            .filter(|w| w.is_detached || w.branch.is_none())
            .count();

        let create_open = self.wt_ui.create_open;
        let single_busy = self.is_worktree_single_busy(&repo_id);
        let toggle_btn = style_rect_button(
            Button::new("wt-toggle-create-btn"),
            CONTROL_H_COMPACT,
            true,
            1200.0,
        )
        .custom(primary_button_variant(cx))
        .bg(p.primary_fill)
        .icon(if create_open {
            icon_close().xsmall()
        } else {
            icon_plus().xsmall()
        })
        .label(if create_open {
            "收起创建"
        } else {
            "新建 Worktree"
        })
        .on_click(cx.listener(|this, _, _, cx| {
            this.wt_ui.create_open = !this.wt_ui.create_open;
            cx.notify();
        }));

        div()
            .id("repo-worktrees-scroll")
            .test_support()
            .flex()
            .flex_col()
            .size_full()
            .p_5()
            .gap_4()
            .bg(p.canvas)
            .overflow_y_scrollbar()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .min_w(px(220.))
                            .flex_1()
                            .child(
                                div()
                                    .text_xl()
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child(format!("{repo_name} Worktrees")),
                            )
                            .child(
                                div().text_xs().text_color(p.muted).child(format!(
                                    "显示本次只读扫描得到的登记数量与当前工作目录。聚合仓库可展开全部 {total_wt} 条实际登记路径。"
                                )),
                            ),
                    )
                    .child(toggle_btn),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .w_full()
                    .child(metric_card(
                        "已登记",
                        total_wt,
                        "包含当前主工作目录",
                        p.purple,
                        p.purple_soft,
                        icon_worktree(),
                        p,
                    ))
                    .child(metric_card(
                        "目录存在",
                        present_count,
                        "按可清理记录反推",
                        p.green,
                        p.green_soft,
                        icon_check(),
                        p,
                    ))
                    .child(metric_card(
                        "可清理",
                        prunable_count,
                        "gitdir 指向不存在位置",
                        p.red,
                        p.red_soft,
                        icon_warning(),
                        p,
                    ))
                    .child(metric_card(
                        "游离 HEAD",
                        detached_count,
                        "未关联本地分支",
                        p.yellow,
                        p.yellow_soft,
                        icon_branch(),
                        p,
                    )),
            )
            .when(create_open, |el| {
                el.child(self.render_create_and_safety_grid(&repo_id, single_busy, p, cx))
            })
            .child(if worktrees.is_empty() {
                div()
                    .rounded(px(RADIUS_LG))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border_soft)
                    .child(empty_state_block(
                        icon_worktree(),
                        "没有可展示的 Worktree",
                        "创建或修复 Worktree 后会显示在这里。",
                        None,
                        p,
                    ))
                    .into_any_element()
            } else {
                self.render_worktree_inventory_section(
                    false,
                    Some(&repo_id),
                    &worktrees,
                    &[repo.clone()],
                    p,
                    cx,
                )
                .into_any_element()
            })
            .into_any_element()
    }

    fn render_create_and_safety_grid(
        &self,
        repository_id: &str,
        busy: bool,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let path_val = self.wt_ui.create_path_input.read(cx).value().to_string();
        let can_submit = !busy && !path_val.trim().is_empty();
        let creating = self.wt_ui.single_active == Some(WorktreeCommandKind::Create);
        let repo_id_owned = repository_id.to_string();

        let submit_btn = {
            let base = style_rect_button(
                Button::new("wt-submit-create-btn"),
                CONTROL_H_COMPACT,
                true,
                1200.0,
            )
            .gn_disabled(!can_submit)
            .icon(if creating {
                icon_refresh().xsmall()
            } else {
                icon_plus().xsmall()
            })
            .label(if creating {
                "预检中…"
            } else {
                "预检并创建"
            });
            if can_submit {
                base.custom(primary_button_variant(cx)).bg(p.primary_fill)
            } else {
                base.custom(
                    ButtonCustomVariant::new(cx)
                        .color(p.surface_2)
                        .foreground(p.muted)
                        .hover_foreground(p.muted)
                        .hover(p.surface_2)
                        .active(p.surface_2),
                )
                .bg(p.surface_2)
                .border_1()
                .border_color(p.border_soft)
            }
        };

        div()
            .id("worktree-create-panel")
            .test_support()
            .w_full()
            .flex()
            .flex_wrap()
            .items_start()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w(px(360.))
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
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child(icon_plus().xsmall())
                                    .child("创建 Worktree"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child("已有分支或新分支；留空分支将创建游离 HEAD"),
                            ),
                    )
                    .child(
                        div()
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .text_xs()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .font_medium()
                                            .text_color(p.text_soft)
                                            .child("目标绝对路径"),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .id("wt-create-path-box")
                                                    .test_support()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .font_family("Cascadia Code")
                                                    .child(
                                                        gn_input_small_p(
                                                            &self.wt_ui.create_path_input,
                                                            p,
                                                        )
                                                        .disabled(busy),
                                                    ),
                                            )
                                            .child(
                                                flat_bordered_button(
                                                    "wt-choose-dir-btn",
                                                    CONTROL_H_COMPACT,
                                                    true,
                                                    1200.0,
                                                    cx,
                                                )
                                                .gn_disabled(busy)
                                                .icon(icon_folder().xsmall())
                                                .label("选择")
                                                .on_click(cx.listener(|this, _, win, cx| {
                                                    this.choose_worktree_directory(win, cx);
                                                })),
                                            ),
                                    )
                                    .child(div().text_color(p.muted).child(
                                        "可选择一个空目录，或选择父目录后在路径末尾补充新目录名。",
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .font_medium()
                                                    .text_color(p.text_soft)
                                                    .child("分支（可选）"),
                                            )
                                            .child(
                                                div()
                                                    .id("wt-create-branch-box")
                                                    .test_support()
                                                    .font_family("Cascadia Code")
                                                    .child(
                                                        gn_input_small_p(
                                                            &self.wt_ui.create_branch_input,
                                                            p,
                                                        )
                                                        .disabled(busy),
                                                    ),
                                            ),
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
                                                    .font_medium()
                                                    .text_color(p.text_soft)
                                                    .child("起点（可选）"),
                                            )
                                            .child(
                                                div()
                                                    .id("wt-create-start-box")
                                                    .test_support()
                                                    .font_family("Cascadia Code")
                                                    .child(
                                                        gn_input_small_p(
                                                            &self.wt_ui.create_start_point_input,
                                                            p,
                                                        )
                                                        .disabled(busy),
                                                    ),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .pt_2()
                                    .border_t_1()
                                    .border_color(p.border_soft)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(div().text_color(p.muted).child(
                                        "目标必须不存在或为空，且不能与已有 Worktree 重叠。",
                                    ))
                                    .child(submit_btn.on_click(cx.listener(
                                        move |this, _, win, cx| {
                                            let path = this
                                                .wt_ui
                                                .create_path_input
                                                .read(cx)
                                                .value()
                                                .trim()
                                                .to_string();
                                            if path.is_empty() {
                                                return;
                                            }
                                            let br = this
                                                .wt_ui
                                                .create_branch_input
                                                .read(cx)
                                                .value()
                                                .trim()
                                                .to_string();
                                            let sp = this
                                                .wt_ui
                                                .create_start_point_input
                                                .read(cx)
                                                .value()
                                                .trim()
                                                .to_string();
                                            this.request_single_worktree_command(
                                                WorktreeCommandReq::Create {
                                                    repository_id: repo_id_owned.clone(),
                                                    path,
                                                    branch: (!br.is_empty()).then_some(br),
                                                    start_point: (!sp.is_empty()).then_some(sp),
                                                },
                                                true,
                                                win,
                                                cx,
                                            );
                                        },
                                    ))),
                            ),
                    ),
            )
            .child(Self::render_worktree_safety_boundary_panel(p))
    }

    fn render_worktree_safety_boundary_panel(p: GitNestPalette) -> Div {
        div()
            .w(px(280.))
            .min_w(px(220.))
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
                    .text_xs()
                    .font_semibold()
                    .text_color(p.text)
                    .child(icon_worktree().xsmall())
                    .child("安全边界"),
            )
            .child(
                div()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .text_xs()
                    .text_color(p.text_soft)
                    .child("• 主 Worktree 永不允许移除。")
                    .child("• 脏、冲突、锁定目录不允许 Remove。")
                    .child("• 移动 / 移除不提供强制模式。")
                    .child("• 清除只会移除失效 Git 登记，不会删除目录。"),
            )
    }

    /// 1:1 还原旧版 `WorkspaceCollectionPage.tsx` 跨仓 Worktrees 视图 (`M5-09`..`M5-11`)
    pub(crate) fn render_workspace_worktrees_tab(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let ws = &self.runtime_snap.workspace;
        let has_ws_root = ws.path.is_some() || !ws.additional_roots.is_empty();

        if !has_ws_root {
            let busy = self.workspace_busy_op.is_some();
            let create_ws_btn = style_rect_button(
                Button::new("ws-wt-create-workspace-btn"),
                CONTROL_H_COMPACT,
                true,
                1200.0,
            )
            .gn_disabled(busy)
            .custom(primary_button_variant(cx))
            .bg(p.primary_fill)
            .icon(icon_plus().xsmall())
            .label("创建 Workspace")
            .on_click(cx.listener(|this, _, win, cx| {
                this.pick_and_add_directory(win, cx);
            }));

            return div()
                .id("ws-worktrees-uninitialized")
                .test_support()
                .flex()
                .flex_col()
                .size_full()
                .p_6()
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
                        .child(empty_state_block(
                            icon_folder(),
                            "尚未创建 Workspace",
                            "创建 Workspace 并选择根目录后即可查看仓库和 Worktree。",
                            Some(create_ws_btn.into_any_element()),
                            p,
                        )),
                )
                .into_any_element();
        }

        let root_desc = ws
            .path
            .clone()
            .or_else(|| ws.additional_roots.first().map(|r| r.path.clone()))
            .unwrap_or_else(|| "尚未设置".into());
        let wt_total = ws.worktrees.len();
        let prunable_n = ws.worktrees.iter().filter(|w| w.is_prunable).count();
        let scan_foot = format_workspace_scan_time(ws.last_scanned_at.as_deref());

        div()
            .id("ws-worktrees-scroll")
            .test_support()
            .flex()
            .flex_col()
            .size_full()
            .p_6()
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
                            .child("跨仓 Worktrees"),
                    )
                    .child(div().text_xs().text_color(p.muted).child(format!(
                        "聚合仓库实际登记 {wt_total} 个 Worktree；其中 {prunable_n} 个记录指向不存在的目录。"
                    )))
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.muted)
                            .child(format!("根目录：{root_desc}")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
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
                        wt_total,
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
                    )),
            )
            .child(if ws.worktrees.is_empty() {
                div()
                    .rounded(px(RADIUS_LG))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border_soft)
                    .child(empty_state_block(
                        icon_folder(),
                        "当前 Workspace 暂无扫描结果",
                        "请确认根目录可访问，并重新扫描 Workspace。",
                        None,
                        p,
                    ))
                    .into_any_element()
            } else {
                let mut repo_sort_names: HashMap<&str, String> = HashMap::new();
                for r in &ws.repositories {
                    repo_sort_names.insert(r.id.as_str(), r.name.to_ascii_lowercase());
                }
                let mut ordered_wts = ws.worktrees.clone();
                ordered_wts.sort_by(|a, b| {
                    let ra = repo_sort_names
                        .get(a.repository_id.as_str())
                        .map_or("", String::as_str);
                    let rb = repo_sort_names
                        .get(b.repository_id.as_str())
                        .map_or("", String::as_str);
                    ra.cmp(rb)
                        .then_with(|| b.is_primary.cmp(&a.is_primary))
                        .then_with(|| a.path.cmp(&b.path))
                });
                self.render_worktree_inventory_section(
                    true,
                    None,
                    &ordered_wts,
                    &ws.repositories,
                    p,
                    cx,
                )
                .into_any_element()
            })
            .into_any_element()
    }

    fn render_worktree_inventory_section(
        &self,
        is_cross_repo: bool,
        scope_repo_id: Option<&str>,
        worktrees: &[WorkspaceWorktree],
        repositories: &[WorkspaceRepository],
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let filters = if is_cross_repo {
            &self.wt_ui.ws_filters
        } else {
            &self.wt_ui.repo_filters
        };
        let snapshots = &self.runtime_snap.snapshots;
        let visible_worktrees: Vec<&WorkspaceWorktree> = worktrees
            .iter()
            .filter(|w| {
                let key = format!("{}:{}", w.repository_id, w.id);
                matches_worktree_filters(w, snapshots.get(&key), filters)
            })
            .collect();

        let active_filter_count = active_worktree_filter_count(filters);
        let visible_owned: Vec<WorkspaceWorktree> =
            visible_worktrees.iter().map(|w| (*w).clone()).collect();
        let delete_plan = build_worktree_delete_plan(&visible_owned, snapshots, filters.facet);
        let batch_busy = self.is_worktree_batch_busy(scope_repo_id);
        let delete_status = worktree_delete_action_title(&delete_plan, filters.facet, batch_busy);

        let mut repo_names = HashMap::new();
        for r in repositories {
            repo_names.insert(r.id.clone(), r.name.clone());
        }

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.render_worktree_toolbar(
                is_cross_repo,
                worktrees.len(),
                visible_worktrees.len(),
                active_filter_count,
                &delete_plan,
                batch_busy,
                worktrees,
                repositories,
                p,
                cx,
            ))
            .child(self.render_worktree_filter_chips(
                is_cross_repo,
                active_filter_count,
                worktrees,
                p,
                cx,
            ))
            .child(
                div()
                    .id("wt-delete-status-line")
                    .test_support()
                    .min_h(px(18.))
                    .text_xs()
                    .text_color(p.muted)
                    .child(delete_status),
            )
            .child(if visible_worktrees.is_empty() {
                div()
                    .id("wt-filter-empty-state")
                    .test_support()
                    .w_full()
                    .min_h(px(150.))
                    .py_5()
                    .px_3()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .text_xs()
                    .child(div().text_color(p.accent).child(icon_search()))
                    .child(
                        div()
                            .font_semibold()
                            .text_color(p.text)
                            .child("没有匹配的 Worktree"),
                    )
                    .child(div().text_color(p.muted).child("可修改筛选条件后重试。"))
                    .into_any_element()
            } else {
                div()
                    .id("wt-cards-grid")
                    .test_support()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_stretch()
                    .gap_3()
                    .children(visible_worktrees.into_iter().enumerate().map(|(ix, wt)| {
                        let r_name = repo_names
                            .get(&wt.repository_id)
                            .cloned()
                            .unwrap_or_default();
                        let key = format!("{}:{}", wt.repository_id, wt.id);
                        self.render_worktree_summary_card(
                            ix,
                            is_cross_repo,
                            wt,
                            &r_name,
                            snapshots.get(&key),
                            p,
                            cx,
                        )
                    }))
                    .into_any_element()
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn render_worktree_toolbar(
        &self,
        is_cross_repo: bool,
        total_count: usize,
        visible_count: usize,
        active_filter_count: usize,
        delete_plan: &WorktreeDeletePlan,
        batch_busy: bool,
        worktrees: &[WorkspaceWorktree],
        repositories: &[WorkspaceRepository],
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (filter_open, filters, filter_input, filter_btn_focus) = if is_cross_repo {
            (
                self.wt_ui.ws_filter_open,
                &self.wt_ui.ws_filters,
                &self.wt_ui.ws_filter_input,
                &self.wt_ui.ws_filter_btn_focus,
            )
        } else {
            (
                self.wt_ui.repo_filter_open,
                &self.wt_ui.repo_filters,
                &self.wt_ui.repo_filter_input,
                &self.wt_ui.repo_filter_btn_focus,
            )
        };

        let count_text = if active_filter_count == 0 {
            format!("共 {total_count} 个")
        } else {
            format!("共 {total_count} 个 · 已筛出 {visible_count} 个")
        };

        let pruning = filters.facet == Some(WorktreeFacet::Prunable);
        let batch_exceeded = delete_plan.commands.len() > MAX_WORKTREE_BATCH_COMMANDS;
        let delete_disabled = batch_busy || batch_exceeded || delete_plan.commands.is_empty();
        let delete_label = if self.wt_ui.batch_active.is_some() {
            "预检中…".to_string()
        } else if batch_busy {
            "处理中…".to_string()
        } else if pruning {
            format!("清除 ({})", delete_plan.eligible_count)
        } else {
            format!("删除 ({})", delete_plan.eligible_count)
        };

        let cmds_to_run = delete_plan.commands.clone();
        let toast_scope = if is_cross_repo {
            WorktreeToastScope::CrossRepoBatch
        } else {
            WorktreeToastScope::SingleRepoBatch
        };

        let delete_btn = {
            let base = style_rect_button(
                Button::new("wt-batch-delete-btn"),
                CONTROL_H_COMPACT,
                true,
                1200.0,
            )
            .gn_disabled(delete_disabled)
            .icon(if pruning {
                icon_refresh().xsmall()
            } else {
                icon_trash().xsmall()
            })
            .label(delete_label);
            if delete_disabled {
                base.custom(
                    ButtonCustomVariant::new(cx)
                        .color(p.surface_2)
                        .foreground(p.muted)
                        .hover_foreground(p.muted)
                        .hover(p.surface_2)
                        .active(p.surface_2),
                )
                .bg(p.surface_2)
                .border_1()
                .border_color(p.border_soft)
            } else {
                base.custom(danger_soft_button_variant(cx))
                    .bg(p.red_soft)
                    .border_1()
                    .border_color(p.red.opacity(0.32))
            }
        }
        .on_click(cx.listener(move |this, _, win, cx| {
            this.request_batch_worktree_commands(cmds_to_run.clone(), toast_scope, win, cx);
        }));

        let filter_btn_bg = if filter_open {
            p.surface_hover
        } else {
            p.surface_2
        };
        let filter_btn_fg = if filter_open { p.accent } else { p.text_soft };
        let filter_input_focus = filter_input.read(cx).focus_handle(cx);
        let filter_toggle_btn = div()
            .id("wt-filter-toggle-btn")
            .test_support()
            .track_focus(filter_btn_focus)
            .h(px(CONTROL_H_COMPACT))
            .px_2p5()
            .rounded(px(RADIUS_MD))
            .bg(filter_btn_bg)
            .border_1()
            .border_color(p.border_soft)
            .hover(|s| s.bg(p.surface_hover).border_color(p.border))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_1p5()
            .text_xs()
            .text_color(filter_btn_fg)
            .child(icon_filter().xsmall())
            .child("筛选")
            .on_click(cx.listener(move |this, _, win, cx| {
                let next_open = if is_cross_repo {
                    this.wt_ui.ws_filter_open = !this.wt_ui.ws_filter_open;
                    this.wt_ui.ws_filter_open
                } else {
                    this.wt_ui.repo_filter_open = !this.wt_ui.repo_filter_open;
                    this.wt_ui.repo_filter_open
                };
                if next_open {
                    win.focus(&filter_input_focus, cx);
                }
                cx.notify();
            }));

        let repo_ids_with_wts: HashSet<&str> =
            worktrees.iter().map(|w| w.repository_id.as_str()).collect();
        let mut repo_options: Vec<WorkspaceRepository> = repositories
            .iter()
            .filter(|r| repo_ids_with_wts.contains(r.id.as_str()))
            .cloned()
            .collect();
        repo_options.sort_by(|a, b| a.name.cmp(&b.name));

        let has_query = !filters.query.is_empty();
        let input_clone_for_clear = filter_input.clone();

        div()
            .id("wt-inventory-toolbar")
            .test_support()
            .min_h(px(CONTROL_H_LARGE))
            .px_3()
            .rounded(px(RADIUS_LG))
            .bg(p.surface)
            .border_1()
            .border_color(p.border_soft)
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .font_semibold()
                    .text_color(p.text)
                    .child(icon_worktree().xsmall())
                    .child("已登记 Worktrees"),
            )
            .child(div().text_xs().text_color(p.muted).child(count_text))
            .child(div().flex_1())
            .when(filter_open, |el| {
                el.child(
                    div()
                        .id("wt-search-box-wrap")
                        .test_support()
                        .w(px(240.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(div().flex_1().min_w_0().child(
                            gn_input_small_p(filter_input, p).prefix(icon_search().xsmall()),
                        ))
                        .when(has_query, |wrap| {
                            wrap.child(
                                div()
                                    .id("wt-search-clear-btn")
                                    .test_support()
                                    .w(px(24.))
                                    .h(px(24.))
                                    .rounded(px(RADIUS_SM))
                                    .hover(|s| s.bg(p.surface_hover))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(p.muted)
                                    .child(icon_close().xsmall())
                                    .on_click(cx.listener(move |this, _, win, cx| {
                                        if is_cross_repo {
                                            this.wt_ui.ws_filters.query.clear();
                                        } else {
                                            this.wt_ui.repo_filters.query.clear();
                                        }
                                        input_clone_for_clear
                                            .update(cx, |s, cx| s.set_value("", win, cx));
                                        let fh = input_clone_for_clear.read(cx).focus_handle(cx);
                                        win.focus(&fh, cx);
                                        cx.notify();
                                    })),
                            )
                        }),
                )
            })
            .child(delete_btn)
            .child(filter_toggle_btn)
            .when(is_cross_repo && repo_options.len() > 1, |el| {
                el.child(self.render_worktree_repo_filter_popover(
                    &filters.repository_id,
                    &repo_options,
                    p,
                    cx,
                ))
            })
    }

    fn render_worktree_repo_filter_popover(
        &self,
        selected_repo_id: &str,
        repo_options: &[WorkspaceRepository],
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selected_label = repo_options
            .iter()
            .find(|r| r.id == selected_repo_id)
            .map(|r| r.name.clone())
            .unwrap_or_else(|| "全部仓库".into());
        let ent = cx.entity().clone();
        let opts_for_menu = repo_options.to_vec();

        gitnest_menu_popover("ws-wt-repo-popover", 240.0, Anchor::TopRight, p)
            .trigger(
                flat_bordered_button(
                    "ws-wt-repo-filter-trigger",
                    CONTROL_H_COMPACT,
                    true,
                    1200.0,
                    cx,
                )
                .max_w(px(220.))
                .tooltip("按仓库筛选 Worktree")
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .text_color(p.text)
                        .child(div().truncate().child(selected_label))
                        .child(div().text_color(p.muted).child(icon_chevron().xsmall())),
                ),
            )
            .content(move |_, _, cx| {
                let pop = cx.entity().downgrade();
                let p = GitNestPalette::from_cx(cx);
                let cur_id = ent.read(cx).wt_ui.ws_filters.repository_id.clone();
                let ent_all = ent.clone();
                let all_selected = cur_id.is_empty();

                let mut menu_col = div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .max_h(px(260.))
                    .overflow_y_scrollbar()
                    .child(menu_item(
                        "ws-wt-repo-opt-all",
                        pop.clone(),
                        None,
                        "全部仓库",
                        all_selected.then(|| {
                            div()
                                .text_color(p.accent)
                                .child(icon_check().xsmall())
                                .into_any_element()
                        }),
                        all_selected,
                        false,
                        false,
                        p,
                        move |win, cx| {
                            ent_all.update(cx, |app, cx| {
                                app.wt_ui.ws_filters.repository_id.clear();
                                win.focus(&app.wt_ui.ws_repo_trigger_focus, cx);
                                cx.notify();
                            });
                        },
                    ));

                for (ix, repo) in opts_for_menu.iter().enumerate() {
                    let rid = repo.id.clone();
                    let rname = repo.name.clone();
                    let checked = cur_id == rid;
                    let ent_item = ent.clone();
                    menu_col = menu_col.child(menu_item(
                        SharedString::from(format!("ws-wt-repo-opt-{ix}")),
                        pop.clone(),
                        None,
                        rname,
                        checked.then(|| {
                            div()
                                .text_color(p.accent)
                                .child(icon_check().xsmall())
                                .into_any_element()
                        }),
                        checked,
                        false,
                        false,
                        p,
                        move |win, cx| {
                            let next_id = rid.clone();
                            ent_item.update(cx, |app, cx| {
                                app.wt_ui.ws_filters.repository_id = next_id;
                                win.focus(&app.wt_ui.ws_repo_trigger_focus, cx);
                                cx.notify();
                            });
                        },
                    ));
                }
                menu_col
            })
    }

    fn render_worktree_filter_chips(
        &self,
        is_cross_repo: bool,
        active_filter_count: usize,
        worktrees: &[WorkspaceWorktree],
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let filters = if is_cross_repo {
            &self.wt_ui.ws_filters
        } else {
            &self.wt_ui.repo_filters
        };
        let snapshots = &self.runtime_snap.snapshots;

        let mut facet_counts = [0usize; 5];
        let count_filters = WorktreeFilterState {
            facet: None,
            ..filters.clone()
        };
        for wt in worktrees {
            let key = format!("{}:{}", wt.repository_id, wt.id);
            if !matches_worktree_filters(wt, snapshots.get(&key), &count_filters) {
                continue;
            }
            for f in worktree_facet_ids(wt) {
                for (ix, (cand, _)) in WorktreeFacet::ALL.iter().enumerate() {
                    if *cand == f {
                        facet_counts[ix] += 1;
                    }
                }
            }
        }

        let dirty_filters = WorktreeFilterState {
            only_dirty: false,
            ..filters.clone()
        };
        let dirty_count = worktrees
            .iter()
            .filter(|wt| {
                let key = format!("{}:{}", wt.repository_id, wt.id);
                let snap = snapshots.get(&key);
                matches_worktree_filters(wt, snap, &dirty_filters)
                    && is_worktree_snapshot_dirty(snap)
            })
            .count();

        let only_dirty = filters.only_dirty;
        let dirty_disabled = dirty_count == 0 && !only_dirty;

        div()
            .id("wt-filter-chips-bar")
            .test_support()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .text_xs()
            .child(div().text_color(p.muted).child("类型"))
            .children(
                WorktreeFacet::ALL
                    .iter()
                    .enumerate()
                    .map(|(ix, (facet, label))| {
                        let f = *facet;
                        let count = facet_counts[ix];
                        let selected = filters.facet == Some(f);
                        let disabled = count == 0 && !selected;
                        render_filter_pill_chip(
                            SharedString::from(format!("wt-facet-chip-{ix}")),
                            label,
                            count,
                            selected,
                            disabled,
                            p,
                            cx.listener(move |this, _, _, cx| {
                                if disabled {
                                    return;
                                }
                                if is_cross_repo {
                                    this.wt_ui.ws_filters.facet =
                                        toggle_worktree_facet(this.wt_ui.ws_filters.facet, f);
                                } else {
                                    this.wt_ui.repo_filters.facet =
                                        toggle_worktree_facet(this.wt_ui.repo_filters.facet, f);
                                }
                                cx.notify();
                            }),
                        )
                    }),
            )
            .child(render_filter_pill_chip(
                "wt-dirty-chip",
                "仅看有变更",
                dirty_count,
                only_dirty,
                dirty_disabled,
                p,
                cx.listener(move |this, _, _, cx| {
                    if dirty_disabled {
                        return;
                    }
                    if is_cross_repo {
                        this.wt_ui.ws_filters.only_dirty = !this.wt_ui.ws_filters.only_dirty;
                    } else {
                        this.wt_ui.repo_filters.only_dirty = !this.wt_ui.repo_filters.only_dirty;
                    }
                    cx.notify();
                }),
            ))
            .when(active_filter_count > 0, |el| {
                el.child(
                    div()
                        .id("wt-clear-all-filters-btn")
                        .test_support()
                        .h(px(26.))
                        .px_2()
                        .rounded(px(RADIUS_SM))
                        .hover(|s| s.bg(p.surface_hover).text_color(p.text))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .text_color(p.muted)
                        .child(format!("清除筛选（{active_filter_count}）"))
                        .on_click(cx.listener(move |this, _, win, cx| {
                            if is_cross_repo {
                                this.wt_ui.ws_filters = WorktreeFilterState::default();
                                this.wt_ui.ws_filter_open = false;
                                this.wt_ui
                                    .ws_filter_input
                                    .update(cx, |s, cx| s.set_value("", win, cx));
                                win.focus(&this.wt_ui.ws_filter_btn_focus, cx);
                            } else {
                                this.wt_ui.repo_filters = WorktreeFilterState::default();
                                this.wt_ui.repo_filter_open = false;
                                this.wt_ui
                                    .repo_filter_input
                                    .update(cx, |s, cx| s.set_value("", win, cx));
                                win.focus(&this.wt_ui.repo_filter_btn_focus, cx);
                            }
                            cx.notify();
                        })),
                )
            })
    }
}

fn render_filter_pill_chip(
    id: impl Into<ElementId>,
    label: &'static str,
    count: usize,
    selected: bool,
    disabled: bool,
    p: GitNestPalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let (fg, bg, bd, badge_fg, badge_bg) = if selected {
        (
            p.accent_strong,
            p.accent_soft,
            p.accent.opacity(0.38),
            p.accent_strong,
            p.accent.opacity(0.20),
        )
    } else {
        (
            p.text_soft,
            p.surface_2,
            p.border_soft,
            p.muted,
            p.surface_3,
        )
    };

    div()
        .id(id)
        .test_support()
        .h(px(26.))
        .px_2()
        .rounded(px(999.))
        .bg(bg)
        .border_1()
        .border_color(bd)
        .flex()
        .items_center()
        .gap_1()
        .text_xs()
        .text_color(fg)
        .when(disabled, |el| el.opacity(0.45))
        .when(!disabled, |el| {
            el.cursor_pointer()
                .when(!selected, |h| {
                    h.hover(|s| s.text_color(p.text).border_color(p.border))
                })
                .on_click(on_click)
        })
        .child(label)
        .child(
            div()
                .px_1()
                .rounded(px(999.))
                .bg(badge_bg)
                .font_semibold()
                .text_color(badge_fg)
                .child(format!("{count}")),
        )
}

impl GitNestApp {
    #[allow(clippy::too_many_arguments)]
    fn render_worktree_summary_card(
        &self,
        ix: usize,
        is_cross_repo: bool,
        wt: &WorkspaceWorktree,
        repository_name: &str,
        snapshot: Option<&RepositoryStatusSnapshot>,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let status_label = worktree_status_label(wt);
        let status_tone = worktree_status_tone(wt);
        let title = wt
            .branch
            .as_deref()
            .filter(|b| !b.is_empty())
            .unwrap_or("游离 HEAD")
            .to_string();
        let short_head = short_head_str(&wt.head);
        let changes = snapshot.map_or(0, |s| s.total_changes());
        let snapshot_ready = is_worktree_snapshot_ready_for_delete(snapshot);
        let interactive = !wt.is_prunable && !wt.is_bare;
        let location_label = if wt.is_bare {
            "无工作目录"
        } else if wt.is_prunable {
            "目录不存在"
        } else {
            "目录存在"
        };

        let (pill_fg, pill_bg, pill_bd) = match status_tone {
            WorktreeStatusTone::Green => (p.green, p.green_soft, p.green.opacity(0.28)),
            WorktreeStatusTone::Yellow => (p.yellow, p.yellow_soft, p.yellow.opacity(0.28)),
            WorktreeStatusTone::Red => (p.red, p.red_soft, p.red.opacity(0.28)),
            WorktreeStatusTone::Neutral => (p.text_soft, p.surface_2, p.border_soft),
        };

        let (sym_fg, sym_bg) = if wt.is_primary {
            (p.accent, p.accent_soft)
        } else {
            (p.blue, p.blue_soft)
        };
        let card_bd = if wt.is_primary {
            p.accent.opacity(0.28)
        } else {
            p.border_soft
        };

        let wt_path = wt.path.clone();
        let wt_path_open = wt.path.clone();
        let wt_path_menu = wt.path.clone();
        let wt_target = RepositoryTarget::new(&wt.repository_id, &wt.id);
        let wt_target_menu = wt_target.clone();
        let branch_or_head = wt
            .branch
            .clone()
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| wt.head.clone());
        let open_in_tools = build_open_in_entries(&self.discovered_tools);
        let app_ent = cx.entity();
        let repo_tag_name = repository_name.to_string();
        let card_id = if is_cross_repo {
            SharedString::from(format!("ws-wt-card-{ix}"))
        } else {
            SharedString::from(format!("repo-wt-card-{ix}"))
        };

        div()
            .id(card_id)
            .test_support()
            .w(px(368.))
            .max_w(px(400.))
            .min_w(px(340.))
            .min_h(px(180.))
            .flex_grow(1.0)
            .p_4()
            .rounded(px(RADIUS_LG))
            .bg(p.surface)
            .border_1()
            .border_color(card_bd)
            .flex()
            .flex_col()
            .justify_between()
            .when(interactive, |el| {
                el.cursor_pointer()
                    .hover(|s| s.border_color(p.accent.opacity(0.36)))
                    .on_click(cx.listener(move |this, _, win, cx| {
                        if is_cross_repo {
                            this.activate_repository_target(wt_target.clone(), win, cx);
                        } else {
                            this.open_worktree_card_directory(wt_path_open.clone(), win, cx);
                        }
                    }))
            })
            .context_menu(move |menu, window, cx| {
                build_worktree_card_context_menu(
                    menu,
                    app_ent.clone(),
                    wt_target_menu.clone(),
                    wt_path_menu.clone(),
                    branch_or_head.clone(),
                    interactive,
                    open_in_tools.clone(),
                    window,
                    cx,
                )
            })
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .min_w_0()
                    .child(
                        div()
                            .w(px(CONTROL_H_REGULAR))
                            .h(px(CONTROL_H_REGULAR))
                            .flex_shrink_0()
                            .rounded(px(RADIUS_MD))
                            .bg(sym_bg)
                            .text_color(sym_fg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon_worktree()),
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
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(p.text)
                                    .truncate()
                                    .child(title),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child(icon_commit().xsmall())
                                    .child(div().truncate().child(short_head)),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .h(px(22.))
                            .px_2()
                            .rounded(px(999.))
                            .bg(pill_bg)
                            .border_1()
                            .border_color(pill_bd)
                            .flex()
                            .items_center()
                            .text_xs()
                            .text_color(pill_fg)
                            .child(status_label),
                    ),
            )
            .child(
                div()
                    .mt_4()
                    .px_3()
                    .py_2()
                    .rounded(px(RADIUS_MD))
                    .bg(p.surface_2)
                    .border_1()
                    .border_color(p.border_soft)
                    .font_family("Cascadia Code")
                    .text_xs()
                    .text_color(p.muted)
                    .truncate()
                    .child(wt_path),
            )
            .child(
                div()
                    .mt_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .text_xs()
                    .text_color(p.muted)
                    .when(!repo_tag_name.is_empty(), |el| {
                        el.child(
                            div()
                                .max_w(px(160.))
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_color(p.text_soft)
                                .child(icon_repository().xsmall())
                                .child(div().truncate().child(repo_tag_name)),
                        )
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(if wt.is_prunable { p.red } else { p.muted })
                            .child(location_label),
                    )
                    .when(changes > 0, |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .text_color(p.green)
                                .child(format!("{changes} 项变更")),
                        )
                    })
                    .when(interactive && !snapshot_ready, |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .text_color(p.yellow)
                                .child("状态未就绪"),
                        )
                    })
                    .child(div().flex_1())
                    .when(interactive, |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_color(p.muted)
                                .child(icon_external().xsmall())
                                .child("登记路径"),
                        )
                    }),
            )
    }
}

#[allow(clippy::too_many_arguments)]
fn build_worktree_card_context_menu(
    mut menu: PopupMenu,
    app_ent: Entity<GitNestApp>,
    wt_target: RepositoryTarget,
    wt_path: String,
    branch_or_head: String,
    interactive: bool,
    open_in_tools: Vec<OpenInEntry>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    menu = menu
        .min_w(px(MENU_SURFACE_WIDTH_PX))
        .max_w(px(MENU_SURFACE_WIDTH_PX));
    if interactive {
        let e_act = app_ent.clone();
        let t_act = wt_target;
        menu = menu.item(
            PopupMenuItem::new("切换到此 Worktree")
                .icon(icon_worktree().small())
                .on_click(move |_, window, cx| {
                    e_act.update(cx, |app, cx| {
                        app.activate_repository_target(t_act.clone(), window, cx);
                    });
                }),
        );
        menu = attach_open_in_app_dir_submenu(
            menu,
            app_ent,
            wt_path.clone(),
            open_in_tools,
            window,
            cx,
        );
        menu = menu.separator();
    }
    let copy_path = win_display_path(&wt_path);
    menu.item(
        PopupMenuItem::new("复制 Worktree 路径")
            .icon(icon_copy().small())
            .on_click(move |_, win, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copy_path.clone()));
                push_app_toast(
                    win,
                    cx,
                    "Worktree 路径已复制",
                    copy_path.clone(),
                    AppToastTone::Success,
                );
            }),
    )
    .item(
        PopupMenuItem::new("复制分支或 HEAD")
            .icon(icon_branch().small())
            .on_click(move |_, win, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(branch_or_head.clone()));
                push_app_toast(
                    win,
                    cx,
                    "分支或 HEAD 已复制",
                    branch_or_head.clone(),
                    AppToastTone::Success,
                );
            }),
    )
}

#[cfg(test)]
mod tests {
    use crate::worktrees_view::{
        WorktreeFacet, WorktreeFilterState, WorktreeStatusTone, active_worktree_filter_count,
        build_worktree_delete_plan, matches_worktree_filters, toggle_worktree_facet,
        worktree_delete_action_title, worktree_facet_ids, worktree_status_label,
        worktree_status_tone,
    };
    use gitnest_core::{RepositoryStatusSnapshot, WorkflowProgress, WorkspaceWorktree};
    use gitnest_runtime::WorktreeCommandKind;
    use std::collections::HashMap;

    fn sample_wt(
        id: &str,
        repo_id: &str,
        branch: Option<&str>,
        is_primary: bool,
        is_detached: bool,
        is_locked: bool,
        is_prunable: bool,
    ) -> WorkspaceWorktree {
        WorkspaceWorktree {
            id: id.into(),
            repository_id: repo_id.into(),
            name: id.into(),
            path: format!("C:\\ws\\{id}"),
            canonical_path: format!("c:/ws/{id}"),
            git_dir: None,
            head: "abcdef1234567890".into(),
            branch: branch.map(str::to_string),
            is_primary,
            is_bare: false,
            is_detached,
            is_locked,
            lock_reason: None,
            is_prunable,
            prune_reason: None,
        }
    }

    fn sample_snap(repo_id: &str, wt_id: &str, unstaged: u32) -> RepositoryStatusSnapshot {
        RepositoryStatusSnapshot {
            repository_id: repo_id.into(),
            worktree_id: wt_id.into(),
            branch: Some("main".into()),
            head: "abcdef1234567890".into(),
            upstream: None,
            ahead: 0,
            behind: 0,
            staged: 0,
            unstaged,
            untracked: 0,
            conflicted: 0,
            changes: Vec::new(),
            workflow: WorkflowProgress::default(),
            operation_state: None,
            changes_revision: None,
            refresh_pending: false,
            stale: false,
            recent_commit: None,
            refreshed_at: "2026-12-25T00:00:00Z".into(),
            content_version: 1,
            error: None,
        }
    }

    #[test]
    fn worktree_filters_status_priority_and_delete_plan_match_legacy() {
        let primary = sample_wt("wt_main", "r1", Some("main"), true, false, false, false);
        let clean_linked = sample_wt("wt_clean", "r1", Some("feat/a"), false, false, false, false);
        let dirty_linked = sample_wt("wt_dirty", "r1", Some("feat/b"), false, false, false, false);
        let locked_det = sample_wt("wt_lock_det", "r1", None, false, true, true, false);
        let prunable_a = sample_wt("wt_stale1", "r1", Some("old"), false, false, false, true);
        let prunable_b = sample_wt("wt_stale2", "r2", None, false, true, false, true);

        assert_eq!(worktree_status_label(&primary), "主工作目录");
        assert_eq!(worktree_status_tone(&primary), WorktreeStatusTone::Green);
        assert_eq!(worktree_status_label(&clean_linked), "已登记");
        assert_eq!(worktree_status_label(&locked_det), "已锁定");
        assert_eq!(
            worktree_status_tone(&locked_det),
            WorktreeStatusTone::Yellow
        );
        assert_eq!(worktree_status_label(&prunable_b), "可清理登记");
        assert_eq!(worktree_status_tone(&prunable_b), WorktreeStatusTone::Red);

        // Multi-facet membership: locked_det belongs to Linked + Detached + Locked
        let facets = worktree_facet_ids(&locked_det);
        assert!(facets.contains(&WorktreeFacet::Linked));
        assert!(facets.contains(&WorktreeFacet::Detached));
        assert!(facets.contains(&WorktreeFacet::Locked));

        let mut snaps = HashMap::new();
        snaps.insert("r1:wt_main".into(), sample_snap("r1", "wt_main", 0));
        snaps.insert("r1:wt_clean".into(), sample_snap("r1", "wt_clean", 0));
        snaps.insert("r1:wt_dirty".into(), sample_snap("r1", "wt_dirty", 2));
        snaps.insert("r1:wt_lock_det".into(), sample_snap("r1", "wt_lock_det", 0));

        let all = vec![
            primary.clone(),
            clean_linked.clone(),
            dirty_linked.clone(),
            locked_det.clone(),
            prunable_a.clone(),
            prunable_b.clone(),
        ];

        // No facet selected -> disabled plan
        let p_none = build_worktree_delete_plan(&all, &snaps, None);
        assert_eq!(p_none.eligible_count, 0);
        assert_eq!(
            worktree_delete_action_title(&p_none, None, false),
            "选择 Worktree 类型后可删除"
        );

        // Primary facet -> blocked
        let p_pri = build_worktree_delete_plan(&[primary], &snaps, Some(WorktreeFacet::Primary));
        assert_eq!(
            worktree_delete_action_title(&p_pri, Some(WorktreeFacet::Primary), false),
            "主工作目录不能删除"
        );

        // Linked facet -> 1 clean eligible, dirty & locked retained
        let linked_only = vec![clean_linked, dirty_linked, locked_det];
        let p_lnk = build_worktree_delete_plan(&linked_only, &snaps, Some(WorktreeFacet::Linked));
        assert_eq!(p_lnk.mode, Some(WorktreeCommandKind::Remove));
        assert_eq!(p_lnk.eligible_count, 1);
        assert_eq!(
            worktree_delete_action_title(&p_lnk, Some(WorktreeFacet::Linked), false),
            "将先预检，再删除当前筛选中的 1 个干净 Worktree 目录与 Git 登记；不符合安全条件的项会保留"
        );

        // Prunable facet -> 2 stale registrations deduplicated across 2 repositories
        let p_prn = build_worktree_delete_plan(
            &[prunable_a.clone(), prunable_b],
            &snaps,
            Some(WorktreeFacet::Prunable),
        );
        assert_eq!(p_prn.mode, Some(WorktreeCommandKind::Prune));
        assert_eq!(p_prn.eligible_count, 2);
        assert_eq!(p_prn.commands.len(), 2);
        assert_eq!(
            worktree_delete_action_title(&p_prn, Some(WorktreeFacet::Prunable), false),
            "当前筛选命中 2 条失效登记；清除将按 2 个仓库执行，并以预检范围为准；不会删除目录"
        );

        // Filter query & count checks
        let mut f = WorktreeFilterState {
            facet: toggle_worktree_facet(None, WorktreeFacet::Prunable),
            only_dirty: false,
            query: "失效".into(),
            repository_id: "r1".into(),
        };
        assert_eq!(active_worktree_filter_count(&f), 3);
        assert!(matches_worktree_filters(&prunable_a, None, &f));
        f.facet = toggle_worktree_facet(f.facet, WorktreeFacet::Prunable);
        assert_eq!(f.facet, None);
    }
}
