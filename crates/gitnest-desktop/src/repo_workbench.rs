use crate::app::{ActiveMainSurface, GitNestApp, RepoWorkbenchTab};
use crate::icons::{
    icon_branch, icon_download, icon_file_code, icon_grid, icon_history,
    icon_panel_right, icon_refresh, icon_repository, icon_worktree,
};
use crate::menu_popover::{gitnest_menu_popover, menu_heading, menu_item, menu_separator, render_external_tool_badge};
use crate::theme::GitNestPalette;
use crate::ui_primitives::{
    CONTROL_H_COMPACT, CONTROL_H_REGULAR, RADIUS_MD, error_state_block, flat_bordered_button,
    flat_ghost_button, flat_ghost_variant, flat_icon_button, metric_card, style_rect_button,
    viewport_width_px, win_display_path,
};
use gitnest_core::{
    ExternalToolKind, GitNestCommand, RepositoryStatusSnapshot, RepositoryTarget,
    WorkspaceTabPreference,
};
use gpui_kit::component::{
    Disableable as _, Icon, IconName, Sizable as _, StyledExt as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    notification::NotificationType,
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;


/// 1:1 还原 `content-chrome.css` `.toolbar-button` + `overlays.css` `@media (max-width: 1240px)`：
/// 宽屏显示 `[14px 图标] [文本] [可选蓝色数字胶囊]` (`surface_2` + `border_soft`)；
/// `<= 1240px` 窄屏自动隐藏文本并退化为透明底仅图标按钮（保留蓝色同步计数胶囊与 Tooltip）。
#[allow(clippy::too_many_arguments)]
fn header_action_btn(
    id: &'static str,
    icon: Icon,
    label: &'static str,
    count_badge: Option<u32>,
    disabled: bool,
    tooltip: String,
    icon_only: bool,
    p: GitNestPalette,
    _cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(CONTROL_H_COMPACT))
        .when(icon_only && count_badge.is_none(), |el| el.w(px(CONTROL_H_COMPACT)).px_0())
        .when(icon_only && count_badge.is_some(), |el| el.px_1p5().gap_1())
        .when(!icon_only, |el| {
            el.px_3()
                .gap_2()
                .bg(p.surface_2)
                .border_1()
                .border_color(p.border_soft)
        })
        .rounded(px(RADIUS_MD))
        .flex()
        .items_center()
        .justify_center()
        .text_xs()
        .text_color(p.text_soft)
        .when(disabled, |el| el.opacity(0.48))
        .when(!disabled, |el| {
            el.cursor_pointer()
                .hover(|s| s.bg(p.surface_hover).text_color(p.text).border_color(p.border))
                .active(|s| s.bg(p.surface_3))
                .on_click(on_click)
        })
        .tooltip(move |win, cx| gpui_kit::component::tooltip::Tooltip::new(tooltip.clone()).build(win, cx))
        .child(icon)
        .when(!icon_only, |el| el.child(label))
        .when_some(count_badge, |el, cnt| {
            el.child(
                div()
                    .min_w(px(16.))
                    .h(px(16.))
                    .px_1()
                    .rounded(px(999.))
                    .bg(p.blue_soft)
                    .text_color(p.blue)
                    .font_semibold()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(format!("{cnt}")),
            )
        })
}

impl GitNestApp {
    /// 对齐原版 `RepositoryHeader.tsx` + `content-chrome.css`：统一 `58px` 顶部上下文头 (`surface`) + `38px` 二级 `context-tabs`
    pub fn render_context_header_and_tabs(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let vw = viewport_width_px(window);
        let is_repo = self.surface == ActiveMainSurface::RepositoryWorkbench;

        div()
            .id("context-header-shell")
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(p.surface)
            .child(self.render_context_header_bar(is_repo, vw, p, cx))
            .child(if is_repo {
                self.render_repository_context_tabs(p, cx).into_any_element()
            } else {
                self.render_workspace_context_tabs(p, cx).into_any_element()
            })
    }

    fn render_context_header_bar(
        &self,
        is_repo: bool,
        vw: f32,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ws = &self.runtime_snap.workspace;
        let target_opt = self.current_target();
        let snap_opt = target_opt
            .as_ref()
            .and_then(|t| self.runtime_snap.snapshots.get(&t.key()));

        let (title, subtitle, icon) = if is_repo {
            let wt = target_opt
                .as_ref()
                .and_then(|t| ws.find_worktree(&t.worktree_id));
            let repo_name = target_opt
                .as_ref()
                .and_then(|t| ws.find_repository(&t.repository_id))
                .map(|r| r.name.clone());
            let name = wt
                .map(|w| w.name.clone())
                .or(repo_name)
                .unwrap_or_else(|| "当前仓库".into());
            let path = wt
                .map(|w| win_display_path(&w.path))
                .unwrap_or_else(|| "工作目录不可用".into());
            (name, path, icon_repository())
        } else {
            let path = ws
                .path
                .as_deref()
                .map(win_display_path)
                .or_else(|| ws.additional_roots.first().map(|r| win_display_path(&r.path)))
                .unwrap_or_else(|| "尚未设置根目录".into());
            (ws.name.clone(), path, icon_grid())
        };

        div()
            .h(px(58.))
            .w_full()
            .px_4()
            .border_b_1()
            .border_color(p.border_soft)
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .flex_1()
                    .overflow_hidden()
                    .child(
                        div()
                            .w(px(CONTROL_H_REGULAR))
                            .h(px(CONTROL_H_REGULAR))
                            .flex_shrink_0()
                            .rounded(px(RADIUS_MD))
                            .bg(p.accent_soft)
                            .border_1()
                            .border_color(p.accent.opacity(0.24))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.accent)
                            .child(icon.with_size(px(18.))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .child(
                                div()
                                    .text_base()
                                    .font_semibold()
                                    .truncate()
                                    .text_color(p.text)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .overflow_hidden()
                                    .child(Icon::new(IconName::Folder).xsmall())
                                    .child(
                                        div()
                                            .font_family("Cascadia Code")
                                            .truncate()
                                            .child(subtitle),
                                    ),
                            ),
                    ),
            )
            .child(if is_repo {
                if let Some(target) = target_opt {
                    self.render_repo_header_controls(&target, snap_opt, vw, p, cx)
                        .into_any_element()
                } else {
                    self.render_inspector_toggle_btn(p, cx).into_any_element()
                }
            } else {
                self.render_ws_header_controls(vw, p, cx).into_any_element()
            })
    }

    /// 对齐原版 `OpenInControl.tsx` + `content-chrome.css`：左半键一键启动首选工具，右半键弹出 `Open in` 浮层菜单
    fn render_open_in_split_control(
        &self,
        id_prefix: &'static str,
        target_dir: Option<String>,
        scope_label: &'static str,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let preferred = self.preferred_editor_kind();
        let available_tools = self.discovered_tools.clone();
        let disabled = target_dir.is_none() || available_tools.is_empty();
        let dir_primary = target_dir.clone().unwrap_or_default();
        let dir_menu = target_dir.unwrap_or_default();
        let ent_open = cx.entity().clone();
        let primary_tip = if disabled {
            format!("当前暂无可用的{scope_label}目录")
        } else {
            format!("使用 {} 打开{scope_label}", preferred.label())
        };

        div()
            .flex()
            .items_center()
            .h(px(CONTROL_H_COMPACT))
            .flex_shrink_0()
            .rounded(px(RADIUS_MD))
            .bg(p.surface_2)
            .border_1()
            .border_color(p.border_soft)
            .overflow_hidden()
            .child(
                Button::new((id_prefix, 0usize))
                    .w(px(CONTROL_H_COMPACT))
                    .h(px(30.))
                    .p(px(0.))
                    .rounded(px(0.))
                    .custom(flat_ghost_variant(cx, p.text_soft))
                    .disabled(disabled)
                    .tooltip(primary_tip)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if !dir_primary.is_empty() {
                            this.launch_external_tool(preferred, &dir_primary, window, cx);
                        }
                    }))
                    .child(render_external_tool_badge(preferred)),
            )
            .child(div().w(px(1.)).h(px(18.)).bg(p.border_soft))
            .child(
                gitnest_menu_popover((id_prefix, 2usize), 228.0, Anchor::TopRight, p)
                    .trigger(
                        Button::new((id_prefix, 1usize))
                            .w(px(22.))
                            .h(px(30.))
                            .p(px(0.))
                            .rounded(px(0.))
                            .custom(flat_ghost_variant(cx, p.text_soft))
                            .disabled(disabled)
                            .icon(Icon::new(IconName::ChevronDown).xsmall())
                            .tooltip("选择另一个本地应用"),
                    )
                    .content(move |_, _, cx| {
                        let pop = cx.entity().downgrade();
                        let p = GitNestPalette::from_cx(cx);
                        let editors: Vec<_> = available_tools
                            .iter()
                            .filter(|t| !t.kind.is_terminal() && t.kind != ExternalToolKind::Explorer)
                            .collect();
                        let terms: Vec<_> = available_tools
                            .iter()
                            .filter(|t| t.kind.is_terminal())
                            .collect();
                        let explorers: Vec<_> = available_tools
                            .iter()
                            .filter(|t| t.kind == ExternalToolKind::Explorer)
                            .collect();

                        let mut box_el = div().flex().flex_col().gap_0p5().child(menu_heading("OPEN IN", p));
                        let mut row_ix = 0usize;
                        for (g_idx, group) in [&editors, &terms, &explorers].into_iter().enumerate() {
                            if group.is_empty() {
                                continue;
                            }
                            if g_idx > 0 && row_ix > 0 {
                                box_el = box_el.child(menu_separator(p));
                            }
                            for tool in group {
                                let kind = tool.kind;
                                let e = ent_open.clone();
                                let p_dir = dir_menu.clone();
                                let is_pref = kind == preferred;
                                let tr = is_pref.then(|| {
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(px(999.))
                                        .bg(p.accent_soft)
                                        .text_xs()
                                        .text_color(p.accent)
                                        .child("默认")
                                        .into_any_element()
                                });
                                box_el = box_el.child(menu_item(
                                    ("open-in-opt", row_ix),
                                    pop.clone(),
                                    Some(render_external_tool_badge(kind).into_any_element()),
                                    kind.label(),
                                    tr,
                                    false,
                                    false,
                                    false,
                                    p,
                                    move |window, cx| {
                                        e.update(cx, |app, cx| {
                                            app.launch_external_tool(kind, &p_dir, window, cx);
                                        });
                                    },
                                ));
                                row_ix += 1;
                            }
                        }
                        box_el
                    }),
            )
    }

    fn render_ws_header_controls(
        &self,
        vw: f32,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ws = &self.runtime_snap.workspace;
        let ws_dir = ws
            .path
            .clone()
            .or_else(|| ws.additional_roots.first().map(|r| r.path.clone()));
        let targets = ws.targets();
        let has_targets = !targets.is_empty();
        let repo_count = ws.repositories.len();
        let behind_repos = ws
            .repositories
            .iter()
            .filter(|r| {
                targets.iter().any(|t| {
                    t.repository_id == r.id
                        && self
                            .runtime_snap
                            .snapshots
                            .get(&t.key())
                            .is_some_and(|s| s.error.is_none() && s.behind > 0)
                })
            })
            .count() as u32;
        let prune = self.runtime_snap.settings.git.prune_on_fetch;
        let icon_only = vw <= 1240.0;
        let t_pull = targets.clone();
        let t_push = targets.clone();
        let t_fetch = targets;

        div()
            .flex()
            .items_center()
            .gap_3()
            .flex_shrink_0()
            .child(div().w(px(1.)).h(px(20.)).mx_1().bg(p.border))
            .child(self.render_open_in_split_control(
                "ctx-ws-open-in",
                ws_dir,
                "Workspace 根目录",
                p,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(header_action_btn(
                        "ctx-ws-refresh",
                        icon_refresh().small(),
                        "刷新",
                        None,
                        false,
                        "重扫 Workspace 并刷新仓库状态 (F5)".to_string(),
                        icon_only,
                        p,
                        cx,
                        cx.listener(|this, _, window, cx| {
                            this.trigger_manual_refresh(window, cx);
                        }),
                    ))
                    .child(header_action_btn(
                        "ctx-ws-pull",
                        Icon::new(IconName::ArrowDown).small(),
                        "Pull",
                        (behind_repos > 0).then_some(behind_repos),
                        !has_targets,
                        if has_targets {
                            format!("批量 Pull Workspace 中的全部 {repo_count} 个仓库")
                        } else {
                            "当前 Workspace 暂无可用仓库".to_string()
                        },
                        icon_only,
                        p,
                        cx,
                        cx.listener(move |this, _, window, cx| {
                            this.request_command_with_preflight(
                                GitNestCommand::BatchPullFfOnly {
                                    targets: t_pull.clone(),
                                },
                                window,
                                cx,
                            );
                        }),
                    ))
                    .child(header_action_btn(
                        "ctx-ws-push",
                        Icon::new(IconName::ArrowUp).small(),
                        "Push",
                        None,
                        !has_targets,
                        if has_targets {
                            format!("批量 Push Workspace 中的全部 {repo_count} 个仓库")
                        } else {
                            "当前 Workspace 暂无可用仓库".to_string()
                        },
                        icon_only,
                        p,
                        cx,
                        cx.listener(move |this, _, window, cx| {
                            this.request_command_with_preflight(
                                GitNestCommand::BatchPush {
                                    targets: t_push.clone(),
                                    remote: None,
                                    force_with_lease: false,
                                },
                                window,
                                cx,
                            );
                        }),
                    ))
                    .child(header_action_btn(
                        "ctx-ws-fetch",
                        icon_download().small(),
                        "Fetch",
                        None,
                        !has_targets,
                        if has_targets {
                            format!("Fetch Workspace 中的全部 {repo_count} 个仓库")
                        } else {
                            "当前 Workspace 暂无可用仓库".to_string()
                        },
                        icon_only,
                        p,
                        cx,
                        cx.listener(move |this, _, window, cx| {
                            this.request_command_with_preflight(
                                GitNestCommand::BatchFetch {
                                    targets: t_fetch.clone(),
                                    remote: None,
                                    prune,
                                },
                                window,
                                cx,
                            );
                        }),
                    ))
                    .child(self.render_inspector_toggle_btn(p, cx)),
            )
    }

    fn render_repo_header_controls(
        &self,
        target: &RepositoryTarget,
        snapshot: Option<&RepositoryStatusSnapshot>,
        vw: f32,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ws = &self.runtime_snap.workspace;
        let current_wt = ws.find_worktree(&target.worktree_id);
        let wt_path = current_wt.map(|w| w.path.clone());
        let branch_label = snapshot
            .and_then(|s| s.branch.clone())
            .or_else(|| current_wt.and_then(|w| w.branch.clone()))
            .unwrap_or_else(|| "detached".into());
        let ahead = snapshot.map_or(0, |s| s.ahead);
        let behind = snapshot.map_or(0, |s| s.behind);
        let prune = self.runtime_snap.settings.git.prune_on_fetch;
        let icon_only = vw <= 1240.0;
        let branch_max_w = if vw <= 1140.0 {
            104.0
        } else if vw <= 1240.0 {
            124.0
        } else if vw <= 1600.0 {
            160.0
        } else {
            190.0
        };

        let t_br = target.clone();
        let t_pull = target.clone();
        let t_push = target.clone();
        let t_fetch = target.clone();

        div()
            .flex()
            .items_center()
            .gap_3()
            .flex_shrink_0()
            .child(div().w(px(1.)).h(px(20.)).mx_0p5().bg(p.border))
            .child(
                div()
                    .id("ctx-branch-switcher")
                    .h(px(CONTROL_H_COMPACT))
                    .min_w(px(90.))
                    .max_w(px(branch_max_w))
                    .px_2()
                    .rounded(px(RADIUS_MD))
                    .bg(p.accent_soft)
                    .border_1()
                    .border_color(p.accent.opacity(0.24))
                    .hover(|s| s.bg(p.surface_hover))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_branch_switch_dialog(t_br.clone(), window, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .min_w_0()
                            .overflow_hidden()
                            .child(div().text_color(p.accent).child(icon_branch().xsmall()))
                            .child(
                                div()
                                    .font_family("Cascadia Code")
                                    .text_xs()
                                    .truncate()
                                    .text_color(p.text)
                                    .child(branch_label),
                            ),
                    )
                    .child(
                        div()
                            .text_color(p.muted)
                            .child(Icon::new(IconName::ChevronDown).xsmall()),
                    ),
            )
            .child(self.render_open_in_split_control(
                "ctx-repo-open-in",
                wt_path,
                "当前 Worktree",
                p,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(header_action_btn(
                        "ctx-repo-refresh",
                        icon_refresh().small(),
                        "刷新",
                        None,
                        false,
                        "重扫 Workspace 并刷新仓库状态 (F5)".to_string(),
                        icon_only,
                        p,
                        cx,
                        cx.listener(|this, _, window, cx| {
                            this.trigger_manual_refresh(window, cx);
                        }),
                    ))
                    .child(header_action_btn(
                        "ctx-repo-pull",
                        Icon::new(IconName::ArrowDown).small(),
                        "Pull",
                        (behind > 0).then_some(behind),
                        false,
                        "仅允许 fast-forward，不自动 Merge、Rebase 或 Stash".to_string(),
                        icon_only,
                        p,
                        cx,
                        cx.listener(move |this, _, window, cx| {
                            this.request_command_with_preflight(
                                GitNestCommand::BatchPullFfOnly {
                                    targets: vec![t_pull.clone()],
                                },
                                window,
                                cx,
                            );
                        }),
                    ))
                    .child(header_action_btn(
                        "ctx-repo-push",
                        Icon::new(IconName::ArrowUp).small(),
                        "Push",
                        (ahead > 0).then_some(ahead),
                        false,
                        "远程有更新时会先按 Git 设置执行 Pull，再继续 Push".to_string(),
                        icon_only,
                        p,
                        cx,
                        cx.listener(move |this, _, window, cx| {
                            this.request_command_with_preflight(
                                GitNestCommand::BatchPush {
                                    targets: vec![t_push.clone()],
                                    remote: None,
                                    force_with_lease: false,
                                },
                                window,
                                cx,
                            );
                        }),
                    ))
                    .child(header_action_btn(
                        "ctx-repo-fetch",
                        icon_download().small(),
                        "Fetch",
                        None,
                        false,
                        "获取远程引用；不会修改工作目录".to_string(),
                        icon_only,
                        p,
                        cx,
                        cx.listener(move |this, _, window, cx| {
                            this.request_command_with_preflight(
                                GitNestCommand::BatchFetch {
                                    targets: vec![t_fetch.clone()],
                                    remote: None,
                                    prune,
                                },
                                window,
                                cx,
                            );
                        }),
                    ))
                    .child(self.render_inspector_toggle_btn(p, cx)),
            )
    }

    fn render_inspector_toggle_btn(
        &self,
        _p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let open = self.inspector_open;
        flat_icon_button("ctx-toggle-inspector", CONTROL_H_COMPACT, open, cx)
            .icon(icon_panel_right())
            .tooltip(if open {
                "收起右侧详情面板"
            } else {
                "展开右侧详情面板"
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.toggle_inspector_open(cx);
            }))
    }

    fn render_workspace_context_tabs(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.workspace_tab;
        let repo_len = self.runtime_snap.workspace.repositories.len();
        let tabs = [
            (WorkspaceTabPreference::Overview, "概览", icon_grid(), None),
            (
                WorkspaceTabPreference::Repositories,
                "仓库",
                icon_repository(),
                Some(repo_len),
            ),
            (
                WorkspaceTabPreference::Activity,
                "活动",
                icon_history(),
                Some(repo_len),
            ),
            (
                WorkspaceTabPreference::Worktrees,
                "Worktrees",
                icon_worktree(),
                Some(self.runtime_snap.workspace.worktrees.len()),
            ),
        ];

        div()
            .h(px(36.))
            .w_full()
            .px_4()
            .border_b_1()
            .border_color(p.border)
            .flex()
            .items_center()
            .gap_1()
            .children(tabs.into_iter().enumerate().map(|(ix, (tab, label, icon, count))| {
                let is_active = active == tab;
                context_tab_item(
                    ("ws-ctx-tab", ix),
                    label,
                    icon,
                    count,
                    is_active,
                    p,
                    cx.listener(move |this, _, _, cx| {
                        this.set_workspace_tab(tab, cx);
                    }),
                )
            }))
    }

    fn render_repository_context_tabs(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.repo_tab;
        let target_opt = self.current_target();
        let changes_n = target_opt
            .as_ref()
            .and_then(|t| self.runtime_snap.snapshots.get(&t.key()))
            .map(|s| s.total_changes() as usize);
        let wt_n = target_opt
            .as_ref()
            .and_then(|t| self.runtime_snap.workspace.find_repository(&t.repository_id))
            .map(|r| r.worktree_ids.len());
        let local_br_n = {
            let n = self.branches.iter().filter(|b| !b.is_remote).count();
            (n > 0).then_some(n)
        };
        let hist_n = (!self.history_rows.is_empty()).then_some(
            self.history_rows
                .iter()
                .filter(|r| !r.commit.is_stash)
                .count(),
        );

        let tabs = [
            (RepoWorkbenchTab::Overview, "概览", icon_grid(), None),
            (
                RepoWorkbenchTab::Changes,
                "变更",
                icon_file_code(),
                changes_n.filter(|n| *n > 0),
            ),
            (RepoWorkbenchTab::History, "历史", icon_history(), hist_n),
            (RepoWorkbenchTab::BranchesAndStashes, "分支", icon_branch(), local_br_n),
            (RepoWorkbenchTab::Worktrees, "Worktrees", icon_worktree(), wt_n),
        ];

        div()
            .h(px(36.))
            .w_full()
            .px_4()
            .border_b_1()
            .border_color(p.border)
            .flex()
            .items_center()
            .gap_1()
            .children(tabs.into_iter().enumerate().map(|(ix, (tab, label, icon, count))| {
                let is_active = active == tab;
                let t_click = target_opt.clone();
                context_tab_item(
                    ("repo-ctx-tab", ix),
                    label,
                    icon,
                    count,
                    is_active,
                    p,
                    cx.listener(move |this, _, window, cx| {
                        if let Some(t) = &t_click {
                            this.switch_repo_tab(tab, t.clone(), window, cx);
                        }
                    }),
                )
            }))
    }

    pub fn render_repository_workbench(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(target) = self.current_target() else {
            return div()
                .flex()
                .items_center()
                .justify_center()
                .size_full()
                .text_sm()
                .text_color(GitNestPalette::from_cx(cx).muted)
                .child("请从左侧或总览矩阵选择一个仓库 / Worktree")
                .into_any_element();
        };

        let snapshot = self.runtime_snap.snapshots.get(&target.key()).cloned();
        match self.repo_tab {
            RepoWorkbenchTab::Overview => self
                .render_repository_overview(&target, snapshot.as_ref(), cx)
                .into_any_element(),
            RepoWorkbenchTab::Changes => self
                .render_changes_workbench(&target, snapshot.as_ref(), window, cx)
                .into_any_element(),
            RepoWorkbenchTab::History => self
                .render_history_workbench(&target, window, cx)
                .into_any_element(),
            RepoWorkbenchTab::BranchesAndStashes => self
                .render_branches_and_stashes_tab(&target, window, cx)
                .into_any_element(),
            RepoWorkbenchTab::Worktrees => self
                .render_worktrees_tab(&target, window, cx)
                .into_any_element(),
        }
    }

    /// 对齐原版 `RepositoryOverview.tsx`：Hero 卡片 + 4 张指标卡 + 最近提交列表
    fn render_repository_overview(
        &self,
        target: &RepositoryTarget,
        snapshot: Option<&RepositoryStatusSnapshot>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let ws = &self.runtime_snap.workspace;
        let wt = ws.find_worktree(&target.worktree_id);
        let repo = ws.find_repository(&target.repository_id);
        let repo_name = wt
            .map(|w| w.name.clone())
            .or_else(|| repo.map(|r| r.name.clone()))
            .unwrap_or_else(|| "当前仓库".into());
        let repo_path = wt
            .map(|w| win_display_path(&w.path))
            .unwrap_or_else(|| "工作目录不可用".into());
        let branch = snapshot
            .and_then(|s| s.branch.clone())
            .or_else(|| wt.and_then(|w| w.branch.clone()))
            .unwrap_or_else(|| "detached".into());
        let changes = snapshot.map_or(0, |s| s.total_changes());
        let ahead = snapshot.map_or(0, |s| s.ahead);
        let behind = snapshot.map_or(0, |s| s.behind);
        let wt_count = repo.map_or(1, |r| r.worktree_ids.len());

        let (status_label, status_bg, status_fg): (String, Hsla, Hsla) = match snapshot {
            Some(s) if s.error.is_some() => ("读取失败".into(), p.red_soft, p.red),
            Some(s) if s.conflicted > 0 => (format!("{} 处冲突", s.conflicted), p.red_soft, p.red),
            Some(s) if s.total_changes() > 0 => {
                (format!("{} 项未提交变更", s.total_changes()), p.yellow_soft, p.yellow)
            }
            Some(_) => ("工作区干净".into(), p.green_soft, p.green),
            None => ("等待状态刷新".into(), p.surface_2, p.muted),
        };
        let change_foot = match snapshot {
            None => "等待状态刷新".to_string(),
            Some(s) if changes > 0 => {
                format!("{} 未跟踪 · {} 已暂存 · {} 未暂存", s.untracked, s.staged, s.unstaged)
            }
            Some(_) => "工作区干净".to_string(),
        };
        let ahead_foot = if ahead > 0 {
            format!("{branch} · 准备 Push")
        } else {
            format!("当前分支：{branch}")
        };
        let behind_foot = match snapshot.and_then(|s| s.upstream.as_deref()) {
            Some(up) if behind > 0 => format!("上游：{up} · 可执行快进更新"),
            Some(up) => format!("上游：{up} · 无需 Pull"),
            None => "未配置上游".to_string(),
        };

        // DESIGN.md 9.1：区块/页面级阻断错误直接以错误缺省状态替换失效指标与提交列表
        if let Some(err_msg) = snapshot.and_then(|s| s.error.as_deref()) {
            let reason = err_msg.to_string();
            return div()
                .id("repo-overview-scroll")
                .flex()
                .flex_col()
                .size_full()
                .p_6()
                .gap_4()
                .bg(p.canvas)
                .child(error_state_block(
                    IconName::TriangleAlert,
                    format!("无法读取仓库状态：{repo_name}"),
                    reason,
                    Some(
                        style_rect_button(
                            Button::new("repo-ov-retry-err").primary(),
                            CONTROL_H_REGULAR,
                            false,
                            1200.0,
                        )
                        .label("重新读取")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.trigger_manual_refresh(window, cx);
                        }))
                        .into_any_element(),
                    ),
                    p,
                ))
                .overflow_y_scrollbar();
        }

        div()
            .id("repo-overview-scroll")
            .flex()
            .flex_col()
            .size_full()
            .p_6()
            .gap_4()
            .bg(p.canvas)
            .overflow_y_scrollbar()
            .child(self.render_repo_overview_hero(
                target,
                repo_name,
                repo_path,
                branch,
                changes,
                behind,
                (status_label, status_bg, status_fg),
                p,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .child(metric_card(
                        "工作区变更",
                        changes,
                        change_foot,
                        p.yellow,
                        p.yellow_soft,
                        icon_file_code(),
                        p,
                    ))
                    .child(metric_card(
                        "领先远程",
                        ahead,
                        ahead_foot,
                        p.green,
                        p.green_soft,
                        Icon::new(IconName::ArrowUp),
                        p,
                    ))
                    .child(metric_card(
                        "落后远程",
                        behind,
                        behind_foot,
                        p.blue,
                        p.blue_soft,
                        icon_download(),
                        p,
                    ))
                    .child(metric_card(
                        "Worktrees",
                        wt_count,
                        "共享同一个 commonDir",
                        p.purple,
                        p.purple_soft,
                        icon_worktree(),
                        p,
                    )),
            )
            .child(self.render_repo_overview_recent_commits(target, snapshot, p, cx))
    }

    fn render_repo_overview_hero(
        &self,
        target: &RepositoryTarget,
        repo_name: String,
        repo_path: String,
        branch: String,
        changes: u32,
        behind: u32,
        status: (String, Hsla, Hsla),
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (status_label, status_bg, status_fg) = status;
        let path_open = repo_path.clone();
        let t_changes = target.clone();
        div()
            .min_h(px(112.))
            .p_4()
            .rounded(px(14.))
            .bg(p.surface)
            .border_1()
            .border_color(p.accent.opacity(0.22))
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .w(px(40.))
                            .h(px(40.))
                            .flex_shrink_0()
                            .rounded(px(14.))
                            .bg(p.accent_soft)
                            .border_1()
                            .border_color(p.accent.opacity(0.24))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.accent)
                            .child(icon_repository().large()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .overflow_hidden()
                            .child(
                                div()
                                    .text_lg()
                                    .font_semibold()
                                    .truncate()
                                    .text_color(p.text)
                                    .child(repo_name),
                            )
                            .child(
                                div()
                                    .mt_1()
                                    .font_family("Cascadia Code")
                                    .text_xs()
                                    .truncate()
                                    .text_color(p.muted)
                                    .child(repo_path),
                            )
                            .child(
                                div()
                                    .mt_2()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(pill_badge(status_label, status_bg, status_fg))
                                    .child(
                                        div()
                                            .h(px(22.))
                                            .px_2()
                                            .rounded(px(999.))
                                            .bg(p.surface_2)
                                            .border_1()
                                            .border_color(p.border_soft)
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .text_xs()
                                            .font_medium()
                                            .text_color(p.text_soft)
                                            .child(icon_branch().xsmall())
                                            .child(branch),
                                    )
                                    .when(behind > 0, |el| {
                                        el.child(
                                            div()
                                                .h(px(22.))
                                                .px_2()
                                                .rounded(px(999.))
                                                .bg(p.blue_soft)
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .text_xs()
                                                .font_medium()
                                                .text_color(p.blue)
                                                .child(icon_download().xsmall())
                                                .child(format!("本地引用显示落后 {behind}")),
                                        )
                                    })
                                    .child(
                                        div()
                                            .h(px(22.))
                                            .px_2()
                                            .rounded(px(999.))
                                            .bg(p.surface_2)
                                            .border_1()
                                            .border_color(p.border_soft)
                                            .flex()
                                            .items_center()
                                            .text_xs()
                                            .font_medium()
                                            .text_color(p.muted)
                                            .child("Workspace"),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .min_w(px(116.))
                    .flex_shrink_0()
                    .child(
                        flat_bordered_button("repo-ov-open-dir", CONTROL_H_COMPACT, true, 1200.0, cx)
                            .w_full()
                            .text_xs()
                            .icon(Icon::new(IconName::FolderOpen))
                            .label("打开目录")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.launch_external_tool(
                                    ExternalToolKind::Explorer,
                                    &path_open,
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .child(
                        style_rect_button(
                            Button::new("repo-ov-open-changes").primary(),
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                        )
                        .w_full()
                        .text_xs()
                        .icon(icon_file_code())
                        .label(if changes > 0 { "查看变更" } else { "查看状态" })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.switch_repo_tab(
                                RepoWorkbenchTab::Changes,
                                t_changes.clone(),
                                window,
                                cx,
                            );
                        })),
                    ),
            )
    }

    fn render_repo_overview_recent_commits(
        &self,
        target: &RepositoryTarget,
        snapshot: Option<&RepositoryStatusSnapshot>,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t_history = target.clone();
        let fallback_branch = snapshot
            .and_then(|s| s.branch.clone())
            .unwrap_or_else(|| "detached".into());
        let recent_commits: Vec<(String, String, String, Vec<String>, String, String)> =
            if !self.history_rows.is_empty() {
                self.history_rows
                    .iter()
                    .filter(|r| !r.commit.is_stash)
                    .take(3)
                    .map(|r| {
                        (
                            r.commit.hash.clone(),
                            r.commit.short_hash.clone(),
                            r.commit.subject.clone(),
                            r.commit.refs.clone(),
                            r.commit.author_name.clone(),
                            format_repo_datetime(&r.commit.authored_at),
                        )
                    })
                    .collect()
            } else if let Some(rc) = snapshot.and_then(|s| s.recent_commit.as_ref()) {
                vec![(
                    rc.hash.clone(),
                    rc.short_hash.clone(),
                    rc.subject.clone(),
                    rc.refs.clone(),
                    rc.author_name.clone(),
                    format_repo_datetime(&rc.authored_at),
                )]
            } else {
                Vec::new()
            };
        let commit_len = recent_commits.len();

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
                    .min_h(px(40.))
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
                            .child(div().text_color(p.muted).child(icon_history()))
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child("最近提交"),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.muted)
                            .child(if commit_len > 0 {
                                format!("快照采集 {commit_len} 条")
                            } else {
                                "暂无提交".into()
                            }),
                    )
                    .child(div().flex_1())
                    .child(
                        flat_ghost_button("repo-ov-goto-history", CONTROL_H_COMPACT, true, 1200.0, cx)
                            .text_xs()
                            .label("打开历史视图")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.switch_repo_tab(
                                    RepoWorkbenchTab::History,
                                    t_history.clone(),
                                    window,
                                    cx,
                                );
                            })),
                    ),
            )
            .child(if recent_commits.is_empty() {
                div()
                    .min_h(px(150.))
                    .p_6()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .text_xs()
                    .text_color(p.muted)
                    .child(div().text_color(p.accent).child(icon_history().with_size(px(18.))))
                    .child("暂无提交历史")
                    .into_any_element()
            } else {
                div()
                    .py_1()
                    .flex()
                    .flex_col()
                    .children(recent_commits.into_iter().enumerate().map(|(ix, item)| {
                        render_overview_commit_row(ix, target.clone(), &fallback_branch, item, p, cx)
                    }))
                    .into_any_element()
            })
    }
}

fn context_tab_item(
    id: impl Into<ElementId>,
    label: &'static str,
    icon: Icon,
    count: Option<usize>,
    active: bool,
    p: GitNestPalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .relative()
        .h_full()
        .px_3()
        .flex()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .text_xs()
        .when(active, |el| el.font_semibold())
        .when(!active, |el| el.font_medium())
        .text_color(if active { p.text } else { p.muted })
        .hover(|s| s.text_color(p.text))
        .on_click(on_click)
        .child(div().text_color(if active { p.accent } else { p.muted }).child(icon))
        .child(label)
        .when_some(count, |el, n| {
            el.child(
                div()
                    .min_w(px(20.))
                    .h(px(20.))
                    .px_1()
                    .rounded(px(999.))
                    .bg(if active { p.accent_soft } else { p.surface_3 })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .font_semibold()
                    .text_color(if active { p.accent } else { p.muted })
                    .child(format!("{n}")),
            )
        })
        .when(active, |el| {
            el.child(
                div()
                    .absolute()
                    .left(px(12.))
                    .right(px(12.))
                    .bottom_0()
                    .h(px(2.))
                    .rounded_t(px(2.))
                    .bg(p.accent),
            )
        })
}

fn render_overview_commit_row(
    ix: usize,
    t_row: RepositoryTarget,
    fallback_branch: &str,
    item: (String, String, String, Vec<String>, String, String),
    p: GitNestPalette,
    cx: &mut Context<GitNestApp>,
) -> impl IntoElement + use<> {
    let (hash, short_h, subj, refs, author, authored_at) = item;
    let hash_sel = hash.clone();
    let display_refs = if refs.is_empty() {
        vec![fallback_branch.to_string()]
    } else {
        refs
    };
    div()
        .id(("repo-ov-commit-row", ix))
        .min_h(px(64.))
        .pl_1()
        .pr_3()
        .when(ix > 0, |el| el.border_t_1().border_color(p.border_soft))
        .hover(|s| s.bg(p.surface_hover))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_2()
        .on_click(cx.listener(move |this, _, window, cx| {
            this.switch_repo_tab(RepoWorkbenchTab::History, t_row.clone(), window, cx);
            this.select_history_commit(t_row.clone(), hash_sel.clone(), window, cx);
        }))
        .child(
            div()
                .relative()
                .w(px(40.))
                .h(px(64.))
                .flex_shrink_0()
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(19.))
                        .w(px(2.))
                        .bg(p.accent.opacity(0.56)),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(14.))
                        .top(px(26.))
                        .w(px(12.))
                        .h(px(12.))
                        .rounded(px(999.))
                        .bg(p.surface)
                        .border_2()
                        .border_color(p.accent),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pr_3()
                .flex()
                .flex_col()
                .gap_1()
                .overflow_hidden()
                .child(
                    div()
                        .text_sm()
                        .font_medium()
                        .truncate()
                        .text_color(p.text_soft)
                        .child(subj),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .children(display_refs.into_iter().take(4).map(|rf| {
                            let (r_bg, r_fg) = if rf.starts_with("origin") {
                                (p.blue_soft, p.blue)
                            } else {
                                (p.accent_soft, p.accent)
                            };
                            div()
                                .h(px(22.))
                                .px_2()
                                .rounded(px(999.))
                                .bg(r_bg)
                                .border_1()
                                .border_color(r_fg.opacity(0.20))
                                .flex()
                                .items_center()
                                .text_xs()
                                .font_semibold()
                                .text_color(r_fg)
                                .child(rf)
                        })),
                ),
        )
        .child(
            div()
                .w(px(132.))
                .flex_shrink_0()
                .text_xs()
                .truncate()
                .text_color(p.muted)
                .child(authored_at),
        )
        .child(
            div()
                .w(px(96.))
                .flex_shrink_0()
                .text_xs()
                .truncate()
                .text_color(p.muted)
                .child(author),
        )
        .child(
            div()
                .id(("repo-ov-copy-sha", ix))
                .w(px(76.))
                .flex_shrink_0()
                .font_family("Cascadia Code")
                .text_xs()
                .text_color(p.muted)
                .hover(|s| s.text_color(p.accent))
                .on_click(cx.listener(move |_, _, window, cx| {
                    cx.stop_propagation();
                    cx.write_to_clipboard(ClipboardItem::new_string(hash.clone()));
                    window.push_notification(
                        (NotificationType::Success, "已复制 Commit ID"),
                        cx,
                    );
                }))
                .child(short_h),
        )
}

fn pill_badge(text: String, bg: Hsla, fg: Hsla) -> Div {
    div()
        .px_1p5()
        .py_0p5()
        .rounded(px(999.))
        .bg(bg)
        .text_xs()
        .font_medium()
        .text_color(fg)
        .child(text)
}

fn format_repo_datetime(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 16
        && trimmed.as_bytes().get(4) == Some(&b'-')
        && trimmed.as_bytes().get(7) == Some(&b'-')
    {
        return format!("{} {}", trimmed[..10].replace('-', "/"), &trimmed[11..16]);
    }
    trimmed.to_string()
}
