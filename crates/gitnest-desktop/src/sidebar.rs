use crate::app::{ActiveMainSurface, GitNestApp};
use crate::icons::{
    icon_branch, icon_file_code, icon_layers, icon_lock, icon_more, icon_refresh, icon_repository,
    icon_sidebar_collapse, icon_sidebar_expand, icon_tag, icon_terminal, icon_undo, icon_worktree,
};
use crate::menu_popover::{gitnest_menu_popover, menu_heading, menu_item, menu_separator};
use crate::theme::GitNestPalette;
use crate::ui_primitives::{
    CONTROL_H_COMPACT, RADIUS_MD, flat_bordered_button, flat_icon_button, viewport_width_px,
};
use gitnest_core::{
    ExternalToolKind, GitNestCommand, RepositoryGroup, RepositoryStatusSnapshot, RepositoryTarget,
    WorkspaceFacetFilter, WorkspaceWorktree,
};
use gpui_kit::component::{
    Icon, IconName, Sizable as _, StyledExt as _,
    input::Input,
    menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem},
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;

impl GitNestApp {
    /// 1:1 还原原版 `WorkspaceSidebar.tsx` + `overlays.css` (`<= 1240px` 自动从 `268px` 收窄为 `244px`)
    pub fn render_workspace_sidebar(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let sidebar_w = if viewport_width_px(window) <= 1240.0 {
            244.0
        } else {
            268.0
        };
        div()
            .id("workspace-sidebar-panel")
            .w(px(sidebar_w))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(p.sidebar)
            .border_r_1()
            .border_color(p.border_soft)
            .child(self.render_sidebar_workspace_switcher(p, cx))
            .child(self.render_sidebar_search_and_filter(p, cx))
            .child(self.render_sidebar_repository_tree(p, cx))
            .child(self.render_sidebar_footer_bar(p, cx))
    }

    fn render_sidebar_workspace_switcher(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let snap = &self.runtime_snap;
        let ws_name = snap.workspace.name.clone();
        let workspaces = snap.catalog.workspaces.clone();
        let active_ws_id = snap.catalog.active_workspace_id.clone();
        let ws_count = workspaces.len().max(1);
        let entity = cx.entity().clone();

        div()
            .id("sidebar-ws-switcher-card")
            .h(px(58.))
            .w_full()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(p.border_soft)
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .id("sidebar-ws-switcher-open")
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_1()
                    .overflow_hidden()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_main_surface(ActiveMainSurface::WorkspaceMatrix, cx);
                    }))
                    .child(
                        div()
                            .w(px(34.))
                            .h(px(34.))
                            .flex_shrink_0()
                            .rounded(px(RADIUS_MD))
                            .bg(p.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.on_accent)
                            .child(icon_layers().with_size(px(20.))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .truncate()
                                    .text_color(p.text)
                                    .child(ws_name),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .truncate()
                                    .text_color(p.muted)
                                    .child(format!("{ws_count} 个 Workspace · 本地持久化")),
                            ),
                    ),
            )
            .child(
                gitnest_menu_popover("sidebar-ws-popover", 232.0, Anchor::TopRight, p)
                    .trigger(
                        flat_icon_button("sidebar-ws-dropdown-btn", CONTROL_H_COMPACT, false, cx)
                            .icon(Icon::new(IconName::ChevronDown).small())
                            .tooltip("切换或管理 Workspace"),
                    )
                    .content(move |_, _, cx| {
                        let pop = cx.entity().downgrade();
                        let p = GitNestPalette::from_cx(cx);
                        let can_delete = workspaces.len() > 1;
                        let (e_new, e_ren, e_del) = (entity.clone(), entity.clone(), entity.clone());
                        let rows = workspaces.iter().enumerate().map(|(ix, candidate)| {
                            let cid = candidate.id.clone();
                            let checked = cid == active_ws_id;
                            let ent = entity.clone();
                            let ic = div()
                                .text_color(if checked { p.accent } else { p.muted })
                                .child(icon_layers().xsmall())
                                .into_any_element();
                            let tr = checked.then(|| {
                                div()
                                    .text_color(p.accent)
                                    .child(Icon::new(IconName::Check).xsmall())
                                    .into_any_element()
                            });
                            menu_item(
                                ("ws-opt", ix),
                                pop.clone(),
                                Some(ic),
                                candidate.name.clone(),
                                tr,
                                checked,
                                false,
                                false,
                                p,
                                move |window, cx| {
                                    ent.update(cx, |app, cx| {
                                        app.switch_workspace(cid.clone(), window, cx);
                                    });
                                },
                            )
                        });

                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(menu_heading("WORKSPACE", p))
                            .children(rows)
                            .child(menu_separator(p))
                            .child(menu_item(
                                "ws-act-new",
                                pop.clone(),
                                Some(Icon::new(IconName::Plus).xsmall().into_any_element()),
                                "新建 Workspace",
                                None,
                                false,
                                false,
                                false,
                                p,
                                move |window, cx| {
                                    e_new.update(cx, |app, cx| app.open_create_workspace_dialog(window, cx));
                                },
                            ))
                            .child(menu_item(
                                "ws-act-rename",
                                pop.clone(),
                                Some(Icon::new(IconName::Settings).xsmall().into_any_element()),
                                "修改显示名称",
                                None,
                                false,
                                false,
                                false,
                                p,
                                move |window, cx| {
                                    e_ren.update(cx, |app, cx| app.open_rename_workspace_dialog(window, cx));
                                },
                            ))
                            .child(menu_item(
                                "ws-act-delete",
                                pop,
                                Some(Icon::new(IconName::TriangleAlert).xsmall().into_any_element()),
                                "删除当前 Workspace",
                                None,
                                false,
                                true,
                                !can_delete,
                                p,
                                move |window, cx| {
                                    e_del.update(cx, |app, cx| app.confirm_delete_active_workspace(window, cx));
                                },
                            ))
                    }),
            )
    }

    fn render_sidebar_search_and_filter(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let only_dirty = self.facet_filter == WorkspaceFacetFilter::Dirty;
        let only_sync = self.facet_filter == WorkspaceFacetFilter::NeedsSync;
        let has_expanded_groups = self
            .runtime_snap
            .workspace
            .groups
            .iter()
            .any(|g| !g.collapsed);
        let entity = cx.entity().clone();

        div()
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div().flex_1().child(
                    Input::new(&self.sidebar_search_input)
                        .h(px(CONTROL_H_COMPACT))
                        .cleanable(true)
                        .prefix(Icon::new(IconName::Search).small()),
                ),
            )
            .child(
                flat_icon_button(
                    "sidebar-filter-more-btn",
                    CONTROL_H_COMPACT,
                    self.facet_filter != WorkspaceFacetFilter::All,
                    cx,
                )
                .bg(p.surface)
                .border_1()
                .border_color(if self.facet_filter != WorkspaceFacetFilter::All {
                    p.accent
                } else {
                    p.border_soft
                })
                .icon(icon_more())
                .tooltip("仓库筛选与分组折叠菜单")
                .dropdown_menu(move |menu, _, _| {
                    let e_dirty = entity.clone();
                    let e_sync = entity.clone();
                    let e_all = entity.clone();
                    let e_grp = entity.clone();
                    menu.item(
                        PopupMenuItem::new(if only_dirty {
                            "显示全部仓库"
                        } else {
                            "仅看变更仓库"
                        })
                        .checked(only_dirty)
                        .icon(icon_file_code().small())
                        .on_click(move |_, _, cx| {
                            e_dirty.update(cx, |app, cx| {
                                app.facet_filter = if only_dirty {
                                    WorkspaceFacetFilter::All
                                } else {
                                    WorkspaceFacetFilter::Dirty
                                };
                                cx.notify();
                            });
                        }),
                    )
                    .item(
                        PopupMenuItem::new("仅看待同步仓库 (↑↓)")
                            .checked(only_sync)
                            .icon(icon_refresh().small())
                            .on_click(move |_, _, cx| {
                                e_sync.update(cx, |app, cx| {
                                    app.facet_filter = WorkspaceFacetFilter::NeedsSync;
                                    cx.notify();
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new("重置筛选条件")
                            .icon(icon_undo().small())
                            .on_click(move |_, _, cx| {
                                e_all.update(cx, |app, cx| {
                                    app.facet_filter = WorkspaceFacetFilter::All;
                                    cx.notify();
                                });
                            }),
                    )
                    .separator()
                    .item(
                        PopupMenuItem::new(if has_expanded_groups {
                            "收起全部分组"
                        } else {
                            "展开全部分组"
                        })
                        .icon(if has_expanded_groups {
                            icon_sidebar_collapse().small()
                        } else {
                            icon_sidebar_expand().small()
                        })
                        .on_click(move |_, _, cx| {
                            e_grp.update(cx, |app, cx| {
                                app.toggle_all_groups_collapsed(has_expanded_groups, cx);
                            });
                        }),
                    )
                }),
            )
    }

    fn render_sidebar_repository_tree(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let snap = &self.runtime_snap;
        let ws = &snap.workspace;
        let query = self
            .sidebar_search_input
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let ws_selected = self.surface == ActiveMainSurface::WorkspaceMatrix;
        let root_collapsed = self.workspace_root_collapsed;
        let dir_label = ws
            .path
            .clone()
            .or_else(|| ws.additional_roots.first().map(|r| r.path.clone()))
            .unwrap_or_else(|| "尚未设置根目录".into());

        let effective_groups: Vec<RepositoryGroup> = if !ws.groups.is_empty() {
            ws.groups.clone()
        } else if !ws.worktrees.is_empty() {
            vec![RepositoryGroup {
                id: "default_root_group".into(),
                name: "仓库列表".into(),
                targets: ws.targets(),
                collapsed: false,
            }]
        } else {
            Vec::new()
        };

        let mut wt_counts: HashMap<String, usize> = HashMap::new();
        for repo in &ws.repositories {
            wt_counts.insert(repo.id.clone(), repo.worktree_ids.len());
        }

        let mut group_sections = Vec::new();
        for grp in effective_groups {
            let mut visible_targets = Vec::new();
            for target in &grp.targets {
                let Some(wt) = ws.find_worktree(&target.worktree_id) else {
                    continue;
                };
                let count = wt_counts.get(&wt.repository_id).copied().unwrap_or(1);
                if matches_sidebar_filter(
                    wt,
                    count,
                    snap.snapshots.get(&target.key()),
                    &query,
                    self.facet_filter,
                ) {
                    visible_targets.push((target.clone(), wt.clone()));
                }
            }
            if visible_targets.is_empty() && !query.is_empty() {
                continue;
            }
            group_sections.push(self.render_sidebar_group_block(grp, visible_targets, p, cx));
        }

        let entity_ws_ctx = cx.entity().clone();
        let can_del_ws = snap.catalog.workspaces.len() > 1;

        div()
            .id("sidebar-repo-tree-scroll")
            .flex_1()
            .w_full()
            .px_2()
            .py_1()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                // Workspace Root Heading (`workspace-root-heading`)
                div()
                    .id("sidebar-ws-root-heading")
                    .w_full()
                    .px_2()
                    .py_1p5()
                    .rounded(px(7.))
                    .bg(if ws_selected {
                        p.accent_soft
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .border_1()
                    .border_color(if ws_selected {
                        p.accent.opacity(0.35)
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .when(!ws_selected, |el| el.hover(|s| s.bg(p.surface_hover)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .context_menu(move |mut menu, _, _| {
                        let e1 = entity_ws_ctx.clone();
                        let e_tapd = entity_ws_ctx.clone();
                        let e2 = entity_ws_ctx.clone();
                        let e3 = entity_ws_ctx.clone();
                        menu = menu
                            .item(
                                PopupMenuItem::new("修改显示名称")
                                    .icon(Icon::new(IconName::Settings).small())
                                    .on_click(move |_, window, cx| {
                                        e1.update(cx, |app, cx| {
                                            app.open_rename_workspace_dialog(window, cx);
                                        });
                                    }),
                            )
                            .item(
                                PopupMenuItem::new("设置 TAPD 关键字...")
                                    .icon(icon_tag().small())
                                    .on_click(move |_, window, cx| {
                                        e_tapd.update(cx, |app, cx| {
                                            app.open_tapd_keyword_dialog(window, cx);
                                        });
                                    }),
                            )
                            .item(
                                PopupMenuItem::new("重新扫描")
                                    .icon(icon_refresh().small())
                                    .on_click(move |_, window, cx| {
                                        e2.update(cx, |app, cx| {
                                            app.rescan_workspace(window, cx);
                                        });
                                    }),
                            );
                        if can_del_ws {
                            menu = menu.separator().item(
                                PopupMenuItem::new("删除 Workspace")
                                    .danger()
                                    .icon(Icon::new(IconName::Delete).small())
                                    .on_click(move |_, window, cx| {
                                        e3.update(cx, |app, cx| {
                                            app.confirm_delete_active_workspace(window, cx);
                                        });
                                    }),
                            );
                        }
                        menu
                    })
                    .child(
                        div()
                            .id("sidebar-ws-root-open")
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_1()
                            .overflow_hidden()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_main_surface(ActiveMainSurface::WorkspaceMatrix, cx);
                            }))
                            .child(
                                div()
                                    .w(px(28.))
                                    .h(px(28.))
                                    .flex_shrink_0()
                                    .rounded(px(RADIUS_MD))
                                    .bg(p.accent_soft)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(p.accent)
                                    .child(Icon::new(IconName::Folder)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .truncate()
                                            .text_color(p.text)
                                            .child(ws.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .font_family("Cascadia Code")
                                            .text_xs()
                                            .truncate()
                                            .text_color(p.muted)
                                            .child(dir_label),
                                    ),
                            ),
                    )
                    .child(
                        flat_icon_button("sidebar-ws-root-collapse", CONTROL_H_COMPACT, false, cx)
                            .icon(if root_collapsed {
                                Icon::new(IconName::ChevronRight).small()
                            } else {
                                Icon::new(IconName::ChevronDown).small()
                            })
                            .tooltip(if root_collapsed {
                                "展开仓库分组列表"
                            } else {
                                "折叠仓库分组列表"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.workspace_root_collapsed = !this.workspace_root_collapsed;
                                cx.notify();
                            })),
                    ),
            )
            .when(!root_collapsed, |el| {
                if group_sections.is_empty() {
                    el.child(
                        div()
                            .p_4()
                            .text_xs()
                            .text_color(p.muted)
                            .child(if query.is_empty() {
                                "尚未发现仓库，点击下方「添加目录」或拖入文件夹即可扫描。"
                            } else {
                                "没有匹配当前筛选条件的仓库。"
                            }),
                    )
                } else {
                    el.children(group_sections)
                }
            })
    }

    fn render_sidebar_group_block(
        &self,
        grp: RepositoryGroup,
        visible_targets: Vec<(RepositoryTarget, WorkspaceWorktree)>,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let gid_toggle = grp.id.clone();
        let gid_ctx = grp.id.clone();
        let gname_ctx = grp.name.clone();
        let collapsed = grp.collapsed;
        let count = visible_targets.len();
        let entity = cx.entity().clone();
        let selected_key = self.current_target().map(|t| t.key());

        let prune = self.runtime_snap.settings.git.prune_on_fetch;
        let preferred_editor = self.preferred_editor_kind();
        let rows: Vec<_> = visible_targets
            .into_iter()
            .enumerate()
            .map(|(ix, (target, wt))| {
                let is_selected = self.surface == ActiveMainSurface::RepositoryWorkbench
                    && selected_key.as_deref() == Some(target.key().as_str());
                let st = self.runtime_snap.snapshots.get(&target.key());
                let repo_name = self
                    .runtime_snap
                    .workspace
                    .find_repository(&wt.repository_id)
                    .map_or_else(|| wt.name.clone(), |r| r.name.clone());
                let display_name = if wt.is_primary {
                    repo_name
                } else {
                    wt.name.clone()
                };
                render_sidebar_repository_row(
                    format!("{}-{ix}", grp.id),
                    display_name,
                    target,
                    wt,
                    st,
                    is_selected,
                    prune,
                    preferred_editor,
                    p,
                    cx,
                )
            })
            .collect();

        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .pl_1()
            .child(
                div()
                    .id(SharedString::from(format!("grp-hdr-{}", grp.id)))
                    .w_full()
                    .px_2()
                    .py_1()
                    .rounded(px(6.))
                    .hover(|s| s.bg(p.surface_hover))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_group_collapsed(gid_toggle.clone(), !collapsed, cx);
                    }))
                    .context_menu(move |menu, _, _| {
                        let e_ren = entity.clone();
                        let e_up = entity.clone();
                        let e_dn = entity.clone();
                        let gid = gid_ctx.clone();
                        let gid_up = gid_ctx.clone();
                        let gid_dn = gid_ctx.clone();
                        let gname = gname_ctx.clone();
                        menu.item(
                            PopupMenuItem::new("重命名分组")
                                .icon(Icon::new(IconName::Settings).small())
                                .on_click(move |_, window, cx| {
                                    e_ren.update(cx, |app, cx| {
                                        app.open_rename_group_dialog(
                                            gid.clone(),
                                            gname.clone(),
                                            window,
                                            cx,
                                        );
                                    });
                                }),
                        )
                        .separator()
                        .item(
                            PopupMenuItem::new("上移分组")
                                .icon(Icon::new(IconName::ArrowUp).small())
                                .on_click(move |_, _, cx| {
                                    e_up.update(cx, |app, cx| {
                                        app.move_group_order(gid_up.clone(), -1, cx);
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new("下移分组")
                                .icon(Icon::new(IconName::ArrowDown).small())
                                .on_click(move |_, _, cx| {
                                    e_dn.update(cx, |app, cx| {
                                        app.move_group_order(gid_dn.clone(), 1, cx);
                                    });
                                }),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .overflow_hidden()
                            .text_xs()
                            .font_semibold()
                            .text_color(p.muted)
                            .child(if collapsed {
                                Icon::new(IconName::ChevronRight).xsmall()
                            } else {
                                Icon::new(IconName::ChevronDown).xsmall()
                            })
                            .child(div().truncate().child(grp.name)),
                    )
                    .child(
                        div()
                            .px_1p5()
                            .rounded(px(999.))
                            .bg(p.surface_2)
                            .text_xs()
                            .text_color(p.muted)
                            .child(format!("{count}")),
                    ),
            )
            .when(!collapsed, |el| el.children(rows))
    }

    fn render_sidebar_footer_bar(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .px_3()
            .py_2p5()
            .border_t_1()
            .border_color(p.border_soft)
            .flex()
            .items_center()
            .gap_1p5()
            .child(
                div().flex_1().child(
                    flat_bordered_button(
                        "sidebar-footer-add-dir",
                        CONTROL_H_COMPACT,
                        true,
                        1200.0,
                        cx,
                    )
                    .w_full()
                    .icon(IconName::Plus)
                    .label("添加目录")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.pick_and_add_directory(window, cx);
                    })),
                ),
            )
            .child(
                flat_icon_button("sidebar-footer-rescan", CONTROL_H_COMPACT, false, cx)
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface_2)
                    .icon(icon_refresh())
                    .tooltip("重新扫描 Workspace")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.rescan_workspace(window, cx);
                    })),
            )
    }
}

#[allow(clippy::too_many_arguments)]
fn render_sidebar_repository_row(
    row_id: String,
    display_name: String,
    target: RepositoryTarget,
    wt: WorkspaceWorktree,
    snap: Option<&RepositoryStatusSnapshot>,
    selected: bool,
    prune: bool,
    preferred_editor: ExternalToolKind,
    p: GitNestPalette,
    cx: &mut Context<GitNestApp>,
) -> impl IntoElement + use<> {
    let branch = snap
        .and_then(|s| s.branch.clone())
        .or_else(|| wt.branch.clone())
        .unwrap_or_else(|| "detached".into());
    let (badge_bg, badge_fg, status_text) = sidebar_row_tone_and_status(snap, p);

    let t_click = target.clone();
    let t_ctx = target;
    let wt_path = wt.path.clone();
    let name_ctx = display_name.clone();
    let is_primary = wt.is_primary;
    let is_locked = wt.is_locked;
    let entity = cx.entity().clone();

    div()
        .id(SharedString::from(format!("sb-row-{row_id}")))
        .w_full()
        .px_2()
        .py_1p5()
        .rounded(px(7.))
        .bg(if selected {
            p.accent_soft
        } else {
            gpui_kit::transparent_black()
        })
        .border_1()
        .border_color(if selected {
            p.accent.opacity(0.45)
        } else {
            gpui_kit::transparent_black()
        })
        .when(!selected, |el| el.hover(|s| s.bg(p.surface_hover)))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_2()
        .on_click(cx.listener(move |this, _, window, cx| {
            this.activate_repository_target(t_click.clone(), window, cx);
        }))
        .context_menu(move |menu, _, _| {
            build_sidebar_row_context_menu(
                menu,
                entity.clone(),
                t_ctx.clone(),
                name_ctx.clone(),
                wt_path.clone(),
                prune,
                preferred_editor,
            )
        })
        .child(
            div()
                .w(px(28.))
                .h(px(28.))
                .flex_shrink_0()
                .rounded(px(RADIUS_MD))
                .bg(badge_bg)
                .flex()
                .items_center()
                .justify_center()
                .text_color(badge_fg)
                .child(if is_primary {
                    icon_repository()
                } else {
                    icon_worktree()
                }),
        )
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .truncate()
                                .text_color(p.text)
                                .child(display_name),
                        )
                        .when(is_locked, |el| el.child(icon_lock().xsmall())),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .font_family("Cascadia Code")
                        .text_xs()
                        .text_color(p.muted)
                        .child(icon_branch().xsmall())
                        .child(div().truncate().child(branch)),
                ),
        )
        .when_some(status_text, |el, txt| {
            el.child(
                div()
                    .px_1()
                    .flex_shrink_0()
                    .text_xs()
                    .font_semibold()
                    .text_color(badge_fg)
                    .child(txt),
            )
        })
}

fn sidebar_row_tone_and_status(
    snap: Option<&RepositoryStatusSnapshot>,
    p: GitNestPalette,
) -> (Hsla, Hsla, Option<String>) {
    let Some(s) = snap else {
        return (p.surface_2, p.muted, None);
    };
    if s.conflicted > 0 || s.error.is_some() {
        return (p.red_soft, p.red, Some(format!("冲突 {}", s.conflicted.max(1))));
    }
    let changes = s.total_changes();
    if changes > 0 {
        return (p.yellow_soft, p.yellow, Some(format!("M {changes}")));
    }
    if s.ahead > 0 || s.behind > 0 {
        let sync = match (s.ahead > 0, s.behind > 0) {
            (true, true) => format!("↑{}↓{}", s.ahead, s.behind),
            (true, false) => format!("↑{}", s.ahead),
            (false, true) => format!("↓{}", s.behind),
            (false, false) => String::new(),
        };
        return (p.blue_soft, p.blue, Some(sync));
    }
    (p.green_soft, p.green, None)
}

fn build_sidebar_row_context_menu(
    menu: PopupMenu,
    entity: Entity<GitNestApp>,
    target: RepositoryTarget,
    repo_name: String,
    wt_path: String,
    prune: bool,
    preferred_editor: ExternalToolKind,
) -> PopupMenu {
    let e1 = entity.clone();
    let e2 = entity.clone();
    let e3 = entity.clone();
    let e4 = entity.clone();
    let e5 = entity.clone();
    let e6 = entity.clone();
    let e7 = entity.clone();
    let e8 = entity;

    let tf = target.clone();
    let tp = target.clone();
    let tpu = target.clone();
    let repo_id_wt = target.repository_id.clone();
    let repo_id_rm = target.repository_id;

    let p_code = wt_path.clone();
    let p_term = wt_path.clone();
    let p_exp = wt_path;

    menu.item(
        PopupMenuItem::new(format!("在 {} 中打开", preferred_editor.label()))
            .icon(icon_file_code().small())
            .on_click(move |_, window, cx| {
                e1.update(cx, |app, cx| {
                    app.launch_external_tool(preferred_editor, &p_code, window, cx);
                });
            }),
    )
    .item(
        PopupMenuItem::new("在外部终端中打开")
            .icon(icon_terminal().small())
            .on_click(move |_, window, cx| {
                e2.update(cx, |app, cx| {
                    app.launch_preferred_terminal(&p_term, window, cx);
                });
            }),
    )
    .item(
        PopupMenuItem::new("在资源管理器中显示")
            .icon(Icon::new(IconName::FolderOpen).small())
            .on_click(move |_, window, cx| {
                e3.update(cx, |app, cx| {
                    app.launch_external_tool(ExternalToolKind::Explorer, &p_exp, window, cx);
                });
            }),
    )
    .separator()
    .item(
        PopupMenuItem::new("Fetch 更新远程引用")
            .icon(icon_refresh().small())
            .on_click(move |_, window, cx| {
                e4.update(cx, |app, cx| {
                    app.request_command_with_preflight(
                        GitNestCommand::BatchFetch {
                            targets: vec![tf.clone()],
                            remote: None,
                            prune,
                        },
                        window,
                        cx,
                    );
                });
            }),
    )
    .item(
        PopupMenuItem::new("Pull 快进更新 (--ff-only)")
            .icon(Icon::new(IconName::ArrowDown).small())
            .on_click(move |_, window, cx| {
                e5.update(cx, |app, cx| {
                    app.request_command_with_preflight(
                        GitNestCommand::BatchPullFfOnly {
                            targets: vec![tp.clone()],
                        },
                        window,
                        cx,
                    );
                });
            }),
    )
    .item(
        PopupMenuItem::new("Push 推送当前分支")
            .icon(Icon::new(IconName::ArrowUp).small())
            .on_click(move |_, window, cx| {
                e6.update(cx, |app, cx| {
                    app.request_command_with_preflight(
                        GitNestCommand::BatchPush {
                            targets: vec![tpu.clone()],
                            remote: None,
                            force_with_lease: false,
                        },
                        window,
                        cx,
                    );
                });
            }),
    )
    .item(
        PopupMenuItem::new("新建关联 Worktree...")
            .icon(icon_worktree().small())
            .on_click(move |_, window, cx| {
                e7.update(cx, |app, cx| {
                    app.open_create_worktree_dialog(repo_id_wt.clone(), window, cx);
                });
            }),
    )
    .separator()
    .item(
        PopupMenuItem::new("移出 Workspace")
            .danger()
            .icon(Icon::new(IconName::Delete).small())
            .on_click(move |_, window, cx| {
                e8.update(cx, |app, cx| {
                    app.confirm_remove_repository(
                        repo_id_rm.clone(),
                        repo_name.clone(),
                        window,
                        cx,
                    );
                });
            }),
    )
}

pub fn matches_sidebar_filter(
    wt: &WorkspaceWorktree,
    repo_worktree_count: usize,
    snap: Option<&RepositoryStatusSnapshot>,
    query_lower: &str,
    facet: WorkspaceFacetFilter,
) -> bool {
    let facet_ok = match facet {
        WorkspaceFacetFilter::All => true,
        WorkspaceFacetFilter::Dirty => snap.is_some_and(RepositoryStatusSnapshot::is_dirty),
        WorkspaceFacetFilter::NeedsSync => snap.is_some_and(RepositoryStatusSnapshot::needs_sync),
        WorkspaceFacetFilter::Conflicted => snap.is_some_and(|s| s.conflicted > 0),
        WorkspaceFacetFilter::LinkedWorktrees => repo_worktree_count > 1 || !wt.is_primary,
    };
    if !facet_ok {
        return false;
    }
    if query_lower.is_empty() {
        return true;
    }
    let branch = snap
        .and_then(|s| s.branch.as_deref())
        .or(wt.branch.as_deref())
        .unwrap_or("");
    wt.name.to_lowercase().contains(query_lower)
        || wt.path.to_lowercase().contains(query_lower)
        || branch.to_lowercase().contains(query_lower)
}

pub fn count_facets(
    targets: &[RepositoryTarget],
    worktree_counts: &HashMap<String, usize>,
    snapshots: &HashMap<String, RepositoryStatusSnapshot>,
) -> (usize, usize, usize, usize, usize) {
    let total = targets.len();
    let mut dirty = 0;
    let mut sync = 0;
    let mut conflict = 0;
    let mut multi_wt = 0;
    for t in targets {
        if worktree_counts.get(&t.repository_id).copied().unwrap_or(1) > 1 {
            multi_wt += 1;
        }
        if let Some(s) = snapshots.get(&t.key()) {
            if s.is_dirty() {
                dirty += 1;
            }
            if s.needs_sync() {
                sync += 1;
            }
            if s.conflicted > 0 {
                conflict += 1;
            }
        }
    }
    (total, dirty, sync, conflict, multi_wt)
}
