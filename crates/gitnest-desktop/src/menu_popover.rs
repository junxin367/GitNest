use crate::app::GitNestApp;
use crate::app_icons::{OpenInEntry, render_external_app_icon};
pub use crate::context_menu::{GnContextMenuExt, GnMenu, GnMenuItem, gn_dropdown_popover};
use crate::icons::icon_external;
use crate::theme::GitNestPalette;
use gitnest_core::ExternalToolKind;
use gitnest_runtime::ExternalToolLauncher;
use gpui_kit::base::{A11yDisabledExt as _, TestSupportExt as _};
use gpui_kit::component::{
    Sizable as _, StyledExt as _, WindowExt as _,
    notification::NotificationType,
    popover::{Popover, PopoverState},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::{Path, PathBuf};

pub const MENU_SURFACE_WIDTH_PX: f32 = 222.0;
pub const FILE_VIEW_MENU_WIDTH_PX: f32 = 184.0;

/// 1:1 还原旧版 `shell.css` `.menu-surface` 浮层容器：
/// 默认宽度 222px、间距 4px、内边距 8px、12px 圆角、不透明 `p.surface` 底色与 `1px p.border` 边框
pub fn gitnest_menu_popover(
    id: impl Into<ElementId>,
    width_px: f32,
    anchor: Anchor,
    p: GitNestPalette,
) -> Popover {
    Popover::new(id)
        .anchor(anchor)
        .offset(px(4.))
        .w(px(width_px))
        .p_2()
        .gap_0p5()
        .rounded(px(12.))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .shadow_lg()
}

/// 1:1 还原旧版 `shell.css` `.menu-heading`
pub fn menu_heading(title: impl Into<SharedString>, p: GitNestPalette) -> Div {
    div()
        .px_2()
        .pt_1()
        .pb_1p5()
        .text_xs()
        .font_semibold()
        .text_color(p.muted)
        .cursor_default()
        .child(title.into())
}

/// 1:1 还原旧版 `shell.css` `.menu-separator`
pub fn menu_separator(p: GitNestPalette) -> Div {
    div().my_1().h(px(1.)).w_full().bg(p.border_soft)
}

/// 1:1 还原旧版 `shell.css` `.menu-item` / `.menu-item.is-selected` / `.menu-item.danger`
#[allow(clippy::too_many_arguments)]
pub fn menu_item(
    id: impl Into<ElementId>,
    pop: WeakEntity<PopoverState>,
    leading: Option<AnyElement>,
    label: impl Into<SharedString>,
    trailing: Option<AnyElement>,
    selected: bool,
    danger: bool,
    disabled: bool,
    p: GitNestPalette,
    on_select: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let label_str: SharedString = label.into();
    let fg = if disabled {
        p.text_disabled
    } else if danger {
        p.red
    } else if selected {
        p.text
    } else {
        p.text_soft
    };
    let bg = if selected && !disabled {
        p.accent_soft
    } else {
        transparent_black()
    };

    div()
        .id(id)
        .test_support()
        .role(Role::MenuItem)
        .aria_label(label_str.clone())
        .min_h(px(32.))
        .w_full()
        .px_2()
        .rounded(px(8.))
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .bg(bg)
        .text_color(fg)
        .when(disabled, |el| el.opacity(0.56).cursor_not_allowed())
        .when(!disabled, |el| {
            let el = el.cursor_pointer();
            let el = if danger {
                el.hover(|s| s.bg(p.red_soft).text_color(p.red))
            } else if selected {
                el.hover(|s| s.bg(p.accent_soft).text_color(p.text))
            } else {
                el.hover(|s| s.bg(p.surface_hover).text_color(p.text))
            };
            el.on_click(move |_, window, cx| {
                if let Some(ps) = pop.upgrade() {
                    ps.update(cx, |s, cx| s.dismiss(window, cx));
                }
                on_select(window, cx);
            })
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .when_some(leading, |el, icon_el| {
                    el.child(
                        div()
                            .w(px(20.))
                            .h(px(20.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon_el),
                    )
                })
                .child(div().text_xs().truncate().child(label_str)),
        )
        .when_some(trailing, |el, tr| {
            el.child(
                div()
                    .w(px(16.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(p.muted)
                    .child(tr),
            )
        })
        .a11y_disabled(disabled)
}

/// 1:1 还原旧版 `OpenInControl.tsx::ApplicationIcon`：18x18 原生应用图标 + 多色品牌 SVG 兜底
pub fn render_external_tool_badge(kind: ExternalToolKind, exe_opt: Option<&Path>) -> Div {
    div()
        .w(px(18.))
        .h(px(18.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .child(render_external_app_icon(kind, exe_opt))
}

/// 1:1 对齐基线 `OpenInSubmenu.tsx`（面向仓库 / Workspace / 树目录路径）
pub fn attach_open_in_app_dir_submenu(
    menu: GnMenu,
    entity: Entity<GitNestApp>,
    dir_path: String,
    entries: Vec<OpenInEntry>,
    window: &mut Window,
    cx: &mut Context<GnMenu>,
) -> GnMenu {
    menu.submenu_with_icon(
        Some(icon_external().with_size(px(14.))),
        "打开方式",
        window,
        cx,
        move |mut sub, _, _| {
            sub = sub
                .min_w(px(MENU_SURFACE_WIDTH_PX))
                .max_w(px(MENU_SURFACE_WIDTH_PX))
                .label("打开方式");
            if entries.is_empty() {
                return sub.item(GnMenuItem::new("未检测到可用应用").disabled(true));
            }
            for entry in &entries {
                let k = entry.kind;
                let exe = entry.executable.clone();
                let lbl = entry.label;
                let ent = entity.clone();
                let target_dir = dir_path.clone();
                sub = sub.item(
                    GnMenuItem::with_leading(
                        move |_, _| {
                            render_external_tool_badge(k, exe.as_deref()).into_any_element()
                        },
                        lbl,
                    )
                    .on_click(move |_, window, cx| {
                        ent.update(cx, |app, cx| {
                            app.launch_external_tool(k, &target_dir, window, cx);
                        });
                    }),
                );
            }
            sub
        },
    )
}

/// 1:1 对齐基线 `OpenInSubmenu.tsx`（面向变更树目录绝对路径）
pub fn attach_open_in_raw_dir_submenu(
    menu: GnMenu,
    dir_abs: Option<PathBuf>,
    entries: Vec<OpenInEntry>,
    window: &mut Window,
    cx: &mut Context<GnMenu>,
) -> GnMenu {
    menu.submenu_with_icon(
        Some(icon_external().with_size(px(14.))),
        "打开方式",
        window,
        cx,
        move |mut sub, _, _| {
            sub = sub
                .min_w(px(MENU_SURFACE_WIDTH_PX))
                .max_w(px(MENU_SURFACE_WIDTH_PX))
                .label("打开方式");
            let Some(full_dir) = dir_abs.clone().filter(|_| !entries.is_empty()) else {
                return sub.item(GnMenuItem::new("未检测到可用应用").disabled(true));
            };
            for entry in &entries {
                let k = entry.kind;
                let exe = entry.executable.clone();
                let lbl = entry.label;
                let dp = full_dir.clone();
                sub = sub.item(
                    GnMenuItem::with_leading(
                        move |_, _| {
                            render_external_tool_badge(k, exe.as_deref()).into_any_element()
                        },
                        lbl,
                    )
                    .on_click(move |_, win, cx| {
                        if let Err(err) = ExternalToolLauncher::open_directory(k, &dp) {
                            win.push_notification((NotificationType::Error, err.to_string()), cx);
                        }
                    }),
                );
            }
            sub
        },
    )
}

/// 1:1 对齐基线 `OpenInSubmenu.tsx`（面向具体变更文件或历史提交文件路径）
pub fn attach_open_in_file_submenu(
    menu: GnMenu,
    file_abs: Option<PathBuf>,
    entries: Vec<OpenInEntry>,
    window: &mut Window,
    cx: &mut Context<GnMenu>,
) -> GnMenu {
    menu.submenu_with_icon(
        Some(icon_external().with_size(px(14.))),
        "打开方式",
        window,
        cx,
        move |mut sub, _, _| {
            sub = sub
                .min_w(px(MENU_SURFACE_WIDTH_PX))
                .max_w(px(MENU_SURFACE_WIDTH_PX))
                .label("打开方式");
            let Some(full_file) = file_abs.clone().filter(|_| !entries.is_empty()) else {
                return sub.item(GnMenuItem::new("未检测到可用应用").disabled(true));
            };
            for entry in &entries {
                let k = entry.kind;
                let exe = entry.executable.clone();
                let lbl = entry.label;
                let fp = full_file.clone();
                sub = sub.item(
                    GnMenuItem::with_leading(
                        move |_, _| {
                            render_external_tool_badge(k, exe.as_deref()).into_any_element()
                        },
                        lbl,
                    )
                    .on_click(move |_, win, cx| {
                        if let Err(err) = ExternalToolLauncher::open_file(k, &fp) {
                            win.push_notification((NotificationType::Error, err.to_string()), cx);
                        }
                    }),
                );
            }
            sub
        },
    )
}
