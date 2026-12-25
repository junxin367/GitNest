use crate::ui_primitives::{MOTION_ENTER_MS, MOTION_MENU_EXIT_MS};
use gitnest_core::ThemePolarity;
use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode};
use gpui_kit::base::{Easing, Spring};
use gpui_kit::{Anchor, App, Hsla, hsla, px, rgb};
use std::time::Duration;

/// 原版 `themeColors.ts` 完整 12 套主题预设
#[derive(Debug, Clone, Copy)]
pub struct ThemePresetDef {
    pub id: &'static str,
    pub name: &'static str,
    pub mode: ThemePolarity,
    pub accent_hex: &'static str,
    pub bg_hex: &'static str,
    pub text_hex: &'static str,
}

pub const THEME_PRESETS: &[ThemePresetDef] = &[
    ThemePresetDef {
        id: "default-dark",
        name: "默认深色",
        mode: ThemePolarity::Dark,
        accent_hex: "#2ec4b6",
        bg_hex: "#111924",
        text_hex: "#e6edf6",
    },
    ThemePresetDef {
        id: "default-light",
        name: "默认浅色",
        mode: ThemePolarity::Light,
        accent_hex: "#06736a",
        bg_hex: "#f0f4f8",
        text_hex: "#17222e",
    },
    ThemePresetDef {
        id: "tokyo-night",
        name: "Tokyo Night",
        mode: ThemePolarity::Dark,
        accent_hex: "#7aa2f7",
        bg_hex: "#1a1b26",
        text_hex: "#c0caf5",
    },
    ThemePresetDef {
        id: "catppuccin",
        name: "Catppuccin",
        mode: ThemePolarity::Dark,
        accent_hex: "#cba6f7",
        bg_hex: "#1e1e2e",
        text_hex: "#cdd6f4",
    },
    ThemePresetDef {
        id: "nord",
        name: "Nord",
        mode: ThemePolarity::Dark,
        accent_hex: "#88c0d0",
        bg_hex: "#2e3440",
        text_hex: "#eceff4",
    },
    ThemePresetDef {
        id: "dracula",
        name: "Dracula",
        mode: ThemePolarity::Dark,
        accent_hex: "#bd93f9",
        bg_hex: "#282a36",
        text_hex: "#f8f8f2",
    },
    ThemePresetDef {
        id: "gruvbox",
        name: "Gruvbox",
        mode: ThemePolarity::Dark,
        accent_hex: "#fabd2f",
        bg_hex: "#282828",
        text_hex: "#ebdbb2",
    },
    ThemePresetDef {
        id: "solarized-light",
        name: "Solarized Light",
        mode: ThemePolarity::Light,
        accent_hex: "#268bd2",
        bg_hex: "#fdf6e3",
        text_hex: "#657b83",
    },
    ThemePresetDef {
        id: "monokai",
        name: "Monokai",
        mode: ThemePolarity::Dark,
        accent_hex: "#a6e22e",
        bg_hex: "#272822",
        text_hex: "#f8f8f2",
    },
    ThemePresetDef {
        id: "one-dark",
        name: "One Dark",
        mode: ThemePolarity::Dark,
        accent_hex: "#61afef",
        bg_hex: "#282c34",
        text_hex: "#abb2bf",
    },
    ThemePresetDef {
        id: "github-light",
        name: "GitHub Light",
        mode: ThemePolarity::Light,
        accent_hex: "#0969da",
        bg_hex: "#ffffff",
        text_hex: "#1f2328",
    },
    ThemePresetDef {
        id: "rose-pine",
        name: "Rosé Pine",
        mode: ThemePolarity::Dark,
        accent_hex: "#c4a7e7",
        bg_hex: "#191724",
        text_hex: "#e0def4",
    },
];

/// 原版 GitNest (`packages/design-system/src/tokens/tokens.css`) 精确色彩规范：
/// 深色极性为深海蓝石板色阶 (`#0a0f16` ~ `#26364b`) + 青翠主色 (`#2ec4b6`)；
/// 浅色极性为冷灰白 (`#e6ecf3` ~ `#ffffff`) + 深青主色 (`#06736a`)。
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
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub on_accent: Hsla,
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
        let is_dark = theme.mode.is_dark();
        let base = if is_dark { Self::dark() } else { Self::light() };
        Self {
            canvas: theme.background,
            sidebar: theme.sidebar,
            titlebar: theme.title_bar,
            accent: theme.primary,
            accent_soft: theme.primary.opacity(if is_dark { 0.14 } else { 0.11 }),
            on_accent: theme.primary_foreground,
            border: theme.border,
            text: theme.foreground,
            ..base
        }
    }

    pub fn dark() -> Self {
        let accent: Hsla = rgb(0x2ec4b6).into();
        let blue: Hsla = rgb(0x5ca0f2).into();
        let green: Hsla = rgb(0x4cc985).into();
        let yellow: Hsla = rgb(0xe7bc62).into();
        let red: Hsla = rgb(0xf06d75).into();
        let purple: Hsla = rgb(0xa58af8).into();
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
            accent,
            accent_soft: accent.opacity(0.14),
            on_accent: rgb(0x061917).into(),
            blue,
            blue_soft: blue.opacity(0.14),
            green,
            green_soft: green.opacity(0.14),
            yellow,
            yellow_soft: yellow.opacity(0.14),
            red,
            red_soft: red.opacity(0.14),
            purple,
            purple_soft: purple.opacity(0.16),
        }
    }

    pub fn light() -> Self {
        let accent: Hsla = rgb(0x06736a).into();
        let blue: Hsla = rgb(0x1d5fa7).into();
        let green: Hsla = rgb(0x166f43).into();
        let yellow: Hsla = rgb(0x8a5800).into();
        let red: Hsla = rgb(0xb82d39).into();
        let purple: Hsla = rgb(0x6e44cc).into();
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
            accent,
            accent_soft: accent.opacity(0.11),
            on_accent: rgb(0xffffff).into(),
            blue,
            blue_soft: blue.opacity(0.11),
            green,
            green_soft: green.opacity(0.11),
            yellow,
            yellow_soft: yellow.opacity(0.11),
            red,
            red_soft: red.opacity(0.10),
            purple,
            purple_soft: purple.opacity(0.12),
        }
    }
}

pub fn parse_hex_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let trimmed = hex.trim();
    if trimmed.len() != 7 || !trimmed.starts_with('#') {
        return None;
    }
    let r = u8::from_str_radix(&trimmed[1..3], 16).ok()?;
    let g = u8::from_str_radix(&trimmed[3..5], 16).ok()?;
    let b = u8::from_str_radix(&trimmed[5..7], 16).ok()?;
    Some((r, g, b))
}

fn rgb_to_hsla(r: u8, g: u8, b: u8) -> Hsla {
    rgb(((r as u32) << 16) | ((g as u32) << 8) | (b as u32)).into()
}

fn mix_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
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

/// DESIGN.md 第 181~197 行普通 Button 颜色计算结果（配置底色 B 原样保留，仅在渲染派生层施加护栏）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DesignButtonColors {
    pub bg: (u8, u8, u8),
    pub text: (u8, u8, u8),
    pub active: (u8, u8, u8),
    pub use_light_ink: bool,
    pub dark_adapt: f32,
}

fn rgb_to_hsl(c: (u8, u8, u8)) -> (f32, f32, f32) {
    let r = c.0 as f32 / 255.0;
    let g = c.1 as f32 / 255.0;
    let b = c.2 as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d <= 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if (max - r).abs() <= 1e-6 {
        ((g - b) / d + if g < b { 6.0 } else { 0.0 }) * 60.0
    } else if (max - g).abs() <= 1e-6 {
        ((b - r) / d + 2.0) * 60.0
    } else {
        ((r - g) / d + 4.0) * 60.0
    };
    (h.rem_euclid(360.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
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
    let r = (hue_to_rgb(h + 1.0 / 3.0) * 255.0).round().clamp(0.0, 255.0) as u8;
    let g = (hue_to_rgb(h) * 255.0).round().clamp(0.0, 255.0) as u8;
    let b = (hue_to_rgb(h - 1.0 / 3.0) * 255.0).round().clamp(0.0, 255.0) as u8;
    (r, g, b)
}

fn hsla_to_rgb8(color: Hsla) -> (u8, u8, u8) {
    hsl_to_rgb(color.h * 360.0, color.s, color.l)
}

pub fn hsla_to_hex(color: Hsla) -> String {
    let (r, g, b) = hsla_to_rgb8(color);
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn adjust_to_white_cr(base: (u8, u8, u8), target_cr: f32) -> (u8, u8, u8) {
    let white = (255, 255, 255);
    if contrast_ratio_rgb(base, white) >= target_cr {
        return base;
    }
    let (h, s, mut l) = rgb_to_hsl(base);
    let mut cur = base;
    for _ in 0..48 {
        l = (l - 0.015).max(0.0);
        cur = hsl_to_rgb(h, s, l);
        if contrast_ratio_rgb(cur, white) >= target_cr || l <= 0.0 {
            break;
        }
    }
    cur
}

fn soft_light_ink(bg: (u8, u8, u8), dark_adapt: f32, high_contrast: bool) -> (u8, u8, u8) {
    let white = (255, 255, 255);
    if high_contrast || dark_adapt <= 0.01 {
        return white;
    }
    let (h, s, _) = rgb_to_hsl(bg);
    let tint_s = (s * 0.14).min(0.10) * dark_adapt;
    let l = 1.0 - 0.065 * dark_adapt;
    let soft = hsl_to_rgb(h, tint_s, l);
    if contrast_ratio_rgb(bg, soft) >= 3.0 {
        soft
    } else {
        white
    }
}

fn refine_light_canvas(base: (u8, u8, u8), dark_adapt: f32) -> (u8, u8, u8) {
    let (h, s, l) = rgb_to_hsl(base);
    // 仅对极端荧光绿区域（H ∈ [80°, 175°]）在深色宿主背景下轻收饱和度至 <= 60%
    if (80.0..=175.0).contains(&h) && s > 0.60 && dark_adapt > 0.0 {
        let target_s = s + (0.60 - s) * dark_adapt;
        hsl_to_rgb(h, target_s.min(s), l)
    } else {
        base
    }
}

fn tinted_dark_ink(bg: (u8, u8, u8), dark_adapt: f32, high_contrast: bool) -> (u8, u8, u8) {
    if high_contrast {
        return (0, 0, 0);
    }
    let (h, s, _) = rgb_to_hsl(bg);
    let target_cr = if dark_adapt > 0.01 { 4.5 } else { 4.5 };
    let base_l = 0.07 + 0.04 * dark_adapt;
    let tint_s = (s * 0.35).min(0.32);
    let mut l = base_l;
    let mut cur = hsl_to_rgb(h, tint_s, l);
    while contrast_ratio_rgb(bg, cur) < target_cr && l > 0.0 {
        l = (l - 0.012).max(0.0);
        cur = hsl_to_rgb(h, tint_s, l);
    }
    if contrast_ratio_rgb(bg, cur) < target_cr {
        (0, 0, 0)
    } else {
        cur
    }
}

fn darken_clean_hsl(
    bg: (u8, u8, u8),
    delta_l: f32,
    is_yellow: bool,
    dark_ink_floor: Option<f32>,
    text_ink: (u8, u8, u8),
) -> (u8, u8, u8) {
    let (h, s, l) = rgb_to_hsl(bg);
    let next_h = if is_yellow {
        (h - 8.0).rem_euclid(360.0)
    } else {
        h
    };
    let mut cur_l = (l - delta_l).max(0.0);
    let mut candidate = hsl_to_rgb(next_h, s, cur_l);
    if let Some(floor_cr) = dark_ink_floor {
        let mut step = 0;
        while contrast_ratio_rgb(candidate, text_ink) < floor_cr && step < 24 && cur_l < l {
            cur_l = (cur_l + 0.01).min(l);
            candidate = hsl_to_rgb(next_h, s, cur_l);
            step += 1;
        }
        if contrast_ratio_rgb(candidate, text_ink) < floor_cr {
            candidate = bg;
        }
    }
    candidate
}

/// 按 DESIGN.md 第 181~197 行实现 `darkAdapt` 普通按钮色彩与对比度算法
pub fn compute_design_button_colors(
    config_bg: (u8, u8, u8),
    host_bg: (u8, u8, u8),
    high_contrast: bool,
) -> DesignButtonColors {
    let white = (255, 255, 255);
    let dark_adapt = ((0.35 - relative_luminance_rgb(host_bg)) / 0.17).clamp(0.0, 1.0);
    let (h, s, l) = rgb_to_hsl(config_bg);
    let is_yellow = s >= 0.25 && (36.0..=76.0).contains(&h);
    let use_light_ink = contrast_ratio_rgb(config_bg, white) >= 3.0 || (!is_yellow && l <= 0.54);

    let (bg, text) = if use_light_ink {
        let target_white_cr = if high_contrast {
            4.5
        } else {
            2.75 + 0.43 * dark_adapt
        };
        let derived_bg = adjust_to_white_cr(config_bg, target_white_cr);
        let derived_text = soft_light_ink(derived_bg, dark_adapt, high_contrast);
        (derived_bg, derived_text)
    } else {
        let derived_bg = refine_light_canvas(config_bg, dark_adapt);
        let derived_text = tinted_dark_ink(derived_bg, dark_adapt, high_contrast);
        (derived_bg, derived_text)
    };

    let active = if relative_luminance_rgb(bg) < 0.03 {
        mix_rgb(bg, white, 0.16)
    } else {
        let floor = if !use_light_ink { Some(4.5) } else { None };
        darken_clean_hsl(bg, 0.085, is_yellow, floor, text)
    };

    DesignButtonColors {
        bg,
        text,
        active,
        use_light_ink,
        dark_adapt,
    }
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
        // DESIGN.md 8.1 节：弹入 220ms cubic-bezier(0.22, 1, 0.36, 1)，
        // 高频效率菜单退场 120ms，弹出/退场曲率 cubic-bezier(0.4, 0, 1, 1)
        theme.motion.duration_instant = Duration::ZERO;
        theme.motion.duration_fast = Duration::from_millis(MOTION_MENU_EXIT_MS);
        theme.motion.duration_normal = Duration::from_millis(MOTION_ENTER_MS);
        theme.motion.duration_slow = Duration::from_millis(280);
        theme.motion.easing_enter =
            Easing::cubic_bezier(0.22, 1.0, 0.36, 1.0).expect("enter bezier is valid");
        theme.motion.easing_exit =
            Easing::cubic_bezier(0.4, 0.0, 1.0, 1.0).expect("exit bezier is valid");
        theme.motion.spring_control = Spring::new(Duration::from_millis(MOTION_ENTER_MS));
        theme.motion.spring_move = Spring::new(Duration::from_millis(280))
            .with_damping(0.85)
            .with_epsilon(0.1);
    }
}

pub fn derive_palette(
    polarity: ThemePolarity,
    ui_color: Option<&str>,
    background_color: Option<&str>,
    text_color: Option<&str>,
) -> (bool, GitNestPalette) {
    let effective_light = background_color
        .and_then(parse_hex_rgb)
        .map(|c| relative_luminance_rgb(c) > 0.36)
        .unwrap_or(polarity == ThemePolarity::Light);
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
        if is_dark {
            let white = (255, 255, 255);
            let black = (0, 0, 0);
            p.canvas = rgb_to_hsla(bg.0, bg.1, bg.2);
            let s1 = mix_rgb(bg, white, 0.045);
            let s2 = mix_rgb(bg, white, 0.085);
            let s3 = mix_rgb(bg, white, 0.13);
            let sh = mix_rgb(bg, white, 0.17);
            let br = mix_rgb(bg, white, 0.21);
            let bs = mix_rgb(bg, white, 0.10);
            let tb = mix_rgb(bg, black, 0.22);
            let rl = mix_rgb(bg, black, 0.15);
            let sb = mix_rgb(bg, black, 0.07);
            p.surface = rgb_to_hsla(s1.0, s1.1, s1.2);
            p.surface_2 = rgb_to_hsla(s2.0, s2.1, s2.2);
            p.surface_3 = rgb_to_hsla(s3.0, s3.1, s3.2);
            p.surface_hover = rgb_to_hsla(sh.0, sh.1, sh.2);
            p.border = rgb_to_hsla(br.0, br.1, br.2);
            p.border_soft = rgb_to_hsla(bs.0, bs.1, bs.2);
            p.titlebar = rgb_to_hsla(tb.0, tb.1, tb.2);
            p.rail = rgb_to_hsla(rl.0, rl.1, rl.2);
            p.sidebar = rgb_to_hsla(sb.0, sb.1, sb.2);
        } else {
            let ink = if bg.0 > bg.2.saturating_add(12) {
                (0x2b, 0x25, 0x18)
            } else {
                (0x0f, 0x1e, 0x30)
            };
            let white = (255, 255, 255);
            let cv = mix_rgb(bg, ink, 0.03);
            let s1 = mix_rgb(bg, white, 0.65);
            let s2 = mix_rgb(bg, ink, 0.035);
            let s3 = mix_rgb(bg, ink, 0.07);
            let sh = mix_rgb(bg, ink, 0.095);
            let br = mix_rgb(bg, ink, 0.19);
            let bs = mix_rgb(bg, ink, 0.10);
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
            p.titlebar = rgb_to_hsla(tb.0, tb.1, tb.2);
            p.rail = rgb_to_hsla(rl.0, rl.1, rl.2);
            p.sidebar = rgb_to_hsla(sb.0, sb.1, sb.2);
        }
    }

    if let Some(txt) = text_color.and_then(parse_hex_rgb) {
        let soft = mix_rgb(txt, bg_rgb_for_text, 0.18);
        let muted = mix_rgb(txt, bg_rgb_for_text, 0.42);
        p.text = rgb_to_hsla(txt.0, txt.1, txt.2);
        p.text_soft = rgb_to_hsla(soft.0, soft.1, soft.2);
        p.muted = rgb_to_hsla(muted.0, muted.1, muted.2);
    }

    if let Some(ac) = ui_color.and_then(parse_hex_rgb) {
        let host_bg = hsla_to_rgb8(p.canvas);
        let btn = compute_design_button_colors(ac, host_bg, false);
        p.accent = rgb_to_hsla(btn.bg.0, btn.bg.1, btn.bg.2);
        p.accent_soft = p.accent.opacity(if is_dark { 0.15 } else { 0.11 });
        p.on_accent = rgb_to_hsla(btn.text.0, btn.text.1, btn.text.2);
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
    let matched_preset = THEME_PRESETS
        .iter()
        .find(|pr| pr.id.eq_ignore_ascii_case(preset_name) || pr.name.eq_ignore_ascii_case(preset_name));
    let is_default_preset = matched_preset
        .is_none_or(|pr| pr.id == "default-dark" || pr.id == "default-light");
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
    let reduced_motion = cx.reduce_motion();
    let mode = if is_dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, None, cx);

    let host_bg = hsla_to_rgb8(p.canvas);
    let raw_accent_rgb = effective_ui
        .and_then(parse_hex_rgb)
        .unwrap_or_else(|| hsla_to_rgb8(p.accent));
    let primary_btn = compute_design_button_colors(raw_accent_rgb, host_bg, false);
    let secondary_btn = compute_design_button_colors(hsla_to_rgb8(p.surface_2), host_bg, false);
    let danger_btn = compute_design_button_colors(hsla_to_rgb8(p.red), host_bg, false);
    let warning_btn = compute_design_button_colors(hsla_to_rgb8(p.yellow), host_bg, false);
    let success_btn = compute_design_button_colors(hsla_to_rgb8(p.green), host_bg, false);
    let info_btn = compute_design_button_colors(hsla_to_rgb8(p.blue), host_bg, false);

    let primary_bg = rgb_to_hsla(primary_btn.bg.0, primary_btn.bg.1, primary_btn.bg.2);
    let primary_fg = rgb_to_hsla(primary_btn.text.0, primary_btn.text.1, primary_btn.text.2);
    let primary_active = rgb_to_hsla(
        primary_btn.active.0,
        primary_btn.active.1,
        primary_btn.active.2,
    );
    let sec_bg = p.surface_2;
    let sec_active = rgb_to_hsla(
        secondary_btn.active.0,
        secondary_btn.active.1,
        secondary_btn.active.2,
    );
    let danger_bg = rgb_to_hsla(danger_btn.bg.0, danger_btn.bg.1, danger_btn.bg.2);
    let danger_fg = rgb_to_hsla(danger_btn.text.0, danger_btn.text.1, danger_btn.text.2);
    let danger_active = rgb_to_hsla(
        danger_btn.active.0,
        danger_btn.active.1,
        danger_btn.active.2,
    );
    let warn_bg = rgb_to_hsla(warning_btn.bg.0, warning_btn.bg.1, warning_btn.bg.2);
    let warn_fg = rgb_to_hsla(warning_btn.text.0, warning_btn.text.1, warning_btn.text.2);
    let warn_active = rgb_to_hsla(
        warning_btn.active.0,
        warning_btn.active.1,
        warning_btn.active.2,
    );
    let succ_bg = rgb_to_hsla(success_btn.bg.0, success_btn.bg.1, success_btn.bg.2);
    let succ_fg = rgb_to_hsla(success_btn.text.0, success_btn.text.1, success_btn.text.2);
    let succ_active = rgb_to_hsla(
        success_btn.active.0,
        success_btn.active.1,
        success_btn.active.2,
    );
    let info_bg = rgb_to_hsla(info_btn.bg.0, info_btn.bg.1, info_btn.bg.2);
    let info_fg = rgb_to_hsla(info_btn.text.0, info_btn.text.1, info_btn.text.2);
    let info_active = rgb_to_hsla(info_btn.active.0, info_btn.active.1, info_btn.active.2);

    Theme::update(cx, |theme| {
        // DESIGN.md 2.1 / 11 节 + tokens.css：基准字号 14px，常规圆角 8px，大圆角 12px，
        // 脱离文档流的浮层（PopupMenu / Popover / Select / Dialog / Toast）开启阴影，静态卡片不加阴影
        theme.font_size = px(14.);
        theme.mono_font_size = px(13.);
        theme.radius = px(8.);
        theme.radius_lg = px(12.);
        theme.shadow = true;
        // DESIGN.md 42.1 / 42.2：关闭外侧 focus ring，统一零跳动 1px 内描边
        theme.focus_ring = false;
        // DESIGN.md 59 / 84：全局 Toast 统一顶部居中弹出
        theme.notification.placement = Anchor::TopCenter;
        // DESIGN.md 8.1：单一动效真源（遵循系统减少动态效果）
        apply_motion_policy(theme, reduced_motion);

        theme.sheet.margin_top = px(34.);
        theme.title_bar = p.titlebar;
        theme.title_bar_border = p.border_soft;
        theme.background = p.canvas;
        theme.foreground = p.text;
        theme.muted = p.surface_2;
        theme.muted_foreground = p.muted;
        theme.border = p.border;
        theme.input = p.border;
        theme.ring = primary_bg;
        theme.popover = p.surface;
        theme.popover_foreground = p.text;

        theme.sidebar = p.sidebar;
        theme.sidebar_foreground = p.text;
        theme.sidebar_border = p.border_soft;
        theme.sidebar_accent = p.accent_soft;
        theme.sidebar_accent_foreground = p.text;
        theme.sidebar_primary = primary_bg;
        theme.sidebar_primary_foreground = primary_fg;

        // DESIGN.md 43.1：独立成块普通按钮零悬停高亮（*_hover 与静止态一致），仅保留 active 按压态
        theme.primary = primary_bg;
        theme.primary_hover = primary_bg;
        theme.primary_active = primary_active;
        theme.primary_foreground = primary_fg;
        theme.button_primary = primary_bg;
        theme.button_primary_hover = primary_bg;
        theme.button_primary_active = primary_active;
        theme.button_primary_foreground = primary_fg;

        theme.secondary = sec_bg;
        theme.secondary_hover = sec_bg;
        theme.secondary_active = sec_active;
        theme.secondary_foreground = p.text_soft;
        theme.button = sec_bg;
        theme.button_hover = sec_bg;
        theme.button_active = sec_active;
        theme.button_foreground = p.text_soft;
        theme.button_secondary = sec_bg;
        theme.button_secondary_hover = sec_bg;
        theme.button_secondary_active = sec_active;
        theme.button_secondary_foreground = p.text_soft;

        theme.button_danger = danger_bg;
        theme.button_danger_hover = danger_bg;
        theme.button_danger_active = danger_active;
        theme.button_danger_foreground = danger_fg;
        theme.button_warning = warn_bg;
        theme.button_warning_hover = warn_bg;
        theme.button_warning_active = warn_active;
        theme.button_warning_foreground = warn_fg;
        theme.button_success = succ_bg;
        theme.button_success_hover = succ_bg;
        theme.button_success_active = succ_active;
        theme.button_success_foreground = succ_fg;
        theme.button_info = info_bg;
        theme.button_info_hover = info_bg;
        theme.button_info_active = info_active;
        theme.button_info_foreground = info_fg;

        // 对齐原版 shell.css .menu-item:hover：普通菜单项悬停使用 surface_hover（而非青色发光），已选中态用 accent_soft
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

        theme.info = info_bg;
        theme.info_foreground = info_fg;
        theme.success = succ_bg;
        theme.success_foreground = succ_fg;
        theme.warning = warn_bg;
        theme.warning_foreground = warn_fg;
        theme.danger = danger_bg;
        theme.danger_foreground = danger_fg;
    });
    // 将完整派生调色板写入 GPUI Global 真源，避免 from_cx 回退到默认深蓝/冷白
    cx.set_global(p);
}

pub fn toggle_polarity(current: ThemePolarity) -> ThemePolarity {
    match current {
        ThemePolarity::Light => ThemePolarity::Dark,
        ThemePolarity::Dark | ThemePolarity::System => ThemePolarity::Light,
    }
}

pub fn dag_lane_color(color_index: usize, cx: &App) -> Hsla {
    let dark = cx.theme().mode.is_dark();
    let palette_dark: [Hsla; 8] = [
        rgb(0x2ec4b6).into(),
        rgb(0x5ca0f2).into(),
        rgb(0x4cc985).into(),
        rgb(0xe7bc62).into(),
        rgb(0xae8cff).into(),
        rgb(0xf06d75).into(),
        hsla(0.53, 0.82, 0.62, 1.0),
        hsla(0.08, 0.86, 0.62, 1.0),
    ];
    let palette_light: [Hsla; 8] = [
        rgb(0x06736a).into(),
        rgb(0x1d5fa7).into(),
        rgb(0x166f43).into(),
        rgb(0x8a5800).into(),
        rgb(0x7653d4).into(),
        rgb(0xb82d39).into(),
        hsla(0.53, 0.82, 0.36, 1.0),
        hsla(0.08, 0.86, 0.40, 1.0),
    ];
    if dark {
        palette_dark[color_index % palette_dark.len()]
    } else {
        palette_light[color_index % palette_light.len()]
    }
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
    fn dark_adapt_preserves_ink_polarity_and_contrast_across_all_12_presets() {
        let dark_host = (0x11, 0x19, 0x24);
        let light_host = (0xf0, 0xf4, 0xf8);

        for preset in THEME_PRESETS {
            let accent = parse_hex_rgb(preset.accent_hex).expect("valid preset accent hex");
            let on_dark = compute_design_button_colors(accent, dark_host, false);
            let on_light = compute_design_button_colors(accent, light_host, false);
            let on_dark_hc = compute_design_button_colors(accent, dark_host, true);
            let on_light_hc = compute_design_button_colors(accent, light_host, true);

            assert_eq!(
                on_dark.use_light_ink, on_light.use_light_ink,
                "preset {} flipped ink polarity between dark and light host",
                preset.id
            );
            assert_eq!(
                on_dark.use_light_ink, on_dark_hc.use_light_ink,
                "preset {} flipped ink polarity under high contrast",
                preset.id
            );

            let cr_light = contrast_ratio_rgb(on_light.bg, on_light.text);
            let cr_dark = contrast_ratio_rgb(on_dark.bg, on_dark.text);
            let cr_light_hc = contrast_ratio_rgb(on_light_hc.bg, on_light_hc.text);
            let cr_dark_hc = contrast_ratio_rgb(on_dark_hc.bg, on_dark_hc.text);

            assert!(
                cr_light >= 2.75,
                "preset {} light-host contrast {cr_light:.2} < 2.75",
                preset.id
            );
            assert!(
                cr_dark >= 3.0,
                "preset {} dark-host contrast {cr_dark:.2} < 3.0",
                preset.id
            );
            assert!(
                cr_light_hc >= 4.5,
                "preset {} high-contrast light {cr_light_hc:.2} < 4.5",
                preset.id
            );
            assert!(
                cr_dark_hc >= 4.5,
                "preset {} high-contrast dark {cr_dark_hc:.2} < 4.5",
                preset.id
            );
            if !on_dark.use_light_ink {
                let cr_active = contrast_ratio_rgb(on_dark.active, on_dark.text);
                assert!(
                    cr_active >= 4.5,
                    "preset {} dark-ink active contrast {cr_active:.2} < 4.5",
                    preset.id
                );
            }
        }
    }

    #[test]
    fn dark_adapt_handles_near_black_yellow_and_neon_green() {
        let dark_host = (0x11, 0x19, 0x24);
        let light_host = (0xff, 0xff, 0xff);

        // 极黑底 active 应向纯白提亮 16%
        let black = compute_design_button_colors((0x05, 0x05, 0x05), dark_host, false);
        assert!(black.use_light_ink);
        assert!(
            relative_luminance_rgb(black.active) > relative_luminance_rgb(black.bg),
            "near-black active should lighten"
        );

        // 暖黄亮底应使用深字并跨明暗零翻转，且 active 色相微偏防泥绿
        let yellow_dark = compute_design_button_colors((0xfa, 0xbd, 0x2f), dark_host, false);
        let yellow_light = compute_design_button_colors((0xfa, 0xbd, 0x2f), light_host, false);
        assert!(!yellow_dark.use_light_ink);
        assert!(!yellow_light.use_light_ink);
        let (h_bg, _, _) = rgb_to_hsl(yellow_dark.bg);
        let (h_act, _, _) = rgb_to_hsl(yellow_dark.active);
        assert!(h_act < h_bg, "warm yellow active should shift hue warmer");

        // 过饱和浅荧光绿（HSL_L > 0.54，如 #59ff98）在深色背景应收敛饱和度 <= 60% 并配深墨
        let neon = compute_design_button_colors((0x59, 0xff, 0x98), dark_host, false);
        assert!(!neon.use_light_ink);
        let (_, s_out, _) = rgb_to_hsl(neon.bg);
        assert!(s_out <= 0.62, "neon green saturation {s_out:.2} should soften");
        assert!(contrast_ratio_rgb(neon.bg, neon.text) >= 4.5);

        // 中亮绿（#00ff66，HSL_L = 0.50 <= 0.54 且非暖黄）按 DESIGN.md 归入浅字派并压暗护栏
        let mid_green = compute_design_button_colors((0x00, 0xff, 0x66), dark_host, false);
        assert!(mid_green.use_light_ink);
        assert!(contrast_ratio_rgb(mid_green.bg, mid_green.text) >= 3.0);
    }

    #[test]
    fn derive_palette_uses_preset_text_hex_and_avoids_default_blue_fallback() {
        let default_dark_surface = (0x15, 0x1f, 0x2d);
        let gruvbox = THEME_PRESETS.iter().find(|p| p.id == "gruvbox").unwrap();
        let (is_dark, g_pal) = derive_palette(
            gruvbox.mode,
            Some(gruvbox.accent_hex),
            Some(gruvbox.bg_hex),
            Some(gruvbox.text_hex),
        );
        assert!(is_dark);
        let g_surface = hsla_to_rgb8(g_pal.surface);
        let g_rail = hsla_to_rgb8(g_pal.rail);
        let g_text = hsla_to_rgb8(g_pal.text);
        assert_ne!(g_surface, default_dark_surface, "gruvbox surface must not fall back to default navy");
        // Gruvbox #282828 是无偏中性暖灰，派生 surface/rail 的 R 与 B 应接近相等，不应带冷蓝偏移
        assert!((g_surface.0 as i16 - g_surface.2 as i16).abs() <= 2);
        assert!((g_rail.0 as i16 - g_rail.2 as i16).abs() <= 2);
        assert!((g_text.0 as i16 - 0xeb).abs() <= 2 && (g_text.2 as i16 - 0xb2).abs() <= 2);

        let solarized = THEME_PRESETS.iter().find(|p| p.id == "solarized-light").unwrap();
        let (is_dark_sol, s_pal) = derive_palette(
            solarized.mode,
            Some(solarized.accent_hex),
            Some(solarized.bg_hex),
            Some(solarized.text_hex),
        );
        assert!(!is_dark_sol);
        let s_surface = hsla_to_rgb8(s_pal.surface);
        let s_rail = hsla_to_rgb8(s_pal.rail);
        let s_text = hsla_to_rgb8(s_pal.text);
        assert!(s_surface.0 > s_surface.2, "solarized-light surface should stay warm");
        assert!(s_rail.0 > s_rail.2, "solarized-light rail should stay warm");
        assert!((s_text.0 as i16 - 0x65).abs() <= 2 && (s_text.2 as i16 - 0x83).abs() <= 2);
    }
}
