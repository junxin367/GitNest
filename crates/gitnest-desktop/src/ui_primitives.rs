#![allow(dead_code)]

use crate::app::{ActiveMainSurface, RepoWorkbenchTab};
use crate::theme::GitNestPalette;
use gitnest_core::WorkspaceTabPreference;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    FocusableExt as _, Icon, Sizable as _, StyledExt as _, WindowExt as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    dialog::{Dialog, DialogEntrance},
    input::{Input, InputState},
    label::Label,
    notification::{Notification, NotificationType},
    skeleton::Skeleton,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

// ── 旧版 `packages/design-system/src/tokens/tokens.css` 尺寸与圆角真源 ──────
pub const CONTROL_H_COMPACT: f32 = 32.0;
pub const CONTROL_H_REGULAR: f32 = 35.0;
pub const CONTROL_H_LARGE: f32 = 40.0;
pub const PAGE_SAFE_MARGIN: f32 = 12.0;
pub const BUTTON_MIN_W_RATIO: f32 = 1.5;
pub const BUTTON_ICON_GAP: f32 = 8.0;
pub const CONTROL_PX_DESKTOP: f32 = 12.0;
pub const CONTROL_PX_COMPACT: f32 = 8.0;
pub const CARD_NESTING_PAD: f32 = 12.0;
pub const TABLE_HEADER_HEIGHT: f32 = 35.0;
/// `gpui-component` 覆盖式纵向滚动条触控区宽度（16px），供带右侧行内按钮的滚动列表预留独立滚动条槽位（对齐 CSS `scrollbar-gutter: stable`）
pub const SCROLLBAR_SAFE_GUTTER_PX: f32 = 16.0;

pub const RADIUS_SM: f32 = 4.0;
pub const RADIUS_MD: f32 = 8.0;
pub const RADIUS_LG: f32 = 12.0;

// ── 旧版 `tokens.css:36-38` 动效常量真源 ────────────────────────────────────
pub const MOTION_EXIT_MS: u64 = 140;
pub const MOTION_MICRO_MS: u64 = 180;
pub const MOTION_LAYER_MS: u64 = 240;
pub const MOTION_ENTER_MS: u64 = MOTION_MICRO_MS;
pub const MOTION_MENU_EXIT_MS: u64 = MOTION_EXIT_MS;
pub const SKELETON_REVEAL_DELAY_MS: u64 = 180;
pub const TOAST_DURATION_MS: u64 = 3100;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppToastTone {
    Info,
    Success,
    Warning,
    Error,
}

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

/// 修复 `gpui_platform_windows-0.3.0` 中 `window.zoom_window()` 仅单向调用 `SW_MAXIMIZE` 无法还原的问题：
/// 通过 Win32 `IsZoomed(hwnd)` 动态在 `SW_RESTORE` 与 `SW_MAXIMIZE` 间双向切换（同时支持主窗口与独立 Diff 窗口）。
pub fn toggle_window_maximize(window: &mut Window) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::System::Threading::GetCurrentProcessId;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GA_ROOT, GetAncestor, GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId,
            IsZoomed, SW_MAXIMIZE, SW_RESTORE, ShowWindowAsync, WindowFromPoint,
        };

        let cur_pid = GetCurrentProcessId();
        let mut target_hwnd = std::ptr::null_mut();
        let mut pt = POINT { x: 0, y: 0 };
        if GetCursorPos(&mut pt) != 0 {
            let hit = WindowFromPoint(pt);
            if !hit.is_null() {
                let root = GetAncestor(hit, GA_ROOT);
                let cand = if !root.is_null() { root } else { hit };
                let mut pid = 0;
                GetWindowThreadProcessId(cand, &mut pid);
                if pid == cur_pid {
                    target_hwnd = cand;
                }
            }
        }
        if target_hwnd.is_null() {
            let fg = GetForegroundWindow();
            if !fg.is_null() {
                let mut pid = 0;
                GetWindowThreadProcessId(fg, &mut pid);
                if pid == cur_pid {
                    target_hwnd = fg;
                }
            }
        }
        if !target_hwnd.is_null() {
            let cmd = if IsZoomed(target_hwnd) != 0 || window.is_maximized() {
                SW_RESTORE
            } else {
                SW_MAXIMIZE
            };
            ShowWindowAsync(target_hwnd, cmd);
            return;
        }
    }
    window.zoom_window();
}

/// 旧版 `primitives.css:110-116`：Ghost / Toolbar 按钮悬停向 `--color-interactive-mix` 混合 12% 背景，不改文字色
pub fn flat_ghost_variant(cx: &App, fg: Hsla) -> ButtonCustomVariant {
    let p = GitNestPalette::from_cx(cx);
    let hover_bg = p.hover_button_bg(transparent_black());
    ButtonCustomVariant::new(cx)
        .color(transparent_black())
        .foreground(fg)
        .hover_foreground(fg)
        .hover(hover_bg)
        .active(p.surface_3)
}

/// 旧版 `primitives.css:1-31, 110-116`：普通 `.gn-button` 悬停向 `--color-interactive-mix` 混合 12% 背景，不改文字与边框
pub fn flat_outline_variant(cx: &App) -> ButtonCustomVariant {
    let p = GitNestPalette::from_cx(cx);
    let hover_bg = p.hover_button_bg(p.surface_2);
    ButtonCustomVariant::new(cx)
        .color(p.surface_2)
        .foreground(p.text_soft)
        .hover_foreground(p.text_soft)
        .hover(hover_bg)
        .active(p.surface_3)
}

/// 旧版 `primitives.css:83-88, 110-116`：主按钮使用 `computeAccessiblePrimaryButton` 填充色 + 12% 悬停混色
pub fn primary_button_variant(cx: &App) -> ButtonCustomVariant {
    let p = GitNestPalette::from_cx(cx);
    let hover_bg = p.hover_button_bg(p.primary_fill);
    ButtonCustomVariant::new(cx)
        .color(p.primary_fill)
        .foreground(p.on_primary_fill)
        .hover_foreground(p.on_primary_fill)
        .hover(hover_bg)
        .active(hover_bg)
}

/// 旧版 `primitives.css:90-94`：柔和危险按钮（`--red-soft` + `--red` + 12% 悬停混色）
pub fn danger_soft_button_variant(cx: &App) -> ButtonCustomVariant {
    let p = GitNestPalette::from_cx(cx);
    let hover_bg = p.hover_button_bg(p.red_soft);
    ButtonCustomVariant::new(cx)
        .color(p.red_soft)
        .foreground(p.red)
        .hover_foreground(p.red)
        .hover(hover_bg)
        .active(hover_bg)
}

/// 旧版 `primitives.css:96-100`：高强调危险按钮（`--red` + `#ffffff` + 12% 悬停混色）
pub fn danger_strong_button_variant(cx: &App) -> ButtonCustomVariant {
    let p = GitNestPalette::from_cx(cx);
    let white: Hsla = rgb(0xffffff).into();
    let hover_bg = p.hover_button_bg(p.red);
    ButtonCustomVariant::new(cx)
        .color(p.red)
        .foreground(white)
        .hover_foreground(white)
        .hover(hover_bg)
        .active(hover_bg)
}

/// 对齐旧版 `primitives.css:15, 102`：启用态按钮使用 `cursor: pointer`，禁用态同步 `disabled(true)` 与 `cursor: not-allowed`。
pub trait GnButtonCursorExt {
    fn gn_disabled(self, disabled: bool) -> Self;
}

impl GnButtonCursorExt for Button {
    fn gn_disabled(self, disabled: bool) -> Self {
        use gpui_kit::component::Disableable as _;
        if disabled {
            self.disabled(true).cursor_not_allowed()
        } else {
            self.disabled(false).cursor_pointer()
        }
    }
}

/// 1:1 对齐旧版 `primitives.css:661-686` `<Input size="small">`：
/// 高度 `32px`（而非 `gpui-component` `.small()` 的 `24px`）、圆角 `8px`、底色 `--surface-2`、`1px` `--border`、聚焦仅单层 `--color-focus`。
pub fn gn_input_small_p(state: &Entity<InputState>, p: GitNestPalette) -> Input {
    Input::new(state)
        .h(px(CONTROL_H_COMPACT))
        .px(px(8.))
        .py(px(0.))
        .rounded(px(RADIUS_MD))
        .bg(p.surface_2)
        .border_1()
        .border_color(p.border)
}

pub fn gn_input_small(state: &Entity<InputState>, cx: &App) -> Input {
    gn_input_small_p(state, GitNestPalette::from_cx(cx))
}

/// 1:1 对齐旧版 `primitives.css:661-680` `<Input>` 默认 `regular` 档位：高度 `35px`、内边距 `12px`、圆角 `8px`、底色 `--surface-2`。
pub fn gn_input_regular_p(state: &Entity<InputState>, p: GitNestPalette) -> Input {
    Input::new(state)
        .h(px(CONTROL_H_REGULAR))
        .px(px(12.))
        .py(px(0.))
        .rounded(px(RADIUS_MD))
        .bg(p.surface_2)
        .border_1()
        .border_color(p.border)
}

pub fn gn_input_regular(state: &Entity<InputState>, cx: &App) -> Input {
    gn_input_regular_p(state, GitNestPalette::from_cx(cx))
}

/// 1:1 对齐旧版 `primitives.css:688-693` `<Input size="large">` 档位：高度 `40px`、字号 `16px`（`--font-size-emphasis`）、内边距 `16px`、圆角 `8px`、底色 `--surface-2`。
pub fn gn_input_large(state: &Entity<InputState>, cx: &App) -> Input {
    let p = GitNestPalette::from_cx(cx);
    Input::new(state)
        .large()
        .h(px(CONTROL_H_LARGE))
        .px(px(16.))
        .py(px(0.))
        .rounded(px(RADIUS_MD))
        .bg(p.surface_2)
        .border_1()
        .border_color(p.border)
}

/// 1:1 对齐旧版 `primitives.css:18, 33-51` 按钮三档字号：
/// - `small (32px)` -> `12px` (`--font-size-caption`)
/// - `medium (35px)` -> `14px` (`--font-size-body`)
/// - `large (40px)` -> `16px` (`--font-size-emphasis`)
pub fn style_rect_button(btn: Button, height: f32, compact: bool, viewport_w: f32) -> Button {
    let h_pad = if compact {
        CONTROL_PX_COMPACT
    } else {
        responsive_control_px(viewport_w)
    };
    let sized_btn = if height <= CONTROL_H_COMPACT + 0.5 {
        btn.xsmall()
    } else if height >= CONTROL_H_LARGE - 0.5 {
        btn.large()
    } else {
        btn.with_size(gpui_kit::component::Size::Medium)
    };
    sized_btn
        .h(px(height))
        .px(px(h_pad))
        .gap(px(BUTTON_ICON_GAP))
        .rounded(px(RADIUS_MD))
        .focus_ring(false)
        .cursor_pointer()
}

/// 单行可滑动框选并 `Ctrl+C` 复制的文本组件（基于 `gpui-component` `Label::selectable(true)` + `TextSelectionLayer`）：
/// 采用 `overflow_x_scroll` + `whitespace_nowrap` + `cursor_text`，避免 `TextOverflow` 截断底层字符，拖拽到边缘可自动滚选完整路径。
pub fn selectable_text_line(
    id_prefix: &'static str,
    text: impl Into<SharedString>,
    fg: Hsla,
) -> Stateful<Div> {
    let text: SharedString = text.into();
    let label_id: ElementId = (ElementId::from(id_prefix), text.clone()).into();
    div()
        .id(id_prefix)
        .min_w_0()
        .overflow_x_scroll()
        .whitespace_nowrap()
        .cursor_text()
        .text_color(fg)
        .child(
            Label::new(text)
                .id(label_id)
                .selectable(true)
                .text_color(fg)
                .whitespace_nowrap()
                .cursor_text(),
        )
}

/// 1:1 对齐旧版 `diff-workspace.css:360-366` 与 `diff-viewer.css:335`（`direction: rtl; text-overflow: ellipsis; text-align: left`）：
/// 路径超出容器宽度时从左侧开头省略（`…/java/fai/app/ScCutDef.java`），始终完整保留末尾真实文件名。
pub fn start_ellipsis_path(text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis_start()
        .child(text.into())
}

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
        .border_color(p.border_soft)
}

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

pub fn flat_icon_button(id: impl Into<ElementId>, size_px: f32, active: bool, cx: &App) -> Button {
    let p = GitNestPalette::from_cx(cx);
    let fg = if active { p.text } else { p.muted };
    let bg = if active {
        p.accent_soft
    } else {
        transparent_black()
    };
    let hover_bg = p.hover_button_bg(bg);
    let hit = size_px.max(CONTROL_H_COMPACT);
    Button::new(id)
        .w(px(hit))
        .h(px(hit))
        .p(px(0.))
        .rounded(px(RADIUS_MD))
        .focus_ring(false)
        .cursor_pointer()
        .custom(
            ButtonCustomVariant::new(cx)
                .color(bg)
                .foreground(fg)
                .hover_foreground(fg)
                .hover(hover_bg)
                .active(p.surface_3),
        )
        .when(active, |b| {
            b.bg(p.accent_soft)
                .border_1()
                .border_color(p.accent.opacity(0.30))
        })
}

pub fn flat_card(p: GitNestPalette) -> Div {
    div()
        .p(px(CARD_NESTING_PAD))
        .rounded(px(RADIUS_LG))
        .bg(p.surface)
        .border_1()
        .border_color(p.border_soft)
}

pub fn filter_bar_row() -> Div {
    div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_start()
        .gap(px(8.))
}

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

pub fn table_data_cell() -> Div {
    div()
        .min_w_0()
        .flex()
        .items_center()
        .justify_start()
        .gap(px(6.))
}

pub fn table_action_cell() -> Div {
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_start()
        .gap(px(6.))
}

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
                .child(Skeleton::new().w(px(72.)).h(px(14.)).rounded(px(RADIUS_SM)))
                .child(Skeleton::new().w(px(56.)).h(px(22.)).rounded(px(RADIUS_SM))),
        );
    }
    list
}

/// 1:1 对应旧版 `App.tsx::AppPageLoadingFallback` 的布局类别与中文无障碍标签
pub fn page_loading_meta(
    surface: ActiveMainSurface,
    workspace_tab: WorkspaceTabPreference,
    repo_tab: RepoWorkbenchTab,
) -> (&'static str, &'static str) {
    match surface {
        ActiveMainSurface::RepositoryWorkbench if repo_tab == RepoWorkbenchTab::Changes => {
            ("changes", "正在读取变更工作区")
        }
        ActiveMainSurface::Settings => ("settings", "正在读取应用设置"),
        ActiveMainSurface::Operations => ("list", "正在读取操作中心"),
        ActiveMainSurface::WorkspaceMatrix => {
            if workspace_tab == WorkspaceTabPreference::Overview {
                ("overview", "正在读取 Workspace 概览")
            } else {
                ("list", "正在读取 Workspace")
            }
        }
        ActiveMainSurface::RepositoryWorkbench => match repo_tab {
            RepoWorkbenchTab::Overview => ("overview", "正在读取仓库概览"),
            RepoWorkbenchTab::History => ("list", "正在读取提交历史"),
            RepoWorkbenchTab::BranchesAndStashes => ("list", "正在读取分支"),
            RepoWorkbenchTab::Worktrees => ("list", "正在读取 Worktree"),
            RepoWorkbenchTab::Changes => ("changes", "正在读取变更工作区"),
        },
    }
}

fn render_loading_panel_rows(count: usize, p: GitNestPalette) -> Div {
    let mut list = div().w_full().flex().flex_col();
    for ix in 0..count {
        list = list.child(
            div()
                .w_full()
                .min_h(px(52.))
                .px_4()
                .py_3()
                .flex()
                .items_center()
                .justify_between()
                .gap_4()
                .when(ix + 1 < count, |el| {
                    el.border_b_1().border_color(p.border_soft)
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            Skeleton::new()
                                .w(relative(0.68))
                                .h(px(11.))
                                .rounded(px(RADIUS_SM)),
                        )
                        .child(
                            Skeleton::new()
                                .w(relative(0.48))
                                .h(px(9.))
                                .rounded(px(999.)),
                        ),
                )
                .child(Skeleton::new().w(px(96.)).h(px(18.)).rounded(px(RADIUS_SM))),
        );
    }
    list
}

fn render_diff_workspace_skeleton(commit_panel_height: u32, p: GitNestPalette) -> AnyElement {
    let commit_h = (commit_panel_height.clamp(132, 420)) as f32;
    div()
        .id("app-page-loading-skeleton")
        .test_support()
        .role(Role::Status)
        .aria_label("正在读取变更工作区")
        .size_full()
        .flex()
        .overflow_hidden()
        .child(
            div()
                .w(px(308.))
                .h_full()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .bg(p.surface)
                .border_r_1()
                .border_color(p.border_soft)
                .child(
                    div()
                        .h(px(44.))
                        .px_3()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .border_b_1()
                        .border_color(p.border_soft)
                        .child(
                            Skeleton::new()
                                .flex_1()
                                .h(px(CONTROL_H_COMPACT))
                                .rounded(px(RADIUS_MD)),
                        )
                        .children((0..4).map(|_| {
                            Skeleton::new()
                                .w(px(CONTROL_H_COMPACT))
                                .h(px(CONTROL_H_COMPACT))
                                .rounded(px(RADIUS_MD))
                        })),
                )
                .child(div().flex_1().p_2().child(skeleton_list_rows(6, 34.0, p)))
                .child(
                    div()
                        .h(px(commit_h))
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .border_t_1()
                        .border_color(p.border_soft)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(Skeleton::new().w(px(92.)).h(px(14.)).rounded(px(RADIUS_SM)))
                                .child(Skeleton::new().w(px(56.)).h(px(18.)).rounded(px(999.))),
                        )
                        .child(Skeleton::new().flex_1().w_full().rounded(px(RADIUS_MD)))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    Skeleton::new()
                                        .w(px(CONTROL_H_REGULAR))
                                        .h(px(CONTROL_H_REGULAR))
                                        .rounded(px(RADIUS_MD)),
                                )
                                .child(
                                    Skeleton::new()
                                        .flex_1()
                                        .h(px(CONTROL_H_REGULAR))
                                        .rounded(px(RADIUS_MD)),
                                ),
                        ),
                ),
        )
        .child(
            div()
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .bg(p.code_bg)
                .child(
                    div()
                        .h(px(CONTROL_H_LARGE))
                        .px_4()
                        .flex()
                        .items_center()
                        .justify_between()
                        .bg(p.surface)
                        .border_b_1()
                        .border_color(p.border_soft)
                        .child(
                            Skeleton::new()
                                .w(px(220.))
                                .h(px(14.))
                                .rounded(px(RADIUS_SM)),
                        )
                        .child(Skeleton::new().w(px(76.)).h(px(18.)).rounded(px(RADIUS_SM))),
                )
                .child(
                    div().flex_1().p_4().flex().flex_col().gap_2p5().children(
                        [0.62, 0.48, 0.78, 0.54, 0.70, 0.40, 0.66, 0.52]
                            .into_iter()
                            .map(|w| {
                                Skeleton::new()
                                    .w(relative(w))
                                    .h(px(13.))
                                    .rounded(px(RADIUS_SM))
                            }),
                    ),
                ),
        )
        .into_any_element()
}

/// 1:1 还原旧版 `App.tsx::AppPageLoadingFallback` 各主要页面布局匹配骨架屏
pub fn render_page_loading_skeleton(
    surface: ActiveMainSurface,
    workspace_tab: WorkspaceTabPreference,
    repo_tab: RepoWorkbenchTab,
    commit_panel_height: u32,
    p: GitNestPalette,
) -> AnyElement {
    let (layout, label) = page_loading_meta(surface, workspace_tab, repo_tab);
    if layout == "changes" {
        return render_diff_workspace_skeleton(commit_panel_height, p);
    }
    if layout == "settings" {
        return div()
            .id("app-page-loading-skeleton")
            .test_support()
            .role(Role::Status)
            .aria_label(label)
            .size_full()
            .p(px(PAGE_SAFE_MARGIN))
            .flex()
            .gap_4()
            .overflow_hidden()
            .child(
                div()
                    .w(px(228.))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(Skeleton::new().w(px(96.)).h(px(28.)).rounded(px(RADIUS_SM)))
                            .child(Skeleton::new().w_full().h(px(10.)).rounded(px(999.)))
                            .child(
                                Skeleton::new()
                                    .w(relative(0.72))
                                    .h(px(10.))
                                    .rounded(px(999.)),
                            ),
                    )
                    .child(
                        div()
                            .rounded(px(RADIUS_LG))
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.border_soft)
                            .overflow_hidden()
                            .child(render_loading_panel_rows(5, p)),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .children((0..3).map(|_| {
                        div()
                            .rounded(px(RADIUS_LG))
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.border_soft)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h(px(CONTROL_H_LARGE))
                                    .px_4()
                                    .flex()
                                    .items_center()
                                    .border_b_1()
                                    .border_color(p.border_soft)
                                    .child(
                                        Skeleton::new()
                                            .w(relative(0.40))
                                            .h(px(12.))
                                            .rounded(px(RADIUS_SM)),
                                    ),
                            )
                            .child(render_loading_panel_rows(3, p))
                    })),
            )
            .into_any_element();
    }

    let is_overview = layout == "overview";
    div()
        .id("app-page-loading-skeleton")
        .test_support()
        .role(Role::Status)
        .aria_label(label)
        .size_full()
        .p(px(PAGE_SAFE_MARGIN))
        .flex()
        .flex_col()
        .gap_6()
        .overflow_hidden()
        .child(
            div()
                .max_w(px(680.))
                .flex()
                .flex_col()
                .gap_2()
                .child(Skeleton::new().w(px(112.)).h(px(10.)).rounded(px(999.)))
                .child(
                    Skeleton::new()
                        .w(px(260.))
                        .h(px(24.))
                        .rounded(px(RADIUS_SM)),
                )
                .child(Skeleton::new().w(px(440.)).h(px(10.)).rounded(px(999.))),
        )
        .when(is_overview, |el| {
            el.child(div().w_full().flex().gap_3().children((0..4).map(|_| {
                div()
                    .flex_1()
                    .min_h(px(104.))
                    .p_4()
                    .rounded(px(RADIUS_LG))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border_soft)
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        Skeleton::new()
                            .w(relative(0.48))
                            .h(px(10.))
                            .rounded(px(RADIUS_SM)),
                    )
                    .child(
                        Skeleton::new()
                            .w(relative(0.32))
                            .h(px(24.))
                            .rounded(px(RADIUS_SM)),
                    )
                    .child(
                        Skeleton::new()
                            .w(relative(0.72))
                            .h(px(9.))
                            .rounded(px(RADIUS_SM)),
                    )
            })))
        })
        .child(
            div()
                .w_full()
                .rounded(px(RADIUS_LG))
                .bg(p.surface)
                .border_1()
                .border_color(p.border_soft)
                .overflow_hidden()
                .child(
                    div()
                        .h(px(CONTROL_H_LARGE))
                        .px_4()
                        .flex()
                        .items_center()
                        .justify_between()
                        .border_b_1()
                        .border_color(p.border_soft)
                        .child(
                            Skeleton::new()
                                .w(px(180.))
                                .h(px(14.))
                                .rounded(px(RADIUS_SM)),
                        )
                        .child(Skeleton::new().w(px(110.)).h(px(10.)).rounded(px(999.))),
                )
                .child(render_loading_panel_rows(5, p)),
        )
        .into_any_element()
}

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

pub fn no_results_state_block(
    icon: impl IntoElement,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    clear_action: AnyElement,
    p: GitNestPalette,
) -> Div {
    empty_state_block(icon, title, description, Some(clear_action), p)
}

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

/// 旧版 `primitives.css:912-935`、`overlays.css:240,574` 与 `file-history.css:1,7` 弹窗宽高真源：
/// - `.gn-dialog` 默认 `complex`: `width: min(720px, calc(100vw - 48px))`
/// - `[data-size="compact"]`: `520px`
/// - `[data-size="target"]`: `560px`
/// - `[data-size="information"]`: `620px`
/// - `.gn-dialog`: `max-height: min(680px, calc(100vh - 48px))`
/// - `.gn-dialog.file-history-dialog`: `width: min(1180px, calc(100vw - 48px)); max-height: min(880px, calc(100vh - 48px))`
pub const DIALOG_W_COMPACT: f32 = 520.0;
pub const DIALOG_W_TARGET: f32 = 560.0;
pub const DIALOG_W_INFORMATION: f32 = 620.0;
pub const DIALOG_W_COMPLEX: f32 = 720.0;
pub const DIALOG_W_FILE_HISTORY: f32 = 1180.0;
pub const DIALOG_MAX_H: f32 = 680.0;
pub const DIALOG_MAX_H_FILE_HISTORY: f32 = 880.0;
pub const DIALOG_VIEWPORT_MARGIN: f32 = 48.0;
pub const DIALOG_NOTES_MAX_H: f32 = 180.0;

pub fn dialog_surface_max_h(viewport_h: f32, cap: f32) -> f32 {
    (viewport_h - DIALOG_VIEWPORT_MARGIN).clamp(240.0, cap)
}

/// 由于 `gpui-component` 的 `Dialog::render` 在 `refine_style` 之后硬编码覆写了外层 `max_h(view_size.height - 32px)`，
/// 通过约束弹窗主体 `max_h`（含 `overflow_y_scrollbar` 自适应短内容收缩、长内容截断滚动）严格保证总高度不超过 `min(680px, calc(100vh - 48px))`。
pub fn dialog_body_max_h(window: &Window, has_footer: bool) -> f32 {
    let vp_h = f32::from(window.viewport_size().height);
    let chrome_h = if has_footer { 112.0 } else { 64.0 };
    (dialog_surface_max_h(vp_h, DIALOG_MAX_H) - chrome_h).max(140.0)
}

/// 旧版 `overlays.css:240` `.branch-switch-list { max-height: min(360px, 42vh); }`
pub fn branch_switch_list_max_h(window: &Window) -> f32 {
    let vp_h = f32::from(window.viewport_size().height);
    (vp_h * 0.42).clamp(160.0, 360.0)
}

/// 旧版 `file-history.css:1,7` `.file-history-layout { min-height: 320px; height: min(65vh, 720px); }`
pub fn file_history_layout_h(window: &Window) -> f32 {
    let vp_h = f32::from(window.viewport_size().height);
    let max_inner = (dialog_surface_max_h(vp_h, DIALOG_MAX_H_FILE_HISTORY) - 108.0).max(240.0);
    (vp_h * 0.65).clamp(320.0, 720.0).min(max_inner)
}

/// 旧版 `Dialog.tsx`：默认允许点击遮罩与 Esc 关闭（仅在 busy/dismissDisabled 时锁定）
pub fn configure_container_dialog(dialog: Dialog, width: f32) -> Dialog {
    dialog
        .w(px(width))
        .entrance(DialogEntrance::FadeSlide)
        .overlay_closable(true)
}

pub fn configure_busy_dialog(dialog: Dialog, width: f32, busy: bool) -> Dialog {
    dialog
        .w(px(width))
        .entrance(DialogEntrance::FadeSlide)
        .overlay_closable(!busy)
        .keyboard(!busy)
}

pub fn configure_info_dialog(dialog: Dialog, width: f32, overlay_closable: bool) -> Dialog {
    dialog
        .w(px(width))
        .entrance(DialogEntrance::FadeSlide)
        .overlay_closable(overlay_closable)
}

/// 旧版 `Toast.tsx`：全局共享顶层消息提示（3100ms 自动消失，支持手动关闭，default/success/warning/error 色调）
pub fn push_app_toast(
    window: &mut Window,
    cx: &mut App,
    title: impl Into<SharedString>,
    message: impl Into<SharedString>,
    tone: AppToastTone,
) {
    let kind = match tone {
        AppToastTone::Info => NotificationType::Info,
        AppToastTone::Success => NotificationType::Success,
        AppToastTone::Warning => NotificationType::Warning,
        AppToastTone::Error => NotificationType::Error,
    };
    let note = Notification::new()
        .with_type(kind)
        .title(title.into())
        .message(message.into())
        .autohide(true);
    window.push_notification(note, cx);
}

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

pub fn win_display_path(raw: &str) -> String {
    if raw.as_bytes().get(1) == Some(&b':') {
        raw.replace('/', "\\")
    } else {
        raw.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn legacy_tokens_css_dimensions_and_motion_constants_match_baseline() {
        assert_eq!(CONTROL_H_COMPACT, 32.0);
        assert_eq!(CONTROL_H_REGULAR, 35.0);
        assert_eq!(CONTROL_H_LARGE, 40.0);
        assert_eq!(PAGE_SAFE_MARGIN, 12.0);
        assert_eq!(RADIUS_SM, 4.0);
        assert_eq!(RADIUS_MD, 8.0);
        assert_eq!(RADIUS_LG, 12.0);
        assert_eq!(MOTION_EXIT_MS, 140);
        assert_eq!(MOTION_MICRO_MS, 180);
        assert_eq!(MOTION_LAYER_MS, 240);
        assert_eq!(DIALOG_W_COMPACT, 520.0);
        assert_eq!(DIALOG_W_TARGET, 560.0);
        assert_eq!(DIALOG_W_INFORMATION, 620.0);
        assert_eq!(DIALOG_W_COMPLEX, 720.0);
        assert_eq!(DIALOG_W_FILE_HISTORY, 1180.0);
        assert_eq!(DIALOG_MAX_H, 680.0);
        assert_eq!(DIALOG_MAX_H_FILE_HISTORY, 880.0);
        assert_eq!(DIALOG_NOTES_MAX_H, 180.0);
        assert_eq!(dialog_surface_max_h(1080.0, DIALOG_MAX_H), 680.0);
        assert_eq!(dialog_surface_max_h(600.0, DIALOG_MAX_H), 552.0);
    }

    #[core::prelude::v1::test]
    fn page_loading_meta_matches_legacy_app_page_loading_fallback() {
        assert_eq!(
            page_loading_meta(
                ActiveMainSurface::Settings,
                WorkspaceTabPreference::Overview,
                RepoWorkbenchTab::Overview,
            ),
            ("settings", "正在读取应用设置")
        );
        assert_eq!(
            page_loading_meta(
                ActiveMainSurface::Operations,
                WorkspaceTabPreference::Overview,
                RepoWorkbenchTab::Overview,
            ),
            ("list", "正在读取操作中心")
        );
        assert_eq!(
            page_loading_meta(
                ActiveMainSurface::WorkspaceMatrix,
                WorkspaceTabPreference::Overview,
                RepoWorkbenchTab::Overview,
            ),
            ("overview", "正在读取 Workspace 概览")
        );
        assert_eq!(
            page_loading_meta(
                ActiveMainSurface::WorkspaceMatrix,
                WorkspaceTabPreference::Repositories,
                RepoWorkbenchTab::Overview,
            ),
            ("list", "正在读取 Workspace")
        );
        assert_eq!(
            page_loading_meta(
                ActiveMainSurface::RepositoryWorkbench,
                WorkspaceTabPreference::Overview,
                RepoWorkbenchTab::Changes,
            ),
            ("changes", "正在读取变更工作区")
        );
        assert_eq!(
            page_loading_meta(
                ActiveMainSurface::RepositoryWorkbench,
                WorkspaceTabPreference::Overview,
                RepoWorkbenchTab::History,
            ),
            ("list", "正在读取提交历史")
        );
    }
}
