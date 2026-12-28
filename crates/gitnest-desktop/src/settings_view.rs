use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::app::{ActiveMainSurface, GitNestApp, SettingsSection};
use crate::icons::{
    icon_branch, icon_check, icon_chevron, icon_close, icon_collapse, icon_commit, icon_download,
    icon_eye, icon_file_code, icon_minimize, icon_refresh, icon_repository, icon_settings,
    icon_sparkles, icon_terminal, icon_warning,
};
use crate::menu_popover::{gitnest_menu_popover, menu_item};
use crate::theme::{
    DEFAULT_DARK_ACCENT, DEFAULT_DARK_BG, DEFAULT_LIGHT_ACCENT, DEFAULT_LIGHT_BG, GitNestPalette,
    THEME_PRESETS, apply_app_theme_with_colors, hsla_to_hex, is_light_color_hex,
    is_theme_preset_active, parse_hex_rgb, rgb_to_hsla,
};
use crate::ui_primitives::{CONTROL_H_COMPACT, CONTROL_H_REGULAR, viewport_width_px};
use gitnest_core::{
    AppCloseBehavior, DiffDisplayPreference, ExternalTerminalKind, ExternalToolKind, GitFetchMode,
    GitPushStrategy, ThemePolarity,
};
use gitnest_runtime::{RuntimeSnapshot, WorkspaceRuntime};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    Sizable as _, StyledExt as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState},
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    scroll::ScrollableElement as _,
    switch::Switch,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalProfileOption {
    pub kind: ExternalTerminalKind,
    pub label: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct SettingsCardLink {
    pub id: &'static str,
    pub label: &'static str,
}

pub fn section_cards(section: SettingsSection) -> &'static [SettingsCardLink] {
    match section {
        SettingsSection::General => &[
            SettingsCardLink {
                id: "settings-general-behavior",
                label: "应用行为",
            },
            SettingsCardLink {
                id: "settings-general-terminal",
                label: "默认终端",
            },
            SettingsCardLink {
                id: "settings-general-preferences",
                label: "当前偏好",
            },
        ],
        SettingsSection::Appearance => &[
            SettingsCardLink {
                id: "settings-appearance-themes",
                label: "主题预览",
            },
            SettingsCardLink {
                id: "settings-appearance-colors",
                label: "自定义颜色",
            },
        ],
        SettingsSection::Ai => &[SettingsCardLink {
            id: "settings-ai-commit-message",
            label: "AI 提交信息",
        }],
        SettingsSection::Git => &[
            SettingsCardLink {
                id: "settings-git-environment",
                label: "Git 运行环境",
            },
            SettingsCardLink {
                id: "settings-git-fetch",
                label: "远程检查策略",
            },
            SettingsCardLink {
                id: "settings-git-push",
                label: "Push 同步策略",
            },
        ],
        SettingsSection::Account => &[SettingsCardLink {
            id: "settings-account-system",
            label: "系统 Git 认证",
        }],
    }
}

pub fn default_card_for_section(section: SettingsSection) -> &'static str {
    section_cards(section)
        .first()
        .map_or("settings-general-behavior", |c| c.id)
}

pub fn compute_active_card_from_scroll(
    cards: &[SettingsCardLink],
    card_screen_ys: &HashMap<&'static str, f32>,
    viewport_top_y: f32,
    scroll_offset_y: f32,
    max_scroll_y: f32,
) -> &'static str {
    let fallback = cards.first().map_or("settings-general-behavior", |c| c.id);
    if cards.is_empty() {
        return fallback;
    }
    let scrolled_down = (-scroll_offset_y).max(0.0);
    if max_scroll_y > 4.0 && scrolled_down >= max_scroll_y - 8.0 {
        return cards.last().map_or(fallback, |c| c.id);
    }
    let mut active = fallback;
    for card in cards {
        if let Some(&screen_y) = card_screen_ys.get(card.id)
            && (screen_y - viewport_top_y) <= 24.0
        {
            active = card.id;
        }
    }
    active
}

pub struct SettingsUiState {
    pub active_card: &'static str,
    pub scroll_handle: ScrollHandle,
    pub card_screen_ys: Arc<Mutex<HashMap<&'static str, f32>>>,
    pub viewport_top_y: Arc<Mutex<f32>>,
    pub programmatic_scroll_until: Option<Instant>,
    pub ui_color_picker: Entity<ColorPickerState>,
    pub bg_color_picker: Entity<ColorPickerState>,
    pub suppress_picker_events: bool,
    pub suppress_key_input_event: bool,
    pub ai_enabled_draft: bool,
    pub ai_draft_dirty: bool,
    pub ai_draft_version: u64,
    pub ai_revealed_key: Option<String>,
    pub ai_key_len: usize,
    pub reloading: bool,
    pub settings_feedback: Option<(bool, String, String)>,
    pub ai_feedback: Option<(bool, String, String)>,
}

impl SettingsUiState {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        runtime: &Arc<WorkspaceRuntime>,
        snap: &RuntimeSnapshot,
        ai_url_input: &Entity<InputState>,
        ai_model_input: &Entity<InputState>,
        ai_key_input: &Entity<InputState>,
        ai_prompt_input: &Entity<TextareaState>,
        window: &mut Window,
        cx: &mut Context<GitNestApp>,
    ) -> (Self, Vec<Subscription>) {
        let is_light = snap.settings.appearance.theme == ThemePolarity::Light;
        let init_ui_rgb = snap
            .settings
            .appearance
            .ui_color
            .as_deref()
            .and_then(parse_hex_rgb)
            .unwrap_or(if is_light {
                DEFAULT_LIGHT_ACCENT
            } else {
                DEFAULT_DARK_ACCENT
            });
        let init_bg_rgb = snap
            .settings
            .appearance
            .background_color
            .as_deref()
            .and_then(parse_hex_rgb)
            .unwrap_or(if is_light {
                DEFAULT_LIGHT_BG
            } else {
                DEFAULT_DARK_BG
            });

        let ui_color_picker = cx.new(|cx| {
            ColorPickerState::new(window, cx).default_value(rgb_to_hsla(
                init_ui_rgb.0,
                init_ui_rgb.1,
                init_ui_rgb.2,
            ))
        });
        let bg_color_picker = cx.new(|cx| {
            ColorPickerState::new(window, cx).default_value(rgb_to_hsla(
                init_bg_rgb.0,
                init_bg_rgb.1,
                init_bg_rgb.2,
            ))
        });

        let ai_key_len = runtime
            .read_ai_api_key_checked(false)
            .map(|(len, _)| len)
            .unwrap_or(0);

        let mut subs = Vec::new();
        subs.push(
            cx.subscribe(&ui_color_picker, |app, _, ev: &ColorPickerEvent, cx| {
                let ColorPickerEvent::Change(Some(color)) = ev else {
                    return;
                };
                if app.settings_ui.suppress_picker_events {
                    return;
                }
                let hex = hsla_to_hex(*color);
                app.apply_picked_ui_color(Some(hex), cx);
            }),
        );
        subs.push(
            cx.subscribe(&bg_color_picker, |app, _, ev: &ColorPickerEvent, cx| {
                let ColorPickerEvent::Change(Some(color)) = ev else {
                    return;
                };
                if app.settings_ui.suppress_picker_events {
                    return;
                }
                let hex = hsla_to_hex(*color);
                app.apply_picked_bg_color(Some(hex), cx);
            }),
        );
        subs.push(cx.subscribe(ai_url_input, |app, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                app.mark_ai_draft_dirty();
                cx.notify();
            }
        }));
        subs.push(cx.subscribe(ai_model_input, |app, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                app.mark_ai_draft_dirty();
                cx.notify();
            }
        }));
        subs.push(cx.subscribe(ai_key_input, |app, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) && !app.settings_ui.suppress_key_input_event {
                app.settings_ai_key_dirty = true;
                app.settings_ui.ai_revealed_key = None;
                app.mark_ai_draft_dirty();
                cx.notify();
            }
        }));
        subs.push(cx.observe(ai_prompt_input, |app, _, cx| {
            app.mark_ai_draft_dirty();
            cx.notify();
        }));

        (
            Self {
                active_card: "settings-general-behavior",
                scroll_handle: ScrollHandle::new(),
                card_screen_ys: Arc::new(Mutex::new(HashMap::new())),
                viewport_top_y: Arc::new(Mutex::new(0.0)),
                programmatic_scroll_until: None,
                ui_color_picker,
                bg_color_picker,
                suppress_picker_events: false,
                suppress_key_input_event: false,
                ai_enabled_draft: snap.settings.ai.enabled,
                ai_draft_dirty: false,
                ai_draft_version: 0,
                ai_revealed_key: None,
                ai_key_len,
                reloading: false,
                settings_feedback: None,
                ai_feedback: None,
            },
            subs,
        )
    }
}

impl GitNestApp {
    pub fn mark_ai_draft_dirty(&mut self) {
        self.settings_ui.ai_draft_dirty = true;
        self.settings_ui.ai_draft_version = self.settings_ui.ai_draft_version.wrapping_add(1);
        self.settings_ui.ai_feedback = None;
    }

    pub fn current_ai_key_display_value(&self, cx: &App) -> String {
        if let Some(rev) = &self.settings_ui.ai_revealed_key {
            return rev.clone();
        }
        if self.settings_ai_key_dirty {
            return self.settings_ai_key_input.read(cx).value().to_string();
        }
        if self
            .runtime_snap
            .settings
            .ai
            .api_key_credential_ref
            .is_some()
        {
            return "*".repeat(self.settings_ui.ai_key_len);
        }
        self.settings_ai_key_input.read(cx).value().to_string()
    }

    pub fn available_terminal_profiles(&self) -> Vec<TerminalProfileOption> {
        let mut out = Vec::new();
        let has = |k: ExternalToolKind| self.discovered_tools.iter().any(|t| t.kind == k);
        if has(ExternalToolKind::WindowsTerminal) {
            out.push(TerminalProfileOption {
                kind: ExternalTerminalKind::WindowsTerminal,
                label: "Windows Terminal",
            });
        }
        if has(ExternalToolKind::PowerShell7) || has(ExternalToolKind::PowerShell) {
            out.push(TerminalProfileOption {
                kind: ExternalTerminalKind::PowerShell,
                label: "PowerShell",
            });
        }
        if has(ExternalToolKind::Cmd) {
            out.push(TerminalProfileOption {
                kind: ExternalTerminalKind::Cmd,
                label: "Command Prompt",
            });
        }
        if has(ExternalToolKind::GitBash) {
            out.push(TerminalProfileOption {
                kind: ExternalTerminalKind::GitBash,
                label: "Git Bash",
            });
        }
        out
    }

    pub fn render_settings_view(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        if !self.runtime_ready || self.settings_ui.reloading {
            return self.render_settings_skeleton(p).into_any_element();
        }
        if let Some(err_msg) = self.runtime_snap.settings_write_blocked.clone() {
            return self
                .render_settings_read_failure(&err_msg, p, cx)
                .into_any_element();
        }

        let compact_nav = viewport_width_px(window) <= 760.0;
        let narrow_cards = viewport_width_px(window) < 1120.0;
        let section = self.settings_section;
        let vp_slot = Arc::clone(&self.settings_ui.viewport_top_y);
        let ent_scroll = cx.entity().clone();

        div()
            .id("settings-page-scroll")
            .test_support()
            .size_full()
            .bg(p.canvas)
            .overflow_y_scroll()
            .track_scroll(&self.settings_ui.scroll_handle)
            .on_scroll(move |_, window, _cx| {
                let ent = ent_scroll.clone();
                window.on_next_frame(move |_, cx| {
                    let _ = ent.update(cx, |app, cx| {
                        app.sync_active_settings_card_from_scroll(cx);
                    });
                });
            })
            .child(
                canvas(
                    move |bounds, _, _| {
                        if let Ok(mut g) = vp_slot.lock() {
                            *g = f32::from(bounds.origin.y);
                        }
                    },
                    |_, _, _, _| {},
                )
                .w_full()
                .h(px(0.)),
            )
            .child(
                div()
                    .w_full()
                    .p_5()
                    .pb_7()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .children(self.render_settings_toasts(p, cx))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .when(compact_nav, |el| el.flex_col())
                            .items_start()
                            .gap_5()
                            .child(self.render_settings_left_sidebar(compact_nav, p, cx))
                            .child(
                                div()
                                    .id("settings-content-column")
                                    .flex_1()
                                    .min_w_0()
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .gap_4()
                                    .child(match section {
                                        SettingsSection::General => self
                                            .render_settings_general_section(p, cx)
                                            .into_any_element(),
                                        SettingsSection::Appearance => self
                                            .render_settings_appearance_section(narrow_cards, p, cx)
                                            .into_any_element(),
                                        SettingsSection::Ai => self
                                            .render_settings_ai_section(p, cx)
                                            .into_any_element(),
                                        SettingsSection::Git => self
                                            .render_settings_git_section(p, cx)
                                            .into_any_element(),
                                        SettingsSection::Account => self
                                            .render_settings_account_section(narrow_cards, p)
                                            .into_any_element(),
                                    }),
                            ),
                    ),
            )
            .vertical_scrollbar(&self.settings_ui.scroll_handle)
            .into_any_element()
    }

    fn render_settings_skeleton(&self, p: GitNestPalette) -> impl IntoElement {
        div()
            .id("settings-loading-skeleton")
            .test_support()
            .aria_label("正在读取应用设置")
            .size_full()
            .p_5()
            .bg(p.canvas)
            .flex()
            .gap_5()
            .child(
                div()
                    .w(px(232.))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(div().h(px(48.)).rounded(px(8.)).bg(p.surface_2))
                    .child(div().h(px(280.)).rounded(px(12.)).bg(p.surface)),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(div().h(px(180.)).rounded(px(12.)).bg(p.surface))
                    .child(div().h(px(140.)).rounded(px(12.)).bg(p.surface))
                    .child(div().h(px(160.)).rounded(px(12.)).bg(p.surface)),
            )
    }

    fn render_settings_read_failure(
        &self,
        err_msg: &str,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let detail = if err_msg.trim().is_empty() {
            "尚未取得应用设置，请重新读取。".to_string()
        } else {
            err_msg.to_string()
        };
        div()
            .id("settings-read-error-view")
            .test_support()
            .size_full()
            .p_5()
            .bg(p.canvas)
            .flex()
            .flex_col()
            .gap_5()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_semibold()
                            .text_color(p.text)
                            .child("设置"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.muted)
                            .child("读取应用设置后即可查看和修改。"),
                    ),
            )
            .child(
                div()
                    .id("settings-read-error-alert")
                    .test_support()
                    .role(Role::Alert)
                    .p_5()
                    .rounded(px(12.))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border_soft)
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .w(px(32.))
                            .h(px(32.))
                            .rounded(px(8.))
                            .bg(p.yellow_soft)
                            .text_color(p.yellow)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon_warning().small()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .items_start()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child("应用设置读取失败"),
                            )
                            .child(div().text_xs().text_color(p.muted).child(detail))
                            .child(settings_action_button(
                                "btn-settings-reload",
                                "重新读取",
                                "重新读取",
                                None,
                                true,
                                false,
                                p,
                                cx.listener(|this, _, window, cx| {
                                    this.reload_app_settings(window, cx);
                                }),
                            )),
                    ),
            )
    }

    fn render_settings_toasts(&self, p: GitNestPalette, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if let Some((ok, title, msg)) = &self.settings_ui.settings_feedback {
            out.push(
                render_inline_settings_toast(
                    "toast-settings-feedback",
                    1usize,
                    *ok,
                    title.clone(),
                    msg.clone(),
                    "关闭设置提示",
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.settings_ui.settings_feedback = None;
                        cx.notify();
                    }),
                )
                .into_any_element(),
            );
        }
        if let Some((ok, title, msg)) = &self.settings_ui.ai_feedback {
            out.push(
                render_inline_settings_toast(
                    "toast-ai-feedback",
                    2usize,
                    *ok,
                    title.clone(),
                    msg.clone(),
                    "关闭 AI 设置提示",
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.settings_ui.ai_feedback = None;
                        cx.notify();
                    }),
                )
                .into_any_element(),
            );
        }
        out
    }

    fn render_settings_left_sidebar(
        &self,
        compact_nav: bool,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let section = self.settings_section;
        let active_card = self.settings_ui.active_card;
        let sections = [
            (
                SettingsSection::General,
                "通用",
                "应用行为与偏好",
                icon_settings(),
            ),
            (
                SettingsSection::Appearance,
                "主题设置",
                "外观与颜色",
                icon_sparkles(),
            ),
            (
                SettingsSection::Ai,
                "AI 提交信息",
                "生成提交信息",
                icon_sparkles(),
            ),
            (
                SettingsSection::Git,
                "Git",
                "运行环境与同步策略",
                icon_branch(),
            ),
            (
                SettingsSection::Account,
                "账号与认证",
                "系统 Git 凭据",
                icon_repository(),
            ),
        ];

        div()
            .when(!compact_nav, |el| el.w(px(232.)))
            .when(compact_nav, |el| el.w_full())
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_5()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_semibold()
                            .text_color(p.text)
                            .child("设置"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .line_height(px(18.))
                            .text_color(p.muted)
                            .child("管理应用行为、主题、AI、Git 同步策略以及系统认证。"),
                    ),
            )
            .child(
                div()
                    .id("settings-nav-panel")
                    .test_support()
                    .aria_label("设置分组")
                    .p_2()
                    .gap_0p5()
                    .rounded(px(12.))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border_soft)
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px_3()
                            .pt_2()
                            .pb_1()
                            .text_xs()
                            .font_semibold()
                            .text_color(p.muted)
                            .child("GitNest"),
                    )
                    .children(sections.into_iter().enumerate().map(
                        |(ix, (sec, title, subtitle, icon))| {
                            let active = section == sec;
                            let cards = section_cards(sec);
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .id(("settings-nav-item", ix))
                                        .test_support()
                                        .role(Role::Button)
                                        .aria_label(title)
                                        .relative()
                                        .min_h(px(46.))
                                        .w_full()
                                        .px_3()
                                        .py_2()
                                        .rounded(px(8.))
                                        .cursor_pointer()
                                        .bg(if active {
                                            p.accent.opacity(0.09)
                                        } else {
                                            transparent_black()
                                        })
                                        .when(!active, |el| el.hover(|s| s.bg(p.surface_hover)))
                                        .flex()
                                        .items_center()
                                        .gap_3()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.select_settings_section_nav(sec, cx);
                                        }))
                                        .when(active, |el| {
                                            el.child(
                                                div()
                                                    .absolute()
                                                    .left_0()
                                                    .top(px(9.))
                                                    .bottom(px(9.))
                                                    .w(px(2.))
                                                    .rounded(px(99.))
                                                    .bg(p.accent),
                                            )
                                        })
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_color(if active { p.accent } else { p.muted })
                                                .child(icon.small()),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .gap_0p5()
                                                .overflow_hidden()
                                                .child(
                                                    div()
                                                        .text_size(px(13.))
                                                        .font_medium()
                                                        .text_color(if active {
                                                            p.text
                                                        } else {
                                                            p.muted
                                                        })
                                                        .child(title),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .truncate()
                                                        .text_color(p.muted)
                                                        .child(subtitle),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_color(if active {
                                                    p.text_soft
                                                } else {
                                                    p.muted
                                                })
                                                .child(if active {
                                                    icon_chevron().xsmall()
                                                } else {
                                                    icon_collapse().xsmall()
                                                }),
                                        ),
                                )
                                .when(active, |el| {
                                    el.child(
                                        div()
                                            .ml(px(31.))
                                            .mb_1()
                                            .pl_3()
                                            .py_1()
                                            .border_l_1()
                                            .border_color(p.border_soft)
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .children(cards.iter().map(|card| {
                                                let card_id = card.id;
                                                let is_cur = active_card == card_id;
                                                div()
                                                    .id(card_id)
                                                    .test_support()
                                                    .role(Role::Button)
                                                    .aria_label(card.label)
                                                    .relative()
                                                    .min_h(px(30.))
                                                    .w_full()
                                                    .px_2()
                                                    .rounded(px(6.))
                                                    .cursor_pointer()
                                                    .bg(if is_cur {
                                                        p.accent.opacity(0.08)
                                                    } else {
                                                        transparent_black()
                                                    })
                                                    .when(!is_cur, |s| {
                                                        s.hover(|h| h.bg(p.surface_hover))
                                                    })
                                                    .flex()
                                                    .items_center()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.scroll_to_settings_card(card_id, cx);
                                                    }))
                                                    .when(is_cur, |s| {
                                                        s.child(
                                                            div()
                                                                .absolute()
                                                                .left(px(-13.))
                                                                .top(px(8.))
                                                                .bottom(px(8.))
                                                                .w(px(2.))
                                                                .rounded(px(99.))
                                                                .bg(p.accent),
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .when(is_cur, |t| t.font_medium())
                                                            .text_color(if is_cur {
                                                                p.accent
                                                            } else {
                                                                p.muted
                                                            })
                                                            .truncate()
                                                            .child(card.label),
                                                    )
                                            })),
                                    )
                                })
                        },
                    )),
            )
    }

    fn render_settings_general_section(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let cfg = &self.runtime_snap.settings;
        let close_behavior = cfg.general.close_behavior;
        let restore_last = cfg.general.restore_last_view;
        let saved_term = cfg.general.default_terminal_kind;
        let profiles = self.available_terminal_profiles();
        let selected_term = saved_term
            .and_then(|k| profiles.iter().copied().find(|item| item.kind == k))
            .or_else(|| profiles.first().copied());
        let saved_term_available =
            saved_term.is_some_and(|k| profiles.iter().any(|item| item.kind == k));
        let diff_layout_label = match cfg.diff.layout {
            DiffDisplayPreference::Split => "并排",
            DiffDisplayPreference::Unified => "统一",
        };
        let wrap_label = if cfg.diff.wrap { "开启" } else { "关闭" };
        let commit_h_label = format!("{}px", cfg.diff.commit_panel_height);
        let ent = cx.entity().clone();

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.settings_card_shell(
                1usize,
                "settings-general-behavior",
                "应用行为",
                "控制启动导航和关闭主窗口后的行为。",
                None,
                None,
                p,
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(settings_option_card(
                                "opt-close-tray",
                                "最小化到托盘",
                                "关闭主窗口后继续在后台运行，可从系统托盘恢复。",
                                icon_minimize(),
                                close_behavior == AppCloseBehavior::Tray,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    this.mutate_settings_with_notice(cx, |s| {
                                        s.general.close_behavior = AppCloseBehavior::Tray;
                                    });
                                }),
                            ))
                            .child(settings_option_card(
                                "opt-close-quit",
                                "退出应用",
                                "关闭主窗口时结束 GitNest 和正在运行的后台任务。",
                                icon_close(),
                                close_behavior == AppCloseBehavior::Quit,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    this.mutate_settings_with_notice(cx, |s| {
                                        s.general.close_behavior = AppCloseBehavior::Quit;
                                    });
                                }),
                            )),
                    )
                    .child(settings_toggle_block(
                        "sw-restore-last-view",
                        1usize,
                        "记住上次打开的视图",
                        "重新打开 GitNest 时恢复最近使用的 Workspace 或仓库页签；设置页和操作中心不会成为启动落点。",
                        restore_last,
                        p,
                        move |checked, _, cx| {
                            let val = *checked;
                            ent.update(cx, |this, cx| {
                                this.mutate_settings_with_notice(cx, |s| {
                                    s.general.restore_last_view = val;
                                });
                            });
                        },
                    )),
            ))
            .child(self.settings_card_shell(
                2usize,
                "settings-general-terminal",
                "默认终端",
                "左侧活动栏的终端入口会使用这里解析出的默认终端。",
                Some(settings_status_pill(
                    format!("{} 个可用", profiles.len()),
                    None,
                    p.surface_3,
                    p.text_soft,
                )),
                None,
                p,
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_xs().text_color(p.muted).child("默认终端"))
                    .child(if profiles.is_empty() {
                        div()
                            .id("settings-terminal-select-disabled")
                            .test_support()
                            .aria_label("选择默认终端")
                            .h(px(CONTROL_H_REGULAR))
                            .w_full()
                            .max_w(px(360.))
                            .px_3()
                            .rounded(px(8.))
                            .bg(p.surface_2)
                            .border_1()
                            .border_color(p.border)
                            .opacity(0.72)
                            .cursor_not_allowed()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.text_disabled)
                                    .child("没有可用终端"),
                            )
                            .child(
                                div()
                                    .text_color(p.text_disabled)
                                    .child(icon_chevron().xsmall()),
                            )
                            .into_any_element()
                    } else {
                        let cur_label = selected_term
                            .map_or("没有可用终端", |t| t.label)
                            .to_string();
                        let cur_kind = selected_term.map(|t| t.kind);
                        let ent_menu = cx.entity().clone();
                        let profiles_for_menu = profiles.clone();
                        div()
                            .id("settings-terminal-select-wrap")
                            .test_support()
                            .aria_label("选择默认终端")
                            .w(px(320.))
                            .child(
                                gitnest_menu_popover(
                                    "settings-terminal-popover",
                                    320.0,
                                    Anchor::TopLeft,
                                    p,
                                )
                                .trigger(
                                    Button::new("settings-terminal-select")
                                        .cursor_pointer()
                                        .accessibility_label(cur_label.clone())
                                        .h(px(CONTROL_H_REGULAR))
                                        .w(px(320.))
                                        .p(px(0.))
                                        .rounded(px(8.))
                                        .custom(
                                            ButtonCustomVariant::new(cx)
                                                .color(transparent_black())
                                                .foreground(p.text)
                                                .hover(transparent_black())
                                                .active(transparent_black()),
                                        )
                                        .child(
                                            div()
                                                .w_full()
                                                .h_full()
                                                .px_3()
                                                .rounded(px(8.))
                                                .bg(p.surface_2)
                                                .border_1()
                                                .border_color(p.border)
                                                .hover(move |s| {
                                                    s.bg(p.surface_hover).border_color(p.accent)
                                                })
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap_2()
                                                        .min_w_0()
                                                        .flex_1()
                                                        .text_color(p.text)
                                                        .child(
                                                            div()
                                                                .text_color(p.muted)
                                                                .child(
                                                                    icon_terminal()
                                                                        .with_size(px(14.)),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_sm()
                                                                .truncate()
                                                                .child(cur_label),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .text_color(p.muted)
                                                        .child(
                                                            icon_chevron().with_size(px(14.)),
                                                        ),
                                                ),
                                        ),
                                )
                                .content(move |_, _, cx| {
                                    let weak_pop = cx.entity().downgrade();
                                    let p_pop = GitNestPalette::from_cx(cx);
                                    let mut col = div()
                                        .id("settings-terminal-menu")
                                        .test_support()
                                        .aria_label("默认终端选项")
                                        .flex()
                                        .flex_col()
                                        .gap_0p5();
                                    for (ix, item) in profiles_for_menu.iter().copied().enumerate()
                                    {
                                        let is_sel = cur_kind == Some(item.kind);
                                        let ent_item = ent_menu.clone();
                                        col = col.child(menu_item(
                                            ("settings-term-opt", ix),
                                            weak_pop.clone(),
                                            Some(icon_terminal().xsmall().into_any_element()),
                                            item.label,
                                            is_sel.then(|| icon_check().xsmall().into_any_element()),
                                            is_sel,
                                            false,
                                            false,
                                            p_pop,
                                            move |_, cx| {
                                                let _ = ent_item.update(cx, |app, cx| {
                                                    app.mutate_settings_with_notice(cx, |s| {
                                                        s.general.default_terminal_kind =
                                                            Some(item.kind);
                                                    });
                                                });
                                            },
                                        ));
                                    }
                                    col
                                }),
                            )
                            .into_any_element()
                    })
                    .when(
                        saved_term.is_some() && !saved_term_available && selected_term.is_some(),
                        |el| {
                            let fb = selected_term.map_or("", |t| t.label);
                            el.child(
                                div().text_xs().text_color(p.yellow).child(format!(
                                    "已保存的终端当前不可用，暂时回退到 {fb}；原选择会被保留。"
                                )),
                            )
                        },
                    ),
            ))
            .child(self.settings_card_shell(
                3usize,
                "settings-general-preferences",
                "当前偏好",
                "按类别查看当前差异与提交偏好。",
                None,
                None,
                p,
                div()
                    .flex()
                    .gap_3()
                    .child(preference_group_box(
                        "差异查看",
                        icon_file_code(),
                        &[("Diff 布局", diff_layout_label), ("自动换行", wrap_label)],
                        p,
                    ))
                    .child(preference_group_box(
                        "提交体验",
                        icon_commit(),
                        &[("提交区域高度", commit_h_label.as_str())],
                        p,
                    )),
            ))
    }

    fn render_settings_appearance_section(
        &self,
        narrow_cards: bool,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let app_cfg = &self.runtime_snap.settings.appearance;
        let cur_theme = app_cfg.theme;
        let cur_ui = app_cfg.ui_color.clone();
        let cur_bg = app_cfg.background_color.clone();
        let cols = if narrow_cards { 3 } else { 4 };

        let mut rows = Vec::new();
        for (row_ix, chunk) in THEME_PRESETS.chunks(cols).enumerate() {
            let mut row = div().flex().gap_3().w_full();
            for (col_ix, preset) in chunk.iter().enumerate() {
                let tile_ix = row_ix * cols + col_ix;
                let is_active =
                    is_theme_preset_active(preset, cur_theme, cur_ui.as_deref(), cur_bg.as_deref());
                let bg_rgb = parse_hex_rgb(preset.bg_hex).unwrap_or((0x11, 0x19, 0x24));
                let acc_rgb = parse_hex_rgb(preset.accent_hex).unwrap_or((0x2e, 0xc4, 0xb6));
                let txt_rgb = parse_hex_rgb(preset.text_hex).unwrap_or((0xe6, 0xed, 0xf6));
                let tile_bg = rgb_to_hsla(bg_rgb.0, bg_rgb.1, bg_rgb.2);
                let tile_acc = rgb_to_hsla(acc_rgb.0, acc_rgb.1, acc_rgb.2);
                let tile_txt = rgb_to_hsla(txt_rgb.0, txt_rgb.1, txt_rgb.2);
                let pname = preset.name;
                let pmode = preset.mode;
                let pacc = preset.accent_hex;
                let pbg = preset.bg_hex;

                row = row.child(
                    div()
                        .id(("theme-preset", tile_ix))
                        .test_support()
                        .role(Role::Button)
                        .aria_label(pname)
                        .flex_1()
                        .min_w_0()
                        .p_2()
                        .gap_2()
                        .rounded(px(8.))
                        .cursor_pointer()
                        .border_1()
                        .border_color(if is_active {
                            p.accent
                        } else {
                            transparent_black()
                        })
                        .bg(if is_active {
                            p.accent_soft
                        } else {
                            transparent_black()
                        })
                        .when(!is_active, |el| el.hover(|s| s.bg(p.surface_hover)))
                        .flex()
                        .flex_col()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_theme_preset(pmode, pname, pacc, pbg, window, cx);
                        }))
                        .child(
                            div()
                                .w_full()
                                .h(px(76.))
                                .p_3()
                                .rounded(px(6.))
                                .bg(tile_bg)
                                .border_1()
                                .border_color(gpui_kit::hsla(0.0, 0.0, 0.5, 0.2))
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .child(div().w(px(32.)).h(px(8.)).rounded(px(2.)).bg(tile_acc))
                                .child(
                                    div()
                                        .w(relative(0.70))
                                        .h(px(5.))
                                        .rounded(px(1.))
                                        .bg(tile_txt),
                                )
                                .child(
                                    div()
                                        .w(relative(0.45))
                                        .h(px(5.))
                                        .rounded(px(1.))
                                        .bg(tile_txt.opacity(0.6)),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .truncate()
                                .text_color(if is_active { p.accent } else { p.text_soft })
                                .child(pname),
                        ),
                );
            }
            for _ in chunk.len()..cols {
                row = row.child(div().flex_1());
            }
            rows.push(row);
        }

        let ui_code = cur_ui.clone().unwrap_or_else(|| "跟随当前主题".into());
        let bg_code = cur_bg.clone().unwrap_or_else(|| "跟随当前主题".into());
        let ui_has_override = cur_ui.is_some();
        let bg_has_override = cur_bg.is_some();

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.settings_card_shell(
                4usize,
                "settings-appearance-themes",
                "主题预览",
                "选择一套喜欢的配色方案，或自定义界面强调色与背景色。",
                None,
                None,
                p,
                div().flex().flex_col().gap_3().children(rows),
            ))
            .child(
                self.settings_card_shell(
                    5usize,
                    "settings-appearance-colors",
                    "自定义颜色",
                    "自定义 GitNest 的主题颜色，用于按钮、选中状态、焦点、导航标记以及背景。",
                    None,
                    None,
                    p,
                    div()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .child(color_picker_row(
                            "强调色",
                            "选择界面颜色",
                            "picker-ui-color",
                            &self.settings_ui.ui_color_picker,
                            ui_code,
                            "btn-reset-ui-color",
                            "强调色恢复默认",
                            !ui_has_override,
                            p,
                            cx.listener(|this, _, window, cx| {
                                this.reset_single_custom_color(true, window, cx);
                            }),
                        ))
                        .child(color_picker_row(
                            "背景色",
                            "选择背景颜色",
                            "picker-bg-color",
                            &self.settings_ui.bg_color_picker,
                            bg_code,
                            "btn-reset-bg-color",
                            "背景色恢复默认",
                            !bg_has_override,
                            p,
                            cx.listener(|this, _, window, cx| {
                                this.reset_single_custom_color(false, window, cx);
                            }),
                        )),
                ),
            )
    }

    fn render_settings_ai_section(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ai_cfg = &self.runtime_snap.settings.ai;
        let has_saved_key = ai_cfg.api_key_credential_ref.is_some();
        let ai_enabled = self.settings_ui.ai_enabled_draft;
        let key_visible = self.settings_ai_key_visible;
        let testing = self.ai_test_busy;
        let key_read_only = has_saved_key
            && self.settings_ui.ai_revealed_key.is_none()
            && !self.settings_ai_key_dirty;
        let masked_stars = "*".repeat(self.settings_ui.ai_key_len);
        let key_help = if has_saved_key {
            "已有 Key 保存在 Windows 安全存储。"
        } else {
            "Key 将通过 Windows 安全存储加密保存，不会写入 app-settings.json。"
        };
        let eye_label = if key_visible {
            "隐藏 API Key"
        } else {
            "显示 API Key"
        };
        let ent_sw = cx.entity().clone();

        let header_switch =
            Switch::new("sw-ai-enabled")
                .checked(ai_enabled)
                .on_change(move |checked, _, cx| {
                    let val = *checked;
                    ent_sw.update(cx, |this, cx| {
                        this.mark_ai_draft_dirty();
                        this.settings_ui.ai_enabled_draft = val;
                        cx.notify();
                    });
                });

        self.settings_card_shell(
            6usize,
            "settings-ai-commit-message",
            "AI 提交信息",
            "根据当前提交范围生成提交信息，结果仍由你确认后提交。",
            None,
            Some(
                div()
                    .id("ai-enable-switch-wrap")
                    .test_support()
                    .aria_label("启用 AI 提交信息")
                    .child(header_switch)
                    .into_any_element(),
            ),
            p,
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .gap_3()
                        .child(
                            div()
                                .id("ai-url-field")
                                .test_support()
                                .aria_label("API URL")
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().text_xs().text_color(p.muted).child("API URL"))
                                .child(Input::new(&self.settings_ai_url_input).small()),
                        )
                        .child(
                            div()
                                .id("ai-model-field")
                                .test_support()
                                .aria_label("模型")
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().text_xs().text_color(p.muted).child("模型"))
                                .child(Input::new(&self.settings_ai_model_input).small()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_xs().text_color(p.muted).child("API Key"))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .id("ai-key-field")
                                        .test_support()
                                        .aria_label("API Key")
                                        .flex_1()
                                        .child(if key_read_only {
                                            div()
                                                .id("ai-api-key-readonly")
                                                .h(px(CONTROL_H_COMPACT))
                                                .w_full()
                                                .px_2p5()
                                                .rounded(px(8.))
                                                .bg(p.surface_2)
                                                .border_1()
                                                .border_color(p.border)
                                                .flex()
                                                .items_center()
                                                .text_xs()
                                                .text_color(if masked_stars.is_empty() {
                                                    p.muted
                                                } else {
                                                    p.text
                                                })
                                                .child(if masked_stars.is_empty() {
                                                    "已保存".to_string()
                                                } else {
                                                    masked_stars
                                                })
                                                .into_any_element()
                                        } else {
                                            Input::new(&self.settings_ai_key_input)
                                                .small()
                                                .into_any_element()
                                        }),
                                )
                                .child(
                                    div()
                                        .id("btn-toggle-ai-key")
                                        .test_support()
                                        .role(Role::Button)
                                        .aria_label(eye_label)
                                        .w(px(CONTROL_H_COMPACT))
                                        .h(px(CONTROL_H_COMPACT))
                                        .rounded(px(8.))
                                        .cursor_pointer()
                                        .bg(p.surface_2)
                                        .border_1()
                                        .border_color(p.border)
                                        .text_color(if key_visible {
                                            p.accent
                                        } else {
                                            p.text_soft
                                        })
                                        .hover(|s| s.bg(p.hover_button_bg(p.surface_2)))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.toggle_ai_key_visibility(window, cx);
                                        }))
                                        .child(icon_eye().xsmall()),
                                ),
                        )
                        .child(div().text_xs().text_color(p.muted).child(key_help)),
                )
                .child(
                    div()
                        .id("ai-prompt-field")
                        .test_support()
                        .aria_label("提交信息提示词")
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_xs().text_color(p.muted).child("提交信息提示词"))
                        .child(Textarea::new(&self.settings_ai_prompt_input)),
                )
                .child(div().text_xs().text_color(p.muted).child(
                    "可填写基础地址或完整的 /chat/completions 地址；基础地址会自动补全端点。",
                ))
                .child(
                    div()
                        .pt_1()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap_2()
                        .child(settings_action_button(
                            "btn-test-ai",
                            if testing {
                                "测试中…"
                            } else {
                                "测试连接"
                            },
                            "测试连接",
                            Some(if testing {
                                icon_refresh()
                            } else {
                                icon_check()
                            }),
                            false,
                            testing,
                            p,
                            cx.listener(|this, _, window, cx| {
                                this.test_ai_connection_async(window, cx);
                            }),
                        ))
                        .child(settings_action_button(
                            "btn-save-ai",
                            "保存 AI 设置",
                            "保存 AI 设置",
                            Some(icon_check()),
                            true,
                            testing,
                            p,
                            cx.listener(|this, _, window, cx| {
                                this.save_settings_form(window, cx);
                            }),
                        )),
                ),
        )
    }

    fn render_settings_git_section(
        &self,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let git_cfg = &self.runtime_snap.settings.git;
        let has_git = self.runtime_snap.git_version.is_some();
        let git_ver = self
            .runtime_snap
            .git_version
            .clone()
            .unwrap_or_else(|| "未检测".into());
        let git_exe = self
            .runtime_snap
            .git_executable_path
            .clone()
            .unwrap_or_else(|| "不可用".into());

        let auto_fetch_active = git_cfg.auto_fetch;
        let manual_fetch_active = !git_cfg.auto_fetch && git_cfg.fetch_mode == GitFetchMode::Manual;
        let startup_fetch_active =
            !git_cfg.auto_fetch && git_cfg.fetch_mode == GitFetchMode::Startup;
        let push_strategy = git_cfg.push_strategy;

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.settings_card_shell(
                7usize,
                "settings-git-environment",
                "Git 运行环境",
                "查看当前 Git 版本与运行环境。",
                Some(settings_status_pill(
                    if has_git { "可用" } else { "不可用" },
                    Some(if has_git {
                        icon_check()
                    } else {
                        icon_warning()
                    }),
                    if has_git { p.green_soft } else { p.red_soft },
                    if has_git { p.green } else { p.red },
                )),
                None,
                p,
                div()
                    .flex()
                    .gap_3()
                    .child(settings_info_cell("Git 版本", git_ver, p))
                    .child(settings_info_cell("执行文件", git_exe, p)),
            ))
            .child(self.settings_card_shell(
                8usize,
                "settings-git-fetch",
                "远程检查策略",
                "同步远程分支，并自动清理远程已删除的分支引用。",
                None,
                None,
                p,
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(settings_option_card(
                        "opt-fetch-auto",
                        "自动 Fetch（推荐）",
                        "打开或切换仓库时自动获取，随后每 5 分钟更新当前仓库的所有远程。后台失败时保留已有数据。",
                        icon_refresh(),
                        auto_fetch_active,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.mutate_settings_with_notice(cx, |s| {
                                s.git.auto_fetch = true;
                                s.git.fetch_mode = GitFetchMode::Manual;
                                s.git.auto_fetch_interval_minutes = 5;
                            });
                        }),
                    ))
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(settings_option_card(
                                "opt-fetch-manual",
                                "手动 Fetch",
                                "点击 Fetch 时同步远程分支，并清理远程已删除的分支引用。",
                                icon_download(),
                                manual_fetch_active,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    this.mutate_settings_with_notice(cx, |s| {
                                        s.git.auto_fetch = false;
                                        s.git.fetch_mode = GitFetchMode::Manual;
                                    });
                                }),
                            ))
                            .child(settings_option_card(
                                "opt-fetch-startup",
                                "启动时检查",
                                "每次启动且 Workspace 加载完成后，对全部仓库执行一次 Fetch，并清理失效的远程分支引用。",
                                icon_refresh(),
                                startup_fetch_active,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    this.mutate_settings_with_notice(cx, |s| {
                                        s.git.auto_fetch = false;
                                        s.git.fetch_mode = GitFetchMode::Startup;
                                    });
                                }),
                            )),
                    )
                    .child(
                        div()
                            .p_3()
                            .rounded(px(8.))
                            .bg(p.yellow_soft)
                            .border_1()
                            .border_color(p.yellow.opacity(0.24))
                            .flex()
                            .items_start()
                            .gap_2()
                            .child(
                                div()
                                    .pt_0p5()
                                    .text_color(p.yellow)
                                    .child(icon_check().small()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(p.text_soft)
                                            .child("仅更新远程跟踪引用"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(p.muted)
                                            .child("远程检查会保留本地分支、标签和未提交改动，不会自动 Pull、Merge 或 Rebase。"),
                                    ),
                            ),
                    ),
            ))
            .child(self.settings_card_shell(
                9usize,
                "settings-git-push",
                "Push 同步策略",
                "当 Push 发现远程分支已有更新时，先按这里的策略同步，再继续 Push。",
                None,
                None,
                p,
                div()
                    .flex()
                    .gap_3()
                    .child(settings_option_card(
                        "opt-push-rebase",
                        "Rebase",
                        "将本地提交重新应用到远程更新之后，保持线性历史。",
                        icon_branch(),
                        push_strategy == GitPushStrategy::Rebase,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.mutate_settings_with_notice(cx, |s| {
                                s.git.push_strategy = GitPushStrategy::Rebase;
                            });
                        }),
                    ))
                    .child(settings_option_card(
                        "opt-push-merge",
                        "Merge",
                        "将远程更新合并到当前分支，必要时生成 Merge 提交。",
                        icon_branch(),
                        push_strategy == GitPushStrategy::Merge,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.mutate_settings_with_notice(cx, |s| {
                                s.git.push_strategy = GitPushStrategy::Merge;
                            });
                        }),
                    )),
            ))
    }

    fn render_settings_account_section(
        &self,
        narrow_cards: bool,
        p: GitNestPalette,
    ) -> impl IntoElement {
        let (user_name, user_email, cred_helpers, ssh_agent, ssh_config) =
            read_local_git_auth_summary();
        let items = [
            ("默认用户名", user_name),
            ("默认邮箱", user_email),
            ("Credential Helpers", cred_helpers),
            ("SSH Agent", ssh_agent),
            (".ssh/config", ssh_config),
            ("全局 Git 配置", "保持不变".to_string()),
        ];
        let cols = if narrow_cards { 2 } else { 3 };
        let mut grid_rows = Vec::new();
        for chunk in items.chunks(cols) {
            let mut row = div().flex().gap_3().w_full();
            for (label, val) in chunk {
                row = row.child(settings_info_cell(label, val.clone(), p));
            }
            grid_rows.push(row);
        }

        self.settings_card_shell(
            10usize,
            "settings-account-system",
            "系统 Git 认证",
            "所有远程 Git 操作均使用系统认证，不保存或注入 GitNest 账号凭据。",
            Some(settings_status_pill(
                "默认",
                Some(icon_check()),
                p.green_soft,
                p.green,
            )),
            None,
            p,
            div().flex().flex_col().gap_3().children(grid_rows),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn settings_card_shell(
        &self,
        card_num: usize,
        card_id: &'static str,
        title: &'static str,
        description: &'static str,
        badge: Option<AnyElement>,
        action: Option<AnyElement>,
        p: GitNestPalette,
        body: impl IntoElement,
    ) -> impl IntoElement {
        let slot = Arc::clone(&self.settings_ui.card_screen_ys);
        div()
            .id(("settings-card-panel", card_num))
            .w_full()
            .min_w_0()
            .rounded(px(12.))
            .border_1()
            .border_color(p.border_soft)
            .bg(p.surface)
            .flex()
            .flex_col()
            .child(
                canvas(
                    move |bounds, _, _| {
                        if let Ok(mut map) = slot.lock() {
                            map.insert(card_id, f32::from(bounds.origin.y));
                        }
                    },
                    |_, _, _, _| {},
                )
                .w_full()
                .h(px(0.)),
            )
            .child(
                div()
                    .p_4()
                    .border_b_1()
                    .border_color(p.border_soft)
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .line_height(px(18.))
                                    .text_color(p.muted)
                                    .child(description),
                            ),
                    )
                    .when_some(action, |el, act| el.child(act))
                    .when_some(badge, |el, b| el.child(b)),
            )
            .child(div().p_4().child(body))
    }

    pub fn select_settings_section_nav(
        &mut self,
        section: SettingsSection,
        cx: &mut Context<Self>,
    ) {
        let same = self.settings_section == section;
        self.navigate_to_settings_section(section, cx);
        if same {
            let first = default_card_for_section(section);
            self.scroll_to_settings_card(first, cx);
        } else {
            self.settings_ui
                .scroll_handle
                .set_offset(point(px(0.), px(0.)));
            cx.notify();
        }
    }

    pub fn scroll_to_settings_card(&mut self, card_id: &'static str, cx: &mut Context<Self>) {
        self.settings_ui.active_card = card_id;
        self.settings_ui.programmatic_scroll_until =
            Some(Instant::now() + Duration::from_millis(260));
        let cur_offset_y = f32::from(self.settings_ui.scroll_handle.offset().y);
        let max_scroll_y = f32::from(self.settings_ui.scroll_handle.max_offset().y).abs();
        let vp_top = self
            .settings_ui
            .viewport_top_y
            .lock()
            .map(|g| *g)
            .unwrap_or(0.0);
        let target_screen_y = self
            .settings_ui
            .card_screen_ys
            .lock()
            .ok()
            .and_then(|m| m.get(card_id).copied());
        if let Some(screen_y) = target_screen_y {
            let natural_y = (screen_y - vp_top - cur_offset_y - 16.0).max(0.0);
            let clamped = natural_y.min(max_scroll_y);
            self.settings_ui
                .scroll_handle
                .set_offset(point(px(0.), px(-clamped)));
        }
        cx.notify();
    }

    pub fn sync_active_settings_card_from_scroll(&mut self, cx: &mut Context<Self>) {
        if let Some(until) = self.settings_ui.programmatic_scroll_until {
            if Instant::now() < until {
                return;
            }
            self.settings_ui.programmatic_scroll_until = None;
        }
        let cards = section_cards(self.settings_section);
        let cur_offset_y = f32::from(self.settings_ui.scroll_handle.offset().y);
        let max_scroll_y = f32::from(self.settings_ui.scroll_handle.max_offset().y).abs();
        let vp_top = self
            .settings_ui
            .viewport_top_y
            .lock()
            .map(|g| *g)
            .unwrap_or(0.0);
        let next_card = if let Ok(map) = self.settings_ui.card_screen_ys.lock() {
            compute_active_card_from_scroll(cards, &map, vp_top, cur_offset_y, max_scroll_y)
        } else {
            return;
        };
        if self.settings_ui.active_card != next_card {
            self.settings_ui.active_card = next_card;
            cx.notify();
        }
    }

    pub fn reload_app_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_ui.reloading = true;
        cx.notify();
        let res = self.runtime.reload_settings();
        self.settings_ui.reloading = false;
        self.sync_from_runtime(cx);
        if let Ok(loaded) = res {
            self.settings_ui.settings_feedback = None;
            self.settings_ui.ai_enabled_draft = loaded.ai.enabled;
            self.settings_ui.ai_draft_dirty = false;
            self.settings_ai_key_dirty = false;
            self.settings_ai_key_visible = false;
            self.settings_ui.ai_revealed_key = None;
            self.settings_ui.ai_key_len = self
                .runtime
                .read_ai_api_key_checked(false)
                .map(|(n, _)| n)
                .unwrap_or(0);
            self.settings_ai_url_input.update(cx, |s, cx| {
                s.set_value(loaded.ai.api_url.clone(), window, cx)
            });
            self.settings_ai_model_input
                .update(cx, |s, cx| s.set_value(loaded.ai.model.clone(), window, cx));
            self.settings_ai_prompt_input.update(cx, |s, cx| {
                s.set_value(loaded.ai.prompt.clone(), window, cx)
            });
            self.settings_ui.suppress_key_input_event = true;
            self.settings_ai_key_input
                .update(cx, |s, cx| s.set_value("", window, cx));
            self.settings_ui.suppress_key_input_event = false;
            apply_app_theme_with_colors(
                loaded.appearance.theme,
                &loaded.appearance.theme_preset,
                loaded.appearance.ui_color.as_deref(),
                loaded.appearance.background_color.as_deref(),
                cx,
            );
            self.sync_color_pickers_from_settings(window, cx);
        }
        cx.notify();
    }

    fn mutate_settings_with_notice(
        &mut self,
        cx: &mut Context<Self>,
        mutator: impl FnOnce(&mut gitnest_core::AppSettings),
    ) {
        let mut next = self.runtime_snap.settings.clone();
        mutator(&mut next);
        match self.runtime.update_settings(next, None) {
            Ok(()) => {
                self.settings_ui.settings_feedback = None;
                self.sync_from_runtime(cx);
            }
            Err(err) => {
                self.settings_ui.settings_feedback =
                    Some((false, "设置操作未完成".into(), err.to_string()));
                cx.notify();
            }
        }
    }

    fn sync_color_pickers_from_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app_cfg = &self.runtime_snap.settings.appearance;
        let is_light = app_cfg.theme == ThemePolarity::Light;
        let ui_rgb = app_cfg
            .ui_color
            .as_deref()
            .and_then(parse_hex_rgb)
            .unwrap_or(if is_light {
                DEFAULT_LIGHT_ACCENT
            } else {
                DEFAULT_DARK_ACCENT
            });
        let bg_rgb = app_cfg
            .background_color
            .as_deref()
            .and_then(parse_hex_rgb)
            .unwrap_or(if is_light {
                DEFAULT_LIGHT_BG
            } else {
                DEFAULT_DARK_BG
            });
        self.settings_ui.suppress_picker_events = true;
        self.settings_ui.ui_color_picker.update(cx, |s, cx| {
            s.set_value(rgb_to_hsla(ui_rgb.0, ui_rgb.1, ui_rgb.2), window, cx);
        });
        self.settings_ui.bg_color_picker.update(cx, |s, cx| {
            s.set_value(rgb_to_hsla(bg_rgb.0, bg_rgb.1, bg_rgb.2), window, cx);
        });
        self.settings_ui.suppress_picker_events = false;
    }

    pub fn apply_picked_ui_color(&mut self, ui_hex: Option<String>, cx: &mut Context<Self>) {
        let mut next = self.runtime_snap.settings.clone();
        next.appearance.ui_color = ui_hex;
        apply_app_theme_with_colors(
            next.appearance.theme,
            &next.appearance.theme_preset,
            next.appearance.ui_color.as_deref(),
            next.appearance.background_color.as_deref(),
            cx,
        );
        match self.runtime.update_settings(next, None) {
            Ok(()) => self.sync_from_runtime(cx),
            Err(e) => {
                self.settings_ui.settings_feedback =
                    Some((false, "设置操作未完成".into(), e.to_string()));
                cx.notify();
            }
        }
    }

    pub fn apply_picked_bg_color(&mut self, bg_hex: Option<String>, cx: &mut Context<Self>) {
        let mut next = self.runtime_snap.settings.clone();
        if let Some(ref hex) = bg_hex
            && let Some(is_light) = is_light_color_hex(hex)
        {
            next.appearance.theme = if is_light {
                ThemePolarity::Light
            } else {
                ThemePolarity::Dark
            };
        }
        next.appearance.background_color = bg_hex;
        apply_app_theme_with_colors(
            next.appearance.theme,
            &next.appearance.theme_preset,
            next.appearance.ui_color.as_deref(),
            next.appearance.background_color.as_deref(),
            cx,
        );
        match self.runtime.update_settings(next, None) {
            Ok(()) => self.sync_from_runtime(cx),
            Err(e) => {
                self.settings_ui.settings_feedback =
                    Some((false, "设置操作未完成".into(), e.to_string()));
                cx.notify();
            }
        }
    }

    pub fn reset_single_custom_color(
        &mut self,
        is_ui: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if is_ui {
            self.apply_picked_ui_color(None, cx);
        } else {
            self.apply_picked_bg_color(None, cx);
        }
        self.sync_color_pickers_from_settings(window, cx);
    }

    pub fn apply_theme_preset(
        &mut self,
        mode: ThemePolarity,
        name: &str,
        accent_hex: &str,
        bg_hex: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_default = THEME_PRESETS
            .iter()
            .find(|p| p.name == name)
            .is_some_and(|p| p.is_default);
        let mut next = self.runtime_snap.settings.clone();
        next.appearance.theme = mode;
        next.appearance.theme_preset = name.to_string();
        next.appearance.ui_color = (!is_default).then(|| accent_hex.to_string());
        next.appearance.background_color = (!is_default).then(|| bg_hex.to_string());
        self.settings_ui_color_input.update(cx, |s, cx| {
            s.set_value(if is_default { "" } else { accent_hex }, window, cx);
        });
        self.settings_bg_color_input.update(cx, |s, cx| {
            s.set_value(if is_default { "" } else { bg_hex }, window, cx);
        });
        apply_app_theme_with_colors(
            mode,
            name,
            next.appearance.ui_color.as_deref(),
            next.appearance.background_color.as_deref(),
            cx,
        );
        let _ = self.runtime.update_settings(next, None);
        self.sync_from_runtime(cx);
        self.sync_color_pickers_from_settings(window, cx);
    }

    pub fn toggle_ai_key_visibility(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_ai_key_visible {
            self.settings_ai_key_visible = false;
            if self.settings_ui.ai_revealed_key.take().is_some() && !self.settings_ai_key_dirty {
                self.settings_ui.suppress_key_input_event = true;
                self.settings_ai_key_input.update(cx, |s, cx| {
                    s.set_value("", window, cx);
                    s.set_masked(true, window, cx);
                });
                self.settings_ui.suppress_key_input_event = false;
            } else {
                self.settings_ai_key_input
                    .update(cx, |s, cx| s.set_masked(true, window, cx));
            }
            cx.notify();
            return;
        }

        let has_saved = self
            .runtime_snap
            .settings
            .ai
            .api_key_credential_ref
            .is_some();
        if self.settings_ai_key_dirty || !has_saved {
            self.settings_ai_key_visible = true;
            self.settings_ai_key_input
                .update(cx, |s, cx| s.set_masked(false, window, cx));
            cx.notify();
            return;
        }

        match self.runtime.read_ai_api_key_checked(true) {
            Ok((len, Some(plain))) => {
                self.settings_ui.ai_key_len = len;
                self.settings_ui.ai_revealed_key = Some(plain.clone());
                self.settings_ai_key_visible = true;
                self.settings_ui.ai_feedback = None;
                self.settings_ui.suppress_key_input_event = true;
                self.settings_ai_key_input.update(cx, |s, cx| {
                    s.set_masked(false, window, cx);
                    s.set_value(plain, window, cx);
                });
                self.settings_ui.suppress_key_input_event = false;
            }
            Ok((_, None)) => {
                self.settings_ui.ai_feedback = Some((
                    false,
                    "无法显示 API Key".into(),
                    "未找到已保存的 API Key。".into(),
                ));
            }
            Err(err) => {
                self.settings_ui.ai_feedback =
                    Some((false, "无法显示 API Key".into(), err.to_string()));
            }
        }
        cx.notify();
    }

    pub fn test_ai_connection_async(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self
            .settings_ai_url_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let model = self
            .settings_ai_model_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        if url.is_empty() || model.is_empty() {
            self.settings_ui.ai_feedback = Some((
                false,
                "无法测试 AI 连接".into(),
                "请先填写 API URL 和模型。".into(),
            ));
            cx.notify();
            return;
        }
        let typed_key = self
            .settings_ai_key_dirty
            .then(|| {
                self.settings_ai_key_input
                    .read(cx)
                    .value()
                    .trim()
                    .to_string()
            })
            .filter(|s| !s.is_empty());
        let has_saved_key = self
            .runtime_snap
            .settings
            .ai
            .api_key_credential_ref
            .is_some();
        if typed_key.is_none() && !has_saved_key {
            self.settings_ui.ai_feedback = Some((
                false,
                "无法测试 AI 连接".into(),
                "请先填写 API Key。".into(),
            ));
            cx.notify();
            return;
        }

        let draft_ver = self.settings_ui.ai_draft_version;
        self.ai_test_busy = true;
        self.ai_test_result = None;
        self.settings_ui.ai_feedback = None;
        cx.notify();
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        rt.test_ai_connection_checked(&url, &model, typed_key.as_deref())
                            .await
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, _w, cx| {
                app.ai_test_busy = false;
                if app.settings_ui.ai_draft_version != draft_ver {
                    cx.notify();
                    return;
                }
                match res {
                    Ok(out) => {
                        let msg = format!("{} 已通过 {} 返回兼容响应。", out.model, out.endpoint);
                        app.ai_test_result = Some((true, msg.clone()));
                        app.settings_ui.ai_feedback = Some((true, "AI 连接测试成功".into(), msg));
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        app.ai_test_result = Some((false, msg.clone()));
                        app.settings_ui.ai_feedback = Some((false, "AI 连接测试失败".into(), msg));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn navigate_to_settings_section(
        &mut self,
        section: SettingsSection,
        cx: &mut Context<Self>,
    ) {
        if self.settings_section != section {
            if let Ok(mut map) = self.settings_ui.card_screen_ys.lock() {
                map.clear();
            }
        }
        if section != SettingsSection::Ai {
            self.settings_ai_key_visible = false;
            self.settings_ui.ai_revealed_key = None;
        }
        self.settings_section = section;
        self.settings_ui.active_card = default_card_for_section(section);
        self.surface = ActiveMainSurface::Settings;
        cx.notify();
    }

    pub fn save_settings_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self
            .settings_ai_url_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let model = self
            .settings_ai_model_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let prompt = self
            .settings_ai_prompt_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let enabled = self.settings_ui.ai_enabled_draft;
        if enabled && (url.is_empty() || model.is_empty() || prompt.is_empty()) {
            self.settings_ui.ai_feedback = Some((
                false,
                "AI 设置未保存".into(),
                "启用 AI 提交信息前，请填写 API URL、模型和提示词。".into(),
            ));
            cx.notify();
            return;
        }

        let mut next = self.runtime_snap.settings.clone();
        next.ai.enabled = enabled;
        next.ai.api_url = url.clone();
        next.ai.model = model.clone();
        next.ai.prompt = prompt.clone();
        let api_key_override = self
            .settings_ai_key_dirty
            .then(|| {
                self.settings_ai_key_input
                    .read(cx)
                    .value()
                    .trim()
                    .to_string()
            })
            .filter(|s| !s.is_empty());

        match self
            .runtime
            .update_settings(next, api_key_override.as_deref())
        {
            Ok(()) => {
                self.settings_ai_key_dirty = false;
                self.settings_ui.ai_draft_dirty = false;
                self.settings_ai_key_visible = false;
                self.settings_ui.ai_revealed_key = None;
                self.settings_ui.ai_feedback = None;
                self.settings_ui.settings_feedback =
                    Some((true, "设置已更新".into(), "AI 提交信息设置已保存。".into()));
                self.settings_ui.ai_key_len = self
                    .runtime
                    .read_ai_api_key_checked(false)
                    .map(|(n, _)| n)
                    .unwrap_or(0);
                self.settings_ai_url_input
                    .update(cx, |s, cx| s.set_value(url, window, cx));
                self.settings_ai_model_input
                    .update(cx, |s, cx| s.set_value(model, window, cx));
                self.settings_ai_prompt_input
                    .update(cx, |s, cx| s.set_value(prompt, window, cx));
                self.settings_ui.suppress_key_input_event = true;
                self.settings_ai_key_input.update(cx, |s, cx| {
                    s.set_masked(true, window, cx);
                    s.set_value("", window, cx);
                });
                self.settings_ui.suppress_key_input_event = false;
                self.sync_from_runtime(cx);
            }
            Err(err) => {
                self.settings_ui.settings_feedback =
                    Some((false, "设置操作未完成".into(), err.to_string()));
                cx.notify();
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn settings_action_button(
    id: &'static str,
    label: &'static str,
    aria_label: &'static str,
    icon: Option<gpui_kit::component::Icon>,
    primary: bool,
    disabled: bool,
    p: GitNestPalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let base_bg = if primary { p.primary_fill } else { p.surface_2 };
    let border_c = if primary { p.primary_fill } else { p.border };
    let fg = if primary {
        p.on_primary_fill
    } else if disabled {
        p.text_disabled
    } else {
        p.text
    };
    let hover_bg = p.hover_button_bg(base_bg);

    div()
        .id(id)
        .test_support()
        .role(Role::Button)
        .aria_label(aria_label)
        .h(px(CONTROL_H_COMPACT))
        .px_3()
        .rounded(px(8.))
        .bg(base_bg)
        .border_1()
        .border_color(border_c)
        .text_color(fg)
        .flex()
        .items_center()
        .gap_2()
        .when(disabled, |el| el.opacity(0.6).cursor_not_allowed())
        .when(!disabled, |el| {
            el.cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(on_click)
        })
        .when_some(icon, |el, ic| el.child(ic.xsmall()))
        .child(div().text_xs().font_medium().child(label))
}

#[allow(clippy::too_many_arguments)]
fn render_inline_settings_toast(
    id: &'static str,
    close_ix: usize,
    ok: bool,
    title: String,
    message: String,
    close_label: &'static str,
    p: GitNestPalette,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let fg = if ok { p.green } else { p.red };
    let bg = if ok { p.green_soft } else { p.red_soft };
    div()
        .id(id)
        .test_support()
        .role(Role::Status)
        .w_full()
        .px_3p5()
        .py_2p5()
        .rounded(px(10.))
        .bg(p.surface)
        .border_1()
        .border_color(fg.opacity(0.35))
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2p5()
                .min_w_0()
                .child(
                    div()
                        .w(px(24.))
                        .h(px(24.))
                        .rounded(px(6.))
                        .bg(bg)
                        .text_color(fg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(if ok {
                            icon_check().xsmall()
                        } else {
                            icon_warning().xsmall()
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(p.text)
                                .child(title),
                        )
                        .child(div().text_xs().text_color(p.text_soft).child(message)),
                ),
        )
        .child(
            div()
                .id(("toast-settings-close", close_ix))
                .test_support()
                .role(Role::Button)
                .aria_label(close_label)
                .w(px(24.))
                .h(px(24.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_color(p.muted)
                .hover(|s| s.bg(p.surface_hover).text_color(p.text))
                .flex()
                .items_center()
                .justify_center()
                .on_click(on_close)
                .child(icon_close().xsmall()),
        )
}

fn settings_status_pill(
    label: impl Into<SharedString>,
    icon: Option<gpui_kit::component::Icon>,
    bg: Hsla,
    fg: Hsla,
) -> AnyElement {
    div()
        .h(px(24.))
        .px_2p5()
        .rounded(px(99.))
        .bg(bg)
        .text_color(fg)
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap_1()
        .when_some(icon, |el, ic| el.child(ic.xsmall()))
        .child(div().text_xs().font_medium().child(label.into()))
        .into_any_element()
}

fn settings_option_card(
    id: &'static str,
    title: &'static str,
    description: &'static str,
    icon: gpui_kit::component::Icon,
    active: bool,
    p: GitNestPalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .role(Role::Button)
        .aria_label(title)
        .flex_1()
        .min_w_0()
        .p_3()
        .gap_2()
        .rounded(px(8.))
        .cursor_pointer()
        .bg(if active { p.accent_soft } else { p.surface_2 })
        .border_1()
        .border_color(if active {
            p.accent.opacity(0.48)
        } else {
            p.border_soft
        })
        .when(!active, |el| {
            el.hover(|s| s.border_color(p.border).text_color(p.text))
        })
        .flex()
        .flex_col()
        .on_click(on_click)
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(28.))
                        .h(px(28.))
                        .rounded(px(8.))
                        .bg(if active { p.surface } else { p.surface_3 })
                        .text_color(if active { p.accent } else { p.muted })
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon.small()),
                )
                .child(
                    div()
                        .text_size(px(13.))
                        .font_semibold()
                        .text_color(if active { p.text } else { p.text_soft })
                        .child(title),
                ),
        )
        .child(
            div()
                .text_xs()
                .line_height(px(18.))
                .text_color(p.muted)
                .child(description),
        )
}

fn settings_toggle_block(
    switch_id: &'static str,
    wrap_ix: usize,
    label: &'static str,
    description: &'static str,
    checked: bool,
    p: GitNestPalette,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .min_h(px(48.))
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(13.))
                        .font_medium()
                        .text_color(p.text_soft)
                        .child(label),
                )
                .child(
                    div()
                        .max_w(px(620.))
                        .text_xs()
                        .line_height(px(18.))
                        .text_color(p.muted)
                        .child(description),
                ),
        )
        .child(
            div()
                .id(("settings-switch-wrap", wrap_ix))
                .test_support()
                .aria_label(label)
                .child(Switch::new(switch_id).checked(checked).on_change(on_change)),
        )
}

fn preference_group_box(
    title: &'static str,
    icon: gpui_kit::component::Icon,
    rows: &[(&'static str, &str)],
    p: GitNestPalette,
) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .rounded(px(8.))
        .bg(p.surface_2)
        .border_1()
        .border_color(p.border_soft)
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            div()
                .min_h(px(40.))
                .px_3()
                .border_b_1()
                .border_color(p.border_soft)
                .flex()
                .items_center()
                .gap_2()
                .child(div().text_color(p.accent).child(icon.xsmall()))
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(p.text)
                        .child(title),
                ),
        )
        .child(
            div()
                .px_3()
                .py_2()
                .flex()
                .flex_col()
                .children(rows.iter().enumerate().map(|(ix, (k, v))| {
                    div()
                        .min_h(px(32.))
                        .when(ix > 0, |el| el.border_t_1().border_color(p.border_soft))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(div().text_xs().text_color(p.muted).child(*k))
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(p.text_soft)
                                .child((*v).to_string()),
                        )
                })),
        )
}

#[allow(clippy::too_many_arguments)]
fn color_picker_row(
    label: &'static str,
    aria_label: &'static str,
    picker_wrap_id: &'static str,
    picker_state: &Entity<ColorPickerState>,
    code_text: String,
    reset_btn_id: &'static str,
    reset_aria_label: &'static str,
    reset_disabled: bool,
    p: GitNestPalette,
    on_reset: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .max_w(px(520.))
        .flex()
        .flex_col()
        .gap_2()
        .child(div().text_xs().text_color(p.muted).child(label))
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
                        .min_w(px(108.))
                        .text_xs()
                        .text_color(p.text_soft)
                        .child(code_text),
                )
                .child(settings_action_button(
                    reset_btn_id,
                    "恢复默认",
                    reset_aria_label,
                    None,
                    false,
                    reset_disabled,
                    p,
                    on_reset,
                )),
        )
}

fn settings_info_cell(label: &'static str, val: String, p: GitNestPalette) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .p_3()
        .rounded(px(8.))
        .bg(p.surface_2)
        .border_1()
        .border_color(p.border_soft)
        .flex()
        .flex_col()
        .gap_1()
        .child(div().text_xs().text_color(p.muted).child(label))
        .child(
            div()
                .text_xs()
                .truncate()
                .text_color(p.text_soft)
                .child(val),
        )
}

fn read_local_git_auth_summary() -> (String, String, String, String, String) {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(std::path::PathBuf::from);
    let mut name = String::new();
    let mut email = String::new();
    let mut helper_count = 0usize;
    let mut ssh_cfg = "未检测".to_string();

    let mut scan_config = |path: &std::path::Path| {
        if let Ok(content) = std::fs::read_to_string(path) {
            let mut section = String::new();
            for raw in content.lines() {
                let line = raw.trim();
                if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                    continue;
                }
                if line.starts_with('[') && line.ends_with(']') {
                    section = line[1..line.len() - 1].trim().to_lowercase();
                    continue;
                }
                if let Some((k, v)) = line.split_once('=') {
                    let key = k.trim().to_lowercase();
                    let val = v.trim().trim_matches('"');
                    if section == "user" && key == "name" && !val.is_empty() && name.is_empty() {
                        name = val.to_string();
                    } else if section == "user"
                        && key == "email"
                        && !val.is_empty()
                        && email.is_empty()
                    {
                        email = val.to_string();
                    } else if section.starts_with("credential")
                        && key == "helper"
                        && !val.is_empty()
                    {
                        helper_count += 1;
                    }
                }
            }
        }
    };

    if let Some(h) = home {
        if h.join(".ssh").join("config").is_file() {
            ssh_cfg = "已检测".to_string();
        }
        scan_config(&h.join(".gitconfig"));
    }
    #[cfg(windows)]
    {
        for sys_cfg in [
            r"C:\Program Files\Git\etc\gitconfig",
            r"C:\Program Files\Git\mingw64\etc\gitconfig",
        ] {
            let p = std::path::Path::new(sys_cfg);
            if p.is_file() {
                scan_config(p);
                break;
            }
        }
    }

    let ssh_agent = if std::env::var_os("SSH_AUTH_SOCK")
        .is_some_and(|v| !v.to_string_lossy().trim().is_empty())
    {
        "已配置"
    } else {
        "由系统按需使用"
    }
    .to_string();
    (
        if name.is_empty() {
            "未配置".into()
        } else {
            name
        },
        if email.is_empty() {
            "未配置".into()
        } else {
            email
        },
        format!("{helper_count} 个"),
        ssh_agent,
        ssh_cfg,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn section_subnav_cards_and_scroll_highlight_match_legacy() {
        let general = section_cards(SettingsSection::General);
        assert_eq!(general.len(), 3);
        assert_eq!(general[0].id, "settings-general-behavior");
        assert_eq!(general[1].id, "settings-general-terminal");
        assert_eq!(general[2].id, "settings-general-preferences");

        let mut ys = HashMap::new();
        ys.insert("settings-general-behavior", 60.0);
        ys.insert("settings-general-terminal", 300.0);
        ys.insert("settings-general-preferences", 520.0);
        assert_eq!(
            compute_active_card_from_scroll(general, &ys, 60.0, 0.0, 260.0),
            "settings-general-behavior"
        );

        ys.insert("settings-general-behavior", -180.0);
        ys.insert("settings-general-terminal", 72.0);
        ys.insert("settings-general-preferences", 292.0);
        assert_eq!(
            compute_active_card_from_scroll(general, &ys, 60.0, -228.0, 260.0),
            "settings-general-terminal"
        );

        assert_eq!(
            compute_active_card_from_scroll(general, &ys, 60.0, -256.0, 260.0),
            "settings-general-preferences"
        );
    }
}
