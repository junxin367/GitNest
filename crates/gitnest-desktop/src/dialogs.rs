use crate::app::GitNestApp;
use crate::theme::GitNestPalette;
use crate::ui_primitives::{
    CONTROL_H_COMPACT, CONTROL_H_REGULAR, configure_container_dialog, configure_info_dialog,
    flat_bordered_button, style_rect_button,
};
use gitnest_core::{
    GitIgnoreScope, GitNestCommand, IgnoreTargetFile, RepositoryTarget, ResetMode, WorkflowAction,
};
use gitnest_runtime::ExternalToolLauncher;
use gpui_kit::component::{
    IconName, Sizable as _, StyledExt as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    dialog::DialogFooter,
    input::{Input, InputState, Textarea, TextareaState},
    notification::NotificationType,
    tag::Tag,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryOpDialogKind {
    Reset,
    CherryPick,
    Revert,
}

struct IgnoreDialogPanel {
    app: Entity<GitNestApp>,
    target: RepositoryTarget,
    relative_path: String,
    scope: GitIgnoreScope,
    target_file: IgnoreTargetFile,
}

impl Render for IgnoreDialogPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let preview = self.scope.build_pattern(&self.relative_path);
        let scope = self.scope;
        let tf = self.target_file;
        let app_ent = self.app.clone();
        let target = self.target.clone();
        let rel = self.relative_path.clone();

        div()
            .flex()
            .flex_col()
            .gap_3()
            .text_xs()
            .child(div().text_color(p.muted).child(format!("源文件：{}", self.relative_path)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().font_semibold().text_color(p.text).child("规则范围预设"))
                    .children(
                        [
                            (GitIgnoreScope::ExactFile, "仅精确忽略该文件"),
                            (GitIgnoreScope::ParentDirectory, "忽略所在整个目录"),
                            (GitIgnoreScope::Extension, "忽略同后缀全部文件"),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(ix, (sc, label))| {
                            let active = scope == sc;
                            let pat = sc.build_pattern(&self.relative_path);
                            div()
                                .id(("ign-scope", ix))
                                .px_3()
                                .py_2()
                                .rounded(px(6.))
                                .border_1()
                                .border_color(if active { p.accent } else { p.border_soft })
                                .bg(if active { p.accent_soft } else { p.surface_2 })
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_between()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.scope = sc;
                                    cx.notify();
                                }))
                                .child(div().text_color(p.text).child(label))
                                .child(div().text_color(p.accent).child(pat))
                        }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().font_semibold().text_color(p.text).child("写入目标"))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .children(
                                [IgnoreTargetFile::Gitignore, IgnoreTargetFile::LocalExclude]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(ix, f)| {
                                        let active = tf == f;
                                        if active {
                                            style_rect_button(
                                                Button::new(("ign-target", ix)).primary(),
                                                CONTROL_H_COMPACT,
                                                true,
                                                1200.0,
                                            )
                                        } else {
                                            flat_bordered_button(
                                                ("ign-target", ix),
                                                CONTROL_H_COMPACT,
                                                true,
                                                1200.0,
                                                cx,
                                            )
                                        }
                                        .label(f.label())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.target_file = f;
                                            cx.notify();
                                        }))
                                    }),
                            ),
                    ),
            )
            .child(
                div()
                    .p_2()
                    .rounded(px(6.))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border_soft)
                    .child(format!("将幂等追加规则：{preview}")),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .pt_1()
                    .child(
                        flat_bordered_button("ign-cancel", CONTROL_H_REGULAR, false, 1200.0, cx)
                            .label("取消")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        style_rect_button(
                            Button::new("ign-ok").primary(),
                            CONTROL_H_REGULAR,
                            false,
                            1200.0,
                        )
                        .label("确认写入规则")
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                app_ent.update(cx, |app, cx| {
                                    app.request_command_with_preflight(
                                        GitNestCommand::AppendGitignore {
                                            target: target.clone(),
                                            relative_path: rel.clone(),
                                            scope,
                                            target_file: tf,
                                        },
                                        window,
                                        cx,
                                    );
                                });
                            }),
                    ),
            )
    }
}

struct HistoryOpPanel {
    app: Entity<GitNestApp>,
    kind: HistoryOpDialogKind,
    target: RepositoryTarget,
    commit_hash: String,
    is_merge: bool,
    reset_mode: ResetMode,
    no_commit: bool,
    mainline: u32,
}

impl Render for HistoryOpPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let short: String = self.commit_hash.chars().take(7).collect();
        let kind = self.kind;
        let reset_mode = self.reset_mode;
        let no_commit = self.no_commit;
        let mainline = self.mainline;
        let app_ent = self.app.clone();
        let target = self.target.clone();
        let hash = self.commit_hash.clone();

        div()
            .flex()
            .flex_col()
            .gap_3()
            .text_xs()
            .child(div().text_color(p.muted).child(format!("目标提交：{short}")))
            .when(kind == HistoryOpDialogKind::Reset, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .children(
                            [ResetMode::Soft, ResetMode::Mixed, ResetMode::Hard]
                                .into_iter()
                                .enumerate()
                                .map(|(ix, m)| {
                                    let active = reset_mode == m;
                                    let danger = m == ResetMode::Hard;
                                    div()
                                        .id(("rst-mode", ix))
                                        .px_3()
                                        .py_2()
                                        .rounded(px(6.))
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
                                            this.reset_mode = m;
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .text_color(if danger { p.red } else { p.text })
                                                .font_medium()
                                                .child(m.label()),
                                        )
                                }),
                        ),
                )
                .when(reset_mode == ResetMode::Hard, |box_el| {
                    box_el.child(
                        div()
                            .p_2()
                            .rounded(px(6.))
                            .bg(p.red_soft)
                            .text_color(p.red)
                            .child("警告：Hard Reset 会彻底丢弃全部未提交修改且无法直接撤销！"),
                    )
                })
            })
            .when(kind != HistoryOpDialogKind::Reset, |el| {
                el.child(
                    Checkbox::new("hist-op-nocommit")
                        .checked(no_commit)
                        .label("仅应用到暂存区与工作区，不自动生成提交 (--no-commit)")
                        .on_change(cx.listener(|this, v: &bool, _, cx| {
                            this.no_commit = *v;
                            cx.notify();
                        })),
                )
                .when(kind == HistoryOpDialogKind::CherryPick && self.is_merge, |box_el| {
                    box_el.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().text_color(p.muted).child("Merge 提交主父编号 (-m)："))
                            .children([1u32, 2u32].into_iter().map(|m| {
                                let btn = if mainline == m {
                                    style_rect_button(
                                        Button::new(("cp-mainline", m as usize)).primary(),
                                        CONTROL_H_COMPACT,
                                        true,
                                        1200.0,
                                    )
                                } else {
                                    flat_bordered_button(
                                        ("cp-mainline", m as usize),
                                        CONTROL_H_COMPACT,
                                        true,
                                        1200.0,
                                        cx,
                                    )
                                };
                                btn.label(format!("父 {m}"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.mainline = m;
                                        cx.notify();
                                    }))
                            })),
                    )
                })
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .pt_1()
                    .child(
                        flat_bordered_button("hop-cancel", CONTROL_H_REGULAR, false, 1200.0, cx)
                            .label("取消")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        style_rect_button(
                            Button::new("hop-ok").when(
                                kind == HistoryOpDialogKind::Reset && reset_mode == ResetMode::Hard,
                                |b| b.danger(),
                            )
                            .when(
                                !(kind == HistoryOpDialogKind::Reset
                                    && reset_mode == ResetMode::Hard),
                                |b| b.primary(),
                            ),
                            CONTROL_H_REGULAR,
                            false,
                            1200.0,
                        )
                        .label(match kind {
                                HistoryOpDialogKind::Reset => "执行重置",
                                HistoryOpDialogKind::CherryPick => "执行 Cherry-pick",
                                HistoryOpDialogKind::Revert => "执行 Revert",
                            })
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                let is_merge = mainline > 0;
                                app_ent.update(cx, |app, cx| {
                                    let cmd = match kind {
                                        HistoryOpDialogKind::Reset => GitNestCommand::ResetBranch {
                                            target: target.clone(),
                                            commit_hash: hash.clone(),
                                            mode: reset_mode,
                                        },
                                        HistoryOpDialogKind::CherryPick => {
                                            GitNestCommand::CherryPickCommit {
                                                target: target.clone(),
                                                commit_hash: hash.clone(),
                                                no_commit,
                                                mainline: is_merge.then_some(mainline),
                                            }
                                        }
                                        HistoryOpDialogKind::Revert => GitNestCommand::RevertCommit {
                                            target: target.clone(),
                                            commit_hash: hash.clone(),
                                            no_commit,
                                        },
                                    };
                                    app.request_command_with_preflight(cmd, window, cx);
                                });
                            }),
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
        let app_ent = cx.entity().clone();
        let panel = cx.new(|_| IgnoreDialogPanel {
            app: app_ent,
            target,
            relative_path,
            scope: GitIgnoreScope::ExactFile,
            target_file: IgnoreTargetFile::Gitignore,
        });
        window.open_dialog(cx, move |dialog, _, _| {
            configure_container_dialog(dialog, 460.0)
                .title("添加到忽略列表")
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
        let msg_in = cx.new(|cx| InputState::new(window, cx).placeholder("可选：填写 Stash 说明..."));
        let inc_untracked = Rc::new(Cell::new(true));
        let app_ent = cx.entity().clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let mi = msg_in.clone();
            let iu = Rc::clone(&inc_untracked);
            let iu_ok = Rc::clone(&inc_untracked);
            let ent = app_ent.clone();
            let t = target.clone();
            configure_container_dialog(dialog, 440.0)
                .title("创建 Stash 储藏")
                .centered()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .text_xs()
                        .child("输入储藏备注（留空由 Git 自动生成）：")
                        .child(Input::new(&mi).h(px(CONTROL_H_REGULAR)))
                        .child(
                            Checkbox::new("stash-include-untracked")
                                .checked(iu.get())
                                .label("包含未跟踪的新文件 (-u / --include-untracked)")
                                .on_change(move |v: &bool, _, _| iu.set(*v)),
                        ),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            flat_bordered_button("stash-dlg-cancel", CONTROL_H_REGULAR, false, 1200.0, cx)
                                .label("取消")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            style_rect_button(
                                Button::new("stash-dlg-ok").primary(),
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                            )
                            .label("存入 Stash")
                            .on_click(move |_, window, cx| {
                                    let msg = mi.read(cx).value().trim().to_string();
                                    let unt = iu_ok.get();
                                    window.close_dialog(cx);
                                    ent.update(cx, |app, cx| {
                                        let rt = Arc::clone(&app.runtime);
                                        let t_run = t.clone();
                                        cx.spawn_in(window, async move |this, cx| {
                                            let t_bg = t_run.clone();
                                            let res = cx
                                                .background_spawn(async move {
                                                    rt.block_on(async {
                                                        rt.stash_push(
                                                            &t_bg,
                                                            (!msg.is_empty()).then_some(msg.as_str()),
                                                            unt,
                                                            None,
                                                        )
                                                        .await
                                                    })
                                                })
                                                .await;
                                            let _ = this.update_in(cx, |app, window, cx| {
                                                app.sync_from_runtime(cx);
                                                app.load_branches_and_stashes_async(t_run, window, cx);
                                                match res {
                                                    Ok(()) => window.push_notification(
                                                        (NotificationType::Success, "已将改动存入 Stash"),
                                                        cx,
                                                    ),
                                                    Err(e) => window.push_notification(
                                                        (NotificationType::Error, e.to_string()),
                                                        cx,
                                                    ),
                                                }
                                            });
                                        })
                                        .detach();
                                    });
                                }),
                        ),
                )
        });
    }

    pub fn open_workflow_continue_dialog(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        let t_read = target.clone();
        cx.spawn_in(window, async move |this, cx| {
            let prefill = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.load_workflow_message(&t_read).await })
                })
                .await
                .ok()
                .flatten()
                .unwrap_or_default();
            let _ = this.update_in(cx, |app, window, cx| {
                let ta = cx.new(|cx| TextareaState::new(window, cx).rows(5));
                ta.update(cx, |s, cx| s.set_value(prefill, window, cx));
                let ent = cx.entity().clone();
                let t = target.clone();
                let _ = app;
                window.open_dialog(cx, move |dialog, _, cx| {
                    let ta_view = ta.clone();
                    let ta_ok = ta.clone();
                    let e = ent.clone();
                    let t_ok = t.clone();
                    configure_container_dialog(dialog, 500.0)
                        .title("继续当前工作流 (Continue)")
                        .centered()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .text_xs()
                                .child("已从 .git 自动读取预填提交说明，将注入 GIT_EDITOR=true 防止阻塞终端：")
                                .child(Textarea::new(&ta_view).h(px(140.)).small()),
                        )
                        .footer(
                            DialogFooter::new()
                                .child(
                                    flat_bordered_button(
                                        "wf-cont-cancel",
                                        CONTROL_H_REGULAR,
                                        false,
                                        1200.0,
                                        cx,
                                    )
                                    .label("取消")
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    style_rect_button(
                                        Button::new("wf-cont-ok").primary(),
                                        CONTROL_H_REGULAR,
                                        false,
                                        1200.0,
                                    )
                                    .label("确认继续")
                                    .on_click(move |_, window, cx| {
                                            let msg = ta_ok.read(cx).value().trim().to_string();
                                            window.close_dialog(cx);
                                            e.update(cx, |app, cx| {
                                                app.request_command_with_preflight(
                                                    GitNestCommand::WorkflowStep {
                                                        target: t_ok.clone(),
                                                        action: WorkflowAction::Continue,
                                                        message: (!msg.is_empty()).then_some(msg),
                                                    },
                                                    window,
                                                    cx,
                                                );
                                            });
                                        }),
                                ),
                        )
                });
            });
        })
        .detach();
    }

    pub fn open_history_operation_dialog(
        &mut self,
        kind: HistoryOpDialogKind,
        target: RepositoryTarget,
        commit_hash: String,
        is_merge: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app_ent = cx.entity().clone();
        let panel = cx.new(|_| HistoryOpPanel {
            app: app_ent,
            kind,
            target,
            commit_hash,
            is_merge,
            reset_mode: ResetMode::Mixed,
            no_commit: false,
            mainline: usize::from(is_merge) as u32,
        });
        let title = match kind {
            HistoryOpDialogKind::Reset => "重置当前分支到此提交 (Reset)",
            HistoryOpDialogKind::CherryPick => "带选项拣选提交 (Cherry-pick)",
            HistoryOpDialogKind::Revert => "带选项还原提交 (Revert)",
        };
        window.open_dialog(cx, move |dialog, _, _| {
            configure_container_dialog(dialog, 460.0)
                .title(title)
                .centered()
                .child(panel.clone())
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
            configure_container_dialog(dialog, 440.0)
                .title("新建 Tag 标签")
                .centered()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2p5()
                        .text_xs()
                        .child("标签名称：")
                        .child(Input::new(&ni).h(px(CONTROL_H_REGULAR)))
                        .child("附注说明（可选，填写则创建附注标签）：")
                        .child(Input::new(&mi).h(px(CONTROL_H_REGULAR)))
                        .child(
                            Checkbox::new("tag-push-origin")
                                .checked(pf.get())
                                .label("创建后立即推送到 origin 远端")
                                .on_change(move |v: &bool, _, _| pf.set(*v)),
                        ),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            flat_bordered_button("tag-cancel", CONTROL_H_REGULAR, false, 1200.0, cx)
                                .label("取消")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            style_rect_button(
                                Button::new("tag-ok").primary(),
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                            )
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

    pub fn open_tapd_keyword_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ws_id = self.runtime_snap.workspace.id.clone();
        let current = self
            .runtime_snap
            .settings
            .tapd_keyword_for_workspace(&ws_id);
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("例如 --story=123456（留空清除）")
                .default_value(current)
        });
        let ent = cx.entity().clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let inp = input.clone();
            let e = ent.clone();
            let id = ws_id.clone();
            configure_container_dialog(dialog, 440.0)
                .title("设置 Workspace TAPD 关键字")
                .centered()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .text_xs()
                        .child("提交时将在标题下一行自动补齐此关键字（已存在时自动跳过）：")
                        .child(Input::new(&inp).h(px(CONTROL_H_REGULAR))),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            flat_bordered_button("tapd-cancel", CONTROL_H_REGULAR, false, 1200.0, cx)
                                .label("取消")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            style_rect_button(
                                Button::new("tapd-ok").primary(),
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                            )
                            .label("保存")
                                .on_click(move |_, window, cx| {
                                    let kw = inp.read(cx).value().to_string();
                                    window.close_dialog(cx);
                                    e.update(cx, |app, cx| {
                                        let mut next = app.runtime_snap.settings.clone();
                                        next.set_tapd_keyword_for_workspace(&id, &kw);
                                        if app.runtime.update_settings(next, None).is_ok() {
                                            app.sync_from_runtime(cx);
                                            window.push_notification(
                                                (NotificationType::Success, "已保存 TAPD 关键字"),
                                                cx,
                                            );
                                        }
                                    });
                                }),
                        ),
                )
        });
    }

    pub fn open_lock_worktree_dialog(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("填写锁定原因（例如：正在构建发布包）")
                .default_value("由 GitNest 手动锁定保护".to_string())
        });
        let ent = cx.entity().clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let inp = input.clone();
            let e = ent.clone();
            let t = target.clone();
            configure_container_dialog(dialog, 420.0)
                .title("锁定 Worktree")
                .centered()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .text_xs()
                        .child("锁定原因（可选）：")
                        .child(Input::new(&inp).h(px(CONTROL_H_REGULAR))),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            flat_bordered_button("wt-lock-cancel", CONTROL_H_REGULAR, false, 1200.0, cx)
                                .label("取消")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            style_rect_button(
                                Button::new("wt-lock-ok").primary(),
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                            )
                            .label("确认锁定")
                                .on_click(move |_, window, cx| {
                                    let r = inp.read(cx).value().trim().to_string();
                                    window.close_dialog(cx);
                                    e.update(cx, |app, cx| {
                                        app.request_command_with_preflight(
                                            GitNestCommand::LockWorktree {
                                                target: t.clone(),
                                                reason: (!r.is_empty()).then_some(r),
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

    pub fn open_version_about_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let git_ver = self
            .runtime_snap
            .git_version
            .clone()
            .unwrap_or_else(|| "未知".into());
        let data_root = self
            .runtime
            .storage()
            .registry()
            .root
            .to_string_lossy()
            .into_owned();
        window.open_dialog(cx, move |dialog, _, cx| {
            let p = GitNestPalette::from_cx(cx);
            configure_info_dialog(dialog, 460.0, true)
                .title("关于 GitNest")
                .centered()
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_3()
                        .child(
                            div()
                                .w(px(40.))
                                .h(px(40.))
                                .flex_shrink_0()
                                .rounded(px(10.))
                                .bg(p.accent_soft)
                                .border_1()
                                .border_color(p.accent.opacity(0.32))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(p.accent)
                                .child(crate::icons::icon_layers()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .text_xs()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_base()
                                                .font_semibold()
                                                .text_color(p.text)
                                                .child("GitNest"),
                                        )
                                        .child(
                                            Tag::info()
                                                .small()
                                                .child("Rust v0.1.0 / UI 基线 v0.0.3"),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_color(p.text_soft)
                                        .child("基于 GPUI Kit 1.1.0 的原生多仓库与多 Worktree 桌面工作台。"),
                                )
                                .child(
                                    div()
                                        .text_color(p.muted)
                                        .child(format!("系统 Git 版本：{git_ver}")),
                                )
                                .child(
                                    div()
                                        .text_color(p.muted)
                                        .truncate()
                                        .child(format!("本地数据目录：{data_root}")),
                                ),
                        ),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            flat_bordered_button("about-feedback", CONTROL_H_REGULAR, false, 1200.0, cx)
                                .icon(IconName::ExternalLink)
                                .label("反馈问题")
                                .on_click(|_, _, _| {
                                    let _ = ExternalToolLauncher::open_url(
                                        "https://github.com/juneszh/GitNest/issues",
                                    );
                                }),
                        )
                        .child(
                            style_rect_button(
                                Button::new("about-ok").primary(),
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                            )
                            .label("知道了")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                        ),
                )
        });
    }
}
