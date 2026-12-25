use crate::app::GitNestApp;
use crate::icons::icon_branch;
use crate::theme::GitNestPalette;
use crate::ui_primitives::{
    CONTROL_H_COMPACT, CONTROL_H_REGULAR, configure_container_dialog, configure_info_dialog,
    empty_state_block, flat_bordered_button, no_results_state_block, style_rect_button,
};
use gitnest_core::{
    BranchInfo, FileHistoryEntry, GitNestCommand, ManagedRemote, ManagedTag, RepositoryTarget,
};
use gitnest_runtime::WorkspaceRuntime;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
    WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    checkbox::Checkbox,
    dialog::DialogEntrance,
    diff::{Diff, DiffChangeIndicator, DiffFile, DiffState},
    input::{Input, InputEvent, InputState},
    notification::NotificationType,
    resizable::{h_resizable, resizable_panel},
    scroll::ScrollableElement as _,
    tag::Tag,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::Arc;

struct BranchSwitchPanel {
    app: Entity<GitNestApp>,
    target: RepositoryTarget,
    current_wt_path: String,
    branches: Vec<BranchInfo>,
    search: Entity<InputState>,
    _sub: Subscription,
}

impl Render for BranchSwitchPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let q = self.search.read(cx).value().trim().to_lowercase();
        let cur_path = self.current_wt_path.replace('/', "\\").to_lowercase();
        let list: Vec<BranchInfo> = self
            .branches
            .iter()
            .filter(|b| !b.is_remote && (q.is_empty() || b.name.to_lowercase().contains(&q)))
            .cloned()
            .collect();
        let app_ent = self.app.clone();
        let target = self.target.clone();
        let search_reset = self.search.clone();

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                Input::new(&self.search)
                    .h(px(CONTROL_H_REGULAR))
                    .cleanable(true)
                    .prefix(IconName::Search),
            )
            .child(
                div()
                    .id("branch-switch-scroll")
                    .max_h(px(340.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .overflow_y_scrollbar()
                    .when(list.is_empty(), |el| {
                        if q.is_empty() {
                            el.child(empty_state_block(
                                icon_branch(),
                                "暂无可切换分支",
                                "当前仓库尚未发现其他本地分支。",
                                None,
                                p,
                            ))
                        } else {
                            let s_clr = search_reset.clone();
                            el.child(no_results_state_block(
                                IconName::Search,
                                "未找到匹配的本地分支",
                                "当前搜索关键字未匹配到任何本地分支。",
                                flat_bordered_button(
                                    "bsw-clear-filter",
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                    cx,
                                )
                                .label("清除搜索")
                                .on_click(move |_, window, cx| {
                                    s_clr.update(cx, |s, cx| s.set_value("", window, cx));
                                })
                                .into_any_element(),
                                p,
                            ))
                        }
                    })
                    .children(list.into_iter().enumerate().map(|(ix, b)| {
                        let occupied_elsewhere = b
                            .checked_out_worktree_path
                            .as_deref()
                            .is_some_and(|op| op.replace('/', "\\").to_lowercase() != cur_path);
                        let disabled = b.is_current || occupied_elsewhere;
                        let e = app_ent.clone();
                        let t = target.clone();
                        let name = b.name.clone();
                        div()
                            .id(("bsw-row", ix))
                            .px_3()
                            .py_2()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(if b.is_current { p.accent } else { p.border_soft })
                            .bg(if b.is_current { p.accent_soft } else { p.surface })
                            .when(!disabled, |el| {
                                el.cursor_pointer().hover(|s| s.bg(p.surface_hover))
                            })
                            .when(disabled, |el| el.opacity(0.65))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .when(!disabled, |el| {
                                el.on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    e.update(cx, |app, cx| {
                                        app.request_command_with_preflight(
                                            GitNestCommand::SwitchBranch {
                                                target: t.clone(),
                                                branch: name.clone(),
                                            },
                                            window,
                                            cx,
                                        );
                                    });
                                })
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .overflow_hidden()
                                    .child(div().text_color(p.accent).child(icon_branch()))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .font_family("Cascadia Code")
                                                    .text_sm()
                                                    .font_semibold()
                                                    .truncate()
                                                    .text_color(p.text)
                                                    .child(b.name),
                                            )
                                            .when_some(
                                                b.checked_out_worktree_path
                                                    .filter(|_| occupied_elsewhere),
                                                |d, path| {
                                                    d.child(
                                                        div()
                                                            .text_xs()
                                                            .truncate()
                                                            .text_color(p.yellow)
                                                            .child(format!(
                                                                "已在另一 Worktree 检出: {path}"
                                                            )),
                                                    )
                                                },
                                            ),
                                    ),
                            )
                            .child(if b.is_current {
                                Tag::success().small().child("当前分支").into_any_element()
                            } else if occupied_elsewhere {
                                Tag::warning().small().child("已占用").into_any_element()
                            } else {
                                Tag::secondary()
                                    .small()
                                    .outline()
                                    .child("切换")
                                    .into_any_element()
                            })
                    })),
            )
    }
}

struct RepoManagementPanel {
    app: Entity<GitNestApp>,
    runtime: Arc<WorkspaceRuntime>,
    target: RepositoryTarget,
    tab: usize,
    remotes: Vec<ManagedRemote>,
    tags: Vec<ManagedTag>,
    remote_name_in: Entity<InputState>,
    remote_url_in: Entity<InputState>,
    editing_remote: Option<String>,
    tag_name_in: Entity<InputState>,
    tag_msg_in: Entity<InputState>,
    tag_push_after_create: bool,
    busy: bool,
}

impl RepoManagementPanel {
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rt = Arc::clone(&self.runtime);
        let t = self.target.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.load_remotes_and_tags(&t).await })
                })
                .await;
            let _ = this.update_in(cx, |panel, _win, cx| {
                panel.busy = false;
                if let Ok((remotes, tags)) = res {
                    panel.remotes = remotes;
                    panel.tags = tags;
                }
                let app_ent = panel.app.clone();
                app_ent.update(cx, |app, cx| app.sync_from_runtime(cx));
                cx.notify();
            });
        })
        .detach();
    }

    fn run_commands_and_reload(
        &mut self,
        cmds: Vec<GitNestCommand>,
        ok_msg: &'static str,
        clear_remote_form: bool,
        clear_tag_form: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || cmds.is_empty() {
            return;
        }
        self.busy = true;
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let exec_res: Result<(), String> = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        for cmd in cmds {
                            let pf = rt.preflight_command(cmd);
                            if let Some(reason) = pf.blocked_reason {
                                return Err(reason);
                            }
                            rt.execute_preflighted(&pf.preflight_id)
                                .await
                                .map_err(|e| e.to_string())?;
                        }
                        Ok(())
                    })
                })
                .await;

            let _ = this.update_in(cx, |panel, window, cx| {
                match exec_res {
                    Ok(()) => {
                        if clear_remote_form {
                            panel.editing_remote = None;
                            panel
                                .remote_name_in
                                .update(cx, |s, cx| s.set_value("", window, cx));
                            panel
                                .remote_url_in
                                .update(cx, |s, cx| s.set_value("", window, cx));
                        }
                        if clear_tag_form {
                            panel
                                .tag_name_in
                                .update(cx, |s, cx| s.set_value("", window, cx));
                            panel
                                .tag_msg_in
                                .update(cx, |s, cx| s.set_value("", window, cx));
                        }
                        window.push_notification((NotificationType::Success, ok_msg), cx);
                        panel.reload(window, cx);
                    }
                    Err(err) => {
                        panel.busy = false;
                        window.push_notification((NotificationType::Error, err), cx);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn begin_edit_remote(
        &mut self,
        name: String,
        url: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editing_remote = Some(name.clone());
        self.remote_name_in
            .update(cx, |s, cx| s.set_value(name, window, cx));
        self.remote_url_in
            .update(cx, |s, cx| s.set_value(url, window, cx));
        self.remote_name_in
            .update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn cancel_edit_remote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_remote = None;
        self.remote_name_in
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.remote_url_in
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    fn submit_remote_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.remote_name_in.read(cx).value().trim().to_string();
        let url = self.remote_url_in.read(cx).value().trim().to_string();
        if name.is_empty() || url.is_empty() {
            window.push_notification(
                (NotificationType::Warning, "请同时填写 Remote 名称与地址"),
                cx,
            );
            return;
        }
        let target = self.target.clone();
        if let Some(old_name) = self.editing_remote.clone() {
            let old_url = self
                .remotes
                .iter()
                .find(|r| r.name == old_name)
                .map(|r| r.fetch_url.clone())
                .unwrap_or_default();
            let mut cmds = Vec::new();
            if name != old_name {
                cmds.push(GitNestCommand::RenameRemote {
                    target: target.clone(),
                    old_name,
                    new_name: name.clone(),
                });
            }
            if url != old_url {
                cmds.push(GitNestCommand::SetRemoteUrl { target, name, url });
            }
            if cmds.is_empty() {
                self.cancel_edit_remote(window, cx);
                return;
            }
            self.run_commands_and_reload(cmds, "已更新远端配置", true, false, window, cx);
        } else {
            let exists = self.remotes.iter().any(|r| r.name == name);
            let cmd = if exists {
                GitNestCommand::SetRemoteUrl { target, name, url }
            } else {
                GitNestCommand::AddRemote { target, name, url }
            };
            let msg = if exists {
                "已更新远端地址"
            } else {
                "已添加新远端"
            };
            self.run_commands_and_reload(vec![cmd], msg, true, false, window, cx);
        }
    }

    fn submit_create_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tag_name = self.tag_name_in.read(cx).value().trim().to_string();
        if tag_name.is_empty() {
            window.push_notification((NotificationType::Warning, "请填写 Tag 名称"), cx);
            return;
        }
        let msg = self.tag_msg_in.read(cx).value().trim().to_string();
        let default_rem = self
            .remotes
            .first()
            .map_or_else(|| "origin".to_string(), |r| r.name.clone());
        let push_remote = self.tag_push_after_create.then_some(default_rem);
        self.run_commands_and_reload(
            vec![GitNestCommand::CreateTag {
                target: self.target.clone(),
                tag_name,
                start_point: None,
                message: (!msg.is_empty()).then_some(msg),
                push_remote,
            }],
            "已创建 Tag 并刷新列表",
            false,
            true,
            window,
            cx,
        );
    }

    fn confirm_remove_remote(
        &self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel_ent = cx.entity().clone();
        let target = self.target.clone();
        let desc = format!("确定要删除远端 `{name}` 吗？此操作仅移除本地 Remote 配置。");
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let pe = panel_ent.clone();
            let t = target.clone();
            let rn = name.clone();
            let danger_color = cx.theme().danger;
            alert
                .icon(Icon::new(IconName::TriangleAlert).text_color(danger_color))
                .title("删除 Remote 远端")
                .description(desc.clone())
                .entrance(DialogEntrance::FadeSlide)
                .confirm()
                .ok_text("确认删除")
                .ok_variant(ButtonVariant::Danger)
                .cancel_text("取消")
                .on_ok(move |_, window, cx| {
                    pe.update(cx, |panel, cx| {
                        panel.run_commands_and_reload(
                            vec![GitNestCommand::RemoveRemote {
                                target: t.clone(),
                                name: rn.clone(),
                            }],
                            "已删除远端并刷新列表",
                            panel.editing_remote.as_deref() == Some(rn.as_str()),
                            false,
                            window,
                            cx,
                        );
                    });
                    true
                })
        });
    }

    fn confirm_delete_tag(&self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let panel_ent = cx.entity().clone();
        let target = self.target.clone();
        let desc = format!("确定要删除本地标签 `{name}` 吗？此操作无法撤销。");
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let pe = panel_ent.clone();
            let t = target.clone();
            let tn = name.clone();
            let danger_color = cx.theme().danger;
            alert
                .icon(Icon::new(IconName::TriangleAlert).text_color(danger_color))
                .title("删除本地 Tag")
                .description(desc.clone())
                .entrance(DialogEntrance::FadeSlide)
                .confirm()
                .ok_text("确认删除")
                .ok_variant(ButtonVariant::Danger)
                .cancel_text("取消")
                .on_ok(move |_, window, cx| {
                    pe.update(cx, |panel, cx| {
                        panel.run_commands_and_reload(
                            vec![GitNestCommand::DeleteTag {
                                target: t.clone(),
                                tag_name: tn.clone(),
                            }],
                            "已删除 Tag 并刷新列表",
                            false,
                            false,
                            window,
                            cx,
                        );
                    });
                    true
                })
        });
    }
}

impl Render for RepoManagementPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let tab = self.tab;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .h(px(460.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(if tab == 0 {
                        style_rect_button(
                            Button::new("rmgmt-tab-remotes").primary(),
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                        )
                        .label(format!("远端 Remotes ({})", self.remotes.len()))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.tab = 0;
                            cx.notify();
                        }))
                    } else {
                        flat_bordered_button(
                            "rmgmt-tab-remotes",
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                            cx,
                        )
                        .label(format!("远端 Remotes ({})", self.remotes.len()))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.tab = 0;
                            cx.notify();
                        }))
                    })
                    .child(if tab == 1 {
                        style_rect_button(
                            Button::new("rmgmt-tab-tags").primary(),
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                        )
                        .label(format!("标签 Tags ({})", self.tags.len()))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.tab = 1;
                            cx.notify();
                        }))
                    } else {
                        flat_bordered_button(
                            "rmgmt-tab-tags",
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                            cx,
                        )
                        .label(format!("标签 Tags ({})", self.tags.len()))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.tab = 1;
                            cx.notify();
                        }))
                    }),
            )
            .child(if tab == 0 {
                self.render_remotes_body(p, cx).into_any_element()
            } else {
                self.render_tags_body(p, cx).into_any_element()
            })
    }
}

impl RepoManagementPanel {
    fn render_remotes_body(&self, p: GitNestPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let is_editing = self.editing_remote.is_some();
        let editing_name = self.editing_remote.clone();
        let busy = self.busy;
        let remotes = self.remotes.clone();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .gap_2()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(160.))
                            .child(Input::new(&self.remote_name_in).h(px(CONTROL_H_REGULAR))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.remote_url_in).h(px(CONTROL_H_REGULAR))),
                    )
                    .when(is_editing, |el| {
                        el.child(
                            flat_bordered_button(
                                "rem-cancel-edit",
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                                cx,
                            )
                            .label("取消编辑")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.cancel_edit_remote(window, cx);
                            })),
                        )
                    })
                    .child(
                        style_rect_button(
                            Button::new("rem-add-btn").primary(),
                            CONTROL_H_REGULAR,
                            false,
                            1200.0,
                        )
                        .loading(busy)
                        .disabled(busy)
                        .tooltip(if busy {
                            "正在执行远端变更并刷新列表"
                        } else if is_editing {
                            "保存当前远端的名称或 URL 修改"
                        } else {
                            "新增远端（同名时自动更新 URL）"
                        })
                        .label(if is_editing { "保存修改" } else { "新增远端" })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.submit_remote_form(window, cx);
                        })),
                    ),
            )
            .child(
                div()
                    .id("remotes-scroll")
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .overflow_y_scrollbar()
                    .when(remotes.is_empty(), |el| {
                        el.child(empty_state_block(
                            IconName::ExternalLink,
                            "当前仓库暂无 Remote 远端",
                            "在上方填写名称与地址即可新增远端配置。",
                            None,
                            p,
                        ))
                    })
                    .children(remotes.into_iter().enumerate().map(|(ix, r)| {
                        let is_row_editing = editing_name.as_deref() == Some(r.name.as_str());
                        let rn_edit = r.name.clone();
                        let rurl_edit = r.fetch_url.clone();
                        let rn_rm = r.name.clone();
                        div()
                            .px_3()
                            .py_2()
                            .rounded(px(6.))
                            .bg(if is_row_editing {
                                p.accent_soft
                            } else {
                                p.surface_2
                            })
                            .border_1()
                            .border_color(if is_row_editing {
                                p.accent
                            } else {
                                p.border_soft
                            })
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .text_color(p.text)
                                                    .child(r.name),
                                            )
                                            .when(is_row_editing, |el| {
                                                el.child(Tag::info().small().child("编辑中"))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .truncate()
                                            .text_color(p.muted)
                                            .child(r.fetch_url),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        flat_bordered_button(
                                            ("rem-edit", ix),
                                            CONTROL_H_COMPACT,
                                            true,
                                            1200.0,
                                            cx,
                                        )
                                        .disabled(busy)
                                        .tooltip("回填并聚焦上方输入框以重命名或修改 URL")
                                        .label("编辑 / 重命名")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.begin_edit_remote(
                                                rn_edit.clone(),
                                                rurl_edit.clone(),
                                                window,
                                                cx,
                                            );
                                        })),
                                    )
                                    .child(
                                        style_rect_button(
                                            Button::new(("rem-rm", ix)).danger(),
                                            CONTROL_H_COMPACT,
                                            true,
                                            1200.0,
                                        )
                                        .disabled(busy)
                                        .tooltip("删除此 Remote 配置")
                                        .label("删除")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.confirm_remove_remote(rn_rm.clone(), window, cx);
                                        })),
                                    ),
                            )
                    })),
            )
    }

    fn render_tags_body(&self, p: GitNestPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.busy;
        let tags = self.tags.clone();
        let default_rem = self
            .remotes
            .first()
            .map_or_else(|| "origin".to_string(), |r| r.name.clone());
        let push_after = self.tag_push_after_create;

        div()
            .flex()
            .flex_col()
            .flex_1()
            .gap_2()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(140.))
                                    .child(Input::new(&self.tag_name_in).h(px(CONTROL_H_REGULAR))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .child(Input::new(&self.tag_msg_in).h(px(CONTROL_H_REGULAR))),
                            )
                            .child(
                                style_rect_button(
                                    Button::new("tag-mgmt-new").primary(),
                                    CONTROL_H_REGULAR,
                                    false,
                                    1200.0,
                                )
                                .loading(busy)
                                .disabled(busy)
                                .icon(IconName::Plus)
                                .label("新建 Tag")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.submit_create_tag(window, cx);
                                })),
                            ),
                    )
                    .child(
                        Checkbox::new("rmgmt-tag-push-chk")
                            .checked(push_after)
                            .label(format!("创建后立即推送到 {default_rem}"))
                            .on_change(cx.listener(|this, v: &bool, _, cx| {
                                this.tag_push_after_create = *v;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .id("tags-scroll")
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .overflow_y_scrollbar()
                    .when(tags.is_empty(), |el| {
                        el.child(empty_state_block(
                            crate::icons::icon_commit(),
                            "当前仓库暂无标签",
                            "在上方填写 Tag 名称（可选附注说明）即可创建。",
                            None,
                            p,
                        ))
                    })
                    .children(tags.into_iter().enumerate().map(|(ix, tag)| {
                        let name_p = tag.name.clone();
                        let name_d = tag.name.clone();
                        let rem = default_rem.clone();
                        let target_p = self.target.clone();
                        div()
                            .px_3()
                            .py_2()
                            .rounded(px(6.))
                            .bg(p.surface_2)
                            .border_1()
                            .border_color(p.border_soft)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(p.text)
                                            .child(tag.name),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .truncate()
                                            .text_color(p.muted)
                                            .child(format!("{} · {}", tag.target_hash, tag.subject)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        flat_bordered_button(
                                            ("tag-push", ix),
                                            CONTROL_H_COMPACT,
                                            true,
                                            1200.0,
                                            cx,
                                        )
                                        .disabled(busy)
                                        .tooltip("将此标签推送到默认远端")
                                        .label("推送")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.run_commands_and_reload(
                                                vec![GitNestCommand::PushTag {
                                                    target: target_p.clone(),
                                                    remote: rem.clone(),
                                                    tag_name: name_p.clone(),
                                                }],
                                                "已推送 Tag 到远端",
                                                false,
                                                false,
                                                window,
                                                cx,
                                            );
                                        })),
                                    )
                                    .child(
                                        style_rect_button(
                                            Button::new(("tag-del", ix)).danger(),
                                            CONTROL_H_COMPACT,
                                            true,
                                            1200.0,
                                        )
                                        .disabled(busy)
                                        .tooltip("删除此本地标签")
                                        .label("删除")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.confirm_delete_tag(name_d.clone(), window, cx);
                                        })),
                                    ),
                            )
                    })),
            )
    }
}

struct FileHistoryDualPane {
    runtime: Arc<WorkspaceRuntime>,
    target: RepositoryTarget,
    relative_path: String,
    entries: Vec<FileHistoryEntry>,
    selected_hash: Option<String>,
    diff_state: Entity<DiffState>,
    soft_wrap: bool,
}

impl Render for FileHistoryDualPane {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        div()
            .h(px(520.))
            .w_full()
            .child(
                h_resizable("file-history-dual")
                    .child(
                        resizable_panel()
                            .size(px(300.))
                            .size_range(px(220.)..px(420.))
                            .child(
                                div()
                                    .id("fh-list-scroll")
                                    .size_full()
                                    .overflow_y_scrollbar()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .pr_2()
                                    .children(self.entries.iter().enumerate().map(|(ix, e)| {
                                        let active = self.selected_hash.as_deref()
                                            == Some(e.commit.hash.as_str());
                                        let h = e.commit.hash.clone();
                                        div()
                                            .id(("fh-row", ix))
                                            .p_2()
                                            .rounded(px(6.))
                                            .cursor_pointer()
                                            .bg(if active {
                                                p.accent_soft
                                            } else {
                                                p.surface_2
                                            })
                                            .border_1()
                                            .border_color(if active {
                                                p.accent
                                            } else {
                                                p.border_soft
                                            })
                                            .when(!active, |el| {
                                                el.hover(|s| s.bg(p.surface_hover))
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.selected_hash = Some(h.clone());
                                                let rt = Arc::clone(&this.runtime);
                                                let t = this.target.clone();
                                                let fp = this.relative_path.clone();
                                                let hash = h.clone();
                                                let expect = h.clone();
                                                cx.spawn_in(window, async move |this, cx| {
                                                    let res = cx
                                                        .background_spawn(async move {
                                                            rt.block_on(async {
                                                                rt.load_commit_file_patch(
                                                                    &t, &hash, &fp, 3,
                                                                )
                                                                .await
                                                            })
                                                        })
                                                        .await;
                                                    let _ =
                                                        this.update_in(cx, |panel, _, cx| {
                                                            if panel.selected_hash.as_deref()
                                                                != Some(expect.as_str())
                                                            {
                                                                return;
                                                            }
                                                            if let Ok(patch) = res {
                                                                let parsed =
                                                                    DiffFile::parse(&patch)
                                                                        .unwrap_or_default();
                                                                panel.diff_state.update(
                                                                    cx,
                                                                    |d, cx| d.set_files(parsed, cx),
                                                                );
                                                            }
                                                            cx.notify();
                                                        });
                                                })
                                                .detach();
                                                cx.notify();
                                            }))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_medium()
                                                    .truncate()
                                                    .text_color(p.text)
                                                    .child(e.commit.subject.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(p.muted)
                                                    .child(format!(
                                                        "{} · {}",
                                                        e.commit.short_hash, e.commit.author_name
                                                    )),
                                            )
                                    })),
                            ),
                    )
                    .child(
                        resizable_panel().child(
                            Diff::new(&self.diff_state)
                                .size_full()
                                .line_number(true)
                                .syntax_highlight(true)
                                .soft_wrap(self.soft_wrap)
                                .change_indicator(DiffChangeIndicator::Signs),
                        ),
                    ),
            )
    }
}

impl GitNestApp {
    pub fn open_branch_switch_dialog(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cur_path = self
            .runtime_snap
            .workspace
            .find_worktree(&target.worktree_id)
            .map_or("", |w| w.path.as_str())
            .to_string();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索本地分支..."));
        let app_ent = cx.entity().clone();
        let branches = self.branches.clone();
        let panel = cx.new(|cx| {
            let sub = cx.subscribe(&search, |_, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            });
            BranchSwitchPanel {
                app: app_ent,
                target,
                current_wt_path: cur_path,
                branches,
                search,
                _sub: sub,
            }
        });
        window.open_dialog(cx, move |dialog, _, _| {
            configure_info_dialog(dialog, 500.0, true)
                .title("切换分支")
                .centered()
                .child(panel.clone())
        });
    }

    pub fn open_repository_management_dialog(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        let t_load = target.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.load_remotes_and_tags(&t_load).await })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                let (remotes, tags) = res.unwrap_or_default();
                let r_name = cx.new(|cx| {
                    InputState::new(window, cx).placeholder("名称，如 upstream")
                });
                let r_url = cx.new(|cx| {
                    InputState::new(window, cx).placeholder("https://... 或 git@...")
                });
                let t_name = cx.new(|cx| {
                    InputState::new(window, cx).placeholder("新 Tag 名 (如 v1.2.0)")
                });
                let t_msg = cx.new(|cx| {
                    InputState::new(window, cx).placeholder("可选附注说明 (-a -m)")
                });
                let app_ent = cx.entity().clone();
                let panel = cx.new(|_| RepoManagementPanel {
                    app: app_ent,
                    runtime: Arc::clone(&app.runtime),
                    target: target.clone(),
                    tab: 0,
                    remotes,
                    tags,
                    remote_name_in: r_name,
                    remote_url_in: r_url,
                    editing_remote: None,
                    tag_name_in: t_name,
                    tag_msg_in: t_msg,
                    tag_push_after_create: false,
                    busy: false,
                });
                window.open_dialog(cx, move |dialog, _, _| {
                    configure_container_dialog(dialog, 700.0)
                        .title("远端与标签管理 (Remotes & Tags)")
                        .centered()
                        .child(panel.clone())
                });
            });
        })
        .detach();
    }

    pub fn open_file_history_dialog(
        &mut self,
        target: RepositoryTarget,
        relative_path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        let t_run = target.clone();
        let fp_run = relative_path.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.load_file_history(&t_run, &fp_run).await })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                let entries = res.unwrap_or_default();
                let diff_state = cx.new(|cx| DiffState::new(Vec::<DiffFile>::new(), cx));
                let first_hash = entries.first().map(|e| e.commit.hash.clone());
                let panel = cx.new(|_| FileHistoryDualPane {
                    runtime: Arc::clone(&app.runtime),
                    target: target.clone(),
                    relative_path: relative_path.clone(),
                    entries,
                    selected_hash: first_hash.clone(),
                    diff_state: diff_state.clone(),
                    soft_wrap: app.runtime_snap.settings.diff.wrap,
                });
                if let Some(fh) = first_hash {
                    let rt2 = Arc::clone(&app.runtime);
                    let t2 = target.clone();
                    let fp2 = relative_path.clone();
                    cx.spawn_in(window, async move |_, cx| {
                        let patch = cx
                            .background_spawn(async move {
                                rt2.block_on(async {
                                    rt2.load_commit_file_patch(&t2, &fh, &fp2, 3).await
                                })
                            })
                            .await;
                        if let Ok(p) = patch {
                            let parsed = DiffFile::parse(&p).unwrap_or_default();
                            let _ = diff_state.update(cx, |d, cx| d.set_files(parsed, cx));
                        }
                    })
                    .detach();
                }
                window.open_dialog(cx, move |dialog, _, _| {
                    configure_info_dialog(dialog, 960.0, true)
                        .title(format!("文件历史对比 (--follow): {relative_path}"))
                        .centered()
                        .child(panel.clone())
                });
            });
        })
        .detach();
    }
}
