use crate::app::GitNestApp;
use crate::icons::{icon_file_code, icon_files, icon_history, icon_warning};
use crate::menu_popover::{
    GnContextMenuExt as _, GnMenu as PopupMenu, GnMenuItem as PopupMenuItem,
};
use crate::theme::GitNestPalette;
use crate::ui_primitives::{
    AppToastTone, CONTROL_H_COMPACT, empty_state_block, flat_bordered_button, flat_icon_button,
    push_app_toast, selectable_text_line, style_rect_button,
};
use gitnest_core::{
    DiffDisplayPreference, MAX_DIFF_COMMIT_DETAIL_WIDTH, MIN_DIFF_COMMIT_DETAIL_WIDTH,
    MediaPreviewKind, RepositoryTarget,
};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    Icon, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    diff::{Diff, DiffChangeIndicator, DiffMode},
    resizable::{HandleEdge, resize_handle},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
struct CommitDrawerDrag {
    start_x: Pixels,
    start_width: f32,
}

impl Render for CommitDrawerDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl GitNestApp {
    pub fn open_commit_diff_drawer(
        &mut self,
        target: RepositoryTarget,
        commit_hash: String,
        file_path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_drawer_file = Some((commit_hash.clone(), file_path.clone()));
        self.commit_drawer_loading = true;
        self.commit_drawer_error = None;
        self.commit_drawer_media = None;
        self.commit_drawer_truncated_meta = None;
        self.diff_search_hits.clear();
        self.diff_search_active_ix = 0;
        let pref_mode = match self.runtime_snap.settings.diff.layout {
            DiffDisplayPreference::Split => DiffMode::Split,
            DiffDisplayPreference::Unified => DiffMode::Unified,
        };
        let ctx_lines = self.runtime_snap.settings.diff.context_lines;
        self.commit_drawer_diff_state.update(cx, |d, cx| {
            d.set_selected_lines(None, cx);
            d.set_mode(pref_mode, cx);
            d.set_context_lines(Some(ctx_lines), cx);
        });
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        let expect_hash = commit_hash.clone();
        let expect_file = file_path.clone();
        let unlock_key = format!("commit:{commit_hash}:{file_path}");
        let force_full = self.full_diff_unlocked_keys.contains(&unlock_key);
        self._commit_drawer_task = Some(cx.spawn_in(window, async move |this, cx| {
            let t_media = target.clone();
            let fp_media = file_path.clone();
            let (media_opt, patch_res) = cx
                .background_spawn(async move {
                    let (media, patch_out) = rt.block_on(async {
                        let media_fut = rt.inspect_media_preview(&t_media, &fp_media);
                        let patch_fut =
                            rt.load_commit_file_patch(&target, &commit_hash, &file_path, ctx_lines);
                        tokio::join!(media_fut, patch_fut)
                    });
                    let parsed_res = patch_out.map(|patch| {
                        let (parsed, trunc_meta) = if media.is_none() {
                            crate::diff_workbench::parse_guarded_diff_files(
                                &file_path, false, &patch, force_full,
                            )
                        } else {
                            (Vec::new(), None)
                        };
                        (patch, parsed, trunc_meta)
                    });
                    (media, parsed_res)
                })
                .await;
            let _ = this.update_in(cx, |app, _win, cx| {
                if app.commit_drawer_file.as_ref() != Some(&(expect_hash, expect_file.clone())) {
                    return;
                }
                app.commit_drawer_loading = false;
                app.commit_drawer_media = media_opt;
                match patch_res {
                    Ok((patch, parsed, trunc_meta)) => {
                        app.commit_drawer_truncated_meta = trunc_meta;
                        app.commit_drawer_last_patch = Some((expect_file, patch));
                        app.commit_drawer_diff_state
                            .update(cx, |d, cx| d.set_files(parsed, cx));
                        if app.diff_search_open {
                            app.recompute_diff_search_hits(cx);
                        }
                    }
                    Err(err) => {
                        app.commit_drawer_truncated_meta = None;
                        app.commit_drawer_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        }));
    }

    pub fn set_commit_drawer_width(
        &mut self,
        width_px: u32,
        persist: bool,
        cx: &mut Context<Self>,
    ) {
        let clamped = width_px.clamp(MIN_DIFF_COMMIT_DETAIL_WIDTH, MAX_DIFF_COMMIT_DETAIL_WIDTH);
        if self.runtime_snap.settings.diff.commit_detail_width == clamped && !persist {
            return;
        }
        let mut next = self.runtime_snap.settings.clone();
        next.diff.commit_detail_width = clamped;
        self.runtime_snap.settings.diff.commit_detail_width = clamped;
        if persist {
            let _ = self.runtime.update_settings(next, None);
            self.sync_from_runtime(cx);
        } else {
            cx.notify();
        }
    }

    pub fn render_commit_diff_drawer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let (commit_hash, file_path) = self.commit_drawer_file.clone().unwrap_or_default();
        let file_stats = self
            .selected_commit_detail
            .as_ref()
            .and_then(|d| d.files.iter().find(|f| f.path == file_path))
            .map(|f| (f.additions.unwrap_or(0), f.deletions.unwrap_or(0), f.binary));
        let is_binary = file_stats.is_some_and(|(_, _, b)| b);
        let is_media = self.commit_drawer_media.is_some();
        let width_px = self
            .runtime_snap
            .settings
            .diff
            .commit_detail_width
            .clamp(MIN_DIFF_COMMIT_DETAIL_WIDTH, MAX_DIFF_COMMIT_DETAIL_WIDTH)
            as f32;
        let cur_mode = self.commit_drawer_diff_state.read(cx).mode();
        let ctx_expanded = self
            .commit_drawer_diff_state
            .read(cx)
            .context_lines()
            .is_none();
        let target_opt = self.current_target();
        let fp_copy = file_path.clone();
        let fp_hist = file_path.clone();

        div()
            .id("commit-diff-drawer")
            .test_support()
            .relative()
            .w(px(width_px))
            .max_w(relative(0.65))
            .min_w(px(360.))
            .h_full()
            .flex_shrink_1()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(p.surface)
            .border_l_1()
            .border_color(p.border)
            .on_drag_move::<CommitDrawerDrag>(cx.listener(
                |this, ev: &DragMoveEvent<CommitDrawerDrag>, _, cx| {
                    let drag = ev.drag(cx);
                    let delta_x = f32::from(ev.event.position.x - drag.start_x);
                    let next_w = (drag.start_width - delta_x).round() as i32;
                    let clamped = next_w.clamp(
                        MIN_DIFF_COMMIT_DETAIL_WIDTH as i32,
                        MAX_DIFF_COMMIT_DETAIL_WIDTH as i32,
                    ) as u32;
                    this.set_commit_drawer_width(clamped, false, cx);
                },
            ))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let cur = this.runtime_snap.settings.diff.commit_detail_width;
                    this.set_commit_drawer_width(cur, true, cx);
                }),
            )
            .child(
                resize_handle::<CommitDrawerDrag, CommitDrawerDrag>(
                    "commit-drawer-resize-handle",
                    Axis::Horizontal,
                )
                .inside(HandleEdge::Leading)
                .on_drag(
                    CommitDrawerDrag {
                        start_x: px(0.),
                        start_width: width_px,
                    },
                    move |drag, pos, _, cx| {
                        cx.new(|_| CommitDrawerDrag {
                            start_x: pos.x,
                            start_width: drag.start_width,
                        })
                    },
                ),
            )
            .child(
                div()
                    .h(px(40.))
                    .px_3()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .bg(p.surface)
                    .border_b_1()
                    .border_color(p.border_soft)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .flex_1()
                            .overflow_hidden()
                            .child(
                                flat_icon_button("drawer-copy-path", CONTROL_H_COMPACT, false, cx)
                                    .icon(icon_file_code().small())
                                    .tooltip("复制完整文件路径")
                                    .on_click(move |_, window, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            fp_copy.clone(),
                                        ));
                                        push_app_toast(
                                            window,
                                            cx,
                                            "文件路径已复制",
                                            fp_copy.clone(),
                                            AppToastTone::Success,
                                        );
                                    }),
                            )
                            .child(
                                selectable_text_line(
                                    "drawer-active-file-path",
                                    file_path.clone(),
                                    p.text,
                                )
                                .text_xs()
                                .font_semibold(),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .flex_shrink_0()
                            .when_some(file_stats, |el, (add, del, bin)| {
                                if bin {
                                    el.child(div().text_xs().text_color(p.muted).child("二进制"))
                                } else {
                                    el.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .font_family("Cascadia Code")
                                            .text_xs()
                                            .child(
                                                div()
                                                    .font_semibold()
                                                    .text_color(p.green)
                                                    .child(format!("+{add}")),
                                            )
                                            .child(
                                                div().text_color(p.red).child(format!("-{del}")),
                                            ),
                                    )
                                }
                            })
                            .when(!is_binary && !is_media, |el| {
                                let split = cur_mode == DiffMode::Split;
                                let wrap = self.commit_drawer_wrap;
                                el.child(
                                    if split {
                                        style_rect_button(
                                            Button::new("drawer-mode-split").primary(),
                                            CONTROL_H_COMPACT,
                                            true,
                                            1200.0,
                                        )
                                    } else {
                                        flat_bordered_button(
                                            "drawer-mode-split",
                                            CONTROL_H_COMPACT,
                                            true,
                                            1200.0,
                                            cx,
                                        )
                                    }
                                    .label("并排")
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.commit_drawer_diff_state.update(cx, |d, cx| {
                                                d.set_mode(DiffMode::Split, cx)
                                            });
                                        },
                                    )),
                                )
                                .child(
                                    if !split {
                                        style_rect_button(
                                            Button::new("drawer-mode-unified").primary(),
                                            CONTROL_H_COMPACT,
                                            true,
                                            1200.0,
                                        )
                                    } else {
                                        flat_bordered_button(
                                            "drawer-mode-unified",
                                            CONTROL_H_COMPACT,
                                            true,
                                            1200.0,
                                            cx,
                                        )
                                    }
                                    .label("统一")
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.commit_drawer_diff_state.update(cx, |d, cx| {
                                                d.set_mode(DiffMode::Unified, cx)
                                            });
                                        },
                                    )),
                                )
                                .child(
                                    if wrap {
                                        style_rect_button(
                                            Button::new("drawer-toggle-wrap").primary(),
                                            CONTROL_H_COMPACT,
                                            true,
                                            1200.0,
                                        )
                                    } else {
                                        flat_bordered_button(
                                            "drawer-toggle-wrap",
                                            CONTROL_H_COMPACT,
                                            true,
                                            1200.0,
                                            cx,
                                        )
                                    }
                                    .label("自动换行")
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.commit_drawer_wrap = !this.commit_drawer_wrap;
                                            cx.notify();
                                        },
                                    )),
                                )
                            })
                            .when_some(target_opt.clone(), |el, t| {
                                el.child(
                                    flat_bordered_button(
                                        "drawer-file-history",
                                        CONTROL_H_COMPACT,
                                        true,
                                        1200.0,
                                        cx,
                                    )
                                    .icon(icon_history().xsmall())
                                    .label("文件历史")
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.open_file_history_dialog(
                                                t.clone(),
                                                fp_hist.clone(),
                                                window,
                                                cx,
                                            );
                                        },
                                    )),
                                )
                            })
                            .child(
                                flat_icon_button("drawer-close", CONTROL_H_COMPACT, false, cx)
                                    .icon(IconName::Close)
                                    .tooltip("关闭 Diff 查看面板 (Esc)")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.commit_drawer_file = None;
                                        this.diff_search_open = false;
                                        this.commit_drawer_diff_state
                                            .update(cx, |d, cx| d.set_selected_lines(None, cx));
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(self.render_commit_drawer_body(
                target_opt,
                commit_hash,
                file_path,
                is_binary,
                ctx_expanded,
                p,
                cx,
            ))
    }

    #[allow(clippy::too_many_arguments)]
    fn render_commit_drawer_body(
        &self,
        target_opt: Option<RepositoryTarget>,
        commit_hash: String,
        file_path: String,
        is_binary: bool,
        ctx_expanded: bool,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let entity_ctx = cx.entity().clone();
        let has_parsed_files = !self.commit_drawer_diff_state.read(cx).files().is_empty();

        let inner = if self.commit_drawer_loading {
            empty_state_block(
                Icon::new(IconName::LoaderCircle),
                "读取提交 Diff…",
                "正在读取该提交中的变更文件。",
                None,
                p,
            )
            .into_any_element()
        } else if let Some(ref err) = self.commit_drawer_error {
            let retry_btn = target_opt.map(|t| {
                let h = commit_hash.clone();
                let fp = file_path.clone();
                flat_bordered_button("drawer-retry", CONTROL_H_COMPACT, true, 1200.0, cx)
                    .label("重试")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_commit_diff_drawer(t.clone(), h.clone(), fp.clone(), window, cx);
                    }))
                    .into_any_element()
            });
            empty_state_block(
                icon_warning(),
                "提交 Diff 读取失败",
                err.clone(),
                retry_btn,
                p,
            )
            .into_any_element()
        } else if let Some(ref media) = self.commit_drawer_media {
            match media.kind {
                MediaPreviewKind::Oversized => empty_state_block(
                    icon_warning(),
                    "媒体文件超过 50 MB 预览上限",
                    "媒体文件超过 50 MB 预览上限，请通过外部应用打开查看。",
                    None,
                    p,
                )
                .into_any_element(),
                MediaPreviewKind::Unavailable | MediaPreviewKind::DecodeError => empty_state_block(
                    icon_warning(),
                    "媒体预览不可用",
                    media
                        .error_message
                        .clone()
                        .unwrap_or_else(|| "无法解码该媒体文件。".to_string()),
                    None,
                    p,
                )
                .into_any_element(),
                MediaPreviewKind::Image => {
                    if let Some(ref p_str) = media.temp_file_path {
                        div()
                            .id("drawer-media-preview")
                            .test_support()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .p_4()
                            .child(img(PathBuf::from(p_str)).max_w(px(520.)).max_h(px(420.)))
                            .into_any_element()
                    } else {
                        empty_state_block(
                            icon_files(),
                            "图片预览",
                            format!("{} ({} 字节)", media.mime_type, media.byte_size),
                            None,
                            p,
                        )
                        .into_any_element()
                    }
                }
                MediaPreviewKind::Video | MediaPreviewKind::Audio => empty_state_block(
                    icon_files(),
                    "音视频媒体文件",
                    format!("{} ({} 字节)", media.mime_type, media.byte_size),
                    None,
                    p,
                )
                .into_any_element(),
            }
        } else if is_binary {
            empty_state_block(
                icon_files(),
                "二进制文件",
                "二进制文件不在 Renderer 中加载内容。",
                None,
                p,
            )
            .into_any_element()
        } else if !has_parsed_files {
            empty_state_block(
                icon_files(),
                "没有文本内容差异",
                "该文件在本次提交中没有可显示的文本行差异。",
                None,
                p,
            )
            .into_any_element()
        } else {
            let menu_label = if ctx_expanded {
                "恢复精简"
            } else {
                "展开全部上下文"
            };
            let trunc_meta = self.commit_drawer_truncated_meta;
            let blame_ctx_opt =
                target_opt
                    .as_ref()
                    .map(|tgt| crate::diff_blame::BlameLiveContext {
                        target: tgt.clone(),
                        source: gitnest_core::DiffBlameSource::Revision {
                            commit_oid: commit_hash.clone(),
                        },
                        explicit_file_path: Some(file_path.clone()),
                        original_path: None,
                        has_staged_and_unstaged: false,
                        scope_key: format!("drawer:{}:{}:{}", tgt.key(), commit_hash, file_path),
                    });
            let t_unlock = target_opt;
            let h_unlock = commit_hash;
            let fp_unlock = file_path;
            div()
                .flex()
                .flex_col()
                .size_full()
                .when_some(trunc_meta, |el, (tot_lines, tot_bytes)| {
                    let kb = (tot_bytes + 1023) / 1024;
                    el.child(
                        div()
                            .px_3()
                            .py_1p5()
                            .bg(p.yellow_soft)
                            .border_b_1()
                            .border_color(p.yellow.opacity(0.35))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .text_xs()
                            .text_color(p.yellow)
                            .child(format!(
                                "提交 Diff 较大（共 {tot_lines} 行 · {kb} KB），已按安全上限截断展示。"
                            ))
                            .when_some(t_unlock, |b_el, tgt| {
                                b_el.child(
                                    flat_bordered_button(
                                        "btn-drawer-unlock-full-diff",
                                        CONTROL_H_COMPACT,
                                        true,
                                        1200.0,
                                        cx,
                                    )
                                    .label("加载完整 Diff")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let key = format!("commit:{h_unlock}:{fp_unlock}");
                                        this.full_diff_unlocked_keys.insert(key);
                                        this.open_commit_diff_drawer(
                                            tgt.clone(),
                                            h_unlock.clone(),
                                            fp_unlock.clone(),
                                            window,
                                            cx,
                                        );
                                    })),
                                )
                            }),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .size_full()
                        .overflow_hidden()
                        .context_menu(move |menu: PopupMenu, _, _| {
                            let ent = entity_ctx.clone();
                            menu.min_w(px(222.)).max_w(px(222.)).item(
                                PopupMenuItem::new(menu_label)
                                    .icon(icon_files().small())
                                    .on_click(move |_, _, cx| {
                                        ent.update(cx, |app, cx| {
                                            let def_ctx =
                                                app.runtime_snap.settings.diff.context_lines;
                                            app.commit_drawer_diff_state.update(cx, |d, cx| {
                                                let next = if d.context_lines().is_some() {
                                                    None
                                                } else {
                                                    Some(def_ctx)
                                                };
                                                d.set_context_lines(next, cx);
                                            });
                                        });
                                    }),
                            )
                        })
                        .child({
                            let diff_widget = Diff::new(&self.commit_drawer_diff_state)
                                .size_full()
                                .line_number(true)
                                .syntax_highlight(true)
                                .header_visible(false)
                                .soft_wrap(self.commit_drawer_wrap)
                                .change_indicator(DiffChangeIndicator::Signs);
                            if let Some(b_ctx) = blame_ctx_opt {
                                let patch_opt = self
                                    .commit_drawer_last_patch
                                    .as_ref()
                                    .map(|(_, r)| r.as_str());
                                crate::diff_blame::render_diff_with_inline_blame(
                                    "commit-drawer-diff-blame-wrap",
                                    diff_widget,
                                    &self.commit_drawer_diff_state,
                                    &self.diff_blame.commit_drawer,
                                    b_ctx,
                                    patch_opt,
                                    self.commit_drawer_wrap,
                                    cx,
                                )
                            } else {
                                diff_widget.into_any_element()
                            }
                        }),
                )
                .into_any_element()
        };

        div()
            .relative()
            .flex_1()
            .size_full()
            .overflow_hidden()
            .bg(p.canvas)
            .child(inner)
            .when(
                self.diff_search_open && self.commit_drawer_media.is_none(),
                |el| el.child(self.render_floating_diff_search_popover(cx)),
            )
    }
}
