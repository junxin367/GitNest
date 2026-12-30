use crate::app::{ActiveMainSurface, GitNestApp, SettingsSection};
use crate::context_menu::{GnContextMenuExt as _, GnMenuItem};
use crate::icons::{
    icon_activity, icon_check, icon_close, icon_external, icon_grid, icon_layers, icon_maximize,
    icon_minimize, icon_moon, icon_operations, icon_plus, icon_refresh, icon_repository,
    icon_restore, icon_search, icon_settings, icon_sidebar_collapse, icon_sidebar_expand,
    icon_sparkles, icon_sun, icon_terminal, icon_warning,
};
use crate::menu_popover::{MENU_SURFACE_WIDTH_PX, gn_dropdown_popover, menu_item, menu_separator};
use crate::theme::{
    GitNestPalette, THEME_PRESETS, is_theme_preset_active, parse_hex_rgb,
    resolve_effective_is_light, rgb_to_hsla,
};
use crate::ui_primitives::{
    CONTROL_H_COMPACT, CONTROL_H_REGULAR, RADIUS_MD, RADIUS_SM, toggle_window_maximize,
    viewport_width_px,
};
use gitnest_core::{MonitorMode, ThemePolarity};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    Disableable as _, FocusableExt as _, Icon, Sizable as _, StyledExt as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    tooltip::Tooltip,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub const GITNEST_ISSUES_NEW_URL: &str =
    concat!("https://", "github", ".com/junxin367/GitNest/issues/new");

impl GitNestApp {
    /// 1:1 还原旧版 `AppTitlebar.tsx` + `shell.css` + `responsive.css` (`<= 1140px` 隐藏 `.build-pill`，`<= 1240px` 隐藏 `.titlebar-runtime`)
    pub fn render_title_bar(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let vw = viewport_width_px(window);
        let entity_file = cx.entity().clone();
        let entity_help = cx.entity().clone();
        let app_version = self.app_version();
        let version_pill = format!("v{app_version}");
        let version_menu_label = format!("版本 v{app_version}");
        let search_open = self.global_search_open;
        let runtime_ready = self.runtime_ready;
        let is_maximized = window.is_maximized();
        let search_w = (vw * 0.36).clamp(220.0, 314.0);

        // 自定义 35px 顶栏容器：仅在品牌区与空白拖拽区标记 `WindowControlArea::Drag`，
        // 防止外层 `HTCAPTION` 吞掉菜单、全局搜索框与右上角最小化/最大化/关闭按钮的单击事件和手型光标。
        div()
            .h(px(CONTROL_H_REGULAR))
            .w_full()
            .flex_shrink_0()
            .bg(p.titlebar)
            .border_b_1()
            .border_color(p.border_soft)
            .child(
                div()
                    .id("app-titlebar")
                    .test_support()
                    .flex()
                    .items_center()
                    .w_full()
                    .h_full()
                    .min_w_0()
                    .child(render_titlebar_brand(&version_pill, vw > 1140.0, p))
                    .child(render_titlebar_menus(
                        entity_file,
                        entity_help,
                        version_menu_label,
                        p,
                        cx,
                    ))
                    .child(
                        div()
                            .id("titlebar-drag-spacer")
                            .window_control_area(WindowControlArea::Drag)
                            .flex_1()
                            .h_full()
                            .min_w(px(16.)),
                    )
                    .when(!runtime_ready && vw > 1240.0, |el| {
                        el.child(
                            div()
                                .id("titlebar-runtime-status")
                                .test_support()
                                .role(Role::Status)
                                .aria_label("运行时信息")
                                .px_3()
                                .font_family("Cascadia Code")
                                .text_xs()
                                .text_color(p.muted)
                                .truncate()
                                .child("正在连接本地服务…"),
                        )
                    })
                    .child(render_titlebar_search_trigger(
                        search_w,
                        search_open,
                        p,
                        cx.listener(|this, _, window, cx| {
                            this.open_global_search(window, cx);
                        }),
                    ))
                    .child(render_titlebar_window_controls(
                        is_maximized,
                        p,
                        cx.listener(|this, _, window, cx| {
                            this.request_close_main_window(window, cx);
                        }),
                    )),
            )
    }

    /// 1:1 还原旧版 `ActivityRail.tsx` + `shell.css` + `overlays.css`：
    /// 宽屏 52px / `<= 1240px` 48px，按钮 35×35，图标 20px，无代码分析项、无操作中心角标、无左侧额外竖条
    pub fn render_activity_rail(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let vw = viewport_width_px(window);
        let rail_w = if vw <= 1240.0 { 48.0 } else { 52.0 };
        let full_page = self.surface.is_full_page();
        let sidebar_hidden = self.sidebar_collapsed || full_page;
        let ws_active = matches!(
            self.surface,
            ActiveMainSurface::WorkspaceMatrix | ActiveMainSurface::RepositoryWorkbench
        );
        let ops_active = self.surface == ActiveMainSurface::Operations;
        let settings_active = self.surface == ActiveMainSurface::Settings;
        let search_open = self.global_search_open;

        let selected_wt_dir = self
            .current_target()
            .and_then(|t| self.runtime_snap.workspace.find_worktree(&t.worktree_id))
            .filter(|w| !w.is_bare)
            .map(|w| w.path.clone());
        let resolved_terminal = self.resolve_default_terminal();
        let terminal_disabled = selected_wt_dir.is_none()
            || self.terminal_detecting
            || self.terminal_launching
            || resolved_terminal.is_none();
        let terminal_tooltip: SharedString = if let Some(kind) = resolved_terminal {
            format!("使用 {} 打开当前 Worktree", kind.label()).into()
        } else if self.terminal_detecting {
            "正在检测外部终端".into()
        } else {
            "未检测到支持的外部终端".into()
        };

        let is_light = resolve_effective_is_light(
            self.runtime_snap.settings.appearance.theme,
            self.runtime_snap
                .settings
                .appearance
                .background_color
                .as_deref(),
        );
        let is_dark = !is_light;
        let sidebar_label = if sidebar_hidden {
            "展开仓库目录"
        } else {
            "折叠仓库目录"
        };
        let sidebar_tooltip = (!full_page).then(|| SharedString::from(sidebar_label));
        let theme_label = if is_dark {
            "切换浅色主题"
        } else {
            "切换深色主题"
        };

        div()
            .id("activity-rail")
            .test_support()
            .role(Role::Navigation)
            .aria_label("主导航")
            .w(px(rail_w))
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
                sidebar_label,
                false,
                full_page,
                sidebar_tooltip,
                p,
                cx,
                cx.listener(|this, _, _, cx| {
                    this.toggle_sidebar_collapsed(cx);
                }),
            ))
            .child(
                div()
                    .w(px(rail_w - 12.0))
                    .h(px(1.))
                    .mb_1()
                    .bg(p.border_soft),
            )
            .child(rail_icon_slot(
                "rail-nav-workspace",
                icon_grid(),
                "Workspace 总览",
                ws_active,
                false,
                Some("Workspace 总览".into()),
                p,
                cx,
                cx.listener(|this, _, _, cx| {
                    this.set_main_surface(ActiveMainSurface::WorkspaceMatrix, cx);
                }),
            ))
            .child(rail_icon_slot(
                "rail-nav-operations",
                icon_operations(),
                "操作中心",
                ops_active,
                false,
                Some("操作中心".into()),
                p,
                cx,
                cx.listener(|this, _, _, cx| {
                    this.set_main_surface(ActiveMainSurface::Operations, cx);
                }),
            ))
            .child(rail_icon_slot(
                "rail-open-search",
                icon_search(),
                "全局搜索",
                search_open,
                false,
                Some("全局搜索".into()),
                p,
                cx,
                cx.listener(|this, _, window, cx| {
                    this.open_global_search(window, cx);
                }),
            ))
            .child(div().flex_1())
            .child({
                let term_dir = selected_wt_dir;
                rail_icon_slot(
                    "rail-open-terminal",
                    icon_terminal(),
                    "打开终端",
                    false,
                    terminal_disabled,
                    Some(terminal_tooltip),
                    p,
                    cx,
                    cx.listener(move |this, _, window, cx| {
                        if let (Some(dir), Some(kind)) = (&term_dir, resolved_terminal) {
                            this.launch_external_tool(kind, dir, window, cx);
                        }
                    }),
                )
            })
            .child(self.render_rail_theme_slot(is_dark, theme_label, p, cx))
            .child(rail_icon_slot(
                "rail-nav-settings",
                icon_settings(),
                "设置",
                settings_active,
                false,
                Some("设置".into()),
                p,
                cx,
                cx.listener(|this, _, _, cx| {
                    this.set_main_surface(ActiveMainSurface::Settings, cx);
                }),
            ))
    }

    /// 1:1 还原旧版 `StatusBar.tsx` + `operation-center.css` + `overlays.css:948-950` (`<= 1240px` 隐藏首尾两段)
    pub fn render_status_bar(
        &self,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(_cx);
        let wide = viewport_width_px(window) > 1240.0;
        let snap = &self.runtime_snap;
        let active_ops = snap
            .operations
            .iter()
            .filter(|op| op.state.is_active())
            .count();
        let changed_repos = snap
            .snapshots
            .values()
            .filter(|s| s.staged + s.unstaged + s.untracked + s.conflicted > 0)
            .count();

        let git_has_error = snap.git_error.is_some();
        let git_label = if git_has_error {
            "Git 不可用".to_string()
        } else if let Some(v) = snap.git_version.as_deref() {
            format!("Git {v}")
        } else {
            "正在检测 Git…".to_string()
        };

        let is_scanning = self.workspace_busy_op == Some("scanning");
        let ws_summary = if self.workspace_busy_op == Some("switching") {
            "正在切换 Workspace…".to_string()
        } else if is_scanning {
            "正在扫描 Workspace…".to_string()
        } else if !self.workspace_restored {
            "正在恢复 Workspace…".to_string()
        } else {
            format!(
                "{} 个仓库 · {} 个 Worktree · {} 个有变更",
                snap.workspace.repositories.len(),
                snap.workspace.worktrees.len(),
                changed_repos
            )
        };

        let is_polling = snap.monitor.mode == MonitorMode::Polling;
        let monitor_text = if active_ops > 0 {
            format!("{active_ops} 个后台操作")
        } else {
            match snap.monitor.mode {
                MonitorMode::Watching => "文件监听中".to_string(),
                MonitorMode::Polling => "低频轮询".to_string(),
                MonitorMode::Inactive => "监听未启动".to_string(),
            }
        };

        div()
            .id("app-status-bar")
            .test_support()
            .role(Role::ContentInfo)
            .aria_label("状态栏")
            .h(px(24.))
            .w_full()
            .px_3()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_4()
            .bg(p.titlebar)
            .border_t_1()
            .border_color(p.border_soft)
            .text_xs()
            .text_color(p.muted)
            .overflow_hidden()
            .when(wide, |el| {
                el.child(
                    div()
                        .id("status-bar-ready")
                        .test_support()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_color(p.green)
                        .child(icon_check().with_size(px(12.)))
                        .child("GitNest 已就绪"),
                )
            })
            .child(
                div()
                    .id("status-bar-git")
                    .test_support()
                    .aria_label(git_label.clone())
                    .flex()
                    .items_center()
                    .gap_1()
                    .when(git_has_error, |el| el.text_color(p.yellow))
                    .child(
                        if git_has_error {
                            icon_warning()
                        } else {
                            icon_repository()
                        }
                        .with_size(px(12.)),
                    )
                    .child(git_label),
            )
            .child(
                div()
                    .id("status-bar-workspace")
                    .test_support()
                    .aria_label(ws_summary.clone())
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        if is_scanning {
                            icon_refresh()
                        } else {
                            icon_layers()
                        }
                        .with_size(px(12.)),
                    )
                    .child(ws_summary),
            )
            .child(
                div()
                    .id("status-bar-monitor")
                    .test_support()
                    .aria_label(monitor_text.clone())
                    .flex()
                    .items_center()
                    .gap_1()
                    .when(is_polling, |el| el.text_color(p.yellow))
                    .child(
                        if is_polling {
                            icon_warning()
                        } else {
                            icon_activity()
                        }
                        .with_size(px(12.)),
                    )
                    .child(monitor_text),
            )
            .child(div().flex_1().min_w_0())
            .when_some(snap.cleanup_warning.clone(), |el, warn| {
                el.child(
                    Button::new("status-bar-cleanup-warning")
                        .h(px(20.))
                        .px_1()
                        .gap_1()
                        .custom(
                            ButtonCustomVariant::new(_cx)
                                .color(transparent_black())
                                .foreground(p.yellow)
                                .hover_foreground(p.yellow)
                                .hover(transparent_black())
                                .active(transparent_black()),
                        )
                        .icon(icon_warning().with_size(px(12.)))
                        .label("Workspace 清理未完成")
                        .tooltip(warn),
                )
            })
            .when(wide, |el| {
                el.child(
                    div()
                        .id("status-bar-version")
                        .test_support()
                        .flex()
                        .items_center()
                        .text_color(p.muted)
                        .child(format!("v{}", self.app_version())),
                )
            })
    }
}

fn render_titlebar_brand(
    version_pill: &str,
    show_pill: bool,
    p: GitNestPalette,
) -> impl IntoElement {
    div()
        .id("titlebar-brand")
        .window_control_area(WindowControlArea::Drag)
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .h_full()
        .px_3()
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
                .child("GitNest"),
        )
        .when(show_pill, |el| {
            el.child(
                div()
                    .id("titlebar-build-pill")
                    .test_support()
                    .h(px(20.))
                    .px_2()
                    .rounded(px(999.))
                    .bg(p.accent_soft)
                    .flex()
                    .items_center()
                    .text_xs()
                    .font_semibold()
                    .text_color(p.accent_strong)
                    .child(version_pill.to_string()),
            )
        })
}

fn render_titlebar_menus(
    entity_file: Entity<GitNestApp>,
    entity_help: Entity<GitNestApp>,
    version_menu_label: String,
    p: GitNestPalette,
    cx: &App,
) -> impl IntoElement {
    let menu_btn_variant = || {
        ButtonCustomVariant::new(cx)
            .color(transparent_black())
            .foreground(p.muted)
            .hover_foreground(p.text)
            .hover(p.surface_hover)
            .active(p.surface_hover)
    };

    div()
        .id("titlebar-app-menu")
        .test_support()
        .role(Role::Navigation)
        .aria_label("应用菜单")
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .child(gn_dropdown_popover(
            "titlebar-menu-file-popover",
            MENU_SURFACE_WIDTH_PX,
            Anchor::TopLeft,
            Button::new("titlebar-menu-file")
                .h(px(CONTROL_H_COMPACT))
                .px_2()
                .rounded(px(RADIUS_SM))
                .text_sm()
                .focus_ring(false)
                .cursor_pointer()
                .custom(menu_btn_variant())
                .label("文件"),
            p,
            move |pop, pal, _, _| {
                let e1 = entity_file.clone();
                div().flex().flex_col().gap_0p5().child(menu_item(
                    "tb-file-new-ws",
                    pop,
                    Some(icon_plus().with_size(px(14.)).into_any_element()),
                    "新建 Workspace",
                    None,
                    false,
                    false,
                    false,
                    pal,
                    move |window, cx| {
                        e1.update(cx, |app, cx| {
                            app.open_create_workspace_dialog(window, cx);
                        });
                    },
                ))
            },
        ))
        .child(gn_dropdown_popover(
            "titlebar-menu-help-popover",
            MENU_SURFACE_WIDTH_PX,
            Anchor::TopLeft,
            Button::new("titlebar-menu-help")
                .h(px(CONTROL_H_COMPACT))
                .px_2()
                .rounded(px(RADIUS_SM))
                .text_sm()
                .focus_ring(false)
                .cursor_pointer()
                .custom(menu_btn_variant())
                .label("帮助"),
            p,
            move |pop, pal, _, _| {
                let e1 = entity_help.clone();
                let e2 = entity_help.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(menu_item(
                        "tb-help-shortcuts",
                        pop.clone(),
                        Some(icon_search().with_size(px(14.)).into_any_element()),
                        "快捷键与命令面板",
                        None,
                        false,
                        false,
                        false,
                        pal,
                        move |window, cx| {
                            e1.update(cx, |app, cx| {
                                app.open_global_search(window, cx);
                            });
                        },
                    ))
                    .child(menu_item(
                        "tb-help-feedback",
                        pop.clone(),
                        Some(icon_external().with_size(px(14.)).into_any_element()),
                        "反馈问题",
                        None,
                        false,
                        false,
                        false,
                        pal,
                        move |_, cx| {
                            cx.open_url(GITNEST_ISSUES_NEW_URL);
                        },
                    ))
                    .child(menu_separator(pal))
                    .child(menu_item(
                        "tb-help-version",
                        pop,
                        Some(icon_sparkles().with_size(px(14.)).into_any_element()),
                        version_menu_label.clone(),
                        None,
                        false,
                        false,
                        false,
                        pal,
                        move |window, cx| {
                            e2.update(cx, |app, cx| {
                                app.open_version_dialog_from_titlebar(window, cx);
                            });
                        },
                    ))
            },
        ))
}

fn render_titlebar_search_trigger(
    search_w: f32,
    search_open: bool,
    p: GitNestPalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let bg = if search_open {
        p.surface_hover
    } else {
        p.surface_2
    };
    let border = if search_open { p.border } else { p.border_soft };
    let fg = if search_open { p.text } else { p.muted };

    div()
        .id("titlebar-global-search")
        .test_support()
        .role(Role::Button)
        .aria_label("搜索仓库、变更文件、分支或命令")
        .w(px(search_w))
        .h(px(CONTROL_H_COMPACT))
        .mx_2()
        .px_2()
        .flex_shrink_0()
        .rounded(px(RADIUS_MD))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_color(fg)
        .cursor_pointer()
        .hover(|s| {
            s.bg(p.surface_hover)
                .border_color(p.border)
                .text_color(p.text)
        })
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .tooltip(|window, cx| Tooltip::new("全局搜索（Ctrl K）").build(window, cx))
        .on_mouse_down(MouseButton::Left, |_, window, _| {
            window.prevent_default();
        })
        .on_click(on_click)
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_sm()
                .child(icon_search().with_size(px(15.)))
                .child(div().truncate().child("搜索仓库、变更文件、分支或命令")),
        )
        .child(
            div()
                .h(px(22.))
                .px_1()
                .flex_shrink_0()
                .rounded(px(RADIUS_SM))
                .bg(p.surface)
                .border_1()
                .border_color(p.border)
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(p.muted)
                .child("Ctrl K"),
        )
}

fn render_titlebar_window_controls(
    is_maximized: bool,
    p: GitNestPalette,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let max_label: &'static str = if is_maximized { "还原" } else { "最大化" };
    let white: Hsla = rgb(0xffffff).into();

    div()
        .id("titlebar-window-actions")
        .flex()
        .flex_shrink_0()
        .items_center()
        .h_full()
        .child(
            div()
                .id("titlebar-win-minimize")
                .test_support()
                .role(Role::Button)
                .aria_label("最小化")
                .w(px(CONTROL_H_REGULAR))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(p.muted)
                .cursor_pointer()
                .hover(|s| s.bg(p.surface_hover).text_color(p.text))
                .tooltip(|window, cx| Tooltip::new("最小化").build(window, cx))
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(|_, window, _| window.minimize_window())
                .child(icon_minimize().with_size(px(16.))),
        )
        .child(
            div()
                .id("titlebar-win-maximize")
                .test_support()
                .role(Role::Button)
                .aria_label(max_label)
                .w(px(CONTROL_H_REGULAR))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(p.muted)
                .cursor_pointer()
                .hover(|s| s.bg(p.surface_hover).text_color(p.text))
                .tooltip(move |window, cx| Tooltip::new(max_label).build(window, cx))
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(|_, window, _| toggle_window_maximize(window))
                .child(
                    if is_maximized {
                        icon_restore()
                    } else {
                        icon_maximize()
                    }
                    .with_size(px(14.)),
                ),
        )
        .child(
            div()
                .id("titlebar-win-close")
                .test_support()
                .role(Role::Button)
                .aria_label("关闭")
                .w(px(CONTROL_H_REGULAR))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(p.muted)
                .cursor_pointer()
                .hover(move |s| s.bg(p.window_close).text_color(white))
                .tooltip(|window, cx| Tooltip::new("关闭").build(window, cx))
                .on_mouse_down(MouseButton::Left, |_, window, _| {
                    window.prevent_default();
                })
                .on_click(on_close)
                .child(icon_close().with_size(px(16.))),
        )
}

#[allow(clippy::too_many_arguments)]
fn rail_icon_slot(
    id: &'static str,
    icon: Icon,
    aria_label: &'static str,
    active: bool,
    disabled: bool,
    tooltip: Option<SharedString>,
    p: GitNestPalette,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let fg = if active { p.accent } else { p.muted };
    let hover_fg = if active { p.accent } else { p.text };
    let bg = if active {
        p.accent_soft
    } else {
        transparent_black()
    };
    let hover_bg = if active {
        p.accent_soft
    } else {
        p.surface_hover
    };

    Button::new(id)
        .accessibility_label(aria_label)
        .w(px(CONTROL_H_REGULAR))
        .h(px(CONTROL_H_REGULAR))
        .p(px(0.))
        .rounded(px(RADIUS_MD))
        .focus_ring(false)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(bg)
                .foreground(fg)
                .hover_foreground(hover_fg)
                .hover(hover_bg)
                .active(p.surface_3),
        )
        .when(active, |b| b.bg(p.accent_soft))
        .when(!disabled, |b| b.cursor_pointer())
        .when(disabled, |b| b.cursor_not_allowed())
        .disabled(disabled)
        .icon(icon.with_size(px(20.)))
        .when_some(tooltip, |b, tip| b.tooltip(tip))
        .on_click(on_click)
}

impl GitNestApp {
    fn render_rail_theme_slot(
        &self,
        is_dark: bool,
        theme_label: &'static str,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ent = cx.entity().clone();
        let cur_polarity = self.runtime_snap.settings.appearance.theme;
        let cur_ui = self.runtime_snap.settings.appearance.ui_color.clone();
        let cur_bg = self
            .runtime_snap
            .settings
            .appearance
            .background_color
            .clone();
        let tip = format!("{theme_label}（右键快速选择配色）");

        div()
            .id("rail-theme-ctx-wrap")
            .child(rail_icon_slot(
                "rail-toggle-theme",
                if is_dark { icon_sun() } else { icon_moon() },
                theme_label,
                false,
                false,
                Some(tip.into()),
                p,
                cx,
                cx.listener(|this, _, _, cx| {
                    this.toggle_theme_polarity(cx);
                }),
            ))
            .context_menu(move |mut menu, _, _| {
                let e_dark = ent.clone();
                let e_light = ent.clone();
                let e_sys = ent.clone();
                menu = menu
                    .label("外观极性")
                    .item(
                        GnMenuItem::new("深色模式")
                            .icon(icon_moon())
                            .checked(cur_polarity == ThemePolarity::Dark)
                            .on_click(move |_, win, cx| {
                                e_dark.update(cx, |a, cx| {
                                    a.set_theme_polarity_mode(ThemePolarity::Dark, win, cx);
                                });
                            }),
                    )
                    .item(
                        GnMenuItem::new("浅色模式")
                            .icon(icon_sun())
                            .checked(cur_polarity == ThemePolarity::Light)
                            .on_click(move |_, win, cx| {
                                e_light.update(cx, |a, cx| {
                                    a.set_theme_polarity_mode(ThemePolarity::Light, win, cx);
                                });
                            }),
                    )
                    .item(
                        GnMenuItem::new("跟随系统外观")
                            .icon(icon_layers())
                            .checked(cur_polarity == ThemePolarity::System)
                            .on_click(move |_, win, cx| {
                                e_sys.update(cx, |a, cx| {
                                    a.set_theme_polarity_mode(ThemePolarity::System, win, cx);
                                });
                            }),
                    )
                    .separator()
                    .label("热门配色");

                for pr in THEME_PRESETS {
                    let active = is_theme_preset_active(
                        pr,
                        cur_polarity,
                        cur_ui.as_deref(),
                        cur_bg.as_deref(),
                    );
                    let bg_rgb = parse_hex_rgb(pr.bg_hex).unwrap_or((0x11, 0x19, 0x24));
                    let ac_rgb = parse_hex_rgb(pr.accent_hex).unwrap_or((0x2e, 0xc4, 0xb6));
                    let bg_c = rgb_to_hsla(bg_rgb.0, bg_rgb.1, bg_rgb.2);
                    let ac_c = rgb_to_hsla(ac_rgb.0, ac_rgb.1, ac_rgb.2);
                    let pname = pr.name;
                    let pmode = pr.mode;
                    let pacc = pr.accent_hex;
                    let pbg = pr.bg_hex;
                    let e_pr = ent.clone();
                    menu = menu.item(
                        GnMenuItem::with_leading(
                            move |_, _| {
                                div()
                                    .w(px(14.))
                                    .h(px(14.))
                                    .rounded(px(4.))
                                    .bg(bg_c)
                                    .border_1()
                                    .border_color(gpui_kit::hsla(0.0, 0.0, 0.5, 0.35))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(div().w(px(6.)).h(px(6.)).rounded(px(99.)).bg(ac_c))
                                    .into_any_element()
                            },
                            pname,
                        )
                        .checked(active)
                        .on_click(move |_, win, cx| {
                            e_pr.update(cx, |a, cx| {
                                a.apply_theme_preset(pmode, pname, pacc, pbg, win, cx);
                            });
                        }),
                    );
                }

                let e_open = ent.clone();
                menu.separator().item(
                    GnMenuItem::new("打开主题设置…")
                        .icon(icon_sparkles())
                        .on_click(move |_, _, cx| {
                            e_open.update(cx, |a, cx| {
                                a.navigate_to_settings_section(SettingsSection::Appearance, cx);
                            });
                        }),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{
        RepoWorkbenchTab, repository_tab_for_target_switch, resolve_startup_navigation,
        should_open_global_search,
    };
    use core::prelude::v1::test;
    use gitnest_core::{AppSettings, LastContentView, ThemePolarity, WorkspaceTabPreference};
    use gitnest_storage::{DataRegistry, GitNestStorage};
    use gpui_kit::base::Root;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};

    fn make_isolated_runtime(tag: &str) -> std::sync::Arc<gitnest_runtime::WorkspaceRuntime> {
        let dir =
            std::env::temp_dir().join(format!("gitnest_m0_test_{}_{}", tag, uuid::Uuid::new_v4()));
        let registry = DataRegistry::from_root(dir).expect("init isolated data registry");
        let storage = GitNestStorage::from_registry(registry);
        gitnest_runtime::WorkspaceRuntime::bootstrap_with_storage(storage)
            .expect("bootstrap isolated runtime")
    }

    fn open_test_app_window(
        cx: &mut TestAppContext,
        tag: &str,
    ) -> (WindowHandle<Root>, Entity<GitNestApp>) {
        let rt = make_isolated_runtime(tag);
        let mut content = None;
        let handle = cx.open_window(size(px(1440.), px(900.)), |window, cx| {
            let view = cx.new(|cx| GitNestApp::new(rt, window, cx));
            content = Some(view.clone());
            Root::new(view, window, cx)
        });
        (handle, content.expect("window builder created GitNestApp"))
    }

    #[core::prelude::v1::test]
    fn navigation_shortcuts_and_target_switch_match_legacy_navigation_test_ts() {
        for tab in [
            RepoWorkbenchTab::Overview,
            RepoWorkbenchTab::Changes,
            RepoWorkbenchTab::History,
            RepoWorkbenchTab::BranchesAndStashes,
            RepoWorkbenchTab::Worktrees,
        ] {
            assert_eq!(repository_tab_for_target_switch(Some(tab)), tab);
        }
        assert_eq!(
            repository_tab_for_target_switch(None),
            RepoWorkbenchTab::Overview
        );

        assert!(!should_open_global_search(
            "k", true, false, true, false, false
        ));
        assert!(should_open_global_search(
            "k", true, false, false, false, false
        ));
        assert!(should_open_global_search(
            "K", true, false, false, false, false
        ));
        assert!(!should_open_global_search(
            "k", true, false, false, true, false
        ));
        assert!(!should_open_global_search(
            "k", true, false, false, false, true
        ));
        assert!(!should_open_global_search(
            "k", false, false, false, false, false
        ));
        assert!(!should_open_global_search(
            "k", true, true, false, false, false
        ));

        let mut settings = AppSettings::default();
        settings.general.restore_last_view = true;
        settings.navigation.last_content_view = LastContentView::Repository;
        settings.navigation.workspace_tab = WorkspaceTabPreference::Activity;
        assert_eq!(
            resolve_startup_navigation(&settings, false),
            (
                ActiveMainSurface::WorkspaceMatrix,
                WorkspaceTabPreference::Overview,
                RepoWorkbenchTab::Overview,
            )
        );
    }

    #[gpui_kit::test]
    fn global_ctrl_k_opens_search_without_input_focus_and_activity_rail_follows_legacy_rules(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        cx.update(|_cx| gpui_kit::component::set_locale("zh-CN"));
        let (handle, app) = open_test_app_window(cx, "ctrl_k_rail");

        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);

            // 1. 启动后无输入框聚焦，直接按下真实 Ctrl+K 立即打开全局搜索，再次按 Esc 关闭
            assert!(!window.has_focused_input(cx));
            window.press("ctrl-k", cx);
            assert!(
                app.read(cx).global_search_open,
                "Ctrl+K without input focus must open global search"
            );
            window.press("escape", cx);
            window.render_frame(cx);

            // 2. 活动栏主导航顺序：Workspace 总览 在 操作中心 上方，且无“代码分析”按钮
            let ws_bounds = window.find("rail-nav-workspace").bounds();
            let ops_bounds = window.find("rail-nav-operations").bounds();
            assert!(
                ws_bounds.origin.y < ops_bounds.origin.y,
                "Workspace 总览 must appear above 操作中心"
            );
            assert!(window.try_find_by_label("代码分析").is_none());

            // 3. 非全页视图可点击折叠/展开侧栏；进入“设置”全页视图后侧栏开关禁用且自动关闭详情面板
            app.update(cx, |a, cx| {
                a.inspector_open = true;
                cx.notify();
            });
            window.render_frame(cx);
            window.click("rail-toggle-sidebar", cx);
            assert!(app.read(cx).sidebar_collapsed);

            window.click("rail-nav-settings", cx);
            assert_eq!(
                (app.read(cx).surface, app.read(cx).inspector_open),
                (ActiveMainSurface::Settings, false)
            );
            assert_eq!(
                window.find("rail-toggle-sidebar").disabled(),
                Some(true),
                "sidebar toggle must be disabled on full-page Settings view"
            );

            // 4. 在点击导航按钮后（焦点不在任何输入框）再次按 Ctrl+K 依然打开全局搜索
            window.press("ctrl-k", cx);
            assert!(app.read(cx).global_search_open);
        })
        .expect("update test window");
    }

    #[gpui_kit::test]
    fn titlebar_menus_and_theme_toggle_match_legacy_behavior(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        cx.update(|_cx| gpui_kit::component::set_locale("zh-CN"));
        let (handle, app) = open_test_app_window(cx, "titlebar_menus");

        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);

            // 1. “文件”菜单仅有“新建 Workspace”一项（已移除新版多余的 3 项）
            window.click("titlebar-menu-file", cx);
            assert!(window.try_find_by_label("新建 Workspace").is_some());
            assert!(
                window
                    .try_find_by_label("添加目录到当前 Workspace")
                    .is_none()
            );
            assert!(window.try_find_by_label("克隆 / 初始化新仓库...").is_none());
            window.press("escape", cx);
            window.render_frame(cx);

            // 2. “帮助” → “反馈问题”打开 junxin367/GitNest/issues/new（而非 juneszh）
            window.click("titlebar-menu-help", cx);
            let feedback_center = window.find_by_label("反馈问题").bounds().center();
            window.pointer_down(feedback_center, MouseButton::Left, cx);
            window.pointer_up(feedback_center, MouseButton::Left, cx);

            // 3. 主题切换保留自定义 ui_color，仅在自定义 background_color 极性与目标主题相反时清除它
            app.update(cx, |a, cx| {
                let mut s = a.runtime_snap.settings.clone();
                s.appearance.theme = ThemePolarity::Dark;
                s.appearance.ui_color = Some("#7aa2f7".into());
                s.appearance.background_color = Some("#1a1b26".into());
                let _ = a.runtime.update_settings(s, None);
                a.sync_from_runtime(cx);
            });
            window.render_frame(cx);
            window.click("rail-toggle-theme", cx);
            let ap = app.read(cx).runtime_snap.settings.appearance.clone();
            assert_eq!(ap.theme, ThemePolarity::Light);
            assert_eq!(ap.ui_color.as_deref(), Some("#7aa2f7"));
            assert_eq!(
                ap.background_color, None,
                "conflicting dark custom backgroundColor must clear when toggling to Light"
            );

            // 4. 单击标题栏全局搜索框立即唤醒 GlobalSearchDialog（不再被外层 Drag 吞掉单击），且右上角窗口按钮具备独立可点命中区
            app.update(cx, |a, cx| {
                a.global_search_open = false;
                cx.notify();
            });
            window.render_frame(cx);
            window.click("titlebar-global-search", cx);
            assert!(
                app.read(cx).global_search_open,
                "single click on titlebar-global-search must immediately open GlobalSearchDialog"
            );
            window.press("escape", cx);
            window.render_frame(cx);
            for btn_id in [
                "titlebar-win-minimize",
                "titlebar-win-maximize",
                "titlebar-win-close",
            ] {
                let b = window.find(btn_id).bounds();
                assert!(b.size.width > px(0.) && b.size.height > px(0.));
            }

            // 5. 页面骨架屏在切换 Workspace 等待态展示对应中文无障碍标签
            app.update(cx, |a, cx| {
                a.surface = ActiveMainSurface::Settings;
                a.workspace_busy_op = Some("switching");
                cx.notify();
            });
            window.render_frame(cx);
            let skel = window.find("app-page-loading-skeleton");
            assert_eq!(skel.label(), Some("正在读取应用设置"));
        })
        .expect("update test window");

        assert_eq!(cx.opened_url().as_deref(), Some(GITNEST_ISSUES_NEW_URL));
    }
}
