use gitnest_runtime::ExternalToolLauncher;
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use crate::app::{ActiveMainSurface, GitNestApp, RepoWorkbenchTab};
use crate::app_icons::{build_open_in_entries, open_in_label_for_kind};
use crate::icons::{
    icon_activity, icon_branch, icon_check, icon_download, icon_external, icon_file_code,
    icon_grid, icon_history, icon_panel_right, icon_refresh, icon_repository, icon_warning,
    icon_worktree,
};
use crate::menu_popover::{
    MENU_SURFACE_WIDTH_PX, gitnest_menu_popover, menu_heading, menu_item,
    render_external_tool_badge,
};
use crate::theme::GitNestPalette;
use crate::ui_primitives::{
    AppToastTone, CONTROL_H_COMPACT, CONTROL_H_REGULAR, DIALOG_W_COMPACT, DIALOG_W_COMPLEX,
    GnButtonCursorExt as _, RADIUS_MD, branch_switch_list_max_h, configure_busy_dialog,
    configure_container_dialog, danger_strong_button_variant, dialog_body_max_h, empty_state_block,
    flat_bordered_button, flat_ghost_button, flat_ghost_variant, flat_icon_button, metric_card,
    primary_button_variant, push_app_toast, selectable_text_line, style_rect_button,
    viewport_width_px, win_display_path,
};
use gitnest_core::{
    BranchInfo, CommandPreflight, ExternalTerminalKind, ExternalToolKind, GitNestCommand,
    RepositoryStatusSnapshot, RepositoryTarget, WarningSeverity, WorkspaceTabPreference,
};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    Icon, IconName, Sizable as _, StyledExt as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    notification::NotificationType,
    scroll::ScrollableElement as _,
    tooltip::Tooltip,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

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
        .test_support()
        .h(px(CONTROL_H_COMPACT))
        .when(icon_only && count_badge.is_none(), |el| {
            el.w(px(CONTROL_H_COMPACT)).px_0()
        })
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
                .hover(|s| {
                    s.bg(p.surface_hover)
                        .text_color(p.text)
                        .border_color(p.border)
                })
                .active(|s| s.bg(p.surface_3))
                .on_click(on_click)
        })
        .tooltip(move |win, cx| Tooltip::new(tooltip.clone()).build(win, cx))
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
    /// 对齐原版 `RepositoryHeader.tsx` + `content-chrome.css`：统一 `58px` 顶部上下文头 (`surface`) + `36px` 二级 `context-tabs`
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
            .test_support()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(p.surface)
            .child(self.render_context_header_bar(is_repo, vw, p, cx))
            .child(if is_repo {
                self.render_repository_context_tabs(p, cx)
                    .into_any_element()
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
                .or_else(|| {
                    ws.additional_roots
                        .first()
                        .map(|r| win_display_path(&r.path))
                })
                .unwrap_or_else(|| "Workspace 根目录不可用".into());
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
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .child(
                                selectable_text_line("ctx-header-title", title, p.text)
                                    .text_base()
                                    .font_semibold(),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .overflow_hidden()
                                    .child(Icon::new(IconName::Folder).xsmall().flex_shrink_0())
                                    .child(
                                        selectable_text_line("ctx-header-path", subtitle, p.muted)
                                            .font_family("Cascadia Code")
                                            .text_xs(),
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

    /// 对齐原版 `OpenInControl.tsx` + `content-chrome.css:132-214`：
    /// 左半键 32×32 启动首选工具，右半键 20×32（12px 箭头）弹出 222px 扁平 `Open in` 菜单（18×18 原生图标）
    fn render_open_in_split_control(
        &self,
        id_prefix: &'static str,
        target_dir: Option<String>,
        scope_label: &'static str,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let entries = build_open_in_entries(&self.discovered_tools);
        let preferred = self.preferred_editor_kind();
        let preferred_exe = entries
            .iter()
            .find(|e| e.kind == preferred)
            .and_then(|e| e.executable.clone());
        let active_tool = self.active_external_tool;
        let disabled = target_dir.is_none() || entries.is_empty() || active_tool.is_some();
        let dir_primary = target_dir.clone().unwrap_or_default();
        let dir_menu = target_dir.unwrap_or_default();
        let ent_open = cx.entity().clone();
        let pref_label = open_in_label_for_kind(preferred);
        let primary_tip = if entries.is_empty() {
            "未检测到可用的本地应用".to_string()
        } else if active_tool == Some(preferred) {
            format!("正在使用 {pref_label} 打开{scope_label}")
        } else {
            format!("使用 {pref_label} 打开{scope_label}")
        };
        let primary_icon: AnyElement = if entries.is_empty() {
            icon_external().with_size(px(14.)).into_any_element()
        } else {
            render_external_tool_badge(preferred, preferred_exe.as_deref()).into_any_element()
        };

        div()
            .id(id_prefix)
            .test_support()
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
                    .gn_disabled(disabled)
                    .tooltip(primary_tip)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if !dir_primary.is_empty() {
                            this.launch_external_tool(preferred, &dir_primary, window, cx);
                        }
                    }))
                    .child(primary_icon),
            )
            .child(div().w(px(1.)).h(px(30.)).bg(p.border_soft))
            .child(
                gitnest_menu_popover(
                    (id_prefix, 2usize),
                    MENU_SURFACE_WIDTH_PX,
                    Anchor::TopRight,
                    p,
                )
                .trigger(
                    Button::new((id_prefix, 1usize))
                        .w(px(20.))
                        .h(px(30.))
                        .p(px(0.))
                        .rounded(px(0.))
                        .custom(flat_ghost_variant(cx, p.text_soft))
                        .gn_disabled(disabled)
                        .icon(Icon::new(IconName::ChevronDown).xsmall())
                        .tooltip("选择另一个本地应用"),
                )
                .content(move |_, _, cx| {
                    let pop = cx.entity().downgrade();
                    let p = GitNestPalette::from_cx(cx);
                    let mut box_el = div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(menu_heading("Open in", p));
                    for (row_ix, entry) in entries.iter().enumerate() {
                        let kind = entry.kind;
                        let exe = entry.executable.clone();
                        let e = ent_open.clone();
                        let p_dir = dir_menu.clone();
                        box_el = box_el.child(menu_item(
                            ("open-in-opt", row_ix),
                            pop.clone(),
                            Some(
                                render_external_tool_badge(kind, exe.as_deref()).into_any_element(),
                            ),
                            entry.label,
                            None,
                            false,
                            false,
                            false,
                            p,
                            move |window, cx| {
                                e.update(cx, |app, cx| {
                                    app.preferred_open_in_tool = Some(kind);
                                    app.launch_external_tool(kind, &p_dir, window, cx);
                                    cx.notify();
                                });
                            },
                        ));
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
        let has_root = !ws.roots().is_empty();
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
        let cmd_locked = self.command_active_kind.is_some();
        let refresh_lbl = if self.header_refreshing {
            "刷新中"
        } else {
            "刷新"
        };
        let pull_lbl = if self.command_active_kind == Some("pull") {
            "预检中"
        } else {
            "Pull"
        };
        let push_lbl = if self.command_active_kind == Some("push") {
            "预检中"
        } else {
            "Push"
        };
        let fetch_lbl = if self.command_active_kind == Some("fetch") {
            "预检中"
        } else {
            "Fetch"
        };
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
                        refresh_lbl,
                        None,
                        self.header_refreshing || !has_root,
                        "重扫 Workspace 并刷新仓库状态".to_string(),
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
                        pull_lbl,
                        (behind_repos > 0).then_some(behind_repos),
                        !has_targets || cmd_locked,
                        format!("批量 Pull Workspace 中的全部 {repo_count} 个仓库"),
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
                        push_lbl,
                        None,
                        !has_targets || cmd_locked,
                        format!("批量 Push Workspace 中的全部 {repo_count} 个仓库"),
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
                        fetch_lbl,
                        None,
                        !has_targets || cmd_locked,
                        format!("Fetch Workspace 中的全部 {repo_count} 个仓库"),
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
        let has_root = !ws.roots().is_empty();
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
        let cmd_locked = self.command_active_kind.is_some();
        let refresh_lbl = if self.header_refreshing {
            "刷新中"
        } else {
            "刷新"
        };
        let pull_lbl = if self.command_active_kind == Some("pull") {
            "预检中"
        } else {
            "Pull"
        };
        let push_lbl = if self.command_active_kind == Some("push") {
            "预检中"
        } else {
            "Push"
        };
        let fetch_lbl = if self.command_active_kind == Some("fetch") {
            "预检中"
        } else {
            "Fetch"
        };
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
                    .test_support()
                    .h(px(CONTROL_H_COMPACT))
                    .min_w(px(90.))
                    .max_w(px(branch_max_w))
                    .px_2()
                    .rounded(px(RADIUS_MD))
                    .bg(p.accent_soft)
                    .border_1()
                    .border_color(p.accent.opacity(0.24))
                    .when(cmd_locked, |el| el.opacity(0.48))
                    .when(!cmd_locked, |el| {
                        el.hover(|s| s.bg(p.surface_hover))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_header_branch_switch_dialog(t_br.clone(), window, cx);
                            }))
                    })
                    .tooltip(|win, cx| Tooltip::new("打开切换分支弹窗").build(win, cx))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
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
                        refresh_lbl,
                        None,
                        self.header_refreshing || !has_root,
                        "重扫 Workspace 并刷新仓库状态".to_string(),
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
                        pull_lbl,
                        (behind > 0).then_some(behind),
                        cmd_locked,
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
                        push_lbl,
                        (ahead > 0).then_some(ahead),
                        cmd_locked,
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
                        fetch_lbl,
                        None,
                        cmd_locked,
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
                "折叠详情面板"
            } else {
                "展开详情面板"
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.toggle_inspector_open(cx);
            }))
    }
}

impl GitNestApp {
    fn render_workspace_context_tabs(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.workspace_tab;
        let targets = self.runtime_snap.workspace.targets();
        let active_repo_len = {
            let mut ids = std::collections::HashSet::new();
            for t in &targets {
                ids.insert(t.repository_id.as_str());
            }
            ids.len()
        };
        let active_wt_len = targets.len();
        let tabs = [
            (WorkspaceTabPreference::Overview, "概览", icon_grid(), None),
            (
                WorkspaceTabPreference::Repositories,
                "仓库",
                icon_repository(),
                (active_repo_len > 0).then_some(active_repo_len),
            ),
            (
                WorkspaceTabPreference::Activity,
                "活动",
                icon_history(),
                (active_repo_len > 0).then_some(active_repo_len),
            ),
            (
                WorkspaceTabPreference::Worktrees,
                "Worktrees",
                icon_worktree(),
                (active_wt_len > 0).then_some(active_wt_len),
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
            .children(
                tabs.into_iter()
                    .enumerate()
                    .map(|(ix, (tab, label, icon, count))| {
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
                    }),
            )
    }

    fn render_repository_context_tabs(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.repo_tab;
        let target_opt = self.current_target();
        let snap_opt = target_opt
            .as_ref()
            .and_then(|t| self.runtime_snap.snapshots.get(&t.key()));
        let changes_n = snap_opt
            .map(|s| s.total_changes() as usize)
            .filter(|n| *n > 0);
        let hist_n = snap_opt
            .filter(|s| !s.head.is_empty() && s.head != "(unborn)")
            .map(|_| 1usize);
        let wt_n = target_opt
            .as_ref()
            .and_then(|t| {
                self.runtime_snap
                    .workspace
                    .find_repository(&t.repository_id)
            })
            .map(|r| r.worktree_ids.len())
            .filter(|n| *n > 0);
        let local_br_n = {
            let n = self.branches.iter().filter(|b| !b.is_remote).count();
            (n > 0).then_some(n)
        };

        let tabs = [
            (RepoWorkbenchTab::Overview, "概览", icon_grid(), None),
            (
                RepoWorkbenchTab::Changes,
                "变更",
                icon_file_code(),
                changes_n,
            ),
            (RepoWorkbenchTab::History, "历史", icon_history(), hist_n),
            (
                RepoWorkbenchTab::BranchesAndStashes,
                "分支",
                icon_branch(),
                local_br_n,
            ),
            (
                RepoWorkbenchTab::Worktrees,
                "Worktrees",
                icon_worktree(),
                wt_n,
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
            .children(
                tabs.into_iter()
                    .enumerate()
                    .map(|(ix, (tab, label, icon, count))| {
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
                    }),
            )
    }

    pub fn render_repository_workbench(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let Some(target) = self.current_target() else {
            return div()
                .id("repository-empty-unselected")
                .test_support()
                .size_full()
                .p_6()
                .bg(p.canvas)
                .child(empty_state_block(
                    icon_repository(),
                    "尚未选择仓库",
                    "请从左侧 Workspace 树选择一个精确工作目录。",
                    None,
                    p,
                ))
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
            Some(s) if s.total_changes() > 0 => (
                format!("{} 项未提交变更", s.total_changes()),
                p.yellow_soft,
                p.yellow,
            ),
            Some(_) => ("工作区干净".into(), p.green_soft, p.green),
            None => ("等待状态刷新".into(), p.surface_2, p.muted),
        };
        let change_foot = match snapshot {
            None => "等待状态刷新".to_string(),
            Some(s) if changes > 0 => {
                let conflict_suffix = if s.conflicted > 0 {
                    format!(" · {} 冲突", s.conflicted)
                } else {
                    String::new()
                };
                format!(
                    "{} 未跟踪 · {} 已暂存 · {} 未暂存{conflict_suffix}",
                    s.untracked, s.staged, s.unstaged
                )
            }
            Some(_) => "工作区干净".to_string(),
        };
        let ahead_foot = match snapshot {
            None => "等待状态刷新".to_string(),
            Some(_) if ahead > 0 => format!("{branch} · 准备 Push"),
            Some(_) => format!("当前分支：{branch}"),
        };
        let behind_foot = match snapshot {
            None => "等待状态刷新".to_string(),
            Some(s) => match s.upstream.as_deref() {
                Some(up) if behind > 0 => format!("上游：{up} · 可执行快进更新"),
                Some(up) => format!("上游：{up} · 无需 Pull"),
                None if behind > 0 => "可执行快进更新 · 未配置上游".to_string(),
                None => "未配置上游".to_string(),
            },
        };

        if let Some(err_msg) = snapshot.and_then(|s| s.error.as_deref()) {
            let reason = format!("{err_msg}（已保留其他成功读取的数据，可使用“重新读取”重试。）");
            return div()
                .id("repo-overview-scroll")
                .test_support()
                .flex()
                .flex_col()
                .size_full()
                .p_6()
                .gap_4()
                .bg(p.canvas)
                .child(empty_state_block(
                    icon_warning(),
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
            .test_support()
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
                        Icon::new(IconName::ArrowDown),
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

    #[allow(clippy::too_many_arguments)]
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
        let has_dir = wt_path_usable(&repo_path);
        let dir_opening = self.overview_dir_opening;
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
                                                .child(Icon::new(IconName::ArrowDown).xsmall())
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
                        flat_bordered_button(
                            "repo-ov-open-dir",
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                            cx,
                        )
                        .w_full()
                        .text_xs()
                        .gn_disabled(!has_dir || dir_opening)
                        .icon(Icon::new(IconName::FolderOpen))
                        .label(if dir_opening {
                            "打开中…"
                        } else {
                            "打开目录"
                        })
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.open_overview_directory(&path_open, window, cx);
                            },
                        )),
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
                        .label(if changes > 0 {
                            "查看变更"
                        } else {
                            "查看状态"
                        })
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.switch_repo_tab(
                                    RepoWorkbenchTab::Changes,
                                    t_changes.clone(),
                                    window,
                                    cx,
                                );
                            },
                        )),
                    ),
            )
    }
}

fn wt_path_usable(display_path: &str) -> bool {
    !display_path.is_empty() && display_path != "工作目录不可用"
}

impl GitNestApp {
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
                        let ts = r
                            .commit
                            .committed_at
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .unwrap_or(&r.commit.authored_at);
                        (
                            r.commit.hash.clone(),
                            r.commit.short_hash.clone(),
                            r.commit.subject.clone(),
                            r.commit.refs.clone(),
                            r.commit.author_name.clone(),
                            format_repo_datetime(ts),
                        )
                    })
                    .collect()
            } else if let Some(rc) = snapshot.and_then(|s| s.recent_commit.as_ref()) {
                let ts = rc
                    .committed_at
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&rc.authored_at);
                vec![(
                    rc.hash.clone(),
                    rc.short_hash.clone(),
                    rc.subject.clone(),
                    rc.refs.clone(),
                    rc.author_name.clone(),
                    format_repo_datetime(ts),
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
                        flat_ghost_button(
                            "repo-ov-goto-history",
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                            cx,
                        )
                        .text_xs()
                        .label("打开历史视图")
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.switch_repo_tab(
                                    RepoWorkbenchTab::History,
                                    t_history.clone(),
                                    window,
                                    cx,
                                );
                            },
                        )),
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
                    .child(
                        div()
                            .text_color(p.accent)
                            .child(icon_history().with_size(px(18.))),
                    )
                    .child("暂无提交历史")
                    .into_any_element()
            } else {
                div()
                    .py_1()
                    .flex()
                    .flex_col()
                    .children(recent_commits.into_iter().enumerate().map(|(ix, item)| {
                        render_overview_commit_row(
                            ix,
                            target.clone(),
                            &fallback_branch,
                            item,
                            p,
                            cx,
                        )
                    }))
                    .into_any_element()
            })
    }

    /// 对齐原版 `BranchSwitchDialog.tsx`：本地分支切换弹窗（四态 + 占用/当前禁用 + 上下键/Home/End 键盘导航）
    pub fn open_header_branch_switch_dialog(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.load_branches_for_switcher_async(target.clone(), window, cx);
        let app_ent = cx.entity().clone();
        let list_focus = cx.focus_handle();
        let kbd_ix = Rc::new(Cell::new(0usize));

        window.open_dialog(cx, move |dialog, window, cx| {
            let p = GitNestPalette::from_cx(cx);
            let list_max_h = branch_switch_list_max_h(window);
            let app_ref = app_ent.read(cx);
            let ws = &app_ref.runtime_snap.workspace;
            let cur_wt_path = ws
                .find_worktree(&target.worktree_id)
                .map(|w| norm_path_key(&w.path));
            let cur_branch = app_ref
                .runtime_snap
                .snapshots
                .get(&target.key())
                .and_then(|s| s.branch.clone())
                .or_else(|| {
                    ws.find_worktree(&target.worktree_id)
                        .and_then(|w| w.branch.clone())
                })
                .unwrap_or_default();
            let loading = app_ref.branches_loading;
            let has_loaded = app_ref.branches_has_loaded || !app_ref.branches.is_empty();
            let err_msg = app_ref.branches_error.clone();
            let local_branches = sort_local_branches_for_switcher(&app_ref.branches, &cur_branch);

            let selectable_names: Vec<String> = local_branches
                .iter()
                .filter(|b| {
                    let is_cur = b.is_current || b.name == cur_branch;
                    let occupied = is_branch_occupied_elsewhere(b, cur_wt_path.as_deref());
                    !is_cur && !occupied
                })
                .map(|b| b.name.clone())
                .collect();

            let ent_retry = app_ent.clone();
            let t_retry = target.clone();
            let ent_kbd = app_ent.clone();
            let t_kbd = target.clone();
            let kbd_cell = Rc::clone(&kbd_ix);
            let kbd_sel = selectable_names.clone();
            let lf = list_focus.clone();

            configure_container_dialog(dialog, DIALOG_W_COMPACT)
                .title("切换分支")
                .centered()
                .child(
                    div()
                        .id("branch-switch-dialog-body")
                        .test_support()
                        .track_focus(&lf)
                        .on_key_down(move |ev: &KeyDownEvent, window, cx| {
                            if kbd_sel.is_empty() {
                                return;
                            }
                            let cur = kbd_cell.get().min(kbd_sel.len() - 1);
                            match ev.keystroke.key.as_str() {
                                "down" | "arrowdown" => {
                                    kbd_cell.set((cur + 1).min(kbd_sel.len() - 1));
                                }
                                "up" | "arrowup" => {
                                    kbd_cell.set(cur.saturating_sub(1));
                                }
                                "home" => kbd_cell.set(0),
                                "end" => kbd_cell.set(kbd_sel.len() - 1),
                                "enter" => {
                                    let chosen = kbd_sel[cur].clone();
                                    let t = t_kbd.clone();
                                    window.close_dialog(cx);
                                    ent_kbd.update(cx, |app, cx| {
                                        app.request_command_with_preflight(
                                            GitNestCommand::SwitchBranch {
                                                target: t,
                                                branch: chosen,
                                            },
                                            window,
                                            cx,
                                        );
                                    });
                                }
                                _ => {}
                            }
                        })
                        .flex()
                        .flex_col()
                        .gap_2p5()
                        .text_xs()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(div().font_semibold().text_color(p.text).child("本地分支"))
                                .child(
                                    div()
                                        .text_color(p.muted)
                                        .child(format!("{} 条", local_branches.len())),
                                ),
                        )
                        .child(render_branch_switch_body(
                            loading,
                            has_loaded,
                            err_msg,
                            local_branches,
                            &cur_branch,
                            cur_wt_path.as_deref(),
                            list_max_h,
                            app_ent.clone(),
                            ent_retry,
                            target.clone(),
                            t_retry,
                            p,
                            cx,
                        )),
                )
                .footer(
                    DialogFooter::new().child(
                        flat_bordered_button(
                            "branch-switch-cancel",
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                            cx,
                        )
                        .label("取消")
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
                )
        });
    }

    fn load_branches_for_switcher_async(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.branches_loading = true;
        self.branches_error = None;
        cx.notify();
        let rt = Arc::clone(&self.runtime);
        let t_req = target.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.load_branches_and_stashes(&t_req).await })
                })
                .await;
            let _ = this.update_in(cx, |app, _win, cx| {
                if app.current_target().as_ref() != Some(&target) {
                    return;
                }
                app.branches_loading = false;
                app.branches_has_loaded = true;
                match res {
                    Ok((list, stashes)) => {
                        app.branches = list;
                        app.stashes = stashes;
                        app.branches_error = None;
                    }
                    Err(e) => {
                        app.branches_error = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

pub fn sort_local_branches_for_switcher(
    branches: &[BranchInfo],
    current_branch: &str,
) -> Vec<BranchInfo> {
    let mut locals: Vec<BranchInfo> = branches.iter().filter(|b| !b.is_remote).cloned().collect();
    locals.sort_by(|a, b| {
        let a_cur = a.is_current || a.name == current_branch;
        let b_cur = b.is_current || b.name == current_branch;
        match (a_cur, b_cur) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => a.name.cmp(&b.name),
        }
    });
    locals
}

fn norm_path_key(raw: &str) -> String {
    raw.replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

fn is_branch_occupied_elsewhere(branch: &BranchInfo, current_wt_norm: Option<&str>) -> bool {
    branch
        .checked_out_worktree_path
        .as_deref()
        .is_some_and(|bp| current_wt_norm.is_none_or(|cw| norm_path_key(bp) != cw))
}

#[allow(clippy::too_many_arguments)]
fn render_branch_switch_body(
    loading: bool,
    has_loaded: bool,
    err_msg: Option<String>,
    local_branches: Vec<BranchInfo>,
    cur_branch: &str,
    cur_wt_norm: Option<&str>,
    list_max_h: f32,
    app_ent: Entity<GitNestApp>,
    ent_retry: Entity<GitNestApp>,
    target: RepositoryTarget,
    t_retry: RepositoryTarget,
    p: GitNestPalette,
    cx: &mut App,
) -> AnyElement {
    if loading && !has_loaded {
        return div()
            .id("branch-switch-skeleton")
            .test_support()
            .flex()
            .flex_col()
            .gap_2()
            .children((0..4).map(|_| {
                div()
                    .h(px(44.))
                    .rounded(px(8.))
                    .bg(p.surface_2)
                    .border_1()
                    .border_color(p.border_soft)
            }))
            .into_any_element();
    }

    if let Some(ref err) = err_msg
        && local_branches.is_empty()
    {
        return div()
            .id("branch-switch-error-empty")
            .test_support()
            .py_6()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .text_color(p.red)
            .child(icon_warning().small())
            .child(err.clone())
            .child(
                flat_bordered_button(
                    "branch-switch-empty-retry",
                    CONTROL_H_COMPACT,
                    true,
                    1200.0,
                    cx,
                )
                .label("重试")
                .on_click(move |_, window, cx| {
                    let t = t_retry.clone();
                    ent_retry.update(cx, |app, cx| {
                        app.load_branches_for_switcher_async(t, window, cx);
                    });
                }),
            )
            .into_any_element();
    }

    if local_branches.is_empty() {
        return div()
            .id("branch-switch-empty")
            .test_support()
            .py_6()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .text_color(p.muted)
            .child(icon_branch().small())
            .child("暂无可切换的本地分支。")
            .into_any_element();
    }

    let cur_br_owned = cur_branch.to_string();
    let cur_wt_owned = cur_wt_norm.map(str::to_string);
    div()
        .flex()
        .flex_col()
        .gap_2()
        .when_some(err_msg, |el, err| {
            let er = ent_retry.clone();
            let tr = t_retry.clone();
            el.child(
                div()
                    .id("branch-switch-refresh-error")
                    .test_support()
                    .p_2()
                    .rounded(px(7.))
                    .bg(p.red_soft)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .text_color(p.red)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .overflow_hidden()
                            .child(icon_warning().xsmall())
                            .child(div().truncate().child(err)),
                    )
                    .child(
                        flat_bordered_button(
                            "branch-switch-inline-retry",
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                            cx,
                        )
                        .label("重试")
                        .on_click(move |_, window, cx| {
                            let t = tr.clone();
                            er.update(cx, |app, cx| {
                                app.load_branches_for_switcher_async(t, window, cx);
                            });
                        }),
                    ),
            )
        })
        .child(
            div()
                .id("branch-switch-list")
                .test_support()
                .max_h(px(list_max_h))
                .overflow_y_scrollbar()
                .flex()
                .flex_col()
                .gap_1()
                .children(local_branches.into_iter().map(move |b| {
                    let is_cur = b.is_current || b.name == cur_br_owned;
                    let occupied = is_branch_occupied_elsewhere(&b, cur_wt_owned.as_deref());
                    let disabled = is_cur || occupied;
                    let tip = if occupied {
                        "该分支已被其他 Worktree 检出"
                    } else if is_cur {
                        "当前分支"
                    } else {
                        "切换前会执行安全预检"
                    };
                    let status_text = if is_cur {
                        "当前"
                    } else if occupied {
                        "被占用"
                    } else {
                        "切换"
                    };
                    let upstream_sub = b
                        .upstream
                        .as_ref()
                        .map(|u| format!("跟踪 {u}"))
                        .unwrap_or_else(|| "未配置上游".to_string());
                    let bname = b.name.clone();
                    let bname_click = b.name.clone();
                    let ent_sel = app_ent.clone();
                    let t_sel = target.clone();

                    div()
                        .id(SharedString::from(format!("branch-switch-opt-{bname}")))
                        .test_support()
                        .px_3()
                        .py_2()
                        .rounded(px(8.))
                        .bg(if is_cur { p.accent_soft } else { p.surface_2 })
                        .border_1()
                        .border_color(if is_cur {
                            p.accent.opacity(0.32)
                        } else {
                            p.border_soft
                        })
                        .when(disabled, |el| el.opacity(if is_cur { 0.88 } else { 0.56 }))
                        .when(!disabled, |el| {
                            el.cursor_pointer()
                                .hover(|s| s.bg(p.surface_hover).border_color(p.border))
                                .on_click(move |_, window, cx| {
                                    let t = t_sel.clone();
                                    let br = bname_click.clone();
                                    window.close_dialog(cx);
                                    ent_sel.update(cx, |app, cx| {
                                        app.request_command_with_preflight(
                                            GitNestCommand::SwitchBranch {
                                                target: t,
                                                branch: br,
                                            },
                                            window,
                                            cx,
                                        );
                                    });
                                })
                        })
                        .tooltip(move |win, cx| Tooltip::new(tip).build(win, cx))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .text_color(if is_cur { p.accent } else { p.muted })
                                        .child(if is_cur {
                                            icon_check().small()
                                        } else {
                                            icon_branch().small()
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .font_semibold()
                                                .truncate()
                                                .text_color(p.text)
                                                .child(bname),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_color(p.muted)
                                                .child(upstream_sub),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .px_1p5()
                                .py_0p5()
                                .rounded(px(999.))
                                .bg(if occupied {
                                    p.yellow_soft
                                } else if is_cur {
                                    p.accent_soft
                                } else {
                                    p.surface_3
                                })
                                .text_color(if occupied {
                                    p.yellow
                                } else if is_cur {
                                    p.accent
                                } else {
                                    p.text_soft
                                })
                                .font_medium()
                                .child(status_text),
                        )
                })),
        )
        .into_any_element()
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
        .test_support()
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
        .child(
            div()
                .text_color(if active { p.accent } else { p.muted })
                .child(icon),
        )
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
    let (hash, short_h, subj, refs, author, committed_at) = item;
    let hash_sel = hash.clone();
    let display_refs = if refs.is_empty() {
        vec![fallback_branch.to_string()]
    } else {
        refs
    };
    div()
        .id(("repo-ov-commit-row", ix))
        .test_support()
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
            this.history_detail_open = false;
            this.inspector_open = false;
            this.load_history_commit_internal(t_row.clone(), hash_sel.clone(), false, window, cx);
            this.switch_repo_tab(RepoWorkbenchTab::History, t_row.clone(), window, cx);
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
                .child(div().flex().flex_wrap().items_center().gap_1p5().children(
                    display_refs.into_iter().take(4).map(|rf| {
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
                    }),
                )),
        )
        .child(
            div()
                .w(px(132.))
                .flex_shrink_0()
                .text_xs()
                .truncate()
                .text_color(p.muted)
                .child(committed_at),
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
                .test_support()
                .w(px(76.))
                .flex_shrink_0()
                .font_family("Cascadia Code")
                .text_xs()
                .text_color(p.muted)
                .hover(|s| s.text_color(p.accent))
                .on_click(cx.listener(move |_, _, window, cx| {
                    cx.stop_propagation();
                    cx.write_to_clipboard(ClipboardItem::new_string(hash.clone()));
                    push_app_toast(
                        window,
                        cx,
                        "Commit ID 已复制",
                        hash.clone(),
                        AppToastTone::Success,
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

pub fn repository_command_dialog_meta(cmd: &GitNestCommand) -> (String, String, &'static str) {
    match cmd {
        GitNestCommand::BatchFetch { .. } => ("Fetch".into(), "获取远程更新".into(), "fetch"),
        GitNestCommand::BatchPullFfOnly { .. } => ("Pull".into(), "拉取并更新分支".into(), "pull"),
        GitNestCommand::BatchPush { .. } => ("Push".into(), "推送提交".into(), "push"),
        GitNestCommand::SwitchBranch { branch, .. } => {
            ("切换分支".into(), format!("切换到 {branch}"), "command")
        }
        GitNestCommand::CreateBranch { checkout, .. } => (
            "创建分支".into(),
            if *checkout {
                "创建并切换分支".into()
            } else {
                "创建分支".into()
            },
            "command",
        ),
        GitNestCommand::RenameBranch { .. } => {
            ("重命名分支".into(), "重命名分支".into(), "command")
        }
        GitNestCommand::DeleteBranch { .. } => {
            ("删除分支".into(), "删除本地分支".into(), "command")
        }
        other => {
            let lbl = other.kind_label().to_string();
            (lbl.clone(), lbl, "command")
        }
    }
}

impl GitNestApp {
    pub fn trigger_manual_refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.header_refreshing {
            return;
        }
        self.header_refreshing = true;
        cx.notify();
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_spawn(async move {
                rt.block_on(async {
                    let _ = rt.rescan_current_workspace().await;
                    let _ = rt.refresh_all_targets(false).await;
                })
            })
            .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.header_refreshing = false;
                app.sync_from_runtime(cx);
                if let Some(t) = app.current_target() {
                    app.load_branches_and_stashes_async(t.clone(), window, cx);
                    match app.repo_tab {
                        RepoWorkbenchTab::Overview | RepoWorkbenchTab::History => {
                            app.reload_commit_history(t, window, cx);
                        }
                        RepoWorkbenchTab::Changes => {
                            app.sync_active_changes_hot_refresh(true, window, cx);
                        }
                        _ => {}
                    }
                }
            });
        })
        .detach();
    }

    pub fn toggle_inspector_open(&mut self, cx: &mut Context<Self>) {
        self.inspector_open = !self.inspector_open;
        self.commit_drawer_file = None;
        if !self.inspector_open {
            self.history_detail_open = false;
        }
        cx.notify();
    }

    pub fn sync_inspector_ws_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.last_synced_ws_id != self.runtime_snap.workspace.id {
            self.last_synced_ws_id = self.runtime_snap.workspace.id.clone();
        }
        let ws_name = self.runtime_snap.workspace.name.clone();
        self.inspector_ws_name_input
            .update(cx, |s, cx| s.set_value(ws_name, window, cx));
    }

    pub fn save_inspector_workspace_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let new_name = self
            .inspector_ws_name_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        if new_name.is_empty() || new_name == self.runtime_snap.workspace.name {
            return;
        }
        let ws_id = self.runtime_snap.workspace.id.clone();
        match self.runtime.rename_workspace(&ws_id, &new_name) {
            Ok(()) => {
                self.sync_from_runtime(cx);
                self.sync_inspector_ws_name(window, cx);
                window.push_notification((NotificationType::Success, "已更新 Workspace 名称"), cx);
            }
            Err(err) => {
                window.push_notification((NotificationType::Error, err.to_string()), cx);
            }
        }
    }

    pub fn request_command_with_preflight(
        &mut self,
        command: GitNestCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.command_active_kind.is_some() {
            return;
        }
        let (_, _, active_tag) = repository_command_dialog_meta(&command);
        self.command_active_kind = Some(active_tag);
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let pf = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.preflight_command_live(command).await })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.command_active_kind = None;
                app.sync_from_runtime(cx);
                if !pf.confirmation_required && pf.blocked_reason.is_none() {
                    app.execute_preflight_token(pf.preflight_id, window, cx);
                } else {
                    app.open_preflight_confirmation_dialog(pf, window, cx);
                }
            });
        })
        .detach();
    }

    /// 1:1 对齐旧版 `RepositoryCommandDialog.tsx`：目标、影响范围、提示与风险、固定检查说明、忙碌锁定关闭
    pub(crate) fn open_preflight_confirmation_dialog(
        &mut self,
        pf: CommandPreflight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entity = cx.entity().clone();
        let (title, action_label, active_tag) = repository_command_dialog_meta(&pf.command);
        let dangerous = pf.command.is_destructive()
            || pf
                .warnings
                .iter()
                .any(|w| w.severity == WarningSeverity::Danger);
        let busy_flag = Rc::new(Cell::new(false));
        let ws_paths: Vec<(String, String)> = self
            .runtime_snap
            .workspace
            .worktrees
            .iter()
            .map(|w| (w.name.clone(), win_display_path(&w.path)))
            .collect();

        window.open_dialog(cx, move |dialog, window, cx| {
            let p = GitNestPalette::from_cx(cx);
            let body_max_h = dialog_body_max_h(window, true);
            let ent_exec = entity.clone();
            let pf_id = pf.preflight_id.clone();
            let blocked = pf.blocked_reason.is_some();
            let busy = busy_flag.get();
            let busy_set = Rc::clone(&busy_flag);
            let btn_lbl = if busy {
                "正在执行…".to_string()
            } else {
                action_label.clone()
            };

            let confirm_btn = if dangerous {
                style_rect_button(
                    Button::new("pf-confirm-btn").custom(danger_strong_button_variant(cx)),
                    CONTROL_H_COMPACT,
                    true,
                    1200.0,
                )
            } else {
                style_rect_button(
                    Button::new("pf-confirm-btn").custom(primary_button_variant(cx)),
                    CONTROL_H_COMPACT,
                    true,
                    1200.0,
                )
            }
            .gn_disabled(blocked || busy)
            .label(btn_lbl)
            .on_click(move |_, window, cx| {
                if busy_set.get() {
                    return;
                }
                busy_set.set(true);
                let id = pf_id.clone();
                ent_exec.update(cx, |app, cx| {
                    app.command_active_kind = Some(active_tag);
                    app.execute_preflight_token_closing_dialog(id, window, cx);
                });
            });

            configure_busy_dialog(dialog, DIALOG_W_COMPLEX, busy)
                .title(title.clone())
                .centered()
                .child(
                    div()
                        .id("command-preflight-dialog-body")
                        .test_support()
                        .max_h(px(body_max_h))
                        .overflow_y_scrollbar()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .text_xs()
                        .child(
                            div()
                                .p_2p5()
                                .rounded(px(8.))
                                .bg(p.surface_2)
                                .border_1()
                                .border_color(p.border_soft)
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(div().text_color(p.muted).child("目标"))
                                .child(
                                    div()
                                        .font_semibold()
                                        .text_color(p.text)
                                        .child(pf.target_summary.clone()),
                                ),
                        )
                        .when_some(pf.blocked_reason.clone(), |el, reason| {
                            el.child(
                                div()
                                    .p_2p5()
                                    .rounded(px(7.))
                                    .bg(p.red_soft)
                                    .text_color(p.red)
                                    .child(reason),
                            )
                        })
                        .child(render_preflight_impacts_section(&pf, &ws_paths, p))
                        .when(!pf.warnings.is_empty(), |el| {
                            el.child(render_preflight_warnings_section(&pf, p))
                        })
                        .child(
                            div()
                                .p_2p5()
                                .rounded(px(7.))
                                .bg(p.surface_2)
                                .border_1()
                                .border_color(p.border_soft)
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_color(p.text_soft)
                                .child(div().text_color(p.accent).child(icon_activity().xsmall()))
                                .child(
                                    "执行前会检查仓库状态；如有变化，将停止操作并提示重新确认。",
                                ),
                        ),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            flat_bordered_button(
                                "pf-cancel-btn",
                                CONTROL_H_COMPACT,
                                true,
                                1200.0,
                                cx,
                            )
                            .gn_disabled(busy)
                            .label("取消")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(confirm_btn),
                )
        });
    }

    fn execute_preflight_token_closing_dialog(
        &mut self,
        preflight_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.execute_preflighted(&preflight_id).await })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.command_active_kind = None;
                window.close_dialog(cx);
                app.finish_command_ui_refresh(res, window, cx);
            });
        })
        .detach();
    }

    pub(crate) fn execute_preflight_token(
        &mut self,
        preflight_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.execute_preflighted(&preflight_id).await })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.command_active_kind = None;
                app.finish_command_ui_refresh(res, window, cx);
            });
        })
        .detach();
    }

    fn finish_command_ui_refresh(
        &mut self,
        res: gitnest_core::Result<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_from_runtime(cx);
        if let Some(t) = self.current_target() {
            self.load_branches_and_stashes_async(t.clone(), window, cx);
            if matches!(
                self.repo_tab,
                RepoWorkbenchTab::Overview | RepoWorkbenchTab::History
            ) {
                self.reload_commit_history(t, window, cx);
            }
        }
        match res {
            Ok(msg) => push_app_toast(window, cx, "仓库命令已完成", msg, AppToastTone::Success),
            Err(err) => push_app_toast(
                window,
                cx,
                "仓库命令未完成",
                err.to_string(),
                AppToastTone::Error,
            ),
        }
    }

    pub fn preferred_editor_kind(&self) -> ExternalToolKind {
        let entries = build_open_in_entries(&self.discovered_tools);
        if let Some(saved) = self.preferred_open_in_tool
            && entries.iter().any(|e| e.kind == saved)
        {
            return saved;
        }
        entries
            .first()
            .map(|e| e.kind)
            .unwrap_or(ExternalToolKind::Explorer)
    }

    pub fn launch_external_tool(
        &mut self,
        kind: ExternalToolKind,
        worktree_path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_external_tool.is_some() {
            return;
        }
        self.active_external_tool = Some(kind);
        cx.notify();
        let path_owned = worktree_path.to_string();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    ExternalToolLauncher::open_directory(kind, Path::new(&path_owned))
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.active_external_tool = None;
                if let Err(err) = res {
                    push_app_toast(
                        window,
                        cx,
                        "无法打开本地应用",
                        err.to_string(),
                        AppToastTone::Error,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_overview_directory(
        &mut self,
        worktree_path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overview_dir_opening || !wt_path_usable(worktree_path) {
            return;
        }
        self.overview_dir_opening = true;
        cx.notify();
        let path_owned = worktree_path.to_string();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    ExternalToolLauncher::open_directory(
                        ExternalToolKind::Explorer,
                        Path::new(&path_owned),
                    )
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.overview_dir_opening = false;
                if let Err(err) = res {
                    push_app_toast(
                        window,
                        cx,
                        "目录未打开",
                        err.to_string(),
                        AppToastTone::Error,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn launch_preferred_terminal(
        &self,
        worktree_path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut candidates = Vec::new();
        if let Some(pref) = self.runtime_snap.settings.general.default_terminal_kind {
            let mapped = match pref {
                ExternalTerminalKind::WindowsTerminal => ExternalToolKind::WindowsTerminal,
                ExternalTerminalKind::PowerShell => ExternalToolKind::PowerShell,
                ExternalTerminalKind::Cmd => ExternalToolKind::Cmd,
                ExternalTerminalKind::GitBash => ExternalToolKind::GitBash,
            };
            candidates.push(mapped);
        }
        for c in [
            ExternalToolKind::WindowsTerminal,
            ExternalToolKind::PowerShell7,
            ExternalToolKind::PowerShell,
            ExternalToolKind::GitBash,
            ExternalToolKind::Cmd,
        ] {
            if !candidates.contains(&c) {
                candidates.push(c);
            }
        }

        if let Some(target) = self.current_target() {
            for kind in candidates {
                match ExternalToolLauncher::open_terminal_for_worktree(
                    kind,
                    &self.runtime_snap.workspace,
                    &target,
                ) {
                    Ok(msg) => {
                        push_app_toast(window, cx, "外部终端已打开", msg, AppToastTone::Success);
                        return;
                    }
                    Err(gitnest_core::GitNestError::Workspace(msg))
                        if !msg.contains("未在本机检测到") =>
                    {
                        push_app_toast(window, cx, "外部终端未打开", msg, AppToastTone::Error);
                        return;
                    }
                    Err(gitnest_core::GitNestError::Io(msg)) => {
                        push_app_toast(window, cx, "外部终端未打开", msg, AppToastTone::Error);
                        return;
                    }
                    Err(_) => continue,
                }
            }
        } else {
            let dir = Path::new(worktree_path);
            for kind in candidates {
                if ExternalToolLauncher::open_directory(kind, dir).is_ok() {
                    push_app_toast(
                        window,
                        cx,
                        "外部终端已打开",
                        format!("{} 已在当前目录打开。", kind.label()),
                        AppToastTone::Success,
                    );
                    return;
                }
            }
        }
        push_app_toast(
            window,
            cx,
            "外部终端未打开",
            "未检测到可用的本地终端配置。",
            AppToastTone::Error,
        );
    }
}

fn render_preflight_impacts_section(
    pf: &CommandPreflight,
    ws_paths: &[(String, String)],
    p: GitNestPalette,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(div().font_semibold().text_color(p.text).child("影响范围"))
        .child(
            div()
                .id("pf-impacts-scroll")
                .max_h(px(180.))
                .overflow_y_scrollbar()
                .flex()
                .flex_col()
                .gap_1p5()
                .children(pf.impacts.iter().take(25).map(|imp| {
                    let matched_path = ws_paths
                        .iter()
                        .find(|(name, _)| imp.target_label.contains(name.as_str()))
                        .map(|(_, path)| path.clone());
                    div()
                        .p_2p5()
                        .rounded(px(8.))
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
                                .child(div().text_color(p.muted).child(imp.target_label.clone())),
                        )
                        .when_some(matched_path, |el, path| {
                            el.child(
                                div()
                                    .font_family("Cascadia Code")
                                    .truncate()
                                    .text_color(p.muted)
                                    .child(path),
                            )
                        })
                        .child(div().text_color(p.text_soft).child(imp.detail.clone()))
                })),
        )
}

fn render_preflight_warnings_section(pf: &CommandPreflight, p: GitNestPalette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(div().font_semibold().text_color(p.text).child("提示与风险"))
        .children(pf.warnings.iter().map(|w| {
            let (bg, fg, icon) = match w.severity {
                WarningSeverity::Danger => (p.red_soft, p.red, icon_warning().xsmall()),
                WarningSeverity::Warning => (p.yellow_soft, p.yellow, icon_warning().xsmall()),
                WarningSeverity::Info => (p.blue_soft, p.blue, icon_activity().xsmall()),
            };
            div()
                .p_2p5()
                .rounded(px(7.))
                .bg(bg)
                .flex()
                .items_start()
                .gap_2()
                .text_color(fg)
                .child(div().pt_0p5().child(icon))
                .child(div().flex_1().child(w.message.clone()))
        }))
}

#[cfg(test)]
mod tests {
    use super::{repository_command_dialog_meta, sort_local_branches_for_switcher};
    use gitnest_core::{BranchInfo, GitNestCommand, RepositoryTarget};

    #[test]
    fn sorts_current_branch_first_and_maps_legacy_command_dialog_labels() {
        let branches = vec![
            BranchInfo {
                name: "zeta".into(),
                head_hash: "1".into(),
                ..BranchInfo::default()
            },
            BranchInfo {
                name: "main".into(),
                is_current: true,
                is_merged: true,
                upstream: Some("origin/main".into()),
                head_hash: "2".into(),
                ..BranchInfo::default()
            },
            BranchInfo {
                name: "alpha".into(),
                head_hash: "3".into(),
                ..BranchInfo::default()
            },
        ];
        let sorted = sort_local_branches_for_switcher(&branches, "main");
        let names: Vec<&str> = sorted.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, vec!["main", "alpha", "zeta"]);

        let (title, action, tag) =
            repository_command_dialog_meta(&GitNestCommand::BatchPullFfOnly {
                targets: vec![RepositoryTarget::new("r1", "w1")],
            });
        assert_eq!(title, "Pull");
        assert_eq!(action, "拉取并更新分支");
        assert_eq!(tag, "pull");

        let (sw_title, sw_action, _) =
            repository_command_dialog_meta(&GitNestCommand::SwitchBranch {
                target: RepositoryTarget::new("r1", "w1"),
                branch: "feature/ui-polish".into(),
            });
        assert_eq!(sw_title, "切换分支");
        assert_eq!(sw_action, "切换到 feature/ui-polish");
    }
}
