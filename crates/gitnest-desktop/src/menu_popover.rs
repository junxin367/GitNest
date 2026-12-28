use crate::app_icons::render_external_app_icon;
use crate::theme::GitNestPalette;
use gitnest_core::ExternalToolKind;
use gpui_kit::base::{A11yDisabledExt as _, TestSupportExt as _};
use gpui_kit::component::{
    StyledExt as _,
    popover::{Popover, PopoverState},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::Path;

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
}

/// 1:1 还原旧版 `shell.css` `.menu-heading`
pub fn menu_heading(title: impl Into<SharedString>, p: GitNestPalette) -> Div {
    div()
        .px_2()
        .pt_1()
        .pb_2()
        .text_xs()
        .font_semibold()
        .text_color(p.muted)
        .child(title.into())
}

/// 1:1 还原旧版 `shell.css` `.menu-separator`
pub fn menu_separator(p: GitNestPalette) -> Div {
    div().my_2().h(px(1.)).bg(p.border_soft)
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
        .when(disabled, |el| el.opacity(0.72).cursor_not_allowed())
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
                            .w(px(22.))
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
