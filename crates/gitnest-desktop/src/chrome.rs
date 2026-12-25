use crate::app::{ActiveMainSurface, GitNestApp, SettingsSection};
use crate::icons::{
    icon_check, icon_grid, icon_layers, icon_operations, icon_refresh, icon_repository,
    icon_sidebar_collapse, icon_sidebar_expand, icon_sparkles, icon_tag, icon_terminal,
};
use crate::theme::GitNestPalette;
use crate::ui_primitives::{
    CONTROL_H_COMPACT, CONTROL_H_REGULAR, RADIUS_MD, flat_ghost_variant, style_rect_button,
    viewport_width_px,
};
use gitnest_core::MonitorMode;
use gpui_kit::component::{
    Disableable as _, Icon, IconName, Sizable as _, StyledExt as _, TitleBar,
    badge::Badge,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    menu::{DropdownMenu as _, PopupMenuItem},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

impl GitNestApp {
    /// 1:1 还原原版 `AppTitlebar.tsx` + `shell.css` + `responsive.css` (`<= 1140px` 隐藏 `.build-pill`)
    pub fn render_title_bar(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let vw = viewport_width_px(window);
        let entity_file = cx.entity().clone();
        let entity_help = cx.entity().clone();
        let current_target = self.current_target();
        let brand_title = self
            .debug_bridge
            .as_ref()
            .map(|b| b.window_title.clone())
            .unwrap_or_else(|| "GitNest".to_string());
        let search_w = if vw <= 920.0 {
            210.0
        } else if vw <= 1140.0 {
            264.0
        } else {
            314.0
        };

        TitleBar::new().child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .w_full()
                .h_full()
                .pr_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .pr_2()
                                .child(
                                    div()
                                        .w(px(26.))
                                        .h(px(26.))
                                        .rounded(px(RADIUS_MD))
                                        .bg(p.accent)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_color(p.on_accent)
                                        .child(icon_layers().with_size(px(15.))),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .text_color(p.text)
                                        .child(brand_title),
                                )
                                .when(vw > 1140.0, |el| {
                                    el.child(
                                        div()
                                            .h(px(20.))
                                            .px_2()
                                            .rounded(px(999.))
                                            .bg(p.accent_soft)
                                            .flex()
                                            .items_center()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(p.accent)
                                            .child("v0.0.3"),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    style_rect_button(
                                        Button::new("titlebar-menu-file"),
                                        CONTROL_H_COMPACT,
                                        true,
                                        vw,
                                    )
                                    .min_w(px(44.))
                                    .px_2()
                                    .text_sm()
                                    .custom(flat_ghost_variant(cx, p.muted))
                                    .label("文件")
                                    .dropdown_menu(move |mut menu, _, _| {
                                        let e1 = entity_file.clone();
                                        let e2 = entity_file.clone();
                                        let e3 = entity_file.clone();
                                        let e4 = entity_file.clone();
                                        let tgt = current_target.clone();
                                        menu = menu
                                            .item(
                                                PopupMenuItem::new("新建 Workspace")
                                                    .icon(Icon::new(IconName::Plus).small())
                                                    .on_click(move |_, window, cx| {
                                                        e1.update(cx, |app, cx| {
                                                            app.open_create_workspace_dialog(
                                                                window, cx,
                                                            );
                                                        });
                                                    }),
                                            )
                                            .item(
                                                PopupMenuItem::new("添加目录到当前 Workspace")
                                                    .icon(Icon::new(IconName::FolderOpen).small())
                                                    .on_click(move |_, window, cx| {
                                                        e2.update(cx, |app, cx| {
                                                            app.pick_and_add_directory(window, cx);
                                                        });
                                                    }),
                                            )
                                            .separator()
                                            .item(
                                                PopupMenuItem::new("克隆 / 初始化新仓库...")
                                                    .icon(icon_repository().small())
                                                    .on_click(move |_, window, cx| {
                                                        e3.update(cx, |app, cx| {
                                                            app.open_clone_or_init_dialog(window, cx);
                                                        });
                                                    }),
                                            );
                                        if let Some(t) = tgt {
                                            menu = menu.item(
                                                PopupMenuItem::new("当前仓库远端与标签管理...")
                                                    .icon(icon_tag().small())
                                                    .on_click(move |_, window, cx| {
                                                        let t_open = t.clone();
                                                        e4.update(cx, |app, cx| {
                                                            app.open_repository_management_dialog(
                                                                t_open, window, cx,
                                                            );
                                                        });
                                                    }),
                                            );
                                        }
                                        menu
                                    }),
                                )
                                .child(
                                    style_rect_button(
                                        Button::new("titlebar-menu-help"),
                                        CONTROL_H_COMPACT,
                                        true,
                                        vw,
                                    )
                                    .min_w(px(44.))
                                    .px_2()
                                    .text_sm()
                                    .custom(flat_ghost_variant(cx, p.muted))
                                    .label("帮助")
                                    .dropdown_menu(move |menu, _, _| {
                                        let e1 = entity_help.clone();
                                        let e2 = entity_help.clone();
                                        menu.item(
                                            PopupMenuItem::new("快捷键与命令面板")
                                                .icon(Icon::new(IconName::Search).small())
                                                .on_click(move |_, window, cx| {
                                                    e1.update(cx, |app, cx| {
                                                        app.open_quick_jump_dialog(window, cx);
                                                    });
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("反馈问题")
                                                .icon(Icon::new(IconName::ExternalLink).small())
                                                .on_click(|_, _, _| {
                                                    let _ =
                                                        gitnest_runtime::ExternalToolLauncher::open_url(
                                                            "https://github.com/juneszh/GitNest/issues",
                                                        );
                                                }),
                                        )
                                        .separator()
                                        .item(
                                            PopupMenuItem::new("版本 v0.0.3")
                                                .icon(icon_sparkles().small())
                                                .on_click(move |_, window, cx| {
                                                    e2.update(cx, |app, cx| {
                                                        app.open_version_about_dialog(window, cx);
                                                    });
                                                }),
                                        )
                                    }),
                                ),
                        ),
                )
                .child(
                    div()
                        .id("titlebar-global-search")
                        .w(px(search_w))
                        .h(px(32.))
                        .px_2()
                        .rounded(px(RADIUS_MD))
                        .bg(p.surface_2)
                        .border_1()
                        .border_color(p.border_soft)
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_quick_jump_dialog(window, cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .overflow_hidden()
                                .text_sm()
                                .text_color(p.muted)
                                .child(Icon::new(IconName::Search).with_size(px(15.)))
                                .child(div().truncate().child("搜索仓库、变更文件、分支或命令")),
                        )
                        .child(
                            div()
                                .h(px(22.))
                                .px_1p5()
                                .flex_shrink_0()
                                .rounded(px(4.))
                                .bg(p.surface)
                                .border_1()
                                .border_color(p.border)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .text_color(p.muted)
                                .child("Ctrl K"),
                        ),
                ),
        )
    }

    /// 1:1 还原原版 `ActivityRail.tsx` + `shell.css`：
    /// 48px 纵向主导航栏，36×36 按钮热区 + 20px 标准导航图标（未激活 `p.muted`，激活 `p.accent` + `p.accent_soft`）
    pub fn render_activity_rail(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let full_page = self.surface.is_full_page();
        let sidebar_hidden = self.sidebar_collapsed || full_page;
        let ws_active = matches!(
            self.surface,
            ActiveMainSurface::WorkspaceMatrix | ActiveMainSurface::RepositoryWorkbench
        );
        let ops_active = self.surface == ActiveMainSurface::Operations;
        let settings_active = self.surface == ActiveMainSurface::Settings;
        let active_ops_count = self
            .runtime_snap
            .operations
            .iter()
            .filter(|op| op.state.is_active() && !op.background)
            .count();
        let selected_wt_path = self
            .current_target()
            .and_then(|t| self.runtime_snap.workspace.find_worktree(&t.worktree_id))
            .map(|w| w.path.clone())
            .or_else(|| self.runtime_snap.workspace.path.clone());
        let is_dark = p.canvas.l < 0.5;

        div()
            .id("activity-rail")
            .w(px(48.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .items_center()
            .py_2()
            .gap_2()
            .bg(p.rail)
            .border_r_1()
            .border_color(p.border_soft)
            .child(rail_icon_slot(
                "rail-toggle-sidebar",
                if sidebar_hidden {
                    icon_sidebar_expand()
                } else {
                    icon_sidebar_collapse()
                },
                false,
                full_page,
                if sidebar_hidden {
                    "展开仓库目录 (Ctrl+B)"
                } else {
                    "折叠仓库目录 (Ctrl+B)"
                },
                p,
                cx,
                cx.listener(|this, _, _, cx| {
                    this.toggle_sidebar_collapsed(cx);
                }),
            ))
            .child(div().w(px(32.)).h(px(1.)).mb_1().bg(p.border_soft))
            .child(rail_icon_slot(
                "rail-nav-workspace",
                icon_grid(),
                ws_active,
                false,
                "Workspace 总览",
                p,
                cx,
                cx.listener(|this, _, _, cx| {
                    this.set_main_surface(ActiveMainSurface::WorkspaceMatrix, cx);
                }),
            ))
            .child(
                Badge::new()
                    .count(active_ops_count)
                    .small()
                    .child(rail_icon_slot(
                        "rail-nav-operations",
                        icon_operations(),
                        ops_active,
                        false,
                        "操作中心",
                        p,
                        cx,
                        cx.listener(|this, _, _, cx| {
                            this.set_main_surface(ActiveMainSurface::Operations, cx);
                        }),
                    )),
            )
            .child(rail_icon_slot(
                "rail-open-search",
                IconName::Search.into(),
                false,
                false,
                "全局搜索 (Ctrl+K)",
                p,
                cx,
                cx.listener(|this, _, window, cx| {
                    this.open_quick_jump_dialog(window, cx);
                }),
            ))
            .child(div().flex_1())
            .child({
                let term_dir = selected_wt_path.clone();
                let disabled = term_dir.is_none();
                rail_icon_slot(
                    "rail-open-terminal",
                    icon_terminal(),
                    false,
                    disabled,
                    if disabled {
                        "请先选择仓库或设置根目录"
                    } else {
                        "打开外部终端"
                    },
                    p,
                    cx,
                    cx.listener(move |this, _, window, cx| {
                        if let Some(dir) = &term_dir {
                            this.launch_preferred_terminal(dir, window, cx);
                        }
                    }),
                )
            })
            .child(rail_icon_slot(
                "rail-toggle-theme",
                if is_dark {
                    IconName::Sun.into()
                } else {
                    IconName::Moon.into()
                },
                false,
                false,
                if is_dark {
                    "切换浅色主题"
                } else {
                    "切换深色主题"
                },
                p,
                cx,
                cx.listener(|this, _, _, cx| {
                    this.toggle_theme_polarity(cx);
                }),
            ))
            .child(rail_icon_slot(
                "rail-nav-settings",
                IconName::Settings.into(),
                settings_active,
                false,
                "设置",
                p,
                cx,
                cx.listener(|this, _, _, cx| {
                    this.navigate_to_settings_section(SettingsSection::General, cx);
                }),
            ))
    }

    /// 1:1 还原原版 `StatusBar.tsx` + `overlays.css` (`<= 1240px` 隐藏首尾两段文案避免挤压裁切)
    pub fn render_status_bar(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let wide = viewport_width_px(window) > 1240.0;
        let snap = &self.runtime_snap;
        let active_ops = snap
            .operations
            .iter()
            .filter(|op| op.state.is_active() && !op.background)
            .count();
        let dirty_repos = snap
            .workspace
            .targets()
            .iter()
            .filter(|t| {
                snap.snapshots
                    .get(&t.key())
                    .is_some_and(|s| s.total_changes() > 0)
            })
            .count();
        let git_label = snap
            .git_version
            .as_deref()
            .map(|v| format!("Git {v}"))
            .unwrap_or_else(|| "正在检测 Git…".to_string());
        let ws_summary = format!(
            "{} 个仓库 · {} 个 Worktree · {} 个有变更",
            snap.workspace.repositories.len(),
            snap.workspace.worktrees.len(),
            dirty_repos
        );
        let (monitor_text, is_warn) = if active_ops > 0 {
            (format!("{active_ops} 个后台操作"), false)
        } else {
            match snap.monitor.mode {
                MonitorMode::Watching => ("文件监听中".to_string(), false),
                MonitorMode::Polling => ("低频轮询".to_string(), true),
                MonitorMode::Inactive => ("监听未启动".to_string(), false),
            }
        };

        div()
            .id("app-status-bar")
            .h(px(24.))
            .w_full()
            .px_3()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .bg(p.titlebar)
            .border_t_1()
            .border_color(p.border_soft)
            .text_xs()
            .text_color(p.muted)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .when(wide, |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(div().text_color(p.green).child(icon_check().xsmall()))
                                .child("GitNest 已就绪"),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(icon_repository().xsmall())
                            .child(git_label),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(icon_layers().xsmall())
                            .child(ws_summary),
                    )
                    .child(
                        div()
                            .id("status-bar-ops-trigger")
                            .flex()
                            .items_center()
                            .gap_1()
                            .cursor_pointer()
                            .text_color(if is_warn {
                                p.yellow
                            } else if active_ops > 0 {
                                p.accent
                            } else {
                                p.muted
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_main_surface(ActiveMainSurface::Operations, cx);
                            }))
                            .child(if is_warn {
                                Icon::new(IconName::TriangleAlert).xsmall()
                            } else if active_ops > 0 {
                                icon_refresh().xsmall()
                            } else {
                                icon_operations().xsmall()
                            })
                            .child(monitor_text),
                    ),
            )
            .when(wide, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().text_color(p.muted).child("v0.0.3")),
                )
            })
    }
}

#[allow(clippy::too_many_arguments)]
fn rail_icon_slot(
    id: &'static str,
    icon: Icon,
    active: bool,
    disabled: bool,
    tooltip: &'static str,
    p: GitNestPalette,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let fg = if active { p.accent } else { p.muted };
    let bg = if active {
        p.accent_soft
    } else {
        transparent_black()
    };

    div()
        .relative()
        .w(px(CONTROL_H_REGULAR))
        .h(px(CONTROL_H_REGULAR))
        .flex()
        .items_center()
        .justify_center()
        .when(active, |el| {
            el.child(
                div()
                    .absolute()
                    .left(px(-6.))
                    .top(px(8.))
                    .w(px(3.))
                    .h(px(20.))
                    .rounded_r(px(2.))
                    .bg(p.accent),
            )
        })
        .child(
            Button::new(id)
                .w(px(CONTROL_H_REGULAR))
                .h(px(CONTROL_H_REGULAR))
                .p(px(0.))
                .rounded(px(RADIUS_MD))
                .custom(
                    ButtonCustomVariant::new(cx)
                        .color(bg)
                        .foreground(fg)
                        .hover_foreground(fg)
                        .hover(bg)
                        .active(p.surface_3),
                )
                .when(active, |b| b.bg(p.accent_soft))
                .disabled(disabled)
                .icon(icon.with_size(px(20.)))
                .tooltip(tooltip)
                .on_click(on_click),
        )
}
