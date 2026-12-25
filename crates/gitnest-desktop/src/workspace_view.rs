use crate::app::GitNestApp;
use crate::icons::{
    icon_branch, icon_commit, icon_history, icon_lock, icon_refresh, icon_repository,
    icon_terminal, icon_worktree,
};
use crate::sidebar::{count_facets, matches_sidebar_filter};
use crate::theme::GitNestPalette;
use crate::ui_primitives::{
    CONTROL_H_COMPACT, CONTROL_H_REGULAR, TABLE_HEADER_HEIGHT, flat_bordered_button, flat_card,
    flat_ghost_button, flat_icon_button, metric_card, no_results_state_block, skeleton_list_rows,
    style_rect_button, table_action_cell, table_data_cell, table_header_cell, viewport_width_px,
    win_display_path,
};
use gitnest_core::{
    ExternalToolKind, GitNestCommand, RepositoryTarget, WorkspaceFacetFilter,
    WorkspaceTabPreference,
};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem},
    scroll::ScrollableElement as _,
    tag::Tag,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;

#[derive(Debug, Clone)]
struct MatrixRowData {
    target: RepositoryTarget,
    repo_name: String,
    worktree_name: String,
    worktree_path: String,
    is_primary: bool,
    is_locked: bool,
    branch: String,
    upstream: Option<String>,
    ahead: u32,
    behind: u32,
    staged: u32,
    unstaged: u32,
    untracked: u32,
    conflicted: u32,
    workflow_active: Option<String>,
    recent_subject: String,
    recent_author: String,
}

impl GitNestApp {
    /// 按 `self.workspace_tab` 渲染原版 `WorkspaceOverviewPage.tsx` 与 `WorkspaceCollectionPage.tsx`
    pub fn render_workspace_matrix_view(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if self.runtime_snap.workspace.worktrees.is_empty() {
            return self.render_empty_workspace_guide(cx).into_any_element();
        }
        let two_col = viewport_width_px(window) >= 820.0;
        match self.workspace_tab {
            WorkspaceTabPreference::Overview => self
                .render_workspace_overview_tab(two_col, cx)
                .into_any_element(),
            WorkspaceTabPreference::Repositories => {
                self.render_workspace_repositories_tab(cx).into_any_element()
            }
            WorkspaceTabPreference::Activity => {
                self.render_workspace_activity_tab(cx).into_any_element()
            }
            WorkspaceTabPreference::Worktrees => {
                self.render_workspace_worktrees_tab(cx).into_any_element()
            }
        }
    }

    fn render_workspace_repositories_tab(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let snap = &self.runtime_snap;
        let all_targets = snap.workspace.targets();
        let mut wt_counts: HashMap<String, usize> = HashMap::new();
        for repo in &snap.workspace.repositories {
            wt_counts.insert(repo.id.clone(), repo.worktree_ids.len());
        }
        let (total_n, dirty_n, sync_n, conflict_n, multi_wt_n) =
            count_facets(&all_targets, &wt_counts, &snap.snapshots);

        let query = self
            .sidebar_search_input
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let rows = self.collect_filtered_matrix_rows(&wt_counts, &query);
        let selected_count = self.matrix_selected_keys.len();

        div()
            .id("workspace-matrix-scroll")
            .flex()
            .flex_col()
            .size_full()
            .p_4()
            .gap_3()
            .overflow_y_scrollbar()
            .child(self.render_matrix_heading(cx))
            .child(self.render_kpi_filter_strip(
                total_n,
                dirty_n,
                sync_n,
                conflict_n,
                multi_wt_n,
                cx,
            ))
            .child(self.render_batch_action_toolbar(&rows, selected_count, cx))
            .child(self.render_matrix_table(rows, cx))
    }

    /// 对齐原版 `WorkspaceOverviewPage.tsx`：4 指标卡 + 桌面端左右双栏（左「仓库状态」4 列表 + 右「最近提交」与「分支分布」）
    fn render_workspace_overview_tab(
        &self,
        two_col: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let snap = &self.runtime_snap;
        let ws = &snap.workspace;
        let root_desc = ws
            .path
            .as_deref()
            .map(win_display_path)
            .or_else(|| ws.additional_roots.first().map(|r| win_display_path(&r.path)))
            .unwrap_or_else(|| "尚未设置".into());

        let mut wt_counts: HashMap<String, usize> = HashMap::new();
        for repo in &ws.repositories {
            wt_counts.insert(repo.id.clone(), repo.worktree_ids.len());
        }
        let rows = self.collect_filtered_matrix_rows(&wt_counts, "");

        let mut branch_counts: HashMap<String, usize> = HashMap::new();
        let mut seen_repos: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut recent_items: Vec<(RepositoryTarget, String, String, String, String, String)> =
            Vec::new();
        for t in ws.targets() {
            if let Some(s) = snap.snapshots.get(&t.key()) {
                let br = s.branch.clone().unwrap_or_else(|| "detached".into());
                *branch_counts.entry(br).or_insert(0) += 1;
                if seen_repos.insert(t.repository_id.clone())
                    && let Some(rc) = &s.recent_commit
                {
                    let repo_label = ws
                        .find_repository(&t.repository_id)
                        .map(|r| r.name.clone())
                        .or_else(|| ws.find_worktree(&t.worktree_id).map(|w| w.name.clone()))
                        .unwrap_or_else(|| "仓库".into());
                    recent_items.push((
                        t,
                        repo_label,
                        rc.short_hash.clone(),
                        rc.subject.clone(),
                        rc.author_name.clone(),
                        format_short_datetime(&rc.authored_at),
                    ));
                }
            }
        }
        recent_items.sort_by(|a, b| b.5.cmp(&a.5));
        recent_items.truncate(6);

        let mut branch_dist: Vec<(String, usize)> = branch_counts.into_iter().collect();
        branch_dist.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        branch_dist.truncate(6);
        let max_branch_n = branch_dist.first().map_or(1, |(_, n)| (*n).max(1));

        let repo_total = ws.repositories.len();
        let wt_total = ws.worktrees.len();
        let grp_total = ws.groups.len();
        let issue_total = ws.scan_issues.len();

        div()
            .id("ws-overview-scroll")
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
                            .text_2xl()
                            .font_semibold()
                            .text_color(p.text)
                            .child("Workspace 概览"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.muted)
                            .child("集中查看仓库变更、同步状态和后台操作；只有在你明确执行操作时，GitNest 才会修改仓库。"),
                    )
                    .child(
                        div()
                            .font_family("Cascadia Code")
                            .text_xs()
                            .text_color(p.muted)
                            .child(format!("根目录：{root_desc}")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .child(metric_card("仓库", repo_total, "当前已登记独立 Git 仓库", p.accent, p.accent_soft, icon_repository(), p))
                    .child(metric_card("Worktrees", wt_total, "主目录与关联工作树总数", p.blue, p.blue_soft, icon_worktree(), p))
                    .child(metric_card("分组", grp_total, "侧栏折叠分组数量", p.green, p.green_soft, icon_branch(), p))
                    .child(metric_card(
                        "扫描问题",
                        issue_total,
                        if issue_total == 0 { "目录结构扫描健康" } else { "存在需排查的目录项" },
                        if issue_total > 0 { p.yellow } else { p.green },
                        if issue_total > 0 { p.yellow_soft } else { p.green_soft },
                        IconName::TriangleAlert.into(),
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
                    .child(self.render_ws_overview_status_table(rows, p, cx))
                    .child(
                        div()
                            .when(two_col, |el| el.w(px(286.)).flex_shrink_0())
                            .when(!two_col, |el| el.w_full())
                            .child(self.render_ws_overview_right_column(
                                recent_items,
                                branch_dist,
                                max_branch_n,
                                p,
                                cx,
                            )),
                    ),
            )
    }

    fn render_ws_overview_status_table(
        &self,
        rows: Vec<MatrixRowData>,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let total = rows.len();
        let selected_target = self.current_target();
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .rounded(px(14.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border_soft)
            .overflow_hidden()
            .child(
                div()
                    .min_h(px(40.))
                    .px_4()
                    .border_b_1()
                    .border_color(p.border_soft)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().text_color(p.muted).child(icon_repository()))
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child("仓库状态"),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.muted)
                            .child(format!("{total}/{total} 已刷新")),
                    ),
            )
            .child(
                div()
                    .h(px(34.))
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
                    .child(div().flex_1().min_w(px(150.)).child("仓库"))
                    .child(div().w(px(108.)).flex_shrink_0().child("分支"))
                    .child(div().w(px(92.)).flex_shrink_0().child("工作区"))
                    .child(div().w(px(80.)).flex_shrink_0().child("远程同步")),
            )
            .children(rows.into_iter().take(40).enumerate().map(|(ix, row)| {
                let is_sel = selected_target.as_ref() == Some(&row.target);
                let target = row.target.clone();
                let changes = row.staged + row.unstaged + row.untracked;
                let (state_label, state_bg, state_fg) = if row.conflicted > 0 {
                    (format!("冲突 {}", row.conflicted), p.red_soft, p.red)
                } else if changes > 0 {
                    (format!("{changes} 变更"), p.yellow_soft, p.yellow)
                } else {
                    ("干净".into(), p.green_soft, p.green)
                };
                let sync_text = if row.ahead > 0 || row.behind > 0 {
                    format!("↑{} ↓{}", row.ahead, row.behind)
                } else if row.upstream.is_some() {
                    "已同步".into()
                } else {
                    "无上游".into()
                };
                div()
                    .id(("ws-ov-row", ix))
                    .relative()
                    .min_h(px(52.))
                    .px_4()
                    .py_2()
                    .when(ix > 0, |el| el.border_t_1().border_color(p.border_soft))
                    .bg(if is_sel {
                        p.accent_soft
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .when(!is_sel, |el| el.hover(|s| s.bg(p.surface_hover)))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_2()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.activate_repository_target(target.clone(), window, cx);
                    }))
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
                            .min_w(px(150.))
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .overflow_hidden()
                            .child(
                                div()
                                    .w(px(24.))
                                    .h(px(24.))
                                    .flex_shrink_0()
                                    .rounded(px(6.))
                                    .bg(state_bg)
                                    .text_color(state_fg)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon_repository().with_size(px(13.))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .truncate()
                                            .text_color(p.text)
                                            .child(row.worktree_name),
                                    )
                                    .child(
                                        div()
                                            .font_family("Cascadia Code")
                                            .text_xs()
                                            .truncate()
                                            .text_color(p.muted)
                                            .child(row.worktree_path),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .w(px(108.))
                            .flex_shrink_0()
                            .font_family("Cascadia Code")
                            .text_xs()
                            .truncate()
                            .text_color(p.text_soft)
                            .child(row.branch),
                    )
                    .child(
                        div()
                            .w(px(92.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .h(px(22.))
                                    .px_2()
                                    .rounded(px(999.))
                                    .bg(state_bg)
                                    .flex()
                                    .items_center()
                                    .text_xs()
                                    .font_medium()
                                    .whitespace_nowrap()
                                    .text_color(state_fg)
                                    .child(state_label),
                            ),
                    )
                    .child(
                        div()
                            .w(px(80.))
                            .flex_shrink_0()
                            .text_xs()
                            .whitespace_nowrap()
                            .text_color(p.muted)
                            .child(sync_text),
                    )
            }))
    }

    fn render_ws_overview_right_column(
        &self,
        recent_items: Vec<(RepositoryTarget, String, String, String, String, String)>,
        branch_dist: Vec<(String, usize)>,
        max_branch_n: usize,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let total_branch_entries: usize = branch_dist.iter().map(|(_, n)| *n).sum();
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .rounded(px(10.))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border_soft)
                    .overflow_hidden()
                    .child(
                        div()
                            .px_4()
                            .py_3()
                            .border_b_1()
                            .border_color(p.border_soft)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().text_color(p.accent).child(icon_commit().xsmall()))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(p.text)
                                            .child("各仓库最近提交"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child("每仓库采集 1 条"),
                            ),
                    )
                    .child(if recent_items.is_empty() {
                        div()
                            .p_4()
                            .text_xs()
                            .text_color(p.muted)
                            .child("暂无提交摘要")
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .children(recent_items.into_iter().enumerate().map(
                                |(ix, (t, repo_label, short_hash, subj, author, at))| {
                                    div()
                                        .id(("ws-ov-commit", ix))
                                        .px_4()
                                        .py_2p5()
                                        .when(ix > 0, |el| el.border_t_1().border_color(p.border_soft))
                                        .hover(|s| s.bg(p.surface_hover))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_3()
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.activate_repository_target(t.clone(), window, cx);
                                        }))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2p5()
                                                .flex_1()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .child(
                                                    div()
                                                        .w(px(22.))
                                                        .h(px(22.))
                                                        .rounded(px(999.))
                                                        .flex_shrink_0()
                                                        .bg(p.accent_soft)
                                                        .text_color(p.accent)
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .child(icon_commit().xsmall()),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap_0p5()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .overflow_hidden()
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_medium()
                                                                .truncate()
                                                                .text_color(p.text)
                                                                .child(format!("{repo_label} 的 HEAD 最近提交")),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .truncate()
                                                                .text_color(p.muted)
                                                                .child(format!("{short_hash} · {subj} ({author})")),
                                                        ),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_xs()
                                                .text_color(p.muted)
                                                .child(at),
                                        )
                                },
                            ))
                            .into_any_element()
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .rounded(px(10.))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border_soft)
                    .overflow_hidden()
                    .child(
                        div()
                            .px_4()
                            .py_3()
                            .border_b_1()
                            .border_color(p.border_soft)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().text_color(p.accent).child(icon_branch().xsmall()))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(p.text)
                                            .child("分支分布"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child(format!("{total_branch_entries} 个当前分支")),
                            ),
                    )
                    .child(
                        div()
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_2p5()
                            .when(branch_dist.is_empty(), |el| {
                                el.child(div().text_xs().text_color(p.muted).child("暂无分支数据"))
                            })
                            .children(branch_dist.into_iter().map(|(br, count)| {
                                let ratio = (count as f32 / max_branch_n as f32).clamp(0.08, 1.0);
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .text_xs()
                                            .child(div().truncate().text_color(p.text_soft).child(br))
                                            .child(div().text_color(p.muted).child(format!("{count}"))),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(6.))
                                            .rounded(px(999.))
                                            .bg(p.surface_2)
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .w(relative(ratio))
                                                    .h_full()
                                                    .rounded(px(999.))
                                                    .bg(p.accent),
                                            ),
                                    )
                            })),
                    ),
            )
    }

    fn render_workspace_activity_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let ws = &self.runtime_snap.workspace;
        let root_desc = ws
            .path
            .clone()
            .or_else(|| ws.additional_roots.first().map(|r| r.path.clone()))
            .unwrap_or_else(|| "尚未设置".into());
        // 与原版「活动 N」徽章一致：按独立仓库去重汇总 HEAD 最近提交
        let mut seen_repos: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut items = Vec::new();
        for t in ws.targets() {
            if !seen_repos.insert(t.repository_id.clone()) {
                continue;
            }
            let repo_name = ws
                .find_repository(&t.repository_id)
                .map(|r| r.name.clone())
                .or_else(|| ws.find_worktree(&t.worktree_id).map(|w| w.name.clone()))
                .unwrap_or_else(|| "仓库".into());
            let snap = self.runtime_snap.snapshots.get(&t.key());
            items.push((t, repo_name, snap.cloned()));
        }
        let repo_total = ws.repositories.len();
        let wt_total = ws.worktrees.len();
        let grp_total = ws.groups.len();
        let issue_total = ws.scan_issues.len();

        div()
            .id("ws-activity-scroll")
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
                            .text_2xl()
                            .font_semibold()
                            .text_color(p.text)
                            .child("Workspace 活动"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.muted)
                            .child("按本次只读快照汇总各仓库当前 HEAD、分支与远程同步状态。"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_family("Cascadia Code")
                            .text_color(p.text_soft)
                            .child(format!("根目录：{}", win_display_path(&root_desc))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .child(metric_card("仓库", format!("{repo_total}"), "Workspace 已发现仓库", p.accent, p.accent_soft, icon_repository(), p))
                    .child(metric_card("Worktrees", format!("{wt_total}"), "Git 已登记工作目录", p.purple, p.purple_soft, icon_worktree(), p))
                    .child(metric_card("分组", format!("{grp_total}"), "侧栏仓库分组", p.green, p.green_soft, icon_branch(), p))
                    .child(metric_card(
                        "扫描问题",
                        format!("{issue_total}"),
                        if issue_total == 0 { "目录结构扫描健康" } else { "存在需排查的目录项" },
                        if issue_total > 0 { p.yellow } else { p.green },
                        if issue_total > 0 { p.yellow_soft } else { p.green_soft },
                        IconName::TriangleAlert.into(),
                        p,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .rounded(px(14.))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border_soft)
                    .overflow_hidden()
                    .child(
                        div()
                            .px_4()
                            .py_3()
                            .border_b_1()
                            .border_color(p.border_soft)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().text_color(p.accent).child(icon_history().small()))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(p.text)
                                            .child("最近 HEAD 提交"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child(format!("{} 条", items.len())),
                            ),
                    )
                    .children(items.into_iter().enumerate().map(|(ix, (t, name, snap))| {
                        let branch = snap
                            .as_ref()
                            .and_then(|s| s.branch.clone())
                            .unwrap_or_else(|| "detached".into());
                        let (commit_line, ts) = snap
                            .as_ref()
                            .and_then(|s| s.recent_commit.as_ref())
                            .map(|c| {
                                (
                                    format!("{} · {} ({})", c.short_hash, c.subject, c.author_name),
                                    format_short_datetime(&c.authored_at),
                                )
                            })
                            .unwrap_or_else(|| ("尚无提交摘要".into(), String::new()));
                        let sync_line = snap
                            .as_ref()
                            .filter(|s| s.upstream.is_some())
                            .map(|s| format!("↑{} ↓{}", s.ahead, s.behind))
                            .unwrap_or_else(|| "无上游".into());
                        div()
                            .id(("ws-act-row", ix))
                            .px_4()
                            .py_3()
                            .when(ix > 0, |el| el.border_t_1().border_color(p.border_soft))
                            .hover(|s| s.bg(p.surface_hover))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.activate_repository_target(t.clone(), window, cx);
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .w(px(26.))
                                            .h(px(26.))
                                            .rounded(px(999.))
                                            .flex_shrink_0()
                                            .bg(p.accent_soft)
                                            .text_color(p.accent)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(icon_commit().xsmall()),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_medium()
                                                    .truncate()
                                                    .text_color(p.text)
                                                    .child(format!("{name} 的 HEAD 最近提交")),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .truncate()
                                                    .text_color(p.muted)
                                                    .child(format!("{branch} · {sync_line} · {commit_line}")),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child(ts),
                            )
                    })),
            )
    }

    fn render_workspace_worktrees_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let ws = &self.runtime_snap.workspace;
        let root_desc = ws
            .path
            .clone()
            .or_else(|| ws.additional_roots.first().map(|r| r.path.clone()))
            .unwrap_or_else(|| "尚未设置".into());
        let worktrees = ws.worktrees.clone();
        let repo_ids: Vec<String> = ws.repositories.iter().map(|r| r.id.clone()).collect();
        let prunable_n = worktrees.iter().filter(|w| w.is_prunable).count();
        let repo_total = ws.repositories.len();
        let wt_total = worktrees.len();
        let grp_total = ws.groups.len();
        let issue_total = ws.scan_issues.len();

        div()
            .id("ws-worktrees-scroll")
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
                    .flex_wrap()
                    .items_start()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .text_2xl()
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child("跨仓 Worktrees"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child(format!(
                                        "聚合仓库实际登记 {wt_total} 个 Worktree；其中 {prunable_n} 个记录指向不存在的目录。"
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_family("Cascadia Code")
                                    .text_color(p.text_soft)
                                    .child(format!("根目录：{}", win_display_path(&root_desc))),
                            ),
                    )
                    .child(
                        flat_bordered_button("ws-wt-prune-all", CONTROL_H_COMPACT, true, 1200.0, cx)
                            .disabled(repo_ids.is_empty())
                            .tooltip(if repo_ids.is_empty() {
                                "当前 Workspace 暂无可用仓库"
                            } else {
                                "清理所有已失效的关联 Worktree 登记"
                            })
                            .icon(icon_worktree().small())
                            .label("Prune 失效工作树")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.request_command_with_preflight(
                                    GitNestCommand::BatchPruneWorktrees {
                                        repository_ids: repo_ids.clone(),
                                    },
                                    window,
                                    cx,
                                );
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .child(metric_card("仓库", format!("{repo_total}"), "Workspace 已发现仓库", p.accent, p.accent_soft, icon_repository(), p))
                    .child(metric_card("Worktrees", format!("{wt_total}"), "Git 已登记工作目录", p.purple, p.purple_soft, icon_worktree(), p))
                    .child(metric_card("分组", format!("{grp_total}"), "侧栏仓库分组", p.green, p.green_soft, icon_branch(), p))
                    .child(metric_card(
                        "扫描问题",
                        format!("{issue_total}"),
                        if issue_total == 0 { "目录结构扫描健康" } else { "存在需排查的目录项" },
                        if issue_total > 0 { p.yellow } else { p.green },
                        if issue_total > 0 { p.yellow_soft } else { p.green_soft },
                        IconName::TriangleAlert.into(),
                        p,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .w_full()
                    .children(worktrees.into_iter().enumerate().map(|(ix, wt)| {
                        let target = RepositoryTarget::new(&wt.repository_id, &wt.id);
                        let repo_name = ws
                            .find_repository(&wt.repository_id)
                            .map_or_else(|| wt.name.clone(), |r| r.name.clone());
                        let branch = wt.branch.clone().unwrap_or_else(|| "detached".into());
                        let snap = self.runtime_snap.snapshots.get(&target.key());
                        let dirty = snap.map_or(0, |s| s.total_changes());
                        let head_short = snap
                            .and_then(|s| s.recent_commit.as_ref())
                            .map(|c| c.short_hash.clone())
                            .unwrap_or_else(|| wt.head.chars().take(7).collect());
                        let exists_label = if wt.is_prunable { "目录缺失" } else { "目录存在" };
                        div()
                            .id(("ws-wt-item", ix))
                            .w(px(330.))
                            .flex_grow(1.0)
                            .p_3p5()
                            .rounded(px(10.))
                            .bg(p.surface)
                            .border_1()
                            .border_color(if wt.is_primary { p.accent.opacity(0.45) } else { p.border_soft })
                            .flex()
                            .flex_col()
                            .gap_2p5()
                            .child(
                                div()
                                    .flex()
                                    .items_start()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .min_w_0()
                                            .flex_1()
                                            .child(
                                                div()
                                                    .w(px(28.))
                                                    .h(px(28.))
                                                    .rounded(px(7.))
                                                    .flex_shrink_0()
                                                    .bg(if wt.is_primary { p.accent_soft } else { p.blue_soft })
                                                    .text_color(if wt.is_primary { p.accent } else { p.blue })
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(icon_worktree().xsmall()),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .min_w_0()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_semibold()
                                                            .truncate()
                                                            .text_color(p.text)
                                                            .child(branch),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(p.muted)
                                                            .child(format!("○ {head_short}")),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .flex_shrink_0()
                                            .when(wt.is_primary, |el| el.child(Tag::success().small().child("主工作目录")))
                                            .when(!wt.is_primary && !wt.is_prunable, |el| el.child(Tag::secondary().small().child("已登记")))
                                            .when(wt.is_locked, |el| el.child(Tag::warning().small().child("已锁定")))
                                            .when(wt.is_prunable, |el| el.child(Tag::danger().small().child("可清理"))),
                                    ),
                            )
                            .child(
                                div()
                                    .px_2p5()
                                    .py_1p5()
                                    .rounded(px(6.))
                                    .bg(p.canvas)
                                    .border_1()
                                    .border_color(p.border_soft)
                                    .text_xs()
                                    .font_family("Cascadia Code")
                                    .truncate()
                                    .text_color(p.text_soft)
                                    .child(win_display_path(&wt.path)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .min_w_0()
                                            .text_xs()
                                            .child(div().truncate().text_color(p.text_soft).child(repo_name))
                                            .child(div().flex_shrink_0().text_color(if wt.is_prunable { p.red } else { p.muted }).child(exists_label))
                                            .when(dirty > 0, |el| {
                                                el.child(div().flex_shrink_0().text_color(p.green).child(format!("{dirty} 项变更")))
                                            }),
                                    )
                                    .child(
                                        flat_bordered_button(
                                            ("ws-wt-open", ix),
                                            CONTROL_H_COMPACT,
                                            true,
                                            1200.0,
                                            cx,
                                        )
                                        .label("打开")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.activate_repository_target(target.clone(), window, cx);
                                        })),
                                    ),
                            )
                    })),
            )
    }

    fn render_empty_workspace_guide(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .items_center()
            .justify_center()
            .p_8()
            .gap_4()
            .child(
                flat_card(GitNestPalette::from_cx(cx))
                    .flex()
                    .flex_col()
                    .items_center()
                    .max_w(px(480.))
                    .p_6()
                    .gap_3()
                    .child(
                        div()
                            .text_lg()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child("欢迎使用 GitNest 原生多仓库工作台"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_center()
                            .text_color(cx.theme().muted_foreground)
                            .child("直接将包含多个项目的父文件夹拖入当前窗口，或点击下方按钮选择目录，GitNest 将自动递归发现全部 Git 仓库与关联 Worktree。"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .pt_2()
                            .child(
                                style_rect_button(
                                    Button::new("empty-add-dir").primary(),
                                    CONTROL_H_REGULAR,
                                    false,
                                    1200.0,
                                )
                                .icon(IconName::FolderOpen)
                                .label("添加项目或聚合目录")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.pick_and_add_directory(window, cx);
                                })),
                            )
                            .child(
                                flat_bordered_button(
                                    "empty-clone-repo",
                                    CONTROL_H_REGULAR,
                                    false,
                                    1200.0,
                                    cx,
                                )
                                .icon(IconName::Plus)
                                .label("克隆 / 初始化新仓库")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_clone_or_init_dialog(window, cx);
                                })),
                            ),
                    ),
            )
    }

    fn render_matrix_heading(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let ws = &self.runtime_snap.workspace;
        let root_desc = ws
            .path
            .as_deref()
            .map(win_display_path)
            .unwrap_or_else(|| "未绑定主根目录".into());
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .w_full()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .text_2xl()
                            .font_semibold()
                            .text_color(p.text)
                            .child("仓库管理"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.muted)
                            .child(format!(
                                "统一查看实际仓库路径、当前分支、工作区状态与本地远程跟踪引用差异 · 根目录：{root_desc}"
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        flat_bordered_button("matrix-add-dir", CONTROL_H_COMPACT, true, 1200.0, cx)
                            .icon(IconName::FolderOpen)
                            .label("添加目录")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.pick_and_add_directory(window, cx);
                            })),
                    )
                    .child(
                        flat_bordered_button("matrix-clone", CONTROL_H_COMPACT, true, 1200.0, cx)
                            .icon(IconName::Plus)
                            .label("克隆 / 初始化")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_clone_or_init_dialog(window, cx);
                            })),
                    )
                    .child(
                        flat_ghost_button("matrix-rescan", CONTROL_H_COMPACT, true, 1200.0, cx)
                            .icon(icon_refresh())
                            .label("重扫目录")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.rescan_workspace(window, cx);
                            })),
                    ),
            )
    }

    fn render_kpi_filter_strip(
        &self,
        total_n: usize,
        dirty_n: usize,
        sync_n: usize,
        conflict_n: usize,
        multi_wt_n: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let cards = [
            (
                "kpi-all",
                WorkspaceFacetFilter::All,
                "全部工作目录",
                total_n,
                "所有已追踪仓库与 Worktree",
            ),
            (
                "kpi-dirty",
                WorkspaceFacetFilter::Dirty,
                "存在本地变更",
                dirty_n,
                "含已暂存、未暂存或未跟踪文件",
            ),
            (
                "kpi-sync",
                WorkspaceFacetFilter::NeedsSync,
                "远程待同步 (↑↓)",
                sync_n,
                "与上游分支存在领先或落后提交",
            ),
            (
                "kpi-conflict",
                WorkspaceFacetFilter::Conflicted,
                "合并/变基冲突",
                conflict_n,
                "需立即处置的冲突阻断项",
            ),
            (
                "kpi-multiwt",
                WorkspaceFacetFilter::LinkedWorktrees,
                "多工作树并行",
                multi_wt_n,
                "挂载了 Linked Worktree 的目标",
            ),
        ];

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2p5()
            .w_full()
            .children(cards.into_iter().map(|(id, facet, title, count, subtitle)| {
                let active = self.facet_filter == facet;
                div()
                    .id(id)
                    .flex_1()
                    .min_w(px(140.))
                    .flex()
                    .flex_col()
                    .p_3()
                    .gap_1()
                    .rounded_md()
                    .border_1()
                    .cursor_pointer()
                    .border_color(if active {
                        cx.theme().primary
                    } else {
                        cx.theme().border
                    })
                    .bg(if active {
                        cx.theme().accent
                    } else {
                        cx.theme().sidebar
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.facet_filter = facet;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(title),
                            )
                            .when(active, |el| {
                                el.child(Tag::primary().small().child("当前筛选"))
                            }),
                    )
                    .child(
                        div()
                            .text_xl()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child(format!("{count}")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(subtitle),
                    )
            }))
    }

    fn render_batch_action_toolbar(
        &self,
        visible_rows: &[MatrixRowData],
        selected_count: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let effective_targets: Vec<RepositoryTarget> = if selected_count > 0 {
            visible_rows
                .iter()
                .filter(|r| self.matrix_selected_keys.contains(&r.target.key()))
                .map(|r| r.target.clone())
                .collect()
        } else {
            visible_rows.iter().map(|r| r.target.clone()).collect()
        };

        let visible_keys: Vec<String> = visible_rows.iter().map(|r| r.target.key()).collect();
        let sync_keys: Vec<String> = visible_rows
            .iter()
            .filter(|r| r.ahead > 0 || r.behind > 0)
            .map(|r| r.target.key())
            .collect();
        let has_targets = !effective_targets.is_empty();
        let scope_hint = if selected_count > 0 {
            format!("已勾选 {selected_count} 项")
        } else {
            format!("作用范围: 当前列表全部 {} 项", effective_targets.len())
        };

        let fetch_targets = effective_targets.clone();
        let pull_targets = effective_targets.clone();
        let push_targets = effective_targets
            .iter()
            .filter(|t| {
                self.runtime_snap
                    .snapshots
                    .get(&t.key())
                    .is_some_and(|s| s.ahead > 0 || s.upstream.is_none())
            })
            .cloned()
            .collect::<Vec<_>>();
        let repo_ids: Vec<String> = self
            .runtime_snap
            .workspace
            .repositories
            .iter()
            .map(|r| r.id.clone())
            .collect();
        let prune_on_fetch = self.runtime_snap.settings.git.prune_on_fetch;

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .w_full()
            .px_3()
            .py_2()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(Tag::secondary().small().child(scope_hint))
                    .child(
                        flat_ghost_button("batch-sel-all", CONTROL_H_COMPACT, true, 1200.0, cx)
                            .label("全选当前")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                for k in &visible_keys {
                                    this.matrix_selected_keys.insert(k.clone());
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        flat_ghost_button("batch-sel-sync", CONTROL_H_COMPACT, true, 1200.0, cx)
                            .label("勾选待同步项")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.matrix_selected_keys.clear();
                                for k in &sync_keys {
                                    this.matrix_selected_keys.insert(k.clone());
                                }
                                cx.notify();
                            })),
                    )
                    .when(selected_count > 0, |this| {
                        this.child(
                            flat_ghost_button(
                                "batch-sel-clear",
                                CONTROL_H_COMPACT,
                                true,
                                1200.0,
                                cx,
                            )
                            .label("取消勾选")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.matrix_selected_keys.clear();
                                cx.notify();
                            })),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .child(
                        flat_bordered_button(
                            "batch-exec-fetch",
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                            cx,
                        )
                        .icon(icon_refresh())
                        .label("批量 Fetch")
                        .disabled(!has_targets)
                        .tooltip(if has_targets {
                            "去重拉取当前作用域全部仓库"
                        } else {
                            "当前筛选或勾选范围内无可用仓库"
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.request_command_with_preflight(
                                GitNestCommand::BatchFetch {
                                    targets: fetch_targets.clone(),
                                    remote: None,
                                    prune: prune_on_fetch,
                                },
                                window,
                                cx,
                            );
                        })),
                    )
                    .child(
                        flat_bordered_button("batch-exec-pull", CONTROL_H_COMPACT, true, 1200.0, cx)
                            .icon(IconName::ArrowDown)
                            .label("批量快进 Pull")
                            .disabled(!has_targets)
                            .tooltip(if has_targets {
                                "快进拉取当前作用域全部仓库"
                            } else {
                                "当前筛选或勾选范围内无可用仓库"
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.request_command_with_preflight(
                                    GitNestCommand::BatchPullFfOnly {
                                        targets: pull_targets.clone(),
                                    },
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .child({
                        let can_push = !push_targets.is_empty();
                        style_rect_button(
                            Button::new("batch-exec-push").primary(),
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                        )
                        .icon(IconName::ArrowUp)
                        .label(format!("批量 Push ({})", push_targets.len()))
                        .disabled(!can_push)
                        .tooltip(if can_push {
                            "推送当前作用域内存在领先提交的仓库"
                        } else {
                            "当前作用域内没有领先远程的本地提交"
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.request_command_with_preflight(
                                GitNestCommand::BatchPush {
                                    targets: push_targets.clone(),
                                    remote: None,
                                    force_with_lease: false,
                                },
                                window,
                                cx,
                            );
                        }))
                    })
                    .child(
                        flat_ghost_button(
                            "batch-exec-prune-wt",
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                            cx,
                        )
                        .icon(icon_worktree())
                        .label("Prune 失效工作树")
                        .disabled(repo_ids.is_empty())
                        .tooltip(if repo_ids.is_empty() {
                            "当前作用域暂无可用仓库"
                        } else {
                            "清理失效关联 Worktree 登记"
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.request_command_with_preflight(
                                GitNestCommand::BatchPruneWorktrees {
                                    repository_ids: repo_ids.clone(),
                                },
                                window,
                                cx,
                            );
                        })),
                    ),
            )
    }

    fn render_matrix_table(
        &self,
        rows: Vec<MatrixRowData>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        if rows.is_empty() {
            return div()
                .rounded(px(8.))
                .border_1()
                .border_color(cx.theme().border)
                .child(no_results_state_block(
                    IconName::Search,
                    "未找到匹配的仓库",
                    "当前筛选条件或搜索关键字未匹配到任何仓库或 Worktree。",
                    flat_bordered_button(
                        "matrix-empty-clear-filter",
                        CONTROL_H_COMPACT,
                        true,
                        1200.0,
                        cx,
                    )
                    .label("清除筛选条件")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.facet_filter = WorkspaceFacetFilter::All;
                        this.sidebar_search_input
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        cx.notify();
                    }))
                    .into_any_element(),
                    p,
                ))
                .into_any_element();
        }
        // DESIGN.md 28 / 102：若所有行尚无快照则渲染整行纯骨架（无冗余“正在加载…”文案）
        if self.runtime_snap.snapshots.is_empty() && !rows.is_empty() {
            return div()
                .rounded(px(8.))
                .border_1()
                .border_color(cx.theme().border)
                .overflow_hidden()
                .child(skeleton_list_rows(rows.len().min(6), 56.0, p))
                .into_any_element();
        }

        let row_els: Vec<_> = rows
            .into_iter()
            .enumerate()
            .map(|(ix, row)| self.render_matrix_row(ix, row, cx))
            .collect();

        div()
            .id("matrix-table-xscroll")
            .w_full()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .overflow_x_scrollbar()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .min_w(px(900.))
                    .child(
                        // 表头：严格遵循 DESIGN.md 左对齐规则、36px 表头高度与窄屏横向滚动（禁止挤压成单字竖排）
                        div()
                            .h(px(TABLE_HEADER_HEIGHT))
                            .flex()
                            .items_center()
                            .w_full()
                            .px_3()
                            .bg(cx.theme().sidebar)
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .child(div().w(px(32.)).flex_shrink_0().child(""))
                            .child(table_header_cell("仓库 / Worktree 目标", p).w(px(210.)).flex_shrink_0())
                            .child(table_header_cell("当前分支与上游", p).w(px(140.)).flex_shrink_0())
                            .child(table_header_cell("本地变更与冲突", p).w(px(150.)).flex_shrink_0())
                            .child(table_header_cell("最近提交说明", p).flex_1().min_w(px(180.)))
                            .child(table_header_cell("快捷操作", p).w(px(200.)).flex_shrink_0()),
                    )
                    .children(row_els),
            )
            .into_any_element()
    }

    fn render_matrix_row(
        &self,
        ix: usize,
        row: MatrixRowData,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let row_key = row.target.key();
        let checked = self.matrix_selected_keys.contains(&row_key);
        let target_open = row.target.clone();
        let target_changes = row.target.clone();
        let target_sync = row.target.clone();
        let target_ctx = row.target.clone();
        let wt_dir_code = row.worktree_path.clone();
        let wt_dir_term = row.worktree_path.clone();
        let wt_dir_ctx = row.worktree_path.clone();
        let prune_on_fetch = self.runtime_snap.settings.git.prune_on_fetch;
        let preferred_editor = self.preferred_editor_kind();
        let entity = cx.entity().clone();

        div()
            .id(("matrix-row", ix))
            .min_h(px(56.))
            .flex()
            .items_center()
            .w_full()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(if checked {
                cx.theme().table_active
            } else if ix % 2 == 1 {
                cx.theme().list_even
            } else {
                cx.theme().background
            })
            .when(!checked, |el| el.hover(|s| s.bg(cx.theme().table_hover)))
            .context_menu(move |menu, _, _| {
                build_matrix_row_context_menu(
                    menu,
                    entity.clone(),
                    target_ctx.clone(),
                    wt_dir_ctx.clone(),
                    prune_on_fetch,
                    preferred_editor,
                )
            })
            .child(
                div().w(px(32.)).flex_shrink_0().child(
                    Checkbox::new(("chk-row", ix))
                        .checked(checked)
                        .on_change(cx.listener(move |this, val: &bool, _, cx| {
                            if *val {
                                this.matrix_selected_keys.insert(row_key.clone());
                            } else {
                                this.matrix_selected_keys.remove(&row_key);
                            }
                            cx.notify();
                        })),
                ),
            )
            .child(
                div()
                    .id(("matrix-open-cell", ix))
                    .w(px(210.))
                    .flex_shrink_0()
                    .pr_2()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .overflow_hidden()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.activate_repository_target(target_open.clone(), window, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .text_color(cx.theme().foreground)
                                    .child(row.repo_name.clone()),
                            )
                            .when(!row.is_primary, |el| {
                                el.child(
                                    Tag::info()
                                        .small()
                                        .outline()
                                        .child(format!("WT: {}", row.worktree_name)),
                                )
                            })
                            .when(row.is_locked, |el| el.child(icon_lock().xsmall())),
                    )
                    .child(
                        div()
                            .text_xs()
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(row.worktree_path.clone()),
                    ),
            )
            .child(
                table_data_cell()
                    .w(px(140.))
                    .flex_shrink_0()
                    .pr_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .font_medium()
                            .text_color(cx.theme().foreground)
                            .child(icon_branch().xsmall())
                            .child(row.branch.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .when(row.ahead > 0, |el| {
                                el.child(Tag::info().small().child(format!("↑{}", row.ahead)))
                            })
                            .when(row.behind > 0, |el| {
                                el.child(Tag::warning().small().child(format!("↓{}", row.behind)))
                            })
                            .when(row.ahead == 0 && row.behind == 0, |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(if row.upstream.is_some() {
                                            "已同步"
                                        } else {
                                            "仅本地分支"
                                        }),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .w(px(150.))
                    .flex_shrink_0()
                    .pr_2()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .when_some(row.workflow_active.clone(), |el, wf| {
                        el.child(Tag::danger().small().child(wf))
                    })
                    .when(row.conflicted > 0, |el| {
                        el.child(Tag::danger().small().child(format!("冲突 {}", row.conflicted)))
                    })
                    .when(row.staged > 0, |el| {
                        el.child(Tag::success().small().outline().child(format!("暂存 {}", row.staged)))
                    })
                    .when(row.unstaged > 0, |el| {
                        el.child(Tag::warning().small().outline().child(format!("修改 {}", row.unstaged)))
                    })
                    .when(row.untracked > 0, |el| {
                        el.child(Tag::secondary().small().outline().child(format!("新增 {}", row.untracked)))
                    })
                    .when(
                        row.conflicted == 0
                            && row.staged == 0
                            && row.unstaged == 0
                            && row.untracked == 0
                            && row.workflow_active.is_none(),
                        |el| {
                            el.child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("工作区干净"),
                            )
                        },
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(180.))
                    .pr_3()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .overflow_hidden()
                    .child(
                        div()
                            .text_xs()
                            .truncate()
                            .text_color(cx.theme().foreground)
                            .child(row.recent_subject),
                    )
                    .when(!row.recent_author.is_empty(), |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(row.recent_author),
                        )
                    }),
            )
            .child(
                table_action_cell()
                    .w(px(200.))
                    .flex_shrink_0()
                    .gap_1()
                    .child(
                        flat_bordered_button(("row-enter", ix), CONTROL_H_COMPACT, true, 1200.0, cx)
                            .label("工作台")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.activate_repository_target(
                                    target_changes.clone(),
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .child(render_row_quick_sync_button(
                        ix,
                        row.ahead,
                        row.behind,
                        prune_on_fetch,
                        target_sync,
                        cx,
                    ))
                    .child({
                        let ed = self.preferred_editor_kind();
                        flat_icon_button(("row-code", ix), CONTROL_H_COMPACT, false, cx)
                            .icon(IconName::ExternalLink)
                            .tooltip(format!("在 {} 中打开该目录", ed.label()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.launch_external_tool(ed, &wt_dir_code, window, cx);
                            }))
                    })
                    .child(
                        flat_icon_button(("row-term", ix), CONTROL_H_COMPACT, false, cx)
                            .icon(icon_terminal())
                            .tooltip("在终端打开该目录")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.launch_preferred_terminal(&wt_dir_term, window, cx);
                            })),
                    ),
            )
    }

    fn collect_filtered_matrix_rows(
        &self,
        wt_counts: &HashMap<String, usize>,
        query: &str,
    ) -> Vec<MatrixRowData> {
        let snap = &self.runtime_snap;
        let mut rows = Vec::new();
        for target in snap.workspace.targets() {
            let Some(wt) = snap.workspace.find_worktree(&target.worktree_id) else {
                continue;
            };
            let repo_wt_count = wt_counts.get(&wt.repository_id).copied().unwrap_or(1);
            let status = snap.snapshots.get(&target.key());
            if !matches_sidebar_filter(wt, repo_wt_count, status, query, self.facet_filter) {
                continue;
            }
            let repo_name = snap
                .workspace
                .find_repository(&wt.repository_id)
                .map_or_else(|| wt.name.clone(), |r| r.name.clone());

            let (
                branch,
                upstream,
                ahead,
                behind,
                staged,
                unstaged,
                untracked,
                conflicted,
                workflow_active,
                recent_subject,
                recent_author,
            ) = if let Some(s) = status {
                (
                    s.branch
                        .clone()
                        .or_else(|| wt.branch.clone())
                        .unwrap_or_else(|| {
                            if s.head.is_empty() {
                                "初始分支 (无提交)".into()
                            } else {
                                let short_h: String = s.head.chars().take(7).collect();
                                format!("DETACHED {short_h}")
                            }
                        }),
                    s.upstream.clone(),
                    s.ahead,
                    s.behind,
                    s.staged,
                    s.unstaged,
                    s.untracked,
                    s.conflicted,
                    s.workflow
                        .kind
                        .is_active()
                        .then(|| s.workflow.kind.label().to_string()),
                    s.recent_commit
                        .as_ref()
                        .map_or_else(|| "尚无提交记录".into(), |c| c.subject.clone()),
                    s.recent_commit
                        .as_ref()
                        .map_or_else(String::new, |c| format!("{} · {}", c.short_hash, c.author_name)),
                )
            } else {
                (
                    wt.branch.clone().unwrap_or_else(|| "读取中...".into()),
                    None,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    None,
                    "正在加载快照...".into(),
                    String::new(),
                )
            };

            rows.push(MatrixRowData {
                target,
                repo_name,
                worktree_name: wt.name.clone(),
                worktree_path: win_display_path(&wt.path),
                is_primary: wt.is_primary,
                is_locked: wt.is_locked,
                branch,
                upstream,
                ahead,
                behind,
                staged,
                unstaged,
                untracked,
                conflicted,
                workflow_active,
                recent_subject,
                recent_author,
            });
        }

        // 默认将有冲突、有变更、有同步差异的目标置顶，方便开发者一眼聚焦待办仓库
        rows.sort_by(|a, b| {
            let prio_a = (
                a.conflicted > 0,
                a.staged + a.unstaged + a.untracked > 0,
                a.ahead + a.behind > 0,
            );
            let prio_b = (
                b.conflicted > 0,
                b.staged + b.unstaged + b.untracked > 0,
                b.ahead + b.behind > 0,
            );
            prio_b
                .cmp(&prio_a)
                .then_with(|| a.repo_name.cmp(&b.repo_name))
                .then_with(|| b.is_primary.cmp(&a.is_primary))
        });
        rows
    }
}

fn render_row_quick_sync_button(
    ix: usize,
    ahead: u32,
    behind: u32,
    prune_on_fetch: bool,
    target: RepositoryTarget,
    cx: &mut Context<GitNestApp>,
) -> Button {
    if behind > 0 {
        flat_bordered_button(("row-pull", ix), CONTROL_H_COMPACT, true, 1200.0, cx)
            .icon(IconName::ArrowDown)
            .label(format!("↓{behind}"))
            .tooltip("快进拉取远程更新 (git pull --ff-only)")
            .on_click(cx.listener(move |this, _, window, cx| {
                this.request_command_with_preflight(
                    GitNestCommand::BatchPullFfOnly {
                        targets: vec![target.clone()],
                    },
                    window,
                    cx,
                );
            }))
    } else if ahead > 0 {
        flat_bordered_button(("row-push", ix), CONTROL_H_COMPACT, true, 1200.0, cx)
            .icon(IconName::ArrowUp)
            .label(format!("↑{ahead}"))
            .tooltip("推送本地领先提交到远程")
            .on_click(cx.listener(move |this, _, window, cx| {
                this.request_command_with_preflight(
                    GitNestCommand::BatchPush {
                        targets: vec![target.clone()],
                        remote: None,
                        force_with_lease: false,
                    },
                    window,
                    cx,
                );
            }))
    } else {
        flat_icon_button(("row-fetch", ix), CONTROL_H_COMPACT, false, cx)
            .icon(icon_refresh().xsmall())
            .tooltip("Fetch 更新该仓远程引用")
            .on_click(cx.listener(move |this, _, window, cx| {
                this.request_command_with_preflight(
                    GitNestCommand::BatchFetch {
                        targets: vec![target.clone()],
                        remote: None,
                        prune: prune_on_fetch,
                    },
                    window,
                    cx,
                );
            }))
    }
}

fn build_matrix_row_context_menu(
    menu: PopupMenu,
    entity: Entity<GitNestApp>,
    target: RepositoryTarget,
    wt_path: String,
    prune_on_fetch: bool,
    preferred_editor: ExternalToolKind,
) -> PopupMenu {
    let e_open = entity.clone();
    let e_fetch = entity.clone();
    let e_pull = entity.clone();
    let e_push = entity.clone();
    let e_wt = entity.clone();
    let e_code = entity.clone();
    let e_term = entity.clone();
    let e_exp = entity;

    let t_open = target.clone();
    let t_fetch = target.clone();
    let t_pull = target.clone();
    let t_push = target.clone();
    let repo_id_wt = target.repository_id;

    let p_code = wt_path.clone();
    let p_term = wt_path.clone();
    let p_exp = wt_path;

    menu.item(
        PopupMenuItem::new("进入代码工作台")
            .icon(IconName::LayoutDashboard)
            .on_click(move |_, window, cx| {
                e_open.update(cx, |app, cx| {
                    app.activate_repository_target(t_open.clone(), window, cx);
                });
            }),
    )
    .separator()
    .item(
        PopupMenuItem::new("Fetch 更新远程引用")
            .icon(icon_refresh())
            .on_click(move |_, window, cx| {
                e_fetch.update(cx, |app, cx| {
                    app.request_command_with_preflight(
                        GitNestCommand::BatchFetch {
                            targets: vec![t_fetch.clone()],
                            remote: None,
                            prune: prune_on_fetch,
                        },
                        window,
                        cx,
                    );
                });
            }),
    )
    .item(
        PopupMenuItem::new("Pull 快进更新 (--ff-only)")
            .icon(IconName::ArrowDown)
            .on_click(move |_, window, cx| {
                e_pull.update(cx, |app, cx| {
                    app.request_command_with_preflight(
                        GitNestCommand::BatchPullFfOnly {
                            targets: vec![t_pull.clone()],
                        },
                        window,
                        cx,
                    );
                });
            }),
    )
    .item(
        PopupMenuItem::new("Push 推送当前分支")
            .icon(IconName::ArrowUp)
            .on_click(move |_, window, cx| {
                e_push.update(cx, |app, cx| {
                    app.request_command_with_preflight(
                        GitNestCommand::BatchPush {
                            targets: vec![t_push.clone()],
                            remote: None,
                            force_with_lease: false,
                        },
                        window,
                        cx,
                    );
                });
            }),
    )
    .item(
        PopupMenuItem::new("新建关联 Worktree...")
            .icon(icon_worktree())
            .on_click(move |_, window, cx| {
                e_wt.update(cx, |app, cx| {
                    app.open_create_worktree_dialog(repo_id_wt.clone(), window, cx);
                });
            }),
    )
    .separator()
    .item(
        PopupMenuItem::new(format!("在 {} 中打开", preferred_editor.label()))
            .icon(IconName::ExternalLink)
            .on_click(move |_, window, cx| {
                e_code.update(cx, |app, cx| {
                    app.launch_external_tool(preferred_editor, &p_code, window, cx);
                });
            }),
    )
    .item(
        PopupMenuItem::new("在终端中打开")
            .icon(icon_terminal())
            .on_click(move |_, window, cx| {
                e_term.update(cx, |app, cx| {
                    app.launch_preferred_terminal(&p_term, window, cx);
                });
            }),
    )
    .item(
        PopupMenuItem::new("在资源管理器中显示")
            .icon(IconName::FolderOpen)
            .on_click(move |_, window, cx| {
                e_exp.update(cx, |app, cx| {
                    app.launch_external_tool(ExternalToolKind::Explorer, &p_exp, window, cx);
                });
            }),
    )
}

fn format_short_datetime(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 16
        && trimmed.as_bytes().get(4) == Some(&b'-')
        && trimmed.as_bytes().get(7) == Some(&b'-')
    {
        let date = trimmed[..10].replace('-', "/");
        let time = &trimmed[11..16];
        return format!("{date} {time}");
    }
    trimmed.to_string()
}
