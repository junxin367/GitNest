use crate::app::GitNestApp;
use crate::theme::GitNestPalette;
use crate::ui_primitives::GnButtonCursorExt as _;
use crate::ui_primitives::{
    AppToastTone, CONTROL_H_REGULAR, DIALOG_NOTES_MAX_H, DIALOG_W_TARGET, configure_busy_dialog,
    configure_container_dialog, danger_strong_button_variant, dialog_body_max_h,
    flat_bordered_button, gn_input_regular, gn_input_regular_p, primary_button_variant,
    push_app_toast, style_rect_button,
};
use gitnest_core::{GitNestCommand, MergeMode, RepositoryTarget, ResetMode, WorkflowAction};
use gitnest_git::WorkflowInspectContext;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    Disableable as _, Sizable as _, StyledExt as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    dialog::DialogFooter,
    input::{InputState, Textarea, TextareaState},
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

fn primary_btn(id: impl Into<ElementId>, h: f32, cx: &App) -> Button {
    let p = GitNestPalette::from_cx(cx);
    style_rect_button(Button::new(id), h, true, 1200.0)
        .custom(primary_button_variant(cx))
        .bg(p.primary_fill)
}

fn danger_btn(id: impl Into<ElementId>, h: f32, cx: &App) -> Button {
    let p = GitNestPalette::from_cx(cx);
    style_rect_button(Button::new(id), h, true, 1200.0)
        .custom(danger_strong_button_variant(cx))
        .bg(p.red)
}

fn render_rewrite_notice(ctx: &WorkflowInspectContext, p: GitNestPalette) -> Div {
    let remote_note = if !ctx.remote_branches_containing_head.is_empty() {
        format!(
            "当前提交已存在于本地记录的远程分支：{}。后续推送可能被拒绝，请先与协作者协调。",
            ctx.remote_branches_containing_head.join("、")
        )
    } else {
        "是否已推送依据本地远程引用判断；操作前请确认该历史可以改写。".to_string()
    };
    div()
        .p_2p5()
        .rounded(px(8.))
        .bg(p.surface_2)
        .border_1()
        .border_color(p.border_soft)
        .flex()
        .flex_col()
        .gap_1()
        .text_xs()
        .text_color(p.text_soft)
        .child("这会改写当前分支的本地历史。")
        .child(div().text_color(p.muted).child(remote_note))
}

fn render_revision_card(
    hash: &str,
    subject: &str,
    ref_name: Option<&str>,
    p: GitNestPalette,
) -> Div {
    let short: String = hash.chars().take(12).collect();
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
        .overflow_hidden()
        .when_some(ref_name.filter(|s| !s.is_empty()), |el, rn| {
            el.child(
                div()
                    .px_1p5()
                    .py_0p5()
                    .rounded(px(999.))
                    .bg(p.accent_soft)
                    .text_color(p.accent)
                    .font_semibold()
                    .child(rn.to_string()),
            )
        })
        .child(
            div()
                .font_family("Cascadia Code")
                .text_color(p.text)
                .child(short),
        )
        .when(!subject.is_empty(), |el| {
            el.child(
                div()
                    .truncate()
                    .text_color(p.text_soft)
                    .child(subject.to_string()),
            )
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryOpDialogKind {
    Reset,
    CheckoutCommit,
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

impl HistoryOpDialogKind {
    pub fn base_title(self, no_commit: bool) -> &'static str {
        match self {
            Self::Reset => "重置到所选提交",
            Self::CheckoutCommit => "检出历史提交",
            Self::Merge => "合并到当前分支",
            Self::Rebase => "将当前分支变基到此处",
            Self::CherryPick => {
                if no_commit {
                    "应用变更（不提交）"
                } else {
                    "拣选提交（Cherry-pick）"
                }
            }
            Self::Revert => {
                if no_commit {
                    "应用反向变更（不提交）"
                } else {
                    "还原此提交（Revert）"
                }
            }
        }
    }
}

struct HistoryOpModalView {
    app: Entity<GitNestApp>,
    runtime: Arc<gitnest_runtime::WorkspaceRuntime>,
    kind: HistoryOpDialogKind,
    target: RepositoryTarget,
    commit_hash: String,
    subject: String,
    ref_name: Option<String>,
    parent_hashes: Vec<String>,
    loading: bool,
    submitting: bool,
    inspected: Option<WorkflowInspectContext>,
    error: Option<String>,
    reset_mode: ResetMode,
    discard_confirmed: bool,
    merge_mode: MergeMode,
    no_commit: bool,
    record_origin: bool,
    preserve_merges: bool,
    mainline: Option<u32>,
    _task: Option<Task<()>>,
}

impl HistoryOpModalView {
    #[allow(clippy::too_many_arguments)]
    fn new(
        app: Entity<GitNestApp>,
        runtime: Arc<gitnest_runtime::WorkspaceRuntime>,
        kind: HistoryOpDialogKind,
        target: RepositoryTarget,
        commit_hash: String,
        subject: String,
        ref_name: Option<String>,
        parent_hashes: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            app,
            runtime,
            kind,
            target,
            commit_hash,
            subject,
            ref_name,
            parent_hashes,
            loading: true,
            submitting: false,
            inspected: None,
            error: None,
            reset_mode: ResetMode::Soft,
            discard_confirmed: false,
            merge_mode: MergeMode::FastForward,
            no_commit: false,
            record_origin: false,
            preserve_merges: false,
            mainline: None,
            _task: None,
        };
        view.reload_inspect(window, cx);
        view
    }

    fn reload_inspect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        let rt = Arc::clone(&self.runtime);
        let t = self.target.clone();
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.inspect_workflow_context(&t).await })
                })
                .await;
            let _ = this.update_in(cx, |v, _, cx| {
                v.loading = false;
                match res {
                    Ok(ctx) => v.inspected = Some(ctx),
                    Err(e) => v.error = Some(e.to_string()),
                }
                cx.notify();
            });
        }));
    }

    fn needs_mainline(&self) -> bool {
        matches!(
            self.kind,
            HistoryOpDialogKind::CherryPick | HistoryOpDialogKind::Revert
        ) && self.parent_hashes.len() > 1
    }

    fn is_hard_reset(&self) -> bool {
        self.kind == HistoryOpDialogKind::Reset && self.reset_mode == ResetMode::Hard
    }

    fn confirm_label(&self) -> String {
        if self.loading {
            return "正在读取…".into();
        }
        if self.submitting {
            return "正在执行…".into();
        }
        let branch = self
            .inspected
            .as_ref()
            .and_then(|c| c.branch.as_deref())
            .unwrap_or("当前分支");
        match self.kind {
            HistoryOpDialogKind::Reset => {
                if self.reset_mode == ResetMode::Hard {
                    format!("丢弃修改并重置 {branch}")
                } else {
                    format!("将 {branch} 重置到此提交")
                }
            }
            HistoryOpDialogKind::CheckoutCommit => "检出此提交".into(),
            HistoryOpDialogKind::Merge => {
                if self.merge_mode == MergeMode::Squash || self.no_commit {
                    "准备合并结果".into()
                } else {
                    format!("合并到 {branch}")
                }
            }
            HistoryOpDialogKind::Rebase => format!("将 {branch} 变基到此处"),
            HistoryOpDialogKind::CherryPick => {
                if self.no_commit {
                    "仅应用变更".into()
                } else {
                    format!("拣选到 {branch}（Cherry-pick）")
                }
            }
            HistoryOpDialogKind::Revert => {
                if self.no_commit {
                    "仅应用反向变更".into()
                } else {
                    "还原此提交（Revert）".into()
                }
            }
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading || self.submitting {
            return;
        }
        if (self.needs_mainline() && self.mainline.is_none())
            || (self.is_hard_reset() && !self.discard_confirmed)
        {
            return;
        }
        let Some(ref ctx_snap) = self.inspected else {
            return;
        };
        let exp_head = ctx_snap.head.clone();
        let exp_branch = ctx_snap.branch.clone();
        let ref_or_hash = self
            .ref_name
            .clone()
            .unwrap_or_else(|| self.commit_hash.clone());
        let cmd = match self.kind {
            HistoryOpDialogKind::Reset => GitNestCommand::ResetBranch {
                target: self.target.clone(),
                commit_hash: self.commit_hash.clone(),
                mode: self.reset_mode,
                confirm_discard: self.is_hard_reset(),
                expected_branch: exp_branch,
                expected_head: exp_head,
            },
            HistoryOpDialogKind::CheckoutCommit => GitNestCommand::CheckoutDetached {
                target: self.target.clone(),
                commit_hash: self.commit_hash.clone(),
                expected_head: exp_head,
            },
            HistoryOpDialogKind::Merge => GitNestCommand::MergeRef {
                target: self.target.clone(),
                target_ref: ref_or_hash,
                mode: self.merge_mode,
                no_commit: self.merge_mode == MergeMode::Squash || self.no_commit,
                expected_branch: exp_branch,
                expected_head: exp_head,
            },
            HistoryOpDialogKind::Rebase => GitNestCommand::RebaseOnto {
                target: self.target.clone(),
                target_ref: ref_or_hash,
                rebase_merges: self.preserve_merges,
                expected_branch: exp_branch,
                expected_head: exp_head,
            },
            HistoryOpDialogKind::CherryPick => GitNestCommand::CherryPickCommit {
                target: self.target.clone(),
                commit_hash: self.commit_hash.clone(),
                no_commit: self.no_commit,
                record_origin: !self.no_commit && self.record_origin,
                mainline: self.mainline,
                expected_branch: exp_branch,
                expected_head: exp_head,
            },
            HistoryOpDialogKind::Revert => GitNestCommand::RevertCommit {
                target: self.target.clone(),
                commit_hash: self.commit_hash.clone(),
                no_commit: self.no_commit,
                mainline: self.mainline,
                expected_branch: exp_branch,
                expected_head: exp_head,
            },
        };

        self.submitting = true;
        self.error = None;
        cx.notify();
        let rt = Arc::clone(&self.runtime);
        let app_ent = self.app.clone();
        let t = self.target.clone();
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.execute_history_command(cmd).await })
                })
                .await;
            let _ = this.update_in(cx, |v, window, cx| {
                v.submitting = false;
                match res {
                    Ok(summary) => {
                        window.close_dialog(cx);
                        app_ent.update(cx, |app, cx| {
                            app.sync_from_runtime(cx);
                            app.load_branches_and_stashes_async(t.clone(), window, cx);
                            app.reload_commit_history(t, window, cx);
                            push_app_toast(
                                window,
                                cx,
                                "历史记录操作",
                                summary,
                                AppToastTone::Success,
                            );
                        });
                    }
                    Err(e) => {
                        app_ent.update(cx, |app, cx| {
                            app.sync_from_runtime(cx);
                        });
                        v.error = Some(e.to_string());
                        cx.notify();
                    }
                }
            });
        }));
    }
}

impl Render for HistoryOpModalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let body_max_h = dialog_body_max_h(window, false);
        let kind = self.kind;
        let busy = self.loading || self.submitting;
        let branch_label = if self.loading {
            "正在读取…".to_string()
        } else {
            self.inspected
                .as_ref()
                .and_then(|c| c.branch.clone())
                .unwrap_or_else(|| "分离 HEAD".into())
        };
        let is_replay = matches!(
            kind,
            HistoryOpDialogKind::CherryPick | HistoryOpDialogKind::Revert
        );
        let hard_reset = self.is_hard_reset();
        let needs_ml = self.needs_mainline();
        let can_submit = !busy
            && self.inspected.as_ref().is_some_and(|c| c.head.is_some())
            && (!needs_ml || self.mainline.is_some())
            && (!hard_reset || self.discard_confirmed);

        div()
            .id("history-operation-dialog-body")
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
                    .child(div().text_color(p.muted).child(if kind == HistoryOpDialogKind::Rebase {
                        "新的基点"
                    } else {
                        "所选提交"
                    }))
                    .child(render_revision_card(
                        &self.commit_hash,
                        &self.subject,
                        self.ref_name.as_deref(),
                        p,
                    ))
                    .child(
                        div()
                            .pt_1()
                            .text_color(p.muted)
                            .child(if kind == HistoryOpDialogKind::Merge || is_replay {
                                "目标分支（当前）"
                            } else {
                                "当前分支"
                            }),
                    )
                    .child(div().font_semibold().text_color(p.text).child(branch_label.clone())),
            )
            .child(self.render_kind_options(&branch_label, busy, p, cx))
            .when_some(
                self.inspected.as_ref().filter(|_| {
                    matches!(kind, HistoryOpDialogKind::Reset | HistoryOpDialogKind::Rebase)
                }),
                |el, snap| el.child(render_rewrite_notice(snap, p)),
            )
            .when(hard_reset, |el| {
                let paths = self
                    .inspected
                    .as_ref()
                    .map(|c| c.changed_paths.clone())
                    .unwrap_or_default();
                el.child(
                    div()
                        .p_2p5()
                        .rounded(px(8.))
                        .bg(p.red_soft)
                        .border_1()
                        .border_color(p.red.opacity(0.35))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .text_color(p.red)
                        .child("Hard Reset 会丢弃已跟踪文件的暂存和未暂存修改；阻挡目标文件的未跟踪文件或目录也可能被删除。")
                        .when(!paths.is_empty(), |pel| {
                            pel.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .text_color(p.text_soft)
                                    .child(format!("当前有 {} 个变更路径：", paths.len()))
                                    .child(
                                        div()
                                            .id("history-operation-paths")
                                            .max_h(px(DIALOG_NOTES_MAX_H))
                                            .overflow_y_scrollbar()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .children(paths.into_iter().map(|fp| {
                                                div().font_family("Cascadia Code").child(fp)
                                            })),
                                    ),
                            )
                        })
                        .child(
                            Checkbox::new("history-reset-discard")
                                .checked(self.discard_confirmed)
                                .disabled(busy)
                                .label("我确认丢弃未提交的修改")
                                .on_change(cx.listener(|this, v: &bool, _, cx| {
                                    this.discard_confirmed = *v;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .when_some(self.error.clone(), |el, err| {
                el.child(
                    div()
                        .p_2()
                        .rounded(px(8.))
                        .bg(p.red_soft)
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
                        flat_bordered_button("hop-cancel", CONTROL_H_REGULAR, true, 1200.0, cx)
                            .label("取消")
                            .gn_disabled(busy)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(if hard_reset {
                        danger_btn("hop-ok", CONTROL_H_REGULAR, cx)
                            .label(self.confirm_label())
                            .gn_disabled(!can_submit)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit(window, cx);
                            }))
                            .into_any_element()
                    } else {
                        primary_btn("hop-ok", CONTROL_H_REGULAR, cx)
                            .label(self.confirm_label())
                            .gn_disabled(!can_submit)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit(window, cx);
                            }))
                            .into_any_element()
                    }),
            )
    }
}

impl HistoryOpModalView {
    fn render_kind_options(
        &self,
        branch_label: &str,
        busy: bool,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match self.kind {
            HistoryOpDialogKind::Reset => {
                let cur = self.reset_mode;
                let modes = [
                    (ResetMode::Soft, "Soft：仅移动 HEAD，保留暂存区和工作区"),
                    (ResetMode::Mixed, "Mixed：保留文件修改，取消暂存"),
                    (ResetMode::Hard, "Hard：覆盖暂存区和工作区，丢弃未提交修改"),
                ];
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().text_color(p.muted).child("重置方式"))
                    .children(modes.into_iter().enumerate().map(|(ix, (m, lbl))| {
                        let active = cur == m;
                        let danger = m == ResetMode::Hard;
                        div()
                            .id(("rst-mode", ix))
                            .test_support()
                            .px_3()
                            .py_2()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(if active && danger {
                                p.red
                            } else if active {
                                p.accent
                            } else {
                                p.border_soft
                            })
                            .bg(if active && danger {
                                p.red_soft
                            } else if active {
                                p.accent_soft
                            } else {
                                p.surface_2
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !busy {
                                    this.reset_mode = m;
                                    this.discard_confirmed = false;
                                    cx.notify();
                                }
                            }))
                            .child(
                                div()
                                    .font_medium()
                                    .text_color(if danger { p.red } else { p.text })
                                    .child(lbl),
                            )
                    }))
                    .into_any_element()
            }
            HistoryOpDialogKind::CheckoutCommit => div()
                .text_color(p.text_soft)
                .child("进入分离 HEAD，现有分支保持在原位置；如需继续开发，可从所选提交创建分支。")
                .into_any_element(),
            HistoryOpDialogKind::Merge => {
                let cur = self.merge_mode;
                let nc = self.no_commit || cur == MergeMode::Squash;
                let modes = [
                    (MergeMode::FastForward, "允许快进合并"),
                    (MergeMode::NoFf, "禁用快进，创建合并提交"),
                    (MergeMode::Squash, "Squash：合并变更后手动提交"),
                ];
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_color(p.text_soft)
                            .child(format!("将所选提交合并到 {branch_label}，更新当前分支。")),
                    )
                    .child(div().text_color(p.muted).child("合并方式"))
                    .children(modes.into_iter().enumerate().map(|(ix, (m, lbl))| {
                        let active = cur == m;
                        div()
                            .id(("merge-mode", ix))
                            .test_support()
                            .px_3()
                            .py_1p5()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(if active { p.accent } else { p.border_soft })
                            .bg(if active { p.accent_soft } else { p.surface_2 })
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !busy {
                                    this.merge_mode = m;
                                    if m == MergeMode::Squash {
                                        this.no_commit = true;
                                    }
                                    cx.notify();
                                }
                            }))
                            .child(div().text_color(p.text).child(lbl))
                    }))
                    .child(
                        Checkbox::new("merge-no-commit")
                            .checked(nc)
                            .disabled(busy || cur == MergeMode::Squash)
                            .label("仅准备合并结果，不自动提交")
                            .on_change(cx.listener(|this, v: &bool, _, cx| {
                                this.no_commit = *v;
                                cx.notify();
                            })),
                    )
                    .when(nc && cur != MergeMode::Squash, |el| {
                        el.child(
                            div()
                                .text_color(p.muted)
                                .child("将同时禁用快进，确保结果停留在待确认状态。"),
                        )
                    })
                    .into_any_element()
            }
            HistoryOpDialogKind::Rebase => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_color(p.text_soft).child(format!(
                    "将 {branch_label} 的提交重放到上方基点之后，更新当前分支。"
                )))
                .child(
                    Checkbox::new("rebase-preserve-merges")
                        .checked(self.preserve_merges)
                        .disabled(busy)
                        .label("重建并保留合并结构")
                        .on_change(cx.listener(|this, v: &bool, _, cx| {
                            this.preserve_merges = *v;
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .text_color(p.muted)
                        .child("出现冲突时可继续、跳过或中止。"),
                )
                .into_any_element(),
            HistoryOpDialogKind::CherryPick | HistoryOpDialogKind::Revert => {
                let is_cp = self.kind == HistoryOpDialogKind::CherryPick;
                let nc = self.no_commit;
                let rec = self.record_origin;
                let ml = self.mainline;
                let needs_ml = self.needs_mainline();
                let desc = if is_cp {
                    if nc {
                        "将所选提交的变更应用到暂存区，检查后手动提交。"
                    } else {
                        "将所选提交的变更复制到当前分支，创建一条新提交。"
                    }
                } else if nc {
                    "将抵消所选提交的反向变更放入暂存区，检查后手动提交；原提交保留。"
                } else {
                    "创建一条反向提交来抵消所选提交的变更，原提交保留在历史中。"
                };
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_color(p.text_soft).child(desc))
                    .when(needs_ml, |el| {
                        el.child(
                            div()
                                .text_color(p.muted)
                                .child("主线父提交（请选择主线父提交）"),
                        )
                        .children(
                            self.parent_hashes.iter().enumerate().map(|(ix, ph)| {
                                let m_num = (ix + 1) as u32;
                                let active = ml == Some(m_num);
                                let short: String = ph.chars().take(12).collect();
                                div()
                                    .id(("replay-mainline", ix + 1))
                                    .test_support()
                                    .px_3()
                                    .py_1p5()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(if active { p.accent } else { p.border_soft })
                                    .bg(if active { p.accent_soft } else { p.surface_2 })
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if !busy {
                                            this.mainline = Some(m_num);
                                            cx.notify();
                                        }
                                    }))
                                    .child(format!("第 {m_num} 个父提交 · {short}"))
                            }),
                        )
                    })
                    .child(
                        Checkbox::new("history-no-commit")
                            .checked(nc)
                            .disabled(busy)
                            .label("只应用变更，不自动提交")
                            .on_change(cx.listener(|this, v: &bool, _, cx| {
                                this.no_commit = *v;
                                if *v {
                                    this.record_origin = false;
                                }
                                cx.notify();
                            })),
                    )
                    .when(is_cp, |el| {
                        el.child(
                            Checkbox::new("history-record-origin")
                                .checked(rec)
                                .disabled(busy || nc)
                                .label("在提交说明中记录原始提交 ID")
                                .on_change(cx.listener(|this, v: &bool, _, cx| {
                                    this.record_origin = *v;
                                    cx.notify();
                                })),
                        )
                    })
                    .into_any_element()
            }
        }
    }
}

struct WorkflowDraftModalView {
    app: Entity<GitNestApp>,
    runtime: Arc<gitnest_runtime::WorkspaceRuntime>,
    target: RepositoryTarget,
    is_amend: bool,
    expected_head: Option<String>,
    msg_area: Entity<TextareaState>,
    unstage_on_undo: bool,
    loading: bool,
    submitting: bool,
    inspected: Option<WorkflowInspectContext>,
    error: Option<String>,
    _task: Option<Task<()>>,
}

impl WorkflowDraftModalView {
    fn new(
        app: Entity<GitNestApp>,
        runtime: Arc<gitnest_runtime::WorkspaceRuntime>,
        target: RepositoryTarget,
        is_amend: bool,
        expected_head: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let msg_area = cx.new(|cx| TextareaState::new(window, cx).rows(6));
        let mut view = Self {
            app,
            runtime,
            target,
            is_amend,
            expected_head,
            msg_area,
            unstage_on_undo: false,
            loading: true,
            submitting: false,
            inspected: None,
            error: None,
            _task: None,
        };
        view.reload_inspect(window, cx);
        view
    }

    fn reload_inspect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rt = Arc::clone(&self.runtime);
        let t = self.target.clone();
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.inspect_workflow_context(&t).await })
                })
                .await;
            let _ = this.update_in(cx, |v, window, cx| {
                v.loading = false;
                match res {
                    Ok(snap) => {
                        if v.is_amend {
                            let pre = snap.head_message.clone();
                            v.msg_area.update(cx, |s, cx| s.set_value(pre, window, cx));
                        }
                        v.inspected = Some(snap);
                    }
                    Err(e) => v.error = Some(e.to_string()),
                }
                cx.notify();
            });
        }));
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading || self.submitting {
            return;
        }
        let Some(ref snap) = self.inspected else {
            return;
        };
        let exp_head = self.expected_head.clone().or_else(|| snap.head.clone());
        let cmd = if self.is_amend {
            let msg = self.msg_area.read(cx).value().trim().to_string();
            if msg.is_empty() {
                return;
            }
            GitNestCommand::AmendLastCommit {
                target: self.target.clone(),
                new_message: msg,
                expected_head: exp_head,
            }
        } else {
            GitNestCommand::SoftUndoLastCommit {
                target: self.target.clone(),
                unstage: self.unstage_on_undo,
                expected_head: exp_head,
            }
        };

        self.submitting = true;
        self.error = None;
        cx.notify();
        let rt = Arc::clone(&self.runtime);
        let app_ent = self.app.clone();
        let t = self.target.clone();
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.execute_history_command(cmd).await })
                })
                .await;
            let _ = this.update_in(cx, |v, window, cx| {
                v.submitting = false;
                match res {
                    Ok(summary) => {
                        window.close_dialog(cx);
                        app_ent.update(cx, |app, cx| {
                            app.sync_from_runtime(cx);
                            app.load_branches_and_stashes_async(t.clone(), window, cx);
                            app.reload_commit_history(t, window, cx);
                            push_app_toast(
                                window,
                                cx,
                                "历史记录操作",
                                summary,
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
        }));
    }
}

impl Render for WorkflowDraftModalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let body_max_h = dialog_body_max_h(window, false);
        let busy = self.loading || self.submitting;
        let head_changed = !self.loading
            && self.expected_head.as_ref().is_some_and(|exp| {
                self.inspected.as_ref().and_then(|s| s.head.as_ref()) != Some(exp)
            });
        let msg_empty = self.is_amend && self.msg_area.read(cx).value().trim().is_empty();
        let root_blocked =
            !self.is_amend && self.inspected.as_ref().is_some_and(|s| s.parent_count == 0);
        let can_submit = !busy
            && self.inspected.as_ref().is_some_and(|s| s.head.is_some())
            && !head_changed
            && !msg_empty
            && !root_blocked;
        let btn_label = if self.loading {
            "正在读取…"
        } else if self.submitting {
            "正在执行…"
        } else if self.is_amend {
            "修改最近一次提交"
        } else {
            "撤销最近提交并保留修改"
        };

        div()
            .id("workflow-draft-dialog-body")
            .test_support()
            .max_h(px(body_max_h))
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_3()
            .text_xs()
            .when_some(self.inspected.as_ref(), |el, snap| {
                let head_str = snap.head.as_deref().unwrap_or("");
                let subj = snap.head_message.lines().next().unwrap_or("");
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_color(p.muted).child("当前分支"))
                        .child(
                            div()
                                .font_semibold()
                                .text_color(p.text)
                                .child(snap.branch.clone().unwrap_or_else(|| "分离 HEAD".into())),
                        )
                        .when(!head_str.is_empty(), |cel| {
                            cel.child(render_revision_card(head_str, subj, None, p))
                        }),
                )
            })
            .child(if self.is_amend {
                let has_staged = self
                    .inspected
                    .as_ref()
                    .is_some_and(|s| s.has_staged_changes);
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_color(p.text).child("提交信息"))
                    .child(Textarea::new(&self.msg_area).h(px(136.)).small())
                    .child(
                        div()
                            .text_color(p.text_soft)
                            .child("使用上述信息和当前暂存内容替换最近一次提交。未暂存的改动保持不变。"),
                    )
                    .child(div().text_color(p.muted).child(if has_staged {
                        "当前有暂存内容，会一并追加到提交。"
                    } else {
                        "当前没有暂存内容，仅修改提交信息。"
                    }))
                    .into_any_element()
            } else {
                let is_merge_head = self
                    .inspected
                    .as_ref()
                    .is_some_and(|s| s.parent_count > 1);
                let unstage = self.unstage_on_undo;
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_color(p.text_soft)
                            .child("将当前分支退回最近提交的父提交，文件改动保留在本地。"),
                    )
                    .child(div().text_color(p.muted).child(
                        "最近提交会从当前分支历史中移除；如需保留历史并抵消变更，请使用“还原此提交（Revert）”。",
                    ))
                    .when(is_merge_head, |mel| {
                        mel.child(
                            div()
                                .text_color(p.yellow)
                                .child("最近提交为合并提交，将退回第一父提交，并保留合并带来的文件修改。"),
                        )
                    })
                    .when(root_blocked, |rel| {
                        rel.child(
                            div()
                                .text_color(p.red)
                                .child("初始提交没有父提交，无法撤销。"),
                        )
                    })
                    .children(
                        [(false, "保留在暂存区"), (true, "保留为未暂存改动")]
                            .into_iter()
                            .enumerate()
                            .map(|(ix, (is_mixed, lbl))| {
                                let active = unstage == is_mixed;
                                div()
                                    .id(("undo-mode", ix))
                                    .test_support()
                                    .px_3()
                                    .py_2()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(if active { p.accent } else { p.border_soft })
                                    .bg(if active { p.accent_soft } else { p.surface_2 })
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if !busy {
                                            this.unstage_on_undo = is_mixed;
                                            cx.notify();
                                        }
                                    }))
                                    .child(div().font_medium().text_color(p.text).child(lbl))
                            }),
                    )
                    .into_any_element()
            })
            .when_some(self.inspected.as_ref(), |el, snap| {
                el.child(render_rewrite_notice(snap, p))
            })
            .when(head_changed, |el| {
                el.child(
                    div()
                        .text_color(p.red)
                        .child("最近提交已变化，请关闭对话框并刷新提交历史后重新选择。"),
                )
            })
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
                        flat_bordered_button("wfd-cancel", CONTROL_H_REGULAR, true, 1200.0, cx)
                            .label("取消")
                            .gn_disabled(busy)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        primary_btn("wfd-ok", CONTROL_H_REGULAR, cx)
                            .label(btn_label)
                            .gn_disabled(!can_submit)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit(window, cx);
                            })),
                    ),
            )
    }
}

struct CreateBranchFromCommitModalView {
    app: Entity<GitNestApp>,
    runtime: Arc<gitnest_runtime::WorkspaceRuntime>,
    target: RepositoryTarget,
    commit_hash: String,
    subject: String,
    branch_input: Entity<InputState>,
    checkout: bool,
    submitting: bool,
    error: Option<String>,
}

impl CreateBranchFromCommitModalView {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        let branch = self.branch_input.read(cx).value().trim().to_string();
        if branch.is_empty() {
            return;
        }
        self.submitting = true;
        self.error = None;
        cx.notify();
        let rt = Arc::clone(&self.runtime);
        let app_ent = self.app.clone();
        let t = self.target.clone();
        let cmd = GitNestCommand::CreateBranch {
            target: t.clone(),
            branch,
            start_point: Some(self.commit_hash.clone()),
            checkout: self.checkout,
        };
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.execute_history_command(cmd).await })
                })
                .await;
            let _ = this.update_in(cx, |v, window, cx| {
                v.submitting = false;
                match res {
                    Ok(summary) => {
                        window.close_dialog(cx);
                        app_ent.update(cx, |app, cx| {
                            app.sync_from_runtime(cx);
                            app.load_branches_and_stashes_async(t.clone(), window, cx);
                            app.reload_commit_history(t, window, cx);
                            push_app_toast(
                                window,
                                cx,
                                "历史记录操作",
                                summary,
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

impl Render for CreateBranchFromCommitModalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let busy = self.submitting;
        let short: String = self.commit_hash.chars().take(12).collect();
        let empty = self.branch_input.read(cx).value().trim().is_empty();
        let hint = if self.checkout {
            "新分支以该提交为起点，并立即切换；工作区有未提交修改时请先提交或储藏。"
        } else {
            "新分支以该提交为起点，当前工作区保持在原分支。"
        };
        let btn_lbl = if busy {
            "正在创建…"
        } else if self.checkout {
            "创建并切换分支"
        } else {
            "创建分支"
        };

        div()
            .id("create-branch-from-commit-dialog-body")
            .test_support()
            .flex()
            .flex_col()
            .gap_3()
            .text_xs()
            .child(
                div()
                    .text_color(p.text)
                    .font_medium()
                    .child(self.subject.clone()),
            )
            .child(
                div()
                    .font_family("Cascadia Code")
                    .text_color(p.muted)
                    .child(short),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_color(p.text_soft).child("分支名称"))
                    .child(gn_input_regular_p(&self.branch_input, p)),
            )
            .child(
                Checkbox::new("commit-new-branch-checkout")
                    .checked(self.checkout)
                    .disabled(busy)
                    .label("创建后切换到此分支")
                    .on_change(cx.listener(|this, v: &bool, _, cx| {
                        this.checkout = *v;
                        cx.notify();
                    })),
            )
            .child(div().text_color(p.muted).child(hint))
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
                        flat_bordered_button("cbfc-cancel", CONTROL_H_REGULAR, true, 1200.0, cx)
                            .label("取消")
                            .gn_disabled(busy)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        primary_btn("cbfc-ok", CONTROL_H_REGULAR, cx)
                            .label(btn_lbl)
                            .gn_disabled(busy || empty)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit(window, cx);
                            })),
                    ),
            )
    }
}

struct RenameHistoryBranchModalView {
    app: Entity<GitNestApp>,
    runtime: Arc<gitnest_runtime::WorkspaceRuntime>,
    target: RepositoryTarget,
    old_branch: String,
    name_input: Entity<InputState>,
    submitting: bool,
    error: Option<String>,
}

impl RenameHistoryBranchModalView {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        let next = self.name_input.read(cx).value().trim().to_string();
        if next.is_empty() || next == self.old_branch {
            return;
        }
        self.submitting = true;
        self.error = None;
        cx.notify();
        let rt = Arc::clone(&self.runtime);
        let app_ent = self.app.clone();
        let t = self.target.clone();
        let cmd = GitNestCommand::RenameBranch {
            target: t.clone(),
            old_name: self.old_branch.clone(),
            new_name: next,
        };
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.execute_history_command(cmd).await })
                })
                .await;
            let _ = this.update_in(cx, |v, window, cx| {
                v.submitting = false;
                match res {
                    Ok(summary) => {
                        window.close_dialog(cx);
                        app_ent.update(cx, |app, cx| {
                            app.sync_from_runtime(cx);
                            app.load_branches_and_stashes_async(t.clone(), window, cx);
                            app.reload_commit_history(t, window, cx);
                            push_app_toast(
                                window,
                                cx,
                                "历史记录操作",
                                summary,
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

impl Render for RenameHistoryBranchModalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let busy = self.submitting;
        let cur_val = self.name_input.read(cx).value().trim().to_string();
        let invalid = cur_val.is_empty() || cur_val == self.old_branch;

        div()
            .id("rename-history-branch-dialog-body")
            .test_support()
            .flex()
            .flex_col()
            .gap_3()
            .text_xs()
            .child(
                div()
                    .text_color(p.text_soft)
                    .child(format!("当前名称：{}", self.old_branch)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_color(p.text).child("新分支名称"))
                    .child(gn_input_regular_p(&self.name_input, p)),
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
                        flat_bordered_button("rhb-cancel", CONTROL_H_REGULAR, true, 1200.0, cx)
                            .label("取消")
                            .gn_disabled(busy)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        primary_btn("rhb-ok", CONTROL_H_REGULAR, cx)
                            .label(if busy {
                                "正在重命名…"
                            } else {
                                "重命名分支"
                            })
                            .gn_disabled(busy || invalid)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit(window, cx);
                            })),
                    ),
            )
    }
}

impl GitNestApp {
    pub fn open_history_operation_dialog(
        &mut self,
        kind: HistoryOpDialogKind,
        target: RepositoryTarget,
        commit_hash: String,
        is_merge: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = self
            .history_rows
            .iter()
            .find(|r| r.commit.hash == commit_hash);
        let subject = found.map(|r| r.commit.subject.clone()).unwrap_or_default();
        let mut parents = found
            .map(|r| r.commit.parent_hashes.clone())
            .unwrap_or_default();
        if is_merge && parents.len() < 2 {
            parents = vec!["parent-1".into(), "parent-2".into()];
        }
        self.open_history_operation_dialog_full(
            kind,
            target,
            commit_hash,
            subject,
            None,
            parents,
            window,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_history_operation_dialog_full(
        &mut self,
        kind: HistoryOpDialogKind,
        target: RepositoryTarget,
        commit_hash: String,
        subject: String,
        ref_name: Option<String>,
        parent_hashes: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app_ent = cx.entity().clone();
        let rt = Arc::clone(&self.runtime);
        let panel = cx.new(|cx| {
            HistoryOpModalView::new(
                app_ent,
                rt,
                kind,
                target,
                commit_hash,
                subject,
                ref_name,
                parent_hashes,
                window,
                cx,
            )
        });
        window.open_dialog(cx, move |dialog, _, cx| {
            let p_ref = panel.read(cx);
            let busy = p_ref.loading || p_ref.submitting;
            let title = kind.base_title(p_ref.no_commit);
            configure_busy_dialog(dialog, DIALOG_W_TARGET, busy)
                .title(title)
                .centered()
                .child(panel.clone())
        });
    }

    pub fn open_history_amend_dialog(
        &mut self,
        target: RepositoryTarget,
        expected_head: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app_ent = cx.entity().clone();
        let rt = Arc::clone(&self.runtime);
        let panel = cx.new(|cx| {
            WorkflowDraftModalView::new(app_ent, rt, target, true, expected_head, window, cx)
        });
        window.open_dialog(cx, move |dialog, _, cx| {
            let p_ref = panel.read(cx);
            let busy = p_ref.loading || p_ref.submitting;
            configure_busy_dialog(dialog, DIALOG_W_TARGET, busy)
                .title("修改最近一次提交（Amend）")
                .centered()
                .child(panel.clone())
        });
    }

    pub fn open_history_undo_commit_dialog(
        &mut self,
        target: RepositoryTarget,
        expected_head: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app_ent = cx.entity().clone();
        let rt = Arc::clone(&self.runtime);
        let panel = cx.new(|cx| {
            WorkflowDraftModalView::new(app_ent, rt, target, false, expected_head, window, cx)
        });
        window.open_dialog(cx, move |dialog, _, cx| {
            let p_ref = panel.read(cx);
            let busy = p_ref.loading || p_ref.submitting;
            configure_busy_dialog(dialog, DIALOG_W_TARGET, busy)
                .title("撤销最近提交（保留修改）")
                .centered()
                .child(panel.clone())
        });
    }

    pub fn open_create_branch_from_commit_dialog(
        &mut self,
        target: RepositoryTarget,
        commit_hash: String,
        subject: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app_ent = cx.entity().clone();
        let rt = Arc::clone(&self.runtime);
        let branch_input = cx.new(|cx| InputState::new(window, cx));
        let panel = cx.new(|_| CreateBranchFromCommitModalView {
            app: app_ent,
            runtime: rt,
            target,
            commit_hash,
            subject,
            branch_input,
            checkout: false,
            submitting: false,
            error: None,
        });
        window.open_dialog(cx, move |dialog, _, cx| {
            let busy = panel.read(cx).submitting;
            configure_busy_dialog(dialog, DIALOG_W_TARGET, busy)
                .title("从所选提交创建分支")
                .centered()
                .child(panel.clone())
        });
    }

    pub fn open_rename_history_branch_dialog(
        &mut self,
        target: RepositoryTarget,
        old_branch: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app_ent = cx.entity().clone();
        let rt = Arc::clone(&self.runtime);
        let init = old_branch.clone();
        let name_input = cx.new(|cx| InputState::new(window, cx).default_value(init));
        let panel = cx.new(|_| RenameHistoryBranchModalView {
            app: app_ent,
            runtime: rt,
            target,
            old_branch,
            name_input,
            submitting: false,
            error: None,
        });
        window.open_dialog(cx, move |dialog, _, cx| {
            let busy = panel.read(cx).submitting;
            configure_busy_dialog(dialog, DIALOG_W_TARGET, busy)
                .title("重命名分支")
                .centered()
                .child(panel.clone())
        });
    }

    pub fn open_history_tag_action_dialog(
        &mut self,
        target: RepositoryTarget,
        tag_name: String,
        is_delete: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app_ent = cx.entity().clone();
        let title = if is_delete {
            "删除本地标签"
        } else {
            "推送标签"
        };
        let desc = if is_delete {
            format!("确定从当前仓库删除本地标签 {tag_name}？远端同名标签不会被删除。")
        } else {
            format!("将本地标签 {tag_name} 推送到默认远端 origin。")
        };
        let confirm_lbl = if is_delete {
            "删除本地标签"
        } else {
            "推送标签"
        };
        window.open_dialog(cx, move |dialog, _, cx| {
            let ent = app_ent.clone();
            let t = target.clone();
            let tn = tag_name.clone();
            let btn = if is_delete {
                danger_btn("hist-tag-act-ok", CONTROL_H_REGULAR, cx)
                    .label(confirm_lbl)
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        ent.update(cx, |app, cx| {
                            app.request_command_with_preflight(
                                GitNestCommand::DeleteTag {
                                    target: t.clone(),
                                    tag_name: tn.clone(),
                                },
                                window,
                                cx,
                            );
                        });
                    })
                    .into_any_element()
            } else {
                primary_btn("hist-tag-act-ok", CONTROL_H_REGULAR, cx)
                    .label(confirm_lbl)
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        ent.update(cx, |app, cx| {
                            app.request_command_with_preflight(
                                GitNestCommand::PushTag {
                                    target: t.clone(),
                                    tag_name: tn.clone(),
                                    remote: "origin".into(),
                                },
                                window,
                                cx,
                            );
                        });
                    })
                    .into_any_element()
            };
            configure_container_dialog(dialog, DIALOG_W_TARGET)
                .title(title)
                .centered()
                .child(div().text_xs().child(desc.clone()))
                .footer(
                    DialogFooter::new()
                        .child(
                            flat_bordered_button(
                                "hist-tag-act-cancel",
                                CONTROL_H_REGULAR,
                                true,
                                1200.0,
                                cx,
                            )
                            .label("取消")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(btn),
                )
        });
    }

    pub fn open_create_tag_dialog(
        &mut self,
        target: RepositoryTarget,
        start_point: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name_in = cx.new(|cx| InputState::new(window, cx).placeholder("例如 v1.2.0"));
        let msg_in = cx.new(|cx| InputState::new(window, cx).placeholder("可选附注说明 (-a -m)"));
        let push_flag = Rc::new(Cell::new(false));
        let app_ent = cx.entity().clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let ni = name_in.clone();
            let mi = msg_in.clone();
            let pf = Rc::clone(&push_flag);
            let pf_ok = Rc::clone(&push_flag);
            let ent = app_ent.clone();
            let t = target.clone();
            let sp = start_point.clone();
            configure_container_dialog(dialog, DIALOG_W_TARGET)
                .title("创建标签")
                .centered()
                .child(
                    div()
                        .id("create-tag-dialog-body")
                        .test_support()
                        .flex()
                        .flex_col()
                        .gap_2p5()
                        .text_xs()
                        .child("标签名称")
                        .child(gn_input_regular(&ni, cx))
                        .child("附注说明（可选）")
                        .child(gn_input_regular(&mi, cx))
                        .child(
                            Checkbox::new("tag-push-origin")
                                .checked(pf.get())
                                .label("创建后推送到远程")
                                .on_change(move |v: &bool, _, _| pf.set(*v)),
                        ),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            flat_bordered_button("tag-cancel", CONTROL_H_REGULAR, true, 1200.0, cx)
                                .label("取消")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            primary_btn("tag-ok", CONTROL_H_REGULAR, cx)
                                .label("创建标签")
                                .on_click(move |_, window, cx| {
                                    let tag_name = ni.read(cx).value().trim().to_string();
                                    let msg = mi.read(cx).value().trim().to_string();
                                    if tag_name.is_empty() {
                                        return;
                                    }
                                    let push_remote = pf_ok.get().then(|| "origin".to_string());
                                    window.close_dialog(cx);
                                    ent.update(cx, |app, cx| {
                                        app.request_command_with_preflight(
                                            GitNestCommand::CreateTag {
                                                target: t.clone(),
                                                tag_name,
                                                start_point: sp.clone(),
                                                message: (!msg.is_empty()).then_some(msg),
                                                push_remote,
                                            },
                                            window,
                                            cx,
                                        );
                                    });
                                }),
                        ),
                )
        });
    }

    pub fn open_workflow_step_confirm_dialog(
        &mut self,
        target: RepositoryTarget,
        action: WorkflowAction,
        op_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let destructive = matches!(action, WorkflowAction::Abort | WorkflowAction::Skip);
        let action_label = match action {
            WorkflowAction::Abort => format!("中止 {op_name}"),
            WorkflowAction::Skip => "跳过当前提交".to_string(),
            WorkflowAction::KeepEmpty => "保留空提交并继续".to_string(),
            WorkflowAction::Continue => format!("继续 {op_name}"),
        };
        let summary = match action {
            WorkflowAction::Abort => {
                format!("中止当前进行中的 {op_name} 操作并恢复操作前的分支与工作区状态。")
            }
            WorkflowAction::Skip => {
                format!("跳过当前正在重放的提交并继续推进 {op_name}。")
            }
            WorkflowAction::KeepEmpty => {
                format!("保留当前无文件变更的空提交记录并继续推进 {op_name}。")
            }
            WorkflowAction::Continue => format!("继续执行当前进行中的 {op_name} 操作。"),
        };
        let snap = self.runtime_snap.snapshots.get(&target.key());
        let branch_text = snap
            .and_then(|s| s.branch.clone())
            .unwrap_or_else(|| "分离 HEAD".to_string());
        let head_hash = snap
            .map(|s| s.head.clone())
            .filter(|h| !h.is_empty() && h != "(unborn)");
        let head_subj = head_hash
            .as_ref()
            .and_then(|hh| self.history_rows.iter().find(|r| &r.commit.hash == hh))
            .map(|r| r.commit.subject.clone())
            .unwrap_or_default();
        let app_ent = cx.entity().clone();

        window.open_dialog(cx, move |dialog, _, cx| {
            let p = GitNestPalette::from_cx(cx);
            let ent = app_ent.clone();
            let t = target.clone();
            let act = action;
            let lbl = action_label.clone();
            let sum = summary.clone();
            let br = format!("当前分支：{branch_text}");
            let hh_opt = head_hash.clone();
            let hs = head_subj.clone();

            let ok_btn = if destructive {
                danger_btn("wf-confirm-ok", CONTROL_H_REGULAR, cx)
                    .label(lbl.clone())
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        ent.update(cx, |app, cx| {
                            app.execute_workflow_command_direct(
                                t.clone(),
                                GitNestCommand::WorkflowStep {
                                    target: t.clone(),
                                    action: act,
                                    message: None,
                                },
                                window,
                                cx,
                            );
                        });
                    })
                    .into_any_element()
            } else {
                primary_btn("wf-confirm-ok", CONTROL_H_REGULAR, cx)
                    .label(lbl.clone())
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        ent.update(cx, |app, cx| {
                            app.execute_workflow_command_direct(
                                t.clone(),
                                GitNestCommand::WorkflowStep {
                                    target: t.clone(),
                                    action: act,
                                    message: None,
                                },
                                window,
                                cx,
                            );
                        });
                    })
                    .into_any_element()
            };

            configure_container_dialog(dialog, DIALOG_W_TARGET)
                .title(lbl)
                .centered()
                .child(
                    div()
                        .id("workflow-preflight-dialog-body")
                        .test_support()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .text_xs()
                        .text_color(p.text_soft)
                        .child(div().text_color(p.text).child(sum))
                        .child(br)
                        .when_some(hh_opt, |el, hh| {
                            let short: String = hh.chars().take(12).collect();
                            el.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .font_family("Cascadia Code")
                                            .text_color(p.text)
                                            .child(short),
                                    )
                                    .child(div().truncate().child(hs)),
                            )
                        }),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            flat_bordered_button(
                                "wf-confirm-cancel",
                                CONTROL_H_REGULAR,
                                true,
                                1200.0,
                                cx,
                            )
                            .label("取消")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(ok_btn),
                )
        });
    }
}
