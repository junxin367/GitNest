use crate::app::{
    APP_UI_VERSION, ActiveMainSurface, CommitInspectorView, GitNestApp, RepoWorkbenchTab,
    SettingsSection,
};
use crate::app_icons::{OpenInEntry, build_open_in_entries};
use crate::history_dialogs::HistoryOpDialogKind;
use crate::icons::{
    icon_activity, icon_branch, icon_check, icon_commit, icon_copy, icon_external, icon_file_code,
    icon_history, icon_panel_right, icon_repository, icon_terminal, icon_undo, icon_warning,
};
use crate::menu_popover::{
    GnContextMenuExt as _, GnMenuItem as PopupMenuItem, MENU_SURFACE_WIDTH_PX,
    attach_open_in_file_submenu,
};
use crate::theme::GitNestPalette;
use crate::ui_primitives::GnButtonCursorExt as _;
use crate::ui_primitives::gn_input_small_p;
use crate::ui_primitives::{
    AppToastTone, CONTROL_H_COMPACT, SCROLLBAR_SAFE_GUTTER_PX, flat_bordered_button,
    flat_icon_button, push_app_toast, start_ellipsis_path, win_display_path,
};
use gitnest_core::{CommitDetail, CommitFileStat, MonitorMode, OperationState, RepositoryTarget};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    label::Label,
    scroll::ScrollableElement as _,
    tooltip::Tooltip,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::PathBuf;

fn format_commit_ref(raw: &str) -> String {
    raw.replacen("HEAD -> ", "HEAD → ", 1)
}

impl GitNestApp {
    /// 对齐原版 `DetailInspector.tsx`：右侧 320px 可折叠详情面板
    pub fn render_detail_inspector(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let show_commit = self.surface == ActiveMainSurface::RepositoryWorkbench
            && self.repo_tab == RepoWorkbenchTab::History
            && self.history_detail_open
            && self.selected_commit_detail.is_some();

        let body = if show_commit {
            if let Some(detail) = self.selected_commit_detail.clone() {
                self.render_commit_detail_inspector_body(detail, p, cx)
                    .into_any_element()
            } else {
                self.render_default_inspector_body(p, cx).into_any_element()
            }
        } else {
            self.render_default_inspector_body(p, cx).into_any_element()
        };

        div()
            .id("detail-inspector-panel")
            .test_support()
            .w(px(320.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(p.surface)
            .border_l_1()
            .border_color(p.border)
            .child(body)
    }

    fn render_commit_detail_inspector_body(
        &self,
        detail: CommitDetail,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = self.inspector_commit_view;
        let files_count = detail.files.len();
        let target_opt = self.current_target();
        let chash = detail.summary.hash.clone();
        let first_file = detail.files.first().map(|f| f.path.clone());
        let (tot_add, tot_del) = (detail.total_additions, detail.total_deletions);

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .h(px(40.))
                    .px_3()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1p5()
                    .border_b_1()
                    .border_color(p.border_soft)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .min_w_0()
                            .overflow_hidden()
                            .child(div().text_color(p.accent).child(icon_commit().xsmall()))
                            .child(
                                div()
                                    .id("insp-bc-details")
                                    .test_support()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .bg(if view == CommitInspectorView::Details {
                                        p.accent_soft
                                    } else {
                                        transparent_black()
                                    })
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(if view == CommitInspectorView::Details {
                                        p.text
                                    } else {
                                        p.muted
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.inspector_commit_view = CommitInspectorView::Details;
                                        this.commit_drawer_file = None;
                                        cx.notify();
                                    }))
                                    .child("提交详情"),
                            )
                            .child(div().text_xs().text_color(p.muted).child("›"))
                            .child(
                                div()
                                    .id("insp-bc-files")
                                    .test_support()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded(px(6.))
                                    .when(files_count > 0, |el| el.cursor_pointer())
                                    .when(files_count == 0, |el| el.opacity(0.48))
                                    .bg(if view == CommitInspectorView::Files {
                                        p.accent_soft
                                    } else {
                                        transparent_black()
                                    })
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(if view == CommitInspectorView::Files {
                                        p.text
                                    } else {
                                        p.muted
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if files_count == 0 {
                                            return;
                                        }
                                        this.inspector_commit_view = CommitInspectorView::Files;
                                        if this.commit_drawer_file.is_none()
                                            && let (Some(t), Some(fp)) = (&target_opt, &first_file)
                                        {
                                            this.open_commit_diff_drawer(
                                                t.clone(),
                                                chash.clone(),
                                                fp.clone(),
                                                window,
                                                cx,
                                            );
                                        }
                                        cx.notify();
                                    }))
                                    .child("变更文件")
                                    .child(inspector_pill(
                                        format!("{files_count}"),
                                        p.surface_3,
                                        p.text_soft,
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .flex_shrink_0()
                            .when(view == CommitInspectorView::Files, |el| {
                                el.child(
                                    div()
                                        .font_family("Cascadia Code")
                                        .text_xs()
                                        .flex()
                                        .gap_1()
                                        .child(
                                            div().text_color(p.green).child(format!("+{tot_add}")),
                                        )
                                        .child(
                                            div().text_color(p.red).child(format!("-{tot_del}")),
                                        ),
                                )
                            })
                            .child(
                                flat_icon_button("insp-close-commit", CONTROL_H_COMPACT, false, cx)
                                    .icon(IconName::Close)
                                    .tooltip("折叠详情面板")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.commit_drawer_file = None;
                                        this.history_detail_open = false;
                                        this.inspector_open = false;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(if view == CommitInspectorView::Details {
                div()
                    .id("insp-commit-scroll")
                    .flex_1()
                    .w_full()
                    .overflow_y_scrollbar()
                    .pt_3()
                    .pb_3()
                    .pl_3()
                    .pr(px(SCROLLBAR_SAFE_GUTTER_PX))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(self.render_commit_inspector_details(&detail, p, cx))
                    .into_any_element()
            } else {
                self.render_commit_inspector_files(&detail.summary.hash, detail.files, p, cx)
                    .into_any_element()
            })
    }

    fn render_commit_inspector_details(
        &self,
        detail: &CommitDetail,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let target_opt = self.current_target();
        let head_hash = target_opt
            .as_ref()
            .and_then(|t| self.runtime_snap.snapshots.get(&t.key()))
            .map(|s| s.head.clone());
        let is_head = head_hash
            .as_deref()
            .is_some_and(|hh| hh == detail.summary.hash.as_str());
        let is_stash = detail.summary.is_stash;
        let is_root = detail.summary.parent_hashes.is_empty();
        let cp_blocked_reason: Option<&'static str> = if is_stash {
            Some("储藏提交不支持拣选或还原。")
        } else if is_root {
            Some("初始根提交没有父提交，不支持拣选或还原。")
        } else if is_head {
            Some("所选提交就是当前 HEAD。")
        } else {
            None
        };
        let rv_blocked_reason: Option<&'static str> = if is_stash {
            Some("储藏提交不支持还原。")
        } else if is_root {
            Some("初始根提交没有父提交，不支持还原。")
        } else {
            None
        };
        let remote_disabled = target_opt.is_none() || is_stash;
        let branch_disabled = target_opt.is_none() || is_stash;

        let hash_copy = detail.summary.hash.clone();
        let hash_rem = detail.summary.hash.clone();
        let hash_cp = detail.summary.hash.clone();
        let hash_rv = detail.summary.hash.clone();
        let hash_br = detail.summary.hash.clone();
        let subj_cp = detail.summary.subject.clone();
        let subj_rv = detail.summary.subject.clone();
        let subj_br = detail.summary.subject.clone();
        let parents_cp = detail.summary.parent_hashes.clone();
        let parents_rv = detail.summary.parent_hashes.clone();
        let (t_rem, t_cp, t_rv, t_br) = (
            target_opt.clone(),
            target_opt.clone(),
            target_opt.clone(),
            target_opt.clone(),
        );
        let formatted_refs: Vec<String> = detail
            .summary
            .refs
            .iter()
            .map(|r| format_commit_ref(r))
            .collect();
        let refs_text = if formatted_refs.is_empty() {
            "—".to_string()
        } else {
            formatted_refs.join(", ")
        };
        let committed_fmt = short_timestamp(&detail.committed_at);
        let authored_fmt = short_timestamp(&detail.summary.authored_at);
        let time_tooltip = format!("提交时间：{committed_fmt}\n作者时间：{authored_fmt}");
        let notice = self
            .inspector_commit_notice
            .as_ref()
            .and_then(|(h, msg)| (h == &detail.summary.hash).then(|| msg.clone()));

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .pb_3()
                    .border_b_1()
                    .border_color(p.border_soft)
                    .child(
                        Label::new(detail.summary.subject.clone())
                            .selectable(true)
                            .text_sm()
                            .font_semibold()
                            .text_color(p.text),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .text_color(p.muted)
                            .child(
                                Label::new(detail.summary.author_name.clone())
                                    .selectable(true)
                                    .text_xs()
                                    .text_color(p.muted),
                            )
                            .child(
                                Label::new(detail.summary.short_hash.clone())
                                    .selectable(true)
                                    .font_family("Cascadia Code")
                                    .text_xs()
                                    .text_color(p.text_soft),
                            )
                            .child(
                                div()
                                    .id("insp-commit-dual-time")
                                    .tooltip(move |win, cx| {
                                        Tooltip::new(time_tooltip.clone()).build(win, cx)
                                    })
                                    .child(committed_fmt.clone()),
                            ),
                    )
                    .when(!formatted_refs.is_empty(), |box_el| {
                        box_el.child(
                            div().flex().flex_wrap().gap_1().children(
                                formatted_refs
                                    .into_iter()
                                    .take(6)
                                    .map(|r| inspector_pill(r, p.accent_soft, p.accent)),
                            ),
                        )
                    })
                    .when(!detail.body.trim().is_empty(), |box_el| {
                        box_el.child(
                            div().pt_1().child(
                                Label::new(detail.body.trim().to_string())
                                    .selectable(true)
                                    .text_xs()
                                    .text_color(p.text_soft),
                            ),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .pb_3()
                    .border_b_1()
                    .border_color(p.border_soft)
                    .child(inspector_section_title("提交信息", None, p))
                    .child(inspector_kv_row("Commit", detail.summary.hash.clone(), p))
                    .child(inspector_kv_row("分支", refs_text, p))
                    .child(inspector_kv_row(
                        "作者",
                        detail.summary.author_name.clone(),
                        p,
                    ))
                    .child(inspector_kv_row("提交时间", committed_fmt, p))
                    .child(inspector_kv_row("作者时间", authored_fmt, p)),
            )
            .child(self.render_commit_quick_actions(
                (hash_copy, hash_rem, hash_cp, hash_rv, hash_br),
                (subj_cp, subj_rv, subj_br),
                (parents_cp, parents_rv),
                (t_rem, t_cp, t_rv, t_br),
                (
                    remote_disabled,
                    branch_disabled,
                    cp_blocked_reason,
                    rv_blocked_reason,
                ),
                notice,
                p,
                cx,
            ))
    }
}

impl GitNestApp {
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn render_commit_quick_actions(
        &self,
        hashes: (String, String, String, String, String),
        subjects: (String, String, String),
        parents: (Vec<String>, Vec<String>),
        targets: (
            Option<RepositoryTarget>,
            Option<RepositoryTarget>,
            Option<RepositoryTarget>,
            Option<RepositoryTarget>,
        ),
        flags: (bool, bool, Option<&'static str>, Option<&'static str>),
        notice: Option<String>,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (hash_copy, hash_rem, hash_cp, hash_rv, hash_br) = hashes;
        let (subj_cp, subj_rv, subj_br) = subjects;
        let (parents_cp, parents_rv) = parents;
        let (t_rem, t_cp, t_rv, t_br) = targets;
        let (remote_disabled, branch_disabled, cp_blocked, rv_blocked) = flags;
        let cp_disabled = t_cp.is_none() || cp_blocked.is_some();
        let rv_disabled = t_rv.is_none() || rv_blocked.is_some();

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(inspector_section_title("快捷操作", None, p))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1p5()
                    .child(
                        flat_bordered_button("insp-act-copy", CONTROL_H_COMPACT, true, 1200.0, cx)
                            .icon(icon_copy().xsmall())
                            .label("复制 ID")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(hash_copy.clone()));
                                this.inspector_commit_notice =
                                    Some((hash_copy.clone(), "Commit ID 已复制。".to_string()));
                                cx.notify();
                            })),
                    )
                    .child(
                        flat_bordered_button(
                            "insp-act-remote",
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                            cx,
                        )
                        .gn_disabled(remote_disabled)
                        .icon(icon_external().xsmall())
                        .label("远程查看")
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                if let Some(t) = &t_rem {
                                    this.open_commit_in_remote_browser(
                                        t.clone(),
                                        hash_rem.clone(),
                                        window,
                                        cx,
                                    );
                                }
                            },
                        )),
                    )
                    .child(
                        flat_bordered_button("insp-act-cp", CONTROL_H_COMPACT, true, 1200.0, cx)
                            .gn_disabled(cp_disabled)
                            .tooltip(cp_blocked.unwrap_or("将此提交拣选到当前分支"))
                            .icon(icon_commit().xsmall())
                            .label("拣选提交")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(t) = &t_cp {
                                    this.open_history_operation_dialog_full(
                                        HistoryOpDialogKind::CherryPick,
                                        t.clone(),
                                        hash_cp.clone(),
                                        subj_cp.clone(),
                                        None,
                                        parents_cp.clone(),
                                        window,
                                        cx,
                                    );
                                }
                            })),
                    )
                    .child(
                        flat_bordered_button(
                            "insp-act-revert",
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                            cx,
                        )
                        .gn_disabled(rv_disabled)
                        .tooltip(rv_blocked.unwrap_or("创建反向提交抵消此提交变更"))
                        .icon(icon_undo().xsmall())
                        .label("还原此提交")
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                if let Some(t) = &t_rv {
                                    this.open_history_operation_dialog_full(
                                        HistoryOpDialogKind::Revert,
                                        t.clone(),
                                        hash_rv.clone(),
                                        subj_rv.clone(),
                                        None,
                                        parents_rv.clone(),
                                        window,
                                        cx,
                                    );
                                }
                            },
                        )),
                    )
                    .child(
                        flat_bordered_button(
                            "insp-act-branch",
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                            cx,
                        )
                        .gn_disabled(branch_disabled)
                        .icon(icon_branch().xsmall())
                        .label("创建分支")
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                if let Some(t) = &t_br {
                                    this.open_create_branch_from_commit_dialog(
                                        t.clone(),
                                        hash_br.clone(),
                                        subj_br.clone(),
                                        window,
                                        cx,
                                    );
                                }
                            },
                        )),
                    ),
            )
            .when_some(notice, |el, msg| {
                el.child(
                    div()
                        .id("insp-commit-action-notice")
                        .test_support()
                        .flex()
                        .items_center()
                        .gap_2()
                        .p_2()
                        .rounded(px(7.))
                        .bg(p.surface_2)
                        .border_1()
                        .border_color(p.border_soft)
                        .text_xs()
                        .text_color(p.text_soft)
                        .child(div().text_color(p.accent).child(icon_activity().xsmall()))
                        .child(msg),
                )
            })
    }

    fn render_default_inspector_body(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .h(px(42.))
                    .px_3()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(p.border_soft)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_semibold()
                            .text_color(p.text)
                            .child(icon_panel_right().xsmall())
                            .child("上下文详情"),
                    )
                    .child(
                        flat_icon_button("insp-close-default", CONTROL_H_COMPACT, false, cx)
                            .icon(IconName::Close)
                            .tooltip("折叠详情面板")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_inspector_open(cx);
                            })),
                    ),
            )
            .child(
                div()
                    .id("insp-default-scroll")
                    .flex_1()
                    .w_full()
                    .overflow_y_scrollbar()
                    .pt_3()
                    .pb_3()
                    .pl_3()
                    .pr(px(SCROLLBAR_SAFE_GUTTER_PX))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(self.render_inspector_repo_section(p))
                    .child(self.render_inspector_auth_section(p, cx))
                    .child(self.render_inspector_workspace_section(p, cx))
                    .child(self.render_inspector_monitor_section(p))
                    .child(self.render_inspector_runtime_section(p))
                    .child(self.render_inspector_git_env_section(p))
                    .child(self.render_inspector_security_section(p)),
            )
    }
}

impl GitNestApp {
    fn render_inspector_repo_section(&self, p: GitNestPalette) -> impl IntoElement + use<> {
        let ws = &self.runtime_snap.workspace;
        let selected_target = self.current_target();
        let selected_wt = selected_target
            .as_ref()
            .and_then(|t| ws.find_worktree(&t.worktree_id));
        let selected_snap = selected_target
            .as_ref()
            .and_then(|t| self.runtime_snap.snapshots.get(&t.key()));

        let (snap_pill_label, snap_bg, snap_fg) = match selected_snap {
            Some(s) if s.error.is_some() => ("读取失败", p.red_soft, p.red),
            Some(s) if s.refresh_pending => ("刷新中", p.blue_soft, p.blue),
            Some(s) if s.stale => ("缓存", p.blue_soft, p.blue),
            Some(_) => ("已刷新", p.green_soft, p.green),
            None => ("未选择", p.surface_2, p.muted),
        };

        div()
            .flex()
            .flex_col()
            .gap_2()
            .pb_3()
            .border_b_1()
            .border_color(p.border_soft)
            .child(inspector_section_title(
                "当前仓库",
                Some((snap_pill_label, snap_bg, snap_fg)),
                p,
            ))
            .child(if let Some(wt) = selected_wt {
                let branch = selected_snap
                    .and_then(|s| s.branch.clone())
                    .or_else(|| wt.branch.clone())
                    .unwrap_or_else(|| "detached".into());
                let changes = selected_snap.map_or(0, |s| s.total_changes());
                let sync = selected_snap.filter(|s| s.upstream.is_some()).map_or_else(
                    || "无上游".to_string(),
                    |s| format!("↑{} ↓{}", s.ahead, s.behind),
                );
                let refreshed = selected_snap
                    .map(|s| short_timestamp(&s.refreshed_at))
                    .unwrap_or_else(|| "等待刷新".into());
                let err_msg = selected_snap.and_then(|s| s.error.clone());
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .p_2()
                            .rounded(px(8.))
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.border_soft)
                            .child(
                                div()
                                    .w(px(30.))
                                    .h(px(30.))
                                    .flex_shrink_0()
                                    .rounded(px(7.))
                                    .bg(p.accent_soft)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(p.accent)
                                    .child(icon_repository().xsmall()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .truncate()
                                            .text_color(p.text)
                                            .child(wt.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .truncate()
                                            .text_color(p.muted)
                                            .child(win_display_path(&wt.path)),
                                    ),
                            ),
                    )
                    .child(inspector_kv_row("分支", branch, p))
                    .child(inspector_kv_row("变更", format!("{changes} 个"), p))
                    .child(inspector_kv_row("同步", sync, p))
                    .child(inspector_kv_row("更新时间", refreshed, p))
                    .when_some(err_msg, |el, msg| {
                        el.child(
                            div()
                                .flex()
                                .items_start()
                                .gap_1p5()
                                .p_2()
                                .rounded(px(6.))
                                .bg(p.red_soft)
                                .text_xs()
                                .text_color(p.red)
                                .child(icon_warning().xsmall())
                                .child(msg),
                        )
                    })
                    .into_any_element()
            } else {
                div()
                    .py_2()
                    .text_xs()
                    .text_color(p.muted)
                    .child("从侧栏或仓库状态表选择一个仓库。")
                    .into_any_element()
            })
    }

    fn render_inspector_auth_section(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .pb_3()
            .border_b_1()
            .border_color(p.border_soft)
            .child(inspector_section_title(
                "认证来源",
                Some(("系统 Git", p.green_soft, p.green)),
                p,
            ))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .p_2p5()
                    .rounded(px(7.))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border_soft)
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_shrink_0()
                            .pt_0p5()
                            .text_color(p.accent)
                            .child(icon_terminal().xsmall()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(p.text_soft)
                            .child("远程操作直接继承系统 Credential Helper、SSH Agent 和全局 Git 配置。"),
                    ),
            )
            .child(
                flat_bordered_button("insp-open-auth-settings", CONTROL_H_COMPACT, true, 1200.0, cx)
                    .w_full()
                    .icon(IconName::Settings)
                    .label("认证设置")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.navigate_to_settings_section(SettingsSection::Account, cx);
                    })),
            )
    }

    fn render_inspector_workspace_section(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ws = &self.runtime_snap.workspace;
        let draft_name = self
            .inspector_ws_name_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let can_save_name = !draft_name.is_empty() && draft_name != ws.name;

        div()
            .flex()
            .flex_col()
            .gap_2()
            .pb_3()
            .border_b_1()
            .border_color(p.border_soft)
            .child(inspector_section_title(
                "Workspace 详情",
                Some((
                    if ws.schema_version == 2 {
                        "Schema v2"
                    } else {
                        "Schema"
                    },
                    p.blue_soft,
                    p.blue,
                )),
                p,
            ))
            .child(inspector_kv_row(
                "根目录",
                ws.path
                    .as_deref()
                    .map(win_display_path)
                    .unwrap_or_else(|| "尚未设置".into()),
                p,
            ))
            .child(inspector_kv_row(
                "仓库",
                format!("{} 个", ws.repositories.len()),
                p,
            ))
            .child(inspector_kv_row(
                "Worktrees",
                format!("{} 个", ws.worktrees.len()),
                p,
            ))
            .child(inspector_kv_row(
                "分组",
                format!("{} 个", ws.groups.len()),
                p,
            ))
            .child(inspector_kv_row(
                "扫描问题",
                format!("{} 个", ws.scan_issues.len()),
                p,
            ))
            .child(inspector_kv_row(
                "最近扫描",
                ws.last_scanned_at
                    .as_deref()
                    .map(short_timestamp)
                    .unwrap_or_else(|| "尚未扫描".into()),
                p,
            ))
            .child(
                div()
                    .pt_1()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().text_xs().text_color(p.muted).child("Workspace 名称"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .flex_1()
                                    .child(gn_input_small_p(&self.inspector_ws_name_input, p)),
                            )
                            .child(
                                Button::new("insp-ws-rename-save")
                                    .h(px(CONTROL_H_COMPACT))
                                    .min_w(px(54.))
                                    .primary()
                                    .gn_disabled(!can_save_name)
                                    .tooltip(if can_save_name {
                                        "保存 Workspace 新名称"
                                    } else {
                                        "名称为空或未发生变化"
                                    })
                                    .label("保存")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.save_inspector_workspace_name(window, cx);
                                    })),
                            ),
                    ),
            )
    }

    fn render_inspector_monitor_section(&self, p: GitNestPalette) -> impl IntoElement + use<> {
        let op_active = self.runtime_snap.operations.iter().any(|op| {
            matches!(
                op.state,
                OperationState::Queued | OperationState::Running | OperationState::Cancelling
            )
        });
        let (label, bg, fg) = match self.runtime_snap.monitor.mode {
            MonitorMode::Polling => ("轮询", p.yellow_soft, p.yellow),
            _ if op_active || self.header_refreshing => ("刷新中", p.blue_soft, p.blue),
            MonitorMode::Watching => ("已连接", p.green_soft, p.green),
            _ => ("初始化", p.surface_2, p.muted),
        };
        div()
            .id("insp-section-monitor")
            .test_support()
            .flex()
            .flex_col()
            .gap_2()
            .pb_3()
            .border_b_1()
            .border_color(p.border_soft)
            .child(inspector_section_title(
                "运行状态",
                Some((label, bg, fg)),
                p,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .p_2p5()
                    .rounded(px(8.))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border_soft)
                    .child(
                        div()
                            .w(px(32.))
                            .h(px(32.))
                            .flex_shrink_0()
                            .rounded(px(8.))
                            .bg(p.green_soft)
                            .text_color(p.green)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon_check().small()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .overflow_hidden()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child("本地服务已连接"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.text_soft)
                                    .child("应用可以安全读取 Workspace 与 Git 状态。"),
                            ),
                    ),
            )
    }

    fn render_inspector_runtime_section(&self, p: GitNestPalette) -> impl IntoElement + use<> {
        div()
            .id("insp-section-runtime")
            .test_support()
            .flex()
            .flex_col()
            .gap_1p5()
            .pb_3()
            .border_b_1()
            .border_color(p.border_soft)
            .child(inspector_section_title("运行时", None, p))
            .child(inspector_kv_row("应用", APP_UI_VERSION.to_string(), p))
            .child(inspector_kv_row("GPUI", "1.1.0".to_string(), p))
            .child(inspector_kv_row(
                "平台",
                std::env::consts::OS.to_string(),
                p,
            ))
    }

    fn render_inspector_git_env_section(&self, p: GitNestPalette) -> impl IntoElement + use<> {
        let git_err = self.runtime_snap.git_error.clone();
        let pill = if git_err.is_some() {
            ("不可用", p.red_soft, p.red)
        } else {
            ("已检测", p.green_soft, p.green)
        };
        let env_d = &self.git_env_details;
        div()
            .id("insp-section-git-env")
            .test_support()
            .flex()
            .flex_col()
            .gap_1p5()
            .pb_3()
            .border_b_1()
            .border_color(p.border_soft)
            .child(inspector_section_title("Git for Windows", Some(pill), p))
            .child(if let Some(err) = git_err {
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .p_2p5()
                    .rounded(px(7.))
                    .bg(p.red_soft)
                    .text_xs()
                    .text_color(p.red)
                    .child(icon_warning().xsmall())
                    .child(err)
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(inspector_kv_row(
                        "版本",
                        self.runtime_snap
                            .git_version
                            .clone()
                            .unwrap_or_else(|| "检测中…".into()),
                        p,
                    ))
                    .child(inspector_kv_row(
                        "可执行文件",
                        win_display_path(&env_d.executable_path),
                        p,
                    ))
                    .child(inspector_kv_row("Git LFS", env_d.lfs_display.clone(), p))
                    .child(inspector_kv_row(
                        "凭据助手",
                        format!("{} 个", env_d.credential_helpers_count),
                        p,
                    ))
                    .child(inspector_kv_row("SSH", env_d.ssh_display.clone(), p))
                    .into_any_element()
            })
    }

    fn render_inspector_security_section(&self, p: GitNestPalette) -> impl IntoElement + use<> {
        div()
            .id("insp-section-security")
            .test_support()
            .flex()
            .flex_col()
            .gap_2()
            .child(inspector_section_title("安全保护", None, p))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .p_2p5()
                    .rounded(px(7.))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border_soft)
                    .child(
                        div()
                            .flex_shrink_0()
                            .pt_0p5()
                            .text_color(p.yellow)
                            .child(icon_warning().xsmall()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(p.text_soft)
                            .child("页面无法直接访问 Node.js；外部导航、新窗口和未授权请求会被应用阻止。"),
                    ),
            )
    }
}

fn inspector_section_title(
    title: &'static str,
    pill: Option<(&'static str, Hsla, Hsla)>,
    p: GitNestPalette,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(p.text_soft)
                .child(title),
        )
        .when_some(pill, |el, (txt, bg, fg)| {
            el.child(inspector_pill(txt.to_string(), bg, fg))
        })
}

pub(crate) fn inspector_pill(text: String, bg: Hsla, fg: Hsla) -> Div {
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

fn inspector_kv_row(label: &'static str, value: String, p: GitNestPalette) -> impl IntoElement {
    div()
        .flex()
        .items_start()
        .justify_between()
        .gap_2()
        .min_w_0()
        .overflow_hidden()
        .text_xs()
        .child(div().flex_shrink_0().text_color(p.muted).child(label))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .justify_end()
                .overflow_hidden()
                .child(
                    Label::new(value)
                        .selectable(true)
                        .text_xs()
                        .text_right()
                        .truncate()
                        .text_color(p.text),
                ),
        )
}

impl GitNestApp {
    fn render_commit_inspector_files(
        &self,
        commit_hash: &str,
        files: Vec<CommitFileStat>,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        if files.is_empty() {
            return div()
                .id("insp-commit-scroll")
                .flex_1()
                .w_full()
                .pt_3()
                .px_3()
                .py_6()
                .text_xs()
                .text_color(p.muted)
                .child("没有变更文件。")
                .into_any_element();
        }
        let total_files = files.len();
        let files_arc = std::sync::Arc::new(files);
        let scroll_handle = self.inspector_files_scroll_handle.clone();
        let target_opt: Option<RepositoryTarget> = self.current_target();
        let wt_root = target_opt
            .as_ref()
            .and_then(|t| self.runtime_snap.workspace.find_worktree(&t.worktree_id))
            .map(|w| PathBuf::from(&w.path));
        let open_in_entries = std::sync::Arc::new(build_open_in_entries(&self.discovered_tools));
        let entity = cx.entity().clone();
        let chash = commit_hash.to_string();

        div()
            .id("insp-commit-scroll")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .pt_2()
            .child(
                uniform_list(
                    "insp-commit-files-uniform-list",
                    total_files,
                    move |range: std::ops::Range<usize>, _window, cx| {
                        range
                            .filter_map(|ix| {
                                let file = files_arc.get(ix)?.clone();
                                let active = entity
                                    .read(cx)
                                    .commit_drawer_file
                                    .as_ref()
                                    .is_some_and(|(h, fp)| h == &chash && fp == &file.path);
                                Some(
                                    render_single_inspector_commit_file_row(
                                        ix,
                                        &file,
                                        &chash,
                                        active,
                                        target_opt.clone(),
                                        wt_root.as_deref(),
                                        &open_in_entries,
                                        entity.clone(),
                                        p,
                                    )
                                    .into_any_element(),
                                )
                            })
                            .collect()
                    },
                )
                .size_full()
                .track_scroll(&scroll_handle),
            )
            .vertical_scrollbar(&scroll_handle)
            .into_any_element()
    }
}

#[allow(clippy::too_many_arguments)]
fn render_single_inspector_commit_file_row(
    ix: usize,
    file: &CommitFileStat,
    chash: &str,
    active: bool,
    target_opt: Option<RepositoryTarget>,
    wt_root: Option<&std::path::Path>,
    open_in_entries: &std::sync::Arc<Vec<OpenInEntry>>,
    entity: Entity<GitNestApp>,
    p: GitNestPalette,
) -> impl IntoElement {
    let norm_path = file.path.replace('\\', "/");
    let (dir_part, name_part) = match norm_path.rsplit_once('/') {
        Some((d, n)) => (Some(format!("{d}/")), n.to_string()),
        None => (None, norm_path.clone()),
    };
    let t_click = target_opt.clone();
    let t_menu = target_opt;
    let h_click = chash.to_string();
    let fp_click = file.path.clone();
    let fp_tip = norm_path;
    let fp_menu = file.path.clone();
    let abs_path = wt_root.map(|root| root.join(file.path.replace('/', "\\")));
    let entries_menu = (**open_in_entries).clone();
    let ent_click = entity.clone();
    let ent_menu = entity;

    div()
        .h(px(46.))
        .w_full()
        .pl_3()
        .pr(px(SCROLLBAR_SAFE_GUTTER_PX))
        .pb_1()
        .child(
            div()
                .id(("insp-file", ix))
                .test_support()
                .size_full()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .px_2()
                .rounded(px(6.))
                .cursor_pointer()
                .bg(if active { p.accent_soft } else { p.surface })
                .border_l_2()
                .border_color(if active {
                    p.accent
                } else {
                    gpui_kit::transparent_black()
                })
                .when(!active, |el| el.hover(|s| s.bg(p.surface_hover)))
                .tooltip(move |win, cx| Tooltip::new(fp_tip.clone()).build(win, cx))
                .on_click(move |_, window, cx| {
                    if let Some(t) = &t_click {
                        let tgt = t.clone();
                        let h = h_click.clone();
                        let fp = fp_click.clone();
                        ent_click.update(cx, |app, cx| {
                            app.open_commit_diff_drawer(tgt, h, fp, window, cx);
                        });
                    }
                })
                .context_menu(move |mut menu, window, cx| {
                    let cp_rel = fp_menu.clone();
                    let hist_rel = fp_menu.clone();
                    let t_hist = t_menu.clone();
                    let ent_hist = ent_menu.clone();
                    menu = menu
                        .min_w(px(MENU_SURFACE_WIDTH_PX))
                        .max_w(px(MENU_SURFACE_WIDTH_PX));
                    if let Some(tgt) = t_hist {
                        menu = menu.item(
                            PopupMenuItem::new("文件历史")
                                .icon(icon_history().small())
                                .on_click(move |_, win, cx| {
                                    ent_hist.update(cx, |app, cx| {
                                        app.open_file_history_dialog(
                                            tgt.clone(),
                                            hist_rel.clone(),
                                            win,
                                            cx,
                                        );
                                    });
                                }),
                        );
                    }
                    menu = menu
                        .item(
                            PopupMenuItem::new("复制相对路径")
                                .icon(icon_copy().small())
                                .on_click(move |_, win, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        cp_rel.clone(),
                                    ));
                                    push_app_toast(
                                        win,
                                        cx,
                                        "文件路径已复制",
                                        cp_rel.clone(),
                                        AppToastTone::Success,
                                    );
                                }),
                        )
                        .separator();
                    attach_open_in_file_submenu(
                        menu,
                        abs_path.clone(),
                        entries_menu.clone(),
                        window,
                        cx,
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .child(div().text_color(p.muted).child(icon_file_code().xsmall()))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .truncate()
                                        .text_color(p.text)
                                        .child(name_part),
                                )
                                .when_some(dir_part, |d_el, dir| {
                                    d_el.child(
                                        start_ellipsis_path(dir).text_xs().text_color(p.muted),
                                    )
                                }),
                        ),
                )
                .child(if file.binary {
                    inspector_pill("二进制".into(), p.surface_2, p.muted).into_any_element()
                } else {
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .flex_shrink_0()
                        .child(
                            div()
                                .text_color(p.green)
                                .child(format!("+{}", file.additions.unwrap_or(0))),
                        )
                        .child(
                            div()
                                .text_color(p.red)
                                .child(format!("-{}", file.deletions.unwrap_or(0))),
                        )
                        .into_any_element()
                }),
        )
}

pub(crate) fn short_timestamp(raw: &str) -> String {
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(raw) {
        dt.with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string()
    } else {
        raw.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::format_commit_ref;

    #[test]
    fn formats_commit_head_arrow_like_legacy_detail_inspector() {
        assert_eq!(format_commit_ref("HEAD -> main"), "HEAD → main");
        assert_eq!(format_commit_ref("origin/main"), "origin/main");
    }
}
