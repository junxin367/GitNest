use crate::app::{GitNestApp, SelectedChangeEntry};
use crate::icons::{
    icon_file_code, icon_history, icon_layers, icon_merge, icon_more, icon_sparkles, icon_tag,
};
use crate::menu_popover::{gitnest_menu_popover, menu_item, menu_separator};
use crate::theme::GitNestPalette;
use crate::ui_primitives::{
    CONTROL_H_COMPACT, empty_state_block, flat_bordered_button, flat_ghost_button,
    flat_icon_button, no_results_state_block, style_rect_button,
};
use gitnest_core::{
    ChangedPath, DiffFileView, GitNestCommand, MAX_DIFF_COMMIT_PANEL_HEIGHT,
    MIN_DIFF_COMMIT_PANEL_HEIGHT, RepositoryFileBrowsingPreference, RepositoryStatusSnapshot,
    RepositoryTarget, StagingSection, StashAction, WorkflowAction, WorkflowKind,
};
use gitnest_runtime::ExternalToolLauncher;
use gpui_kit::component::{
    Disableable as _, Icon, IconName, Sizable as _, StyledExt as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    diff::{Diff, DiffChangeIndicator},
    input::{Input, Textarea},
    menu::{ContextMenuExt as _, PopupMenuItem},
    notification::NotificationType,
    resizable::{h_resizable, resizable_panel, v_resizable},
    scroll::ScrollableElement as _,
    tag::Tag,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::BTreeMap;
use std::path::Path;

pub(crate) fn change_sec(c: &ChangedPath) -> StagingSection {
    if c.is_conflicted() {
        StagingSection::Conflicted
    } else if c.is_staged() {
        StagingSection::Staged
    } else if c.is_unstaged() {
        StagingSection::Unstaged
    } else {
        StagingSection::Untracked
    }
}

impl GitNestApp {
    /// 1:1 还原原版 `DiffWorkspace.tsx` + `repositoryDiffWorkspaceConfiguration`：
    /// 左侧 264px `p.surface` 文件导航器 + 储藏辅助栏 + 提交编排器；右侧默认单栏 Unified Diff + `Ctrl+F` 浮动搜索框 + 独立双栏查看器入口
    pub fn render_changes_workbench(
        &self,
        target: &RepositoryTarget,
        snapshot: Option<&RepositoryStatusSnapshot>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let raw_q = self
            .changes_file_filter_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let filter_q = raw_q.to_lowercase();
        let raw_total_changes = snapshot.map_or(0, |s| s.total_changes());
        let changes: Vec<ChangedPath> = snapshot
            .map(|s| {
                s.changes
                    .iter()
                    .filter(|c| {
                        filter_q.is_empty()
                            || c.path.to_lowercase().contains(&filter_q)
                            || self
                                .file_content_matches
                                .contains_key(&format!("{:?}:{}", change_sec(c), c.path))
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();

        let conflicted: Vec<ChangedPath> = changes
            .iter()
            .filter(|c| c.is_conflicted())
            .cloned()
            .collect();
        let staged: Vec<ChangedPath> = changes
            .iter()
            .filter(|c| c.is_staged())
            .cloned()
            .collect();
        let unstaged: Vec<ChangedPath> = changes
            .iter()
            .filter(|c| c.is_unstaged())
            .cloned()
            .collect();
        let untracked: Vec<ChangedPath> = changes
            .iter()
            .filter(|c| c.is_untracked())
            .cloned()
            .collect();

        let workflow_opt = snapshot
            .map(|s| s.workflow.clone())
            .filter(|w| w.kind.is_active());
        let conflicted_count = snapshot.map_or(0, |s| s.conflicted);
        let raw_staged_count = snapshot.map_or(0, |s| s.staged);

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(GitNestPalette::from_cx(cx).surface)
            .when_some(workflow_opt, |this, wf| {
                this.child(self.render_active_workflow_banner(target, &wf, conflicted_count, cx))
            })
            .child(
                div().flex_1().w_full().overflow_hidden().child(
                    h_resizable("repo-changes-split")
                        .child(
                            resizable_panel()
                                .size(px(264.))
                                .size_range(px(240.)..px(420.))
                                .child(self.render_file_navigator_and_composer(
                                    target,
                                    raw_total_changes,
                                    raw_staged_count,
                                    !filter_q.is_empty(),
                                    &raw_q,
                                    &conflicted,
                                    &staged,
                                    &unstaged,
                                    &untracked,
                                    cx,
                                )),
                        )
                        .child(resizable_panel().child(if self.changes_stash_mode {
                            self.render_stash_browser_pane(target, cx)
                                .into_any_element()
                        } else {
                            self.render_native_diff_pane(target, cx).into_any_element()
                        })),
                ),
            )
    }

    pub fn render_active_workflow_banner(
        &self,
        target: &RepositoryTarget,
        wf: &gitnest_core::WorkflowProgress,
        conflicted_count: u32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let step_info = match (wf.current_step, wf.total_steps) {
            (Some(cur), Some(tot)) => format!(" ({cur}/{tot})"),
            _ => String::new(),
        };
        let t_cont = target.clone();
        let t_skip = target.clone();
        let t_abort = target.clone();
        let can_continue = conflicted_count == 0;

        div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .px_4()
            .py_2()
            .bg(p.yellow_soft)
            .border_b_1()
            .border_color(p.yellow.opacity(0.4))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .font_semibold()
                    .text_color(p.yellow)
                    .child(IconName::TriangleAlert)
                    .child(format!(
                        "{}{} · 剩余冲突 {conflicted_count} 处",
                        wf.kind.label(),
                        step_info
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        style_rect_button(
                            Button::new("wf-continue").primary(),
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                        )
                        .disabled(!can_continue)
                        .tooltip(if can_continue {
                            "打开提交说明草稿并执行 --continue（注入 GIT_EDITOR=true）"
                        } else {
                            "请先解决全部冲突并暂存后再继续"
                        })
                        .label("继续 (Continue)")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_workflow_continue_dialog(t_cont.clone(), window, cx);
                        })),
                    )
                    .when(
                        matches!(
                            wf.kind,
                            WorkflowKind::RebaseInteractive
                                | WorkflowKind::RebaseApply
                                | WorkflowKind::CherryPick
                                | WorkflowKind::Revert
                        ),
                        |el| {
                            el.child(
                                flat_bordered_button("wf-skip", CONTROL_H_COMPACT, true, 1200.0, cx)
                                    .label("跳过 (Skip)")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.request_command_with_preflight(
                                            GitNestCommand::WorkflowStep {
                                                target: t_skip.clone(),
                                                action: WorkflowAction::Skip,
                                                message: None,
                                            },
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                        },
                    )
                    .child(
                        style_rect_button(
                            Button::new("wf-abort").danger(),
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                        )
                        .label("中止并回滚 (Abort)")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.request_command_with_preflight(
                                GitNestCommand::WorkflowStep {
                                    target: t_abort.clone(),
                                    action: WorkflowAction::Abort,
                                    message: None,
                                },
                                window,
                                cx,
                            );
                        })),
                    ),
            )
    }

    fn effective_file_browsing(&self, repo_id: &str) -> RepositoryFileBrowsingPreference {
        self.runtime_snap
            .settings
            .repository_file_browsing
            .get(repo_id)
            .cloned()
            .unwrap_or(RepositoryFileBrowsingPreference {
                file_view: self.runtime_snap.settings.diff.file_view,
                tree_directories_collapsed: self
                    .runtime_snap
                    .settings
                    .diff
                    .tree_directories_collapsed,
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn render_file_navigator_and_composer(
        &self,
        target: &RepositoryTarget,
        raw_total_changes: u32,
        raw_staged_count: u32,
        has_file_filter: bool,
        raw_filter_query: &str,
        conflicted: &[ChangedPath],
        staged: &[ChangedPath],
        unstaged: &[ChangedPath],
        untracked: &[ChangedPath],
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let total_files = conflicted.len() + staged.len() + unstaged.len() + untracked.len();
        let pref = self.effective_file_browsing(&target.repository_id);
        let is_tree = pref.file_view == DiffFileView::Tree;
        let can_stage_any = !unstaged.is_empty() || !untracked.is_empty();
        let can_unstage_any = !staged.is_empty();
        let composer_h = (self.runtime_snap.settings.diff.commit_panel_height as f32).clamp(
            MIN_DIFF_COMMIT_PANEL_HEIGHT as f32,
            MAX_DIFF_COMMIT_PANEL_HEIGHT as f32,
        );
        let app_resize = cx.entity().clone();

        v_resizable("changes-left-vsplit")
            .on_resize(move |state, _, cx| {
                if let Some(&new_h) = state.read(cx).sizes().get(1) {
                    let h_u32 = f32::from(new_h).round().clamp(
                        MIN_DIFF_COMMIT_PANEL_HEIGHT as f32,
                        MAX_DIFF_COMMIT_PANEL_HEIGHT as f32,
                    ) as u32;
                    app_resize.update(cx, |app, cx| {
                        let mut next = app.runtime_snap.settings.clone();
                        if next.diff.commit_panel_height != h_u32 {
                            next.diff.commit_panel_height = h_u32;
                            app.runtime_snap.settings.diff.commit_panel_height = h_u32;
                            let _ = app.runtime.update_settings(next, None);
                            cx.notify();
                        }
                    });
                }
            })
            .child(
                resizable_panel().child(
                    div()
                        .flex()
                        .flex_col()
                        .size_full()
                        .border_r_1()
                        .border_color(p.border)
                        .bg(p.surface)
                        .child(
                            self.render_file_navigator_header(target, raw_total_changes, can_stage_any, can_unstage_any, cx)
                        )
                        .child(
                            div()
                                .id("changes-file-list-scroll")
                                .flex_1()
                                .flex()
                                .flex_col()
                                .p_1p5()
                                .gap_1p5()
                                .overflow_y_scrollbar()
                                .when(total_files == 0, |this| {
                                    if raw_total_changes == 0 || !has_file_filter {
                                        this.child(empty_state_block(
                                            IconName::Check,
                                            "工作区干净",
                                            "当前工作目录没有未提交的文件变更。",
                                            None,
                                            p,
                                        ))
                                    } else {
                                        this.child(no_results_state_block(
                                            IconName::Search,
                                            "未匹配到变更文件或 Diff",
                                            "当前筛选关键字未匹配到文件名或变更内容。",
                                            flat_bordered_button(
                                                "chg-clear-file-filter",
                                                CONTROL_H_COMPACT,
                                                true,
                                                1200.0,
                                                cx,
                                            )
                                            .label("清除筛选")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.changes_file_filter_input.update(
                                                    cx,
                                                    |s, cx| s.set_value("", window, cx),
                                                );
                                                this.file_content_matches.clear();
                                                cx.notify();
                                            }))
                                            .into_any_element(),
                                            p,
                                        ))
                                    }
                                })
                                .when(!conflicted.is_empty(), |this| {
                                    this.child(self.render_change_group(
                                        target,
                                        StagingSection::Conflicted,
                                        conflicted,
                                        is_tree,
                                        pref.tree_directories_collapsed,
                                        raw_filter_query,
                                        cx,
                                    ))
                                })
                                .when(!staged.is_empty(), |this| {
                                    this.child(self.render_change_group(
                                        target,
                                        StagingSection::Staged,
                                        staged,
                                        is_tree,
                                        pref.tree_directories_collapsed,
                                        raw_filter_query,
                                        cx,
                                    ))
                                })
                                .when(!unstaged.is_empty(), |this| {
                                    this.child(self.render_change_group(
                                        target,
                                        StagingSection::Unstaged,
                                        unstaged,
                                        is_tree,
                                        pref.tree_directories_collapsed,
                                        raw_filter_query,
                                        cx,
                                    ))
                                })
                                .when(!untracked.is_empty(), |this| {
                                    this.child(self.render_change_group(
                                        target,
                                        StagingSection::Untracked,
                                        untracked,
                                        is_tree,
                                        pref.tree_directories_collapsed,
                                        raw_filter_query,
                                        cx,
                                    ))
                                }),
                        )
                        .child(
                            self.render_stash_toggle_bar(cx)
                        ),
                ),
            )
            .child(
                resizable_panel()
                    .size(px(composer_h))
                    .size_range(
                        px(MIN_DIFF_COMMIT_PANEL_HEIGHT as f32)
                            ..px(MAX_DIFF_COMMIT_PANEL_HEIGHT as f32),
                    )
                    .child(self.render_commit_composer(target, raw_staged_count, cx)),
            )
    }

    fn render_file_navigator_header(
        &self,
        target: &RepositoryTarget,
        raw_total_changes: u32,
        can_stage_any: bool,
        can_unstage_any: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = GitNestPalette::from_cx(cx);
        let pref = self.effective_file_browsing(&target.repository_id);
        let is_tree = pref.file_view == DiffFileView::Tree;
        let (t_stage_all, t_unstage_all, t_stash) = (target.clone(), target.clone(), target.clone());
        let (rid_view, rid_fold) = (target.repository_id.clone(), target.repository_id.clone());
        let next_fold = !pref.tree_directories_collapsed;
        let entity = cx.entity().clone();

        div()
            .h(px(48.))
            .px_2p5()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1p5()
            .border_b_1()
            .border_color(p.border_soft)
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .whitespace_nowrap()
                    .flex_shrink_0()
                    .text_color(p.text)
                    .child("变更文件"),
            )
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.changes_file_filter_input)
                        .h(px(CONTROL_H_COMPACT))
                        .cleanable(true)
                        .prefix(IconName::Search),
                ),
            )
            .child(
                gitnest_menu_popover("nav-more-popover", 196.0, Anchor::TopRight, p)
                    .trigger(
                        flat_icon_button("nav-more-menu", CONTROL_H_COMPACT, false, cx)
                            .icon(icon_more().small())
                            .tooltip("视图模式与批量暂存操作"),
                    )
                    .content(move |_, _, cx| {
                        let pop = cx.entity().downgrade();
                        let p = GitNestPalette::from_cx(cx);
                        let (e1, e2, e3, e4, e5) = (
                            entity.clone(),
                            entity.clone(),
                            entity.clone(),
                            entity.clone(),
                            entity.clone(),
                        );
                        let (rv, rf) = (rid_view.clone(), rid_fold.clone());
                        let (ts, tu, tst) = (
                            t_stage_all.clone(),
                            t_unstage_all.clone(),
                            t_stash.clone(),
                        );
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(menu_item(
                                "nav-m-view",
                                pop.clone(),
                                Some(icon_layers().xsmall().into_any_element()),
                                if is_tree { "以列表形式查看" } else { "以树形式查看" },
                                None,
                                false,
                                false,
                                false,
                                p,
                                move |_, cx| {
                                    e1.update(cx, |app, cx| app.toggle_repo_file_view(&rv, cx));
                                },
                            ))
                            .when(is_tree, |el| {
                                el.child(menu_item(
                                    "nav-m-fold",
                                    pop.clone(),
                                    Some(Icon::new(IconName::Folder).xsmall().into_any_element()),
                                    if pref.tree_directories_collapsed { "展开目录" } else { "收起目录" },
                                    None,
                                    false,
                                    false,
                                    false,
                                    p,
                                    move |_, cx| {
                                        e2.update(cx, |app, cx| app.set_repo_tree_collapsed(&rf, next_fold, cx));
                                    },
                                ))
                            })
                            .child(menu_separator(p))
                            .child(menu_item(
                                "nav-m-stage-all",
                                pop.clone(),
                                Some(Icon::new(IconName::Plus).xsmall().into_any_element()),
                                "全部暂存",
                                None,
                                false,
                                false,
                                !can_stage_any,
                                p,
                                move |window, cx| {
                                    e3.update(cx, |app, cx| app.stage_all_changes(ts.clone(), window, cx));
                                },
                            ))
                            .child(menu_item(
                                "nav-m-unstage-all",
                                pop.clone(),
                                Some(Icon::new(IconName::Minus).xsmall().into_any_element()),
                                "全部取消暂存",
                                None,
                                false,
                                false,
                                !can_unstage_any,
                                p,
                                move |window, cx| {
                                    e4.update(cx, |app, cx| app.unstage_all_changes(tu.clone(), window, cx));
                                },
                            ))
                            .child(menu_separator(p))
                            .child(menu_item(
                                "nav-m-stash",
                                pop,
                                Some(Icon::new(IconName::Inbox).xsmall().into_any_element()),
                                "存入 Stash…",
                                None,
                                false,
                                false,
                                raw_total_changes == 0,
                                p,
                                move |window, cx| {
                                    e5.update(cx, |app, cx| app.open_create_stash_dialog(tst.clone(), window, cx));
                                },
                            ))
                    }),
            )
    }

    fn render_stash_toggle_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let stash_count = self.stashes.len();
        let stash_active = self.changes_stash_mode;
                            div()
                                .id("changes-stash-toggle-bar")
                                .h(px(36.))
                                .px_3()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_between()
                                .cursor_pointer()
                                .border_t_1()
                                .border_color(p.border_soft)
                                .bg(if stash_active {
                                    p.accent_soft
                                } else {
                                    p.surface_2.opacity(0.65)
                                })
                                .hover(|s| s.bg(p.surface_hover))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.changes_stash_mode = !this.changes_stash_mode;
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(if stash_active { p.accent } else { p.text_soft })
                                        .child(Icon::new(IconName::Inbox).xsmall())
                                        .child("储藏的变更"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            div()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded(px(999.))
                                                .bg(p.surface_3)
                                                .text_xs()
                                                .text_color(p.text_soft)
                                                .child(format!("{stash_count}")),
                                        )
                                        .child(
                                            Icon::new(if stash_active {
                                                IconName::ChevronDown
                                            } else {
                                                IconName::ChevronRight
                                            })
                                            .xsmall(),
                                        ),
                                )
    }

    fn render_change_group(
        &self,
        target: &RepositoryTarget,
        section: StagingSection,
        items: &[ChangedPath],
        is_tree: bool,
        all_collapsed: bool,
        raw_filter_query: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let sec_collapsed = self.diff_collapsed_sections.contains(&section);
        let children: Vec<AnyElement> = if sec_collapsed {
            Vec::new()
        } else if is_tree {
            let mut by_dir: BTreeMap<String, Vec<ChangedPath>> = BTreeMap::new();
            for item in items {
                let dir = match item.path.rsplit_once('/') {
                    Some((d, _)) => d.to_string(),
                    None => String::new(),
                };
                by_dir.entry(dir).or_default().push(item.clone());
            }
            let mut out = Vec::new();
            for (dir_idx, (dir, dir_items)) in by_dir.into_iter().enumerate() {
                if !dir.is_empty() {
                    let paths_all: Vec<String> = dir_items.iter().map(|i| i.path.clone()).collect();
                    let paths_disc = paths_all.clone();
                    let (t_dir, t_dir_disc) = (target.clone(), target.clone());
                    let dir_key = format!("{section:?}:{dir}");
                    let is_folded = all_collapsed || self.tree_collapsed_dirs.contains(&dir_key);
                    out.push(
                        div()
                            .id(SharedString::from(format!("dir-{section:?}-{dir_idx}")))
                            .h(px(26.))
                            .px_1p5()
                            .rounded_sm()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .cursor_pointer()
                            .hover(|s| s.bg(p.surface_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.tree_collapsed_dirs.contains(&dir_key) {
                                    this.tree_collapsed_dirs.remove(&dir_key);
                                } else {
                                    this.tree_collapsed_dirs.insert(dir_key.clone());
                                }
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .overflow_hidden()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child(if is_folded {
                                        IconName::ChevronRight
                                    } else {
                                        IconName::ChevronDown
                                    })
                                    .child(
                                        div()
                                            .truncate()
                                            .child(format!("{dir}/ ({})", dir_items.len())),
                                    )
                                    .when_some(
                                        aggregate_section_line_stats(&dir_items, section == StagingSection::Staged, p),
                                        |el, st| el.child(st),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_0p5()
                                    .when(section != StagingSection::Staged, |b| {
                                        b.child(
                                            flat_icon_button(
                                                SharedString::from(format!(
                                                    "dir-disc-{section:?}-{dir_idx}"
                                                )),
                                                CONTROL_H_COMPACT,
                                                false,
                                                cx,
                                            )
                                            .text_color(p.red)
                                            .icon(IconName::Delete)
                                            .tooltip("丢弃整个目录变更")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                this.confirm_discard_directory_files(
                                                    t_dir_disc.clone(),
                                                    paths_disc.clone(),
                                                    section == StagingSection::Untracked,
                                                    window,
                                                    cx,
                                                );
                                            })),
                                        )
                                    })
                                    .child(
                                        flat_icon_button(
                                            SharedString::from(format!(
                                                "dir-act-{section:?}-{dir_idx}"
                                            )),
                                            CONTROL_H_COMPACT,
                                            false,
                                            cx,
                                        )
                                        .icon(if section == StagingSection::Staged {
                                            IconName::Minus
                                        } else {
                                            IconName::Plus
                                        })
                                        .tooltip(if section == StagingSection::Staged {
                                            "取消暂存整个目录"
                                        } else {
                                            "暂存整个目录"
                                        })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            if section == StagingSection::Staged {
                                                this.unstage_directory_files(
                                                    t_dir.clone(),
                                                    paths_all.clone(),
                                                    window,
                                                    cx,
                                                );
                                            } else {
                                                this.stage_directory_files(
                                                    t_dir.clone(),
                                                    paths_all.clone(),
                                                    window,
                                                    cx,
                                                );
                                            }
                                        })),
                                    ),
                            )
                            .into_any_element(),
                    );
                    if !is_folded {
                        for (ix, item) in dir_items.iter().enumerate() {
                            out.push(
                                self.render_single_change_row(
                                    target,
                                    section,
                                    dir_idx * 1000 + ix,
                                    item,
                                    true,
                                    raw_filter_query,
                                    cx,
                                )
                                .into_any_element(),
                            );
                        }
                    }
                } else {
                    for (ix, item) in dir_items.iter().enumerate() {
                        out.push(
                            self.render_single_change_row(
                                target,
                                section,
                                ix,
                                item,
                                false,
                                raw_filter_query,
                                cx,
                            )
                            .into_any_element(),
                        );
                    }
                }
            }
            out
        } else {
            items
                .iter()
                .enumerate()
                .map(|(ix, item)| {
                    self.render_single_change_row(
                        target,
                        section,
                        ix,
                        item,
                        false,
                        raw_filter_query,
                        cx,
                    )
                    .into_any_element()
                })
                .collect()
        };

        let sec_paths: Vec<String> = items.iter().map(|i| i.path.clone()).collect();
        let t_sec = target.clone();

        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .id(SharedString::from(format!("sec-head-{section:?}")))
                    .h(px(28.))
                    .px_1p5()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(p.surface_hover))
                    .flex()
                    .items_center()
                    .justify_between()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.diff_collapsed_sections.contains(&section) {
                            this.diff_collapsed_sections.remove(&section);
                        } else {
                            this.diff_collapsed_sections.insert(section);
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .font_semibold()
                            .text_color(p.muted)
                            .child(
                                Icon::new(if sec_collapsed {
                                    IconName::ChevronRight
                                } else {
                                    IconName::ChevronDown
                                })
                                .xsmall(),
                            )
                            .child(section.label())
                            .child(
                                div()
                                    .px_1p5()
                                    .rounded(px(999.))
                                    .bg(p.surface_3)
                                    .text_color(p.text_soft)
                                    .child(format!("{}", items.len())),
                            )
                            .when_some(
                                aggregate_section_line_stats(items, section == StagingSection::Staged, p),
                                |el, st| el.child(st),
                            ),
                    )
                    .when(section != StagingSection::Conflicted, |el| {
                        el.child(
                            flat_icon_button(
                                SharedString::from(format!("sec-act-{section:?}")),
                                CONTROL_H_COMPACT,
                                false,
                                cx,
                            )
                            .icon(if section == StagingSection::Staged {
                                IconName::Minus
                            } else {
                                IconName::Plus
                            })
                            .tooltip(if section == StagingSection::Staged {
                                "全部取消暂存"
                            } else {
                                "暂存此分组全部文件"
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                if section == StagingSection::Staged {
                                    this.unstage_directory_files(
                                        t_sec.clone(),
                                        sec_paths.clone(),
                                        window,
                                        cx,
                                    );
                                } else {
                                    this.stage_directory_files(
                                        t_sec.clone(),
                                        sec_paths.clone(),
                                        window,
                                        cx,
                                    );
                                }
                            })),
                        )
                    }),
            )
            .children(children)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_single_change_row(
        &self,
        target: &RepositoryTarget,
        section: StagingSection,
        ix: usize,
        item: &ChangedPath,
        indent: bool,
        raw_filter_query: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = GitNestPalette::from_cx(cx);
        let is_selected = self
            .selected_change
            .as_ref()
            .is_some_and(|sel| sel.path == item.path && sel.section == section);
        let wt_root = self
            .runtime_snap
            .workspace
            .find_worktree(&target.worktree_id)
            .map(|w| w.path.clone())
            .unwrap_or_default();
        let abs_path = Path::new(&wt_root)
            .join(&item.path)
            .to_string_lossy()
            .into_owned();
        let (dir_suffix, file_name) = match item.path.rsplit_once('/') {
            Some((d, n)) => (Some(d.to_string()), n.to_string()),
            None => (None, item.path.clone()),
        };
        let content_snippet = self
            .file_content_matches
            .get(&format!("{section:?}:{}", item.path))
            .cloned();
        let search_pass_q = (content_snippet.is_some() && raw_filter_query.chars().count() >= 2)
            .then(|| raw_filter_query.to_string());
        let path_clone = item.path.clone();
        let (t_sel, t_act, t_menu) = (target.clone(), target.clone(), target.clone());
        let entity = cx.entity().clone();
        let is_untracked = section == StagingSection::Untracked;
        let is_staged = section == StagingSection::Staged;

        let status_badge = match section {
            StagingSection::Conflicted => Tag::danger().small().child("UU"),
            StagingSection::Staged => Tag::success().small().outline().child(item.index_status.clone()),
            StagingSection::Unstaged => Tag::warning().small().outline().child(item.worktree_status.clone()),
            StagingSection::Untracked => Tag::secondary().small().outline().child("U"),
        };

        div()
            .id(SharedString::from(format!("chg-{section:?}-{ix}")))
            .min_h(px(if content_snippet.is_some() { 44. } else { 30. }))
            .py_1()
            .flex()
            .items_center()
            .justify_between()
            .when(indent, |el| el.pl_5().pr_2())
            .when(!indent, |el| el.px_2())
            .rounded(px(6.))
            .cursor_pointer()
            .bg(if is_selected {
                p.accent_soft
            } else {
                gpui_kit::transparent_black()
            })
            .when(!is_selected, |el| el.hover(|s| s.bg(p.surface_hover)))
            .on_click({
                let rel = path_clone.clone();
                cx.listener(move |this, _, window, cx| {
                    this.select_change_file_with_search(
                        t_sel.clone(),
                        SelectedChangeEntry {
                            path: rel.clone(),
                            section,
                        },
                        search_pass_q.clone(),
                        window,
                        cx,
                    );
                })
            })
            .context_menu(move |menu, _, _| {
                let (e_st, e_disc, e_hist, e_ign, e_ed) = (
                    entity.clone(),
                    entity.clone(),
                    entity.clone(),
                    entity.clone(),
                    entity.clone(),
                );
                let (t_st, t_disc, t_hist, t_ign) = (
                    t_menu.clone(),
                    t_menu.clone(),
                    t_menu.clone(),
                    t_menu.clone(),
                );
                let (p_st, p_disc, p_hist, p_ign, p_rel, p_abs, p_ed, p_rev) = (
                    path_clone.clone(),
                    path_clone.clone(),
                    path_clone.clone(),
                    path_clone.clone(),
                    path_clone.clone(),
                    abs_path.clone(),
                    abs_path.clone(),
                    abs_path.clone(),
                );
                menu.item(
                    PopupMenuItem::new(if is_staged { "取消暂存" } else { "暂存此文件" })
                        .icon(
                            Icon::new(if is_staged {
                                IconName::Minus
                            } else {
                                IconName::Plus
                            })
                            .small(),
                        )
                        .on_click(move |_, window, cx| {
                            e_st.update(cx, |app, cx| {
                                if is_staged {
                                    app.unstage_single_file(t_st.clone(), p_st.clone(), window, cx);
                                } else {
                                    app.stage_single_file(t_st.clone(), p_st.clone(), window, cx);
                                }
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new("丢弃本地更改 (Discard)")
                        .danger()
                        .icon(Icon::new(IconName::Delete).small())
                        .on_click(move |_, window, cx| {
                            e_disc.update(cx, |app, cx| {
                                app.confirm_discard_single_file(
                                    t_disc.clone(),
                                    p_disc.clone(),
                                    is_untracked,
                                    window,
                                    cx,
                                );
                            });
                        }),
                )
                .separator()
                .item(
                    PopupMenuItem::new("查看文件历史 (--follow)")
                        .icon(icon_history().small())
                        .on_click(move |_, window, cx| {
                            e_hist.update(cx, |app, cx| {
                                app.open_file_history_dialog(
                                    t_hist.clone(),
                                    p_hist.clone(),
                                    window,
                                    cx,
                                );
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new("添加到忽略列表...")
                        .icon(icon_tag().small())
                        .on_click(move |_, window, cx| {
                            e_ign.update(cx, |app, cx| {
                                app.open_ignore_dialog(t_ign.clone(), p_ign.clone(), window, cx);
                            });
                        }),
                )
                .separator()
                .item(
                    PopupMenuItem::new("在默认外部编辑器打开")
                        .icon(icon_file_code().small())
                        .on_click(move |_, window, cx| {
                            e_ed.update(cx, |app, cx| {
                                let editor = app.preferred_editor_kind();
                                if let Err(e) =
                                    ExternalToolLauncher::open_file(editor, Path::new(&p_ed))
                                {
                                    window.push_notification(
                                        (NotificationType::Warning, e.to_string()),
                                        cx,
                                    );
                                }
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new("在资源管理器中定位并选中")
                        .icon(Icon::new(IconName::FolderOpen).small())
                        .on_click(move |_, _, _| {
                            let _ = ExternalToolLauncher::reveal_in_explorer(Path::new(&p_rev));
                        }),
                )
                .separator()
                .item(
                    PopupMenuItem::new("复制相对路径")
                        .icon(Icon::new(IconName::Copy).small())
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(p_rel.clone()));
                        }),
                )
                .item(
                    PopupMenuItem::new("复制绝对路径")
                        .icon(Icon::new(IconName::Copy).small())
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(p_abs.clone()));
                        }),
                )
            })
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
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .overflow_hidden()
                            .child(status_badge)
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .truncate()
                                    .text_color(p.text)
                                    .child(file_name),
                            )
                            .when(!indent, |el| {
                                el.when_some(dir_suffix, |d_el, d| {
                                    d_el.child(div().text_xs().truncate().text_color(p.muted).child(d))
                                })
                            }),
                    )
                    .when_some(content_snippet, |el, snip| {
                        el.child(
                            div()
                                .pl_5()
                                .font_family("Cascadia Code")
                                .text_xs()
                                .truncate()
                                .text_color(p.accent)
                                .child(snip),
                        )
                    }),
            )
            .when_some(
                render_change_line_stats(item.section_line_stats(is_staged), item.is_binary, p),
                |el, st| el.child(st),
            )
            .child({
                let rel = item.path.clone();
                flat_icon_button(
                    SharedString::from(format!("chg-act-{section:?}-{ix}")),
                    CONTROL_H_COMPACT,
                    false,
                    cx,
                )
                .icon(if is_staged {
                    IconName::Minus
                } else {
                    IconName::Plus
                })
                .tooltip(if is_staged {
                    "取消暂存此文件"
                } else {
                    "暂存此文件"
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    if is_staged {
                        this.unstage_single_file(t_act.clone(), rel.clone(), window, cx);
                    } else {
                        this.stage_single_file(t_act.clone(), rel.clone(), window, cx);
                    }
                }))
            })
    }

    fn render_stash_browser_pane(
        &self,
        target: &RepositoryTarget,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        h_resizable("changes-stash-browser-split")
            .child(
                resizable_panel()
                    .size(px(284.))
                    .size_range(px(230.)..px(420.))
                    .child(self.render_inline_stash_sidebar(target, cx)),
            )
            .child(resizable_panel().child(self.render_inline_stash_diff_pane(cx)))
    }

    fn render_inline_stash_sidebar(
        &self,
        target: &RepositoryTarget,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let t_new = target.clone();
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(p.surface)
            .border_r_1()
            .border_color(p.border_soft)
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(p.border_soft)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        flat_ghost_button("stash-back-changes", CONTROL_H_COMPACT, true, 1200.0, cx)
                            .icon(IconName::ArrowLeft)
                            .label("返回变更")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.changes_stash_mode = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        style_rect_button(
                            Button::new("inline-stash-new").primary(),
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                        )
                        .label("存入 Stash")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_create_stash_dialog(t_new.clone(), window, cx);
                        })),
                    ),
            )
            .child(
                div()
                    .id("inline-stash-scroll")
                    .flex_1()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .overflow_y_scrollbar()
                    .when(self.stashes.is_empty(), |el| {
                        el.child(div().py_8().text_center().text_xs().text_color(p.muted).child("暂无 Stash 储藏"))
                    })
                    .children(self.stashes.iter().enumerate().map(|(ix, st)| {
                        let sel = self.selected_stash_ref.as_deref() == Some(st.stash_ref.as_str());
                        let (rv, ra, rp, rd, rb) = (
                            st.stash_ref.clone(),
                            st.stash_ref.clone(),
                            st.stash_ref.clone(),
                            st.stash_ref.clone(),
                            st.stash_ref.clone(),
                        );
                        let (tv, ta, tp, td, tb) = (
                            target.clone(),
                            target.clone(),
                            target.clone(),
                            target.clone(),
                            target.clone(),
                        );
                        div()
                            .id(("istash", ix))
                            .p_2()
                            .rounded(px(6.))
                            .bg(if sel { p.accent_soft } else { p.surface })
                            .border_1()
                            .border_color(if sel { p.accent } else { p.border_soft })
                            .cursor_pointer()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.preview_stash_diff(tv.clone(), rv.clone(), window, cx);
                            }))
                            .child(div().text_xs().font_semibold().text_color(p.text).child(format!("{} · {}", st.stash_ref, st.subject)))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap_1()
                                    .child(flat_bordered_button(("isa", ix), CONTROL_H_COMPACT, true, 1200.0, cx).label("Apply").on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.apply_or_pop_stash(ta.clone(), ra.clone(), StashAction::Apply, window, cx);
                                    })))
                                    .child(flat_bordered_button(("isp", ix), CONTROL_H_COMPACT, true, 1200.0, cx).label("Pop").on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.confirm_stash_mutation(tp.clone(), rp.clone(), StashAction::Pop, window, cx);
                                    })))
                                    .child(flat_bordered_button(("isb", ix), CONTROL_H_COMPACT, true, 1200.0, cx).label("建分支").on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.open_create_branch_dialog(tb.clone(), Some(rb.clone()), window, cx);
                                    })))
                                    .child(Button::new(("isd", ix)).h(px(CONTROL_H_COMPACT)).min_w(px(48.)).danger().label("Drop").on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.confirm_stash_mutation(td.clone(), rd.clone(), StashAction::Drop, window, cx);
                                    }))),
                            )
                    })),
            )
    }

    fn render_inline_stash_diff_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let has_selected = self.selected_stash_ref.is_some();
        let has_diff_files = !self.stash_diff_state.read(cx).files().is_empty();
        if !has_selected || !has_diff_files {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .bg(p.canvas)
                .child(empty_state_block(
                    icon_layers(),
                    if has_selected {
                        "该 Stash 暂无文本差异"
                    } else {
                        "请选择左侧储藏条目"
                    },
                    if has_selected {
                        "此储藏可能仅包含空目录或二进制文件，可使用左侧按钮直接应用、弹出或新建分支。"
                    } else {
                        "点击左侧任意 Stash 条目，在此处预览其完整文件变更 Diff。"
                    },
                    None,
                    p,
                ))
                .into_any_element();
        }
        Diff::new(&self.stash_diff_state)
            .size_full()
            .line_number(true)
            .syntax_highlight(true)
            .header_visible(false)
            .soft_wrap(false)
            .change_indicator(DiffChangeIndicator::Signs)
            .into_any_element()
    }

    fn render_commit_composer(
        &self,
        target: &RepositoryTarget,
        raw_staged_count: u32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let has_staged = raw_staged_count > 0;
        let subject_val = self.commit_subject_input.read(cx).value();
        let can_commit = has_staged && !subject_val.trim().is_empty() && !self.commit_busy;
        let t_ai = target.clone();
        let t_commit = target.clone();
        let t_amend = target.clone();
        let t_undo = target.clone();
        let tapd_kw = self
            .runtime_snap
            .settings
            .tapd_keyword_for_workspace(&self.runtime_snap.workspace.id);

        div()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .px_3()
            .pt_2p5()
            .pb_3()
            .gap_2()
            .border_t_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(div().text_xs().font_semibold().text_color(p.text).child("提交变更"))
                            .child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded(px(999.))
                                    .bg(if has_staged { p.accent_soft } else { p.surface_2 })
                                    .text_xs()
                                    .text_color(if has_staged { p.accent } else { p.muted })
                                    .child(format!("{raw_staged_count} 个已暂存")),
                            )
                            .when(!tapd_kw.is_empty(), |el| {
                                el.child(Tag::info().small().outline().child(tapd_kw))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_0p5()
                            .child(
                                flat_icon_button("cmp-h-dec", CONTROL_H_COMPACT, false, cx)
                                    .icon(IconName::Minus)
                                    .tooltip("降低提交框高度")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.adjust_commit_panel_height(-30, cx);
                                    })),
                            )
                            .child(
                                flat_icon_button("cmp-h-inc", CONTROL_H_COMPACT, false, cx)
                                    .icon(IconName::Plus)
                                    .tooltip("增高提交框高度")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.adjust_commit_panel_height(30, cx);
                                    })),
                            )
                            .child(
                                flat_ghost_button(
                                    "composer-ai-draft",
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                    cx,
                                )
                                .loading(self.ai_generating)
                                .icon(icon_sparkles().xsmall())
                                .label("AI")
                                .tooltip("使用 AI 生成提交信息草稿")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.generate_ai_commit_message(t_ai.clone(), window, cx);
                                })),
                            )
                            .child(
                                flat_ghost_button(
                                    "composer-undo-last",
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                    cx,
                                )
                                .label("撤销")
                                .tooltip("软撤销最近一次提交并保留改动在暂存区")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.request_command_with_preflight(
                                        GitNestCommand::SoftUndoLastCommit {
                                            target: t_undo.clone(),
                                        },
                                        window,
                                        cx,
                                    );
                                })),
                            ),
                    ),
            )
            .child(Input::new(&self.commit_subject_input).h(px(CONTROL_H_COMPACT)))
            .child(
                div()
                    .flex_1()
                    .min_h(px(48.))
                    .overflow_hidden()
                    .child(Textarea::new(&self.commit_body_input).h_full().small()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        Checkbox::new("chk-push-after-commit")
                            .label("提交后推送")
                            .checked(self.push_after_commit)
                            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                this.push_after_commit = *checked;
                                this.save_current_commit_draft(cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                flat_bordered_button(
                                    "btn-amend-commit",
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                    cx,
                                )
                                .label("Amend")
                                .disabled(subject_val.trim().is_empty())
                                .tooltip(if subject_val.trim().is_empty() {
                                    "请先填写新的提交标题后再执行 Amend"
                                } else {
                                    "修补并替换最近一次提交信息"
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let msg = this.composed_commit_message(cx);
                                    this.request_command_with_preflight(
                                        GitNestCommand::AmendLastCommit {
                                            target: t_amend.clone(),
                                            new_message: msg,
                                        },
                                        window,
                                        cx,
                                    );
                                })),
                            )
                            .child(
                                style_rect_button(
                                    Button::new("btn-submit-commit").primary(),
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                )
                                .loading(self.commit_busy)
                                .disabled(!can_commit)
                                .tooltip(if self.commit_busy {
                                    "正在执行提交..."
                                } else if !has_staged {
                                    "请先暂存变更文件并填写提交标题"
                                } else if subject_val.trim().is_empty() {
                                    "请先填写提交标题"
                                } else {
                                    "提交当前已暂存的变更"
                                })
                                .label(if self.push_after_commit {
                                    "提交并推送"
                                } else {
                                    "提交"
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.submit_commit(t_commit.clone(), window, cx);
                                })),
                            ),
                    ),
            )
    }

    fn render_native_diff_pane(
        &self,
        target: &RepositoryTarget,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let ctx_expanded = self.diff_state.read(cx).context_lines().is_none();
        let active_path_opt = self.selected_change.as_ref().map(|s| s.path.clone());
        let active_path = active_path_opt.as_deref().unwrap_or("未选择文件");
        let (adds, dels) = self
            .last_diff_patch
            .as_ref()
            .filter(|(is_c, _, _)| !*is_c)
            .map(|(_, _, raw)| count_patch_line_stats(raw))
            .unwrap_or((0, 0));

        let conflict_progress = self.selected_change.as_ref().and_then(|sel| {
            if sel.section != StagingSection::Conflicted {
                return None;
            }
            let ds = self.diff_state.read(cx);
            let total = ds
                .files()
                .iter()
                .find(|f| f.path().as_ref() == sel.path)
                .map_or(0, |f| f.conflicts().len());
            let resolved_count = (0..total)
                .filter(|ix| ds.conflict_resolution(&sel.path, *ix).is_some())
                .count();
            let resolved_txt = ds.resolved_text(&sel.path);
            Some((sel.path.clone(), total, resolved_count, resolved_txt))
        });

        let t_resolve = target.clone();
        let t_standalone = target.clone();
        let copy_path = active_path_opt.clone();

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(p.canvas)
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
                    .bg(p.surface)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .flex_1()
                            .overflow_hidden()
                            .child(
                                flat_icon_button("diff-copy-file-path", CONTROL_H_COMPACT, false, cx)
                                    .icon(icon_file_code().small())
                                    .disabled(copy_path.is_none())
                                    .tooltip("复制文件路径")
                                    .on_click(move |_, window, cx| {
                                        if let Some(fp) = &copy_path {
                                            cx.write_to_clipboard(ClipboardItem::new_string(fp.clone()));
                                            window.push_notification(
                                                (NotificationType::Success, "文件路径已复制"),
                                                cx,
                                            );
                                        }
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .truncate()
                                    .text_color(p.text)
                                    .child(active_path.to_string()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .flex_shrink_0()
                            .when(active_path_opt.is_some() && (adds > 0 || dels > 0), |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .font_family("Cascadia Code")
                                        .text_xs()
                                        .child(div().font_semibold().text_color(p.green).child(format!("+{adds}")))
                                        .child(div().text_color(p.red).child(format!("-{dels}"))),
                                )
                            })
                            .when_some(conflict_progress, |this, (path, total, done, resolved_txt)| {
                                if let Some(txt) = resolved_txt {
                                    this.child(
                                        style_rect_button(
                                            Button::new("btn-save-resolved-conflict").primary(),
                                            CONTROL_H_COMPACT,
                                            true,
                                            1200.0,
                                        )
                                        .icon(IconName::Check)
                                        .label("写回并标记已解决")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.save_resolved_conflict(
                                                t_resolve.clone(),
                                                path.clone(),
                                                txt.clone(),
                                                window,
                                                cx,
                                            );
                                        })),
                                    )
                                } else {
                                    let remain = total.saturating_sub(done);
                                    this.child(
                                        Tag::danger().small().child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .child(icon_merge().xsmall())
                                                .child(format!("冲突 {done}/{total} (剩 {remain})")),
                                        ),
                                    )
                                }
                            })
                            .child(
                                flat_bordered_button(
                                    "diff-ctx-toggle",
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                    cx,
                                )
                                .label(if ctx_expanded { "恢复精简" } else { "展开全部" })
                                .tooltip(if ctx_expanded {
                                    "恢复默认 3 行上下文"
                                } else {
                                    "展开当前文件的全部上下文"
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.diff_state.update(cx, |d, cx| {
                                        let next = if d.context_lines().is_some() { None } else { Some(3) };
                                        d.set_context_lines(next, cx);
                                    });
                                })),
                            )
                            .child(
                                flat_icon_button(
                                    "diff-search-toggle",
                                    CONTROL_H_COMPACT,
                                    self.diff_search_open,
                                    cx,
                                )
                                .icon(Icon::new(IconName::Search).small())
                                .tooltip("在当前 Diff 中搜索 (Ctrl+F)")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if this.diff_search_open {
                                        this.close_diff_search(window, cx);
                                    } else {
                                        this.open_diff_search(window, cx);
                                    }
                                })),
                            )
                            .child(
                                flat_icon_button("diff-open-standalone", CONTROL_H_COMPACT, false, cx)
                                    .icon(Icon::new(IconName::ExternalLink).small())
                                    .tooltip("在独立窗口中打开 Diff（支持并排双栏 / 自动换行）")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_standalone_diff_viewer(
                                            t_standalone.clone(),
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .size_full()
                    .overflow_hidden()
                    .bg(p.canvas)
                    .child(if active_path_opt.is_none() {
                        empty_state_block(
                            icon_file_code(),
                            "选择左侧变更文件查看 Diff",
                            "内嵌工作台默认使用统一单栏；点击右上角外链图标可在独立查看器中切换并排双栏与自动换行。",
                            None,
                            p,
                        )
                        .into_any_element()
                    } else {
                        Diff::new(&self.diff_state)
                            .size_full()
                            .line_number(true)
                            .syntax_highlight(true)
                            .header_visible(false)
                            .soft_wrap(false)
                            .change_indicator(DiffChangeIndicator::Signs)
                            .into_any_element()
                    })
                    .when(self.diff_search_open, |el| {
                        el.child(self.render_floating_diff_search_popover(cx))
                    }),
            )
    }
}

pub(crate) fn count_patch_line_stats(raw: &str) -> (u32, u32) {
    let (mut adds, mut dels) = (0u32, 0u32);
    for line in raw.lines() {
        if line.starts_with('+') && !line.starts_with("+++") {
            adds += 1;
        } else if line.starts_with('-') && !line.starts_with("---") {
            dels += 1;
        }
    }
    (adds, dels)
}

fn render_change_line_stats(
    stats: Option<(u32, u32)>,
    is_binary: bool,
    p: GitNestPalette,
) -> Option<Div> {
    if is_binary {
        return Some(
            div()
                .flex_shrink_0()
                .px_1()
                .text_xs()
                .text_color(p.muted)
                .child("二进制"),
        );
    }
    let (add, del) = stats?;
    Some(
        div()
            .flex_shrink_0()
            .px_1()
            .flex()
            .items_center()
            .gap_1()
            .font_family("Cascadia Code")
            .text_xs()
            .child(div().font_semibold().text_color(p.green).child(format!("+{add}")))
            .child(div().text_color(p.red).child(format!("-{del}"))),
    )
}

fn aggregate_section_line_stats(
    items: &[ChangedPath],
    for_staged: bool,
    p: GitNestPalette,
) -> Option<Div> {
    let mut has_any = false;
    let (mut sum_a, mut sum_d) = (0u32, 0u32);
    for it in items {
        if !it.is_binary
            && let Some((a, d)) = it.section_line_stats(for_staged)
        {
            has_any = true;
            sum_a += a;
            sum_d += d;
        }
    }
    has_any.then(|| {
        div()
            .flex_shrink_0()
            .ml_1()
            .flex()
            .items_center()
            .gap_1()
            .font_family("Cascadia Code")
            .text_xs()
            .font_normal()
            .child(div().font_semibold().text_color(p.green).child(format!("+{sum_a}")))
            .child(div().text_color(p.red).child(format!("-{sum_d}")))
    })
}
