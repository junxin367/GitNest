use crate::app::GitNestApp;
use crate::icons::{icon_files, icon_history, icon_operations, icon_undo, icon_warning};
use crate::theme::GitNestPalette;
use crate::ui_primitives::GnButtonCursorExt as _;
use crate::ui_primitives::gn_input_regular_p;
use crate::ui_primitives::{
    AppToastTone, CONTROL_H_COMPACT, CONTROL_H_REGULAR, DIALOG_W_FILE_HISTORY, DIALOG_W_TARGET,
    configure_busy_dialog, configure_container_dialog, danger_strong_button_variant,
    dialog_body_max_h, empty_state_block, file_history_layout_h, flat_bordered_button,
    primary_button_variant, push_app_toast, style_rect_button,
};
use gitnest_core::{FileHistoryEntry, GitIgnoreScope, RepositoryTarget, StashAction, StashEntry};
use gitnest_git::IgnorePreflightPreview;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    Disableable as _, Icon, IconName, Sizable as _, StyledExt as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    diff::{Diff, DiffChangeIndicator, DiffFile, DiffMode, DiffState},
    input::InputState,
    scroll::ScrollableElement as _,
};

fn regular_action_button(id: impl Into<ElementId>, height: f32, cx: &App) -> Button {
    flat_bordered_button(id, height, true, 1200.0, cx)
}

fn primary_action_button(id: impl Into<ElementId>, height: f32, cx: &App) -> Button {
    let p = GitNestPalette::from_cx(cx);
    style_rect_button(Button::new(id), height, true, 1200.0)
        .custom(primary_button_variant(cx))
        .bg(p.primary_fill)
}

fn danger_action_button(id: impl Into<ElementId>, height: f32, cx: &App) -> Button {
    let p = GitNestPalette::from_cx(cx);
    style_rect_button(Button::new(id), height, true, 1200.0)
        .custom(danger_strong_button_variant(cx))
        .bg(p.red)
}
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;
use std::sync::Arc;

struct IgnoreRuleModalView {
    app: Entity<GitNestApp>,
    runtime: Arc<gitnest_runtime::WorkspaceRuntime>,
    target: RepositoryTarget,
    relative_path: String,
    scope: GitIgnoreScope,
    loading: bool,
    submitting: bool,
    preview: Option<IgnorePreflightPreview>,
    error: Option<String>,
    _task: Option<Task<()>>,
}

impl IgnoreRuleModalView {
    fn new(
        app: Entity<GitNestApp>,
        runtime: Arc<gitnest_runtime::WorkspaceRuntime>,
        target: RepositoryTarget,
        relative_path: String,
        scope: GitIgnoreScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            app,
            runtime,
            target,
            relative_path,
            scope,
            loading: true,
            submitting: false,
            preview: None,
            error: None,
            _task: None,
        };
        view.reload_preview(window, cx);
        view
    }

    fn reload_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.loading = true;
        self.preview = None;
        self.error = None;
        cx.notify();
        let rt = Arc::clone(&self.runtime);
        let t = self.target.clone();
        let rel = self.relative_path.clone();
        let sc = self.scope;
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.preflight_ignore_rule(&t, &rel, sc).await })
                })
                .await;
            let _ = this.update_in(cx, |v, _, cx| {
                v.loading = false;
                match res {
                    Ok(p) => v.preview = Some(p),
                    Err(e) => v.error = Some(e.to_string()),
                }
                cx.notify();
            });
        }));
    }

    fn submit_write(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prev) = self.preview.clone() else {
            return;
        };
        if self.loading || self.submitting {
            return;
        }
        self.submitting = true;
        self.error = None;
        cx.notify();
        let rt = Arc::clone(&self.runtime);
        let app_ent = self.app.clone();
        let t = self.target.clone();
        let rel = self.relative_path.clone();
        let sc = self.scope;
        let expected_fp = prev.existing_fingerprint;
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let t_run = t.clone();
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let fresh = rt.preflight_ignore_rule(&t_run, &rel, sc).await?;
                        if fresh.existing_fingerprint != expected_fp {
                            return Err(gitnest_core::GitNestError::Workspace(
                                "目标文件或 .gitignore 已变化，请重新预览后再写入。".into(),
                            ));
                        }
                        rt.execute_ignore_rule(&t_run, &rel, sc).await
                    })
                })
                .await;
            let _ = this.update_in(cx, |v, window, cx| {
                v.submitting = false;
                match res {
                    Ok(_) => {
                        window.close_dialog(cx);
                        app_ent.update(cx, |app, cx| {
                            app.sync_from_runtime(cx);
                            app.auto_select_first_change(&t, window, cx);
                        });
                    }
                    Err(e) => {
                        v.preview = None;
                        v.error = Some(e.to_string());
                        cx.notify();
                    }
                }
            });
        }));
    }
}

impl Render for IgnoreRuleModalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let body_max_h = dialog_body_max_h(window, false);
        let busy = self.submitting;
        let show_retry = self.preview.is_none() && !self.loading && !busy;

        div()
            .id("ignore-rule-dialog-body")
            .test_support()
            .max_h(px(body_max_h))
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_3()
            .text_xs()
            .child(
                div()
                    .font_family("Cascadia Code")
                    .text_color(p.text)
                    .child(self.relative_path.clone()),
            )
            .when(self.loading, |el| {
                el.child(div().text_color(p.muted).child("正在检查文件并生成规则…"))
            })
            .when_some(self.preview.clone(), |el, prev| {
                el.child(div().text_color(p.text_soft).child(prev.summary))
                    .child(
                        div()
                            .text_color(p.muted)
                            .child(format!("追加到 {}：", prev.ignore_file_path)),
                    )
                    .child(
                        div()
                            .p_2p5()
                            .rounded(px(8.))
                            .bg(p.surface_2)
                            .border_1()
                            .border_color(p.border_soft)
                            .font_family("Cascadia Code")
                            .text_color(p.accent)
                            .child(prev.rule),
                    )
                    .when(!prev.warnings.is_empty(), |w_el| {
                        w_el.child(
                            div()
                                .p_2()
                                .rounded(px(8.))
                                .bg(p.yellow_soft)
                                .border_1()
                                .border_color(p.yellow.opacity(0.35))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .text_color(p.yellow)
                                .children(prev.warnings.into_iter().map(|w| div().child(w))),
                        )
                    })
            })
            .when_some(self.error.clone(), |el, err| {
                el.child(
                    div()
                        .p_2()
                        .rounded(px(8.))
                        .bg(p.red_soft)
                        .border_1()
                        .border_color(p.red.opacity(0.35))
                        .text_color(p.red)
                        .child(err),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .pt_1()
                    .child(
                        regular_action_button("ign-cancel", CONTROL_H_REGULAR, cx)
                            .label("取消")
                            .gn_disabled(busy)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(if show_retry {
                        regular_action_button("ign-retry", CONTROL_H_REGULAR, cx)
                            .label("重新预览")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.reload_preview(window, cx);
                            }))
                            .into_any_element()
                    } else {
                        primary_action_button("ign-confirm", CONTROL_H_REGULAR, cx)
                            .label(if busy {
                                "正在写入…"
                            } else {
                                "写入 .gitignore"
                            })
                            .gn_disabled(self.preview.is_none() || self.loading || busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit_write(window, cx);
                            }))
                            .into_any_element()
                    }),
            )
    }
}

struct DiscardModalView {
    app: Entity<GitNestApp>,
    runtime: Arc<gitnest_runtime::WorkspaceRuntime>,
    target: RepositoryTarget,
    is_single_file: bool,
    tracked_paths: Vec<String>,
    untracked_paths: Vec<String>,
    submitting: bool,
    error: Option<String>,
}

impl DiscardModalView {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        self.submitting = true;
        self.error = None;
        cx.notify();
        let rt = Arc::clone(&self.runtime);
        let app_ent = self.app.clone();
        let t = self.target.clone();
        let tracked = self.tracked_paths.clone();
        let untracked = self.untracked_paths.clone();
        cx.spawn_in(window, async move |this, cx| {
            let t_run = t.clone();
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.discard_files(&t_run, &tracked, &untracked).await })
                })
                .await;
            let _ = this.update_in(cx, |v, window, cx| {
                v.submitting = false;
                match res {
                    Ok(()) => {
                        window.close_dialog(cx);
                        app_ent.update(cx, |app, cx| {
                            app.sync_from_runtime(cx);
                            app.auto_select_first_change(&t, window, cx);
                        });
                    }
                    Err(e) => {
                        v.error = Some(e.to_string());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

impl Render for DiscardModalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let body_max_h = dialog_body_max_h(window, false);
        let untracked_cnt = self.untracked_paths.len();
        let tracked_cnt = self.tracked_paths.len();
        let total = tracked_cnt + untracked_cnt;
        let has_untracked = untracked_cnt > 0;
        let single_path = self
            .tracked_paths
            .first()
            .or_else(|| self.untracked_paths.first())
            .cloned()
            .unwrap_or_default();

        let target_label = if self.is_single_file {
            "目标文件"
        } else {
            "影响范围"
        };
        let target_summary = if self.is_single_file {
            single_path
        } else if has_untracked {
            format!("{total} 个文件 · {untracked_cnt} 个未跟踪文件")
        } else {
            format!("{total} 个文件")
        };
        let warning = if has_untracked {
            format!(
                "其中 {untracked_cnt} 个未跟踪文件将从磁盘永久删除，不会移入回收站，且无法撤销。{}",
                if tracked_cnt > 0 {
                    " 其余文件的工作区修改也会被还原。"
                } else {
                    ""
                }
            )
        } else {
            "工作区中的修改将被还原，此操作无法撤销。".to_string()
        };
        let confirm_label = if self.submitting {
            "处理中…"
        } else if has_untracked {
            "永久删除并放弃"
        } else {
            "确认放弃"
        };

        div()
            .id("discard-confirm-dialog-body")
            .test_support()
            .max_h(px(body_max_h))
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_3()
            .text_xs()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_color(p.muted).child(target_label))
                    .child(
                        div()
                            .px_2p5()
                            .py_1p5()
                            .rounded(px(8.))
                            .bg(p.surface_2)
                            .border_1()
                            .border_color(p.border_soft)
                            .font_family("Cascadia Code")
                            .text_color(p.text)
                            .child(target_summary),
                    ),
            )
            .child(
                div()
                    .p_2p5()
                    .rounded(px(8.))
                    .bg(p.red_soft)
                    .border_1()
                    .border_color(p.red.opacity(0.35))
                    .flex()
                    .items_start()
                    .gap_2()
                    .text_color(p.red)
                    .child(icon_warning().with_size(px(15.)))
                    .child(div().flex_1().child(warning)),
            )
            .when_some(self.error.clone(), |el, err| {
                el.child(div().text_color(p.red).child(err))
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .pt_1()
                    .child(
                        regular_action_button("discard-cancel", CONTROL_H_COMPACT, cx)
                            .label("取消")
                            .gn_disabled(self.submitting)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        danger_action_button("discard-confirm", CONTROL_H_COMPACT, cx)
                            .label(confirm_label)
                            .gn_disabled(self.submitting)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit(window, cx);
                            })),
                    ),
            )
    }
}

struct CreateStashModalView {
    app: Entity<GitNestApp>,
    runtime: Arc<gitnest_runtime::WorkspaceRuntime>,
    target: RepositoryTarget,
    single_path: Option<String>,
    msg_input: Entity<InputState>,
    include_untracked: bool,
    submitting: bool,
    error: Option<String>,
}

impl CreateStashModalView {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        self.submitting = true;
        self.error = None;
        cx.notify();
        let msg = self.msg_input.read(cx).value().trim().to_string();
        let inc = self.include_untracked;
        let sp = self.single_path.clone();
        let rt = Arc::clone(&self.runtime);
        let app_ent = self.app.clone();
        let t = self.target.clone();
        cx.spawn_in(window, async move |this, cx| {
            let t_run = t.clone();
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        rt.stash_push(
                            &t_run,
                            (!msg.is_empty()).then_some(msg.as_str()),
                            inc,
                            sp.as_deref(),
                        )
                        .await
                    })
                })
                .await;
            let _ = this.update_in(cx, |v, window, cx| {
                v.submitting = false;
                match res {
                    Ok(()) => {
                        window.close_dialog(cx);
                        app_ent.update(cx, |app, cx| {
                            app.sync_from_runtime(cx);
                            app.load_branches_and_stashes_async(t.clone(), window, cx);
                            app.auto_select_first_change(&t, window, cx);
                            push_app_toast(
                                window,
                                cx,
                                "储藏操作完成",
                                "已创建储藏记录",
                                AppToastTone::Success,
                            );
                        });
                    }
                    Err(e) => {
                        v.error = Some(e.to_string());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

impl Render for CreateStashModalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let scope_text = format!(
            "范围：{}",
            self.single_path.as_deref().unwrap_or("当前工作区全部改动")
        );
        div()
            .id("create-stash-dialog-body")
            .test_support()
            .flex()
            .flex_col()
            .gap_3()
            .text_xs()
            .child(div().text_color(p.text_soft).child(scope_text))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_color(p.text).child("储藏备注（可选）"))
                    .child(gn_input_regular_p(&self.msg_input, p)),
            )
            .child(
                Checkbox::new("stash-include-untracked")
                    .checked(self.include_untracked)
                    .disabled(self.submitting)
                    .label("包含未跟踪文件")
                    .on_change(cx.listener(|this, checked: &bool, _, cx| {
                        this.include_untracked = *checked;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .text_color(p.muted)
                    .child("储藏成功后，所选范围的改动会从工作区移出；可在储藏列表恢复。"),
            )
            .when_some(self.error.clone(), |el, err| {
                el.child(div().text_color(p.red).child(err))
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .pt_1()
                    .child(
                        regular_action_button("stash-dlg-cancel", CONTROL_H_REGULAR, cx)
                            .label("取消")
                            .gn_disabled(self.submitting)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        primary_action_button("stash-dlg-ok", CONTROL_H_REGULAR, cx)
                            .label(if self.submitting {
                                "正在执行…"
                            } else {
                                "创建储藏"
                            })
                            .gn_disabled(self.submitting)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit(window, cx);
                            })),
                    ),
            )
    }
}

struct StashActionModalView {
    app: Entity<GitNestApp>,
    runtime: Arc<gitnest_runtime::WorkspaceRuntime>,
    target: RepositoryTarget,
    stash: StashEntry,
    action: StashAction,
    submitting: bool,
    error: Option<String>,
}

impl StashActionModalView {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        self.submitting = true;
        self.error = None;
        cx.notify();
        let rt = Arc::clone(&self.runtime);
        let app_ent = self.app.clone();
        let t = self.target.clone();
        let sref = self.stash.stash_ref.clone();
        let shash = self.stash.hash.clone();
        let act = self.action;
        cx.spawn_in(window, async move |this, cx| {
            let t_run = t.clone();
            let sref_run = sref.clone();
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let exp = (!shash.is_empty()).then_some(shash.as_str());
                        rt.stash_mutate_checked(&t_run, &sref_run, exp, act).await
                    })
                })
                .await;
            let _ = this.update_in(cx, |v, window, cx| {
                v.submitting = false;
                match res {
                    Ok(()) => {
                        window.close_dialog(cx);
                        app_ent.update(cx, |app, cx| {
                            app.sync_from_runtime(cx);
                            app.reload_stashes_selecting_adjacent(
                                t.clone(),
                                &sref,
                                act,
                                window,
                                cx,
                            );
                            app.auto_select_first_change(&t, window, cx);
                            push_app_toast(
                                window,
                                cx,
                                "储藏操作完成",
                                format!("已完成 {sref} 操作"),
                                AppToastTone::Success,
                            );
                        });
                    }
                    Err(e) => {
                        v.error = Some(e.to_string());
                        push_app_toast(
                            window,
                            cx,
                            "储藏操作未完成",
                            e.to_string(),
                            AppToastTone::Error,
                        );
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

impl Render for StashActionModalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let (desc, warn, confirm_label, is_danger) = match self.action {
            StashAction::Apply => (
                "储藏中的变更会应用到当前工作区，储藏记录仍然保留。",
                "当前工作区的未提交修改可能与储藏内容冲突。发生冲突时，请在工作区中解决冲突。",
                "确认恢复",
                false,
            ),
            StashAction::Drop => (
                "这条储藏记录会从储藏列表中永久删除。",
                "删除后无法通过 GitNest 撤销；储藏中的变更不会恢复到当前工作区。",
                "永久删除",
                true,
            ),
            StashAction::Pop => (
                "Git 会先把储藏中的变更应用到当前工作区。",
                "仅在恢复成功后才会删除储藏记录；若发生冲突，Git 会保留这条储藏记录。",
                "恢复并删除",
                true,
            ),
        };
        let short_hash: String = self.stash.hash.chars().take(8).collect();
        let btn_label = if self.submitting {
            "处理中…"
        } else {
            confirm_label
        };

        div()
            .id("stash-action-dialog-body")
            .test_support()
            .flex()
            .flex_col()
            .gap_3()
            .text_xs()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_color(p.muted).child("目标储藏"))
                    .child(
                        div()
                            .px_2p5()
                            .py_1p5()
                            .rounded(px(8.))
                            .bg(p.surface_2)
                            .border_1()
                            .border_color(p.border_soft)
                            .flex()
                            .items_center()
                            .gap_2()
                            .font_family("Cascadia Code")
                            .child(
                                div()
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child(self.stash.stash_ref.clone()),
                            )
                            .when(!short_hash.is_empty(), |el| {
                                el.child(div().text_color(p.muted).child(short_hash))
                            }),
                    )
                    .child(
                        div()
                            .font_medium()
                            .text_color(p.text_soft)
                            .child(self.stash.subject.clone()),
                    ),
            )
            .child(
                div()
                    .p_2p5()
                    .rounded(px(8.))
                    .bg(if is_danger { p.red_soft } else { p.surface_2 })
                    .border_1()
                    .border_color(if is_danger {
                        p.red.opacity(0.35)
                    } else {
                        p.border_soft
                    })
                    .flex()
                    .items_start()
                    .gap_2()
                    .text_color(if is_danger { p.red } else { p.text_soft })
                    .child(
                        if is_danger {
                            icon_warning()
                        } else {
                            icon_operations()
                        }
                        .with_size(px(15.)),
                    )
                    .child(div().flex_1().child(format!("{desc} {warn}"))),
            )
            .when_some(self.error.clone(), |el, err| {
                el.child(div().text_color(p.red).child(err))
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .pt_1()
                    .child(
                        regular_action_button("stash-act-cancel", CONTROL_H_COMPACT, cx)
                            .label("取消")
                            .gn_disabled(self.submitting)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(if is_danger {
                        danger_action_button("stash-act-confirm", CONTROL_H_COMPACT, cx)
                            .label(btn_label)
                            .gn_disabled(self.submitting)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit(window, cx);
                            }))
                            .into_any_element()
                    } else {
                        primary_action_button("stash-act-confirm", CONTROL_H_COMPACT, cx)
                            .icon(icon_undo().with_size(px(14.)))
                            .label(btn_label)
                            .gn_disabled(self.submitting)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit(window, cx);
                            }))
                            .into_any_element()
                    }),
            )
    }
}

const FILE_HISTORY_PAGE_SIZE: usize = 50;
const FILE_HISTORY_CACHE_LIMIT: usize = 32;

struct FileHistoryModalView {
    runtime: Arc<gitnest_runtime::WorkspaceRuntime>,
    target: RepositoryTarget,
    relative_path: String,
    revision: String,
    entries: Vec<FileHistoryEntry>,
    has_more: bool,
    loading_list: bool,
    list_error: Option<String>,
    selected_ix: Option<usize>,
    loading_diff: bool,
    diff_error: Option<String>,
    current_patch: String,
    diff_cache: HashMap<String, String>,
    diff_state: Entity<DiffState>,
    split_mode: bool,
    wrap_lines: bool,
    _list_task: Option<Task<()>>,
    _diff_task: Option<Task<()>>,
}

impl FileHistoryModalView {
    fn new(
        runtime: Arc<gitnest_runtime::WorkspaceRuntime>,
        target: RepositoryTarget,
        relative_path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let diff_state = cx.new(|cx| {
            DiffState::new(Vec::<DiffFile>::new(), cx)
                .with_mode(DiffMode::Unified)
                .with_context_lines(Some(3))
                .with_inline_unit(None)
        });
        let mut view = Self {
            runtime,
            target,
            relative_path,
            revision: "HEAD".into(),
            entries: Vec::new(),
            has_more: false,
            loading_list: true,
            list_error: None,
            selected_ix: None,
            loading_diff: false,
            diff_error: None,
            current_patch: String::new(),
            diff_cache: HashMap::new(),
            diff_state,
            split_mode: false,
            wrap_lines: false,
            _list_task: None,
            _diff_task: None,
        };
        view.load_page(0, window, cx);
        view
    }

    fn load_page(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.loading_list = true;
        self.list_error = None;
        cx.notify();
        let rt = Arc::clone(&self.runtime);
        let t = self.target.clone();
        let rel = self.relative_path.clone();
        self._list_task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        rt.load_file_history_page(&t, &rel, offset, FILE_HISTORY_PAGE_SIZE)
                            .await
                    })
                })
                .await;
            let _ = this.update_in(cx, |v, window, cx| {
                v.loading_list = false;
                match res {
                    Ok((rev, page, more)) => {
                        v.revision = rev;
                        if offset == 0 {
                            v.entries = page;
                        } else {
                            v.entries.extend(page);
                        }
                        v.has_more = more;
                        if offset == 0 && !v.entries.is_empty() {
                            v.select_entry(0, window, cx);
                        }
                    }
                    Err(e) => v.list_error = Some(e.to_string()),
                }
                cx.notify();
            });
        }));
    }

    fn select_entry(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.entries.get(ix).cloned() else {
            return;
        };
        self.selected_ix = Some(ix);
        self.diff_error = None;
        let cache_key = format!("{}:{}", entry.commit.hash, entry.file_path);
        if let Some(cached) = self.diff_cache.get(&cache_key).cloned() {
            self.loading_diff = false;
            self.apply_patch(cached, cx);
            return;
        }
        self.loading_diff = true;
        cx.notify();
        let rt = Arc::clone(&self.runtime);
        let t = self.target.clone();
        let hash = entry.commit.hash.clone();
        let fp = entry.file_path.clone();
        let prev = entry.previous_path.clone();
        self._diff_task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        rt.load_file_commit_diff(&t, &hash, &fp, prev.as_deref())
                            .await
                    })
                })
                .await;
            let _ = this.update_in(cx, |v, _, cx| {
                v.loading_diff = false;
                match res {
                    Ok(patch) => {
                        if v.diff_cache.len() >= FILE_HISTORY_CACHE_LIMIT {
                            v.diff_cache.clear();
                        }
                        v.diff_cache.insert(cache_key, patch.clone());
                        v.apply_patch(patch, cx);
                    }
                    Err(e) => {
                        v.diff_error = Some(e.to_string());
                        cx.notify();
                    }
                }
            });
        }));
    }

    fn apply_patch(&mut self, patch: String, cx: &mut Context<Self>) {
        let parsed = DiffFile::parse(&patch).unwrap_or_default();
        self.current_patch = patch;
        self.diff_state.update(cx, |d, cx| d.set_files(parsed, cx));
        cx.notify();
    }

    fn render_sidebar(&self, p: GitNestPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let rev_short: String = self.revision.chars().take(8).collect();
        let cur_offset = self.entries.len();

        div()
            .w(px(300.))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(p.border_soft)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .p_3()
                    .border_b_1()
                    .border_color(p.border_soft)
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .truncate()
                            .text_color(p.text)
                            .child(self.relative_path.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.muted)
                            .child(format!("只读已提交版本 · {rev_short}")),
                    ),
            )
            .when_some(self.list_error.clone(), |el, err| {
                el.child(
                    div()
                        .p_2()
                        .bg(p.red_soft)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_xs()
                        .text_color(p.red)
                        .child(err)
                        .child(
                            regular_action_button("fh-retry", CONTROL_H_COMPACT, cx)
                                .label("重试读取")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.load_page(cur_offset, window, cx);
                                })),
                        ),
                )
            })
            .child(
                div()
                    .id("file-history-list-scroll")
                    .flex_1()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .overflow_y_scrollbar()
                    .when(self.loading_list && self.entries.is_empty(), |el| {
                        el.child(
                            div()
                                .p_3()
                                .text_xs()
                                .text_color(p.muted)
                                .child("正在读取文件历史…"),
                        )
                    })
                    .when(!self.loading_list && self.entries.is_empty(), |el| {
                        el.child(div().p_3().text_xs().text_color(p.muted).child(
                            "此路径没有已提交历史。未跟踪文件或尚无提交的仓库没有可追溯记录。",
                        ))
                    })
                    .when(!self.entries.is_empty(), |el| {
                        el.child(div().px_1().text_xs().text_color(p.muted).child(format!(
                            "已加载 {} 条 · 每次 50 条 · 跟随重命名",
                            self.entries.len()
                        )))
                        .children(self.entries.iter().enumerate().map(|(ix, entry)| {
                            let selected = self.selected_ix == Some(ix);
                            let path_line = match &entry.previous_path {
                                Some(prev) => format!("{prev} → {}", entry.file_path),
                                None => entry.file_path.clone(),
                            };
                            div()
                                .id(("fh-row", ix))
                                .test_support()
                                .p_2()
                                .rounded(px(8.))
                                .cursor_pointer()
                                .bg(if selected {
                                    p.accent_soft
                                } else {
                                    transparent_black()
                                })
                                .when(!selected, |r| r.hover(|s| s.bg(p.surface_hover)))
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.select_entry(ix, window, cx);
                                }))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .truncate()
                                        .text_color(p.text)
                                        .child(entry.commit.subject.clone()),
                                )
                                .child(div().text_xs().text_color(p.text_soft).child(format!(
                                    "{} · {}",
                                    entry.commit.short_hash, entry.commit.author_name
                                )))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.muted)
                                        .child(entry.commit.authored_at.clone()),
                                )
                                .child(
                                    div()
                                        .font_family("Cascadia Code")
                                        .text_xs()
                                        .truncate()
                                        .text_color(p.muted)
                                        .child(path_line),
                                )
                        }))
                        .child(if self.has_more {
                            regular_action_button("fh-load-more", CONTROL_H_COMPACT, cx)
                                .label("加载更多历史")
                                .gn_disabled(self.loading_list)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.load_page(cur_offset, window, cx);
                                }))
                                .into_any_element()
                        } else {
                            div()
                                .py_1()
                                .text_center()
                                .text_xs()
                                .text_color(p.muted)
                                .child("已到当前历史范围末尾")
                                .into_any_element()
                        })
                    }),
            )
    }

    fn render_detail(&self, p: GitNestPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let selected_entry = self.selected_ix.and_then(|ix| self.entries.get(ix));
        let is_binary = self.current_patch.contains("Binary files ")
            || self.current_patch.contains("GIT binary patch");
        let has_hunks = self.current_patch.lines().any(|l| l.starts_with("@@ "));
        let metadata_only = !self.current_patch.trim().is_empty() && !is_binary && !has_hunks;

        div()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(p.canvas)
            .child(
                div()
                    .h(px(36.))
                    .px_3()
                    .border_b_1()
                    .border_color(p.border_soft)
                    .bg(p.surface)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .font_family("Cascadia Code")
                            .text_xs()
                            .truncate()
                            .text_color(p.text)
                            .child(
                                selected_entry
                                    .map(|e| e.file_path.clone())
                                    .unwrap_or_else(|| self.relative_path.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                flat_bordered_button(
                                    "fh-mode-split",
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                    cx,
                                )
                                .label("并排")
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.split_mode = true;
                                        this.diff_state
                                            .update(cx, |d, cx| d.set_mode(DiffMode::Split, cx));
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                flat_bordered_button(
                                    "fh-mode-unified",
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                    cx,
                                )
                                .label("统一")
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.split_mode = false;
                                        this.diff_state
                                            .update(cx, |d, cx| d.set_mode(DiffMode::Unified, cx));
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                flat_bordered_button(
                                    "fh-toggle-wrap",
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                    cx,
                                )
                                .label("自动换行")
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.wrap_lines = !this.wrap_lines;
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .size_full()
                    .overflow_hidden()
                    .child(if self.loading_diff {
                        empty_state_block(
                            Icon::new(IconName::LoaderCircle),
                            "正在读取提交变更…",
                            "",
                            None,
                            p,
                        )
                        .into_any_element()
                    } else if let Some(err) = &self.diff_error {
                        empty_state_block(icon_warning(), "无法读取变更", err.clone(), None, p)
                            .into_any_element()
                    } else if selected_entry.is_none() {
                        empty_state_block(
                            icon_history(),
                            "没有可显示的提交差异",
                            "选择左侧已提交历史记录查看文件变更。",
                            None,
                            p,
                        )
                        .into_any_element()
                    } else if is_binary {
                        empty_state_block(
                            icon_files(),
                            "二进制文件",
                            "二进制文件不在 Renderer 中加载内容。",
                            None,
                            p,
                        )
                        .into_any_element()
                    } else if metadata_only || self.current_patch.trim().is_empty() {
                        let msg = selected_entry
                            .and_then(|e| {
                                e.previous_path.as_ref().map(|prev| {
                                    format!(
                                        "文件重命名：{prev} → {}。此提交未改变文本行内容。",
                                        e.file_path
                                    )
                                })
                            })
                            .unwrap_or_else(|| {
                                "此提交仅变更文件路径或文件属性，未改变文本行内容。".into()
                            });
                        empty_state_block(icon_files(), "没有文本行变更", msg, None, p)
                            .into_any_element()
                    } else {
                        Diff::new(&self.diff_state)
                            .size_full()
                            .line_number(true)
                            .syntax_highlight(true)
                            .header_visible(false)
                            .soft_wrap(self.wrap_lines)
                            .change_indicator(DiffChangeIndicator::Signs)
                            .into_any_element()
                    }),
            )
    }
}

impl Render for FileHistoryModalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let layout_h = file_history_layout_h(window);
        div()
            .id("file-history-dialog-body")
            .test_support()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .h(px(layout_h))
                    .w_full()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.border_soft)
                    .overflow_hidden()
                    .flex()
                    .child(self.render_sidebar(p, cx))
                    .child(self.render_detail(p, cx)),
            )
            .child(
                div().flex().justify_end().child(
                    regular_action_button("fh-close-btn", CONTROL_H_REGULAR, cx)
                        .label("关闭")
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
    }
}

impl GitNestApp {
    pub fn open_ignore_dialog(
        &mut self,
        target: RepositoryTarget,
        relative_path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_ignore_dialog_with_scope(
            target,
            relative_path,
            GitIgnoreScope::ExactFile,
            window,
            cx,
        );
    }

    pub fn open_ignore_dialog_with_scope(
        &mut self,
        target: RepositoryTarget,
        relative_path: String,
        scope: GitIgnoreScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app_ent = cx.entity().clone();
        let rt = Arc::clone(&self.runtime);
        let panel = cx.new(|cx| {
            IgnoreRuleModalView::new(app_ent, rt, target, relative_path, scope, window, cx)
        });
        window.open_dialog(cx, move |dialog, _, cx| {
            let busy = panel.read(cx).submitting;
            configure_busy_dialog(dialog, DIALOG_W_TARGET, busy)
                .title("预览忽略规则")
                .centered()
                .child(panel.clone())
        });
    }

    pub fn open_discard_confirmation_dialog(
        &mut self,
        target: RepositoryTarget,
        is_single_file: bool,
        tracked_paths: Vec<String>,
        untracked_paths: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let total = tracked_paths.len() + untracked_paths.len();
        if total == 0 {
            return;
        }
        let has_untracked = !untracked_paths.is_empty();
        let title = if is_single_file {
            if has_untracked {
                "永久删除未跟踪文件？".to_string()
            } else {
                "放弃文件更改？".to_string()
            }
        } else {
            format!("放弃 {total} 个文件的更改？")
        };
        let app_ent = cx.entity().clone();
        let rt = Arc::clone(&self.runtime);
        let panel = cx.new(|_| DiscardModalView {
            app: app_ent,
            runtime: rt,
            target,
            is_single_file,
            tracked_paths,
            untracked_paths,
            submitting: false,
            error: None,
        });
        window.open_dialog(cx, move |dialog, _, cx| {
            let busy = panel.read(cx).submitting;
            configure_busy_dialog(dialog, DIALOG_W_TARGET, busy)
                .title(title.clone())
                .centered()
                .child(panel.clone())
        });
    }

    pub fn open_create_stash_dialog(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_create_stash_dialog_with_path(target, None, window, cx);
    }

    pub fn open_create_stash_dialog_with_path(
        &mut self,
        target: RepositoryTarget,
        single_path: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let msg_input = cx.new(|cx| InputState::new(window, cx));
        let default_untracked = single_path.is_some();
        let app_ent = cx.entity().clone();
        let rt = Arc::clone(&self.runtime);
        let panel = cx.new(|_| CreateStashModalView {
            app: app_ent,
            runtime: rt,
            target,
            single_path,
            msg_input,
            include_untracked: default_untracked,
            submitting: false,
            error: None,
        });
        window.open_dialog(cx, move |dialog, _, cx| {
            let busy = panel.read(cx).submitting;
            configure_busy_dialog(dialog, DIALOG_W_TARGET, busy)
                .title("创建储藏")
                .centered()
                .child(panel.clone())
        });
    }

    pub fn open_stash_action_dialog(
        &mut self,
        target: RepositoryTarget,
        stash: StashEntry,
        action: StashAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = match action {
            StashAction::Apply => format!("恢复 {}？", stash.stash_ref),
            StashAction::Drop => format!("删除 {}？", stash.stash_ref),
            StashAction::Pop => format!("恢复并删除 {}？", stash.stash_ref),
        };
        let app_ent = cx.entity().clone();
        let rt = Arc::clone(&self.runtime);
        let panel = cx.new(|_| StashActionModalView {
            app: app_ent,
            runtime: rt,
            target,
            stash,
            action,
            submitting: false,
            error: None,
        });
        window.open_dialog(cx, move |dialog, _, cx| {
            let busy = panel.read(cx).submitting;
            configure_busy_dialog(dialog, DIALOG_W_TARGET, busy)
                .title(title.clone())
                .centered()
                .child(panel.clone())
        });
    }

    pub fn open_changes_file_history_dialog(
        &mut self,
        target: RepositoryTarget,
        relative_path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        let panel = cx.new(|cx| FileHistoryModalView::new(rt, target, relative_path, window, cx));
        window.open_dialog(cx, move |dialog, _, _| {
            configure_container_dialog(dialog, DIALOG_W_FILE_HISTORY)
                .title("文件历史")
                .centered()
                .child(panel.clone())
        });
    }
}
