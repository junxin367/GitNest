use crate::theme::GitNestPalette;
use gpui_kit::component::{
    Icon, StyledExt as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    dialog::{Dialog, DialogEntrance},
    skeleton::Skeleton,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

// ── DESIGN.md 基础尺寸与圆角真源 ───────────────────────────────────────────
pub const CONTROL_H_COMPACT: f32 = 32.0;
pub const CONTROL_H_REGULAR: f32 = 36.0;
pub const BUTTON_MIN_W_RATIO: f32 = 1.5;
pub const BUTTON_ICON_GAP: f32 = 5.0;
pub const CONTROL_PX_DESKTOP: f32 = 10.0;
pub const CONTROL_PX_COMPACT: f32 = 5.0;
pub const CARD_NESTING_PAD: f32 = 12.0;
pub const TABLE_HEADER_HEIGHT: f32 = 36.0;

pub const RADIUS_SM: f32 = 4.0;
pub const RADIUS_MD: f32 = 8.0;
pub const RADIUS_LG: f32 = 12.0;

// ── DESIGN.md 第 8.1 节统一动效常量真源 ─────────────────────────────────────
pub const MOTION_ENTER_MS: u64 = 220;
pub const MOTION_MENU_EXIT_MS: u64 = 120;

/// DESIGN.md 普通 Input / Select 当前使用中的标准宽度档位
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlWidthTier {
    W120,
    W160,
}

impl ControlWidthTier {
    pub const fn px_value(self) -> f32 {
        match self {
            Self::W120 => 120.0,
            Self::W160 => 160.0,
        }
    }
}

/// 窄屏连续线性收缩算法（360px ~ 760px）：
/// 桌面端（>= 760px）每侧 10px，窄屏平滑收紧至 5px（<= 360px 锁定 5px）。
pub fn responsive_control_px(viewport_w: f32) -> f32 {
    let t = ((viewport_w - 360.0) / 400.0).clamp(0.0, 1.0);
    CONTROL_PX_COMPACT + (CONTROL_PX_DESKTOP - CONTROL_PX_COMPACT) * t
}

pub fn rect_button_min_w(height: f32) -> f32 {
    height * BUTTON_MIN_W_RATIO
}

pub fn viewport_width_px(window: &Window) -> f32 {
    f32::from(window.viewport_size().width)
}

/// DESIGN.md 第 43.1 条：独立 Ghost 按钮零悬停高亮（仅按压态变底色）
pub fn flat_ghost_variant(cx: &App, fg: Hsla) -> ButtonCustomVariant {
    let p = GitNestPalette::from_cx(cx);
    ButtonCustomVariant::new(cx)
        .color(transparent_black())
        .foreground(fg)
        .hover_foreground(fg)
        .hover(transparent_black())
        .active(p.surface_3)
}

/// DESIGN.md 第 43.1 条：独立带边框按钮零悬停高亮，避开 gpui-component 内置 Outline 悬停变色
pub fn flat_outline_variant(cx: &App) -> ButtonCustomVariant {
    let p = GitNestPalette::from_cx(cx);
    ButtonCustomVariant::new(cx)
        .color(p.surface_2)
        .foreground(p.text_soft)
        .hover_foreground(p.text_soft)
        .hover(p.surface_2)
        .active(p.surface_3)
}

/// 为普通矩形按钮统一应用横矩形最小宽度（>= 1.5 * h）、等高、图文间距 5px 与窄屏连续收缩内边距
pub fn style_rect_button(btn: Button, height: f32, compact: bool, viewport_w: f32) -> Button {
    let h_pad = if compact {
        CONTROL_PX_COMPACT
    } else {
        responsive_control_px(viewport_w)
    };
    btn.h(px(height))
        .min_w(px(rect_button_min_w(height)))
        .px(px(h_pad))
        .gap(px(BUTTON_ICON_GAP))
        .rounded(px(RADIUS_MD))
}

/// 统一无悬停高亮的扁平边框普通按钮（避免 gpui-component `.outline()` 默认 hover 混色）
pub fn flat_bordered_button(
    id: impl Into<ElementId>,
    height: f32,
    compact: bool,
    viewport_w: f32,
    cx: &App,
) -> Button {
    let p = GitNestPalette::from_cx(cx);
    style_rect_button(Button::new(id), height, compact, viewport_w)
        .custom(flat_outline_variant(cx))
        .bg(p.surface_2)
        .border_1()
        .border_color(p.border)
}

/// 统一无悬停高亮的透明文本/触发按钮（用于标题栏菜单等单独成块触发器）
pub fn flat_ghost_button(
    id: impl Into<ElementId>,
    height: f32,
    compact: bool,
    viewport_w: f32,
    cx: &App,
) -> Button {
    let p = GitNestPalette::from_cx(cx);
    style_rect_button(Button::new(id), height, compact, viewport_w)
        .custom(flat_ghost_variant(cx, p.text_soft))
}

/// 统一无悬停高亮且符合 32x32 最小热区的纯图标按钮
pub fn flat_icon_button(
    id: impl Into<ElementId>,
    size_px: f32,
    active: bool,
    cx: &App,
) -> Button {
    let p = GitNestPalette::from_cx(cx);
    let fg = if active { p.accent } else { p.text_soft };
    let bg = if active {
        p.accent_soft
    } else {
        transparent_black()
    };
    let hit = size_px.max(CONTROL_H_COMPACT);
    Button::new(id)
        .w(px(hit))
        .h(px(hit))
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
        .when(active, |b| {
            b.bg(p.accent_soft)
                .border_1()
                .border_color(p.accent.opacity(0.35))
        })
}

/// 统一无阴影平面边框卡片容器（DESIGN.md 第 11 / 39.5 条：默认内距 12px）
pub fn flat_card(p: GitNestPalette) -> Div {
    div()
        .p(px(CARD_NESTING_PAD))
        .rounded(px(RADIUS_LG))
        .bg(p.surface)
        .border_1()
        .border_color(p.border_soft)
}

/// 统一左对齐筛选工具栏（DESIGN.md 25.1 / 25.2 条）
pub fn filter_bar_row() -> Div {
    div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_start()
        .gap(px(8.))
}

/// 统一左对齐表头单元格（DESIGN.md 62 条）
pub fn table_header_cell(label: impl Into<SharedString>, p: GitNestPalette) -> Div {
    div()
        .h(px(TABLE_HEADER_HEIGHT))
        .flex()
        .items_center()
        .justify_start()
        .text_xs()
        .font_semibold()
        .text_color(p.muted)
        .truncate()
        .child(label.into())
}

/// 统一左对齐表格数据单元格（DESIGN.md 62 条）
pub fn table_data_cell() -> Div {
    div()
        .min_w_0()
        .flex()
        .items_center()
        .justify_start()
        .gap(px(6.))
}

/// 统一固定末端的操作列单元格（DESIGN.md 64 条）
pub fn table_action_cell() -> Div {
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_start()
        .gap(px(6.))
}

/// DESIGN.md 第 28 / 102 条：整行纯骨架加载占位（禁止混搭真实文字/“正在读取…”冗余文案）
pub fn skeleton_list_rows(row_count: usize, row_height: f32, p: GitNestPalette) -> Div {
    let mut list = div().w_full().flex().flex_col();
    for idx in 0..row_count {
        let primary_w = match idx % 3 {
            0 => 0.42,
            1 => 0.56,
            _ => 0.36,
        };
        list = list.child(
            div()
                .w_full()
                .h(px(row_height))
                .px_3()
                .flex()
                .items_center()
                .gap_3()
                .border_b_1()
                .border_color(p.border_soft)
                .child(Skeleton::new().w(px(16.)).h(px(16.)).rounded(px(RADIUS_SM)))
                .child(
                    Skeleton::new()
                        .w(relative(primary_w))
                        .h(px(14.))
                        .rounded(px(RADIUS_SM)),
                )
                .child(div().flex_1())
                .child(
                    Skeleton::new()
                        .w(px(72.))
                        .h(px(14.))
                        .rounded(px(RADIUS_SM)),
                )
                .child(
                    Skeleton::new()
                        .w(px(56.))
                        .h(px(22.))
                        .rounded(px(RADIUS_SM)),
                ),
        );
    }
    list
}

/// DESIGN.md 第 104 条：业务空状态（说明缺少什么 + 下一步可执行主操作）
pub fn empty_state_block(
    icon: impl IntoElement,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    action: Option<AnyElement>,
    p: GitNestPalette,
) -> Div {
    div()
        .w_full()
        .min_h(px(180.))
        .px_6()
        .py_8()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2p5()
        .child(
            div()
                .w(px(40.))
                .h(px(40.))
                .rounded(px(RADIUS_LG))
                .bg(p.surface_2)
                .border_1()
                .border_color(p.border_soft)
                .flex()
                .items_center()
                .justify_center()
                .text_color(p.muted)
                .child(icon),
        )
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(p.text)
                .child(title.into()),
        )
        .child(
            div()
                .max_w(px(420.))
                .text_xs()
                .text_center()
                .text_color(p.muted)
                .child(description.into()),
        )
        .when_some(action, |el, act| el.child(div().pt_1().child(act)))
}

/// DESIGN.md 第 105 条：搜索/筛选无结果（与业务空状态区分，提供清除筛选入口）
pub fn no_results_state_block(
    icon: impl IntoElement,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    clear_action: AnyElement,
    p: GitNestPalette,
) -> Div {
    empty_state_block(icon, title, description, Some(clear_action), p)
}

/// DESIGN.md 第 9.1 节：区块级或页面级阻断错误缺省状态（与空状态同视觉层级，替代失效数据）
pub fn error_state_block(
    icon: impl IntoElement,
    title: impl Into<SharedString>,
    reason: impl Into<SharedString>,
    retry_action: Option<AnyElement>,
    p: GitNestPalette,
) -> Div {
    div()
        .w_full()
        .min_h(px(180.))
        .px_6()
        .py_8()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2p5()
        .child(
            div()
                .w(px(40.))
                .h(px(40.))
                .rounded(px(RADIUS_LG))
                .bg(p.red_soft)
                .border_1()
                .border_color(p.red.opacity(0.32))
                .flex()
                .items_center()
                .justify_center()
                .text_color(p.red)
                .child(icon),
        )
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(p.text)
                .child(title.into()),
        )
        .child(
            div()
                .max_w(px(460.))
                .text_xs()
                .text_center()
                .text_color(p.muted)
                .child(reason.into()),
        )
        .when_some(retry_action, |el, act| el.child(div().pt_1().child(act)))
}

/// DESIGN.md 第 31.1 条：零挤压行内提示预留槽位
pub fn inline_hint_slot(message: Option<SharedString>, color: Hsla) -> Div {
    div()
        .min_h(px(18.))
        .w_full()
        .min_w_0()
        .text_xs()
        .text_color(color)
        .truncate()
        .when_some(message, |el, msg| el.child(msg))
}

/// DESIGN.md 第 7.2 / 8.1 节：标准容器弹窗（含表单/危险/草稿一律禁用遮罩误关，统一 FadeSlide 进场）
pub fn configure_container_dialog(dialog: Dialog, width: f32) -> Dialog {
    dialog
        .w(px(width))
        .entrance(DialogEntrance::FadeSlide)
        .overlay_closable(false)
}

/// DESIGN.md 第 7.2 / 8.1 节：信息确认弹窗（可指定是否允许点击遮罩关闭）
pub fn configure_info_dialog(dialog: Dialog, width: f32, overlay_closable: bool) -> Dialog {
    dialog
        .w(px(width))
        .entrance(DialogEntrance::FadeSlide)
        .overlay_closable(overlay_closable)
}

/// 1:1 还原原版 `repository-overview.css` `.metric-card`：
/// 左侧 4px 彩色语义竖条 + 右上角 32×32 柔和底色 16px 图标盒 + 24px 指标大字 + 12px 底部说明
pub fn metric_card(
    label: &'static str,
    value: impl std::fmt::Display,
    foot: impl Into<SharedString>,
    tone_fg: Hsla,
    tone_bg: Hsla,
    icon: Icon,
    p: GitNestPalette,
) -> Div {
    div()
        .relative()
        .flex_1()
        .min_w_0()
        .min_h(px(104.))
        .p_4()
        .overflow_hidden()
        .rounded(px(14.))
        .bg(p.surface)
        .border_1()
        .border_color(p.border_soft)
        .flex()
        .flex_col()
        .justify_between()
        .child(
            div()
                .absolute()
                .left_0()
                .top(px(12.))
                .bottom(px(12.))
                .w(px(4.))
                .rounded_r(px(RADIUS_SM))
                .bg(tone_fg.opacity(0.74)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .min_w_0()
                .child(div().text_xs().truncate().text_color(p.muted).child(label))
                .child(
                    div()
                        .w(px(CONTROL_H_COMPACT))
                        .h(px(CONTROL_H_COMPACT))
                        .flex_shrink_0()
                        .rounded(px(10.))
                        .bg(tone_bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(tone_fg)
                        .child(icon),
                ),
        )
        .child(
            div()
                .mt_1()
                .text_2xl()
                .font_semibold()
                .text_color(p.text)
                .child(format!("{value}")),
        )
        .child(
            div()
                .mt_0p5()
                .text_xs()
                .truncate()
                .text_color(p.muted)
                .child(foot.into()),
        )
}

/// 统一将 Windows 本地盘符路径中的正斜杠规范化为原生反斜杠显示
pub fn win_display_path(raw: &str) -> String {
    if raw.as_bytes().get(1) == Some(&b':') {
        raw.replace('/', "\\")
    } else {
        raw.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MOTION_ENTER_MS, MOTION_MENU_EXIT_MS, rect_button_min_w, responsive_control_px,
    };

    #[test]
    fn responsive_shrink_and_button_ratio_follow_design_md() {
        assert!((responsive_control_px(1200.0) - 10.0).abs() < 0.01);
        assert!((responsive_control_px(760.0) - 10.0).abs() < 0.01);
        assert!((responsive_control_px(560.0) - 7.5).abs() < 0.01);
        assert!((responsive_control_px(360.0) - 5.0).abs() < 0.01);
        assert!((responsive_control_px(300.0) - 5.0).abs() < 0.01);

        assert_eq!(MOTION_ENTER_MS, 220);
        assert_eq!(MOTION_MENU_EXIT_MS, 120);
        assert_eq!(rect_button_min_w(32.0), 48.0);
        assert_eq!(rect_button_min_w(36.0), 54.0);
        assert_eq!(rect_button_min_w(40.0), 60.0);
    }
}
