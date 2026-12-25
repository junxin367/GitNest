use crate::app::{GitNestApp, SelectedChangeEntry};
use crate::diff_workbench::{change_sec, count_patch_line_stats};
use crate::icons::icon_file_code;
use crate::theme::GitNestPalette;
use crate::ui_primitives::{
    CONTROL_H_COMPACT, RADIUS_MD, configure_info_dialog, empty_state_block, flat_bordered_button,
    flat_icon_button, style_rect_button, viewport_width_px,
};
use gitnest_core::{DiffDisplayPreference, RepositoryTarget};
use gpui_kit::component::{
    Disableable as _, Icon, IconName, Sizable as _, StyledExt as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    diff::{Diff, DiffChangeIndicator, DiffFile, DiffMode},
    input::Input,
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

impl GitNestApp {
    /// 1:1 还原原版 `DiffSearchPopover.tsx`：`Ctrl+F` 浮动非破坏式搜索条
    pub fn render_floating_diff_search_popover(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let total = self.diff_search_hits.len();
        let counter = if total == 0 {
            "0 / 0".to_string()
        } else {
            format!("{} / {total}", (self.diff_search_active_ix + 1).min(total))
        };

        div()
            .id("diff-floating-search-popover")
            .absolute()
            .top(px(10.))
            .right(px(16.))
            .px_2()
            .py_1p5()
            .rounded(px(10.))
            .bg(p.surface_2)
            .border_1()
            .border_color(p.border)
            .flex()
            .items_center()
            .gap_1()
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let k = ev.keystroke.key.as_str();
                if k.eq_ignore_ascii_case("enter") {
                    let step = if ev.keystroke.modifiers.shift { -1 } else { 1 };
                    this.move_diff_search_hit(step, cx);
                } else if k.eq_ignore_ascii_case("escape") {
                    this.close_diff_search(window, cx);
                }
            }))
            .child(
                div().w(px(192.)).child(
                    Input::new(&self.changes_diff_filter_input)
                        .h(px(CONTROL_H_COMPACT))
                        .cleanable(true)
                        .prefix(IconName::Search),
                ),
            )
            .child(
                div()
                    .min_w(px(46.))
                    .px_1()
                    .text_center()
                    .font_family("Cascadia Code")
                    .text_xs()
                    .text_color(if total > 0 { p.text_soft } else { p.muted })
                    .child(counter),
            )
            .child(
                flat_icon_button("diff-search-prev", CONTROL_H_COMPACT, false, cx)
                    .icon(Icon::new(IconName::ArrowUp).small())
                    .disabled(total == 0)
                    .tooltip("上一处匹配 (Shift+Enter / Shift+F3)")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.move_diff_search_hit(-1, cx);
                    })),
            )
            .child(
                flat_icon_button("diff-search-next", CONTROL_H_COMPACT, false, cx)
                    .icon(Icon::new(IconName::ArrowDown).small())
                    .disabled(total == 0)
                    .tooltip("下一处匹配 (Enter / F3)")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.move_diff_search_hit(1, cx);
                    })),
            )
            .child(
                flat_icon_button("diff-search-close", CONTROL_H_COMPACT, false, cx)
                    .icon(Icon::new(IconName::Close).small())
                    .tooltip("关闭搜索 (Esc)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_diff_search(window, cx);
                    })),
            )
    }

    /// 1:1 还原原版 `DiffViewerApp.tsx` (`standaloneDiffWorkspaceConfiguration`)：
    /// 独立全功能 Diff 查看器，提供 `并排`（双栏）/ `统一`（单栏）、`自动换行` 与差异块跳转工具栏
    pub fn open_standalone_diff_viewer(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = match self.runtime_snap.settings.diff.layout {
            DiffDisplayPreference::Split => DiffMode::Split,
            DiffDisplayPreference::Unified => DiffMode::Unified,
        };
        let patch_opt = self.last_diff_patch.clone();
        self.standalone_diff_state.update(cx, |d, cx| {
            d.set_mode(mode, cx);
            if let Some((is_conflict, path, payload)) = &patch_opt {
                let files = if *is_conflict {
                    DiffFile::parse_conflicts(path.clone(), payload)
                        .map(|f| vec![f])
                        .unwrap_or_default()
                } else {
                    DiffFile::parse(payload).unwrap_or_default()
                };
                d.set_files(files, cx);
            }
        });

        let entity = cx.entity().clone();
        let dlg_w = (viewport_width_px(window) - 64.0).clamp(720.0, 1340.0);
        window.open_dialog(cx, move |dialog, _win, cx| {
            let p = GitNestPalette::from_cx(cx);
            let app = entity.read(cx);
            let is_split = app.runtime_snap.settings.diff.layout == DiffDisplayPreference::Split;
            let wrap = app.runtime_snap.settings.diff.wrap;
            let active_path = app
                .selected_change
                .as_ref()
                .map_or("未选择文件".to_string(), |s| s.path.clone());
            let (adds, dels) = app
                .last_diff_patch
                .as_ref()
                .filter(|(is_c, _, _)| !*is_c)
                .map(|(_, _, raw)| count_patch_line_stats(raw))
                .unwrap_or((0, 0));
            let snap = app.runtime_snap.snapshots.get(&target.key());
            let branch = snap
                .and_then(|s| s.branch.clone())
                .unwrap_or_else(|| "HEAD".into());
            let changes = snap.map(|s| s.changes.clone()).unwrap_or_default();
            let repo_name = app
                .runtime_snap
                .workspace
                .find_repository(&target.repository_id)
                .map_or("GitNest Diff".to_string(), |r| r.name.clone());
            let standalone_ds = app.standalone_diff_state.clone();
            let search_open = app.diff_search_open;
            let (e_sp, e_un, e_wr, e_pv, e_nx, e_sr) = (
                entity.clone(),
                entity.clone(),
                entity.clone(),
                standalone_ds.clone(),
                standalone_ds.clone(),
                entity.clone(),
            );
            let t_list = target.clone();
            let e_list = entity.clone();

            configure_info_dialog(dialog, dlg_w, true)
                .title(format!("{repo_name} · 独立 Diff 查看器"))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .h(px(560.))
                        .rounded(px(RADIUS_MD))
                        .overflow_hidden()
                        .border_1()
                        .border_color(p.border_soft)
                        .bg(p.surface)
                        .child(
                            div()
                                .h(px(42.))
                                .px_3()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .border_b_1()
                                .border_color(p.border_soft)
                                .bg(p.surface)
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .child(icon_file_code().small())
                                        .child(div().text_xs().font_semibold().truncate().text_color(p.text).child(active_path.clone()))
                                        .when(adds > 0 || dels > 0, |el| {
                                            el.child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .font_family("Cascadia Code")
                                                    .text_xs()
                                                    .child(div().text_color(p.green).child(format!("+{adds}")))
                                                    .child(div().text_color(p.red).child(format!("-{dels}"))),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            if is_split {
                                                style_rect_button(Button::new("sd-mode-split").primary(), CONTROL_H_COMPACT, true, 1200.0)
                                            } else {
                                                flat_bordered_button("sd-mode-split", CONTROL_H_COMPACT, true, 1200.0, cx)
                                            }
                                            .label("并排")
                                            .on_click(move |_, _, cx| {
                                                e_sp.update(cx, |a, cx| {
                                                    a.set_diff_layout_preference(DiffDisplayPreference::Split, cx);
                                                });
                                            }),
                                        )
                                        .child(
                                            if !is_split {
                                                style_rect_button(Button::new("sd-mode-unified").primary(), CONTROL_H_COMPACT, true, 1200.0)
                                            } else {
                                                flat_bordered_button("sd-mode-unified", CONTROL_H_COMPACT, true, 1200.0, cx)
                                            }
                                            .label("统一")
                                            .on_click(move |_, _, cx| {
                                                e_un.update(cx, |a, cx| {
                                                    a.set_diff_layout_preference(DiffDisplayPreference::Unified, cx);
                                                });
                                            }),
                                        )
                                        .child(
                                            if wrap {
                                                style_rect_button(Button::new("sd-wrap").primary(), CONTROL_H_COMPACT, true, 1200.0)
                                            } else {
                                                flat_bordered_button("sd-wrap", CONTROL_H_COMPACT, true, 1200.0, cx)
                                            }
                                            .label("自动换行")
                                            .on_click(move |_, _, cx| {
                                                e_wr.update(cx, |a, cx| a.toggle_diff_soft_wrap(cx));
                                            }),
                                        )
                                        .child(
                                            flat_icon_button("sd-prev-hunk", CONTROL_H_COMPACT, false, cx)
                                                .icon(Icon::new(IconName::ArrowUp).small())
                                                .tooltip("上一处变更块")
                                                .on_click(move |_, _, cx| {
                                                    e_pv.update(cx, |d, cx| d.previous_change(cx));
                                                }),
                                        )
                                        .child(
                                            flat_icon_button("sd-next-hunk", CONTROL_H_COMPACT, false, cx)
                                                .icon(Icon::new(IconName::ArrowDown).small())
                                                .tooltip("下一处变更块")
                                                .on_click(move |_, _, cx| {
                                                    e_nx.update(cx, |d, cx| d.next_change(cx));
                                                }),
                                        )
                                        .child(
                                            flat_icon_button("sd-search", CONTROL_H_COMPACT, search_open, cx)
                                                .icon(Icon::new(IconName::Search).small())
                                                .tooltip("搜索当前 Diff (Ctrl+F)")
                                                .on_click(move |_, window, cx| {
                                                    e_sr.update(cx, |a, cx| {
                                                        if a.diff_search_open {
                                                            a.close_diff_search(window, cx);
                                                        } else {
                                                            a.open_diff_search(window, cx);
                                                        }
                                                    });
                                                }),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .id("sd-file-list")
                                        .w(px(220.))
                                        .h_full()
                                        .p_1p5()
                                        .gap_0p5()
                                        .flex()
                                        .flex_col()
                                        .overflow_y_scrollbar()
                                        .border_r_1()
                                        .border_color(p.border_soft)
                                        .bg(p.surface)
                                        .children(changes.iter().enumerate().map(|(ix, c)| {
                                            let sec = change_sec(c);
                                            let sel = c.path == active_path;
                                            let path = c.path.clone();
                                            let tc = t_list.clone();
                                            let ec = e_list.clone();
                                            div()
                                                .id(("sd-file", ix))
                                                .h(px(28.))
                                                .px_2()
                                                .rounded(px(6.))
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .bg(if sel { p.accent_soft } else { transparent_black() })
                                                .when(!sel, |el| el.hover(|s| s.bg(p.surface_hover)))
                                                .on_click(move |_, window, cx| {
                                                    ec.update(cx, |a, cx| {
                                                        a.select_change_file(
                                                            tc.clone(),
                                                            SelectedChangeEntry { path: path.clone(), section: sec },
                                                            window,
                                                            cx,
                                                        );
                                                    });
                                                })
                                                .child(div().text_xs().truncate().text_color(if sel { p.text } else { p.text_soft }).child(c.path.clone()))
                                        })),
                                )
                                .child(
                                    div()
                                        .relative()
                                        .flex_1()
                                        .h_full()
                                        .overflow_hidden()
                                        .bg(p.canvas)
                                        .child(if changes.is_empty() {
                                            empty_state_block(icon_file_code(), "工作区干净", "暂无变更文件。", None, p).into_any_element()
                                        } else {
                                            Diff::new(&standalone_ds)
                                                .size_full()
                                                .line_number(true)
                                                .syntax_highlight(true)
                                                .header_visible(false)
                                                .soft_wrap(wrap)
                                                .change_indicator(DiffChangeIndicator::Signs)
                                                .into_any_element()
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .h(px(26.))
                                .px_3()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_between()
                                .border_t_1()
                                .border_color(p.border_soft)
                                .bg(p.surface)
                                .text_xs()
                                .text_color(p.muted)
                                .child(format!("{repo_name} · 分支 {branch}"))
                                .child(format!(
                                    "{} · {} 个变更文件",
                                    if is_split { "并排双栏" } else { "统一单栏" },
                                    changes.len()
                                )),
                        ),
                )
        });
    }
}
