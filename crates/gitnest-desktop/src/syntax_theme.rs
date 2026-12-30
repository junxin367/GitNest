use crate::theme::{GitNestPalette, contrast_ratio_rgb, hsla_to_rgb8, mix_rgb, rgb_to_hsla};
use gpui_kit::Hsla;
use gpui_kit::component::highlighter::{FontStyle, HighlightTheme, ThemeStyle};
use std::sync::Arc;

#[derive(Debug, Clone, Copy)]
pub struct SyntaxPaletteSpec {
    pub keyword: u32,
    pub function: u32,
    pub string: u32,
    pub type_name: u32,
    pub number: u32,
    pub operator: u32,
    pub variable_special: u32,
    pub property: u32,
    pub comment: u32,
}

pub fn preset_syntax_spec(preset_id: Option<&str>, is_dark: bool) -> SyntaxPaletteSpec {
    match preset_id {
        Some("github-dark") => SyntaxPaletteSpec {
            keyword: 0xff7b72,
            function: 0xd2a8ff,
            string: 0xa5d6ff,
            type_name: 0xffa657,
            number: 0x79c0ff,
            operator: 0xff7b72,
            variable_special: 0xffa657,
            property: 0x79c0ff,
            comment: 0x8b949e,
        },
        Some("one-dark") => SyntaxPaletteSpec {
            keyword: 0xc678dd,
            function: 0x61afef,
            string: 0x98c379,
            type_name: 0xe5c07b,
            number: 0xd19a66,
            operator: 0x56b6c2,
            variable_special: 0xe06c75,
            property: 0xe06c75,
            comment: 0x7f848e,
        },
        Some("tokyo-night") => SyntaxPaletteSpec {
            keyword: 0xbb9af7,
            function: 0x7aa2f7,
            string: 0x9ece6a,
            type_name: 0x2ac3de,
            number: 0xff9e64,
            operator: 0x89ddff,
            variable_special: 0xf7768e,
            property: 0x73daca,
            comment: 0x6b76a8,
        },
        Some("catppuccin") => SyntaxPaletteSpec {
            keyword: 0xcba6f7,
            function: 0x89b4fa,
            string: 0xa6e3a1,
            type_name: 0xf9e2af,
            number: 0xfab387,
            operator: 0x94e2d5,
            variable_special: 0xf38ba8,
            property: 0x89dceb,
            comment: 0x7f849c,
        },
        Some("github-light") => SyntaxPaletteSpec {
            keyword: 0xcf222e,
            function: 0x8250df,
            string: 0x0a3069,
            type_name: 0x953800,
            number: 0x0550ae,
            operator: 0xcf222e,
            variable_special: 0x953800,
            property: 0x0550ae,
            comment: 0x57606a,
        },
        Some("catppuccin-latte") => SyntaxPaletteSpec {
            keyword: 0x8839ef,
            function: 0x1e66f5,
            string: 0x40a02b,
            type_name: 0xdf8e1d,
            number: 0xfe640b,
            operator: 0x179299,
            variable_special: 0xd20f39,
            property: 0x04a5e5,
            comment: 0x6c6f85,
        },
        _ if is_dark => SyntaxPaletteSpec {
            keyword: 0xae8cff,
            function: 0x5ca0f2,
            string: 0x6ee7b7,
            type_name: 0xe7bc62,
            number: 0xf69d62,
            operator: 0x2ec4b6,
            variable_special: 0xf06d75,
            property: 0x7dd3fc,
            comment: 0x7e91a6,
        },
        _ => SyntaxPaletteSpec {
            keyword: 0x7653d4,
            function: 0x1d5fa7,
            string: 0x166f43,
            type_name: 0x8a5800,
            number: 0xb44c18,
            operator: 0x06736a,
            variable_special: 0xb82d39,
            property: 0x0f5e8c,
            comment: 0x586b7f,
        },
    }
}

fn hex24_to_rgb(hex: u32) -> (u8, u8, u8) {
    (
        ((hex >> 16) & 0xff) as u8,
        ((hex >> 8) & 0xff) as u8,
        (hex & 0xff) as u8,
    )
}

fn calibrate_token_color(hex: u32, code_bg: (u8, u8, u8), is_dark: bool, min_ratio: f32) -> Hsla {
    let base = hex24_to_rgb(hex);
    let pole = if is_dark {
        (255, 255, 255)
    } else {
        (12, 18, 28)
    };
    let mut cur = base;
    let mut step = 0.08_f32;
    while contrast_ratio_rgb(cur, code_bg) < min_ratio && step <= 0.84 {
        cur = mix_rgb(base, pole, step);
        step += 0.08;
    }
    rgb_to_hsla(cur.0, cur.1, cur.2)
}

pub fn build_syntax_highlight_theme(
    preset_id: Option<&str>,
    is_dark: bool,
    p: &GitNestPalette,
) -> Arc<HighlightTheme> {
    let mut hl = (*if is_dark {
        HighlightTheme::default_dark()
    } else {
        HighlightTheme::default_light()
    })
    .clone();
    let spec = preset_syntax_spec(preset_id, is_dark);
    let code_bg_rgb = hsla_to_rgb8(p.code_bg);
    let template_ts: ThemeStyle = hl
        .style
        .syntax
        .keyword
        .or(hl.style.syntax.string)
        .unwrap_or_else(|| serde_json::from_str("{}").expect("empty ThemeStyle json"));

    let mk = |hex: u32, italic: bool, min_cr: f32| -> Option<ThemeStyle> {
        let mut ts = template_ts;
        ts.color = Some(calibrate_token_color(hex, code_bg_rgb, is_dark, min_cr));
        ts.font_style = Some(if italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        });
        ts.font_weight = None;
        Some(ts)
    };

    hl.name = format!("gitnest-{}", preset_id.unwrap_or("custom"));
    hl.style.editor_background = Some(p.code_bg);
    hl.style.editor_foreground = Some(p.text);
    hl.style.editor_active_line = Some(p.surface_hover.opacity(if is_dark { 0.35 } else { 0.5 }));
    hl.style.editor_line_number = Some(p.muted);
    hl.style.editor_active_line_number = Some(p.accent);
    hl.style.editor_gutter_background = Some(p.code_bg);
    hl.style.editor_invisible = Some(p.border);

    let syn = &mut hl.style.syntax;
    syn.keyword = mk(spec.keyword, false, 4.3);
    syn.preproc = syn.keyword;
    syn.function = mk(spec.function, false, 4.3);
    syn.string = mk(spec.string, false, 4.3);
    syn.string_regex = mk(spec.operator, false, 4.2);
    syn.string_escape = mk(spec.number, false, 4.2);
    syn.string_special = syn.string_escape;
    syn.type_ = mk(spec.type_name, false, 4.2);
    syn.constructor = syn.type_;
    syn.enum_ = syn.type_;
    syn.variant = mk(spec.number, false, 4.2);
    syn.number = mk(spec.number, false, 4.2);
    syn.boolean = syn.number;
    syn.constant = syn.number;
    syn.operator = mk(spec.operator, false, 3.9);
    syn.property = mk(spec.property, false, 4.2);
    syn.attribute = syn.type_;
    syn.tag = mk(spec.variable_special, false, 4.2);
    syn.label = syn.operator;
    syn.title = syn.function;
    syn.variable_special = mk(spec.variable_special, false, 4.2);
    syn.comment = mk(spec.comment, true, 3.3);
    syn.comment_doc = mk(spec.comment, true, 3.6);

    let mut plain_ts = template_ts;
    plain_ts.color = Some(p.text);
    plain_ts.font_style = Some(FontStyle::Normal);
    plain_ts.font_weight = None;
    syn.variable = Some(plain_ts);

    let mut punct_ts = plain_ts;
    punct_ts.color = Some(p.text_soft);
    syn.punctuation = Some(punct_ts);
    syn.punctuation_bracket = Some(punct_ts);
    syn.punctuation_delimiter = Some(punct_ts);

    Arc::new(hl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{THEME_PRESETS, derive_palette, hsla_to_hex};

    #[test]
    fn derives_distinct_wcag_readable_syntax_palettes_across_all_8_presets() {
        let mut keyword_hexes = Vec::new();
        for pr in THEME_PRESETS {
            let (is_dark, pal) = derive_palette(
                pr.mode,
                Some(pr.accent_hex),
                Some(pr.bg_hex),
                Some(pr.text_hex),
            );
            let hl = build_syntax_highlight_theme(Some(pr.id), is_dark, &pal);
            let bg = hsla_to_rgb8(pal.code_bg);
            let kw = hl.style.syntax.keyword.unwrap().color.unwrap();
            let fn_c = hl.style.syntax.function.unwrap().color.unwrap();
            let st_c = hl.style.syntax.string.unwrap().color.unwrap();
            assert!(
                contrast_ratio_rgb(hsla_to_rgb8(kw), bg) >= 4.2,
                "preset {} keyword contrast too low",
                pr.id
            );
            assert!(
                contrast_ratio_rgb(hsla_to_rgb8(fn_c), bg) >= 4.2,
                "preset {} function contrast too low",
                pr.id
            );
            assert!(
                contrast_ratio_rgb(hsla_to_rgb8(st_c), bg) >= 4.2,
                "preset {} string contrast too low",
                pr.id
            );
            keyword_hexes.push(hsla_to_hex(kw));
        }
        keyword_hexes.sort();
        keyword_hexes.dedup();
        assert!(
            keyword_hexes.len() >= 6,
            "presets must provide genuinely distinct syntax palettes"
        );
    }
}
