use crate::app::GitNestApp;
use crate::icons::{icon_check, icon_layers, icon_moon, icon_sparkles, icon_sun, icon_undo};
use crate::theme::{
    CURATED_ACCENT_SWATCHES, CURATED_CANVAS_SWATCHES, ColorSwatchDef, GitNestPalette,
    THEME_PRESETS, ThemePresetDef, contrast_ratio_rgb, derive_palette, evaluate_palette_contrast,
    hsla_to_hex, is_theme_preset_active, normalize_hex_color, parse_hex_rgb, rgb_to_hsla,
};
use crate::ui_primitives::{CONTROL_H_COMPACT, gn_input_small_p};
use gitnest_core::ThemePolarity;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _,
    color_picker::{ColorPicker, ColorPickerState},
    input::InputState,
    tooltip::Tooltip,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeGalleryFilter {
    #[default]
    All,
    Dark,
    Light,
}

impl ThemeGalleryFilter {
    pub fn matches(self, mode: ThemePolarity) -> bool {
        match self {
            Self::All => true,
            Self::Dark => mode == ThemePolarity::Dark,
            Self::Light => mode == ThemePolarity::Light,
        }
    }
}

pub fn render_preset_filter_pills(
    current: ThemeGalleryFilter,
    p: GitNestPalette,
    cx: &mut Context<GitNestApp>,
) -> AnyElement {
    let dark_count = THEME_PRESETS
        .iter()
        .filter(|pr| pr.mode == ThemePolarity::Dark)
        .count();
    let light_count = THEME_PRESETS.len().saturating_sub(dark_count);
    let items = [
        (
            "theme-filter-all",
            ThemeGalleryFilter::All,
            format!("全部 {}", THEME_PRESETS.len()),
        ),
        (
            "theme-filter-dark",
            ThemeGalleryFilter::Dark,
            format!("深色 {dark_count}"),
        ),
        (
            "theme-filter-light",
            ThemeGalleryFilter::Light,
            format!("浅色 {light_count}"),
        ),
    ];

    div()
        .id("theme-gallery-filter-bar")
        .test_support()
        .p(px(3.))
        .rounded(px(9.))
        .bg(p.surface_2)
        .border_1()
        .border_color(p.border_soft)
        .flex()
        .items_center()
        .gap_1()
        .children(items.into_iter().map(|(id, flt, label)| {
            let active = current == flt;
            div()
                .id(id)
                .test_support()
                .role(Role::Button)
                .aria_label(label.clone())
                .h(px(24.))
                .px_2p5()
                .rounded(px(6.))
                .cursor_pointer()
                .bg(if active {
                    p.surface
                } else {
                    transparent_black()
                })
                .border_1()
                .border_color(if active {
                    p.accent.opacity(0.42)
                } else {
                    transparent_black()
                })
                .when(!active, |el| el.hover(|s| s.bg(p.surface_hover)))
                .flex()
                .items_center()
                .justify_center()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.settings_ui.theme_filter = flt;
                    cx.notify();
                }))
                .child(
                    div()
                        .text_xs()
                        .when(active, |t| t.font_semibold())
                        .text_color(if active { p.accent } else { p.muted })
                        .child(label),
                )
        }))
        .into_any_element()
}

pub fn render_theme_studio_hero(
    polarity: ThemePolarity,
    ui_color: Option<&str>,
    bg_color: Option<&str>,
    narrow: bool,
    p: GitNestPalette,
    cx: &mut Context<GitNestApp>,
) -> impl IntoElement {
    let active_preset = THEME_PRESETS
        .iter()
        .find(|pr| is_theme_preset_active(pr, polarity, ui_color, bg_color));
    let has_custom_override = active_preset.is_none() && (ui_color.is_some() || bg_color.is_some());
    let title = active_preset.map_or("自定义混搭主题", |pr| pr.name);
    let subtitle = active_preset.map_or(
        "基于自定义强调色与画布色实时推导 18 级表面与交互色阶",
        |pr| pr.subtitle,
    );
    let report = evaluate_palette_contrast(&p);
    let grade_ok = report.body_ratio >= 4.5 && report.button_ratio >= 4.5;

    let modes = [
        (
            "theme-polarity-dark",
            ThemePolarity::Dark,
            "深色",
            icon_moon(),
        ),
        (
            "theme-polarity-light",
            ThemePolarity::Light,
            "浅色",
            icon_sun(),
        ),
        (
            "theme-polarity-system",
            ThemePolarity::System,
            "跟随系统",
            icon_layers(),
        ),
    ];

    div()
        .id("theme-studio-hero")
        .test_support()
        .w_full()
        .p_4()
        .rounded(px(12.))
        .bg(p.surface_2)
        .border_1()
        .border_color(p.border_soft)
        .flex()
        .when(narrow, |el| el.flex_col())
        .when(!narrow, |el| el.items_center().justify_between())
        .gap_4()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().w(px(8.)).h(px(8.)).rounded(px(99.)).bg(p.accent))
                                .child(div().text_xs().font_medium().text_color(p.accent).child(
                                    if has_custom_override {
                                        "自定义色板激活中"
                                    } else {
                                        "当前主题方案"
                                    },
                                )),
                        )
                        .when(ui_color.is_some() || bg_color.is_some(), |el| {
                            el.child(
                                div()
                                    .id("btn-hero-reset-theme")
                                    .test_support()
                                    .role(Role::Button)
                                    .aria_label("恢复默认配色")
                                    .h(px(24.))
                                    .px_2p5()
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .bg(p.surface)
                                    .border_1()
                                    .border_color(p.border)
                                    .hover(|s| s.bg(p.surface_hover).border_color(p.accent))
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.reset_all_custom_theme_colors(window, cx);
                                    }))
                                    .child(div().text_color(p.muted).child(icon_undo().xsmall()))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(p.text_soft)
                                            .child("恢复默认配色"),
                                    ),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .text_size(px(16.))
                                .font_semibold()
                                .text_color(p.text)
                                .child(title),
                        )
                        .child(div().text_xs().text_color(p.muted).child(subtitle)),
                )
                .child(
                    div()
                        .id("theme-polarity-segmented")
                        .test_support()
                        .p(px(3.))
                        .rounded(px(9.))
                        .bg(p.surface)
                        .border_1()
                        .border_color(p.border_soft)
                        .flex()
                        .items_center()
                        .gap_1()
                        .children(modes.into_iter().map(|(id, target_mode, label, ic)| {
                            let active = polarity == target_mode;
                            div()
                                .id(id)
                                .test_support()
                                .role(Role::Button)
                                .aria_label(label)
                                .flex_1()
                                .h(px(28.))
                                .px_2p5()
                                .rounded(px(6.))
                                .cursor_pointer()
                                .bg(if active {
                                    p.accent_soft
                                } else {
                                    transparent_black()
                                })
                                .border_1()
                                .border_color(if active {
                                    p.accent.opacity(0.45)
                                } else {
                                    transparent_black()
                                })
                                .when(!active, |el| el.hover(|s| s.bg(p.surface_hover)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap_1p5()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.set_theme_polarity_mode(target_mode, window, cx);
                                }))
                                .child(
                                    div()
                                        .text_color(if active { p.accent } else { p.muted })
                                        .child(ic.xsmall()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .when(active, |t| t.font_semibold())
                                        .text_color(if active { p.text } else { p.text_soft })
                                        .child(label),
                                )
                        })),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .h(px(22.))
                                .px_2()
                                .rounded(px(99.))
                                .bg(if grade_ok {
                                    p.green_soft
                                } else {
                                    p.yellow_soft
                                })
                                .text_color(if grade_ok { p.green } else { p.yellow })
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(icon_sparkles().with_size(px(11.)))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .child(format!("WCAG {}", report.grade)),
                                ),
                        )
                        .child(
                            div()
                                .font_family("Cascadia Code")
                                .text_size(px(11.))
                                .text_color(p.muted)
                                .child(format!(
                                    "正文 {:.1}:1 · 次要 {:.1}:1 · 按钮 {:.1}:1",
                                    report.body_ratio, report.muted_ratio, report.button_ratio
                                )),
                        ),
                ),
        )
        .child(render_mini_workbench_stage(narrow, p, cx))
}

fn render_mini_workbench_stage(narrow: bool, p: GitNestPalette, cx: &App) -> impl IntoElement {
    div()
        .when(!narrow, |el| el.w(px(304.)))
        .when(narrow, |el| el.w_full())
        .flex_shrink_0()
        .rounded(px(10.))
        .overflow_hidden()
        .border_1()
        .border_color(p.border)
        .bg(p.canvas)
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(22.))
                .px_2p5()
                .bg(p.titlebar)
                .border_b_1()
                .border_color(p.border_soft)
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(div().w(px(7.)).h(px(7.)).rounded(px(2.)).bg(p.accent))
                        .child(
                            div()
                                .text_size(px(10.))
                                .font_semibold()
                                .text_color(p.text_soft)
                                .child("GitNest"),
                        ),
                )
                .child(
                    div()
                        .h(px(13.))
                        .w(px(82.))
                        .px_1p5()
                        .rounded(px(4.))
                        .bg(p.surface_2)
                        .border_1()
                        .border_color(p.border_soft)
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .w(px(34.))
                                .h(px(3.))
                                .rounded(px(2.))
                                .bg(p.muted.opacity(0.6)),
                        )
                        .child(
                            div()
                                .font_family("Cascadia Code")
                                .text_size(px(8.))
                                .text_color(p.muted)
                                .child("⌘K"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .w(px(5.))
                                .h(px(5.))
                                .rounded(px(99.))
                                .bg(p.muted.opacity(0.45)),
                        )
                        .child(
                            div()
                                .w(px(5.))
                                .h(px(5.))
                                .rounded(px(99.))
                                .bg(p.muted.opacity(0.45)),
                        )
                        .child(
                            div()
                                .w(px(5.))
                                .h(px(5.))
                                .rounded(px(99.))
                                .bg(p.window_close.opacity(0.8)),
                        ),
                ),
        )
        .child(
            div()
                .h(px(114.))
                .w_full()
                .flex()
                .child(
                    div()
                        .w(px(18.))
                        .h_full()
                        .py_2()
                        .bg(p.rail)
                        .border_r_1()
                        .border_color(p.border_soft)
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .child(div().w(px(8.)).h(px(8.)).rounded(px(3.)).bg(p.accent))
                        .child(
                            div()
                                .w(px(8.))
                                .h(px(8.))
                                .rounded(px(3.))
                                .bg(p.muted.opacity(0.35)),
                        )
                        .child(div().flex_1())
                        .child(
                            div()
                                .w(px(8.))
                                .h(px(8.))
                                .rounded(px(99.))
                                .bg(p.yellow.opacity(0.65)),
                        ),
                )
                .child(
                    div()
                        .w(px(74.))
                        .h_full()
                        .p_1p5()
                        .bg(p.sidebar)
                        .border_r_1()
                        .border_color(p.border_soft)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .h(px(18.))
                                .px_1p5()
                                .rounded(px(4.))
                                .bg(p.accent_soft)
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(div().w(px(2.)).h(px(10.)).rounded(px(99.)).bg(p.accent))
                                .child(div().flex_1().h(px(4.)).rounded(px(2.)).bg(p.text))
                                .child(div().w(px(4.)).h(px(4.)).rounded(px(99.)).bg(p.green)),
                        )
                        .child(
                            div()
                                .h(px(16.))
                                .px_1p5()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .w(relative(0.72))
                                        .h(px(3.5))
                                        .rounded(px(2.))
                                        .bg(p.muted.opacity(0.55)),
                                ),
                        )
                        .child(
                            div()
                                .h(px(16.))
                                .px_1p5()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .w(relative(0.56))
                                        .h(px(3.5))
                                        .rounded(px(2.))
                                        .bg(p.muted.opacity(0.4)),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .p_2()
                        .bg(p.canvas)
                        .child(render_mini_workbench_editor_pane(p, cx)),
                ),
        )
}

fn render_mini_workbench_editor_pane(p: GitNestPalette, cx: &App) -> impl IntoElement {
    let syn = &cx.theme().highlight_theme.style.syntax;
    let kw_c = syn.keyword.and_then(|s| s.color).unwrap_or(p.purple);
    let fn_c = syn.function.and_then(|s| s.color).unwrap_or(p.blue);
    let st_c = syn.string.and_then(|s| s.color).unwrap_or(p.green);
    div()
        .size_full()
        .flex()
        .flex_col()
        .justify_between()
        .gap_1p5()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(div().w(px(6.)).h(px(6.)).rounded(px(99.)).bg(p.accent))
                        .child(
                            div()
                                .w(px(10.))
                                .h(px(2.))
                                .rounded(px(1.))
                                .bg(p.accent.opacity(0.5)),
                        )
                        .child(div().w(px(6.)).h(px(6.)).rounded(px(99.)).bg(p.purple))
                        .child(
                            div()
                                .px_1p5()
                                .h(px(14.))
                                .rounded(px(4.))
                                .bg(p.accent_soft)
                                .flex()
                                .items_center()
                                .font_family("Cascadia Code")
                                .text_size(px(9.))
                                .text_color(p.accent)
                                .child("main"),
                        ),
                )
                .child(
                    div()
                        .h(px(16.))
                        .px_2()
                        .rounded(px(4.))
                        .bg(p.primary_fill)
                        .text_color(p.on_primary_fill)
                        .flex()
                        .items_center()
                        .text_size(px(9.))
                        .font_semibold()
                        .child("提交更改"),
                ),
        )
        .child(
            div()
                .flex_1()
                .p_1p5()
                .rounded(px(6.))
                .bg(p.code_bg)
                .border_1()
                .border_color(p.border_soft)
                .flex()
                .flex_col()
                .justify_center()
                .gap_1()
                .child(
                    div()
                        .h(px(11.))
                        .px_1()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(div().w(px(18.)).h(px(3.5)).rounded(px(1.5)).bg(kw_c))
                        .child(div().w(px(28.)).h(px(3.5)).rounded(px(1.5)).bg(fn_c))
                        .child(div().w(px(34.)).h(px(3.5)).rounded(px(1.5)).bg(st_c)),
                )
                .child(
                    div()
                        .h(px(12.))
                        .px_1()
                        .rounded(px(3.))
                        .bg(p.red_soft)
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .font_family("Cascadia Code")
                                .text_size(px(9.))
                                .text_color(p.red)
                                .child("-"),
                        )
                        .child(
                            div()
                                .w(relative(0.58))
                                .h(px(3.5))
                                .rounded(px(1.5))
                                .bg(p.red.opacity(0.75)),
                        ),
                )
                .child(
                    div()
                        .h(px(12.))
                        .px_1()
                        .rounded(px(3.))
                        .bg(p.green_soft)
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .font_family("Cascadia Code")
                                .text_size(px(9.))
                                .text_color(p.green)
                                .child("+"),
                        )
                        .child(
                            div()
                                .w(relative(0.74))
                                .h(px(3.5))
                                .rounded(px(1.5))
                                .bg(p.green.opacity(0.85)),
                        ),
                ),
        )
}

pub fn render_theme_preset_card(
    tile_ix: usize,
    preset: &'static ThemePresetDef,
    is_active: bool,
    p: GitNestPalette,
    cx: &mut Context<GitNestApp>,
) -> impl IntoElement {
    let (_, tp) = derive_palette(
        preset.mode,
        Some(preset.accent_hex),
        Some(preset.bg_hex),
        Some(preset.text_hex),
    );
    let code_rgb = parse_hex_rgb(preset.code_accent_hex).unwrap_or((0x5c, 0xa0, 0xf2));
    let code_acc = rgb_to_hsla(code_rgb.0, code_rgb.1, code_rgb.2);
    let pname = preset.name;
    let psub = preset.subtitle;
    let pmode = preset.mode;
    let pacc = preset.accent_hex;
    let pbg = preset.bg_hex;

    div()
        .id(("theme-preset", tile_ix))
        .test_support()
        .role(Role::Button)
        .aria_label(pname)
        .flex_1()
        .min_w_0()
        .p_2p5()
        .gap_2()
        .rounded(px(10.))
        .cursor_pointer()
        .border_1()
        .border_color(if is_active { p.accent } else { p.border_soft })
        .bg(if is_active {
            p.accent_soft
        } else {
            p.surface_2
        })
        .when(!is_active, |el| {
            el.hover(|s| s.bg(p.surface_hover).border_color(p.border))
        })
        .flex()
        .flex_col()
        .on_click(cx.listener(move |this, _, window, cx| {
            this.apply_theme_preset(pmode, pname, pacc, pbg, window, cx);
        }))
        .child(
            div()
                .relative()
                .w_full()
                .h(px(84.))
                .rounded(px(7.))
                .overflow_hidden()
                .bg(tp.canvas)
                .border_1()
                .border_color(tp.border)
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(16.))
                        .px_2()
                        .bg(tp.titlebar)
                        .border_b_1()
                        .border_color(tp.border_soft)
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(div().w(px(5.)).h(px(5.)).rounded(px(99.)).bg(tp.accent))
                                .child(
                                    div()
                                        .w(px(22.))
                                        .h(px(3.))
                                        .rounded(px(1.5))
                                        .bg(tp.text_soft.opacity(0.6)),
                                ),
                        )
                        .child(div().w(px(28.)).h(px(7.)).rounded(px(3.)).bg(tp.surface_2)),
                )
                .child(
                    div()
                        .flex_1()
                        .w_full()
                        .flex()
                        .child(
                            div()
                                .w(px(36.))
                                .h_full()
                                .p_1p5()
                                .bg(tp.sidebar)
                                .border_r_1()
                                .border_color(tp.border_soft)
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .h(px(11.))
                                        .px_1()
                                        .rounded(px(3.))
                                        .bg(tp.accent_soft)
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            div()
                                                .w(px(2.))
                                                .h(px(6.))
                                                .rounded(px(99.))
                                                .bg(tp.accent),
                                        )
                                        .child(
                                            div().flex_1().h(px(3.)).rounded(px(1.5)).bg(tp.text),
                                        ),
                                )
                                .child(
                                    div()
                                        .w(relative(0.75))
                                        .h(px(3.))
                                        .rounded(px(1.5))
                                        .bg(tp.muted.opacity(0.55)),
                                )
                                .child(
                                    div()
                                        .w(relative(0.55))
                                        .h(px(3.))
                                        .rounded(px(1.5))
                                        .bg(tp.muted.opacity(0.38)),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .h_full()
                                .p_2()
                                .bg(tp.canvas)
                                .flex()
                                .flex_col()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            div()
                                                .w(px(22.))
                                                .h(px(4.))
                                                .rounded(px(1.5))
                                                .bg(code_acc),
                                        )
                                        .child(
                                            div()
                                                .w(relative(0.45))
                                                .h(px(4.))
                                                .rounded(px(1.5))
                                                .bg(tp.text.opacity(0.82)),
                                        ),
                                )
                                .child(
                                    div()
                                        .h(px(10.))
                                        .px_1()
                                        .rounded(px(2.5))
                                        .bg(tp.green_soft)
                                        .flex()
                                        .items_center()
                                        .child(
                                            div()
                                                .w(relative(0.68))
                                                .h(px(3.5))
                                                .rounded(px(1.5))
                                                .bg(tp.green.opacity(0.85)),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .w(relative(0.42))
                                                .h(px(3.5))
                                                .rounded(px(1.5))
                                                .bg(tp.muted.opacity(0.55)),
                                        )
                                        .child(
                                            div()
                                                .w(px(24.))
                                                .h(px(10.))
                                                .rounded(px(3.))
                                                .bg(tp.primary_fill),
                                        ),
                                ),
                        ),
                )
                .when(is_active, |el| {
                    el.child(
                        div()
                            .absolute()
                            .top(px(5.))
                            .right(px(5.))
                            .w(px(18.))
                            .h(px(18.))
                            .rounded(px(99.))
                            .bg(tp.primary_fill)
                            .text_color(tp.on_primary_fill)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon_check().with_size(px(11.))),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1p5()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .truncate()
                                .text_color(if is_active { p.accent } else { p.text })
                                .child(pname),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(palette_ring_dot(tp.canvas, tp.border))
                                .child(palette_ring_dot(code_acc, tp.border))
                                .child(palette_ring_dot(tp.accent, tp.border)),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .truncate()
                        .text_color(p.muted)
                        .child(psub),
                ),
        )
}

fn palette_ring_dot(fill: Hsla, ring: Hsla) -> Div {
    div()
        .w(px(10.))
        .h(px(10.))
        .rounded(px(99.))
        .bg(fill)
        .border_1()
        .border_color(ring)
}

pub fn render_custom_color_studio(
    ui_color: Option<&str>,
    bg_color: Option<&str>,
    ui_picker: &Entity<ColorPickerState>,
    bg_picker: &Entity<ColorPickerState>,
    ui_hex_input: &Entity<InputState>,
    bg_hex_input: &Entity<InputState>,
    narrow: bool,
    p: GitNestPalette,
    cx: &mut Context<GitNestApp>,
) -> impl IntoElement {
    let ui_norm = normalize_hex_color(ui_color);
    let bg_norm = normalize_hex_color(bg_color);

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .w_full()
                .flex()
                .when(narrow, |el| el.flex_col())
                .gap_3()
                .child(render_color_channel_card(
                    true,
                    "界面强调色",
                    "驱动主操作按钮、活动导航条、焦点边框与提交图主分支泳道。",
                    "选择界面颜色",
                    "picker-ui-color",
                    ui_picker,
                    "input-ui-hex-wrap",
                    ui_hex_input,
                    ui_norm.as_deref(),
                    CURATED_ACCENT_SWATCHES,
                    "btn-reset-ui-color",
                    "强调色恢复默认",
                    p,
                    cx,
                ))
                .child(render_color_channel_card(
                    false,
                    "画布背景色",
                    "自动感知明暗极性并联动推导侧边栏、卡片层级、代码区与高对比文本。",
                    "选择背景颜色",
                    "picker-bg-color",
                    bg_picker,
                    "input-bg-hex-wrap",
                    bg_hex_input,
                    bg_norm.as_deref(),
                    CURATED_CANVAS_SWATCHES,
                    "btn-reset-bg-color",
                    "背景色恢复默认",
                    p,
                    cx,
                )),
        )
        .child(render_derived_palette_strip(p))
}

#[allow(clippy::too_many_arguments)]
fn render_color_channel_card(
    is_ui_channel: bool,
    title: &'static str,
    description: &'static str,
    aria_label: &'static str,
    picker_wrap_id: &'static str,
    picker_state: &Entity<ColorPickerState>,
    input_wrap_id: &'static str,
    hex_input: &Entity<InputState>,
    active_hex: Option<&str>,
    swatches: &'static [ColorSwatchDef],
    reset_btn_id: &'static str,
    reset_aria_label: &'static str,
    p: GitNestPalette,
    cx: &mut Context<GitNestApp>,
) -> impl IntoElement {
    let has_override = active_hex.is_some();
    let status_text = active_hex.map_or_else(
        || "跟随当前预设".to_string(),
        |h| format!("自定义 {}", h.to_ascii_uppercase()),
    );

    div()
        .flex_1()
        .min_w_0()
        .p_3p5()
        .rounded(px(10.))
        .bg(p.surface_2)
        .border_1()
        .border_color(if has_override {
            p.accent.opacity(0.38)
        } else {
            p.border_soft
        })
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_semibold()
                                        .text_color(p.text)
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .h(px(20.))
                                        .px_2()
                                        .rounded(px(99.))
                                        .bg(if has_override {
                                            p.accent_soft
                                        } else {
                                            p.surface_3
                                        })
                                        .font_family("Cascadia Code")
                                        .text_size(px(10.))
                                        .text_color(if has_override { p.accent } else { p.muted })
                                        .flex()
                                        .items_center()
                                        .child(status_text),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .line_height(px(17.))
                                .text_color(p.muted)
                                .child(description),
                        ),
                )
                .child(
                    div()
                        .id(reset_btn_id)
                        .test_support()
                        .role(Role::Button)
                        .aria_label(reset_aria_label)
                        .h(px(CONTROL_H_COMPACT))
                        .px_2p5()
                        .rounded(px(8.))
                        .bg(p.surface)
                        .border_1()
                        .border_color(p.border)
                        .text_color(if has_override {
                            p.text_soft
                        } else {
                            p.text_disabled
                        })
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_1()
                        .when(!has_override, |el| el.opacity(0.55).cursor_not_allowed())
                        .when(has_override, |el| {
                            el.cursor_pointer()
                                .hover(|s| s.bg(p.surface_hover).border_color(p.accent))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.reset_single_custom_color(is_ui_channel, window, cx);
                                }))
                        })
                        .child(icon_undo().with_size(px(12.)))
                        .child(div().text_xs().font_medium().child("恢复默认")),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id(picker_wrap_id)
                        .test_support()
                        .aria_label(aria_label)
                        .child(
                            ColorPicker::new(picker_state)
                                .accessibility_label(aria_label)
                                .small(),
                        ),
                )
                .child(
                    div()
                        .id(input_wrap_id)
                        .test_support()
                        .flex_1()
                        .max_w(px(210.))
                        .font_family("Cascadia Code")
                        .child(gn_input_small_p(hex_input, p)),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.muted)
                        .child("灵感色卡"),
                )
                .child(div().flex().flex_wrap().items_center().gap_1p5().children(
                    swatches.iter().enumerate().map(|(ix, sw)| {
                        let rgb_c = parse_hex_rgb(sw.hex).unwrap_or((0x2e, 0xc4, 0xb6));
                        let fill = rgb_to_hsla(rgb_c.0, rgb_c.1, rgb_c.2);
                        let selected =
                            active_hex.is_some_and(|cur| cur.eq_ignore_ascii_case(sw.hex));
                        let check_fg: Hsla = if contrast_ratio_rgb(rgb_c, (255, 255, 255)) >= 3.6 {
                            rgb(0xffffff).into()
                        } else {
                            rgb(0x071411).into()
                        };
                        let tip_text = format!("{} ({})", sw.label, sw.hex.to_ascii_uppercase());
                        let hex_str = sw.hex;
                        let id_prefix = if is_ui_channel {
                            "ui-swatch"
                        } else {
                            "bg-swatch"
                        };
                        div()
                            .id((id_prefix, ix))
                            .test_support()
                            .role(Role::Button)
                            .aria_label(sw.label)
                            .w(px(24.))
                            .h(px(24.))
                            .rounded(px(7.))
                            .cursor_pointer()
                            .bg(fill)
                            .border_1()
                            .border_color(if selected {
                                p.text
                            } else {
                                gpui_kit::hsla(0.0, 0.0, 0.5, 0.28)
                            })
                            .hover(|s| s.border_color(p.accent))
                            .tooltip(move |window, cx| {
                                Tooltip::new(tip_text.clone()).build(window, cx)
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_quick_color_swatch(is_ui_channel, hex_str, window, cx);
                            }))
                            .when(selected, |el| {
                                el.child(
                                    div()
                                        .text_color(check_fg)
                                        .child(icon_check().with_size(px(12.))),
                                )
                            })
                    }),
                )),
        )
}

fn render_derived_palette_strip(p: GitNestPalette) -> impl IntoElement {
    let tokens = [
        ("顶栏", p.titlebar),
        ("侧栏", p.sidebar),
        ("画布", p.canvas),
        ("卡片 1", p.surface),
        ("卡片 2", p.surface_2),
        ("悬停", p.surface_hover),
        ("边框", p.border),
        ("正文", p.text),
        ("强调", p.accent),
        ("主按钮", p.primary_fill),
    ];

    div()
        .id("theme-derived-token-strip")
        .test_support()
        .w_full()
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
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(p.text_soft)
                        .child("实时推导色彩令牌（悬停查看 Hex 色值）"),
                )
                .child(
                    div()
                        .font_family("Cascadia Code")
                        .text_size(px(10.))
                        .text_color(p.muted)
                        .child("10 Core Tokens"),
                ),
        )
        .child(
            div()
                .w_full()
                .flex()
                .gap_1p5()
                .children(tokens.into_iter().enumerate().map(|(ix, (name, col))| {
                    let hex_upper = hsla_to_hex(col).to_ascii_uppercase();
                    let tip = format!("{name}: {hex_upper}");
                    div()
                        .id(("derived-token-chip", ix))
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                        .child(
                            div()
                                .w_full()
                                .h(px(22.))
                                .rounded(px(5.))
                                .bg(col)
                                .border_1()
                                .border_color(gpui_kit::hsla(0.0, 0.0, 0.5, 0.24)),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .truncate()
                                .text_color(p.muted)
                                .child(name),
                        )
                })),
        )
}
