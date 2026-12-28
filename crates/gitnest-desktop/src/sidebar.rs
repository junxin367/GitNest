use crate::ui_primitives::GnButtonCursorExt as _;
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::app::{ActiveMainSurface, GitNestApp};
use crate::app_icons::{OpenInEntry, build_open_in_entries};
use crate::icons::{
    icon_branch, icon_check, icon_external, icon_file_code, icon_layers, icon_more, icon_plus,
    icon_refresh, icon_repository, icon_settings, icon_sidebar_collapse, icon_sidebar_expand,
    icon_tag, icon_warning,
};
use crate::menu_popover::{
    MENU_SURFACE_WIDTH_PX, gitnest_menu_popover, menu_heading, menu_item, menu_separator,
    render_external_tool_badge,
};
use crate::theme::GitNestPalette;
use crate::ui_primitives::{
    AppToastTone, CONTROL_H_COMPACT, CONTROL_H_REGULAR, RADIUS_MD, configure_container_dialog,
    danger_strong_button_variant, flat_bordered_button, flat_ghost_variant, flat_icon_button,
    primary_button_variant, push_app_toast, style_rect_button, viewport_width_px,
};
use gitnest_core::{
    RepositoryGroup, RepositoryStatusSnapshot, RepositoryTarget, Workspace, WorkspaceFacetFilter,
    WorkspaceScanIssueCode, WorkspaceWorktree, normalize_tapd_keyword,
};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    Icon, IconName, Sizable as _, StyledExt as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    input::{Input, InputState},
    menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem},
    scroll::ScrollableElement as _,
    tooltip::Tooltip,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

const DEFAULT_ROOT_GROUP_NAME: &str = "原/根仓库";

fn skeleton_block(w: f32, h: f32, r: f32, p: GitNestPalette) -> Div {
    div().w(px(w)).h(px(h)).rounded(px(r)).bg(p.surface_3)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarRepoTone {
    Clean,
    Idle,
    Warning,
    Danger,
    Behind,
    Ahead,
}

#[derive(Debug, Clone)]
pub struct GroupDragState {
    pub dragged_group_id: String,
    pub start_y: f32,
    pub active: bool,
    pub over_group_id: Option<String>,
    pub place_after: bool,
}

pub struct SidebarUiState {
    pub scope_ws_id: String,
    pub tree_scroll_handle: ScrollHandle,
    pub saved_scroll_y: f32,
    pub pending_restore_scroll: bool,
    pub was_hidden: bool,
    pub group_name_overrides: HashMap<String, String>,
    pub group_drag: Option<GroupDragState>,
    pub suppress_group_click_until: Option<Instant>,
    pub last_applied_tapd: Option<(String, String)>,
}

impl SidebarUiState {
    pub fn new(initial_ws_id: &str) -> Self {
        Self {
            scope_ws_id: initial_ws_id.to_string(),
            tree_scroll_handle: ScrollHandle::new(),
            saved_scroll_y: 0.0,
            pending_restore_scroll: false,
            was_hidden: false,
            group_name_overrides: HashMap::new(),
            group_drag: None,
            suppress_group_click_until: None,
            last_applied_tapd: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct VisibleSidebarGroup {
    pub group: RepositoryGroup,
    pub display_name: String,
    pub targets: Vec<(RepositoryTarget, WorkspaceWorktree)>,
}

pub fn normalize_group_display_name(
    overrides: &HashMap<String, String>,
    grp: &RepositoryGroup,
) -> String {
    if let Some(ov) = overrides.get(&grp.id)
        && !ov.trim().is_empty()
    {
        return ov.trim().to_string();
    }
    if grp.name == "根目录仓库" || grp.name == "仓库列表" || grp.name == "默认分组" {
        return DEFAULT_ROOT_GROUP_NAME.to_string();
    }
    grp.name.clone()
}

/// 1:1 对齐 `WorkspaceSidebar.tsx::snapshotTone` + `snapshotStatus`
pub fn sidebar_snapshot_tone_and_status(
    snap: Option<&RepositoryStatusSnapshot>,
) -> (SidebarRepoTone, Option<String>) {
    let Some(s) = snap else {
        return (SidebarRepoTone::Idle, Some("—".to_string()));
    };
    if s.error.is_some() {
        return (SidebarRepoTone::Danger, Some("错误".to_string()));
    }
    if s.conflicted > 0 {
        return (
            SidebarRepoTone::Danger,
            Some(format!("{} 冲突", s.conflicted)),
        );
    }
    let changes = s.total_changes();
    if changes > 0 {
        return (SidebarRepoTone::Warning, Some(format!("M {changes}")));
    }
    if s.behind > 0 {
        return (SidebarRepoTone::Behind, Some(format!("↓ {}", s.behind)));
    }
    if s.ahead > 0 {
        return (SidebarRepoTone::Ahead, Some(format!("↑ {}", s.ahead)));
    }
    (SidebarRepoTone::Clean, None)
}

pub fn tone_colors(tone: SidebarRepoTone, p: GitNestPalette) -> (Option<Hsla>, Hsla) {
    match tone {
        SidebarRepoTone::Clean => (Some(p.green), p.green),
        SidebarRepoTone::Idle => (None, p.muted),
        SidebarRepoTone::Warning => (Some(p.yellow), p.yellow),
        SidebarRepoTone::Danger => (Some(p.red), p.red),
        SidebarRepoTone::Behind => (Some(p.blue), p.blue),
        SidebarRepoTone::Ahead => (Some(p.accent), p.accent),
    }
}

pub fn target_has_local_changes(snap: Option<&RepositoryStatusSnapshot>) -> bool {
    snap.is_some_and(|s| s.conflicted > 0 || s.total_changes() > 0)
}

/// 1:1 对齐 `WorkspaceSidebar.tsx::getVisibleGroups` + `workspaceTargetMatchesQuery`
pub fn filter_visible_sidebar_groups(
    ws: &Workspace,
    snapshots: &HashMap<String, RepositoryStatusSnapshot>,
    overrides: &HashMap<String, String>,
    query_raw: &str,
    show_changed_only: bool,
) -> Vec<VisibleSidebarGroup> {
    let query = query_raw.trim().to_lowercase();
    let effective_groups: Vec<RepositoryGroup> = if !ws.groups.is_empty() {
        ws.groups.clone()
    } else if !ws.worktrees.is_empty() {
        vec![RepositoryGroup {
            id: "default_root_group".into(),
            name: DEFAULT_ROOT_GROUP_NAME.into(),
            targets: ws.targets(),
            collapsed: false,
        }]
    } else {
        Vec::new()
    };

    let mut out = Vec::new();
    for grp in effective_groups {
        let display_name = normalize_group_display_name(overrides, &grp);
        let group_matches = query.is_empty() || display_name.to_lowercase().contains(&query);
        let mut matched_targets = Vec::new();

        for target in &grp.targets {
            let Some(wt) = ws.find_worktree(&target.worktree_id) else {
                continue;
            };
            let snap = snapshots.get(&target.key());
            if show_changed_only && !target_has_local_changes(snap) {
                continue;
            }
            if !group_matches && !target_matches_sidebar_query(ws, wt, snap, &query) {
                continue;
            }
            matched_targets.push((target.clone(), wt.clone()));
        }

        if !matched_targets.is_empty()
            || (query.is_empty() && !show_changed_only && grp.targets.is_empty())
        {
            out.push(VisibleSidebarGroup {
                group: grp,
                display_name,
                targets: matched_targets,
            });
        }
    }
    out
}

fn target_matches_sidebar_query(
    ws: &Workspace,
    wt: &WorkspaceWorktree,
    snap: Option<&RepositoryStatusSnapshot>,
    query_lower: &str,
) -> bool {
    if query_lower.is_empty() {
        return true;
    }
    let repo = ws.find_repository(&wt.repository_id);
    let repo_name = repo.map(|r| r.name.as_str()).unwrap_or("");
    let common_dir = repo.map(|r| r.common_dir.as_str()).unwrap_or("");
    let branch = snap
        .and_then(|s| s.branch.as_deref())
        .or(wt.branch.as_deref())
        .unwrap_or("");
    repo_name.to_lowercase().contains(query_lower)
        || common_dir.to_lowercase().contains(query_lower)
        || wt.name.to_lowercase().contains(query_lower)
        || wt.path.to_lowercase().contains(query_lower)
        || branch.to_lowercase().contains(query_lower)
}

pub fn matches_sidebar_filter(
    wt: &WorkspaceWorktree,
    repo_worktree_count: usize,
    snap: Option<&RepositoryStatusSnapshot>,
    query_lower: &str,
    facet: WorkspaceFacetFilter,
) -> bool {
    let facet_ok = match facet {
        WorkspaceFacetFilter::All => true,
        WorkspaceFacetFilter::Dirty => snap.is_some_and(RepositoryStatusSnapshot::is_dirty),
        WorkspaceFacetFilter::NeedsSync => snap.is_some_and(RepositoryStatusSnapshot::needs_sync),
        WorkspaceFacetFilter::Conflicted => snap.is_some_and(|s| s.conflicted > 0),
        WorkspaceFacetFilter::LinkedWorktrees => repo_worktree_count > 1 || !wt.is_primary,
    };
    if !facet_ok {
        return false;
    }
    if query_lower.is_empty() {
        return true;
    }
    let branch = snap
        .and_then(|s| s.branch.as_deref())
        .or(wt.branch.as_deref())
        .unwrap_or("");
    wt.name.to_lowercase().contains(query_lower)
        || wt.path.to_lowercase().contains(query_lower)
        || branch.to_lowercase().contains(query_lower)
}

pub fn count_facets(
    targets: &[RepositoryTarget],
    worktree_counts: &HashMap<String, usize>,
    snapshots: &HashMap<String, RepositoryStatusSnapshot>,
) -> (usize, usize, usize, usize, usize) {
    let total = targets.len();
    let mut dirty = 0;
    let mut sync = 0;
    let mut conflict = 0;
    let mut multi_wt = 0;
    for t in targets {
        if worktree_counts.get(&t.repository_id).copied().unwrap_or(1) > 1 {
            multi_wt += 1;
        }
        if let Some(s) = snapshots.get(&t.key()) {
            if s.is_dirty() {
                dirty += 1;
            }
            if s.needs_sync() {
                sync += 1;
            }
            if s.conflicted > 0 {
                conflict += 1;
            }
        }
    }
    (total, dirty, sync, conflict, multi_wt)
}

pub fn is_workspace_root_repository(ws: &Workspace, wt: &WorkspaceWorktree) -> bool {
    ws.canonical_path
        .as_deref()
        .is_some_and(|wc| wc.eq_ignore_ascii_case(&wt.canonical_path))
}

fn take_mock_picked_directory(data_root: &Path) -> Option<PathBuf> {
    let marker = data_root.join("next-picked-directory.txt");
    let raw = std::fs::read_to_string(&marker).ok()?;
    let _ = std::fs::remove_file(&marker);
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
}

impl GitNestApp {
    pub fn sidebar_group_display_name(&self, grp: &RepositoryGroup) -> String {
        normalize_group_display_name(&self.sb_ui.group_name_overrides, grp)
    }

    pub fn current_sidebar_scroll_y(&self) -> f32 {
        let off = self.sb_ui.tree_scroll_handle.offset();
        let live_y = (-f32::from(off.y)).max(0.0);
        if self.surface.is_full_page() || self.sidebar_collapsed {
            self.sb_ui.saved_scroll_y
        } else {
            live_y
        }
    }

    pub fn capture_sidebar_scroll_before_hide(&mut self) {
        if !self.sidebar_collapsed && !self.surface.is_full_page() {
            let off = self.sb_ui.tree_scroll_handle.offset();
            self.sb_ui.saved_scroll_y = (-f32::from(off.y)).max(0.0);
        }
    }

    /// 1:1 对齐 `WorkspaceSidebar.tsx`：
    /// - 切换 Workspace 时重置搜索词、根折叠态、分组覆盖名与滚动条偏移
    /// - 侧栏隐藏后重新展开时恢复保存的 `scrollTop`
    /// - 当前 Workspace 配置了非空 TAPD 关键字时，在当前仓库提交草稿第二行幂等填入关键字
    pub fn sync_sidebar_ui_scope(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cur_ws_id = self.runtime_snap.workspace.id.clone();
        let hidden_now = self.surface.is_full_page() || self.sidebar_collapsed;

        if self.sb_ui.scope_ws_id != cur_ws_id {
            self.sb_ui.scope_ws_id = cur_ws_id.clone();
            self.workspace_root_collapsed = false;
            self.sb_ui.saved_scroll_y = 0.0;
            self.sb_ui.pending_restore_scroll = false;
            self.sb_ui.group_name_overrides.clear();
            self.sb_ui.group_drag = None;
            self.sb_ui.suppress_group_click_until = None;
            self.sb_ui
                .tree_scroll_handle
                .set_offset(point(px(0.), px(0.)));
            if !self.sidebar_search_input.read(cx).value().is_empty() {
                self.sidebar_search_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
            }
        } else if !self.sb_ui.was_hidden && hidden_now {
            let off = self.sb_ui.tree_scroll_handle.offset();
            self.sb_ui.saved_scroll_y = (-f32::from(off.y)).max(0.0);
            self.sb_ui.group_drag = None;
        } else if self.sb_ui.was_hidden && !hidden_now {
            let y = self.sb_ui.saved_scroll_y;
            self.sb_ui
                .tree_scroll_handle
                .set_offset(point(px(0.), px(-y)));
        }
        self.sb_ui.was_hidden = hidden_now;

        self.maybe_prefill_tapd_in_commit_body(window, cx);
    }

    pub fn maybe_prefill_tapd_in_commit_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ws_id = self.runtime_snap.workspace.id.clone();
        let kw = self
            .runtime_snap
            .settings
            .tapd_keyword_for_workspace(&ws_id);
        if kw.is_empty() {
            self.sb_ui.last_applied_tapd = None;
            return;
        }
        let target_key = self
            .current_target()
            .map(|t| t.key())
            .unwrap_or_else(|| ws_id.clone());
        let scope_pair = (target_key, kw.clone());
        if self.sb_ui.last_applied_tapd.as_ref() == Some(&scope_pair) {
            return;
        }
        self.sb_ui.last_applied_tapd = Some(scope_pair);
        let existing_body = self.commit_body_input.read(cx).value().to_string();
        if existing_body.lines().any(|l| l.trim() == kw) {
            return;
        }
        let next_body = if existing_body.trim().is_empty() {
            kw
        } else {
            format!("{kw}\n{}", existing_body.trim_start_matches('\n'))
        };
        self.commit_body_input
            .update(cx, |s, cx| s.set_value(next_body, window, cx));
    }

    pub fn render_workspace_sidebar(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let sidebar_w = if viewport_width_px(window) <= 1240.0 {
            244.0
        } else {
            268.0
        };
        div()
            .id("workspace-sidebar-panel")
            .test_support()
            .w(px(sidebar_w))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(p.sidebar)
            .border_r_1()
            .border_color(p.border_soft)
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                if let Some(drag) = &mut this.sb_ui.group_drag
                    && !drag.active
                    && (f32::from(ev.position.y) - drag.start_y).abs() >= 6.0
                {
                    drag.active = true;
                    this.sb_ui.suppress_group_click_until =
                        Some(Instant::now() + Duration::from_millis(800));
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.finish_sidebar_group_drag(cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.sb_ui.group_drag = None;
                    cx.notify();
                }),
            )
            .child(self.render_sidebar_workspace_switcher(p, cx))
            .child(self.render_sidebar_search_and_filter(p, cx))
            .child(self.render_sidebar_repository_tree(p, cx))
            .child(self.render_sidebar_footer_bar(p, cx))
    }

    fn finish_sidebar_group_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.sb_ui.group_drag.take() else {
            return;
        };
        if drag.active {
            self.sb_ui.suppress_group_click_until =
                Some(Instant::now() + Duration::from_millis(450));
            if let Some(target_gid) = drag.over_group_id
                && target_gid != drag.dragged_group_id
            {
                let _ = self.runtime.reorder_group(
                    &drag.dragged_group_id,
                    &target_gid,
                    drag.place_after,
                );
                self.sync_from_runtime(cx);
                return;
            }
        }
        cx.notify();
    }

    fn render_sidebar_workspace_switcher(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let snap = &self.runtime_snap;
        let ws_name = snap.workspace.name.clone();
        let workspaces = snap.catalog.workspaces.clone();
        let active_ws_id = snap.catalog.active_workspace_id.clone();
        let ws_count = workspaces.len().max(1);
        let busy = self.workspace_busy_op.is_some();
        let show_caption_skeleton = !self.workspace_restored
            && snap.workspace.roots().is_empty()
            && snap.workspace.repositories.is_empty();
        let entity = cx.entity().clone();

        let trigger = Button::new("sidebar-ws-switcher")
            .cursor_pointer()
            .custom(flat_ghost_variant(cx, p.text))
            .min_h(px(58.))
            .w_full()
            .px_3()
            .py_2()
            .rounded(px(0.))
            .border_b_1()
            .border_color(p.border_soft)
            .child(
                div()
                    .id("sidebar-ws-switcher-inner")
                    .test_support()
                    .aria_label("切换 Workspace")
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .w(px(34.))
                            .h(px(34.))
                            .flex_shrink_0()
                            .rounded(px(RADIUS_MD))
                            .bg(p.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.on_accent)
                            .child(icon_layers().with_size(px(18.))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .items_start()
                            .overflow_hidden()
                            .child(
                                div()
                                    .w_full()
                                    .text_left()
                                    .text_xs()
                                    .font_semibold()
                                    .truncate()
                                    .text_color(p.text)
                                    .child(ws_name),
                            )
                            .child(if show_caption_skeleton {
                                skeleton_block(128.0, 11.0, 4.0, p).into_any_element()
                            } else {
                                div()
                                    .w_full()
                                    .text_left()
                                    .text_xs()
                                    .truncate()
                                    .text_color(p.muted)
                                    .child(format!("{ws_count} 个 Workspace · 本地持久化"))
                                    .into_any_element()
                            }),
                    )
                    .child(
                        div()
                            .id("sidebar-ws-dropdown-btn")
                            .test_support()
                            .w(px(18.))
                            .h(px(18.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.muted)
                            .child(Icon::new(IconName::ChevronDown).small()),
                    ),
            );

        gitnest_menu_popover("sidebar-ws-popover", 244.0, Anchor::TopLeft, p)
            .trigger(trigger)
            .content(move |_, _, cx| {
                let pop = cx.entity().downgrade();
                let p = GitNestPalette::from_cx(cx);
                let can_delete = workspaces.len() > 1 && !busy;
                let only_one = workspaces.len() <= 1;
                let (e_new, e_del) = (entity.clone(), entity.clone());

                let rows = workspaces.iter().enumerate().map(|(ix, candidate)| {
                    let cid = candidate.id.clone();
                    let checked = cid == active_ws_id;
                    let ent = entity.clone();
                    let ic = div()
                        .text_color(if checked { p.accent } else { p.muted })
                        .child(icon_layers().xsmall())
                        .into_any_element();
                    let tr = checked.then(|| {
                        div()
                            .text_color(p.accent)
                            .child(icon_check().xsmall())
                            .into_any_element()
                    });
                    menu_item(
                        ("ws-opt", ix),
                        pop.clone(),
                        Some(ic),
                        candidate.name.clone(),
                        tr,
                        checked,
                        false,
                        busy,
                        p,
                        move |window, cx| {
                            ent.update(cx, |app, cx| {
                                app.switch_workspace(cid.clone(), window, cx);
                            });
                        },
                    )
                });

                let del_row = div()
                    .id("ws-act-delete-wrap")
                    .w_full()
                    .child(menu_item(
                        "ws-act-delete",
                        pop.clone(),
                        Some(icon_warning().xsmall().into_any_element()),
                        "删除当前 Workspace",
                        None,
                        false,
                        true,
                        !can_delete,
                        p,
                        move |window, cx| {
                            e_del.update(cx, |app, cx| {
                                app.open_delete_workspace_dialog(window, cx);
                            });
                        },
                    ))
                    .when(only_one, |el| {
                        el.tooltip(|win, cx| {
                            Tooltip::new("至少需要保留一个 Workspace").build(win, cx)
                        })
                    });

                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .id("ws-switcher-menu-heading")
                            .test_support()
                            .aria_label("Workspace")
                            .child(menu_heading("Workspace", p)),
                    )
                    .children(rows)
                    .child(menu_separator(p))
                    .child(menu_item(
                        "ws-act-new",
                        pop,
                        Some(icon_plus().xsmall().into_any_element()),
                        "新建 Workspace",
                        None,
                        false,
                        false,
                        busy,
                        p,
                        move |window, cx| {
                            e_new.update(cx, |app, cx| {
                                app.pick_and_create_workspace(window, cx);
                            });
                        },
                    ))
                    .child(del_row)
            })
    }

    fn render_sidebar_search_and_filter(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ws = &self.runtime_snap.workspace;
        let show_changed_only = self
            .runtime_snap
            .settings
            .changed_repositories_only_for_workspace(&ws.id);
        let query = self.sidebar_search_input.read(cx).value().to_string();
        let visible_groups = filter_visible_sidebar_groups(
            ws,
            &self.runtime_snap.snapshots,
            &self.sb_ui.group_name_overrides,
            &query,
            show_changed_only,
        );
        let has_visible_groups = !visible_groups.is_empty();
        let all_groups_have_expanded = visible_groups.iter().any(|vg| !vg.group.collapsed);
        let entity = cx.entity().clone();

        let filter_trigger = flat_icon_button(
            "sidebar-filter-more-btn",
            CONTROL_H_COMPACT,
            show_changed_only,
            cx,
        )
        .bg(p.surface)
        .border_1()
        .border_color(if show_changed_only {
            p.accent
        } else {
            p.border_soft
        })
        .icon(icon_more())
        .tooltip("仓库筛选菜单");

        div()
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .id("sidebar-search-field")
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .child(
                        Input::new(&self.sidebar_search_input)
                            .h(px(CONTROL_H_COMPACT))
                            .cleanable(true)
                            .prefix(Icon::new(IconName::Search).small()),
                    ),
            )
            .child(
                gitnest_menu_popover(
                    "sidebar-repo-filter-popover",
                    MENU_SURFACE_WIDTH_PX,
                    Anchor::TopLeft,
                    p,
                )
                .trigger(filter_trigger)
                .content(move |_, _, cx| {
                    let pop = cx.entity().downgrade();
                    let p = GitNestPalette::from_cx(cx);
                    let (e_chg, e_grp) = (entity.clone(), entity.clone());
                    let chg_icon = if show_changed_only {
                        icon_layers().with_size(px(15.)).into_any_element()
                    } else {
                        icon_file_code().with_size(px(15.)).into_any_element()
                    };
                    let chg_label = if show_changed_only {
                        "全部仓库"
                    } else {
                        "变更仓库"
                    };
                    let grp_icon = if all_groups_have_expanded {
                        icon_sidebar_collapse()
                            .with_size(px(15.))
                            .into_any_element()
                    } else {
                        icon_sidebar_expand().with_size(px(15.)).into_any_element()
                    };
                    let grp_label = if all_groups_have_expanded {
                        "收起分组"
                    } else {
                        "展开分组"
                    };
                    let grp_tip = if all_groups_have_expanded {
                        "收起所有仓库分组"
                    } else {
                        "展开所有仓库分组"
                    };

                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(menu_item(
                            "sb-filter-toggle-changed",
                            pop.clone(),
                            Some(chg_icon),
                            chg_label,
                            None,
                            false,
                            false,
                            false,
                            p,
                            move |_, cx| {
                                e_chg.update(cx, |app, cx| {
                                    app.toggle_sidebar_changed_repositories_only(cx);
                                });
                            },
                        ))
                        .when(has_visible_groups, |el| {
                            el.child(
                                div()
                                    .id("sb-filter-toggle-groups-wrap")
                                    .w_full()
                                    .child(menu_item(
                                        "sb-filter-toggle-groups",
                                        pop,
                                        Some(grp_icon),
                                        grp_label,
                                        None,
                                        false,
                                        false,
                                        false,
                                        p,
                                        move |_, cx| {
                                            e_grp.update(cx, |app, cx| {
                                                app.toggle_all_groups_collapsed(
                                                    all_groups_have_expanded,
                                                    cx,
                                                );
                                            });
                                        },
                                    ))
                                    .tooltip(move |win, cx| Tooltip::new(grp_tip).build(win, cx)),
                            )
                        })
                }),
            )
    }

    pub fn toggle_sidebar_changed_repositories_only(&mut self, cx: &mut Context<Self>) {
        let ws_id = self.runtime_snap.workspace.id.clone();
        let cur = self
            .runtime_snap
            .settings
            .changed_repositories_only_for_workspace(&ws_id);
        let mut next = self.runtime_snap.settings.clone();
        next.set_changed_repositories_only_for_workspace(&ws_id, !cur);
        if self.runtime.update_settings(next, None).is_ok() {
            self.sync_from_runtime(cx);
        }
    }
}

impl GitNestApp {
    fn render_sidebar_repository_tree(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let snap = &self.runtime_snap;
        let ws = &snap.workspace;
        let show_initial_skeleton =
            !self.workspace_restored && !ws.roots().is_empty() && ws.repositories.is_empty();

        if show_initial_skeleton {
            return render_sidebar_initial_skeleton(p).into_any_element();
        }

        let query = self.sidebar_search_input.read(cx).value().to_string();
        let query_trimmed = query.trim().to_string();
        let show_changed_only = snap
            .settings
            .changed_repositories_only_for_workspace(&ws.id);
        let visible_groups = filter_visible_sidebar_groups(
            ws,
            &snap.snapshots,
            &self.sb_ui.group_name_overrides,
            &query_trimmed,
            show_changed_only,
        );

        let ws_selected = self.surface == ActiveMainSurface::WorkspaceMatrix;
        let root_collapsed = self.workspace_root_collapsed;
        let has_offline_root = ws
            .scan_issues
            .iter()
            .any(|i| i.code == WorkspaceScanIssueCode::DirectoryUnavailable);
        let dir_label = if has_offline_root {
            ws.path
                .clone()
                .unwrap_or_else(|| "Workspace 根目录不可用".into())
        } else {
            ws.path
                .clone()
                .or_else(|| ws.canonical_path.clone())
                .or_else(|| ws.additional_roots.first().map(|r| r.path.clone()))
                .unwrap_or_else(|| "Workspace 根目录不可用".into())
        };

        let group_sections: Vec<_> = visible_groups
            .into_iter()
            .map(|vg| self.render_sidebar_group_block(vg, p, cx))
            .collect();

        let has_filter_active = !query_trimmed.is_empty() || show_changed_only;

        div()
            .id("sidebar-repo-tree-scroll")
            .test_support()
            .flex_1()
            .min_h_0()
            .w_full()
            .px_2()
            .pb_3()
            .track_scroll(&self.sb_ui.tree_scroll_handle)
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_1()
            .child(self.render_sidebar_workspace_root_row(
                ws_selected,
                root_collapsed,
                dir_label,
                p,
                cx,
            ))
            .when(!root_collapsed && has_offline_root, |el| {
                el.child(
                    div()
                        .id("sidebar-offline-root-warning")
                        .test_support()
                        .aria_label("Workspace 根目录不可用")
                        .mx_1()
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(RADIUS_MD))
                        .bg(p.yellow_soft)
                        .border_1()
                        .border_color(p.yellow.opacity(0.35))
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .text_color(p.yellow)
                        .child(icon_warning().xsmall())
                        .child("Workspace 根目录不可用"),
                )
            })
            .when(!root_collapsed, |el| {
                if group_sections.is_empty() {
                    el.child(self.render_sidebar_empty_state(has_filter_active, p, cx))
                } else {
                    el.children(group_sections)
                }
            })
            .into_any_element()
    }

    fn render_sidebar_workspace_root_row(
        &self,
        ws_selected: bool,
        root_collapsed: bool,
        dir_label: String,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ws = &self.runtime_snap.workspace;
        let ws_name = ws.name.clone();
        let root_path_opt = ws
            .path
            .clone()
            .or_else(|| ws.additional_roots.first().map(|r| r.path.clone()));
        let busy = self.workspace_busy_op.is_some();
        let can_del_ws = self.runtime_snap.catalog.workspaces.len() > 1 && !busy;
        let tools: Vec<OpenInEntry> = build_open_in_entries(&self.discovered_tools);
        let entity_ctx = cx.entity().clone();

        div()
            .id("sidebar-ws-root-heading")
            .test_support()
            .relative()
            .w_full()
            .p_2()
            .rounded(px(RADIUS_MD))
            .bg(if ws_selected {
                p.accent_soft
            } else {
                gpui_kit::transparent_black()
            })
            .when(!ws_selected, |el| el.hover(|s| s.bg(p.surface_hover)))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .when(ws_selected, |el| {
                el.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(6.))
                        .bottom(px(6.))
                        .w(px(2.))
                        .bg(p.accent),
                )
            })
            .context_menu(move |menu, window, cx| {
                build_workspace_root_context_menu(
                    menu,
                    entity_ctx.clone(),
                    root_path_opt.clone(),
                    tools.clone(),
                    busy,
                    can_del_ws,
                    window,
                    cx,
                )
            })
            .child(
                div()
                    .id("sidebar-ws-root-open")
                    .test_support()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_main_surface(ActiveMainSurface::WorkspaceMatrix, cx);
                    }))
                    .child(
                        div()
                            .w(px(28.))
                            .h(px(28.))
                            .flex_shrink_0()
                            .rounded(px(RADIUS_MD))
                            .bg(p.accent_soft)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.accent)
                            .child(Icon::new(IconName::Folder).small()),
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
                                    .font_semibold()
                                    .truncate()
                                    .text_color(p.text)
                                    .child(ws_name),
                            )
                            .child(
                                div()
                                    .font_family("Cascadia Code")
                                    .text_xs()
                                    .truncate()
                                    .text_color(p.muted)
                                    .child(dir_label),
                            ),
                    ),
            )
            .child(
                flat_icon_button("sidebar-ws-root-collapse", 24.0, false, cx)
                    .icon(if root_collapsed {
                        Icon::new(IconName::ChevronRight).xsmall()
                    } else {
                        Icon::new(IconName::ChevronDown).xsmall()
                    })
                    .tooltip("打开 Workspace 概览")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_main_surface(ActiveMainSurface::WorkspaceMatrix, cx);
                        this.workspace_root_collapsed = !this.workspace_root_collapsed;
                        cx.notify();
                    })),
            )
    }

    fn render_sidebar_empty_state(
        &self,
        has_filter_active: bool,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let msg = if has_filter_active {
            "当前筛选条件没有匹配的仓库。"
        } else {
            "Workspace 根目录中尚未发现仓库，可尝试重新扫描。"
        };
        div()
            .id("sidebar-empty-state")
            .test_support()
            .aria_label(msg)
            .mx_1()
            .mt_2()
            .p_3()
            .rounded(px(RADIUS_MD))
            .bg(p.surface)
            .border_1()
            .border_color(p.border_soft)
            .flex()
            .flex_col()
            .items_start()
            .gap_2()
            .text_xs()
            .text_color(p.muted)
            .child(msg)
            .when(has_filter_active, |el| {
                el.child(
                    flat_bordered_button(
                        "sb-empty-clear-filter",
                        CONTROL_H_COMPACT,
                        true,
                        1200.0,
                        cx,
                    )
                    .label("清除筛选")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.sidebar_search_input
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        let ws_id = this.runtime_snap.workspace.id.clone();
                        if this
                            .runtime_snap
                            .settings
                            .changed_repositories_only_for_workspace(&ws_id)
                        {
                            let mut next = this.runtime_snap.settings.clone();
                            next.set_changed_repositories_only_for_workspace(&ws_id, false);
                            let _ = this.runtime.update_settings(next, None);
                            this.sync_from_runtime(cx);
                        }
                        cx.notify();
                    })),
                )
            })
    }

    fn render_sidebar_group_block(
        &self,
        vg: VisibleSidebarGroup,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let grp = vg.group;
        let display_name = vg.display_name;
        let gid = grp.id.clone();
        let (gid_toggle, gid_down, gid_hover, gid_ctx) =
            (gid.clone(), gid.clone(), gid.clone(), gid.clone());
        let gname_ctx = display_name.clone();
        let collapsed = grp.collapsed;
        let count = vg.targets.len();
        let entity = cx.entity().clone();
        let selected_key = self.current_target().map(|t| t.key());
        let ws = &self.runtime_snap.workspace;
        let tools: Vec<OpenInEntry> = build_open_in_entries(&self.discovered_tools);
        let busy = self.workspace_busy_op.is_some();

        let is_dragging = self
            .sb_ui
            .group_drag
            .as_ref()
            .is_some_and(|d| d.active && d.dragged_group_id == gid);
        let drop_indicator = self.sb_ui.group_drag.as_ref().and_then(|d| {
            if d.active
                && d.over_group_id.as_deref() == Some(gid.as_str())
                && d.dragged_group_id != gid
            {
                Some(d.place_after)
            } else {
                None
            }
        });

        let rows: Vec<_> = vg
            .targets
            .into_iter()
            .enumerate()
            .map(|(ix, (target, wt))| {
                let is_selected = self.surface == ActiveMainSurface::RepositoryWorkbench
                    && selected_key.as_deref() == Some(target.key().as_str());
                let st = self.runtime_snap.snapshots.get(&target.key());
                let repo_name = ws
                    .find_repository(&wt.repository_id)
                    .map_or_else(|| wt.name.clone(), |r| r.name.clone());
                let row_name = if !wt.name.trim().is_empty() {
                    wt.name.clone()
                } else {
                    repo_name
                };
                let is_root_repo = is_workspace_root_repository(ws, &wt);
                render_sidebar_repository_row(
                    format!("{}-{ix}", grp.id),
                    row_name,
                    target,
                    wt,
                    st,
                    is_selected,
                    is_root_repo,
                    busy,
                    tools.clone(),
                    p,
                    cx,
                )
            })
            .collect();

        div()
            .flex()
            .flex_col()
            .mt_1()
            .child(
                div()
                    .id(SharedString::from(format!("grp-hdr-{}", grp.id)))
                    .test_support()
                    .aria_label(display_name.clone())
                    .relative()
                    .w_full()
                    .min_h(px(CONTROL_H_COMPACT))
                    .px_2()
                    .rounded(px(RADIUS_MD))
                    .when(is_dragging, |el| el.opacity(0.56))
                    .hover(|s| s.bg(p.surface_hover))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1p5()
                    .when(drop_indicator == Some(false), |el| {
                        el.child(
                            div()
                                .absolute()
                                .top_0()
                                .left_1()
                                .right_1()
                                .h(px(2.))
                                .bg(p.accent),
                        )
                    })
                    .when(drop_indicator == Some(true), |el| {
                        el.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_1()
                                .right_1()
                                .h(px(2.))
                                .bg(p.accent),
                        )
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _, _| {
                            this.sb_ui.group_drag = Some(GroupDragState {
                                dragged_group_id: gid_down.clone(),
                                start_y: f32::from(ev.position.y),
                                active: false,
                                over_group_id: None,
                                place_after: false,
                            });
                        }),
                    )
                    .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                        if let Some(drag) = &mut this.sb_ui.group_drag
                            && drag.active
                            && drag.dragged_group_id != gid_hover
                        {
                            let after = f32::from(ev.position.y) >= drag.start_y;
                            if drag.over_group_id.as_deref() != Some(gid_hover.as_str())
                                || drag.place_after != after
                            {
                                drag.over_group_id = Some(gid_hover.clone());
                                drag.place_after = after;
                                cx.notify();
                            }
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this
                            .sb_ui
                            .suppress_group_click_until
                            .is_some_and(|until| Instant::now() < until)
                        {
                            this.sb_ui.suppress_group_click_until = None;
                            return;
                        }
                        this.toggle_group_collapsed(gid_toggle.clone(), !collapsed, cx);
                    }))
                    .context_menu(move |menu, _, _| {
                        let e_ren = entity.clone();
                        let gid_c = gid_ctx.clone();
                        let gname_c = gname_ctx.clone();
                        menu.item(
                            PopupMenuItem::new("重命名分组")
                                .icon(icon_tag().small())
                                .on_click(move |_, window, cx| {
                                    e_ren.update(cx, |app, cx| {
                                        app.open_rename_group_dialog(
                                            gid_c.clone(),
                                            gname_c.clone(),
                                            window,
                                            cx,
                                        );
                                    });
                                }),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_xs()
                            .font_semibold()
                            .text_color(p.muted)
                            .child(if collapsed {
                                Icon::new(IconName::ChevronRight).xsmall()
                            } else {
                                Icon::new(IconName::ChevronDown).xsmall()
                            })
                            .child(div().truncate().child(display_name)),
                    )
                    .child(
                        div()
                            .min_w(px(20.))
                            .h(px(18.))
                            .px_1()
                            .rounded(px(999.))
                            .bg(p.surface_3)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .text_color(p.muted)
                            .child(format!("{count}")),
                    ),
            )
            .when(!collapsed, |el| {
                el.child(
                    div()
                        .ml_2()
                        .pl_1()
                        .border_l_1()
                        .border_color(p.border_soft)
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(if rows.is_empty() {
                            div()
                                .min_h(px(CONTROL_H_COMPACT))
                                .px_2()
                                .flex()
                                .items_center()
                                .text_xs()
                                .text_color(p.muted)
                                .child("暂无仓库")
                                .into_any_element()
                        } else {
                            div()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .children(rows)
                                .into_any_element()
                        }),
                )
            })
    }

    fn render_sidebar_footer_bar(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let busy = self.workspace_busy_op.is_some();
        let has_ws_roots = !self.runtime_snap.workspace.roots().is_empty();
        div()
            .px_3()
            .py_2p5()
            .border_t_1()
            .border_color(p.border_soft)
            .flex()
            .items_center()
            .gap_1p5()
            .child(
                div().flex_1().child(
                    flat_bordered_button(
                        "sidebar-footer-add-dir",
                        CONTROL_H_COMPACT,
                        true,
                        1200.0,
                        cx,
                    )
                    .w_full()
                    .gn_disabled(busy)
                    .icon(IconName::Plus)
                    .label("添加目录")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.pick_and_add_directory(window, cx);
                    })),
                ),
            )
            .child(
                flat_icon_button("sidebar-footer-rescan", CONTROL_H_COMPACT, false, cx)
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface_2)
                    .gn_disabled(busy || !has_ws_roots)
                    .icon(icon_refresh())
                    .tooltip("重新扫描 Workspace")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.rescan_workspace(window, cx);
                    })),
            )
    }
}

fn render_sidebar_initial_skeleton(p: GitNestPalette) -> impl IntoElement {
    div()
        .id("sidebar-initial-skeleton")
        .test_support()
        .flex_1()
        .w_full()
        .px_3()
        .py_2()
        .flex()
        .flex_col()
        .gap_2()
        .child(skeleton_block(210.0, 38.0, RADIUS_MD, p))
        .child(skeleton_block(140.0, 24.0, RADIUS_MD, p))
        .children((0..5).map(|_| skeleton_block(224.0, 46.0, RADIUS_MD, p)))
}

#[allow(clippy::too_many_arguments)]
fn render_sidebar_repository_row(
    row_id: String,
    display_name: String,
    target: RepositoryTarget,
    wt: WorkspaceWorktree,
    snap: Option<&RepositoryStatusSnapshot>,
    selected: bool,
    is_root_repo: bool,
    busy: bool,
    tools: Vec<OpenInEntry>,
    p: GitNestPalette,
    cx: &mut Context<GitNestApp>,
) -> impl IntoElement + use<> {
    let branch = snap
        .and_then(|s| s.branch.clone())
        .or_else(|| wt.branch.clone())
        .unwrap_or_else(|| "detached".into());
    let (tone, status_text) = sidebar_snapshot_tone_and_status(snap);
    let (dot_color, status_fg) = tone_colors(tone, p);

    let t_click = target.clone();
    let t_ctx = target;
    let wt_path = wt.path.clone();
    let wt_path_tip = wt.path;
    let name_ctx = display_name.clone();
    let entity = cx.entity().clone();

    div()
        .id(SharedString::from(format!("sb-row-{row_id}")))
        .test_support()
        .aria_label(display_name.clone())
        .relative()
        .w_full()
        .min_h(px(48.))
        .px_1p5()
        .py_1()
        .rounded(px(RADIUS_MD))
        .bg(if selected {
            p.accent_soft
        } else {
            gpui_kit::transparent_black()
        })
        .when(!selected, |el| el.hover(|s| s.bg(p.surface_hover)))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_1p5()
        .tooltip(move |win, cx| Tooltip::new(wt_path_tip.clone()).build(win, cx))
        .when(selected, |el| {
            el.child(
                div()
                    .absolute()
                    .left(px(-4.))
                    .top(px(12.))
                    .w(px(3.))
                    .h(px(24.))
                    .rounded_r(px(3.))
                    .bg(p.accent),
            )
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            this.activate_repository_target(t_click.clone(), window, cx);
        }))
        .context_menu(move |menu, window, cx| {
            build_sidebar_row_context_menu(
                menu,
                entity.clone(),
                t_ctx.clone(),
                name_ctx.clone(),
                wt_path.clone(),
                is_root_repo,
                busy,
                tools.clone(),
                window,
                cx,
            )
        })
        .child(
            // 24x24 `.repository-state` icon box + 7x7 status dot (`shell.css:1006-1056`)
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
                .child(icon_repository().with_size(px(13.)))
                .when_some(dot_color, |el, dot_bg| {
                    el.child(
                        div()
                            .id(SharedString::from(format!("sb-dot-{row_id}")))
                            .test_support()
                            .absolute()
                            .right(px(-2.))
                            .bottom(px(-2.))
                            .w(px(7.))
                            .h(px(7.))
                            .rounded(px(999.))
                            .bg(dot_bg)
                            .border_2()
                            .border_color(p.sidebar),
                    )
                }),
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
                        .text_xs()
                        .font_medium()
                        .truncate()
                        .text_color(if selected { p.text } else { p.text_soft })
                        .child(display_name),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(p.muted)
                        .child(icon_branch().with_size(px(11.)))
                        .child(div().truncate().child(branch)),
                ),
        )
        .when_some(status_text, |el, txt| {
            el.child(
                div()
                    .id(SharedString::from(format!("sb-status-{row_id}")))
                    .test_support()
                    .aria_label(txt.clone())
                    .px_1()
                    .flex_shrink_0()
                    .text_xs()
                    .font_semibold()
                    .text_color(status_fg)
                    .child(txt),
            )
        })
}

fn attach_open_in_submenu(
    menu: PopupMenu,
    entity: Entity<GitNestApp>,
    dir_path: String,
    entries: Vec<OpenInEntry>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    menu.submenu_with_icon(
        Some(icon_external().with_size(px(14.))),
        "打开方式",
        window,
        cx,
        move |mut sub, _, _| {
            sub = sub
                .min_w(px(MENU_SURFACE_WIDTH_PX))
                .max_w(px(MENU_SURFACE_WIDTH_PX));
            for entry in &entries {
                let k = entry.kind;
                let exe = entry.executable.clone();
                let lbl = entry.label;
                let ent = entity.clone();
                let target_dir = dir_path.clone();
                sub = sub.item(
                    PopupMenuItem::element(move |_, _| {
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(render_external_tool_badge(k, exe.as_deref()))
                            .child(lbl)
                    })
                    .on_click(move |_, window, cx| {
                        ent.update(cx, |app, cx| {
                            app.launch_external_tool(k, &target_dir, window, cx);
                        });
                    }),
                );
            }
            sub
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn build_workspace_root_context_menu(
    mut menu: PopupMenu,
    entity: Entity<GitNestApp>,
    root_path_opt: Option<String>,
    tools: Vec<OpenInEntry>,
    busy: bool,
    can_del_ws: bool,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let (e_ren, e_tapd, e_scan, e_open, e_del) = (
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity,
    );
    menu = menu
        .min_w(px(MENU_SURFACE_WIDTH_PX))
        .max_w(px(MENU_SURFACE_WIDTH_PX))
        .item(
            PopupMenuItem::new("修改显示名称")
                .disabled(busy)
                .icon(icon_settings().small())
                .on_click(move |_, window, cx| {
                    e_ren.update(cx, |app, cx| {
                        app.open_rename_workspace_dialog(window, cx);
                    });
                }),
        )
        .item(
            PopupMenuItem::new("设置 TAPD 关键字")
                .icon(icon_tag().small())
                .on_click(move |_, window, cx| {
                    e_tapd.update(cx, |app, cx| {
                        app.open_tapd_keyword_dialog(window, cx);
                    });
                }),
        )
        .item(
            PopupMenuItem::new("重新扫描")
                .disabled(busy)
                .icon(icon_refresh().small())
                .on_click(move |_, window, cx| {
                    e_scan.update(cx, |app, cx| {
                        app.rescan_workspace(window, cx);
                    });
                }),
        );
    if let Some(root_dir) = root_path_opt {
        menu = attach_open_in_submenu(menu, e_open, root_dir, tools, window, cx);
    }
    menu.separator().item(
        PopupMenuItem::new("删除 Workspace")
            .danger()
            .disabled(!can_del_ws)
            .icon(icon_warning().small())
            .on_click(move |_, window, cx| {
                e_del.update(cx, |app, cx| {
                    app.open_delete_workspace_dialog(window, cx);
                });
            }),
    )
}

#[allow(clippy::too_many_arguments)]
fn build_sidebar_row_context_menu(
    mut menu: PopupMenu,
    entity: Entity<GitNestApp>,
    target: RepositoryTarget,
    repo_name: String,
    wt_path: String,
    is_root_repo: bool,
    busy: bool,
    tools: Vec<OpenInEntry>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let e_open = entity.clone();
    let e_rm = entity;
    let rm_path = wt_path.clone();
    menu = menu
        .min_w(px(MENU_SURFACE_WIDTH_PX))
        .max_w(px(MENU_SURFACE_WIDTH_PX));
    menu = attach_open_in_submenu(menu, e_open, wt_path, tools, window, cx);
    let rm_label = if is_root_repo {
        "Workspace 根仓库"
    } else {
        "移出 Workspace"
    };
    menu.separator().item(
        PopupMenuItem::new(rm_label)
            .danger()
            .disabled(busy || is_root_repo)
            .icon(icon_warning().small())
            .on_click(move |_, window, cx| {
                e_rm.update(cx, |app, cx| {
                    app.open_remove_repository_dialog(
                        target.clone(),
                        repo_name.clone(),
                        Some(rm_path.clone()),
                        window,
                        cx,
                    );
                });
            }),
    )
}

fn render_dialog_path_card(
    caption: &'static str,
    bold_name: Option<String>,
    code_path: Option<String>,
    p: GitNestPalette,
) -> impl IntoElement {
    div()
        .p_3()
        .rounded(px(RADIUS_MD))
        .bg(p.surface_2)
        .border_1()
        .border_color(p.border_soft)
        .flex()
        .flex_col()
        .gap_1()
        .text_xs()
        .child(div().text_color(p.muted).child(caption))
        .when_some(bold_name, |el, n| {
            el.child(div().font_semibold().text_color(p.text).child(n))
        })
        .when_some(code_path, |el, cp| {
            el.child(
                div()
                    .font_family("Cascadia Code")
                    .text_color(p.text_soft)
                    .truncate()
                    .child(cp),
            )
        })
}

fn render_danger_warning_callout(text: &'static str, p: GitNestPalette) -> impl IntoElement {
    div()
        .p_3()
        .rounded(px(RADIUS_MD))
        .bg(p.red_soft)
        .border_1()
        .border_color(p.red.opacity(0.35))
        .flex()
        .items_start()
        .gap_2()
        .text_xs()
        .text_color(p.red)
        .child(div().mt_0p5().child(icon_warning().xsmall()))
        .child(div().flex_1().child(text))
}

impl GitNestApp {
    /// 1:1 对齐 `WorkspaceGroupRenameDialog`
    pub fn open_rename_group_dialog(
        &mut self,
        group_id: String,
        current_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(current_name));
        let entity = cx.entity().clone();
        let initial_focus = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if initial_focus.replace(false) {
                input.update(cx, |s, cx| s.focus(window, cx));
            }
            let p = GitNestPalette::from_cx(cx);
            let inp = input.clone();
            let ent = entity.clone();
            let gid = group_id.clone();
            let empty = inp.read(cx).value().trim().is_empty();
            configure_container_dialog(dialog, 420.0)
                .title("重命名分组")
                .centered()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .text_xs()
                        .child(
                            div()
                                .font_medium()
                                .text_color(p.text_soft)
                                .child("分组名称"),
                        )
                        .child(Input::new(&inp).h(px(CONTROL_H_REGULAR))),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            flat_bordered_button(
                                "grp-ren-cancel",
                                CONTROL_H_COMPACT,
                                true,
                                1200.0,
                                cx,
                            )
                            .label("取消")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            style_rect_button(
                                Button::new("grp-ren-ok").custom(primary_button_variant(cx)),
                                CONTROL_H_COMPACT,
                                true,
                                1200.0,
                            )
                            .gn_disabled(empty)
                            .icon(icon_check())
                            .label("保存分组名称")
                            .on_click(move |_, window, cx| {
                                let name = inp.read(cx).value().trim().to_string();
                                if name.is_empty() {
                                    return;
                                }
                                window.close_dialog(cx);
                                ent.update(cx, |app, cx| {
                                    app.sb_ui
                                        .group_name_overrides
                                        .insert(gid.clone(), name.clone());
                                    let _ = app.runtime.rename_group(&gid, &name);
                                    app.sync_from_runtime(cx);
                                });
                            }),
                        ),
                )
        });
    }

    /// 1:1 对齐 `WorkspaceRenameDialog` (`M6-10`)
    pub fn open_rename_workspace_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current_id = self.runtime_snap.workspace.id.clone();
        let initial_name = self.runtime_snap.workspace.name.clone();
        let ws_path = self.runtime_snap.workspace.path.clone();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(initial_name.clone()));
        let entity = cx.entity().clone();
        let initial_focus = Cell::new(true);

        window.open_dialog(cx, move |dialog, window, cx| {
            if initial_focus.replace(false) {
                input.update(cx, |s, cx| s.focus(window, cx));
            }
            let p = GitNestPalette::from_cx(cx);
            let inp = input.clone();
            let ent = entity.clone();
            let ws_id = current_id.clone();
            let init_n = initial_name.clone();
            let path_opt = ws_path.clone();
            let cur_val = inp.read(cx).value().trim().to_string();
            let save_disabled = cur_val.is_empty() || cur_val == init_n;

            configure_container_dialog(dialog, 440.0)
                .title("修改 Workspace 名称")
                .centered()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .text_xs()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .child(
                                    div()
                                        .font_medium()
                                        .text_color(p.text_soft)
                                        .child("Workspace 名称"),
                                )
                                .child(Input::new(&inp).h(px(CONTROL_H_REGULAR)))
                                .child(
                                    div()
                                        .text_color(p.muted)
                                        .child("只修改 GitNest 中的显示名称，不会重命名磁盘目录。"),
                                ),
                        )
                        .when_some(path_opt, |el, root_p| {
                            el.child(render_dialog_path_card(
                                "Workspace 根目录",
                                None,
                                Some(root_p),
                                p,
                            ))
                        }),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            flat_bordered_button(
                                "ws-ren-cancel",
                                CONTROL_H_COMPACT,
                                true,
                                1200.0,
                                cx,
                            )
                            .label("取消")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            style_rect_button(
                                Button::new("ws-ren-ok").custom(primary_button_variant(cx)),
                                CONTROL_H_COMPACT,
                                true,
                                1200.0,
                            )
                            .gn_disabled(save_disabled)
                            .icon(icon_check())
                            .label("保存名称")
                            .on_click(move |_, window, cx| {
                                let name = inp.read(cx).value().trim().to_string();
                                if name.is_empty() {
                                    return;
                                }
                                window.close_dialog(cx);
                                ent.update(cx, |app, cx| {
                                    match app.runtime.rename_workspace(&ws_id, &name) {
                                        Ok(()) => {
                                            app.sync_from_runtime(cx);
                                            app.sync_inspector_ws_name(window, cx);
                                        }
                                        Err(err) => {
                                            push_app_toast(
                                                window,
                                                cx,
                                                "修改 Workspace 名称失败",
                                                err.to_string(),
                                                AppToastTone::Error,
                                            );
                                        }
                                    }
                                });
                            }),
                        ),
                )
        });
    }

    /// 1:1 对齐 `WorkspaceTapdKeywordDialog` (`M6-11`)
    pub fn open_tapd_keyword_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ws_id = self.runtime_snap.workspace.id.clone();
        let ws_name = self.runtime_snap.workspace.name.clone();
        let current = self
            .runtime_snap
            .settings
            .tapd_keyword_for_workspace(&ws_id);
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("例如：TAPD-12345")
                .default_value(current)
        });
        let ent = cx.entity().clone();
        let initial_focus = Cell::new(true);

        window.open_dialog(cx, move |dialog, window, cx| {
            if initial_focus.replace(false) {
                input.update(cx, |s, cx| s.focus(window, cx));
            }
            let p = GitNestPalette::from_cx(cx);
            let inp = input.clone();
            let e = ent.clone();
            let id = ws_id.clone();
            let help_copy =
                format!("用于 {ws_name}。留空可清除设置；生成 AI 提交信息时会自动插入第二行。");
            configure_container_dialog(dialog, 440.0)
                .title("设置 TAPD 关键字")
                .centered()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .text_xs()
                        .child(
                            div()
                                .font_medium()
                                .text_color(p.text_soft)
                                .child("TAPD 关键字"),
                        )
                        .child(Input::new(&inp).h(px(CONTROL_H_REGULAR)))
                        .child(div().text_color(p.muted).child(help_copy)),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            flat_bordered_button(
                                "tapd-cancel",
                                CONTROL_H_COMPACT,
                                true,
                                1200.0,
                                cx,
                            )
                            .label("取消")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            style_rect_button(
                                Button::new("tapd-ok").custom(primary_button_variant(cx)),
                                CONTROL_H_COMPACT,
                                true,
                                1200.0,
                            )
                            .icon(icon_check())
                            .label("保存关键字")
                            .on_click(move |_, window, cx| {
                                let kw = normalize_tapd_keyword(&inp.read(cx).value());
                                window.close_dialog(cx);
                                e.update(cx, |app, cx| {
                                    let mut next = app.runtime_snap.settings.clone();
                                    next.set_tapd_keyword_for_workspace(&id, &kw);
                                    if app.runtime.update_settings(next, None).is_ok() {
                                        app.sb_ui.last_applied_tapd = None;
                                        app.sync_from_runtime(cx);
                                        app.maybe_prefill_tapd_in_commit_body(window, cx);
                                    }
                                });
                            }),
                        ),
                )
        });
    }

    /// 1:1 对齐 `WorkspaceRepositoryRemoveDialog` (`M6-12`)
    pub fn open_remove_repository_dialog(
        &mut self,
        target: RepositoryTarget,
        repo_name: String,
        repo_path: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entity = cx.entity().clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let p = GitNestPalette::from_cx(cx);
            let ent = entity.clone();
            let tgt = target.clone();
            let rname = repo_name.clone();
            let rpath = repo_path.clone();
            configure_container_dialog(dialog, 440.0)
                .title("移出 Workspace？")
                .centered()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(render_dialog_path_card(
                            "目标仓库",
                            Some(rname),
                            rpath,
                            p,
                        ))
                        .child(render_danger_warning_callout(
                            "将把该仓库加入当前 Workspace 的排除列表，后续扫描仍会排除；不会删除磁盘目录、仓库或提交。",
                            p,
                        )),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            flat_bordered_button("rm-repo-cancel", CONTROL_H_COMPACT, true, 1200.0, cx)
                                .label("取消")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            style_rect_button(
                                Button::new("rm-repo-confirm")
                                    .custom(danger_strong_button_variant(cx)),
                                CONTROL_H_COMPACT,
                                true,
                                1200.0,
                            )
                            .icon(icon_warning())
                            .label("确认移出")
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                ent.update(cx, |app, cx| {
                                    let rid = tgt.repository_id.clone();
                                    match app.runtime.remove_repository_target_from_workspace(&tgt)
                                    {
                                        Ok(()) => {
                                            app.matrix_selected_keys
                                                .retain(|k| !k.starts_with(&format!("{rid}:")));
                                            if app
                                                .current_target()
                                                .is_none_or(|t| t.repository_id == rid)
                                                && app.surface
                                                    == ActiveMainSurface::RepositoryWorkbench
                                            {
                                                app.surface = ActiveMainSurface::WorkspaceMatrix;
                                            }
                                            app.sync_from_runtime(cx);
                                        }
                                        Err(err) => {
                                            push_app_toast(
                                                window,
                                                cx,
                                                "移出 Workspace 失败",
                                                err.to_string(),
                                                AppToastTone::Error,
                                            );
                                        }
                                    }
                                });
                            }),
                        ),
                )
        });
    }

    pub fn confirm_remove_repository(
        &mut self,
        repository_id: String,
        repo_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let wt = self
            .runtime_snap
            .workspace
            .worktrees
            .iter()
            .find(|w| w.repository_id == repository_id)
            .cloned();
        let wt_id = wt.as_ref().map(|w| w.id.clone()).unwrap_or_default();
        let wt_path = wt.map(|w| w.path);
        self.open_remove_repository_dialog(
            RepositoryTarget::new(repository_id, wt_id),
            repo_name,
            wt_path,
            window,
            cx,
        );
    }

    /// 1:1 对齐 `WorkspaceDeleteDialog` (`M6-12`)
    pub fn open_delete_workspace_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.runtime_snap.catalog.workspaces.len() <= 1 {
            return;
        }
        let ws_id = self.runtime_snap.workspace.id.clone();
        let ws_name = self.runtime_snap.workspace.name.clone();
        let entity = cx.entity().clone();

        window.open_dialog(cx, move |dialog, _, cx| {
            let p = GitNestPalette::from_cx(cx);
            let ent = entity.clone();
            let id = ws_id.clone();
            let wname = ws_name.clone();
            configure_container_dialog(dialog, 440.0)
                .title("删除 Workspace？")
                .centered()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(render_dialog_path_card(
                            "目标 Workspace",
                            Some(wname),
                            None,
                            p,
                        ))
                        .child(render_danger_warning_callout(
                            "将删除此 Workspace 的 GitNest 配置、快照缓存与操作历史，但不会删除磁盘目录、仓库或提交。应用必须至少保留一个 Workspace。",
                            p,
                        )),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            flat_bordered_button("del-ws-cancel", CONTROL_H_COMPACT, true, 1200.0, cx)
                                .label("取消")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            style_rect_button(
                                Button::new("del-ws-confirm")
                                    .custom(danger_strong_button_variant(cx)),
                                CONTROL_H_COMPACT,
                                true,
                                1200.0,
                            )
                            .icon(icon_warning())
                            .label("确认删除")
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                ent.update(cx, |app, cx| {
                                    let rt = Arc::clone(&app.runtime);
                                    let id_run = id.clone();
                                    app.workspace_busy_op = Some("switching");
                                    cx.spawn_in(window, async move |this, cx| {
                                        let res = cx
                                            .background_spawn(async move {
                                                rt.block_on(async { rt.delete_workspace(&id_run).await })
                                            })
                                            .await;
                                        let _ = this.update_in(cx, |app, window, cx| {
                                            app.workspace_busy_op = None;
                                            app.surface = ActiveMainSurface::WorkspaceMatrix;
                                            app.matrix_selected_keys.clear();
                                            app.sync_from_runtime(cx);
                                            app.sync_inspector_ws_name(window, cx);
                                            match res {
                                                Ok(Some(cleanup_warn)) => push_app_toast(
                                                    window,
                                                    cx,
                                                    "Workspace 已删除（含清理提示）",
                                                    cleanup_warn,
                                                    AppToastTone::Info,
                                                ),
                                                Ok(None) => {}
                                                Err(err) => push_app_toast(
                                                    window,
                                                    cx,
                                                    "删除 Workspace 失败",
                                                    err.to_string(),
                                                    AppToastTone::Error,
                                                ),
                                            }
                                        });
                                    })
                                    .detach();
                                });
                            }),
                        ),
                )
        });
    }

    pub fn confirm_delete_active_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_delete_workspace_dialog(window, cx);
    }

    pub fn move_group_order(&mut self, group_id: String, delta: isize, cx: &mut Context<Self>) {
        let _ = self.runtime.move_group(&group_id, delta);
        self.sync_from_runtime(cx);
    }

    pub fn toggle_group_collapsed(
        &mut self,
        group_id: String,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) {
        let _ = self.runtime.set_group_collapsed(&group_id, collapsed);
        self.sync_from_runtime(cx);
    }

    pub fn toggle_all_groups_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        let _ = self.runtime.set_all_groups_collapsed(collapsed);
        self.sync_from_runtime(cx);
    }

    pub fn pick_and_create_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rt = Arc::clone(&self.runtime);
        let data_root = self.runtime.storage().registry().root.clone();
        cx.spawn_in(window, async move |this, cx| {
            let picked = cx
                .background_spawn(async move {
                    take_mock_picked_directory(&data_root).or_else(|| {
                        rfd::FileDialog::new()
                            .set_title("选择 Workspace 根目录")
                            .pick_folder()
                    })
                })
                .await;
            if let Some(folder) = picked {
                let res = cx
                    .background_spawn(async move {
                        rt.block_on(async { rt.create_workspace_from_directory(folder).await })
                    })
                    .await;
                let _ = this.update_in(cx, |app, window, cx| {
                    app.surface = ActiveMainSurface::WorkspaceMatrix;
                    app.matrix_selected_keys.clear();
                    app.sync_from_runtime(cx);
                    app.sync_inspector_ws_name(window, cx);
                    if let Err(e) = res {
                        push_app_toast(
                            window,
                            cx,
                            "新建 Workspace 失败",
                            e.to_string(),
                            AppToastTone::Error,
                        );
                    }
                });
            }
        })
        .detach();
    }

    pub fn open_create_workspace_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_and_create_workspace(window, cx);
    }

    pub fn pick_and_add_directory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rt = Arc::clone(&self.runtime);
        let data_root = self.runtime.storage().registry().root.clone();
        cx.spawn_in(window, async move |this, cx| {
            let picked = cx
                .background_spawn(async move {
                    take_mock_picked_directory(&data_root).or_else(|| {
                        rfd::FileDialog::new()
                            .set_title("选择要添加到当前 Workspace 的目录")
                            .pick_folder()
                    })
                })
                .await;
            if let Some(folder) = picked {
                let res = cx
                    .background_spawn(async move {
                        rt.block_on(async { rt.add_directory_to_workspace(folder).await })
                    })
                    .await;
                let _ = this.update_in(cx, |app, window, cx| {
                    app.sync_from_runtime(cx);
                    if let Err(e) = res {
                        push_app_toast(
                            window,
                            cx,
                            "添加目录失败",
                            e.to_string(),
                            AppToastTone::Error,
                        );
                    }
                });
            }
        })
        .detach();
    }

    pub fn add_dropped_directories(
        &mut self,
        dirs: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if dirs.is_empty() {
            return;
        }
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let mut total = 0usize;
                        for d in dirs {
                            total += rt.add_directory_to_workspace(d).await?;
                        }
                        Ok::<_, gitnest_core::GitNestError>(total)
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.sync_from_runtime(cx);
                if let Err(e) = res {
                    push_app_toast(
                        window,
                        cx,
                        "添加目录失败",
                        e.to_string(),
                        AppToastTone::Error,
                    );
                }
            });
        })
        .detach();
    }

    pub fn rescan_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.rescan_current_workspace().await })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.workspace_restored = true;
                app.sync_from_runtime(cx);
                if let Err(e) = res {
                    push_app_toast(
                        window,
                        cx,
                        "重新扫描失败",
                        e.to_string(),
                        AppToastTone::Error,
                    );
                }
            });
        })
        .detach();
    }

    pub fn switch_workspace(
        &mut self,
        workspace_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        app_mark_switching(self, cx);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.switch_workspace(&workspace_id).await })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.workspace_busy_op = None;
                app.surface = ActiveMainSurface::WorkspaceMatrix;
                app.matrix_selected_keys.clear();
                app.sync_from_runtime(cx);
                app.sync_inspector_ws_name(window, cx);
                if let Err(e) = res {
                    push_app_toast(
                        window,
                        cx,
                        "切换 Workspace 失败",
                        e.to_string(),
                        AppToastTone::Error,
                    );
                }
            });
        })
        .detach();
    }
}

fn app_mark_switching(app: &mut GitNestApp, cx: &mut Context<GitNestApp>) {
    app.workspace_busy_op = Some("switching");
    cx.notify();
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitnest_core::WorkspaceRepository;

    #[::core::prelude::v1::test]
    fn sidebar_status_dots_labels_and_filters_match_legacy() {
        assert_eq!(
            sidebar_snapshot_tone_and_status(None),
            (SidebarRepoTone::Idle, Some("—".into()))
        );

        let clean: RepositoryStatusSnapshot = serde_json::from_value(serde_json::json!({
            "repositoryId": "r1",
            "worktreeId": "w1",
            "head": "abc",
            "ahead": 0,
            "behind": 0,
            "staged": 0,
            "unstaged": 0,
            "untracked": 0,
            "conflicted": 0,
            "refreshedAt": "2026-12-25T00:00:00Z"
        }))
        .expect("valid snapshot");
        assert_eq!(
            sidebar_snapshot_tone_and_status(Some(&clean)),
            (SidebarRepoTone::Clean, None)
        );

        let mut dirty = clean.clone();
        dirty.unstaged = 3;
        assert_eq!(
            sidebar_snapshot_tone_and_status(Some(&dirty)),
            (SidebarRepoTone::Warning, Some("M 3".into()))
        );

        let mut conflicted = clean.clone();
        conflicted.conflicted = 2;
        assert_eq!(
            sidebar_snapshot_tone_and_status(Some(&conflicted)),
            (SidebarRepoTone::Danger, Some("2 冲突".into()))
        );

        let mut behind = clean.clone();
        behind.behind = 4;
        assert_eq!(
            sidebar_snapshot_tone_and_status(Some(&behind)),
            (SidebarRepoTone::Behind, Some("↓ 4".into()))
        );

        let mut ahead = clean.clone();
        ahead.ahead = 1;
        assert_eq!(
            sidebar_snapshot_tone_and_status(Some(&ahead)),
            (SidebarRepoTone::Ahead, Some("↑ 1".into()))
        );

        let mut ws = Workspace::empty("ws1", "Test");
        ws.canonical_path = Some("e:/ws".into());
        ws.repositories.push(WorkspaceRepository {
            id: "r1".into(),
            name: "alpha".into(),
            common_dir: "e:/ws/alpha/.git".into(),
            canonical_common_dir: "e:/ws/alpha/.git".into(),
            primary_worktree_id: Some("w1".into()),
            worktree_ids: vec!["w1".into()],
        });
        let wt1 = WorkspaceWorktree {
            id: "w1".into(),
            repository_id: "r1".into(),
            name: "alpha".into(),
            path: "E:/ws/alpha".into(),
            canonical_path: "e:/ws/alpha".into(),
            git_dir: None,
            head: "abc".into(),
            branch: Some("main".into()),
            is_primary: true,
            is_bare: false,
            is_detached: false,
            is_locked: false,
            lock_reason: None,
            is_prunable: false,
            prune_reason: None,
        };
        assert!(!is_workspace_root_repository(&ws, &wt1));
        let mut root_wt = wt1.clone();
        root_wt.canonical_path = "e:/ws".into();
        assert!(is_workspace_root_repository(&ws, &root_wt));
    }
}
