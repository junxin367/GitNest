use crate::app::{GitNestApp, RepoWorkbenchTab, SettingsSection};
use crate::icons::{icon_branch, icon_lock, icon_repository, icon_sparkles, icon_terminal, icon_worktree};
use crate::theme::{GitNestPalette, THEME_PRESETS, parse_hex_rgb};
use crate::ui_primitives::{
    CONTROL_H_COMPACT, CONTROL_H_REGULAR, flat_bordered_button, flat_ghost_button,
    flat_icon_button, inline_hint_slot, metric_card, style_rect_button, table_header_cell,
    viewport_width_px, win_display_path,
};
use gitnest_core::{
    AppCloseBehavior, DiffDisplayPreference, ExternalTerminalKind, GitFetchMode,
    GitNestCommand, GitPushStrategy, RepositoryTarget, ThemePolarity, WorkspaceWorktree,
};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    input::{Input, Textarea},
    menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem},
    scroll::ScrollableElement as _,
    switch::Switch,
    tag::Tag,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

impl GitNestApp {
    pub fn render_worktrees_tab(
        &self,
        target: &RepositoryTarget,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let snap = &self.runtime_snap;
        let repo_id = target.repository_id.clone();
        let repo_name = snap
            .workspace
            .find_repository(&repo_id)
            .map_or("当前仓库", |r| r.name.as_str())
            .to_string();
        let worktrees: Vec<_> = snap
            .workspace
            .worktrees
            .iter()
            .filter(|w| w.repository_id == repo_id)
            .cloned()
            .collect();
        let total_wt = worktrees.len();
        let prunable_wt = worktrees.iter().filter(|w| w.is_prunable).count();
        let valid_wt = total_wt.saturating_sub(prunable_wt);
        let detached_wt = worktrees.iter().filter(|w| w.branch.is_none()).count();

        let repo_id_create = repo_id.clone();
        let repo_id_prune = repo_id;
        let target_repair = target.clone();
        let selected_targets: Vec<RepositoryTarget> = worktrees
            .iter()
            .filter(|w| !w.is_primary && self.worktree_selected_ids.contains(&w.id))
            .map(|w| RepositoryTarget::new(&w.repository_id, &w.id))
            .collect();
        let sel_count = selected_targets.len();

        div()
            .id("repo-worktrees-scroll")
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
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .min_w(px(220.))
                            .flex_1()
                            .child(
                                div()
                                    .text_2xl()
                                    .font_semibold()
                                    .text_color(cx.theme().foreground)
                                    .child(format!(
                                        "{repo_name} · Worktree 多工作树管理 ({})",
                                        worktrees.len()
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("同一仓库的不同分支可在独立物理目录中并行开发、审阅与构建，互不干扰暂存区。"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                flat_ghost_button("wt-repair", CONTROL_H_COMPACT, true, 1200.0, cx)
                                    .label("修复路径登记 (Repair)")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.request_command_with_preflight(
                                            GitNestCommand::RepairWorktrees {
                                                target: target_repair.clone(),
                                            },
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .when(sel_count > 0, |el| {
                                el.child(
                                    style_rect_button(
                                        Button::new("wt-batch-remove").danger(),
                                        CONTROL_H_COMPACT,
                                        true,
                                        1200.0,
                                    )
                                    .label(format!("批量移除 ({sel_count})"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.request_command_with_preflight(
                                            GitNestCommand::BatchRemoveWorktrees {
                                                targets: selected_targets.clone(),
                                                force: false,
                                            },
                                            window,
                                            cx,
                                        );
                                    })),
                                )
                            })
                            .child(
                                flat_bordered_button("wt-prune", CONTROL_H_COMPACT, true, 1200.0, cx)
                                    .label("清理失效项 (Prune)")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.request_command_with_preflight(
                                            GitNestCommand::BatchPruneWorktrees {
                                                repository_ids: vec![repo_id_prune.clone()],
                                            },
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                style_rect_button(
                                    Button::new("wt-create-new").primary(),
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                )
                                .icon(IconName::Plus)
                                .label("新建关联 Worktree")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_create_worktree_dialog(
                                        repo_id_create.clone(),
                                        window,
                                        cx,
                                    );
                                })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .w_full()
                    .child(metric_card("已登记", total_wt, "当前仓库已登记的工作树", p.purple, p.purple_soft, icon_worktree(), p))
                    .child(metric_card("目录存在", valid_wt, "物理目录有效且可直接切换", p.green, p.green_soft, IconName::Check.into(), p))
                    .child(metric_card("可清理", prunable_wt, "目录已移除可安全执行 Prune", p.red, p.red_soft, IconName::Delete.into(), p))
                    .child(metric_card("游离 HEAD", detached_wt, "未绑定本地分支的工作树", p.yellow, p.yellow_soft, icon_branch(), p)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .rounded(px(12.))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border_soft)
                    .overflow_hidden()
                    .child(
                        div()
                            .h(px(42.))
                            .px_4()
                            .flex()
                            .items_center()
                            .justify_between()
                            .border_b_1()
                            .border_color(p.border_soft)
                            .child(div().text_sm().font_semibold().text_color(p.text).child("已登记 Worktree"))
                            .child(div().text_xs().text_color(p.muted).child(format!("共 {total_wt} 个"))),
                    )
                    .child(
                        div()
                            .p_3()
                            .flex()
                            .flex_col()
                            .gap_2p5()
                            .children(
                                worktrees
                                    .into_iter()
                                    .enumerate()
                                    .map(|(ix, wt)| self.render_worktree_card(ix, &wt, target, cx)),
                            ),
                    ),
            )
    }

    fn render_worktree_card(
        &self,
        ix: usize,
        wt: &WorkspaceWorktree,
        current_target: &RepositoryTarget,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let wt_target = RepositoryTarget::new(&wt.repository_id, &wt.id);
        let is_current = wt.id == current_target.worktree_id;
        let dirty_n = self
            .runtime_snap
            .snapshots
            .get(&wt_target.key())
            .map_or(0, |s| s.total_changes());

        let t_switch = wt_target.clone();
        let t_lock = wt_target.clone();
        let t_remove = wt_target;
        let wt_path_code = wt.path.clone();
        let wt_path_term = wt.path.clone();
        let locked = wt.is_locked;
        let is_primary = wt.is_primary;
        let wt_id_chk = wt.id.clone();
        let wt_checked = self.worktree_selected_ids.contains(&wt.id);
        let t_lock_dlg = t_lock.clone();

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(if is_current {
                cx.theme().primary
            } else {
                cx.theme().border
            })
            .bg(cx.theme().sidebar)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .flex_1()
                    .min_w(px(220.))
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .when(!is_primary, |el| {
                                el.child(
                                    Checkbox::new(("wt-sel", ix))
                                        .checked(wt_checked)
                                        .on_change(cx.listener(move |this, val: &bool, _, cx| {
                                            if *val {
                                                this.worktree_selected_ids.insert(wt_id_chk.clone());
                                            } else {
                                                this.worktree_selected_ids.remove(&wt_id_chk);
                                            }
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(icon_worktree())
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(cx.theme().foreground)
                                    .child(wt.name.clone()),
                            )
                            .when(is_primary, |el| {
                                el.child(Tag::primary().small().outline().child("主工作树"))
                            })
                            .when(is_current, |el| {
                                el.child(Tag::success().small().child("当前正在查看"))
                            })
                            .when(locked, |el| {
                                el.child(Tag::warning().small().child(format!(
                                    "已锁定{}",
                                    wt.lock_reason
                                        .as_deref()
                                        .map(|r| format!(": {r}"))
                                        .unwrap_or_default()
                                )))
                            })
                            .when(wt.is_prunable, |el| {
                                el.child(Tag::danger().small().child("目录缺失 (可 Prune)"))
                            })
                            .when(dirty_n > 0, |el| {
                                el.child(
                                    Tag::warning()
                                        .small()
                                        .outline()
                                        .child(format!("{dirty_n} 项未提交变更")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_x_3()
                            .gap_y_0p5()
                            .min_w_0()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!(
                                "分支: {}",
                                wt.branch.as_deref().unwrap_or("DETACHED HEAD")
                            ))
                            .child(div().truncate().min_w_0().child(format!("路径: {}", win_display_path(&wt.path)))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .flex_shrink_0()
                    .items_center()
                    .gap_1p5()
                    .when(!is_current, |el| {
                        el.child(
                            flat_bordered_button(("wt-activate", ix), CONTROL_H_COMPACT, true, 1200.0, cx)
                                .label("切换至此树")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.activate_repository_target(t_switch.clone(), window, cx);
                                })),
                        )
                    })
                    .child({
                        let ed = self.preferred_editor_kind();
                        flat_ghost_button(("wt-open-code", ix), CONTROL_H_COMPACT, true, 1200.0, cx)
                            .icon(IconName::ExternalLink)
                            .label(ed.label())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.launch_external_tool(ed, &wt_path_code, window, cx);
                            }))
                    })
                    .child(
                        flat_ghost_button(("wt-open-term", ix), CONTROL_H_COMPACT, true, 1200.0, cx)
                            .icon(icon_terminal())
                            .label("终端")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.launch_preferred_terminal(&wt_path_term, window, cx);
                            })),
                    )
                    .when(!is_primary, |el| {
                        el.child(
                            flat_bordered_button(("wt-toggle-lock", ix), CONTROL_H_COMPACT, true, 1200.0, cx)
                                .icon(icon_lock().xsmall())
                                .label(if locked { "解锁" } else { "锁定" })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if locked {
                                        this.request_command_with_preflight(
                                            GitNestCommand::UnlockWorktree {
                                                target: t_lock.clone(),
                                            },
                                            window,
                                            cx,
                                        );
                                    } else {
                                        this.open_lock_worktree_dialog(
                                            t_lock_dlg.clone(),
                                            window,
                                            cx,
                                        );
                                    }
                                })),
                        )
                        .child(
                            style_rect_button(
                                Button::new(("wt-remove", ix)).danger(),
                                CONTROL_H_COMPACT,
                                true,
                                1200.0,
                            )
                            .icon(IconName::Delete)
                            .label("移除")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.request_command_with_preflight(
                                    GitNestCommand::RemoveWorktree {
                                        target: t_remove.clone(),
                                        force: dirty_n > 0,
                                    },
                                    window,
                                    cx,
                                );
                            })),
                        )
                    }),
            )
    }

    pub fn render_branches_and_stashes_tab(
        &self,
        target: &RepositoryTarget,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        div()
            .flex()
            .flex_col()
            .size_full()
            .p_5()
            .bg(p.canvas)
            .overflow_hidden()
            .child(self.render_branches_pane(target, cx))
    }

    fn render_branches_pane(
        &self,
        target: &RepositoryTarget,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let t_new_branch = target.clone();
        let local_n = self.branches.iter().filter(|b| !b.is_remote).count();
        let remote_n = self.branches.len().saturating_sub(local_n);
        let stash_n = self.stashes.len();
        div()
            .flex()
            .flex_col()
            .size_full()
            .rounded(px(12.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border_soft)
            .overflow_hidden()
            .child(
                div()
                    .h(px(44.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .border_b_1()
                    .border_color(p.border_soft)
                    .bg(p.surface)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().text_color(p.accent).child(icon_branch().xsmall()))
                            .child(div().text_sm().font_semibold().text_color(p.text).child("分支管理"))
                            .child(div().text_xs().text_color(p.muted).child(format!("本地 {local_n} 条 · 远程 {remote_n} 条"))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child({
                                let t_stash = target.clone();
                                flat_bordered_button("br-jump-stash", CONTROL_H_COMPACT, true, 1200.0, cx)
                                    .icon(IconName::Inbox)
                                    .label(format!("储藏 ({stash_n})"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.switch_repo_tab(
                                            RepoWorkbenchTab::Changes,
                                            t_stash.clone(),
                                            window,
                                            cx,
                                        );
                                        this.changes_stash_mode = true;
                                        cx.notify();
                                    }))
                            })
                            .child({
                                let t_mgmt = target.clone();
                                flat_bordered_button(
                                    "br-open-mgmt",
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                    cx,
                                )
                                .label("远端/标签")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_repository_management_dialog(
                                        t_mgmt.clone(),
                                        window,
                                        cx,
                                    );
                                }))
                            })
                            .child(
                                style_rect_button(
                                    Button::new("br-create-btn").primary(),
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                )
                                .icon(IconName::Plus)
                                .label("新建分支")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_create_branch_dialog(
                                        t_new_branch.clone(),
                                        None,
                                        window,
                                        cx,
                                    );
                                })),
                            ),
                    ),
            )
            .child(
                div()
                    .px_4()
                    .border_b_1()
                    .border_color(p.border_soft)
                    .bg(p.surface)
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().w(px(210.)).flex_shrink_0().child(table_header_cell("分支", p)))
                    .child(div().w(px(72.)).flex_shrink_0().child(table_header_cell("类型", p)))
                    .child(div().w(px(156.)).flex_shrink_0().child(table_header_cell("上游", p)))
                    .child(div().w(px(96.)).flex_shrink_0().child(table_header_cell("同步", p)))
                    .child(div().flex_1().min_w_0().child(table_header_cell("最近提交", p)))
                    .child(div().w(px(108.)).flex_shrink_0().child(table_header_cell("操作", p))),
            )
            .child(
                div()
                    .id("branches-list-scroll")
                    .flex_1()
                    .flex()
                    .flex_col()
                    .overflow_y_scrollbar()
                    .children(self.branches.iter().enumerate().map(|(ix, br)| {
                        let (name_sw, name_del, name_ctx) = (br.name.clone(), br.name.clone(), br.name.clone());
                        let (is_remote, is_cur) = (br.is_remote, br.is_current);
                        let (t_sw, t_del, t_ctx) = (target.clone(), target.clone(), target.clone());
                        let entity = cx.entity().clone();
                        let upstream_txt = br.upstream.clone().unwrap_or_else(|| "—".into());
                        let sync_txt = if br.ahead == 0 && br.behind == 0 {
                            if br.upstream.is_some() { "已同步".into() } else { "—".into() }
                        } else {
                            format!("↑{} ↓{}", br.ahead, br.behind)
                        };
                        let note_txt = br
                            .checked_out_worktree_path
                            .as_deref()
                            .map(|w| format!("检出于 {}", win_display_path(w)))
                            .unwrap_or_else(|| br.subject.clone());

                        div()
                            .id(("br-row-item", ix))
                            .min_h(px(40.))
                            .px_4()
                            .py_1p5()
                            .flex()
                            .items_center()
                            .gap_3()
                            .border_b_1()
                            .border_color(p.border_soft)
                            .bg(if br.is_current { p.accent_soft } else { p.surface })
                            .when(!br.is_current, |el| el.hover(|s| s.bg(p.surface_hover)))
                            .context_menu(move |menu, _, _| {
                                build_branch_context_menu(menu, entity.clone(), t_ctx.clone(), name_ctx.clone(), is_remote, is_cur)
                            })
                            .child(
                                div()
                                    .w(px(210.))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .overflow_hidden()
                                    .child(div().text_color(if is_cur { p.accent } else { p.muted }).child(icon_branch().xsmall()))
                                    .child(div().text_xs().font_semibold().truncate().text_color(p.text).child(br.name.clone()))
                                    .when(is_cur, |el| el.child(Tag::primary().small().child("当前"))),
                            )
                            .child(
                                div().w(px(72.)).flex_shrink_0().child(if is_remote {
                                    Tag::secondary().small().outline().child("远程")
                                } else {
                                    Tag::info().small().outline().child("本地")
                                }),
                            )
                            .child(div().w(px(156.)).flex_shrink_0().text_xs().truncate().text_color(p.text_soft).child(upstream_txt))
                            .child(div().w(px(96.)).flex_shrink_0().font_family("Cascadia Code").text_xs().text_color(if br.ahead > 0 || br.behind > 0 { p.accent } else { p.muted }).child(sync_txt))
                            .child(div().flex_1().min_w_0().text_xs().truncate().text_color(p.muted).child(note_txt))
                            .child(
                                div()
                                    .w(px(108.))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .when(!is_cur && !is_remote, |el| {
                                        let occupied = br.checked_out_worktree_path.is_some();
                                        let tip = br.checked_out_worktree_path.as_deref().map(|w| format!("已在另一工作树检出：{}", win_display_path(w))).unwrap_or_else(|| "切换到此本地分支".into());
                                        el.child(
                                            flat_bordered_button(("br-sw", ix), CONTROL_H_COMPACT, true, 1200.0, cx)
                                                .label("切换")
                                                .disabled(occupied)
                                                .tooltip(tip)
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.request_command_with_preflight(GitNestCommand::SwitchBranch { target: t_sw.clone(), branch: name_sw.clone() }, window, cx);
                                                })),
                                        )
                                        .child(
                                            flat_icon_button(("br-del", ix), CONTROL_H_COMPACT, false, cx)
                                                .text_color(p.red)
                                                .icon(IconName::Delete)
                                                .disabled(occupied)
                                                .tooltip(if occupied { "无法删除已在另一工作树检出的分支" } else { "删除此本地分支" })
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.request_command_with_preflight(GitNestCommand::DeleteBranch { target: t_del.clone(), branch: name_del.clone(), force: false }, window, cx);
                                                })),
                                        )
                                    }),
                            )
                    })),
            )
    }


    /// 对齐原版 `ApplicationSettingsPage.tsx`：左侧五分区导航 + 右侧对应设置卡片
    pub fn render_settings_view(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let compact_nav = viewport_width_px(window) <= 760.0;
        let p = GitNestPalette::from_cx(cx);
        let section = self.settings_section;
        let blocked_reason = self.runtime_snap.settings_write_blocked.clone();
        let is_blocked = blocked_reason.is_some();

        let sections = [
            (
                SettingsSection::General,
                "通用",
                "应用行为与偏好",
                IconName::Settings.into(),
            ),
            (
                SettingsSection::Appearance,
                "主题设置",
                "外观与颜色",
                icon_sparkles(),
            ),
            (
                SettingsSection::Ai,
                "AI 提交信息",
                "生成提交信息",
                icon_sparkles(),
            ),
            (
                SettingsSection::Git,
                "Git",
                "运行环境与同步策略",
                icon_branch(),
            ),
            (
                SettingsSection::Account,
                "账号与认证",
                "系统 Git 凭据",
                icon_repository(),
            ),
        ];

        div()
            .id("app-settings-shell")
            .flex()
            .when(compact_nav, |el| el.flex_col())
            .size_full()
            .bg(p.canvas)
            .overflow_hidden()
            .child(
                div()
                    .when(!compact_nav, |el| el.w(px(248.)).h_full())
                    .when(compact_nav, |el| el.w_full())
                    .flex_shrink_0()
                    .p_5()
                    .gap_3()
                    .flex()
                    .flex_col()
                    .bg(p.canvas)
                    .child(div().text_2xl().font_semibold().text_color(p.text).child("设置"))
                    .child(
                        div()
                            .p_2()
                            .gap_1()
                            .rounded(px(14.))
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.border_soft)
                            .flex()
                            .when(!compact_nav, |el| el.flex_col())
                            .when(compact_nav, |el| el.flex_wrap())
                            .child(div().px_2().py_1().text_xs().font_semibold().text_color(p.muted).child("GitNest"))
                    .children(sections.into_iter().enumerate().map(
                        |(ix, (sec, title, subtitle, icon))| {
                            let active = section == sec;
                            div()
                                .id(("settings-nav", ix))
                                .px_2p5()
                                .py_2()
                                .rounded(px(8.))
                                .cursor_pointer()
                                .bg(if active {
                                    p.accent_soft
                                } else {
                                    gpui_kit::transparent_black()
                                })
                                .border_1()
                                .border_color(if active {
                                    p.accent.opacity(0.35)
                                } else {
                                    gpui_kit::transparent_black()
                                })
                                .when(!active, |el| el.hover(|s| s.bg(p.surface_hover)))
                                .flex()
                                .items_center()
                                .gap_2()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.navigate_to_settings_section(sec, cx);
                                }))
                                .child(
                                    div()
                                        .text_color(if active { p.accent } else { p.muted })
                                        .child(icon.xsmall()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_medium()
                                                .text_color(p.text)
                                                .child(title),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .truncate()
                                                .text_color(p.muted)
                                                .child(subtitle),
                                        ),
                                )
                        },
                    )),
                    ),
            )
            .child(
                div()
                    .id("app-settings-scroll")
                    .flex_1()
                    .h_full()
                    .p_6()
                    .gap_4()
                    .flex()
                    .flex_col()
                    .overflow_y_scrollbar()
                    .when_some(blocked_reason, |el, reason| {
                        el.child(
                            div()
                                .max_w(px(760.))
                                .p_3()
                                .rounded(px(8.))
                                .bg(p.red_soft)
                                .border_1()
                                .border_color(p.red.opacity(0.35))
                                .text_color(p.red)
                                .text_xs()
                                .child(reason),
                        )
                    })
                    .child(match section {
                        SettingsSection::General => {
                            self.render_settings_general_section(p, cx).into_any_element()
                        }
                        SettingsSection::Appearance => {
                            self.render_settings_appearance_section(p, cx).into_any_element()
                        }
                        SettingsSection::Ai => {
                            self.render_settings_ai_section(is_blocked, p, cx).into_any_element()
                        }
                        SettingsSection::Git => {
                            self.render_settings_git_section(p, cx).into_any_element()
                        }
                        SettingsSection::Account => {
                            self.render_settings_account_section(p, cx).into_any_element()
                        }
                    }),
            )
    }

    fn render_settings_general_section(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let settings = &self.runtime_snap.settings;
        let restore_view = settings.general.restore_last_view;
        let close_to_tray = settings.general.close_behavior == AppCloseBehavior::Tray;
        let pref_term = settings.general.default_terminal_kind;

        div()
            .flex()
            .flex_col()
            .max_w(px(760.))
            .gap_4()
            .child(settings_section_header("通用", "应用启动、窗口关闭行为与默认外部终端。", p))
            .child(
                settings_card("应用行为", p)
                    .child(settings_toggle_row(
                        "启动时恢复上次打开的视图与标签页",
                        "sw-restore-view",
                        restore_view,
                        p,
                        cx.listener(|this, checked: &bool, _, cx| {
                            let mut next = this.runtime_snap.settings.clone();
                            next.general.restore_last_view = *checked;
                            let _ = this.runtime.update_settings(next, None);
                            this.sync_from_runtime(cx);
                        }),
                    ))
                    .child(settings_toggle_row(
                        "关闭主窗口时最小化到托盘",
                        "sw-close-tray",
                        close_to_tray,
                        p,
                        cx.listener(|this, checked: &bool, _, cx| {
                            let mut next = this.runtime_snap.settings.clone();
                            next.general.close_behavior = if *checked {
                                AppCloseBehavior::Tray
                            } else {
                                AppCloseBehavior::Quit
                            };
                            let _ = this.runtime.update_settings(next, None);
                            this.sync_from_runtime(cx);
                        }),
                    )),
            )
            .child(
                settings_card("默认终端", p)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(div().text_xs().text_color(p.text_soft).child("首选外部终端程序"))
                            .child(
                                div().flex().flex_wrap().items_center().gap_1().children(
                                    [
                                        (None, "自动优选"),
                                        (Some(ExternalTerminalKind::WindowsTerminal), "Windows Terminal"),
                                        (Some(ExternalTerminalKind::PowerShell), "PowerShell"),
                                        (Some(ExternalTerminalKind::GitBash), "Git Bash"),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(ix, (kind_opt, label))| {
                                        let active = pref_term == kind_opt;
                                        let btn = if active {
                                            style_rect_button(
                                                Button::new(("pref-term", ix)).primary(),
                                                CONTROL_H_COMPACT,
                                                true,
                                                1200.0,
                                            )
                                        } else {
                                            flat_bordered_button(
                                                ("pref-term", ix),
                                                CONTROL_H_COMPACT,
                                                true,
                                                1200.0,
                                                cx,
                                            )
                                        };
                                        btn.label(label)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let mut next = this.runtime_snap.settings.clone();
                                                next.general.default_terminal_kind = kind_opt;
                                                let _ = this.runtime.update_settings(next, None);
                                                this.sync_from_runtime(cx);
                                            }))
                                    }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1p5()
                            .pt_1()
                            .children(self.discovered_tools.iter().map(|t| {
                                Tag::secondary().small().child(t.kind.label())
                            })),
                    ),
            )
            .child(
                settings_card("当前偏好", p).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(200.))
                                .p_3()
                                .rounded(px(8.))
                                .bg(p.canvas)
                                .border_1()
                                .border_color(p.border_soft)
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .text_xs()
                                .child(div().font_semibold().text_color(p.accent).child("差异查看"))
                                .child(
                                    div()
                                        .flex()
                                        .justify_between()
                                        .child(div().text_color(p.muted).child("Diff 布局"))
                                        .child(div().text_color(p.text).child(
                                            if settings.diff.layout == DiffDisplayPreference::Split {
                                                "双栏"
                                            } else {
                                                "统一"
                                            },
                                        )),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .justify_between()
                                        .child(div().text_color(p.muted).child("自动换行"))
                                        .child(div().text_color(p.text).child(
                                            if settings.diff.wrap { "开启" } else { "关闭" },
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(200.))
                                .p_3()
                                .rounded(px(8.))
                                .bg(p.canvas)
                                .border_1()
                                .border_color(p.border_soft)
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .text_xs()
                                .child(div().font_semibold().text_color(p.accent).child("提交体验"))
                                .child(
                                    div()
                                        .flex()
                                        .justify_between()
                                        .child(div().text_color(p.muted).child("提交区域高度"))
                                        .child(div().text_color(p.text).child(format!(
                                            "{}px",
                                            settings.diff.commit_panel_height
                                        ))),
                                ),
                        ),
                ),
            )
    }

    fn render_settings_appearance_section(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let settings = &self.runtime_snap.settings;
        let is_dark = settings.appearance.theme != ThemePolarity::Light;
        let is_split = settings.diff.layout == DiffDisplayPreference::Split;
        let soft_wrap = settings.diff.wrap;
        let cur_ui = settings.appearance.ui_color.clone();
        let cur_bg = settings.appearance.background_color.clone();

        div()
            .flex()
            .flex_col()
            .max_w(px(760.))
            .gap_4()
            .child(settings_section_header("主题设置", "完整内置 12 套主题预设与自定义主色/背景色。", p))
            .child(
                settings_card("主题预设 (12 套)", p).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .children(THEME_PRESETS.iter().enumerate().map(|(ix, preset)| {
                            let active = cur_ui.as_deref() == Some(preset.accent_hex)
                                && cur_bg.as_deref() == Some(preset.bg_hex)
                                || (cur_ui.is_none()
                                    && cur_bg.is_none()
                                    && ((preset.id == "default-dark" && is_dark)
                                        || (preset.id == "default-light" && !is_dark)));
                            let swatch_bg = parse_hex_rgb(preset.bg_hex)
                                .map(|(r, g, b)| rgb(((r as u32) << 16) | ((g as u32) << 8) | (b as u32)).into())
                                .unwrap_or(p.canvas);
                            let swatch_ac = parse_hex_rgb(preset.accent_hex)
                                .map(|(r, g, b)| rgb(((r as u32) << 16) | ((g as u32) << 8) | (b as u32)).into())
                                .unwrap_or(p.accent);
                            let swatch_txt = parse_hex_rgb(preset.text_hex)
                                .map(|(r, g, b)| rgb(((r as u32) << 16) | ((g as u32) << 8) | (b as u32)).into())
                                .unwrap_or(p.text);
                            let p_mode = preset.mode;
                            let p_name = preset.name;
                            let p_accent = preset.accent_hex;
                            let p_bg = preset.bg_hex;
                            div()
                                .id(("theme-preset", ix))
                                .w(px(164.))
                                .p_2p5()
                                .rounded(px(8.))
                                .cursor_pointer()
                                .bg(swatch_bg)
                                .border_1()
                                .border_color(if active { swatch_ac } else { p.border_soft })
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.apply_theme_preset(p_mode, p_name, p_accent, p_bg, window, cx);
                                }))
                                .child(
                                    div()
                                        .h(px(38.))
                                        .p_1p5()
                                        .rounded(px(6.))
                                        .bg(swatch_txt.opacity(0.06))
                                        .border_1()
                                        .border_color(swatch_txt.opacity(0.12))
                                        .flex()
                                        .gap_1p5()
                                        .child(div().w(px(18.)).h_full().rounded(px(3.)).bg(swatch_txt.opacity(0.14)))
                                        .child(
                                            div()
                                                .flex_1()
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .child(div().h(px(7.)).w(px(46.)).rounded(px(3.)).bg(swatch_ac))
                                                .child(div().flex_1().rounded(px(3.)).bg(swatch_txt.opacity(0.1))),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(div().text_xs().font_semibold().text_color(swatch_txt).child(p_name))
                                        .child(div().w(px(12.)).h(px(12.)).rounded(px(999.)).bg(swatch_ac)),
                                )
                                .child(div().text_xs().text_color(swatch_txt).opacity(0.7).child(format!("{p_accent} / {p_bg}")))
                        })),
                ),
            )
            .child(
                settings_card("自定义颜色 (HEX)", p)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .child(
                                        Input::new(&self.settings_ui_color_input)
                                            .h(px(CONTROL_H_REGULAR)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .child(
                                        Input::new(&self.settings_bg_color_input)
                                            .h(px(CONTROL_H_REGULAR)),
                                    ),
                            )
                            .child(
                                flat_bordered_button(
                                    "reset-custom-colors",
                                    CONTROL_H_REGULAR,
                                    false,
                                    1200.0,
                                    cx,
                                )
                                .label("重置")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.reset_custom_theme_colors(window, cx);
                                })),
                            )
                            .child(
                                style_rect_button(
                                    Button::new("apply-custom-colors").primary(),
                                    CONTROL_H_REGULAR,
                                    false,
                                    1200.0,
                                )
                                .label("应用颜色")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.apply_custom_theme_colors(cx);
                                })),
                            ),
                    ),
            )
            .child(
                settings_card("Diff 显示偏好", p)
                    .child(settings_toggle_row(
                        "独立 Diff 查看器默认使用并排双栏 (Split Mode)",
                        "sw-split-diff",
                        is_split,
                        p,
                        cx.listener(|this, checked: &bool, _, cx| {
                            let layout = if *checked {
                                DiffDisplayPreference::Split
                            } else {
                                DiffDisplayPreference::Unified
                            };
                            this.set_diff_layout_preference(layout, cx);
                        }),
                    ))
                    .child(settings_toggle_row(
                        "代码差异自动软换行 (Soft Wrap)",
                        "sw-soft-wrap",
                        soft_wrap,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.toggle_diff_soft_wrap(cx);
                        }),
                    )),
            )
    }

    fn render_settings_ai_section(
        &self,
        is_blocked: bool,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let settings = &self.runtime_snap.settings;
        let ai_enabled = settings.ai.enabled;
        let has_key_ref = settings.ai.api_key_credential_ref.is_some();
        let key_visible = self.settings_ai_key_visible;
        let testing = self.ai_test_busy;

        div()
            .flex()
            .flex_col()
            .max_w(px(760.))
            .gap_4()
            .child(settings_section_header(
                "AI 提交信息",
                "兼容 OpenAI Chat Completions，API Key 使用 Windows DPAPI 加密保存。",
                p,
            ))
            .child(
                settings_card("服务配置与提示词", p)
                    .child(settings_toggle_row(
                        "启用 AI 生成提交信息",
                        "sw-ai-enable",
                        ai_enabled,
                        p,
                        cx.listener(|this, checked: &bool, _, cx| {
                            let mut next = this.runtime_snap.settings.clone();
                            next.ai.enabled = *checked;
                            let _ = this.runtime.update_settings(next, None);
                            this.sync_from_runtime(cx);
                        }),
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(220.))
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().text_xs().text_color(p.text_soft).child("API URL"))
                                    .child(Input::new(&self.settings_ai_url_input).h(px(CONTROL_H_REGULAR))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(180.))
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().text_xs().text_color(p.text_soft).child("模型"))
                                    .child(Input::new(&self.settings_ai_model_input).h(px(CONTROL_H_REGULAR))),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(p.text_soft).child("API Key"))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div().flex_1().child(
                                            Input::new(&self.settings_ai_key_input)
                                                .h(px(CONTROL_H_REGULAR)),
                                        ),
                                    )
                                    .child(
                                        flat_bordered_button(
                                            "settings-toggle-ai-key",
                                            CONTROL_H_REGULAR,
                                            false,
                                            1200.0,
                                            cx,
                                        )
                                        .label(if key_visible { "隐藏" } else { "显示" })
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.toggle_ai_key_visibility(window, cx);
                                        })),
                                    )
                                    .when(has_key_ref, |el| {
                                        el.child(
                                            style_rect_button(
                                                Button::new("settings-clear-ai-key").danger(),
                                                CONTROL_H_REGULAR,
                                                false,
                                                1200.0,
                                            )
                                            .disabled(is_blocked)
                                            .tooltip(if is_blocked {
                                                "当前存在未解决阻断项，暂不可清除"
                                            } else {
                                                "永久清除本地 DPAPI 保存的 AI API Key"
                                            })
                                            .label("清除已保存 Key")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.confirm_clear_ai_api_key(window, cx);
                                            })),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child("Key 将通过 Windows 安全存储加密保存，不会写入 app-settings.json。"),
                            ),
                    )
                    .child({
                        let (hint_msg, hint_color) = match &self.ai_test_result {
                            Some((true, msg)) => (Some(SharedString::from(msg.clone())), p.green),
                            Some((false, msg)) => (Some(SharedString::from(msg.clone())), p.red),
                            None => (None, p.muted),
                        };
                        inline_hint_slot(hint_msg, hint_color)
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(p.text_soft).child("提交信息提示词"))
                            .child(Textarea::new(&self.settings_ai_prompt_input).h(px(110.)).small()),
                    )
                    .child(
                        div()
                            .pt_1()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child("可填写基础地址或完整的 /chat/completions 地址。"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        flat_bordered_button("settings-ai-test", CONTROL_H_REGULAR, false, 1200.0, cx)
                                            .loading(testing)
                                            .label("测试连接")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.test_ai_connection_async(window, cx);
                                            })),
                                    )
                                    .child(
                                        style_rect_button(
                                            Button::new("settings-save-btn").primary(),
                                            CONTROL_H_REGULAR,
                                            false,
                                            1200.0,
                                        )
                                        .icon(IconName::Check)
                                        .disabled(is_blocked)
                                        .tooltip(if is_blocked {
                                            "当前设置文件存在损坏阻断，请先修复后保存"
                                        } else {
                                            "保存 AI 提交信息配置"
                                        })
                                        .label("保存 AI 设置")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.save_settings_form(window, cx);
                                        })),
                                    ),
                            ),
                    ),
            )
    }

    fn render_settings_git_section(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let settings = &self.runtime_snap.settings;
        let git_ver = self
            .runtime_snap
            .git_version
            .clone()
            .unwrap_or_else(|| "未检测到版本".into());
        let prune = settings.git.prune_on_fetch;
        let auto_fetch = settings.git.auto_fetch;
        let fetch_startup = settings.git.fetch_mode == GitFetchMode::Startup;
        let push_rebase = settings.git.push_strategy == GitPushStrategy::Rebase;

        div()
            .flex()
            .flex_col()
            .max_w(px(760.))
            .gap_4()
            .child(settings_section_header("Git", "运行环境检测、远程检查与推送策略。", p))
            .child(
                settings_card("Git 运行环境", p).child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .text_xs()
                        .child(div().text_color(p.muted).child("本机 Git 版本"))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().font_medium().text_color(p.text).child(format!("Git {git_ver}")))
                                .child(if self.runtime_snap.git_version.is_some() {
                                    Tag::success().small().child("可用")
                                } else {
                                    Tag::danger().small().child("未检测到")
                                }),
                        ),
                ),
            )
            .child(
                settings_card("远程检查策略", p)
                    .child(settings_toggle_row(
                        "允许自动远程检查 (Auto Fetch)",
                        "sw-auto-fetch",
                        auto_fetch,
                        p,
                        cx.listener(|this, checked: &bool, _, cx| {
                            let mut next = this.runtime_snap.settings.clone();
                            next.git.auto_fetch = *checked;
                            let _ = this.runtime.update_settings(next, None);
                            this.sync_from_runtime(cx);
                        }),
                    ))
                    .child(settings_toggle_row(
                        "启动时执行一次后台 Fetch",
                        "sw-fetch-startup",
                        fetch_startup,
                        p,
                        cx.listener(|this, checked: &bool, _, cx| {
                            let mut next = this.runtime_snap.settings.clone();
                            next.git.fetch_mode = if *checked {
                                GitFetchMode::Startup
                            } else {
                                GitFetchMode::Manual
                            };
                            let _ = this.runtime.update_settings(next, None);
                            this.sync_from_runtime(cx);
                        }),
                    ))
                    .child(settings_toggle_row(
                        "Fetch 时自动清理失效远程跟踪引用 (--prune)",
                        "sw-prune-fetch",
                        prune,
                        p,
                        cx.listener(|this, checked: &bool, _, cx| {
                            let mut next = this.runtime_snap.settings.clone();
                            next.git.prune_on_fetch = *checked;
                            let _ = this.runtime.update_settings(next, None);
                            this.sync_from_runtime(cx);
                        }),
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .child(div().text_color(p.text_soft).child("后台定时检查间隔（分钟）"))
                            .child(
                                div().flex().items_center().gap_1().children(
                                    [5u32, 10, 15, 30, 60].into_iter().map(|mins| {
                                        let active = settings.git.auto_fetch_interval_minutes == mins;
                                        let btn = if active {
                                            style_rect_button(
                                                Button::new(("af-int", mins as usize)).primary(),
                                                CONTROL_H_COMPACT,
                                                true,
                                                1200.0,
                                            )
                                        } else {
                                            flat_bordered_button(
                                                ("af-int", mins as usize),
                                                CONTROL_H_COMPACT,
                                                true,
                                                1200.0,
                                                cx,
                                            )
                                        };
                                        btn.label(format!("{mins}m")).on_click(cx.listener(
                                            move |this, _, _, cx| {
                                                let mut next = this.runtime_snap.settings.clone();
                                                next.git.auto_fetch_interval_minutes = mins;
                                                let _ = this.runtime.update_settings(next, None);
                                                this.sync_from_runtime(cx);
                                            },
                                        ))
                                    }),
                                ),
                            ),
                    ),
            )
            .child(
                settings_card("Push 同步策略", p).child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_xs().text_color(p.text_soft).child("推送前远端有新提交时策略"))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    if push_rebase {
                                        style_rect_button(
                                            Button::new("git-strat-rebase").primary(),
                                            CONTROL_H_COMPACT,
                                            true,
                                            1200.0,
                                        )
                                    } else {
                                        flat_bordered_button(
                                            "git-strat-rebase",
                                            CONTROL_H_COMPACT,
                                            true,
                                            1200.0,
                                            cx,
                                        )
                                    }
                                    .label("Rebase")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let mut next = this.runtime_snap.settings.clone();
                                        next.git.push_strategy = GitPushStrategy::Rebase;
                                        let _ = this.runtime.update_settings(next, None);
                                        this.sync_from_runtime(cx);
                                    })),
                                )
                                .child(
                                    if !push_rebase {
                                        style_rect_button(
                                            Button::new("git-strat-merge").primary(),
                                            CONTROL_H_COMPACT,
                                            true,
                                            1200.0,
                                        )
                                    } else {
                                        flat_bordered_button(
                                            "git-strat-merge",
                                            CONTROL_H_COMPACT,
                                            true,
                                            1200.0,
                                            cx,
                                        )
                                    }
                                    .label("Merge")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let mut next = this.runtime_snap.settings.clone();
                                        next.git.push_strategy = GitPushStrategy::Merge;
                                        let _ = this.runtime.update_settings(next, None);
                                        this.sync_from_runtime(cx);
                                    })),
                                ),
                        ),
                ),
            )
    }

    fn render_settings_account_section(
        &self,
        p: GitNestPalette,
        _cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let data_root = self
            .runtime
            .storage()
            .registry()
            .root
            .to_string_lossy()
            .into_owned();
        let (user_name, user_email, cred_helpers, ssh_agent, ssh_config) =
            read_local_git_auth_summary();

        div()
            .flex()
            .flex_col()
            .max_w(px(760.))
            .gap_4()
            .child(settings_section_header(
                "账号与认证",
                "GitNest 不托管远程账号密码，直接复用本机系统 Git 认证链。",
                p,
            ))
            .child(
                settings_card("系统 Git 认证", p)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2p5()
                            .children(
                                [
                                    ("默认用户名", user_name),
                                    ("默认邮箱", user_email),
                                    ("Credential Helpers", cred_helpers),
                                    ("SSH Agent", ssh_agent),
                                    (".ssh/config", ssh_config),
                                    ("全局 Git 配置", "保持不变".to_string()),
                                ]
                                .into_iter()
                                .map(|(label, val)| {
                                    div()
                                        .w(px(210.))
                                        .flex_grow(1.0)
                                        .p_3()
                                        .rounded(px(8.))
                                        .bg(p.canvas)
                                        .border_1()
                                        .border_color(p.border_soft)
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(div().text_xs().text_color(p.muted).child(label))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .truncate()
                                                .text_color(p.text)
                                                .child(val),
                                        )
                                }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .text_xs()
                            .child(div().flex_shrink_0().text_color(p.muted).child("本地持久化数据目录"))
                            .child(div().truncate().text_color(p.text_soft).child(data_root)),
                    ),
            )
    }
}

fn read_local_git_auth_summary() -> (String, String, String, String, String) {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(std::path::PathBuf::from);
    let mut name = String::new();
    let mut email = String::new();
    let mut helper_count = 0usize;
    let mut ssh_cfg = "未检测".to_string();

    let mut scan_config = |path: &std::path::Path| {
        if let Ok(content) = std::fs::read_to_string(path) {
            let mut section = String::new();
            for raw in content.lines() {
                let line = raw.trim();
                if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                    continue;
                }
                if line.starts_with('[') && line.ends_with(']') {
                    section = line[1..line.len() - 1].trim().to_lowercase();
                    continue;
                }
                if let Some((k, v)) = line.split_once('=') {
                    let key = k.trim().to_lowercase();
                    let val = v.trim();
                    if section == "user" && key == "name" && !val.is_empty() && name.is_empty() {
                        name = val.to_string();
                    } else if section == "user" && key == "email" && !val.is_empty() && email.is_empty() {
                        email = val.to_string();
                    } else if section.starts_with("credential") && key == "helper" && !val.is_empty() {
                        helper_count += 1;
                    }
                }
            }
        }
    };

    if let Some(h) = home {
        if h.join(".ssh").join("config").is_file() {
            ssh_cfg = "已检测".to_string();
        }
        scan_config(&h.join(".gitconfig"));
    }
    #[cfg(windows)]
    {
        for sys_cfg in [
            r"C:\Program Files\Git\etc\gitconfig",
            r"C:\Program Files\Git\mingw64\etc\gitconfig",
        ] {
            let p = std::path::Path::new(sys_cfg);
            if p.is_file() {
                scan_config(p);
                break;
            }
        }
    }

    let ssh_agent = if std::env::var_os("SSH_AUTH_SOCK").is_some() {
        "已连接"
    } else {
        "由系统按需使用"
    }
    .to_string();
    (
        if name.is_empty() { "未设置".into() } else { name },
        if email.is_empty() { "未设置".into() } else { email },
        format!("{helper_count} 个"),
        ssh_agent,
        ssh_cfg,
    )
}

fn settings_section_header(title: &'static str, subtitle: &'static str, p: GitNestPalette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_0p5()
        .child(div().text_lg().font_semibold().text_color(p.text).child(title))
        .child(div().text_xs().text_color(p.muted).child(subtitle))
}

fn settings_card(title: &'static str, p: GitNestPalette) -> Div {
    div()
        .flex()
        .flex_col()
        .p_4()
        .gap_3()
        .rounded(px(10.))
        .border_1()
        .border_color(p.border_soft)
        .bg(p.surface)
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(p.text)
                .child(title),
        )
}

fn settings_toggle_row(
    label: &'static str,
    switch_id: &'static str,
    checked: bool,
    p: GitNestPalette,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(div().text_xs().text_color(p.text_soft).child(label))
        .child(Switch::new(switch_id).checked(checked).on_change(on_change))
}

fn build_branch_context_menu(
    mut menu: PopupMenu,
    entity: Entity<GitNestApp>,
    t_ctx: RepositoryTarget,
    name_ctx: String,
    is_remote: bool,
    is_cur: bool,
) -> PopupMenu {
    let (e_ren, e_fd, e_up, e_mg, e_rb, e_dr) = (
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity,
    );
    let (t1, t2, t3, t4, t5, t6) = (
        t_ctx.clone(),
        t_ctx.clone(),
        t_ctx.clone(),
        t_ctx.clone(),
        t_ctx.clone(),
        t_ctx,
    );
    let (n1, n2, n3, n4, n5, n6) = (
        name_ctx.clone(),
        name_ctx.clone(),
        name_ctx.clone(),
        name_ctx.clone(),
        name_ctx.clone(),
        name_ctx,
    );
    if !is_remote {
        menu = menu
            .item(PopupMenuItem::new("重命名本地分支...").on_click(move |_, window, cx| {
                e_ren.update(cx, |app, cx| {
                    app.open_rename_branch_dialog(t1.clone(), n1.clone(), window, cx);
                });
            }))
            .item(PopupMenuItem::new("设置上游跟踪分支...").on_click(move |_, window, cx| {
                e_up.update(cx, |app, cx| {
                    app.open_set_upstream_dialog(t3.clone(), n3.clone(), window, cx);
                });
            }));
    }
    if !is_cur {
        menu = menu
            .separator()
            .item(PopupMenuItem::new("合并到当前分支 (Merge)").on_click(move |_, window, cx| {
                e_mg.update(cx, |app, cx| {
                    app.request_command_with_preflight(
                        GitNestCommand::MergeRef {
                            target: t4.clone(),
                            target_ref: n4.clone(),
                        },
                        window,
                        cx,
                    );
                });
            }))
            .item(PopupMenuItem::new("变基当前分支至此分支 (Rebase)").on_click(
                move |_, window, cx| {
                    e_rb.update(cx, |app, cx| {
                        app.request_command_with_preflight(
                            GitNestCommand::RebaseOnto {
                                target: t5.clone(),
                                target_ref: n5.clone(),
                            },
                            window,
                            cx,
                        );
                    });
                },
            ));
        if is_remote {
            if let Some((rem, rbr)) = n6.split_once('/') {
                let rem_s = rem.to_string();
                let rbr_s = rbr.to_string();
                menu = menu.separator().item(
                    PopupMenuItem::new("删除此远程分支")
                        .danger()
                        .on_click(move |_, window, cx| {
                            e_dr.update(cx, |app, cx| {
                                app.request_command_with_preflight(
                                    GitNestCommand::DeleteRemoteBranch {
                                        target: t6.clone(),
                                        remote: rem_s.clone(),
                                        branch: rbr_s.clone(),
                                    },
                                    window,
                                    cx,
                                );
                            });
                        }),
                );
            }
        } else {
            menu = menu.separator().item(
                PopupMenuItem::new("强制删除未合并分支 (-D)")
                    .danger()
                    .on_click(move |_, window, cx| {
                        e_fd.update(cx, |app, cx| {
                            app.request_command_with_preflight(
                                GitNestCommand::DeleteBranch {
                                    target: t2.clone(),
                                    branch: n2.clone(),
                                    force: true,
                                },
                                window,
                                cx,
                            );
                        });
                    }),
            );
        }
    }
    menu
}
