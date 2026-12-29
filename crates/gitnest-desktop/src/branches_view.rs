use crate::app::{ActiveMainSurface, GitNestApp, RepoWorkbenchTab};
use crate::icons::{
    icon_branch, icon_close, icon_copy, icon_folder, icon_history, icon_more, icon_plus,
    icon_refresh, icon_settings, icon_warning,
};
use crate::menu_popover::{
    GnContextMenuExt as _, GnMenu as PopupMenu, GnMenuItem as PopupMenuItem, MENU_SURFACE_WIDTH_PX,
    gitnest_menu_popover, menu_item,
};
use crate::theme::GitNestPalette;
use crate::ui_primitives::GnButtonCursorExt as _;
use crate::ui_primitives::{
    AppToastTone, CONTROL_H_COMPACT, CONTROL_H_REGULAR, DIALOG_W_TARGET, SCROLLBAR_SAFE_GUTTER_PX,
    configure_busy_dialog, dialog_body_max_h, empty_state_block, flat_bordered_button,
    flat_icon_button, primary_button_variant, push_app_toast, style_rect_button,
};
use crate::ui_primitives::{gn_input_regular_p, gn_input_small_p};
use chrono::{DateTime, Local};
use gitnest_core::{BranchInfo, GitNestCommand, RepositoryStatusSnapshot, RepositoryTarget};
use gitnest_runtime::{
    ExternalToolLauncher, RepoCreationJobState, RepoCreationKind, RepoCreationStatus,
    WorkspaceRuntime,
};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    Disableable as _, Sizable as _, StyledExt as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    dialog::DialogFooter,
    input::{InputEvent, InputState},
    popover::PopoverState,
    scroll::ScrollableElement as _,
    tooltip::Tooltip,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::PathBuf;
use std::sync::Arc;

pub struct BranchesUiState {
    pub scope_key: String,
    pub create_open: bool,
    pub checkout_new_branch: bool,
    pub creating_busy: bool,
    pub create_draft_rev: u64,
    pub renaming_branch: Option<String>,
    pub renaming_busy: bool,
    pub rename_draft_rev: u64,
    pub create_name_input: Entity<InputState>,
    pub rename_input: Entity<InputState>,
    pub scroll_handle: UniformListScrollHandle,
    pub last_opened_commit_url: Option<String>,
    pub last_open_commit_error: Option<String>,
    pub last_branch_cmd_error: Option<String>,
}

impl BranchesUiState {
    pub fn new(window: &mut Window, cx: &mut Context<GitNestApp>) -> (Self, Vec<Subscription>) {
        let create_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("例如 feature/safe-sync"));
        let rename_input = cx.new(|cx| InputState::new(window, cx));
        let mut subs = Vec::with_capacity(2);
        subs.push(cx.subscribe_in(
            &create_name_input,
            window,
            |app, _, ev: &InputEvent, win, cx| match ev {
                InputEvent::Change => {
                    app.br_ui.create_draft_rev = app.br_ui.create_draft_rev.wrapping_add(1);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    if let Some(t) = app.current_target() {
                        app.submit_inline_create_branch(t, win, cx);
                    }
                }
                _ => {}
            },
        ));
        subs.push(cx.subscribe_in(
            &rename_input,
            window,
            |app, _, ev: &InputEvent, win, cx| match ev {
                InputEvent::Change => {
                    app.br_ui.rename_draft_rev = app.br_ui.rename_draft_rev.wrapping_add(1);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    if let (Some(t), Some(old_name)) =
                        (app.current_target(), app.br_ui.renaming_branch.clone())
                    {
                        app.submit_inline_rename_branch(t, old_name, win, cx);
                    }
                }
                _ => {}
            },
        ));
        (
            Self {
                scope_key: String::new(),
                create_open: false,
                checkout_new_branch: false,
                creating_busy: false,
                create_draft_rev: 0,
                renaming_branch: None,
                renaming_busy: false,
                rename_draft_rev: 0,
                create_name_input,
                rename_input,
                scroll_handle: UniformListScrollHandle::new(),
                last_opened_commit_url: None,
                last_open_commit_error: None,
                last_branch_cmd_error: None,
            },
            subs,
        )
    }
}

/// 1:1 对应旧版 `RepositoryBranches.tsx::branchSyncLabel`：
/// 仅当前分支且已配置上游时读取快照 ahead/behind，其余行统一显示 `—`
pub fn branch_sync_label(is_current: bool, snapshot: Option<&RepositoryStatusSnapshot>) -> String {
    let Some(snap) = snapshot.filter(|s| is_current && s.upstream.is_some()) else {
        return "—".into();
    };
    let mut parts = Vec::with_capacity(2);
    if snap.ahead > 0 {
        parts.push(format!("↑ {}", snap.ahead));
    }
    if snap.behind > 0 {
        parts.push(format!("↓ {}", snap.behind));
    }
    if parts.is_empty() {
        "已同步".into()
    } else {
        parts.join(" ")
    }
}

/// 1:1 对应旧版 `RepositoryBranches.tsx::formatBranchUpdatedAt`：`YYYY/MM/DD HH:mm` 或 `—`
pub fn format_branch_updated_at(updated_at: Option<&str>) -> String {
    let Some(raw) = updated_at.map(str::trim).filter(|s| !s.is_empty()) else {
        return "—".into();
    };
    DateTime::parse_from_rfc3339(raw)
        .map(|dt| {
            dt.with_timezone(&Local)
                .format("%Y/%m/%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|_| "—".into())
}

fn normalize_worktree_path_key(raw: &str) -> String {
    raw.trim()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

/// 1:1 对应旧版 `RepositoryBranches.tsx::branchOccupiedElsewhere`
pub fn is_branch_occupied_by_other_worktree(
    branch: &BranchInfo,
    current_worktree_path: Option<&str>,
) -> bool {
    let Some(bp) = branch
        .checked_out_worktree_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return false;
    };
    let Some(cur) = current_worktree_path
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return true;
    };
    normalize_worktree_path_key(bp) != normalize_worktree_path_key(cur)
}

impl GitNestApp {
    pub fn sync_branches_ui_scope(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next_key = self.current_target().map(|t| t.key()).unwrap_or_default();
        if self.br_ui.scope_key == next_key {
            return;
        }
        self.br_ui.scope_key = next_key;
        self.br_ui.create_open = false;
        self.br_ui.checkout_new_branch = false;
        self.br_ui.creating_busy = false;
        self.br_ui.renaming_branch = None;
        self.br_ui.renaming_busy = false;
        self.br_ui
            .create_name_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.br_ui
            .rename_input
            .update(cx, |s, cx| s.set_value("", window, cx));
    }

    pub fn handle_branches_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.surface == ActiveMainSurface::RepositoryWorkbench
            && self.repo_tab == RepoWorkbenchTab::BranchesAndStashes
            && self.br_ui.renaming_branch.is_some()
        {
            self.cancel_inline_branch_rename(window, cx);
            window.focus(&self.root_focus, cx);
            return true;
        }
        false
    }

    pub fn cancel_inline_branch_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.br_ui.rename_draft_rev = self.br_ui.rename_draft_rev.wrapping_add(1);
        self.br_ui.renaming_branch = None;
        self.br_ui
            .rename_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    pub fn begin_inline_branch_rename(
        &mut self,
        branch_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.br_ui.rename_draft_rev = self.br_ui.rename_draft_rev.wrapping_add(1);
        self.br_ui.renaming_branch = Some(branch_name.clone());
        let inp = self.br_ui.rename_input.clone();
        inp.update(cx, |s, cx| {
            s.set_value(branch_name, window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    fn branches_commands_busy(&self) -> bool {
        self.command_active_kind.is_some() || self.br_ui.creating_busy || self.br_ui.renaming_busy
    }

    pub fn render_branches_and_stashes_tab(
        &self,
        target: &RepositoryTarget,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let initial_loading = self.branches_loading && !self.branches_has_loaded;
        let read_failed =
            !self.branches_loading && !self.branches_has_loaded && self.branches_error.is_some();

        if read_failed {
            let err_desc = self
                .branches_error
                .clone()
                .unwrap_or_else(|| "未能读取当前仓库分支列表。".into());
            let t_retry = target.clone();
            let retry_btn =
                flat_bordered_button("br-read-failure-retry", CONTROL_H_COMPACT, true, 1200.0, cx)
                    .icon(icon_refresh())
                    .label("重试")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.load_branches_and_stashes_async(t_retry.clone(), window, cx);
                    }))
                    .into_any_element();

            return div()
                .id("repository-branches-failure")
                .test_support()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .bg(p.surface)
                .p_6()
                .child(empty_state_block(
                    icon_warning(),
                    "分支列表暂时不可用",
                    err_desc,
                    Some(retry_btn),
                    p,
                ))
                .into_any_element();
        }

        if initial_loading {
            return render_branches_skeleton(p).into_any_element();
        }

        self.render_loaded_branches_page(target, p, cx)
            .into_any_element()
    }

    fn render_loaded_branches_page(
        &self,
        target: &RepositoryTarget,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let local_n = self.branches.iter().filter(|b| !b.is_remote).count();
        let create_open = self.br_ui.create_open;
        let checkout_new = self.br_ui.checkout_new_branch;
        let busy = self.branches_commands_busy();
        let creating = self.br_ui.creating_busy;
        let create_draft = self
            .br_ui
            .create_name_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let cur_wt_path = self
            .runtime_snap
            .workspace
            .find_worktree(&target.worktree_id)
            .map(|w| w.path.clone());
        let t_submit = target.clone();

        div()
            .id("repository-branches-page")
            .test_support()
            .flex()
            .flex_col()
            .size_full()
            .bg(p.surface)
            .overflow_hidden()
            .child(
                div()
                    .h(px(40.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .border_b_1()
                    .border_color(p.border_soft)
                    .bg(p.surface)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().text_color(p.muted).child(icon_branch().xsmall()))
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child("分支管理"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child(format!("快照采集当前本地分支 {local_n} 条")),
                            ),
                    )
                    .child(
                        flat_bordered_button(
                            "br-toggle-create-btn",
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                            cx,
                        )
                        .icon(if create_open {
                            icon_close()
                        } else {
                            icon_plus()
                        })
                        .label(if create_open {
                            "收起"
                        } else {
                            "新建分支"
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.br_ui.create_draft_rev =
                                this.br_ui.create_draft_rev.wrapping_add(1);
                            this.br_ui.create_open = !this.br_ui.create_open;
                            if this.br_ui.create_open {
                                let inp = this.br_ui.create_name_input.clone();
                                inp.update(cx, |s, cx| s.focus(window, cx));
                            }
                            cx.notify();
                        })),
                    ),
            )
            .when(create_open, |el| {
                el.child(self.render_inline_create_branch_toolbar(
                    t_submit,
                    checkout_new,
                    busy,
                    creating,
                    create_draft.is_empty(),
                    p,
                    cx,
                ))
            })
            .child(render_branches_table_head(p))
            .child({
                let total_rows = self.branches.len();
                let scroll_handle = self.br_ui.scroll_handle.clone();
                let entity = cx.entity();
                let t_list = target.clone();
                let t_key = target.key();
                let cur_wt_list = cur_wt_path.clone();
                div()
                    .id("branches-list-scroll")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .when(total_rows == 0, |el| el.child(render_branches_empty_row(p)))
                    .when(total_rows > 0, |el| {
                        el.child(
                            uniform_list(
                                "branches-uniform-list",
                                total_rows,
                                move |range: std::ops::Range<usize>, _window, cx| {
                                    range
                                        .filter_map(|ix| {
                                            let br = entity.read(cx).branches.get(ix).cloned()?;
                                            Some(entity.update(cx, |app, cx| {
                                                let snap_ref =
                                                    app.runtime_snap.snapshots.get(&t_key);
                                                app.render_single_branch_row(
                                                    &t_list,
                                                    ix,
                                                    &br,
                                                    snap_ref,
                                                    cur_wt_list.as_deref(),
                                                    p,
                                                    cx,
                                                )
                                                .into_any_element()
                                            }))
                                        })
                                        .collect()
                                },
                            )
                            .size_full()
                            .track_scroll(&scroll_handle),
                        )
                        .vertical_scrollbar(&scroll_handle)
                    })
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn render_inline_create_branch_toolbar(
        &self,
        t_submit: RepositoryTarget,
        checkout_new: bool,
        busy: bool,
        creating: bool,
        draft_empty: bool,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let btn_label = if creating {
            "正在创建…"
        } else if checkout_new {
            "创建并切换"
        } else {
            "创建"
        };
        let hint_text = if checkout_new {
            "创建分支后立即切换；有未提交修改时请先提交或储藏。"
        } else {
            "从当前 HEAD 创建分支，当前工作区保持在原分支。"
        };

        div()
            .id("branch-management-toolbar")
            .test_support()
            .px_4()
            .py_3()
            .bg(p.surface_2)
            .border_b_1()
            .border_color(p.border_soft)
            .flex()
            .items_end()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .flex_1()
                    .min_w_0()
                    .max_w(px(520.))
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(p.text_soft)
                            .child("从当前 HEAD 创建分支"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .font_family("Cascadia Code")
                                    .child(gn_input_small_p(&self.br_ui.create_name_input, p)),
                            )
                            .child(
                                style_rect_button(
                                    Button::new("br-submit-create-btn")
                                        .custom(primary_button_variant(cx)),
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                )
                                .gn_disabled(busy || draft_empty)
                                .icon(if creating {
                                    icon_refresh()
                                } else {
                                    icon_plus()
                                })
                                .label(btn_label)
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.submit_inline_create_branch(
                                            t_submit.clone(),
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                            ),
                    )
                    .child(
                        Checkbox::new("br-checkout-new-chk")
                            .checked(checkout_new)
                            .disabled(busy)
                            .label("创建后切换到此分支")
                            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                this.br_ui.create_draft_rev =
                                    this.br_ui.create_draft_rev.wrapping_add(1);
                                this.br_ui.checkout_new_branch = *checked;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .max_w(px(420.))
                    .text_xs()
                    .text_color(p.muted)
                    .child(hint_text),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_single_branch_row(
        &self,
        target: &RepositoryTarget,
        ix: usize,
        br: &BranchInfo,
        snapshot: Option<&RepositoryStatusSnapshot>,
        current_wt_path: Option<&str>,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let is_cur = br.is_current;
        let is_remote = br.is_remote;
        let editing = !is_remote
            && self
                .br_ui
                .renaming_branch
                .as_deref()
                .is_some_and(|n| n == br.name.as_str());
        let occupied_elsewhere = is_branch_occupied_by_other_worktree(br, current_wt_path);
        let busy = self.branches_commands_busy();
        let upstream_txt = br.upstream.clone().unwrap_or_else(|| "—".into());
        let sync_txt = branch_sync_label(is_cur, snapshot);
        let updated_txt = format_branch_updated_at(br.updated_at.as_deref());
        let rename_val = if editing {
            self.br_ui.rename_input.read(cx).value().trim().to_string()
        } else {
            String::new()
        };

        let ent_ctx = cx.entity().clone();
        let t_ctx = target.clone();
        let br_ctx = br.clone();

        div()
            .id(("br-row-item", ix))
            .test_support()
            .relative()
            .h(px(40.))
            .pl_3()
            .pr(px(12.0 + SCROLLBAR_SAFE_GUTTER_PX))
            .flex()
            .items_center()
            .border_b_1()
            .border_color(p.border_soft)
            .when(is_cur, |el| {
                el.bg(p.accent_soft).child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(px(3.))
                        .bg(p.accent),
                )
            })
            .when(!is_cur, |el| {
                el.bg(p.surface).hover(|s| s.bg(p.surface_hover))
            })
            .context_menu(move |menu, _, _| {
                build_branch_table_row_context_menu(
                    menu,
                    ent_ctx.clone(),
                    t_ctx.clone(),
                    &br_ctx,
                    occupied_elsewhere,
                    busy,
                )
            })
            .child(
                div()
                    .w(relative(0.31))
                    .pr_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .overflow_hidden()
                    .child(if is_cur {
                        div()
                            .w(px(15.))
                            .h(px(15.))
                            .rounded_full()
                            .bg(p.accent_soft)
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(div().w(px(7.)).h(px(7.)).rounded_full().bg(p.accent))
                            .into_any_element()
                    } else {
                        div()
                            .flex_shrink_0()
                            .text_color(p.muted)
                            .child(icon_branch().xsmall())
                            .into_any_element()
                    })
                    .child(
                        div()
                            .text_xs()
                            .when(is_cur, |d| d.font_semibold().text_color(p.accent))
                            .when(!is_cur, |d| d.font_medium().text_color(p.text_soft))
                            .truncate()
                            .child(br.name.clone()),
                    ),
            )
            .child(
                div()
                    .w(relative(0.10))
                    .pr_2()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .child(render_branch_type_pill(is_remote, p)),
            )
            .child(
                div()
                    .when(editing, |d| d.flex_1())
                    .when(!editing, |d| d.w(relative(0.31)))
                    .pr_2()
                    .text_xs()
                    .truncate()
                    .text_color(p.text_soft)
                    .child(upstream_txt),
            )
            .when(!editing, |row| {
                row.child(
                    div()
                        .w(relative(0.10))
                        .pr_2()
                        .font_family("Cascadia Code")
                        .text_xs()
                        .truncate()
                        .text_color(p.text_soft)
                        .child(sync_txt),
                )
                .child(
                    div()
                        .w(relative(0.09))
                        .pr_2()
                        .text_xs()
                        .truncate()
                        .text_color(p.muted)
                        .child(updated_txt),
                )
            })
            .child(self.render_branch_row_actions(
                target,
                ix,
                br,
                editing,
                &rename_val,
                occupied_elsewhere,
                busy,
                p,
                cx,
            ))
    }

    #[allow(clippy::too_many_arguments)]
    fn render_branch_row_actions(
        &self,
        target: &RepositoryTarget,
        ix: usize,
        br: &BranchInfo,
        editing: bool,
        rename_val: &str,
        occupied_elsewhere: bool,
        busy: bool,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if br.is_remote {
            return div()
                .w(relative(0.09))
                .flex()
                .items_center()
                .justify_end()
                .text_xs()
                .text_color(p.muted)
                .child("—")
                .into_any_element();
        }

        if editing {
            let t_save = target.clone();
            let old_name = br.name.clone();
            let save_disabled = busy || rename_val.is_empty() || rename_val == br.name;
            return div()
                .id(("br-rename-form", ix))
                .test_support()
                .w(px(236.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_end()
                .gap_1()
                .child(
                    div()
                        .w(px(116.))
                        .font_family("Cascadia Code")
                        .child(gn_input_small_p(&self.br_ui.rename_input, p)),
                )
                .child(
                    flat_bordered_button(
                        ("br-rename-save", ix),
                        CONTROL_H_COMPACT,
                        true,
                        1200.0,
                        cx,
                    )
                    .gn_disabled(save_disabled)
                    .label("保存")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.submit_inline_rename_branch(
                            t_save.clone(),
                            old_name.clone(),
                            window,
                            cx,
                        );
                    })),
                )
                .child(
                    flat_bordered_button(
                        ("br-rename-cancel", ix),
                        CONTROL_H_COMPACT,
                        true,
                        1200.0,
                        cx,
                    )
                    .gn_disabled(busy)
                    .label("取消")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.cancel_inline_branch_rename(window, cx);
                    })),
                )
                .into_any_element();
        }

        let app_ent = cx.entity().clone();
        let t_menu = target.clone();
        let br_clone = br.clone();
        let trigger = flat_icon_button(("br-row-more", ix), CONTROL_H_COMPACT, false, cx)
            .icon(icon_more())
            .tooltip("分支操作");

        div()
            .w(relative(0.09))
            .flex()
            .items_center()
            .justify_end()
            .child(
                gitnest_menu_popover(("br-row-popover", ix), 222.0, Anchor::TopRight, p)
                    .trigger(trigger)
                    .content(move |_, _, cx| {
                        let weak_pop = cx.entity().downgrade();
                        let p_pop = GitNestPalette::from_cx(cx);
                        render_branch_row_menu_items(
                            weak_pop,
                            app_ent.clone(),
                            t_menu.clone(),
                            &br_clone,
                            occupied_elsewhere,
                            busy,
                            ix,
                            p_pop,
                        )
                    }),
            )
            .into_any_element()
    }
}

#[allow(clippy::too_many_arguments)]
fn render_branch_row_menu_items(
    weak_pop: WeakEntity<PopoverState>,
    app_ent: Entity<GitNestApp>,
    target: RepositoryTarget,
    br: &BranchInfo,
    occupied_elsewhere: bool,
    busy: bool,
    ix: usize,
    p: GitNestPalette,
) -> impl IntoElement + use<> {
    let sw_disabled = busy || br.is_current || occupied_elsewhere;
    let sw_tip = if occupied_elsewhere {
        "该分支已被其他 Worktree 检出"
    } else if br.is_current {
        "当前分支"
    } else {
        "切换前执行脏状态与 Worktree 占用预检"
    };
    let ren_disabled = busy || occupied_elsewhere;
    let ren_tip = if occupied_elsewhere {
        "该分支已被其他 Worktree 检出"
    } else {
        "重命名本地分支"
    };
    let del_disabled = busy || br.is_current || occupied_elsewhere;
    let del_tip = if br.is_current {
        "不能删除当前分支"
    } else if occupied_elsewhere {
        "该分支已被其他 Worktree 检出"
    } else {
        "仅允许删除已合并的本地分支"
    };

    let (e_sw, e_ren, e_del) = (app_ent.clone(), app_ent.clone(), app_ent);
    let (t_sw, t_del) = (target.clone(), target);
    let (n_sw, n_ren, n_del) = (br.name.clone(), br.name.clone(), br.name.clone());
    let is_merged = br.is_merged;

    div()
        .id(("br-row-floating-menu", ix))
        .test_support()
        .flex()
        .flex_col()
        .gap_0p5()
        .child(
            div()
                .id(("br-menu-tip-sw", ix))
                .tooltip(move |win, cx| Tooltip::new(sw_tip).build(win, cx))
                .child(menu_item(
                    ("br-menu-switch", ix),
                    weak_pop.clone(),
                    Some(icon_branch().xsmall().into_any_element()),
                    "切换",
                    None,
                    false,
                    false,
                    sw_disabled,
                    p,
                    move |window, cx| {
                        let t = t_sw.clone();
                        let name = n_sw.clone();
                        e_sw.update(cx, |app, cx| {
                            app.request_clean_switch_branch(t, name, window, cx);
                        });
                    },
                )),
        )
        .child(
            div()
                .id(("br-menu-tip-ren", ix))
                .tooltip(move |win, cx| Tooltip::new(ren_tip).build(win, cx))
                .child(menu_item(
                    ("br-menu-rename", ix),
                    weak_pop.clone(),
                    Some(icon_settings().xsmall().into_any_element()),
                    "重命名",
                    None,
                    false,
                    false,
                    ren_disabled,
                    p,
                    move |window, cx| {
                        let name = n_ren.clone();
                        e_ren.update(cx, |app, cx| {
                            app.begin_inline_branch_rename(name, window, cx);
                        });
                    },
                )),
        )
        .child(
            div()
                .id(("br-menu-tip-del", ix))
                .tooltip(move |win, cx| Tooltip::new(del_tip).build(win, cx))
                .child(menu_item(
                    ("br-menu-delete", ix),
                    weak_pop,
                    Some(icon_warning().xsmall().into_any_element()),
                    "删除",
                    None,
                    false,
                    true,
                    del_disabled,
                    p,
                    move |window, cx| {
                        let t = t_del.clone();
                        let name = n_del.clone();
                        e_del.update(cx, |app, cx| {
                            app.request_safe_delete_branch(t, name, is_merged, window, cx);
                        });
                    },
                )),
        )
}

fn build_branch_table_row_context_menu(
    mut menu: PopupMenu,
    app_ent: Entity<GitNestApp>,
    target: RepositoryTarget,
    br: &BranchInfo,
    occupied_elsewhere: bool,
    busy: bool,
) -> PopupMenu {
    menu = menu
        .min_w(px(MENU_SURFACE_WIDTH_PX))
        .max_w(px(MENU_SURFACE_WIDTH_PX));
    if !br.is_remote {
        let sw_disabled = busy || br.is_current || occupied_elsewhere;
        let ren_disabled = busy || occupied_elsewhere;
        let del_disabled = busy || br.is_current || occupied_elsewhere;
        let (e_sw, e_ren, e_del) = (app_ent.clone(), app_ent.clone(), app_ent.clone());
        let (t_sw, t_del) = (target.clone(), target.clone());
        let (n_sw, n_ren, n_del) = (br.name.clone(), br.name.clone(), br.name.clone());
        let is_merged = br.is_merged;
        menu = menu
            .item(
                PopupMenuItem::new("切换分支")
                    .icon(icon_branch().small())
                    .disabled(sw_disabled)
                    .on_click(move |_, window, cx| {
                        e_sw.update(cx, |app, cx| {
                            app.request_clean_switch_branch(t_sw.clone(), n_sw.clone(), window, cx);
                        });
                    }),
            )
            .item(
                PopupMenuItem::new("重命名分支")
                    .icon(icon_settings().small())
                    .disabled(ren_disabled)
                    .on_click(move |_, window, cx| {
                        e_ren.update(cx, |app, cx| {
                            app.begin_inline_branch_rename(n_ren.clone(), window, cx);
                        });
                    }),
            );
        let (e_hist, t_hist, n_hist) = (app_ent, target, br.name.clone());
        let n_copy = br.name.clone();
        menu.item(
            PopupMenuItem::new("查看分支历史")
                .icon(icon_history().small())
                .on_click(move |_, window, cx| {
                    e_hist.update(cx, |app, cx| {
                        app.history_all_branches = false;
                        app.history_ref_filter = Some(n_hist.clone());
                        app.history_selected_refs = vec![n_hist.clone()];
                        app.switch_repo_tab(RepoWorkbenchTab::History, t_hist.clone(), window, cx);
                    });
                }),
        )
        .item(
            PopupMenuItem::new("复制分支名称")
                .icon(icon_copy().small())
                .on_click(move |_, win, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(n_copy.clone()));
                    push_app_toast(
                        win,
                        cx,
                        "分支名称已复制",
                        n_copy.clone(),
                        AppToastTone::Success,
                    );
                }),
        )
        .separator()
        .item(
            PopupMenuItem::new("删除分支")
                .danger()
                .icon(icon_warning().small())
                .disabled(del_disabled)
                .on_click(move |_, window, cx| {
                    e_del.update(cx, |app, cx| {
                        app.request_safe_delete_branch(
                            t_del.clone(),
                            n_del.clone(),
                            is_merged,
                            window,
                            cx,
                        );
                    });
                }),
        )
    } else {
        let (e_hist, t_hist, n_hist) = (app_ent, target, br.name.clone());
        let n_copy = br.name.clone();
        menu.item(
            PopupMenuItem::new("查看分支历史")
                .icon(icon_history().small())
                .on_click(move |_, window, cx| {
                    e_hist.update(cx, |app, cx| {
                        app.history_all_branches = false;
                        app.history_ref_filter = Some(n_hist.clone());
                        app.history_selected_refs = vec![n_hist.clone()];
                        app.switch_repo_tab(RepoWorkbenchTab::History, t_hist.clone(), window, cx);
                    });
                }),
        )
        .item(
            PopupMenuItem::new("复制分支名称")
                .icon(icon_copy().small())
                .on_click(move |_, win, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(n_copy.clone()));
                    push_app_toast(
                        win,
                        cx,
                        "分支名称已复制",
                        n_copy.clone(),
                        AppToastTone::Success,
                    );
                }),
        )
    }
}

fn render_branches_table_head(p: GitNestPalette) -> impl IntoElement {
    div()
        .id("branches-table-head")
        .test_support()
        .min_h(px(35.))
        .pl_3()
        .pr(px(12.0 + SCROLLBAR_SAFE_GUTTER_PX))
        .flex()
        .items_center()
        .bg(p.surface_2)
        .border_b_1()
        .border_color(p.border_soft)
        .text_xs()
        .font_semibold()
        .text_color(p.muted)
        .child(div().w(relative(0.31)).pr_2().truncate().child("分支"))
        .child(div().w(relative(0.10)).pr_2().truncate().child("类型"))
        .child(div().w(relative(0.31)).pr_2().truncate().child("上游"))
        .child(div().w(relative(0.10)).pr_2().truncate().child("同步"))
        .child(div().w(relative(0.09)).pr_2().truncate().child("更新"))
        .child(div().w(relative(0.09)))
}

fn render_branches_empty_row(p: GitNestPalette) -> impl IntoElement {
    div()
        .id("branches-empty-row")
        .test_support()
        .min_h(px(64.))
        .px_3()
        .py_3()
        .border_b_1()
        .border_color(p.border_soft)
        .flex()
        .items_center()
        .gap_2p5()
        .child(div().text_color(p.muted).child(icon_branch()))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(p.text)
                        .child("暂无分支"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.muted)
                        .child("空仓库在首次提交后会显示本地分支。"),
                ),
        )
}

fn render_branch_type_pill(is_remote: bool, p: GitNestPalette) -> Div {
    let (bg, fg, lbl) = if is_remote {
        (p.blue_soft, p.blue, "远程")
    } else {
        (p.surface_3, p.text_soft, "本地")
    };
    div()
        .h(px(20.))
        .px_2()
        .rounded_full()
        .bg(bg)
        .text_color(fg)
        .text_xs()
        .font_medium()
        .flex()
        .items_center()
        .justify_center()
        .child(lbl)
}

fn render_branches_skeleton(p: GitNestPalette) -> impl IntoElement {
    div()
        .id("repository-branches-skeleton")
        .test_support()
        .flex()
        .flex_col()
        .size_full()
        .bg(p.surface)
        .overflow_hidden()
        .child(
            div()
                .h(px(40.))
                .px_3()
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
                        .child(div().text_color(p.muted).child(icon_branch().xsmall()))
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .text_color(p.text)
                                .child("分支管理"),
                        )
                        .child(div().w(px(148.)).h(px(12.)).rounded(px(6.)).bg(p.surface_3)),
                )
                .child(div().w(px(88.)).h(px(28.)).rounded(px(6.)).bg(p.surface_3)),
        )
        .child(render_branches_table_head(p))
        .children((0usize..5).map(|ix| {
            div()
                .id(("br-skeleton-row", ix))
                .min_h(px(40.))
                .px_3()
                .border_b_1()
                .border_color(p.border_soft)
                .flex()
                .items_center()
                .child(
                    div()
                        .w(relative(0.31))
                        .pr_3()
                        .child(div().w(px(136.)).h(px(12.)).rounded(px(6.)).bg(p.surface_3)),
                )
                .child(
                    div()
                        .w(relative(0.10))
                        .pr_2()
                        .child(div().w(px(44.)).h(px(18.)).rounded_full().bg(p.surface_3)),
                )
                .child(
                    div()
                        .w(relative(0.31))
                        .pr_3()
                        .child(div().w(px(112.)).h(px(12.)).rounded(px(6.)).bg(p.surface_3)),
                )
                .child(
                    div()
                        .w(relative(0.10))
                        .pr_2()
                        .child(div().w(px(48.)).h(px(12.)).rounded(px(6.)).bg(p.surface_3)),
                )
                .child(
                    div()
                        .w(relative(0.09))
                        .pr_2()
                        .child(div().w(px(64.)).h(px(12.)).rounded(px(6.)).bg(p.surface_3)),
                )
                .child(
                    div()
                        .w(relative(0.09))
                        .flex()
                        .justify_end()
                        .child(div().w(px(24.)).h(px(24.)).rounded(px(6.)).bg(p.surface_3)),
                )
        }))
}

impl GitNestApp {
    pub fn submit_inline_create_branch(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let branch = self
            .br_ui
            .create_name_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        if branch.is_empty() || self.branches_commands_busy() {
            return;
        }
        let checkout = self.br_ui.checkout_new_branch;
        let submitted_rev = self.br_ui.create_draft_rev;
        self.br_ui.creating_busy = true;
        self.command_active_kind = Some("create-branch");
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        let t_key = target.key();
        let cmd = GitNestCommand::CreateBranch {
            target: target.clone(),
            branch,
            start_point: None,
            checkout,
        };
        cx.spawn_in(window, async move |this, cx| {
            let res: Result<String, String> = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let pf = rt.preflight_command_live(cmd).await;
                        if let Some(reason) = pf.blocked_reason {
                            return Err(reason);
                        }
                        if checkout
                            && let Some(s) = rt.snapshot().snapshots.get(&t_key)
                            && (s.staged > 0
                                || s.unstaged > 0
                                || s.untracked > 0
                                || s.conflicted > 0)
                        {
                            return Err(
                                "创建并切换分支需要干净的工作区；请先提交或储藏当前修改。".into()
                            );
                        }
                        rt.execute_preflighted(&pf.preflight_id)
                            .await
                            .map_err(|e| e.to_string())
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.br_ui.creating_busy = false;
                app.command_active_kind = None;
                app.sync_from_runtime(cx);
                app.load_branches_and_stashes_async(target, window, cx);
                match res {
                    Ok(msg) => {
                        app.br_ui.last_branch_cmd_error = None;
                        if app.br_ui.create_draft_rev == submitted_rev {
                            app.br_ui.create_open = false;
                            app.br_ui
                                .create_name_input
                                .update(cx, |s, cx| s.set_value("", window, cx));
                        }
                        push_app_toast(window, cx, "仓库命令已完成", msg, AppToastTone::Success);
                    }
                    Err(err) => {
                        app.br_ui.last_branch_cmd_error = Some(err.clone());
                        push_app_toast(window, cx, "仓库命令未完成", err, AppToastTone::Error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn submit_inline_rename_branch(
        &mut self,
        target: RepositoryTarget,
        old_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let new_name = self.br_ui.rename_input.read(cx).value().trim().to_string();
        if new_name.is_empty() || new_name == old_name || self.branches_commands_busy() {
            return;
        }
        let submitted_rev = self.br_ui.rename_draft_rev;
        self.br_ui.renaming_busy = true;
        self.command_active_kind = Some("rename-branch");
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        let cmd = GitNestCommand::RenameBranch {
            target: target.clone(),
            old_name,
            new_name,
        };
        cx.spawn_in(window, async move |this, cx| {
            let res: Result<String, String> = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let pf = rt.preflight_command_live(cmd).await;
                        if let Some(reason) = pf.blocked_reason {
                            return Err(reason);
                        }
                        rt.execute_preflighted(&pf.preflight_id)
                            .await
                            .map_err(|e| e.to_string())
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.br_ui.renaming_busy = false;
                app.command_active_kind = None;
                app.sync_from_runtime(cx);
                app.load_branches_and_stashes_async(target, window, cx);
                match res {
                    Ok(msg) => {
                        if app.br_ui.rename_draft_rev == submitted_rev {
                            app.br_ui.renaming_branch = None;
                            app.br_ui
                                .rename_input
                                .update(cx, |s, cx| s.set_value("", window, cx));
                        }
                        push_app_toast(window, cx, "仓库命令已完成", msg, AppToastTone::Success);
                    }
                    Err(err) => {
                        push_app_toast(window, cx, "仓库命令未完成", err, AppToastTone::Error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn request_clean_switch_branch(
        &mut self,
        target: RepositoryTarget,
        branch: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.branches_commands_busy() {
            return;
        }
        self.command_active_kind = Some("switch-branch");
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        let t_key = target.key();
        let cmd = GitNestCommand::SwitchBranch { target, branch };
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let pf = rt.preflight_command_live(cmd).await;
                        if let Some(reason) = pf.blocked_reason {
                            return Err(reason);
                        }
                        if let Some(s) = rt.snapshot().snapshots.get(&t_key)
                            && (s.staged > 0
                                || s.unstaged > 0
                                || s.untracked > 0
                                || s.conflicted > 0)
                        {
                            return Err("切换分支需要干净的工作区；请先提交或储藏当前修改。".into());
                        }
                        Ok(pf)
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.command_active_kind = None;
                app.sync_from_runtime(cx);
                match outcome {
                    Ok(pf) => {
                        app.br_ui.last_branch_cmd_error = None;
                        app.open_preflight_confirmation_dialog(pf, window, cx);
                    }
                    Err(err) => {
                        app.br_ui.last_branch_cmd_error = Some(err.clone());
                        push_app_toast(window, cx, "仓库命令未完成", err, AppToastTone::Error);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn request_safe_delete_branch(
        &mut self,
        target: RepositoryTarget,
        branch: String,
        cached_merged: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.branches_commands_busy() {
            return;
        }
        self.command_active_kind = Some("delete-branch");
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        let t_check = target.clone();
        let b_check = branch.clone();
        let cmd = GitNestCommand::DeleteBranch {
            target,
            branch,
            force: false,
        };
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let live_merged = rt
                            .load_branches_and_stashes(&t_check)
                            .await
                            .ok()
                            .and_then(|(list, _)| {
                                list.into_iter()
                                    .find(|b| !b.is_remote && b.name == b_check)
                                    .map(|b| b.is_merged)
                            })
                            .unwrap_or(cached_merged);
                        let pf = rt.preflight_command_live(cmd).await;
                        if let Some(reason) = pf.blocked_reason {
                            return Err(reason);
                        }
                        if !live_merged {
                            return Err("仅允许删除已合并的本地分支。".into());
                        }
                        Ok(pf)
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.command_active_kind = None;
                app.sync_from_runtime(cx);
                match outcome {
                    Ok(pf) => {
                        app.br_ui.last_branch_cmd_error = None;
                        app.open_preflight_confirmation_dialog(pf, window, cx);
                    }
                    Err(err) => {
                        app.br_ui.last_branch_cmd_error = Some(err.clone());
                        push_app_toast(window, cx, "仓库命令未完成", err, AppToastTone::Error);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn load_branches_and_stashes_async(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current_target().as_ref() == Some(&target) && self.br_ui.scope_key != target.key() {
            self.branches.clear();
            self.branches_has_loaded = false;
            self.branches_error = None;
        }
        self.branches_loading = true;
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
                match res {
                    Ok((branches, stashes)) => {
                        app.branches = branches;
                        app.stashes = stashes;
                        app.branches_has_loaded = true;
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

    /// 1:1 对齐旧版 `App.tsx:257` & `App.tsx:990` + `repository-management:open-commit` (`M4-13`)
    pub fn open_commit_in_remote_browser(
        &mut self,
        target: RepositoryTarget,
        commit_hash: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inspector_commit_notice = None;
        let rt = Arc::clone(&self.runtime);
        let hash_for_ui = commit_hash.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        rt.resolve_origin_commit_url_checked(&target, &commit_hash, None)
                            .await
                            .map_err(|e| e.to_string())
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| match res {
                Ok(url) => {
                    app.br_ui.last_opened_commit_url = Some(url.clone());
                    app.br_ui.last_open_commit_error = None;
                    let suppress = std::env::var("GITNEST_SUPPRESS_BROWSER_OPEN")
                        .ok()
                        .is_some_and(|v| v.trim() == "1");
                    if !suppress && let Err(e) = ExternalToolLauncher::open_url(&url) {
                        let msg = e.to_string();
                        app.br_ui.last_open_commit_error = Some(msg.clone());
                        app.inspector_commit_notice = Some((hash_for_ui.clone(), msg.clone()));
                        push_app_toast(window, cx, "提交操作未完成", msg, AppToastTone::Error);
                    }
                    cx.notify();
                }
                Err(msg) => {
                    app.br_ui.last_open_commit_error = Some(msg.clone());
                    app.inspector_commit_notice = Some((hash_for_ui, msg.clone()));
                    push_app_toast(window, cx, "提交操作未完成", msg, AppToastTone::Error);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn open_create_branch_dialog(
        &mut self,
        target: RepositoryTarget,
        start_point: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(sp) = start_point {
            self.open_create_branch_from_commit_dialog(target, sp, String::new(), window, cx);
            return;
        }
        self.switch_repo_tab(RepoWorkbenchTab::BranchesAndStashes, target, window, cx);
        self.br_ui.create_open = true;
        let inp = self.br_ui.create_name_input.clone();
        inp.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    /// 1:1 对齐旧版 `RepositoryCreationDialog.tsx` (`M4-12`)
    pub fn open_clone_or_init_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_repository_creation_dialog(RepoCreationKind::Clone, window, cx);
    }

    pub fn open_repository_creation_dialog(
        &mut self,
        initial_kind: RepoCreationKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app_ent = cx.entity().clone();
        let rt = Arc::clone(&self.runtime);
        let panel =
            cx.new(|cx| RepoCreationDialogPanel::new(app_ent, rt, initial_kind, window, cx));
        window.open_dialog(cx, move |dialog, _, cx| {
            let running = panel.read(cx).is_running();
            configure_busy_dialog(dialog, DIALOG_W_TARGET, running)
                .title("创建或克隆仓库")
                .centered()
                .child(panel.clone())
                .footer(render_creation_dialog_footer(&panel, cx))
        });
    }
}

pub struct RepoCreationDialogPanel {
    app: Entity<GitNestApp>,
    runtime: Arc<WorkspaceRuntime>,
    pub kind: RepoCreationKind,
    pub url_input: Entity<InputState>,
    pub branch_input: Entity<InputState>,
    pub dest_input: Entity<InputState>,
    pub job: Option<RepoCreationStatus>,
    pub submitting: bool,
    pub error: Option<String>,
    _subs: Vec<Subscription>,
}

impl RepoCreationDialogPanel {
    pub fn new(
        app: Entity<GitNestApp>,
        runtime: Arc<WorkspaceRuntime>,
        initial_kind: RepoCreationKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let url_input = cx.new(|cx| InputState::new(window, cx));
        let branch_input = cx.new(|cx| InputState::new(window, cx).default_value("main"));
        let dest_input = cx.new(|cx| InputState::new(window, cx));
        let mut subs = Vec::with_capacity(3);
        for inp in [&url_input, &branch_input, &dest_input] {
            subs.push(cx.subscribe(inp, |_, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }));
        }
        Self {
            app,
            runtime,
            kind: initial_kind,
            url_input,
            branch_input,
            dest_input,
            job: None,
            submitting: false,
            error: None,
            _subs: subs,
        }
    }

    pub fn is_running(&self) -> bool {
        self.submitting
            || self
                .job
                .as_ref()
                .is_some_and(|j| j.state == RepoCreationJobState::Running)
    }

    pub fn can_submit(&self, cx: &App) -> bool {
        if self.is_running() {
            return false;
        }
        let dest_ok = !self.dest_input.read(cx).value().trim().is_empty();
        if !dest_ok {
            return false;
        }
        match self.kind {
            RepoCreationKind::Clone => !self.url_input.read(cx).value().trim().is_empty(),
            RepoCreationKind::Init => true,
        }
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_submit(cx) {
            return;
        }
        self.submitting = true;
        self.error = None;
        self.job = None;
        let kind = self.kind;
        let dest = self.dest_input.read(cx).value().trim().to_string();
        let url_opt = (kind == RepoCreationKind::Clone)
            .then(|| self.url_input.read(cx).value().trim().to_string());
        let br_opt = (kind == RepoCreationKind::Init)
            .then(|| self.branch_input.read(cx).value().trim().to_string());
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let res = rt.start_repository_creation(kind, dest, url_opt, br_opt);
            let _ = this.update_in(cx, |panel, window, cx| {
                panel.submitting = false;
                match res {
                    Ok(dto) => {
                        let op_id = dto.operation_id.clone();
                        let running = dto.state == RepoCreationJobState::Running;
                        panel.job = Some(dto);
                        if running {
                            panel.poll_job(op_id, window, cx);
                        }
                    }
                    Err(e) => panel.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn poll_job(&mut self, op_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_spawn(async {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                })
                .await;
                let status = rt.repository_creation_status(&op_id);
                let mut keep_polling = false;
                let updated = this.update_in(cx, |panel, _, cx| {
                    match status {
                        Ok(dto) => {
                            keep_polling = dto.state == RepoCreationJobState::Running;
                            panel.job = Some(dto);
                        }
                        Err(e) => {
                            panel.error = Some(e.to_string());
                        }
                    }
                    cx.notify();
                });
                if updated.is_err() || !keep_polling {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn cancel_running(&mut self, cx: &mut Context<Self>) {
        let Some(op_id) = self.job.as_ref().map(|j| j.operation_id.clone()) else {
            return;
        };
        if let Err(e) = self.runtime.cancel_repository_creation(&op_id) {
            self.error = Some(e.to_string());
        } else if let Ok(dto) = self.runtime.repository_creation_status(&op_id) {
            self.job = Some(dto);
        }
        cx.notify();
    }

    pub fn add_created_to_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(job) = self
            .job
            .as_ref()
            .filter(|j| j.state == RepoCreationJobState::Succeeded)
            .cloned()
        else {
            return;
        };
        self.submitting = true;
        self.error = None;
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        let op_id = job.operation_id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        rt.register_created_repository(&op_id)
                            .await
                            .map_err(|e| e.to_string())
                    })
                })
                .await;
            let _ = this.update_in(cx, |panel, window, cx| {
                panel.submitting = false;
                match res {
                    Ok(_) => {
                        let app_ent = panel.app.clone();
                        app_ent.update(cx, |app, cx| app.sync_from_runtime(cx));
                        window.close_dialog(cx);
                    }
                    Err(e) => {
                        panel.error = Some(e);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn pick_destination_dir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_running() {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择空目录".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(first) = paths.into_iter().next()
            {
                let chosen: PathBuf = first;
                let s_val = chosen.to_string_lossy().into_owned();
                let _ = this.update_in(cx, |panel, win, cx| {
                    panel
                        .dest_input
                        .update(cx, |s, cx| s.set_value(s_val, win, cx));
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Render for RepoCreationDialogPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let body_max_h = dialog_body_max_h(window, true);
        let running = self.is_running();
        let succeeded = self
            .job
            .as_ref()
            .is_some_and(|j| j.state == RepoCreationJobState::Succeeded);
        let kind_locked = running || succeeded;
        let is_clone = self.kind == RepoCreationKind::Clone;

        div()
            .id("repo-creation-dialog-body")
            .test_support()
            .max_h(px(body_max_h))
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(p.text_soft)
                            .child("创建方式"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                flat_bordered_button(
                                    "create-repo-kind-clone",
                                    CONTROL_H_REGULAR,
                                    false,
                                    1200.0,
                                    cx,
                                )
                                .gn_disabled(kind_locked)
                                .when(is_clone, |b| b.border_color(p.accent).bg(p.accent_soft))
                                .label("克隆已有仓库")
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.kind = RepoCreationKind::Clone;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                flat_bordered_button(
                                    "create-repo-kind-init",
                                    CONTROL_H_REGULAR,
                                    false,
                                    1200.0,
                                    cx,
                                )
                                .gn_disabled(kind_locked)
                                .when(!is_clone, |b| b.border_color(p.accent).bg(p.accent_soft))
                                .label("初始化本地仓库")
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.kind = RepoCreationKind::Init;
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            )
            .when(is_clone, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(p.text_soft)
                                .child("仓库 URL"),
                        )
                        .child(gn_input_regular_p(&self.url_input, p).disabled(running))
                        .child(
                            div().text_xs().text_color(p.muted).child(
                                "认证使用系统 Git 凭据助手或 SSH 配置。请勿将令牌放入 URL。",
                            ),
                        ),
                )
            })
            .when(!is_clone, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(p.text_soft)
                                .child("初始分支"),
                        )
                        .child(gn_input_regular_p(&self.branch_input, p).disabled(running)),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(p.text_soft)
                            .child("完整目标目录（不存在或为空）"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div().flex_1().child(
                                    gn_input_regular_p(&self.dest_input, p).disabled(running),
                                ),
                            )
                            .child(
                                flat_bordered_button(
                                    "create-repo-pick-dir",
                                    CONTROL_H_REGULAR,
                                    true,
                                    1200.0,
                                    cx,
                                )
                                .gn_disabled(running)
                                .icon(icon_folder())
                                .label("选择空目录")
                                .on_click(cx.listener(
                                    |this, _, win, cx| {
                                        this.pick_destination_dir(win, cx);
                                    },
                                )),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.muted)
                            .child("取消或失败后保留产生的目录；请检查后使用新的空目录重试。"),
                    ),
            )
            .when_some(self.job.as_ref(), |el, job| {
                el.child(
                    div()
                        .id("create-repo-job-status")
                        .test_support()
                        .px_3()
                        .py_2()
                        .rounded(px(8.))
                        .bg(p.surface_2)
                        .border_1()
                        .border_color(p.border_soft)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .text_xs()
                        .text_color(p.text)
                        .child(job.message.clone())
                        .when(job.state != RepoCreationJobState::Running, |d| {
                            d.child(
                                div()
                                    .font_family("Cascadia Code")
                                    .text_color(p.muted)
                                    .child(job.destination.clone()),
                            )
                        }),
                )
            })
            .when_some(self.error.as_ref(), |el, err| {
                el.child(
                    div()
                        .id("create-repo-error-alert")
                        .test_support()
                        .px_3()
                        .py_2()
                        .rounded(px(8.))
                        .bg(p.red_soft)
                        .text_xs()
                        .text_color(p.red)
                        .child(err.clone()),
                )
            })
    }
}

fn render_creation_dialog_footer(
    panel: &Entity<RepoCreationDialogPanel>,
    cx: &mut App,
) -> DialogFooter {
    let state = panel.read(cx);
    let job_running = state
        .job
        .as_ref()
        .is_some_and(|j| j.state == RepoCreationJobState::Running);
    let job_succeeded = state
        .job
        .as_ref()
        .is_some_and(|j| j.state == RepoCreationJobState::Succeeded);
    let submitting = state.submitting;
    let running = state.is_running();
    let can_submit = state.can_submit(cx);
    let submit_lbl = if running {
        "处理中…"
    } else if state.kind == RepoCreationKind::Clone {
        "开始克隆"
    } else {
        "初始化仓库"
    };

    let left_btn = if job_running {
        let p_cancel = panel.clone();
        flat_bordered_button("create-repo-cancel-op", CONTROL_H_REGULAR, true, 1200.0, cx)
            .label("取消操作")
            .on_click(move |_, _, cx| {
                p_cancel.update(cx, |s, cx| s.cancel_running(cx));
            })
    } else {
        flat_bordered_button("create-repo-close", CONTROL_H_REGULAR, true, 1200.0, cx)
            .gn_disabled(submitting)
            .label("关闭")
            .on_click(|_, w, cx| w.close_dialog(cx))
    };

    let right_btn = if job_succeeded {
        let p_join = panel.clone();
        style_rect_button(
            Button::new("create-repo-join-ws").custom(primary_button_variant(cx)),
            CONTROL_H_REGULAR,
            true,
            1200.0,
        )
        .gn_disabled(submitting)
        .label("加入 Workspace")
        .on_click(move |_, win, cx| {
            p_join.update(cx, |s, cx| s.add_created_to_workspace(win, cx));
        })
    } else {
        let p_sub = panel.clone();
        style_rect_button(
            Button::new("create-repo-submit").custom(primary_button_variant(cx)),
            CONTROL_H_REGULAR,
            true,
            1200.0,
        )
        .gn_disabled(!can_submit)
        .label(submit_lbl)
        .on_click(move |_, win, cx| {
            p_sub.update(cx, |s, cx| s.submit(win, cx));
        })
    };

    DialogFooter::new().child(left_btn).child(right_btn)
}

#[cfg(test)]
mod tests {
    use super::{
        branch_sync_label, format_branch_updated_at, is_branch_occupied_by_other_worktree,
    };
    use gitnest_core::{BranchInfo, RepositoryStatusSnapshot};

    fn dummy_branch(name: &str, wt: Option<&str>) -> BranchInfo {
        BranchInfo {
            name: name.into(),
            full_name: Some(format!("refs/heads/{name}")),
            is_remote: false,
            is_current: false,
            is_merged: true,
            upstream: None,
            ahead: 0,
            behind: 0,
            head_hash: "0123456789abcdef0123456789abcdef01234567".into(),
            subject: "init".into(),
            updated_at: Some("2026-10-20T08:30:00Z".into()),
            checked_out_worktree_path: wt.map(str::to_string),
        }
    }

    #[test]
    fn branch_sync_label_follows_legacy_current_branch_rule() {
        let mut snap = serde_json::from_value::<RepositoryStatusSnapshot>(serde_json::json!({
            "repositoryId": "r1",
            "worktreeId": "w1",
            "head": "0123456",
            "ahead": 0,
            "behind": 0,
            "staged": 0,
            "unstaged": 0,
            "untracked": 0,
            "conflicted": 0,
            "refreshedAt": "2026-10-20T08:30:00Z"
        }))
        .expect("snapshot");
        assert_eq!(branch_sync_label(true, Some(&snap)), "—");
        snap.upstream = Some("origin/main".into());
        assert_eq!(branch_sync_label(true, Some(&snap)), "已同步");
        assert_eq!(branch_sync_label(false, Some(&snap)), "—");
        snap.ahead = 2;
        assert_eq!(branch_sync_label(true, Some(&snap)), "↑ 2");
        snap.behind = 3;
        assert_eq!(branch_sync_label(true, Some(&snap)), "↑ 2 ↓ 3");
    }

    #[test]
    fn branch_occupancy_and_updated_at_formatting_match_legacy() {
        let b1 = dummy_branch("feat/a", Some(r"E:\work\repo-wt2"));
        assert!(is_branch_occupied_by_other_worktree(
            &b1,
            Some("e:/work/repo")
        ));
        assert!(!is_branch_occupied_by_other_worktree(
            &b1,
            Some("E:/work/repo-wt2/")
        ));
        let formatted = format_branch_updated_at(Some("2026-10-20T08:30:00Z"));
        assert!(formatted.starts_with("2026/10/"), "got {formatted}");
        assert_eq!(format_branch_updated_at(None), "—");
    }
}
