use crate::app::GitNestApp;
use crate::icons::{icon_file_code, icon_history};
use crate::theme::GitNestPalette;
use crate::ui_primitives::{CONTROL_H_COMPACT, flat_bordered_button, flat_icon_button};
use gitnest_core::{
    MAX_DIFF_COMMIT_DETAIL_WIDTH, MIN_DIFF_COMMIT_DETAIL_WIDTH, RepositoryTarget,
};
use gpui_kit::component::{
    Icon, IconName, Sizable as _, StyledExt as _,
    diff::{Diff, DiffChangeIndicator, DiffFile},
    resizable::{HandleEdge, resize_handle},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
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
        self.diff_search_open = false;
        self.diff_search_hits.clear();
        self.diff_search_active_ix = 0;
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        let ctx_lines = self.runtime_snap.settings.diff.context_lines;
        let expect_hash = commit_hash.clone();
        let expect_file = file_path.clone();
        self._commit_drawer_task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        rt.load_commit_file_patch(&target, &commit_hash, &file_path, ctx_lines)
                            .await
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, _win, cx| {
                if app.commit_drawer_file.as_ref() != Some(&(expect_hash, expect_file.clone())) {
                    return;
                }
                if let Ok(patch) = res {
                    let parsed = DiffFile::parse(&patch).unwrap_or_default();
                    app.commit_drawer_last_patch = Some((expect_file, patch));
                    app.commit_drawer_diff_state
                        .update(cx, |d, cx| d.set_files(parsed, cx));
                }
                cx.notify();
            });
        }));
    }

    pub fn set_commit_drawer_width(&mut self, width_px: u32, persist: bool, cx: &mut Context<Self>) {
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

    pub fn adjust_commit_drawer_width(&mut self, delta: i32, cx: &mut Context<Self>) {
        let updated = (self.runtime_snap.settings.diff.commit_detail_width as i32 + delta)
            .clamp(
                MIN_DIFF_COMMIT_DETAIL_WIDTH as i32,
                MAX_DIFF_COMMIT_DETAIL_WIDTH as i32,
            ) as u32;
        self.set_commit_drawer_width(updated, true, cx);
    }

    pub fn render_commit_diff_drawer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let (_hash, file_path) = self.commit_drawer_file.clone().unwrap_or_default();
        let file_stats = self
            .selected_commit_detail
            .as_ref()
            .and_then(|d| d.files.iter().find(|f| f.path == file_path))
            .map(|f| (f.additions.unwrap_or(0), f.deletions.unwrap_or(0), f.binary));
        let width_px = (self.runtime_snap.settings.diff.commit_detail_width)
            .clamp(MIN_DIFF_COMMIT_DETAIL_WIDTH, MAX_DIFF_COMMIT_DETAIL_WIDTH) as f32;
        let ctx_expanded = self.commit_drawer_diff_state.read(cx).context_lines().is_none();
        let target_opt = self.current_target();
        let fp_copy = file_path.clone();
        let fp_hist = file_path.clone();

        div()
            .id("commit-diff-drawer")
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
                // 顶栏 `.commit-diff-drawer-head` + `.diff-viewer-file-header` 合一，杜绝双层重复文件头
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
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            fp_copy.clone(),
                                        ));
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .truncate()
                                    .text_color(p.text)
                                    .child(file_path),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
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
                                            .child(div().text_color(p.red).child(format!("-{del}"))),
                                    )
                                }
                            })
                            .when_some(target_opt, |el, t| {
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
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_file_history_dialog(
                                            t.clone(),
                                            fp_hist.clone(),
                                            window,
                                            cx,
                                        );
                                    })),
                                )
                            })
                            .child(
                                flat_icon_button(
                                    "drawer-search-toggle",
                                    CONTROL_H_COMPACT,
                                    self.diff_search_open,
                                    cx,
                                )
                                .icon(Icon::new(IconName::Search).small())
                                .tooltip("在提交 Diff 中搜索 (Ctrl+F)")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if this.diff_search_open {
                                        this.close_diff_search(window, cx);
                                    } else {
                                        this.open_diff_search(window, cx);
                                    }
                                })),
                            )
                            .child(
                                flat_bordered_button(
                                    "drawer-ctx-toggle",
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                    cx,
                                )
                                .label(if ctx_expanded { "恢复精简" } else { "展开全部" })
                                .tooltip(if ctx_expanded {
                                    "恢复默认 3 行上下文"
                                } else {
                                    "展开当前已加载的全部上下文"
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.commit_drawer_diff_state.update(cx, |d, cx| {
                                        let next = if d.context_lines().is_some() {
                                            None
                                        } else {
                                            Some(3)
                                        };
                                        d.set_context_lines(next, cx);
                                    });
                                })),
                            )
                            .child(
                                flat_icon_button("drawer-close", CONTROL_H_COMPACT, false, cx)
                                    .icon(IconName::Close)
                                    .tooltip("关闭 Diff 查看面板 (Esc)")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.commit_drawer_file = None;
                                        this.diff_search_open = false;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .size_full()
                    .overflow_hidden()
                    .bg(p.canvas)
                    .child(
                        Diff::new(&self.commit_drawer_diff_state)
                            .size_full()
                            .line_number(true)
                            .syntax_highlight(true)
                            .header_visible(false)
                            .soft_wrap(false)
                            .change_indicator(DiffChangeIndicator::Signs),
                    )
                    .when(self.diff_search_open, |el| {
                        el.child(self.render_floating_diff_search_popover(cx))
                    }),
            )
    }
}
