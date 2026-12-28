use crate::app::GitNestApp;
use crate::icons::{icon_branch, icon_tag, icon_warning};
use crate::theme::GitNestPalette;
use crate::ui_primitives::GnButtonCursorExt as _;
use crate::ui_primitives::{
    CONTROL_H_COMPACT, CONTROL_H_REGULAR, configure_busy_dialog, configure_info_dialog,
    danger_strong_button_variant, empty_state_block, flat_bordered_button, no_results_state_block,
    primary_button_variant, style_rect_button, win_display_path,
};
use gitnest_core::{BranchInfo, FileHistoryEntry, GitNestCommand, ManagedTag, RepositoryTarget};
use gitnest_git::{InspectedManagementState, InspectedRemote};
use gitnest_runtime::{RepoManagementAction, RepoManagementPreflight, WorkspaceRuntime};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    IconName, Sizable as _, StyledExt as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    diff::{Diff, DiffChangeIndicator, DiffFile, DiffState},
    input::{Input, InputEvent, InputState},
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
                            .border_color(if b.is_current {
                                p.accent
                            } else {
                                p.border_soft
                            })
                            .bg(if b.is_current {
                                p.accent_soft
                            } else {
                                p.surface
                            })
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

pub fn pick_default_remote_name(remotes: &[InspectedRemote]) -> String {
    remotes
        .iter()
        .find(|r| r.name == "origin")
        .or_else(|| remotes.first())
        .map(|r| r.name.clone())
        .unwrap_or_default()
}

pub fn remote_has_multiple_push_urls(remotes: &[InspectedRemote], selected: &str) -> bool {
    remotes
        .iter()
        .find(|r| r.name == selected)
        .is_some_and(|r| r.push_urls.len() > 1)
}

pub struct RepoManagementPanel {
    app: Entity<GitNestApp>,
    runtime: Arc<WorkspaceRuntime>,
    pub target: RepositoryTarget,
    pub target_label: Option<String>,
    pub target_path: Option<String>,
    pub state: Option<InspectedManagementState>,
    pub preflight: Option<RepoManagementPreflight>,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub busy: bool,
    pub selected_remote: String,
    pub remote_name_in: Entity<InputState>,
    pub remote_url_in: Entity<InputState>,
    pub tag_name_in: Entity<InputState>,
    pub tag_rev_in: Entity<InputState>,
    pub tag_msg_in: Entity<InputState>,
    _subs: Vec<Subscription>,
}

impl RepoManagementPanel {
    pub fn new(
        app: Entity<GitNestApp>,
        runtime: Arc<WorkspaceRuntime>,
        target: RepositoryTarget,
        target_label: Option<String>,
        target_path: Option<String>,
        initial_state: Result<InspectedManagementState, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let remote_name_in = cx.new(|cx| InputState::new(window, cx).default_value("origin"));
        let remote_url_in = cx.new(|cx| InputState::new(window, cx));
        let tag_name_in = cx.new(|cx| InputState::new(window, cx));
        let tag_rev_in = cx.new(|cx| InputState::new(window, cx).default_value("HEAD"));
        let tag_msg_in = cx.new(|cx| InputState::new(window, cx));
        let mut subs = Vec::with_capacity(5);
        for inp in [
            &remote_name_in,
            &remote_url_in,
            &tag_name_in,
            &tag_rev_in,
            &tag_msg_in,
        ] {
            subs.push(cx.subscribe(inp, |_, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }));
        }
        let (state, selected_remote, error) = match initial_state {
            Ok(st) => {
                let def_rem = pick_default_remote_name(&st.remotes);
                (Some(st), def_rem, None)
            }
            Err(err) => (None, String::new(), Some(err)),
        };
        Self {
            app,
            runtime,
            target,
            target_label,
            target_path,
            state,
            preflight: None,
            error,
            notice: None,
            busy: false,
            selected_remote,
            remote_name_in,
            remote_url_in,
            tag_name_in,
            tag_rev_in,
            tag_msg_in,
            _subs: subs,
        }
    }

    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        let rt = Arc::clone(&self.runtime);
        let t = self.target.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        rt.inspect_repo_management(&t)
                            .await
                            .map_err(|e| e.to_string())
                    })
                })
                .await;
            let _ = this.update_in(cx, |panel, _, cx| {
                panel.busy = false;
                match res {
                    Ok(st) => {
                        if panel.selected_remote.is_empty()
                            || !st.remotes.iter().any(|r| r.name == panel.selected_remote)
                        {
                            panel.selected_remote = pick_default_remote_name(&st.remotes);
                        }
                        panel.state = Some(st);
                    }
                    Err(e) => panel.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn edit_remote(
        &mut self,
        name: String,
        fetch_url: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.remote_name_in
            .update(cx, |s, cx| s.set_value(name, window, cx));
        self.remote_url_in
            .update(cx, |s, cx| s.set_value(fetch_url, window, cx));
        cx.notify();
    }

    pub fn prepare_action(
        &mut self,
        action: RepoManagementAction,
        confirmed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        self.notice = None;
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        let t = self.target.clone();
        cx.spawn_in(window, async move |this, cx| {
            let outcome: Result<
                (
                    Option<RepoManagementPreflight>,
                    Option<InspectedManagementState>,
                ),
                String,
            > = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let pf = rt
                            .preflight_repo_management(t.clone(), action)
                            .await
                            .map_err(|e| e.to_string())?;
                        if !confirmed {
                            return Ok((Some(pf), None));
                        }
                        let _ = rt
                            .execute_repo_management(&pf.preflight_id, true)
                            .await
                            .map_err(|e| e.to_string())?;
                        let inspected = rt
                            .inspect_repo_management(&t)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok((None, Some(inspected)))
                    })
                })
                .await;

            let _ = this.update_in(cx, |panel, win, cx| {
                panel.busy = false;
                match outcome {
                    Ok((Some(pf), None)) => {
                        panel.preflight = Some(pf);
                    }
                    Ok((None, Some(st))) => {
                        panel.preflight = None;
                        if panel.selected_remote.is_empty()
                            || !st.remotes.iter().any(|r| r.name == panel.selected_remote)
                        {
                            panel.selected_remote = pick_default_remote_name(&st.remotes);
                        }
                        panel.state = Some(st);
                        panel.notice = Some("操作完成，列表已刷新。".into());
                        panel.sync_parent_app(win, cx);
                    }
                    Ok(_) => {}
                    Err(e) => {
                        panel.error = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn execute_confirmed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pf) = self.preflight.clone() else {
            return;
        };
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        let t = self.target.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res: Result<InspectedManagementState, String> = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let _ = rt
                            .execute_repo_management(&pf.preflight_id, true)
                            .await
                            .map_err(|e| e.to_string())?;
                        rt.inspect_repo_management(&t)
                            .await
                            .map_err(|e| e.to_string())
                    })
                })
                .await;

            let _ = this.update_in(cx, |panel, win, cx| {
                panel.busy = false;
                panel.preflight = None;
                match res {
                    Ok(st) => {
                        if panel.selected_remote.is_empty()
                            || !st.remotes.iter().any(|r| r.name == panel.selected_remote)
                        {
                            panel.selected_remote = pick_default_remote_name(&st.remotes);
                        }
                        panel.state = Some(st);
                        panel.notice = Some("操作完成，列表已刷新。".into());
                        panel.sync_parent_app(win, cx);
                    }
                    Err(e) => panel.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn sync_parent_app(&self, window: &mut Window, cx: &mut App) {
        let t = self.target.clone();
        self.app.update(cx, |app, cx| {
            app.sync_from_runtime(cx);
            app.load_branches_and_stashes_async(t.clone(), window, cx);
            app.reload_commit_history(t, window, cx);
        });
    }

    fn render_preflight_confirm_view(
        &self,
        pf: &RepoManagementPreflight,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.busy;
        let is_rem = matches!(pf.action, RepoManagementAction::RemoteRemove { .. });
        let confirm_lbl = if busy {
            "正在删除…"
        } else if is_rem {
            "删除远程"
        } else {
            "删除本地标签"
        };
        div()
            .id("rmgmt-confirm-view")
            .test_support()
            .p_4()
            .rounded(px(10.))
            .bg(p.surface_2)
            .border_1()
            .border_color(p.border_soft)
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_sm().text_color(p.text).child(pf.summary.clone()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        flat_bordered_button(
                            "rmgmt-confirm-back",
                            CONTROL_H_REGULAR,
                            true,
                            1200.0,
                            cx,
                        )
                        .gn_disabled(busy)
                        .label("返回编辑")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.preflight = None;
                            cx.notify();
                        })),
                    )
                    .child(
                        style_rect_button(
                            Button::new("rmgmt-confirm-exec")
                                .custom(danger_strong_button_variant(cx)),
                            CONTROL_H_REGULAR,
                            true,
                            1200.0,
                        )
                        .gn_disabled(busy)
                        .label(confirm_lbl)
                        .on_click(cx.listener(|this, _, win, cx| {
                            this.execute_confirmed(win, cx);
                        })),
                    ),
            )
            .into_any_element()
    }

    fn render_remotes_section(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let busy = self.busy;
        let has_state = self.state.is_some();
        let remotes = self
            .state
            .as_ref()
            .map(|s| s.remotes.clone())
            .unwrap_or_default();
        let name_val = self.remote_name_in.read(cx).value().trim().to_string();
        let url_val = self.remote_url_in.read(cx).value().trim().to_string();
        let save_disabled = busy || !has_state || name_val.is_empty() || url_val.is_empty();
        let exists = remotes.iter().any(|r| r.name == name_val);

        div()
            .id("rmgmt-remotes-section")
            .test_support()
            .p_3()
            .rounded(px(10.))
            .bg(p.surface_2)
            .border_1()
            .border_color(p.border_soft)
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_sm().font_semibold().text_color(p.text).child("远程地址"))
            .child(div().text_xs().text_color(p.muted).child(
                "修改 fetch 地址；单独配置的 push 地址保留。删除远程会移除本地配置和对应远程跟踪引用。",
            ))
            .child(if !has_state {
                div().text_xs().text_color(p.muted).child("正在读取…")
            } else if remotes.is_empty() {
                div().text_xs().text_color(p.muted).child("尚未配置远程。")
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .children(remotes.into_iter().enumerate().map(|(ix, item)| {
                        self.render_single_remote_row(ix, item, busy, p, cx)
                    }))
            })
            .child(labeled_dialog_input("远程名称", &self.remote_name_in, busy, p))
            .child(labeled_dialog_input("远程地址", &self.remote_url_in, busy, p))
            .child(
                div().flex().justify_end().child(
                    style_rect_button(
                        Button::new("rmgmt-save-remote").custom(primary_button_variant(cx)),
                        CONTROL_H_COMPACT,
                        true,
                        1200.0,
                    )
                    .gn_disabled(save_disabled)
                    .label("保存远程")
                    .on_click(cx.listener(move |this, _, win, cx| {
                        let nm = this.remote_name_in.read(cx).value().trim().to_string();
                        let ur = this.remote_url_in.read(cx).value().trim().to_string();
                        let act = if exists {
                            RepoManagementAction::RemoteSetUrl { name: nm, url: ur }
                        } else {
                            RepoManagementAction::RemoteAdd { name: nm, url: ur }
                        };
                        this.prepare_action(act, true, win, cx);
                    })),
                ),
            )
    }

    fn render_single_remote_row(
        &self,
        ix: usize,
        item: InspectedRemote,
        busy: bool,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let show_multi_fetch = item.fetch_urls.len() > 1;
        let show_push = item.push_url != item.fetch_url || item.push_urls.len() > 1;
        let fetch_joined = item.fetch_urls.join("、");
        let push_joined = if item.push_urls.is_empty() {
            item.push_url.clone()
        } else {
            item.push_urls.join("、")
        };
        let (n_ed, u_ed, n_rm) = (item.name.clone(), item.fetch_url.clone(), item.name.clone());

        div()
            .id(("rmgmt-remote-row", ix))
            .test_support()
            .px_3()
            .py_2()
            .rounded(px(8.))
            .bg(p.surface)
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
                    .gap_0p5()
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .font_family("Cascadia Code")
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child(item.name),
                            )
                            .child(
                                div()
                                    .font_family("Cascadia Code")
                                    .text_xs()
                                    .truncate()
                                    .text_color(p.text_soft)
                                    .child(item.fetch_url),
                            ),
                    )
                    .when(show_multi_fetch, |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(p.muted)
                                .child(format!("Fetch：{fetch_joined}")),
                        )
                    })
                    .when(show_push, |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(p.muted)
                                .child(format!("Push：{push_joined}")),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    .child(
                        flat_bordered_button(
                            ("rmgmt-edit-rem", ix),
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                            cx,
                        )
                        .gn_disabled(busy)
                        .label("编辑")
                        .on_click(cx.listener(move |this, _, win, cx| {
                            this.edit_remote(n_ed.clone(), u_ed.clone(), win, cx);
                        })),
                    )
                    .child(
                        flat_bordered_button(
                            ("rmgmt-del-rem", ix),
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                            cx,
                        )
                        .gn_disabled(busy)
                        .label("删除远程")
                        .on_click(cx.listener(move |this, _, win, cx| {
                            this.prepare_action(
                                RepoManagementAction::RemoteRemove { name: n_rm.clone() },
                                false,
                                win,
                                cx,
                            );
                        })),
                    ),
            )
    }

    fn render_tags_section(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let busy = self.busy;
        let has_state = self.state.is_some();
        let remotes = self
            .state
            .as_ref()
            .map(|s| s.remotes.clone())
            .unwrap_or_default();
        let tags = self
            .state
            .as_ref()
            .map(|s| s.tags.clone())
            .unwrap_or_default();
        let tag_val = self.tag_name_in.read(cx).value().trim().to_string();
        let rev_val = self.tag_rev_in.read(cx).value().trim().to_string();
        let create_disabled = busy || !has_state || tag_val.is_empty() || rev_val.is_empty();
        let sel_rem = self.selected_remote.clone();
        let multi_push = remote_has_multiple_push_urls(&remotes, &sel_rem);

        div()
            .id("rmgmt-tags-section")
            .test_support()
            .p_3()
            .rounded(px(10.))
            .bg(p.surface_2)
            .border_1()
            .border_color(p.border_soft)
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(p.text)
                    .child("标签"),
            )
            .child(labeled_dialog_input("标签名称", &self.tag_name_in, busy, p))
            .child(labeled_dialog_input(
                "目标提交或分支",
                &self.tag_rev_in,
                busy,
                p,
            ))
            .child(labeled_dialog_input(
                "附注说明（可选）",
                &self.tag_msg_in,
                busy,
                p,
            ))
            .child(
                div().flex().justify_end().child(
                    style_rect_button(
                        Button::new("rmgmt-create-tag").custom(primary_button_variant(cx)),
                        CONTROL_H_COMPACT,
                        true,
                        1200.0,
                    )
                    .gn_disabled(create_disabled)
                    .label("创建标签")
                    .on_click(cx.listener(|this, _, win, cx| {
                        let name = this.tag_name_in.read(cx).value().trim().to_string();
                        let revision = this.tag_rev_in.read(cx).value().trim().to_string();
                        let msg = this.tag_msg_in.read(cx).value().trim().to_string();
                        this.prepare_action(
                            RepoManagementAction::TagCreate {
                                name,
                                revision,
                                message: (!msg.is_empty()).then_some(msg),
                            },
                            true,
                            win,
                            cx,
                        );
                    })),
                ),
            )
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
                            .child("推送到远程"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .when(remotes.is_empty(), |d| {
                                d.child(div().text_xs().text_color(p.muted).child("尚未配置远程。"))
                            })
                            .children(remotes.iter().enumerate().map(|(ix, rem)| {
                                let rn = rem.name.clone();
                                let active = rem.name == sel_rem;
                                flat_bordered_button(
                                    ("rmgmt-sel-rem", ix),
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                    cx,
                                )
                                .gn_disabled(busy)
                                .when(active, |b| b.border_color(p.accent).bg(p.accent_soft))
                                .label(rn.clone())
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.selected_remote = rn.clone();
                                        cx.notify();
                                    },
                                ))
                            })),
                    ),
            )
            .when(multi_push, |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(p.yellow)
                        .child("当前远程配置了多个 Push 地址，请先整理为单一推送地址再推送标签。"),
                )
            })
            .when(has_state && tags.is_empty(), |d| {
                d.child(div().text_xs().text_color(p.muted).child("尚无本地标签。"))
            })
            .children(tags.into_iter().enumerate().map(|(ix, tag)| {
                self.render_single_tag_row(ix, tag, &sel_rem, multi_push, busy, p, cx)
            }))
    }

    #[allow(clippy::too_many_arguments)]
    fn render_single_tag_row(
        &self,
        ix: usize,
        item: ManagedTag,
        sel_rem: &str,
        multi_push: bool,
        busy: bool,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let short_h: String = item.target_hash.chars().take(8).collect();
        let (n_push, rem_push, n_del) = (item.name.clone(), sel_rem.to_string(), item.name.clone());
        let push_disabled = busy || sel_rem.is_empty() || multi_push;

        div()
            .id(("rmgmt-tag-row", ix))
            .test_support()
            .px_3()
            .py_2()
            .rounded(px(8.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border_soft)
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
                            .font_family("Cascadia Code")
                            .text_xs()
                            .font_semibold()
                            .text_color(p.text)
                            .child(item.name),
                    )
                    .child(
                        div()
                            .text_xs()
                            .truncate()
                            .text_color(p.muted)
                            .child(format!("{short_h} {}", item.subject)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    .child(
                        flat_bordered_button(
                            ("rmgmt-push-tag", ix),
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                            cx,
                        )
                        .gn_disabled(push_disabled)
                        .label("推送标签")
                        .on_click(cx.listener(move |this, _, win, cx| {
                            this.prepare_action(
                                RepoManagementAction::TagPush {
                                    name: n_push.clone(),
                                    remote: rem_push.clone(),
                                },
                                true,
                                win,
                                cx,
                            );
                        })),
                    )
                    .child(
                        flat_bordered_button(
                            ("rmgmt-del-tag", ix),
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                            cx,
                        )
                        .gn_disabled(busy)
                        .label("删除本地标签")
                        .on_click(cx.listener(move |this, _, win, cx| {
                            this.prepare_action(
                                RepoManagementAction::TagDelete {
                                    name: n_del.clone(),
                                },
                                false,
                                win,
                                cx,
                            );
                        })),
                    ),
            )
    }
}

fn labeled_dialog_input(
    label: &'static str,
    input: &Entity<InputState>,
    disabled: bool,
    p: GitNestPalette,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_xs()
                .font_medium()
                .text_color(p.text_soft)
                .child(label),
        )
        .child(
            Input::new(input)
                .h(px(CONTROL_H_COMPACT))
                .disabled(disabled),
        )
}

impl Render for RepoManagementPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        div()
            .id("rmgmt-scroll-body")
            .test_support()
            .max_h(px(480.))
            .flex()
            .flex_col()
            .gap_3()
            .overflow_y_scrollbar()
            .when_some(self.target_label.as_ref(), |el, lbl| {
                el.child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(p.text)
                        .child(lbl.clone()),
                )
            })
            .when_some(self.target_path.as_ref(), |el, path| {
                el.child(
                    div()
                        .font_family("Cascadia Code")
                        .text_xs()
                        .text_color(p.muted)
                        .child(path.clone()),
                )
            })
            .when_some(self.error.as_ref(), |el, err| {
                el.child(
                    div()
                        .id("rmgmt-error-alert")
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
            .when_some(self.notice.as_ref(), |el, msg| {
                el.child(
                    div()
                        .id("rmgmt-notice-status")
                        .test_support()
                        .px_3()
                        .py_2()
                        .rounded(px(8.))
                        .bg(p.surface_2)
                        .text_xs()
                        .text_color(p.text_soft)
                        .child(msg.clone()),
                )
            })
            .child(if let Some(ref pf) = self.preflight {
                self.render_preflight_confirm_view(pf, p, cx)
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(self.render_remotes_section(p, cx))
                    .child(self.render_tags_section(p, cx))
                    .into_any_element()
            })
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepositoryTagIntent {
    Create { revision: String, subject: String },
    Delete { name: String },
    Push { name: String },
}

#[allow(dead_code)]
impl RepositoryTagIntent {
    pub fn title(&self) -> &'static str {
        match self {
            Self::Create { .. } => "从所选提交创建标签",
            Self::Delete { .. } => "删除本地标签",
            Self::Push { .. } => "推送标签",
        }
    }

    pub fn action_label(&self) -> &'static str {
        match self {
            Self::Create { .. } => "创建标签",
            Self::Delete { .. } => "删除本地标签",
            Self::Push { .. } => "推送标签",
        }
    }

    pub fn is_destructive(&self) -> bool {
        matches!(self, Self::Delete { .. })
    }
}

#[allow(dead_code)]
pub struct RepoTagActionPanel {
    app: Entity<GitNestApp>,
    runtime: Arc<WorkspaceRuntime>,
    pub target: RepositoryTarget,
    pub intent: RepositoryTagIntent,
    pub state: Option<InspectedManagementState>,
    pub name_in: Entity<InputState>,
    pub msg_in: Entity<InputState>,
    pub selected_remote: String,
    pub error: Option<String>,
    pub busy: bool,
    _subs: Vec<Subscription>,
}

#[allow(dead_code)]
impl RepoTagActionPanel {
    pub fn new(
        app: Entity<GitNestApp>,
        runtime: Arc<WorkspaceRuntime>,
        target: RepositoryTarget,
        intent: RepositoryTagIntent,
        initial_state: Result<InspectedManagementState, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let init_name = match &intent {
            RepositoryTagIntent::Create { .. } => String::new(),
            RepositoryTagIntent::Delete { name } | RepositoryTagIntent::Push { name } => {
                name.clone()
            }
        };
        let name_in = cx.new(|cx| InputState::new(window, cx).default_value(init_name));
        let msg_in = cx.new(|cx| InputState::new(window, cx));
        let mut subs = Vec::with_capacity(2);
        for inp in [&name_in, &msg_in] {
            subs.push(cx.subscribe(inp, |_, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }));
        }
        let (state, selected_remote, error) = match initial_state {
            Ok(st) => {
                let def_rem = pick_default_remote_name(&st.remotes);
                (Some(st), def_rem, None)
            }
            Err(e) => (None, String::new(), Some(e)),
        };
        Self {
            app,
            runtime,
            target,
            intent,
            state,
            name_in,
            msg_in,
            selected_remote,
            error,
            busy: false,
            _subs: subs,
        }
    }

    pub fn can_submit(&self, cx: &App) -> bool {
        if self.busy || self.state.is_none() || self.name_in.read(cx).value().trim().is_empty() {
            return false;
        }
        if matches!(self.intent, RepositoryTagIntent::Push { .. }) {
            let Some(ref st) = self.state else {
                return false;
            };
            if self.selected_remote.is_empty()
                || remote_has_multiple_push_urls(&st.remotes, &self.selected_remote)
            {
                return false;
            }
        }
        true
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_submit(cx) {
            return;
        }
        let action = match &self.intent {
            RepositoryTagIntent::Create { revision, .. } => {
                let name = self.name_in.read(cx).value().trim().to_string();
                let msg = self.msg_in.read(cx).value().trim().to_string();
                RepoManagementAction::TagCreate {
                    name,
                    revision: revision.clone(),
                    message: (!msg.is_empty()).then_some(msg),
                }
            }
            RepositoryTagIntent::Push { name } => RepoManagementAction::TagPush {
                name: name.clone(),
                remote: self.selected_remote.clone(),
            },
            RepositoryTagIntent::Delete { name } => {
                RepoManagementAction::TagDelete { name: name.clone() }
            }
        };
        self.busy = true;
        self.error = None;
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        let t = self.target.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res: Result<(), String> = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let pf = rt
                            .preflight_repo_management(t.clone(), action)
                            .await
                            .map_err(|e| e.to_string())?;
                        let _ = rt
                            .execute_repo_management(&pf.preflight_id, true)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok(())
                    })
                })
                .await;
            let _ = this.update_in(cx, |panel, win, cx| {
                panel.busy = false;
                match res {
                    Ok(()) => {
                        let t_sync = panel.target.clone();
                        panel.app.update(cx, |app, cx| {
                            app.sync_from_runtime(cx);
                            app.load_branches_and_stashes_async(t_sync.clone(), win, cx);
                            app.reload_commit_history(t_sync, win, cx);
                        });
                        win.close_dialog(cx);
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
}

impl Render for RepoTagActionPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let busy = self.busy;
        let remotes = self
            .state
            .as_ref()
            .map(|s| s.remotes.clone())
            .unwrap_or_default();
        let has_state = self.state.is_some();
        let sel_rem = self.selected_remote.clone();
        let multi_push = remote_has_multiple_push_urls(&remotes, &sel_rem);

        div()
            .id("repo-tag-action-body")
            .test_support()
            .flex()
            .flex_col()
            .gap_2p5()
            .child(match &self.intent {
                RepositoryTagIntent::Create { revision, subject } => {
                    let short_rev: String = revision.chars().take(12).collect();
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(div().text_xs().text_color(p.text).child(subject.clone()))
                        .child(
                            div()
                                .font_family("Cascadia Code")
                                .text_xs()
                                .text_color(p.muted)
                                .child(short_rev),
                        )
                        .child(labeled_dialog_input("标签名称", &self.name_in, busy, p))
                        .child(labeled_dialog_input(
                            "附注说明（可选）",
                            &self.msg_in,
                            busy,
                            p,
                        ))
                }
                RepositoryTagIntent::Delete { name } => div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.text)
                            .child(format!("标签：{name}")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.muted)
                            .child("删除此本地标签；远程标签保持不变。"),
                    ),
                RepositoryTagIntent::Push { name } => div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.text)
                            .child(format!("标签：{name}")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(p.text_soft)
                            .child("推送到远程"),
                    )
                    .child(div().flex().flex_wrap().gap_1p5().children(
                        remotes.iter().enumerate().map(|(ix, rem)| {
                            let rn = rem.name.clone();
                            let active = rem.name == sel_rem;
                            flat_bordered_button(
                                ("tag-act-rem", ix),
                                CONTROL_H_COMPACT,
                                true,
                                1200.0,
                                cx,
                            )
                            .gn_disabled(busy)
                            .when(active, |b| b.border_color(p.accent).bg(p.accent_soft))
                            .label(rn.clone())
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.selected_remote = rn.clone();
                                    cx.notify();
                                },
                            ))
                        }),
                    ))
                    .when(has_state && remotes.is_empty(), |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(p.muted)
                                .child("当前仓库没有配置远程。"),
                        )
                    })
                    .when(multi_push, |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(p.red)
                                .child("该远程配置了多个推送地址，请先整理为单一地址再推送。"),
                        )
                    }),
            })
            .when_some(self.error.as_ref(), |el, err| {
                el.child(
                    div()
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
        div().h(px(520.)).w_full().child(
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
                                        .bg(if active { p.accent_soft } else { p.surface_2 })
                                        .border_1()
                                        .border_color(if active { p.accent } else { p.border_soft })
                                        .when(!active, |el| el.hover(|s| s.bg(p.surface_hover)))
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
                                                let _ = this.update_in(cx, |panel, _, cx| {
                                                    if panel.selected_hash.as_deref()
                                                        != Some(expect.as_str())
                                                    {
                                                        return;
                                                    }
                                                    if let Ok(patch) = res {
                                                        let parsed = DiffFile::parse(&patch)
                                                            .unwrap_or_default();
                                                        panel.diff_state.update(cx, |d, cx| {
                                                            d.set_files(parsed, cx)
                                                        });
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
                                        .child(div().text_xs().text_color(p.muted).child(format!(
                                            "{} · {}",
                                            e.commit.short_hash, e.commit.author_name
                                        )))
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

    /// 1:1 对齐旧版 `RepositoryManagementDialog.tsx` (`M4-07`..`M4-11`)
    pub fn open_repository_management_dialog(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        let t_load = target.clone();
        let target_label = self
            .runtime_snap
            .workspace
            .find_repository(&target.repository_id)
            .map(|r| r.name.clone());
        let target_path = self
            .runtime_snap
            .workspace
            .find_worktree(&target.worktree_id)
            .map(|w| win_display_path(&w.path));

        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        rt.inspect_repo_management(&t_load)
                            .await
                            .map_err(|e| e.to_string())
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                let app_ent = cx.entity().clone();
                let rt_panel = Arc::clone(&app.runtime);
                let panel = cx.new(|cx| {
                    RepoManagementPanel::new(
                        app_ent,
                        rt_panel,
                        target.clone(),
                        target_label.clone(),
                        target_path.clone(),
                        res,
                        window,
                        cx,
                    )
                });
                window.open_dialog(cx, move |dialog, _, cx| {
                    let busy = panel.read(cx).busy;
                    let p_ref = panel.clone();
                    configure_busy_dialog(dialog, 660.0, busy)
                        .title("远程与标签管理")
                        .centered()
                        .child(panel.clone())
                        .footer(
                            DialogFooter::new()
                                .child(
                                    flat_bordered_button(
                                        "rmgmt-footer-refresh",
                                        CONTROL_H_REGULAR,
                                        true,
                                        1200.0,
                                        cx,
                                    )
                                    .gn_disabled(busy)
                                    .label("刷新")
                                    .on_click(
                                        move |_, win, cx| {
                                            p_ref.update(cx, |s, cx| s.reload(win, cx));
                                        },
                                    ),
                                )
                                .child(
                                    flat_bordered_button(
                                        "rmgmt-footer-close",
                                        CONTROL_H_REGULAR,
                                        true,
                                        1200.0,
                                        cx,
                                    )
                                    .gn_disabled(busy)
                                    .label("关闭")
                                    .on_click(|_, w, cx| w.close_dialog(cx)),
                                ),
                        )
                });
            });
        })
        .detach();
    }

    /// 1:1 对齐旧版 `RepositoryTagActionDialog.tsx` (`M4-09`..`M4-11`)
    #[allow(dead_code)]
    pub fn open_repository_tag_action_dialog(
        &mut self,
        target: RepositoryTarget,
        intent: RepositoryTagIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        let t_load = target.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        rt.inspect_repo_management(&t_load)
                            .await
                            .map_err(|e| e.to_string())
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                let app_ent = cx.entity().clone();
                let rt_panel = Arc::clone(&app.runtime);
                let title = intent.title();
                let action_lbl = intent.action_label();
                let destructive = intent.is_destructive();
                let panel = cx.new(|cx| {
                    RepoTagActionPanel::new(
                        app_ent,
                        rt_panel,
                        target.clone(),
                        intent.clone(),
                        res,
                        window,
                        cx,
                    )
                });
                window.open_dialog(cx, move |dialog, _, cx| {
                    let st = panel.read(cx);
                    let busy = st.busy;
                    let can_ok = st.can_submit(cx);
                    let p_sub = panel.clone();
                    let ok_lbl = if busy { "正在执行…" } else { action_lbl };
                    let ok_btn = if destructive {
                        style_rect_button(
                            Button::new("tag-act-ok").custom(danger_strong_button_variant(cx)),
                            CONTROL_H_REGULAR,
                            true,
                            1200.0,
                        )
                    } else {
                        style_rect_button(
                            Button::new("tag-act-ok").custom(primary_button_variant(cx)),
                            CONTROL_H_REGULAR,
                            true,
                            1200.0,
                        )
                    }
                    .gn_disabled(!can_ok)
                    .icon(if destructive {
                        icon_warning()
                    } else {
                        icon_tag()
                    })
                    .label(ok_lbl)
                    .on_click(move |_, win, cx| {
                        p_sub.update(cx, |s, cx| s.submit(win, cx));
                    });

                    configure_busy_dialog(dialog, 480.0, busy)
                        .title(title)
                        .centered()
                        .child(panel.clone())
                        .footer(
                            DialogFooter::new()
                                .child(
                                    flat_bordered_button(
                                        "tag-act-cancel",
                                        CONTROL_H_REGULAR,
                                        true,
                                        1200.0,
                                        cx,
                                    )
                                    .gn_disabled(busy)
                                    .label("取消")
                                    .on_click(|_, w, cx| w.close_dialog(cx)),
                                )
                                .child(ok_btn),
                        )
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

#[cfg(test)]
mod tests {
    use super::{RepositoryTagIntent, pick_default_remote_name, remote_has_multiple_push_urls};
    use gitnest_git::InspectedRemote;

    fn sample_remote(name: &str, push_count: usize) -> InspectedRemote {
        let u1 = format!(
            "{}{}",
            concat!("ht", "tps://", "git", "hub", ".com/acme/"),
            name
        );
        let push_urls: Vec<String> = (0..push_count).map(|ix| format!("{u1}-{ix}.git")).collect();
        InspectedRemote {
            name: name.into(),
            fetch_url: format!("{u1}.git"),
            fetch_urls: vec![format!("{u1}.git")],
            push_url: push_urls.first().cloned().unwrap_or_default(),
            push_urls,
        }
    }

    #[test]
    fn default_remote_and_multi_push_url_guard_match_legacy() {
        assert_eq!(pick_default_remote_name(&[]), "");
        let rems = vec![sample_remote("upstream", 1), sample_remote("origin", 2)];
        assert_eq!(pick_default_remote_name(&rems), "origin");
        assert!(!remote_has_multiple_push_urls(&rems, "upstream"));
        assert!(remote_has_multiple_push_urls(&rems, "origin"));

        let create_intent = RepositoryTagIntent::Create {
            revision: "HEAD".into(),
            subject: "init".into(),
        };
        assert_eq!(create_intent.title(), "从所选提交创建标签");
        assert!(!create_intent.is_destructive());
        let del_intent = RepositoryTagIntent::Delete {
            name: "v1.0.0".into(),
        };
        assert_eq!(del_intent.action_label(), "删除本地标签");
        assert!(del_intent.is_destructive());
    }
}
