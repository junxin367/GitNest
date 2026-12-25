use crate::app::{GitNestApp, RepoWorkbenchTab};
use crate::dialogs::HistoryOpDialogKind;
use crate::icons::{icon_branch, icon_commit, icon_history, icon_merge, icon_tag, icon_undo};
use crate::theme::{GitNestPalette, dag_lane_color, stash_node_color};
use crate::ui_primitives::{
    CONTROL_H_COMPACT, empty_state_block, filter_bar_row, flat_bordered_button,
    no_results_state_block, skeleton_list_rows, style_rect_button,
};
use gitnest_core::{CommitGraphRow, GitNestCommand, RepositoryTarget, StashAction};
use gpui_kit::component::{
    Disableable as _, Icon, IconName, Sizable as _, StyledExt as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    input::Input,
    menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem},
    notification::NotificationType,
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

const LANE_SPACING: f32 = 14.0;
const LANE_LEFT_PAD: f32 = 12.0;
const ROW_HEIGHT: f32 = 38.0;

impl GitNestApp {
    pub fn render_history_workbench(
        &self,
        target: &RepositoryTarget,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let snap = self.runtime_snap.snapshots.get(&target.key());
        let workflow_opt = snap.map(|s| s.workflow.clone()).filter(|w| w.kind.is_active());
        let conflicted_count = snap.map_or(0, |s| s.conflicted);
        let drawer_open = self.commit_drawer_file.is_some();

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(p.surface)
            .when_some(workflow_opt, |el, wf| {
                el.child(self.render_active_workflow_banner(target, &wf, conflicted_count, cx))
            })
            .child(self.render_history_panel_header(target, cx))
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .flex()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .overflow_hidden()
                            .child(self.render_commit_dag_list(target, cx)),
                    )
                    .when(drawer_open, |el| el.child(self.render_commit_diff_drawer(cx))),
            )
    }

    fn render_history_panel_header(
        &self,
        target: &RepositoryTarget,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let has_active_filter = !self.history_keyword_input.read(cx).value().trim().is_empty()
            || !self.history_author_input.read(cx).value().trim().is_empty()
            || !self.history_path_input.read(cx).value().trim().is_empty();
        let show_filter_bar = self.history_filter_open || has_active_filter;
        let ref_label = self.history_ref_filter.clone().unwrap_or_else(|| {
            if self.history_all_branches {
                "Show All".into()
            } else {
                "当前 HEAD".into()
            }
        });
        let scope_caption = format!("{} · {} 条", ref_label, self.history_rows.len());
        let head_subj = self.history_rows.first().map(|r| r.commit.subject.clone());
        let (t_ops, t_all, t_head, t_ref) = (
            target.clone(),
            target.clone(),
            target.clone(),
            target.clone(),
        );
        let branch_names: Vec<String> = self.branches.iter().take(28).map(|b| b.name.clone()).collect();
        let entity = cx.entity().clone();
        let e_ops = entity.clone();

        div()
            .flex()
            .flex_col()
            .w_full()
            .bg(p.surface)
            .child(
                div()
                    .h(px(40.))
                    .px_3()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .border_b_1()
                    .border_color(p.border_soft)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .overflow_hidden()
                            .child(div().text_color(p.accent).child(icon_history().xsmall()))
                            .child(div().text_xs().font_semibold().text_color(p.text).child("提交历史"))
                            .child(div().text_xs().truncate().text_color(p.muted).child(scope_caption)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .flex_shrink_0()
                            .child(
                                flat_bordered_button("hist-commit-ops", CONTROL_H_COMPACT, true, 1200.0, cx)
                                    .label("提交操作")
                                    .dropdown_caret(true)
                                    .disabled(head_subj.is_none())
                                    .dropdown_menu(move |menu, _, _| {
                                        let (e_am, e_un) = (e_ops.clone(), e_ops.clone());
                                        let (t_am, t_un) = (t_ops.clone(), t_ops.clone());
                                        let hs = head_subj.clone().unwrap_or_default();
                                        menu.min_w(px(224.)).item(
                                            PopupMenuItem::new("修改最近一次提交（Amend）…")
                                                .icon(icon_commit().small())
                                                .on_click(move |_, window, cx| {
                                                    let hs_c = hs.clone();
                                                    e_am.update(cx, |app, cx| {
                                                        app.switch_repo_tab(
                                                            RepoWorkbenchTab::Changes,
                                                            t_am.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                        if app.commit_subject_input.read(cx).value().trim().is_empty() {
                                                            app.commit_subject_input.update(cx, |s, cx| s.set_value(hs_c, window, cx));
                                                        }
                                                        app.commit_subject_input.update(cx, |s, cx| s.focus(window, cx));
                                                    });
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("撤销最近提交（保留修改）…")
                                                .icon(icon_undo().small())
                                                .on_click(move |_, window, cx| {
                                                    e_un.update(cx, |app, cx| {
                                                        app.request_command_with_preflight(
                                                            GitNestCommand::SoftUndoLastCommit { target: t_un.clone() },
                                                            window,
                                                            cx,
                                                        );
                                                    });
                                                }),
                                        )
                                    }),
                            )
                            .child(div().text_xs().text_color(p.muted).child("查看"))
                            .child({
                                let is_show_all = self.history_all_branches && self.history_ref_filter.is_none();
                                let is_cur_head = !self.history_all_branches && self.history_ref_filter.is_none();
                                let cur_ref = self.history_ref_filter.clone();
                                flat_bordered_button("hist-ref-dropdown", CONTROL_H_COMPACT, true, 1200.0, cx)
                                    .icon(icon_branch().xsmall())
                                    .label(ref_label)
                                    .dropdown_caret(true)
                                    .dropdown_menu(move |mut menu, _, _| {
                                        let (ta, th) = (t_all.clone(), t_head.clone());
                                        let (e_all, e_head) = (entity.clone(), entity.clone());
                                        menu = menu.min_w(px(216.)).check_side(gpui_kit::component::Side::Right)
                                            .item(PopupMenuItem::new("Show All (全部分支)").checked(is_show_all).on_click(move |_, window, cx| {
                                                e_all.update(cx, |app, cx| {
                                                    app.history_all_branches = true;
                                                    app.history_ref_filter = None;
                                                    app.reload_commit_history(ta.clone(), window, cx);
                                                });
                                            }))
                                            .item(PopupMenuItem::new("当前 HEAD").checked(is_cur_head).on_click(move |_, window, cx| {
                                                e_head.update(cx, |app, cx| {
                                                    app.history_all_branches = false;
                                                    app.history_ref_filter = None;
                                                    app.reload_commit_history(th.clone(), window, cx);
                                                });
                                            }))
                                            .separator()
                                            .label("按分支/引用筛选");
                                        for b in &branch_names {
                                            let (bn, eb, tb) = (b.clone(), entity.clone(), t_ref.clone());
                                            menu = menu.item(PopupMenuItem::new(bn.clone()).checked(cur_ref.as_deref() == Some(bn.as_str())).on_click(move |_, window, cx| {
                                                eb.update(cx, |app, cx| {
                                                    app.history_ref_filter = Some(bn.clone());
                                                    app.reload_commit_history(tb.clone(), window, cx);
                                                });
                                            }));
                                        }
                                        menu
                                    })
                            })
                            .child(
                                if show_filter_bar {
                                    style_rect_button(Button::new("hist-filter-toggle").primary(), CONTROL_H_COMPACT, true, 1200.0)
                                } else {
                                    flat_bordered_button("hist-filter-toggle", CONTROL_H_COMPACT, true, 1200.0, cx)
                                }
                                .icon(Icon::new(IconName::Search).xsmall())
                                .label(if has_active_filter { "筛选 · 已应用" } else { "筛选" })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.history_filter_open = !this.history_filter_open;
                                    cx.notify();
                                })),
                            ),
                    ),
            )
            .when(show_filter_bar, |el| {
                let (t_enter, t_query, t_reset) = (target.clone(), target.clone(), target.clone());
                el.child(
                    filter_bar_row()
                        .id("history-filter-bar")
                        .px_3()
                        .py_2()
                        .border_b_1()
                        .border_color(p.border_soft)
                        .bg(p.surface)
                        .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                            if ev.keystroke.key.eq_ignore_ascii_case("enter") {
                                this.reload_commit_history(t_enter.clone(), window, cx);
                            }
                        }))
                        .child(div().w(px(236.)).child(Input::new(&self.history_keyword_input).h(px(CONTROL_H_COMPACT)).cleanable(true).prefix(IconName::Search)))
                        .child(div().w(px(120.)).child(Input::new(&self.history_author_input).h(px(CONTROL_H_COMPACT)).cleanable(true)))
                        .child(div().w(px(128.)).child(Input::new(&self.history_path_input).h(px(CONTROL_H_COMPACT)).cleanable(true)))
                        .child(
                            style_rect_button(Button::new("hist-filter-submit").primary(), CONTROL_H_COMPACT, true, 1200.0)
                                .loading(self.history_loading)
                                .label("搜索历史")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.reload_commit_history(t_query.clone(), window, cx);
                                })),
                        )
                        .child(
                            flat_bordered_button("hist-filter-reset", CONTROL_H_COMPACT, true, 1200.0, cx)
                                .label("清除条件")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.clear_history_filters_and_reload(t_reset.clone(), window, cx);
                                })),
                        ),
                )
            })
    }

    fn render_commit_dag_list(
        &self,
        target: &RepositoryTarget,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if self.history_rows.is_empty() {
            let p = GitNestPalette::from_cx(cx);
            if self.history_loading {
                // DESIGN.md 28 / 102：整行纯骨架，无冗余“正在构建…”文字
                return skeleton_list_rows(8, ROW_HEIGHT, p).into_any_element();
            }
            let has_filter = !self.history_keyword_input.read(cx).value().trim().is_empty()
                || !self.history_author_input.read(cx).value().trim().is_empty()
                || !self.history_path_input.read(cx).value().trim().is_empty()
                || self.history_ref_filter.is_some();
            if has_filter {
                let t_clear = target.clone();
                return no_results_state_block(
                    icon_commit(),
                    "未匹配到提交记录",
                    "当前引用或筛选条件未匹配到提交，可清除筛选条件后重试。",
                    flat_bordered_button("hist-empty-clear", CONTROL_H_COMPACT, true, 1200.0, cx)
                        .label("清除筛选条件")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.clear_history_filters_and_reload(t_clear.clone(), window, cx);
                        }))
                        .into_any_element(),
                    p,
                )
                .into_any_element();
            }
            return empty_state_block(
                icon_commit(),
                "当前仓库尚无提交记录",
                "在变更页暂存文件并完成首次提交后，提交图谱将显示在这里。",
                None,
                p,
            )
            .into_any_element();
        }

        let max_lanes_seen = self
            .history_rows
            .iter()
            .map(|r| r.max_lanes)
            .max()
            .unwrap_or(1)
            .clamp(1, 12);
        let graph_col_w = LANE_LEFT_PAD * 2.0 + (max_lanes_seen as f32) * LANE_SPACING;
        let row_elements: Vec<_> = self
            .history_rows
            .iter()
            .enumerate()
            .map(|(ix, row)| self.render_single_dag_row(ix, row, graph_col_w, target, cx))
            .collect();
        let has_more = self.history_has_more;
        let t_more = target.clone();
        let p = GitNestPalette::from_cx(cx);

        div()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .child(
                // 历史列表表头：对齐原版「关系图 | 提交说明 | 提交时间 | 作者 | 提交」
                div()
                    .h(px(34.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .pr_3()
                    .overflow_hidden()
                    .bg(p.surface_2)
                    .border_b_1()
                    .border_color(p.border_soft)
                    .text_xs()
                    .font_medium()
                    .text_color(p.muted)
                    .child(div().w(px(graph_col_w)).flex_shrink_0().pl_2().whitespace_nowrap().child("关系图"))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().truncate().child("提交说明"))
                    .child(div().w(px(116.)).flex_shrink_0().whitespace_nowrap().child("提交时间"))
                    .child(div().w(px(92.)).flex_shrink_0().whitespace_nowrap().child("作者"))
                    .child(div().w(px(64.)).flex_shrink_0().whitespace_nowrap().child("提交")),
            )
            .child(
                div()
                    .id("history-dag-scroll")
                    .flex_1()
                    .flex()
                    .flex_col()
                    .w_full()
                    .overflow_y_scrollbar()
                    .children(row_elements)
                    .when(has_more, |el| {
                        el.child(
                            div()
                                .py_3()
                                .flex()
                                .justify_center()
                                .child(
                                    flat_bordered_button("hist-load-more", CONTROL_H_COMPACT, true, 1200.0, cx)
                                        .loading(self.history_loading)
                                        .label(format!("加载更多提交（当前 {} 条）", self.history_rows.len()))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.history_limit += 200;
                                            this.reload_commit_history(t_more.clone(), window, cx);
                                        })),
                                ),
                        )
                    })
                    .when(!has_more, |el| {
                        el.child(
                            div()
                                .py_3()
                                .text_center()
                                .text_xs()
                                .text_color(p.muted)
                                .child(format!("已显示全部 {} 条提交记录", self.history_rows.len())),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_single_dag_row(
        &self,
        ix: usize,
        row: &CommitGraphRow,
        graph_col_w: f32,
        target: &RepositoryTarget,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = GitNestPalette::from_cx(cx);
        let is_selected = self.history_detail_open
            && self.inspector_open
            && self.selected_commit_hash.as_deref() == Some(row.commit.hash.as_str());
        let hash = row.commit.hash.clone();
        let hash_copy_click = hash.clone();
        let short_hash = row.commit.short_hash.clone();
        let is_stash = row.commit.is_stash;
        let stash_ref_opt = row
            .commit
            .refs
            .iter()
            .find(|r| r.contains("stash@{"))
            .cloned();
        let (t_click, t_menu) = (target.clone(), target.clone());
        let entity = cx.entity().clone();
        let row_graph = row.clone();

        div()
            .id(("dag-row", ix))
            .flex()
            .items_center()
            .gap_2()
            .w_full()
            .h(px(ROW_HEIGHT))
            .pr_3()
            .border_b_1()
            .border_color(p.border_soft)
            .cursor_pointer()
            .bg(if is_selected { p.accent_soft } else { p.surface })
            .when(!is_selected, |el| el.hover(|s| s.bg(p.surface_hover)))
            .on_click({
                let h = hash.clone();
                cx.listener(move |this, _, window, cx| {
                    if is_selected {
                        this.history_detail_open = false;
                        this.inspector_open = false;
                        this.commit_drawer_file = None;
                        cx.notify();
                    } else {
                        this.select_history_commit(t_click.clone(), h.clone(), window, cx);
                    }
                })
            })
            .context_menu({
                let h = hash;
                let sh = short_hash.clone();
                let subj = row.commit.subject.clone();
                let is_merge = row.commit.parent_hashes.len() > 1;
                move |menu, _win, _cx| {
                    if is_stash {
                        build_stash_history_context_menu(
                            menu,
                            entity.clone(),
                            t_menu.clone(),
                            stash_ref_opt.clone(),
                            h.clone(),
                            sh.clone(),
                        )
                    } else {
                        build_commit_history_context_menu(
                            menu,
                            entity.clone(),
                            t_menu.clone(),
                            h.clone(),
                            sh.clone(),
                            subj.clone(),
                            is_merge,
                        )
                    }
                }
            })
            .child(
                div()
                    .w(px(graph_col_w))
                    .h_full()
                    .relative()
                    .flex_shrink_0()
                    .child(render_dag_lane_canvas(row_graph)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .children(render_commit_ref_badges(&row.commit.refs, p))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .font_medium()
                            .truncate()
                            .text_color(p.text)
                            .child(row.commit.subject.clone()),
                    ),
            )
            .child(
                div()
                    .w(px(116.))
                    .flex_shrink_0()
                    .text_xs()
                    .truncate()
                    .text_color(p.muted)
                    .child(format_hist_datetime(&row.commit.authored_at)),
            )
            .child(
                div()
                    .w(px(92.))
                    .flex_shrink_0()
                    .text_xs()
                    .truncate()
                    .text_color(p.muted)
                    .child(row.commit.author_name.clone()),
            )
            .child(
                div()
                    .id(("dag-sha", ix))
                    .w(px(64.))
                    .flex_shrink_0()
                    .font_family("Cascadia Code")
                    .text_xs()
                    .text_color(p.muted)
                    .hover(|s| s.text_color(p.accent))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        cx.write_to_clipboard(ClipboardItem::new_string(hash_copy_click.clone()));
                        window.push_notification(
                            (NotificationType::Success, "完整 Commit SHA 已复制"),
                            cx,
                        );
                    })
                    .child(short_hash),
            )
    }
}

/// 对齐原版 `RepositoryHistoryMenu.tsx`：10 项完整提交历史右键操作菜单
fn build_commit_history_context_menu(
    menu: PopupMenu,
    entity: Entity<GitNestApp>,
    target: RepositoryTarget,
    hash: String,
    short_hash: String,
    subject: String,
    is_merge: bool,
) -> PopupMenu {
    let (e_br, e_tag, e_co, e_rst, e_mg, e_rb, e_cp, e_cp_opt, e_rv, e_rv_opt, e_web) = (
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity,
    );
    let (t_br, t_tag, t_co, t_rst, t_mg, t_rb, t_cp, t_cp_opt, t_rv, t_rv_opt, t_web) = (
        target.clone(),
        target.clone(),
        target.clone(),
        target.clone(),
        target.clone(),
        target.clone(),
        target.clone(),
        target.clone(),
        target.clone(),
        target.clone(),
        target,
    );
    let (h1, h2, h3, h4, h5, h6, h7, h8, h9, h10, h11, h_copy) = (
        hash.clone(),
        hash.clone(),
        hash.clone(),
        hash.clone(),
        hash.clone(),
        hash.clone(),
        hash.clone(),
        hash.clone(),
        hash.clone(),
        hash.clone(),
        hash.clone(),
        hash,
    );

    menu.label(format!("提交 {short_hash}"))
        .item(
            PopupMenuItem::new("从此提交新建分支...")
                .icon(icon_branch().small())
                .on_click(move |_, window, cx| {
                    e_br.update(cx, |app, cx| {
                        app.open_create_branch_dialog(t_br.clone(), Some(h1.clone()), window, cx);
                    });
                }),
        )
        .item(
            PopupMenuItem::new("从此提交新建 Tag 标签...")
                .icon(icon_tag().small())
                .on_click(move |_, window, cx| {
                    e_tag.update(cx, |app, cx| {
                        app.open_create_tag_dialog(t_tag.clone(), Some(h2.clone()), window, cx);
                    });
                }),
        )
        .separator()
        .item(
            PopupMenuItem::new("检出此提交 (Detached HEAD)")
                .icon(icon_commit().small())
                .on_click(move |_, window, cx| {
                    e_co.update(cx, |app, cx| {
                        app.request_command_with_preflight(
                            GitNestCommand::CheckoutDetached {
                                target: t_co.clone(),
                                commit_hash: h3.clone(),
                            },
                            window,
                            cx,
                        );
                    });
                }),
        )
        .item(
            PopupMenuItem::new("重置当前分支到此提交 (Reset)...")
                .danger()
                .icon(icon_history().small())
                .on_click(move |_, window, cx| {
                    e_rst.update(cx, |app, cx| {
                        app.open_history_operation_dialog(
                            HistoryOpDialogKind::Reset,
                            t_rst.clone(),
                            h4.clone(),
                            is_merge,
                            window,
                            cx,
                        );
                    });
                }),
        )
        .item(
            PopupMenuItem::new("合并此提交到当前分支 (Merge)")
                .icon(icon_merge().small())
                .on_click(move |_, window, cx| {
                    e_mg.update(cx, |app, cx| {
                        app.request_command_with_preflight(
                            GitNestCommand::MergeRef {
                                target: t_mg.clone(),
                                target_ref: h5.clone(),
                            },
                            window,
                            cx,
                        );
                    });
                }),
        )
        .item(
            PopupMenuItem::new("变基当前分支到此提交 (Rebase)")
                .icon(icon_branch().small())
                .on_click(move |_, window, cx| {
                    e_rb.update(cx, |app, cx| {
                        app.request_command_with_preflight(
                            GitNestCommand::RebaseOnto {
                                target: t_rb.clone(),
                                target_ref: h6.clone(),
                            },
                            window,
                            cx,
                        );
                    });
                }),
        )
        .separator()
        .item(
            PopupMenuItem::new("拣选此提交 (Cherry-pick)")
                .icon(icon_commit().small())
                .on_click(move |_, window, cx| {
                    e_cp.update(cx, |app, cx| {
                        app.request_command_with_preflight(
                            GitNestCommand::CherryPickCommit {
                                target: t_cp.clone(),
                                commit_hash: h7.clone(),
                                no_commit: false,
                                mainline: is_merge.then_some(1),
                            },
                            window,
                            cx,
                        );
                    });
                }),
        )
        .item(
            PopupMenuItem::new("带选项拣选 (Cherry-pick --no-commit)...")
                .icon(icon_commit().small())
                .on_click(move |_, window, cx| {
                    e_cp_opt.update(cx, |app, cx| {
                        app.open_history_operation_dialog(
                            HistoryOpDialogKind::CherryPick,
                            t_cp_opt.clone(),
                            h8.clone(),
                            is_merge,
                            window,
                            cx,
                        );
                    });
                }),
        )
        .item(
            PopupMenuItem::new("还原此提交 (Revert)")
                .danger()
                .icon(icon_undo().small())
                .on_click(move |_, window, cx| {
                    e_rv.update(cx, |app, cx| {
                        app.request_command_with_preflight(
                            GitNestCommand::RevertCommit {
                                target: t_rv.clone(),
                                commit_hash: h9.clone(),
                                no_commit: false,
                            },
                            window,
                            cx,
                        );
                    });
                }),
        )
        .item(
            PopupMenuItem::new("带选项还原 (Revert --no-commit)...")
                .icon(icon_undo().small())
                .on_click(move |_, window, cx| {
                    e_rv_opt.update(cx, |app, cx| {
                        app.open_history_operation_dialog(
                            HistoryOpDialogKind::Revert,
                            t_rv_opt.clone(),
                            h10.clone(),
                            is_merge,
                            window,
                            cx,
                        );
                    });
                }),
        )
        .separator()
        .item(
            PopupMenuItem::new("在远程仓库查看")
                .icon(Icon::new(IconName::ExternalLink).small())
                .on_click(move |_, window, cx| {
                    e_web.update(cx, |app, cx| {
                        app.open_commit_in_remote_browser(t_web.clone(), h11.clone(), window, cx);
                    });
                }),
        )
        .item(
            PopupMenuItem::new("复制 Commit ID")
                .icon(Icon::new(IconName::Copy).small())
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(h_copy.clone()));
                }),
        )
        .item(PopupMenuItem::new("复制提交标题").on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(subject.clone()));
        }))
}

fn render_dag_lane_canvas(row: CommitGraphRow) -> impl IntoElement {
    canvas(
        move |bounds, _window, _cx| bounds,
        move |_bounds, bounds, window, cx| {
            let h = f32::from(bounds.size.height);
            let mid_y = h * 0.5;
            let lane_x = |lane: usize| LANE_LEFT_PAD + (lane.min(11) as f32) * LANE_SPACING;
            let pt = |x: f32, y: f32| point(bounds.origin.x + px(x), bounds.origin.y + px(y));

            for &(lane, col_ix) in &row.active_vertical_lanes {
                let x = lane_x(lane);
                let mut pb = PathBuilder::stroke(px(1.75));
                pb.move_to(pt(x, 0.0));
                pb.line_to(pt(x, h));
                if let Ok(path) = pb.build() {
                    window.paint_path(path, dag_lane_color(col_ix, cx));
                }
            }

            let cx_x = lane_x(row.commit_lane);
            let main_color = if row.commit.is_stash {
                stash_node_color(cx)
            } else {
                dag_lane_color(row.color_index, cx)
            };
            let mut top_pb = PathBuilder::stroke(px(1.85));
            top_pb.move_to(pt(cx_x, 0.0));
            top_pb.line_to(pt(cx_x, mid_y));
            if let Ok(path) = top_pb.build() {
                window.paint_path(path, main_color);
            }
            if !row.commit.parent_hashes.is_empty() {
                let mut bot_pb = PathBuilder::stroke(px(1.85));
                bot_pb.move_to(pt(cx_x, mid_y));
                bot_pb.line_to(pt(cx_x, h));
                if let Ok(path) = bot_pb.build() {
                    window.paint_path(path, main_color);
                }
            }

            for edge in &row.merge_curves_in {
                let from_x = lane_x(edge.from_lane);
                let to_x = lane_x(edge.to_lane);
                let mut pb = PathBuilder::stroke(px(1.75));
                pb.move_to(pt(from_x, 0.0));
                pb.cubic_bezier_to(
                    pt(to_x, mid_y),
                    pt(from_x, mid_y * 0.55),
                    pt(to_x, mid_y * 0.45),
                );
                if let Ok(path) = pb.build() {
                    window.paint_path(path, dag_lane_color(edge.color_index, cx));
                }
            }

            for edge in &row.branch_curves_out {
                let from_x = lane_x(edge.from_lane);
                let to_x = lane_x(edge.to_lane);
                let mut pb = PathBuilder::stroke(px(1.75));
                pb.move_to(pt(from_x, mid_y));
                pb.cubic_bezier_to(
                    pt(to_x, h),
                    pt(from_x, mid_y + (h - mid_y) * 0.45),
                    pt(to_x, mid_y + (h - mid_y) * 0.55),
                );
                if let Ok(path) = pb.build() {
                    window.paint_path(path, dag_lane_color(edge.color_index, cx));
                }
            }

            let r = 4.2_f32;
            let mut node_pb = PathBuilder::fill();
            if row.commit.is_stash {
                node_pb.move_to(pt(cx_x, mid_y - r - 1.0));
                node_pb.line_to(pt(cx_x + r + 1.0, mid_y));
                node_pb.line_to(pt(cx_x, mid_y + r + 1.0));
                node_pb.line_to(pt(cx_x - r - 1.0, mid_y));
                node_pb.close();
            } else {
                let d = r * 0.7071;
                node_pb.move_to(pt(cx_x, mid_y - r));
                node_pb.line_to(pt(cx_x + d, mid_y - d));
                node_pb.line_to(pt(cx_x + r, mid_y));
                node_pb.line_to(pt(cx_x + d, mid_y + d));
                node_pb.line_to(pt(cx_x, mid_y + r));
                node_pb.line_to(pt(cx_x - d, mid_y + d));
                node_pb.line_to(pt(cx_x - r, mid_y));
                node_pb.line_to(pt(cx_x - d, mid_y - d));
                node_pb.close();
            }
            if let Ok(path) = node_pb.build() {
                window.paint_path(path, main_color);
            }
        },
    )
    .absolute()
    .size_full()
}

fn format_hist_datetime(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 16
        && trimmed.as_bytes().get(4) == Some(&b'-')
        && trimmed.as_bytes().get(7) == Some(&b'-')
    {
        return format!("{} {}", trimmed[..10].replace('-', "/"), &trimmed[11..16]);
    }
    trimmed.to_string()
}

fn render_commit_ref_badges(refs: &[String], p: GitNestPalette) -> Vec<Div> {
    if refs.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for r in refs.iter().take(4) {
        if r.ends_with("/HEAD") {
            continue;
        }
        let is_head = r.contains("HEAD");
        let is_tag = r.starts_with("tag:");
        let is_stash = r.contains("stash");
        let label = if let Some(rest) = r.strip_prefix("tag:") {
            rest.trim().to_string()
        } else {
            r.clone()
        };
        let (bg, fg, bd) = if is_head {
            (p.accent_soft, p.accent, p.accent.opacity(0.45))
        } else if is_tag {
            (p.green_soft, p.green, p.green.opacity(0.4))
        } else if is_stash {
            (p.yellow_soft, p.yellow, p.yellow.opacity(0.45))
        } else {
            (p.blue_soft, p.blue, p.blue.opacity(0.35))
        };
        out.push(
            div()
                .flex_shrink_0()
                .px_1p5()
                .py_0p5()
                .rounded(px(999.))
                .bg(bg)
                .border_1()
                .border_color(bd)
                .flex()
                .items_center()
                .gap_1()
                .text_xs()
                .font_medium()
                .text_color(fg)
                .child(if is_tag {
                    icon_tag().xsmall()
                } else {
                    icon_branch().xsmall()
                })
                .child(label),
        );
    }
    let visible_n = refs.iter().filter(|r| !r.ends_with("/HEAD")).count();
    if visible_n > 4 {
        out.push(
            div()
                .flex_shrink_0()
                .px_1p5()
                .py_0p5()
                .rounded(px(999.))
                .bg(p.surface_3)
                .text_xs()
                .text_color(p.muted)
                .child(format!("+{}", visible_n - 4)),
        );
    }
    out
}

fn build_stash_history_context_menu(
    mut menu: PopupMenu,
    entity: Entity<GitNestApp>,
    target: RepositoryTarget,
    stash_ref_opt: Option<String>,
    hash: String,
    short_hash: String,
) -> PopupMenu {
    let sref = stash_ref_opt.unwrap_or_else(|| "stash@{0}".to_string());
    let (e_ap, e_pp, e_br, e_dr) = (entity.clone(), entity.clone(), entity.clone(), entity);
    let (t_ap, t_pp, t_br, t_dr) = (target.clone(), target.clone(), target.clone(), target);
    let (r_ap, r_pp, r_br, r_dr) = (sref.clone(), sref.clone(), sref.clone(), sref.clone());
    menu = menu
        .label(format!("储藏 {sref} ({short_hash})"))
        .item(PopupMenuItem::new("应用此 Stash (Apply)").on_click(move |_, window, cx| {
            e_ap.update(cx, |app, cx| {
                app.apply_or_pop_stash(t_ap.clone(), r_ap.clone(), StashAction::Apply, window, cx);
            });
        }))
        .item(PopupMenuItem::new("弹出此 Stash (Pop)").on_click(move |_, window, cx| {
            e_pp.update(cx, |app, cx| {
                app.confirm_stash_mutation(t_pp.clone(), r_pp.clone(), StashAction::Pop, window, cx);
            });
        }))
        .item(
            PopupMenuItem::new("从此 Stash 新建分支...")
                .icon(icon_branch().small())
                .on_click(move |_, window, cx| {
                    e_br.update(cx, |app, cx| {
                        app.open_create_branch_dialog(t_br.clone(), Some(r_br.clone()), window, cx);
                    });
                }),
        )
        .separator()
        .item(
            PopupMenuItem::new("删除此 Stash (Drop)")
                .danger()
                .icon(Icon::new(IconName::Delete).small())
                .on_click(move |_, window, cx| {
                    e_dr.update(cx, |app, cx| {
                        app.confirm_stash_mutation(t_dr.clone(), r_dr.clone(), StashAction::Drop, window, cx);
                    });
                }),
        )
        .separator()
        .item(
            PopupMenuItem::new("复制 Commit ID")
                .icon(Icon::new(IconName::Copy).small())
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(hash.clone()));
                }),
        );
    menu
}
