#![allow(dead_code)]

use crate::ui_primitives::{MOTION_EXIT_MS, MOTION_LAYER_MS, MOTION_MICRO_MS};
use gitnest_core::ThemePolarity;
use gpui_kit::base::{Easing, Spring};
use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode};
use gpui_kit::{Anchor, App, Hsla, hsla, px, rgb};
use std::time::Duration;

/// 主题预设定义（兼容旧版 12 套预设 ID/Hex，并扩展为 16 套精选工作室级深浅色板）
#[derive(Debug, Clone, Copy)]
pub struct ThemePresetDef {
    pub id: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub mode: ThemePolarity,
    pub accent_hex: &'static str,
    pub bg_hex: &'static str,
    pub text_hex: &'static str,
    pub code_accent_hex: &'static str,
    pub is_default: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct ColorSwatchDef {
    pub label: &'static str,
    pub hex: &'static str,
}

pub const CURATED_ACCENT_SWATCHES: &[ColorSwatchDef] = &[
    ColorSwatchDef {
        label: "GitNest 青",
        hex: "#2ec4b6",
    },
    ColorSwatchDef {
        label: "GitHub 蓝",
        hex: "#2f81f7",
    },
    ColorSwatchDef {
        label: "Tokyo 靛蓝",
        hex: "#7aa2f7",
    },
    ColorSwatchDef {
        label: "Catppuccin 紫",
        hex: "#cba6f7",
    },
    ColorSwatchDef {
        label: "Dracula 紫",
        hex: "#bd93f9",
    },
    ColorSwatchDef {
        label: "GitHub 晴空",
        hex: "#0969da",
    },
];

pub const CURATED_CANVAS_SWATCHES: &[ColorSwatchDef] = &[
    ColorSwatchDef {
        label: "GitHub 极夜",
        hex: "#0d1117",
    },
    ColorSwatchDef {
        label: "Tokyo 夜幕",
        hex: "#1a1b26",
    },
    ColorSwatchDef {
        label: "Dracula 暗夜",
        hex: "#282a36",
    },
    ColorSwatchDef {
        label: "One Dark 灰",
        hex: "#282c34",
    },
    ColorSwatchDef {
        label: "Latte 柔白",
        hex: "#eff1f5",
    },
    ColorSwatchDef {
        label: "暖砂阅读",
        hex: "#fdf6e3",
    },
];

/// 精选 8 套全球高热度开发者配色方案（2×4 黄金矩阵：5 深 + 3 浅）
pub const THEME_PRESETS: &[ThemePresetDef] = &[
    ThemePresetDef {
        id: "default-dark",
        name: "默认深色",
        subtitle: "深海青绿 · GitNest 原生",
        mode: ThemePolarity::Dark,
        accent_hex: "#2ec4b6",
        bg_hex: "#111924",
        text_hex: "#e6edf6",
        code_accent_hex: "#5ca0f2",
        is_default: true,
    },
    ThemePresetDef {
        id: "github-dark",
        name: "GitHub Dark",
        subtitle: "官方暗调 · 极夜深空",
        mode: ThemePolarity::Dark,
        accent_hex: "#2f81f7",
        bg_hex: "#0d1117",
        text_hex: "#e6edf3",
        code_accent_hex: "#79c0ff",
        is_default: false,
    },
    ThemePresetDef {
        id: "one-dark",
        name: "One Dark Pro",
        subtitle: "千万装机 · 均衡冷灰",
        mode: ThemePolarity::Dark,
        accent_hex: "#61afef",
        bg_hex: "#282c34",
        text_hex: "#abb2bf",
        code_accent_hex: "#c678dd",
        is_default: false,
    },
    ThemePresetDef {
        id: "tokyo-night",
        name: "Tokyo Night",
        subtitle: "现代高赞 · 靛蓝夜幕",
        mode: ThemePolarity::Dark,
        accent_hex: "#7aa2f7",
        bg_hex: "#1a1b26",
        text_hex: "#c0caf5",
        code_accent_hex: "#bb9af7",
        is_default: false,
    },
    ThemePresetDef {
        id: "catppuccin",
        name: "Catppuccin Mocha",
        subtitle: "社区顶流 · 柔和摩卡",
        mode: ThemePolarity::Dark,
        accent_hex: "#cba6f7",
        bg_hex: "#1e1e2e",
        text_hex: "#cdd6f4",
        code_accent_hex: "#89b4fa",
        is_default: false,
    },
    ThemePresetDef {
        id: "default-light",
        name: "默认浅色",
        subtitle: "冰川极昼 · 清透中性",
        mode: ThemePolarity::Light,
        accent_hex: "#06736a",
        bg_hex: "#f0f4f8",
        text_hex: "#17222e",
        code_accent_hex: "#1d5fa7",
        is_default: true,
    },
    ThemePresetDef {
        id: "github-light",
        name: "GitHub Light",
        subtitle: "官方浅调 · 纯净白纸",
        mode: ThemePolarity::Light,
        accent_hex: "#0969da",
        bg_hex: "#ffffff",
        text_hex: "#1f2328",
        code_accent_hex: "#8250df",
        is_default: false,
    },
    ThemePresetDef {
        id: "catppuccin-latte",
        name: "Catppuccin Latte",
        subtitle: "护眼日间 · 奶咖柔白",
        mode: ThemePolarity::Light,
        accent_hex: "#8839ef",
        bg_hex: "#eff1f5",
        text_hex: "#4c4f69",
        code_accent_hex: "#1e66f5",
        is_default: false,
    },
];

pub const DEFAULT_DARK_ACCENT: (u8, u8, u8) = (0x2e, 0xc4, 0xb6);
pub const DEFAULT_DARK_BG: (u8, u8, u8) = (0x11, 0x19, 0x24);
pub const DEFAULT_LIGHT_ACCENT: (u8, u8, u8) = (0x06, 0x73, 0x6a);
pub const DEFAULT_LIGHT_BG: (u8, u8, u8) = (0xf0, 0xf4, 0xf8);

const DARK_ON_ACCENT: (u8, u8, u8) = (0x07, 0x14, 0x11);
const LIGHT_ON_ACCENT: (u8, u8, u8) = (0xff, 0xff, 0xff);
const LIGHT_LUMINANCE_THRESHOLD: f32 = 0.36;
const WARM_SHADE_INK: (u8, u8, u8) = (0x2b, 0x25, 0x18);
const COOL_SHADE_INK: (u8, u8, u8) = (0x0f, 0x1e, 0x30);

/// 实时色彩对比度体检指标（用于主题工作室无障碍指示牌）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeContrastReport {
    pub body_ratio: f32,
    pub muted_ratio: f32,
    pub button_ratio: f32,
    pub grade: &'static str,
}

/// 旧版 `themeColors.ts::AccessibleButtonColors`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccessibleButtonColors {
    pub fill: (u8, u8, u8),
    pub foreground: (u8, u8, u8),
}

/// 旧版 `packages/design-system/src/tokens/tokens.css` 完整色彩令牌
#[derive(Debug, Clone, Copy)]
pub struct GitNestPalette {
    pub titlebar: Hsla,
    pub rail: Hsla,
    pub sidebar: Hsla,
    pub canvas: Hsla,
    pub surface: Hsla,
    pub surface_2: Hsla,
    pub surface_3: Hsla,
    pub surface_hover: Hsla,
    pub border: Hsla,
    pub border_soft: Hsla,
    pub text: Hsla,
    pub text_soft: Hsla,
    pub muted: Hsla,
    pub text_disabled: Hsla,
    pub accent: Hsla,
    pub accent_strong: Hsla,
    pub accent_soft: Hsla,
    pub on_accent: Hsla,
    pub primary_fill: Hsla,
    pub on_primary_fill: Hsla,
    pub focus: Hsla,
    pub interactive_mix: Hsla,
    pub window_close: Hsla,
    pub code_bg: Hsla,
    pub blue: Hsla,
    pub blue_soft: Hsla,
    pub green: Hsla,
    pub green_soft: Hsla,
    pub yellow: Hsla,
    pub yellow_soft: Hsla,
    pub red: Hsla,
    pub red_soft: Hsla,
    pub purple: Hsla,
    pub purple_soft: Hsla,
}

impl gpui_kit::Global for GitNestPalette {}

impl GitNestPalette {
    pub fn from_cx(cx: &App) -> Self {
        if let Some(global_palette) = cx.try_global::<GitNestPalette>() {
            return *global_palette;
        }
        let theme = cx.theme();
        if theme.mode.is_dark() {
            Self::dark()
        } else {
            Self::light()
        }
    }

    pub fn dark() -> Self {
        let accent: Hsla = rgb(0x2ec4b6).into();
        let blue: Hsla = rgb(0x5ca0f2).into();
        let green: Hsla = rgb(0x4cc985).into();
        let yellow: Hsla = rgb(0xe7bc62).into();
        let red: Hsla = rgb(0xf06d75).into();
        let purple: Hsla = rgb(0xae8cff).into();
        Self {
            titlebar: rgb(0x0a0f16).into(),
            rail: rgb(0x0c121b).into(),
            sidebar: rgb(0x0f1722).into(),
            canvas: rgb(0x111924).into(),
            surface: rgb(0x151f2d).into(),
            surface_2: rgb(0x1b2738).into(),
            surface_3: rgb(0x223044).into(),
            surface_hover: rgb(0x26364b).into(),
            border: rgb(0x2e4057).into(),
            border_soft: rgb(0x1f2d40).into(),
            text: rgb(0xe6edf6).into(),
            text_soft: rgb(0xc0ccd9).into(),
            muted: rgb(0x8c9db0).into(),
            text_disabled: rgb(0x657486).into(),
            accent,
            accent_strong: rgb(0x20a89b).into(),
            accent_soft: accent.opacity(0.14),
            on_accent: rgb(0x061917).into(),
            primary_fill: accent,
            on_primary_fill: rgb(0x061917).into(),
            focus: rgb(0x5eead4).into(),
            interactive_mix: rgb(0xffffff).into(),
            window_close: rgb(0xc42b1c).into(),
            code_bg: rgb(0x0e151f).into(),
            blue,
            blue_soft: blue.opacity(0.14),
            green,
            green_soft: green.opacity(0.14),
            yellow,
            yellow_soft: yellow.opacity(0.14),
            red,
            red_soft: red.opacity(0.14),
            purple,
            purple_soft: purple.opacity(0.13),
        }
    }

    pub fn light() -> Self {
        let accent: Hsla = rgb(0x06736a).into();
        let blue: Hsla = rgb(0x1d5fa7).into();
        let green: Hsla = rgb(0x166f43).into();
        let yellow: Hsla = rgb(0x8a5800).into();
        let red: Hsla = rgb(0xb82d39).into();
        let purple: Hsla = rgb(0x7653d4).into();
        Self {
            titlebar: rgb(0xe6ecf3).into(),
            rail: rgb(0xecf1f6).into(),
            sidebar: rgb(0xf4f7fa).into(),
            canvas: rgb(0xf0f4f8).into(),
            surface: rgb(0xffffff).into(),
            surface_2: rgb(0xf6f8fb).into(),
            surface_3: rgb(0xebf0f6).into(),
            surface_hover: rgb(0xe2eaf2).into(),
            border: rgb(0xc8d4e0).into(),
            border_soft: rgb(0xdfe7ef).into(),
            text: rgb(0x17222e).into(),
            text_soft: rgb(0x3a4b5d).into(),
            muted: rgb(0x586b7f).into(),
            text_disabled: rgb(0x98a5b2).into(),
            accent,
            accent_strong: rgb(0x045a53).into(),
            accent_soft: accent.opacity(0.11),
            on_accent: rgb(0xffffff).into(),
            primary_fill: accent,
            on_primary_fill: rgb(0xffffff).into(),
            focus: rgb(0x06736a).into(),
            interactive_mix: rgb(0x0f172a).into(),
            window_close: rgb(0xc42b1c).into(),
            code_bg: rgb(0xfbfcfe).into(),
            blue,
            blue_soft: blue.opacity(0.11),
            green,
            green_soft: green.opacity(0.11),
            yellow,
            yellow_soft: yellow.opacity(0.11),
            red,
            red_soft: red.opacity(0.10),
            purple,
            purple_soft: purple.opacity(0.10),
        }
    }

    /// 旧版 `primitives.css` `.gn-button:hover:not(:disabled)`：
    /// `color-mix(in srgb, var(--gn-button-background) 88%, var(--color-interactive-mix))`
    pub fn hover_button_bg(&self, base: Hsla) -> Hsla {
        if base.a <= 0.001 {
            return self.interactive_mix.opacity(0.12);
        }
        let base_rgb = hsla_to_rgb8(base);
        let mix_target = hsla_to_rgb8(self.interactive_mix);
        if base.a < 0.999 {
            let canvas_rgb = hsla_to_rgb8(self.surface);
            let composited = mix_rgb(canvas_rgb, base_rgb, base.a);
            let hovered = mix_rgb(composited, mix_target, 0.12);
            return rgb_to_hsla(hovered.0, hovered.1, hovered.2);
        }
        let mixed = mix_rgb(base_rgb, mix_target, 0.12);
        rgb_to_hsla(mixed.0, mixed.1, mixed.2)
    }

    /// 旧版 `primitives.css:825`：
    /// `background: color-mix(in srgb, var(--surface) 94%, var(--canvas))`
    pub fn diff_search_popover_bg(&self) -> Hsla {
        let mixed = mix_rgb(hsla_to_rgb8(self.canvas), hsla_to_rgb8(self.surface), 0.94);
        rgb_to_hsla(mixed.0, mixed.1, mixed.2)
    }

    /// 旧版 `primitives.css:832-836`：
    /// `border-color: color-mix(in srgb, var(--color-focus) 64%, var(--border))`
    pub fn diff_search_focus_border(&self) -> Hsla {
        let mixed = mix_rgb(hsla_to_rgb8(self.border), hsla_to_rgb8(self.focus), 0.64);
        rgb_to_hsla(mixed.0, mixed.1, mixed.2)
    }

    /// 旧版 `diff-workspace.css:326`：
    /// `background: color-mix(in srgb, var(--accent) 13%, var(--surface))`
    pub fn diff_file_selected_bg(&self) -> Hsla {
        let mixed = mix_rgb(hsla_to_rgb8(self.surface), hsla_to_rgb8(self.accent), 0.13);
        rgb_to_hsla(mixed.0, mixed.1, mixed.2)
    }
}

pub fn normalize_hex_color(value: Option<&str>) -> Option<String> {
    let trimmed = value?.trim();
    if trimmed.len() != 7 || !trimmed.starts_with('#') {
        return None;
    }
    if trimmed[1..].chars().all(|c| c.is_ascii_hexdigit()) {
        Some(trimmed.to_ascii_lowercase())
    } else {
        None
    }
}

/// 宽松解析 `#RGB` / `RGB` / `#RRGGBB` / `RRGGBB` 用户输入并规范化为 `#rrggbb`
pub fn normalize_flexible_hex_color(value: &str) -> Option<String> {
    let raw = value.trim().trim_start_matches('#');
    if raw.len() == 6 && raw.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(format!("#{}", raw.to_ascii_lowercase()));
    }
    if raw.len() == 3 && raw.chars().all(|c| c.is_ascii_hexdigit()) {
        let mut out = String::with_capacity(7);
        out.push('#');
        for ch in raw.chars() {
            let lower = ch.to_ascii_lowercase();
            out.push(lower);
            out.push(lower);
        }
        return Some(out);
    }
    None
}

pub fn parse_hex_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let norm = normalize_hex_color(Some(hex))?;
    let r = u8::from_str_radix(&norm[1..3], 16).ok()?;
    let g = u8::from_str_radix(&norm[3..5], 16).ok()?;
    let b = u8::from_str_radix(&norm[5..7], 16).ok()?;
    Some((r, g, b))
}

pub fn rgb_tuple_to_hex(c: (u8, u8, u8)) -> String {
    format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2)
}

pub fn rgb_to_hsla(r: u8, g: u8, b: u8) -> Hsla {
    rgb(((r as u32) << 16) | ((g as u32) << 8) | (b as u32)).into()
}

pub fn mix_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    let w = t.clamp(0.0, 1.0);
    let mix = |ca: u8, cb: u8| -> u8 {
        ((ca as f32) + ((cb as f32) - (ca as f32)) * w)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    (mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

pub fn relative_luminance_rgb(c: (u8, u8, u8)) -> f32 {
    let lin = |ch: u8| -> f32 {
        let v = ch as f32 / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.0) + 0.7152 * lin(c.1) + 0.0722 * lin(c.2)
}

pub fn contrast_ratio_rgb(a: (u8, u8, u8), b: (u8, u8, u8)) -> f32 {
    let l1 = relative_luminance_rgb(a);
    let l2 = relative_luminance_rgb(b);
    (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
}

pub fn evaluate_palette_contrast(p: &GitNestPalette) -> ThemeContrastReport {
    let canvas = hsla_to_rgb8(p.canvas);
    let body_ratio = contrast_ratio_rgb(hsla_to_rgb8(p.text), canvas);
    let muted_ratio = contrast_ratio_rgb(hsla_to_rgb8(p.muted), canvas);
    let button_ratio = contrast_ratio_rgb(
        hsla_to_rgb8(p.primary_fill),
        hsla_to_rgb8(p.on_primary_fill),
    );
    let grade = if body_ratio >= 7.0 && button_ratio >= 7.0 {
        "AAA"
    } else if body_ratio >= 7.0 && button_ratio >= 4.5 {
        "AA+"
    } else if body_ratio >= 4.5 && button_ratio >= 4.5 {
        "AA"
    } else {
        "自定义"
    };
    ThemeContrastReport {
        body_ratio,
        muted_ratio,
        button_ratio,
        grade,
    }
}

pub fn is_light_color_rgb(c: (u8, u8, u8)) -> bool {
    relative_luminance_rgb(c) > LIGHT_LUMINANCE_THRESHOLD
}

pub fn is_light_color_hex(hex: &str) -> Option<bool> {
    parse_hex_rgb(hex).map(is_light_color_rgb)
}

/// 读取 Windows 11 系统级 `AppsUseLightTheme`（失败或非 Windows 默认回退深色）
pub fn detect_system_prefers_light_theme() -> bool {
    #[cfg(windows)]
    {
        #[link(name = "advapi32")]
        unsafe extern "system" {
            fn RegGetValueW(
                hkey: isize,
                lp_sub_key: *const u16,
                lp_value: *const u16,
                dw_flags: u32,
                pdw_type: *mut u32,
                pv_data: *mut core::ffi::c_void,
                pcb_data: *mut u32,
            ) -> i32;
        }
        const HKEY_CURRENT_USER: isize = -2147483647i32 as isize; // 0x8000_0001
        const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
        let subkey: Vec<u16> =
            "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
                .encode_utf16()
                .collect();
        let val_name: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
        let mut data: u32 = 0;
        let mut size: u32 = core::mem::size_of::<u32>() as u32;
        // SAFETY: 栈上固定 4 字节 `u32` 缓冲区配合 `RRF_RT_REG_DWORD` 读取当前用户主题键。
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                val_name.as_ptr(),
                RRF_RT_REG_DWORD,
                core::ptr::null_mut(),
                (&mut data as *mut u32).cast(),
                &mut size,
            )
        };
        if status == 0 {
            return data != 0;
        }
    }
    false
}

/// 1:1 兼容旧版 `themeColors.ts::resolveEffectiveTheme`，并完整支持 `ThemePolarity::System`
pub fn resolve_effective_is_light(polarity: ThemePolarity, background_color: Option<&str>) -> bool {
    if let Some(bg) = background_color.and_then(parse_hex_rgb) {
        return is_light_color_rgb(bg);
    }
    match polarity {
        ThemePolarity::Light => true,
        ThemePolarity::Dark => false,
        ThemePolarity::System => detect_system_prefers_light_theme(),
    }
}

/// 1:1 移植旧版 `themeColors.ts::computeAccessiblePrimaryButton`
pub fn compute_accessible_primary_button(
    accent_hex: Option<&str>,
    is_light_mode: bool,
) -> AccessibleButtonColors {
    let Some(accent) = accent_hex.and_then(parse_hex_rgb) else {
        return if is_light_mode {
            AccessibleButtonColors {
                fill: DEFAULT_LIGHT_ACCENT,
                foreground: LIGHT_ON_ACCENT,
            }
        } else {
            AccessibleButtonColors {
                fill: DEFAULT_DARK_ACCENT,
                foreground: DARK_ON_ACCENT,
            }
        };
    };

    let white_ratio = contrast_ratio_rgb(accent, LIGHT_ON_ACCENT);
    let dark_ratio = contrast_ratio_rgb(accent, DARK_ON_ACCENT);
    let black = (0, 0, 0);
    let white = (255, 255, 255);

    if is_light_mode {
        let mut fill = accent;
        let mut step = 0.08_f32;
        while contrast_ratio_rgb(fill, LIGHT_ON_ACCENT) < 4.6 && step <= 0.8601 {
            fill = mix_rgb(accent, black, step);
            step += 0.06;
        }
        return AccessibleButtonColors {
            fill,
            foreground: LIGHT_ON_ACCENT,
        };
    }

    if dark_ratio >= 6.0 {
        return AccessibleButtonColors {
            fill: accent,
            foreground: DARK_ON_ACCENT,
        };
    }
    if white_ratio >= 4.6 {
        return AccessibleButtonColors {
            fill: accent,
            foreground: LIGHT_ON_ACCENT,
        };
    }

    if dark_ratio >= white_ratio {
        let mut fill = mix_rgb(accent, white, 0.14);
        let mut step = 0.20_f32;
        while contrast_ratio_rgb(fill, DARK_ON_ACCENT) < 4.6 && step <= 0.8601 {
            fill = mix_rgb(accent, white, step);
            step += 0.06;
        }
        return AccessibleButtonColors {
            fill,
            foreground: DARK_ON_ACCENT,
        };
    }

    let mut fill = mix_rgb(accent, black, 0.18);
    let mut step = 0.24_f32;
    while contrast_ratio_rgb(fill, LIGHT_ON_ACCENT) < 4.6 && step <= 0.8601 {
        fill = mix_rgb(accent, black, step);
        step += 0.06;
    }
    AccessibleButtonColors {
        fill,
        foreground: LIGHT_ON_ACCENT,
    }
}

/// 1:1 移植旧版 `themeColors.ts::isThemePresetActive`（支持 `System` 自动匹配对应默认极性）
pub fn is_theme_preset_active(
    preset: &ThemePresetDef,
    polarity: ThemePolarity,
    ui_color: Option<&str>,
    background_color: Option<&str>,
) -> bool {
    let ui = normalize_hex_color(ui_color);
    let bg = normalize_hex_color(background_color);
    if preset.is_default {
        if ui.is_none() && bg.is_none() {
            let effective_mode = if resolve_effective_is_light(polarity, None) {
                ThemePolarity::Light
            } else {
                ThemePolarity::Dark
            };
            return effective_mode == preset.mode;
        }
        return ui.as_deref() == Some(preset.accent_hex) && bg.as_deref() == Some(preset.bg_hex);
    }
    ui.as_deref() == Some(preset.accent_hex) && bg.as_deref() == Some(preset.bg_hex)
}

fn hsl_to_rgb(h_deg: f32, s: f32, l: f32) -> (u8, u8, u8) {
    let h = h_deg.rem_euclid(360.0) / 360.0;
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    if s <= 1e-6 {
        let v = (l * 255.0).round().clamp(0.0, 255.0) as u8;
        return (v, v, v);
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let hue_to_rgb = |mut t: f32| -> f32 {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    let r = (hue_to_rgb(h + 1.0 / 3.0) * 255.0)
        .round()
        .clamp(0.0, 255.0) as u8;
    let g = (hue_to_rgb(h) * 255.0).round().clamp(0.0, 255.0) as u8;
    let b = (hue_to_rgb(h - 1.0 / 3.0) * 255.0)
        .round()
        .clamp(0.0, 255.0) as u8;
    (r, g, b)
}

pub fn hsla_to_rgb8(color: Hsla) -> (u8, u8, u8) {
    hsl_to_rgb(color.h * 360.0, color.s, color.l)
}

pub fn hsla_to_hex(color: Hsla) -> String {
    rgb_tuple_to_hex(hsla_to_rgb8(color))
}

fn apply_motion_policy(theme: &mut Theme, reduced_motion: bool) {
    if reduced_motion {
        theme.motion.duration_instant = Duration::ZERO;
        theme.motion.duration_fast = Duration::ZERO;
        theme.motion.duration_normal = Duration::ZERO;
        theme.motion.duration_slow = Duration::ZERO;
        theme.motion.spring_control = Spring::new(Duration::ZERO);
        theme.motion.spring_move = Spring::new(Duration::ZERO)
            .with_damping(0.85)
            .with_epsilon(0.1);
    } else {
        // 旧版 `tokens.css:36-40`：exit 140ms, micro 180ms, layer 240ms, enter cubic-bezier(0.16, 1, 0.3, 1)
        theme.motion.duration_instant = Duration::ZERO;
        theme.motion.duration_fast = Duration::from_millis(MOTION_EXIT_MS);
        theme.motion.duration_normal = Duration::from_millis(MOTION_MICRO_MS);
        theme.motion.duration_slow = Duration::from_millis(MOTION_LAYER_MS);
        theme.motion.easing_enter =
            Easing::cubic_bezier(0.16, 1.0, 0.3, 1.0).expect("enter bezier is valid");
        theme.motion.easing_exit =
            Easing::cubic_bezier(0.42, 0.0, 1.0, 1.0).expect("exit bezier is valid");
        theme.motion.spring_control = Spring::new(Duration::from_millis(MOTION_MICRO_MS));
        theme.motion.spring_move = Spring::new(Duration::from_millis(MOTION_LAYER_MS))
            .with_damping(0.85)
            .with_epsilon(0.1);
    }
}

/// 1:1 移植旧版 `themeColors.ts`：`deriveBackgroundVariables` + `deriveAccentVariables`
pub fn derive_palette(
    polarity: ThemePolarity,
    ui_color: Option<&str>,
    background_color: Option<&str>,
    text_color: Option<&str>,
) -> (bool, GitNestPalette) {
    let effective_light = resolve_effective_is_light(polarity, background_color);
    let is_dark = !effective_light;
    let mut p = if is_dark {
        GitNestPalette::dark()
    } else {
        GitNestPalette::light()
    };

    let bg_rgb_for_text = background_color
        .and_then(parse_hex_rgb)
        .unwrap_or_else(|| hsla_to_rgb8(p.canvas));

    if let Some(bg) = background_color.and_then(parse_hex_rgb) {
        let white = (255, 255, 255);
        let black = (0, 0, 0);
        if is_dark {
            let s1 = mix_rgb(bg, white, 0.045);
            let s2 = mix_rgb(bg, white, 0.085);
            let s3 = mix_rgb(bg, white, 0.13);
            let sh = mix_rgb(bg, white, 0.17);
            let br = mix_rgb(bg, white, 0.21);
            let bs = mix_rgb(bg, white, 0.10);
            let cb = mix_rgb(bg, black, 0.14);
            let tb = mix_rgb(bg, black, 0.22);
            let rl = mix_rgb(bg, black, 0.15);
            let sb = mix_rgb(bg, black, 0.07);
            p.canvas = rgb_to_hsla(bg.0, bg.1, bg.2);
            p.surface = rgb_to_hsla(s1.0, s1.1, s1.2);
            p.surface_2 = rgb_to_hsla(s2.0, s2.1, s2.2);
            p.surface_3 = rgb_to_hsla(s3.0, s3.1, s3.2);
            p.surface_hover = rgb_to_hsla(sh.0, sh.1, sh.2);
            p.border = rgb_to_hsla(br.0, br.1, br.2);
            p.border_soft = rgb_to_hsla(bs.0, bs.1, bs.2);
            p.code_bg = rgb_to_hsla(cb.0, cb.1, cb.2);
            p.titlebar = rgb_to_hsla(tb.0, tb.1, tb.2);
            p.rail = rgb_to_hsla(rl.0, rl.1, rl.2);
            p.sidebar = rgb_to_hsla(sb.0, sb.1, sb.2);
            p.interactive_mix = rgb_to_hsla(255, 255, 255);
        } else {
            let ink = if (bg.0 as i32 - bg.2 as i32) > 12 {
                WARM_SHADE_INK
            } else {
                COOL_SHADE_INK
            };
            let cv = mix_rgb(bg, ink, 0.03);
            let s1 = mix_rgb(bg, white, 0.65);
            let s2 = mix_rgb(bg, ink, 0.035);
            let s3 = mix_rgb(bg, ink, 0.07);
            let sh = mix_rgb(bg, ink, 0.095);
            let br = mix_rgb(bg, ink, 0.19);
            let bs = mix_rgb(bg, ink, 0.10);
            let cb = mix_rgb(bg, white, 0.45);
            let tb = mix_rgb(bg, ink, 0.07);
            let rl = mix_rgb(bg, ink, 0.05);
            let sb = mix_rgb(bg, ink, 0.025);
            p.canvas = rgb_to_hsla(cv.0, cv.1, cv.2);
            p.surface = rgb_to_hsla(s1.0, s1.1, s1.2);
            p.surface_2 = rgb_to_hsla(s2.0, s2.1, s2.2);
            p.surface_3 = rgb_to_hsla(s3.0, s3.1, s3.2);
            p.surface_hover = rgb_to_hsla(sh.0, sh.1, sh.2);
            p.border = rgb_to_hsla(br.0, br.1, br.2);
            p.border_soft = rgb_to_hsla(bs.0, bs.1, bs.2);
            p.code_bg = rgb_to_hsla(cb.0, cb.1, cb.2);
            p.titlebar = rgb_to_hsla(tb.0, tb.1, tb.2);
            p.rail = rgb_to_hsla(rl.0, rl.1, rl.2);
            p.sidebar = rgb_to_hsla(sb.0, sb.1, sb.2);
            p.interactive_mix = rgb_to_hsla(ink.0, ink.1, ink.2);
        }
    }

    if let Some(raw_txt) = text_color.and_then(parse_hex_rgb) {
        let canvas_rgb = hsla_to_rgb8(p.canvas);
        let pole = if is_dark {
            (255, 255, 255)
        } else {
            (7, 54, 66)
        };
        let mut txt = raw_txt;
        let mut t_step = 0.08_f32;
        while contrast_ratio_rgb(txt, canvas_rgb) < 4.65 && t_step <= 0.85 {
            txt = mix_rgb(raw_txt, pole, t_step);
            t_step += 0.08;
        }
        let soft = mix_rgb(txt, bg_rgb_for_text, 0.16);
        let mut muted = mix_rgb(txt, bg_rgb_for_text, 0.38);
        let mut m_step = 0.10_f32;
        while contrast_ratio_rgb(muted, canvas_rgb) < 3.4 && m_step <= 0.80 {
            muted = mix_rgb(muted, txt, m_step);
            m_step += 0.10;
        }
        p.text = rgb_to_hsla(txt.0, txt.1, txt.2);
        p.text_soft = rgb_to_hsla(soft.0, soft.1, soft.2);
        p.muted = rgb_to_hsla(muted.0, muted.1, muted.2);
    } else if background_color.and_then(parse_hex_rgb).is_some() {
        let pole = if is_dark {
            (255, 255, 255)
        } else {
            (10, 14, 20)
        };
        let base_ink = if is_dark {
            mix_rgb((0xf0, 0xf4, 0xf9), bg_rgb_for_text, 0.05)
        } else if (bg_rgb_for_text.0 as i32 - bg_rgb_for_text.2 as i32) > 12 {
            mix_rgb((0x1f, 0x1b, 0x16), bg_rgb_for_text, 0.04)
        } else {
            mix_rgb((0x15, 0x20, 0x2d), bg_rgb_for_text, 0.04)
        };
        let mut txt = base_ink;
        let mut step = 0.10_f32;
        while contrast_ratio_rgb(txt, bg_rgb_for_text) < 7.2 && step <= 0.90 {
            txt = mix_rgb(base_ink, pole, step);
            step += 0.10;
        }
        let soft = mix_rgb(txt, bg_rgb_for_text, 0.19);
        let mut muted = mix_rgb(txt, bg_rgb_for_text, 0.40);
        let mut m_step = 0.10_f32;
        while contrast_ratio_rgb(muted, bg_rgb_for_text) < 4.5 && m_step <= 0.80 {
            muted = mix_rgb(muted, txt, m_step);
            m_step += 0.10;
        }
        let disabled = mix_rgb(txt, bg_rgb_for_text, 0.58);
        p.text = rgb_to_hsla(txt.0, txt.1, txt.2);
        p.text_soft = rgb_to_hsla(soft.0, soft.1, soft.2);
        p.muted = rgb_to_hsla(muted.0, muted.1, muted.2);
        p.text_disabled = rgb_to_hsla(disabled.0, disabled.1, disabled.2);
    }

    if let Some(norm_ui) = normalize_hex_color(ui_color)
        && let Some(ac) = parse_hex_rgb(&norm_ui)
    {
        let btn = compute_accessible_primary_button(Some(&norm_ui), effective_light);
        let strong = mix_rgb(ac, (0, 0, 0), if effective_light { 0.16 } else { 0.14 });
        let focus_rgb = if effective_light {
            mix_rgb(ac, (0, 0, 0), 0.08)
        } else {
            mix_rgb(ac, (255, 255, 255), 0.24)
        };
        p.accent = rgb_to_hsla(ac.0, ac.1, ac.2);
        p.accent_strong = rgb_to_hsla(strong.0, strong.1, strong.2);
        p.accent_soft = p.accent.opacity(if effective_light { 0.11 } else { 0.15 });
        p.primary_fill = rgb_to_hsla(btn.fill.0, btn.fill.1, btn.fill.2);
        p.on_primary_fill = rgb_to_hsla(btn.foreground.0, btn.foreground.1, btn.foreground.2);
        p.on_accent = p.on_primary_fill;
        p.focus = rgb_to_hsla(focus_rgb.0, focus_rgb.1, focus_rgb.2);

        if background_color.and_then(parse_hex_rgb).is_some() {
            let tint = |c: Hsla, w: f32| -> Hsla {
                let mixed = mix_rgb(hsla_to_rgb8(c), ac, w);
                rgb_to_hsla(mixed.0, mixed.1, mixed.2)
            };
            if is_dark {
                p.surface_2 = tint(p.surface_2, 0.032);
                p.surface_3 = tint(p.surface_3, 0.045);
                p.surface_hover = tint(p.surface_hover, 0.052);
                p.border = tint(p.border, 0.065);
                p.border_soft = tint(p.border_soft, 0.035);
            } else {
                p.surface_hover = tint(p.surface_hover, 0.025);
                p.border = tint(p.border, 0.038);
            }
        }
    }

    (is_dark, p)
}

pub fn apply_app_theme_with_colors(
    polarity: ThemePolarity,
    preset_name: &str,
    ui_color: Option<&str>,
    background_color: Option<&str>,
    cx: &mut App,
) {
    let matched_preset = THEME_PRESETS.iter().find(|pr| {
        pr.id.eq_ignore_ascii_case(preset_name) || pr.name.eq_ignore_ascii_case(preset_name)
    });
    let is_default_preset = matched_preset.is_none_or(|pr| pr.is_default);
    let effective_ui = ui_color.or_else(|| {
        (!is_default_preset)
            .then(|| matched_preset.map(|pr| pr.accent_hex))
            .flatten()
    });
    let effective_bg = background_color.or_else(|| {
        (!is_default_preset)
            .then(|| matched_preset.map(|pr| pr.bg_hex))
            .flatten()
    });
    let effective_text = (!is_default_preset)
        .then(|| matched_preset.map(|pr| pr.text_hex))
        .flatten();
    let (is_dark, p) = derive_palette(polarity, effective_ui, effective_bg, effective_text);
    let active_syntax_id = THEME_PRESETS
        .iter()
        .find(|pr| is_theme_preset_active(pr, polarity, effective_ui, effective_bg))
        .map(|pr| pr.id);
    let syntax_hl =
        crate::syntax_theme::build_syntax_highlight_theme(active_syntax_id, is_dark, &p);
    let reduced_motion = cx.reduce_motion();
    let mode = if is_dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, None, cx);

    let primary_bg = p.primary_fill;
    let primary_hover = p.hover_button_bg(primary_bg);
    let primary_fg = p.on_primary_fill;
    let sec_bg = p.surface_2;
    let sec_hover = p.hover_button_bg(sec_bg);
    let danger_bg = p.red;
    let danger_hover = p.hover_button_bg(danger_bg);
    let danger_fg: Hsla = rgb(0xffffff).into();
    let warn_bg = p.yellow;
    let warn_hover = p.hover_button_bg(warn_bg);
    let warn_fg: Hsla = if is_dark {
        rgb(0x071411).into()
    } else {
        rgb(0xffffff).into()
    };
    let succ_bg = p.green;
    let succ_hover = p.hover_button_bg(succ_bg);
    let succ_fg: Hsla = if is_dark {
        rgb(0x071411).into()
    } else {
        rgb(0xffffff).into()
    };
    let info_bg = p.blue;
    let info_hover = p.hover_button_bg(info_bg);
    let info_fg: Hsla = if is_dark {
        rgb(0x071411).into()
    } else {
        rgb(0xffffff).into()
    };

    Theme::update(cx, |theme| {
        // 对齐浏览器与 `gpui-component` 标准 `1rem = 16px`（`root.rs:990` `window.set_rem_size(theme.font_size)`）：
        // 使 `.text_xs/sm/base/lg/2xl` 严格输出 `12/14/16/18/24px`（1:1 对应 `tokens.css:6-10`）
        theme.font_size = px(16.);
        theme.mono_font_size = px(13.);
        theme.radius = px(8.);
        theme.radius_lg = px(12.);
        theme.shadow = true;
        // 对齐旧版 `primitives.css:593,713`：带边框控件聚焦时仅将 1px 边框切换为 `--color-focus`，不叠加外圈光晕环
        theme.focus_ring = false;
        theme.notification.placement = Anchor::TopCenter;
        apply_motion_policy(theme, reduced_motion);

        theme.sheet.margin_top = px(35.);
        theme.title_bar = p.titlebar;
        theme.title_bar_border = p.border_soft;
        theme.background = p.canvas;
        theme.foreground = p.text;
        theme.selection = p.accent.opacity(0.32);
        theme.muted = p.surface_2;
        theme.muted_foreground = p.muted;
        theme.border = p.border;
        theme.input = p.border;
        theme.ring = p.focus;
        theme.popover = p.surface;
        theme.popover_foreground = p.text;

        theme.sidebar = p.sidebar;
        theme.sidebar_foreground = p.text;
        theme.sidebar_border = p.border_soft;
        theme.sidebar_accent = p.accent_soft;
        theme.sidebar_accent_foreground = p.text;
        theme.sidebar_primary = primary_bg;
        theme.sidebar_primary_foreground = primary_fg;

        // 对齐旧版 `primitives.css:110-116`：恢复按钮向 `--color-interactive-mix` 混合 12% 的悬停高亮
        theme.primary = primary_bg;
        theme.primary_hover = primary_hover;
        theme.primary_active = primary_hover;
        theme.primary_foreground = primary_fg;
        theme.button_primary = primary_bg;
        theme.button_primary_hover = primary_hover;
        theme.button_primary_active = primary_hover;
        theme.button_primary_foreground = primary_fg;

        theme.secondary = sec_bg;
        theme.secondary_hover = sec_hover;
        theme.secondary_active = p.surface_3;
        theme.secondary_foreground = p.text_soft;
        theme.button = sec_bg;
        theme.button_hover = sec_hover;
        theme.button_active = p.surface_3;
        theme.button_foreground = p.text_soft;
        theme.button_secondary = sec_bg;
        theme.button_secondary_hover = sec_hover;
        theme.button_secondary_active = p.surface_3;
        theme.button_secondary_foreground = p.text_soft;

        theme.button_danger = danger_bg;
        theme.button_danger_hover = danger_hover;
        theme.button_danger_active = danger_hover;
        theme.button_danger_foreground = danger_fg;
        theme.button_warning = warn_bg;
        theme.button_warning_hover = warn_hover;
        theme.button_warning_active = warn_hover;
        theme.button_warning_foreground = warn_fg;
        theme.button_success = succ_bg;
        theme.button_success_hover = succ_hover;
        theme.button_success_active = succ_hover;
        theme.button_success_foreground = succ_fg;
        theme.button_info = info_bg;
        theme.button_info_hover = info_hover;
        theme.button_info_active = info_hover;
        theme.button_info_foreground = info_fg;

        theme.accent = p.surface_hover;
        theme.accent_foreground = p.text;
        theme.colors.list = p.surface;
        theme.list_even = p.surface_2.opacity(0.45);
        theme.list_hover = p.surface_hover;
        theme.list_active = p.accent_soft;
        theme.list_active_border = primary_bg;

        theme.table = p.surface;
        theme.table_head = p.surface_2;
        theme.table_head_foreground = p.muted;
        theme.table_even = p.surface_2.opacity(0.4);
        theme.table_hover = p.surface_hover;
        theme.table_active = p.accent_soft;
        theme.table_active_border = primary_bg;
        theme.table_row_border = p.border_soft;

        theme.tab_bar = p.surface;
        theme.tab_foreground = p.muted;
        theme.tab_active = p.surface_2;
        theme.tab_active_foreground = p.text;

        theme.green = p.green;
        theme.red = p.red;
        theme.highlight_theme = syntax_hl;
        theme.info = info_bg;
        theme.info_foreground = info_fg;
        theme.success = succ_bg;
        theme.success_foreground = succ_fg;
        theme.warning = warn_bg;
        theme.warning_foreground = warn_fg;
        theme.danger = danger_bg;
        theme.danger_foreground = danger_fg;
    });
    cx.set_global(p);
}

pub fn toggle_polarity(current: ThemePolarity) -> ThemePolarity {
    match current {
        ThemePolarity::Light => ThemePolarity::Dark,
        ThemePolarity::Dark | ThemePolarity::System => ThemePolarity::Light,
    }
}

pub fn dag_lane_color(color_index: usize, cx: &App) -> Hsla {
    let p = GitNestPalette::from_cx(cx);
    let dark = cx.theme().mode.is_dark();
    let accent_rgb = hsla_to_rgb8(p.accent);
    let canvas_rgb = hsla_to_rgb8(p.canvas);
    let primary_lane: Hsla = if contrast_ratio_rgb(accent_rgb, canvas_rgb) >= 2.6 {
        p.accent
    } else if dark {
        rgb(0x2ec4b6).into()
    } else {
        rgb(0x06736a).into()
    };
    let blue_rgb = hsla_to_rgb8(p.blue);
    let hue_close_to_blue = (accent_rgb.0 as i32 - blue_rgb.0 as i32).abs()
        + (accent_rgb.1 as i32 - blue_rgb.1 as i32).abs()
        + (accent_rgb.2 as i32 - blue_rgb.2 as i32).abs()
        < 96;
    let lane_1: Hsla = if hue_close_to_blue {
        if dark {
            rgb(0x2ec4b6).into()
        } else {
            rgb(0x06736a).into()
        }
    } else {
        p.blue
    };
    let lanes: [Hsla; 8] = [
        primary_lane,
        lane_1,
        p.green,
        p.yellow,
        p.purple,
        p.red,
        if dark {
            hsla(0.53, 0.82, 0.62, 1.0)
        } else {
            hsla(0.53, 0.82, 0.36, 1.0)
        },
        if dark {
            hsla(0.08, 0.86, 0.62, 1.0)
        } else {
            hsla(0.08, 0.86, 0.40, 1.0)
        },
    ];
    lanes[color_index % lanes.len()]
}

pub fn stash_node_color(cx: &App) -> Hsla {
    if cx.theme().mode.is_dark() {
        rgb(0xe400b5).into()
    } else {
        rgb(0xb5008f).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_dark_and_light_colors_by_wcag_relative_luminance() {
        assert_eq!(is_light_color_hex("#ffffff"), Some(true));
        assert_eq!(is_light_color_hex("#fdf6e3"), Some(true));
        assert_eq!(is_light_color_hex("#f0f4f8"), Some(true));
        assert_eq!(is_light_color_hex("#111924"), Some(false));
        assert_eq!(is_light_color_hex("#1a1b26"), Some(false));
        assert_eq!(is_light_color_hex("#2e3440"), Some(false));
    }

    #[test]
    fn keeps_wcag_aa_primary_button_contrast_across_presets_and_edge_accents() {
        for preset in THEME_PRESETS {
            let is_light = preset.mode == ThemePolarity::Light;
            let btn = compute_accessible_primary_button(Some(preset.accent_hex), is_light);
            let cr = contrast_ratio_rgb(btn.fill, btn.foreground);
            assert!(
                cr >= 4.5,
                "preset {} ({:?}) contrast {cr:.2} < 4.5",
                preset.id,
                preset.mode
            );
        }

        let edge_accents = [
            "#ffff00", "#00ff88", "#64a8ff", "#777777", "#2b7a78", "#5570aa", "#d946ef", "#111111",
            "#f5f5f5",
        ];
        for accent in edge_accents {
            for is_light in [false, true] {
                let btn = compute_accessible_primary_button(Some(accent), is_light);
                let cr = contrast_ratio_rgb(btn.fill, btn.foreground);
                assert!(
                    cr >= 4.5,
                    "accent {accent} (light={is_light}) contrast {cr:.2} < 4.5"
                );
            }
        }
    }

    #[test]
    fn derives_readable_surface_border_hover_and_interactive_mix_scales() {
        let (is_dark_gh, gh) = derive_palette(ThemePolarity::Light, None, Some("#ffffff"), None);
        assert!(!is_dark_gh);
        assert_eq!(hsla_to_hex(gh.surface), "#ffffff");
        assert_ne!(hsla_to_hex(gh.border), "#ffffff");
        assert_ne!(hsla_to_hex(gh.surface_hover), "#ffffff");
        assert_eq!(hsla_to_hex(gh.interactive_mix), "#0f1e30");
        assert!(contrast_ratio_rgb(hsla_to_rgb8(gh.surface), hsla_to_rgb8(gh.border)) > 1.3);
        assert_ne!(
            hsla_to_hex(gh.hover_button_bg(gh.surface_2)),
            hsla_to_hex(gh.surface_2)
        );

        let (is_dark_sol, sol) =
            derive_palette(ThemePolarity::Dark, Some("#268bd2"), Some("#fdf6e3"), None);
        assert!(
            !is_dark_sol,
            "light backgroundColor overrides dark theme polarity"
        );
        assert_eq!(hsla_to_hex(sol.interactive_mix), "#2b2518");
        assert_eq!(hsla_to_hex(sol.accent), "#268bd2");
        assert_eq!(hsla_to_hex(sol.on_primary_fill), "#ffffff");
        assert!(
            contrast_ratio_rgb(
                hsla_to_rgb8(sol.primary_fill),
                hsla_to_rgb8(sol.on_primary_fill)
            ) >= 4.5
        );

        let (is_dark_tn, tn) =
            derive_palette(ThemePolarity::Dark, Some("#7aa2f7"), Some("#1a1b26"), None);
        assert!(is_dark_tn);
        assert_eq!(hsla_to_hex(tn.canvas), "#1a1b26");
        assert_eq!(hsla_to_hex(tn.interactive_mix), "#ffffff");
        assert_eq!(hsla_to_hex(tn.accent), "#7aa2f7");
        assert_eq!(hsla_to_hex(tn.on_primary_fill), "#071411");
        assert_ne!(
            hsla_to_hex(tn.hover_button_bg(tn.surface_2)),
            hsla_to_hex(tn.surface_2)
        );
    }

    #[test]
    fn matches_default_and_custom_presets_like_legacy_theme_colors_ts() {
        let default_dark = THEME_PRESETS
            .iter()
            .find(|p| p.id == "default-dark")
            .unwrap();
        let default_light = THEME_PRESETS
            .iter()
            .find(|p| p.id == "default-light")
            .unwrap();
        let github_light = THEME_PRESETS
            .iter()
            .find(|p| p.id == "github-light")
            .unwrap();

        assert!(is_theme_preset_active(
            default_dark,
            ThemePolarity::Dark,
            None,
            None
        ));
        assert!(!is_theme_preset_active(
            default_light,
            ThemePolarity::Dark,
            None,
            None
        ));
        assert!(is_theme_preset_active(
            default_light,
            ThemePolarity::Light,
            None,
            None
        ));
        assert!(is_theme_preset_active(
            github_light,
            ThemePolarity::Light,
            Some("#0969DA"),
            Some("#FFFFFF")
        ));
        assert!(resolve_effective_is_light(
            ThemePolarity::Dark,
            Some("#ffffff")
        ));
    }

    #[test]
    fn chromatic_atmosphere_flexible_hex_and_curated_presets_meet_contrast() {
        assert_eq!(THEME_PRESETS.len(), 8);
        assert_eq!(
            normalize_flexible_hex_color("7AA2F7"),
            Some("#7aa2f7".to_string())
        );
        assert_eq!(
            normalize_flexible_hex_color("#7af"),
            Some("#77aaff".to_string())
        );
        assert_eq!(normalize_flexible_hex_color("xyz"), None);

        for preset in THEME_PRESETS {
            let (_, pal) = derive_palette(
                preset.mode,
                Some(preset.accent_hex),
                Some(preset.bg_hex),
                Some(preset.text_hex),
            );
            let report = evaluate_palette_contrast(&pal);
            assert!(
                report.body_ratio >= 4.5 && report.button_ratio >= 4.5,
                "preset {} contrast failed: {:?}",
                preset.id,
                report
            );
        }

        let (_, mid_custom) =
            derive_palette(ThemePolarity::Dark, Some("#cba6f7"), Some("#333842"), None);
        let custom_report = evaluate_palette_contrast(&mid_custom);
        assert!(
            custom_report.body_ratio >= 7.0 && custom_report.muted_ratio >= 4.4,
            "adaptive custom background must safeguard WCAG contrast: {:?}",
            custom_report
        );
    }
}
