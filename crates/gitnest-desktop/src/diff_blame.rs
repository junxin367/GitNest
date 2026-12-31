use crate::theme::GitNestPalette;
use crate::ui_primitives::{AppToastTone, push_app_toast};
use gitnest_core::{
    DiffBlameSource, DiffBlameTargetSide, FileDiffBlameMap, LineBlameInfo, LineBlameRequest,
    RepositoryTarget, StagingSection,
};
use gitnest_runtime::WorkspaceRuntime;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    ActiveTheme as _,
    diff::{
        Diff, DiffDecoration, DiffEvent, DiffFile, DiffFileStatus, DiffGutterMarker,
        DiffLinePosition, DiffLineRange, DiffMode, DiffSide, DiffState,
    },
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

const BLAME_SENTINEL_ID: &str = "gitnest-blame-sentinel";
const BLAME_ACTIVE_ID: &str = "gitnest-blame-active";

#[derive(Clone, Debug)]
pub struct BlameLiveContext {
    pub target: RepositoryTarget,
    pub source: DiffBlameSource,
    pub explicit_file_path: Option<String>,
    pub original_path: Option<String>,
    pub has_staged_and_unstaged: bool,
    pub scope_key: String,
}

pub fn blame_source_for_section(section: StagingSection) -> DiffBlameSource {
    match section {
        StagingSection::Unstaged => DiffBlameSource::WorkingUnstaged,
        StagingSection::Staged => DiffBlameSource::WorkingStaged,
        StagingSection::Untracked => DiffBlameSource::WorkingUntracked,
        StagingSection::Conflicted => DiffBlameSource::WorkingConflicted,
    }
}

pub fn expand_diff_tabs(content: &str) -> String {
    if !content.contains('\t') {
        return content.to_string();
    }
    let mut out = String::with_capacity(content.len() + 8);
    let mut col = 0usize;
    for ch in content.chars() {
        if ch == '\t' {
            let spaces = 4 - (col % 4);
            for _ in 0..spaces {
                out.push(' ');
            }
            col += spaces;
        } else {
            out.push(ch);
            col += 1;
        }
    }
    out
}

pub fn max_line_digits(files: &[DiffFile]) -> usize {
    let mut widest = 1usize;
    for f in files {
        let mut file_max_mod = 0usize;
        for (p, _) in f.source_lines() {
            widest = widest.max(p.line());
            if p.side() == DiffSide::Modified {
                file_max_mod = file_max_mod.max(p.line());
            }
        }
        if file_max_mod > 0 && f.status() != DiffFileStatus::Added {
            let orig_end = (file_max_mod as isize + f.deletions() as isize - f.additions() as isize)
                .max(1) as usize;
            widest = widest.max(orig_end);
        }
    }
    widest.max(1).ilog10() as usize + 1
}

fn find_line_text_for_position(
    files: &[DiffFile],
    pos: &DiffLinePosition,
    hovered_text: Option<&(DiffLinePosition, SharedString)>,
    raw_patch: Option<&str>,
) -> (Option<DiffFileStatus>, SharedString) {
    let file = files.iter().find(|f| f.path() == pos.path());
    if let Some((hp, txt)) = hovered_text
        && hp == pos
    {
        return (file.map(|f| f.status()), txt.clone());
    }
    if let Some(f) = file {
        for (p, txt) in f.source_lines() {
            if p.side() == pos.side() && p.line() == pos.line() {
                return (Some(f.status()), txt.clone());
            }
        }
        if pos.side() == DiffSide::Original {
            let mapped_mod = if f.additions() == 0 && f.deletions() == 0 {
                Some(pos.line())
            } else {
                raw_patch.and_then(|patch| {
                    gitnest_core::extract_patch_blame_plan(patch)
                        .unchanged_orig_to_mod
                        .into_iter()
                        .find_map(|(o, m)| (o as usize == pos.line()).then_some(m as usize))
                })
            };
            if let Some(mod_ln) = mapped_mod {
                for (p, txt) in f.source_lines() {
                    if p.side() == DiffSide::Modified && p.line() == mod_ln {
                        return (Some(f.status()), txt.clone());
                    }
                }
            }
        }
        return (Some(f.status()), SharedString::default());
    }
    (None, SharedString::default())
}

pub struct DiffBlameController {
    runtime: Arc<WorkspaceRuntime>,
    diff_state: Entity<DiffState>,
    pub(crate) live_context: Rc<RefCell<Option<BlameLiveContext>>>,
    queued_preload_scope: Rc<RefCell<Option<String>>>,
    preloaded_cache: Arc<std::sync::Mutex<Option<(String, FileDiffBlameMap)>>>,
    active_scope_key: Option<String>,
    active_line: Option<DiffLinePosition>,
    loading: bool,
    resolved: Option<LineBlameInfo>,
    error: Option<String>,
    request_seq: u64,
    pub(crate) hovered_line: Rc<RefCell<Option<(DiffLinePosition, Point<Pixels>)>>>,
    pub(crate) hovered_text: Rc<RefCell<Option<(DiffLinePosition, SharedString)>>>,
    pub(crate) mouse_down_pt: Rc<RefCell<Option<Point<Pixels>>>>,
    pub(crate) viewport_metrics: Rc<RefCell<(Option<f32>, f32, f32)>>,
    _task: Option<Task<()>>,
    _sub: Subscription,
}

impl DiffBlameController {
    pub fn new(
        runtime: Arc<WorkspaceRuntime>,
        diff_state: &Entity<DiffState>,
        cx: &mut Context<Self>,
    ) -> Self {
        let sub = cx.subscribe(diff_state, |this, _, ev: &DiffEvent, cx| {
            if let DiffEvent::SelectionChanged(Some(range)) = ev
                && range.side() == range.end_side()
                && range.start() == range.end()
            {
                let pos = DiffLinePosition::new(range.path().clone(), range.side(), range.start());
                this.select_line(pos, cx);
            }
        });
        Self {
            runtime,
            diff_state: diff_state.clone(),
            live_context: Rc::new(RefCell::new(None)),
            queued_preload_scope: Rc::new(RefCell::new(None)),
            preloaded_cache: Arc::new(std::sync::Mutex::new(None)),
            active_scope_key: None,
            active_line: None,
            loading: false,
            resolved: None,
            error: None,
            request_seq: 0,
            hovered_line: Rc::new(RefCell::new(None)),
            hovered_text: Rc::new(RefCell::new(None)),
            mouse_down_pt: Rc::new(RefCell::new(None)),
            viewport_metrics: Rc::new(RefCell::new((None, 0.0, 0.0))),
            _task: None,
            _sub: sub,
        }
    }

    pub fn active_for_scope(
        &self,
        scope_key: &str,
    ) -> Option<(
        DiffLinePosition,
        bool,
        Option<LineBlameInfo>,
        Option<String>,
    )> {
        if self.active_scope_key.as_deref() != Some(scope_key) {
            return None;
        }
        let pos = self.active_line.clone()?;
        Some((pos, self.loading, self.resolved.clone(), self.error.clone()))
    }

    pub fn ensure_preloaded(&self, ctx: &BlameLiveContext, raw_patch: Option<&str>) {
        self.runtime.warm_target_changes_blame_bg(&ctx.target);
        let Some(patch) = raw_patch.filter(|s| !s.is_empty()) else {
            return;
        };
        let Some(ref fp) = ctx.explicit_file_path else {
            return;
        };
        let dedup_key = format!("{}:{}", ctx.scope_key, patch.len());
        if self.queued_preload_scope.borrow().as_deref() == Some(dedup_key.as_str()) {
            return;
        }
        *self.queued_preload_scope.borrow_mut() = Some(dedup_key);
        let _ = &self.preloaded_cache;
        self.runtime.warm_patch_blame_streaming(
            &ctx.target,
            ctx.source.clone(),
            fp,
            ctx.original_path.clone(),
            ctx.has_staged_and_unstaged,
            patch,
        );
    }

    pub fn select_line(&mut self, pos: DiffLinePosition, cx: &mut Context<Self>) {
        let Some(ctx) = self.live_context.borrow().clone() else {
            return;
        };
        if self.active_scope_key.as_deref() == Some(ctx.scope_key.as_str())
            && self.active_line.as_ref() == Some(&pos)
            && self.resolved.is_some()
        {
            return;
        }
        let file_orig = self
            .diff_state
            .read(cx)
            .files()
            .iter()
            .find(|f| f.path() == pos.path())
            .and_then(|f| f.original_path().map(|s| s.to_string()));
        let file_path = ctx
            .explicit_file_path
            .clone()
            .unwrap_or_else(|| pos.path().to_string());
        let original_path = ctx.original_path.clone().or(file_orig);
        let side = match pos.side() {
            DiffSide::Original => DiffBlameTargetSide::Original,
            DiffSide::Modified => DiffBlameTargetSide::Modified,
        };
        let req = LineBlameRequest {
            source: ctx.source.clone(),
            side,
            file_path,
            original_path,
            line_number: pos.line() as u32,
        };

        if let Some(hit) = self.runtime.peek_diff_line_blame(&ctx.target, &req) {
            self.request_seq = self.request_seq.wrapping_add(1);
            self.active_scope_key = Some(ctx.scope_key);
            self.active_line = Some(pos);
            self.loading = false;
            self.resolved = Some(hit);
            self.error = None;
            cx.notify();
            return;
        }

        self.request_seq = self.request_seq.wrapping_add(1);
        let seq = self.request_seq;
        self.active_scope_key = Some(ctx.scope_key.clone());
        self.active_line = Some(pos);
        self.loading = true;
        self.resolved = None;
        self.error = None;
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        let target = ctx.target;
        self._task = Some(cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let mut rx = rt.subscribe_blame_updates();
                        let stream_wait = async {
                            loop {
                                if let Some(hit) = rt.peek_diff_line_blame(&target, &req) {
                                    return Ok(hit);
                                }
                                if rx.changed().await.is_err() {
                                    return std::future::pending().await;
                                }
                            }
                        };
                        tokio::select! {
                            r = stream_wait => r,
                            r = rt.load_diff_line_blame(&target, &req) => r,
                        }
                    })
                })
                .await;
            let _ = this.update(cx, |ctrl, cx| {
                if ctrl.request_seq != seq {
                    return;
                }
                ctrl.loading = false;
                match outcome {
                    Ok(info) => ctrl.resolved = Some(info),
                    Err(err) => ctrl.error = Some(err.to_string()),
                }
                cx.notify();
            });
        }));
    }
}

fn compute_inline_blame_left_px(raw_line_text: &str, window: &mut Window, cx: &App) -> (f32, f32) {
    let rem = f32::from(window.rem_size());
    let font_size_px = px(rem * (f32::from(cx.theme().mono_font_size) / 16.0));
    let fs = f32::from(font_size_px);
    let row_h = fs * 1.6;
    // `#diff-inline-blame-label` 为 `#marker-lane` 内直属绝对定位子节点，Taffy 坐标原点即 `#marker-lane` 左边缘；
    // 代码起始位置相对 `#marker-lane` 仅跨过 `#marker-lane` 自身宽度 (`row_h`) 与 `+/-` 标记列 (`1.0 * rem`)。
    let source_offset_x = row_h + rem;
    let expanded = expand_diff_tabs(raw_line_text);
    let trimmed_end = expanded.trim_end_matches([' ', '\t', '\r', '\n']);
    let text_w = if trimmed_end.is_empty() {
        0.0
    } else {
        let font = Font {
            family: cx.theme().mono_font_family.clone(),
            features: FontFeatures::default(),
            fallbacks: None,
            weight: FontWeight::NORMAL,
            style: FontStyle::Normal,
        };
        let run = TextRun {
            len: trimmed_end.len(),
            font,
            color: cx.theme().foreground,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        f32::from(
            window
                .text_system()
                .shape_line(
                    SharedString::from(trimmed_end.to_string()),
                    font_size_px,
                    &[run],
                    None,
                )
                .width,
        )
    };
    // 保留约 2~3 个汉字 / 3 个等宽字符的紧凑间距（22px）；空行保留 12px 起始间距
    let gap = if trimmed_end.is_empty() { 12.0 } else { 22.0 };
    (source_offset_x + text_w + gap, row_h)
}

pub fn render_diff_with_inline_blame(
    wrapper_id: impl Into<ElementId>,
    diff: Diff,
    diff_state: &Entity<DiffState>,
    blame_ctrl: &Entity<DiffBlameController>,
    live_ctx: BlameLiveContext,
    raw_patch: Option<&str>,
    soft_wrap: bool,
    cx: &App,
) -> AnyElement {
    let p = GitNestPalette::from_cx(cx);
    let (hovered_line, hovered_text, mouse_down_pt, viewport_metrics, active_snap) = {
        let ctrl = blame_ctrl.read(cx);
        ctrl.ensure_preloaded(&live_ctx, raw_patch);
        *ctrl.live_context.borrow_mut() = Some(live_ctx.clone());
        (
            ctrl.hovered_line.clone(),
            ctrl.hovered_text.clone(),
            ctrl.mouse_down_pt.clone(),
            ctrl.viewport_metrics.clone(),
            ctrl.active_for_scope(&live_ctx.scope_key),
        )
    };
    let (mode, digits, active_meta) = {
        let ds = diff_state.read(cx);
        let files = ds.files();
        let digits = max_line_digits(files);
        let meta = active_snap.as_ref().map(|(pos, _, _, _)| {
            find_line_text_for_position(files, pos, hovered_text.borrow().as_ref(), raw_patch)
        });
        (ds.mode(), digits, meta)
    };

    let sentinel = DiffGutterMarker::new(
        BLAME_SENTINEL_ID,
        DiffLinePosition::new("__gitnest_sentinel__", DiffSide::Modified, usize::MAX),
    );
    let (decorations, markers) = if let Some((ref pos, _, _, _)) = active_snap {
        let is_dark = cx.theme().mode.is_dark();
        let row_bg = p
            .interactive_mix
            .opacity(if is_dark { 0.075 } else { 0.055 });
        let dec = DiffDecoration::new(DiffLineRange::new(
            pos.path().clone(),
            pos.side(),
            pos.line(),
            pos.line(),
        ))
        .with_background(row_bg);
        (
            vec![dec],
            vec![
                DiffGutterMarker::new(BLAME_ACTIVE_ID, pos.clone()),
                sentinel,
            ],
        )
    } else {
        (Vec::new(), vec![sentinel])
    };

    attach_blame_handlers(
        wrapper_id,
        diff.decorations(decorations).gutter_markers(markers),
        blame_ctrl,
        p,
        mode,
        digits,
        soft_wrap,
        active_snap,
        active_meta,
        hovered_line,
        hovered_text,
        mouse_down_pt,
        viewport_metrics,
    )
}

#[allow(clippy::too_many_arguments)]
fn attach_blame_handlers(
    wrapper_id: impl Into<ElementId>,
    diff: Diff,
    blame_ctrl: &Entity<DiffBlameController>,
    p: GitNestPalette,
    mode: DiffMode,
    digits: usize,
    soft_wrap: bool,
    active_snap: Option<(
        DiffLinePosition,
        bool,
        Option<LineBlameInfo>,
        Option<String>,
    )>,
    active_meta: Option<(Option<DiffFileStatus>, SharedString)>,
    hovered_line: Rc<RefCell<Option<(DiffLinePosition, Point<Pixels>)>>>,
    hovered_text: Rc<RefCell<Option<(DiffLinePosition, SharedString)>>>,
    mouse_down_pt: Rc<RefCell<Option<Point<Pixels>>>>,
    viewport_metrics: Rc<RefCell<(Option<f32>, f32, f32)>>,
) -> AnyElement {
    let hl_hover = hovered_line.clone();
    let hl_scroll = hovered_line.clone();
    let ht_hover = hovered_text;
    let ctrl_click = blame_ctrl.clone();
    let ctrl_blank = blame_ctrl.clone();
    let down_ref = mouse_down_pt.clone();
    let vm_outer = viewport_metrics.clone();

    let diff_el = diff
        .render_gutter_marker(move |marker, win, cx| {
            if marker.id() != &ElementId::Name(BLAME_ACTIVE_ID.into()) {
                return div().into_any_element();
            }
            let Some((_, loading, ref resolved, ref err_opt)) = active_snap else {
                return div().into_any_element();
            };
            let (f_status, ref line_txt) = active_meta
                .clone()
                .unwrap_or((None, SharedString::default()));
            let (left_x, row_h) = compute_inline_blame_left_px(line_txt.as_ref(), win, cx);
            let (label, copy_opt) = if let Some(info) = resolved {
                let inline = info.inline_label();
                let copy_str = if info.is_uncommitted {
                    inline.clone()
                } else {
                    format!("{} {}", info.short_oid, inline)
                };
                (inline, Some(copy_str))
            } else if loading {
                return div().into_any_element();
            } else if let Some(e) = err_opt {
                (format!("无法读取修改人: {e}"), None)
            } else {
                return div().into_any_element();
            };

            let (vw_opt, _, cur_scroll_x) = *viewport_metrics.borrow();
            let ui_font = Font {
                family: cx.theme().font_family.clone(),
                features: FontFeatures::default(),
                fallbacks: None,
                weight: FontWeight::NORMAL,
                style: FontStyle::Normal,
            };
            let label_w = f32::from(
                win.text_system()
                    .shape_line(
                        SharedString::from(label.clone()),
                        px(12.0),
                        &[TextRun {
                            len: label.len(),
                            font: ui_font,
                            color: p.muted,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        }],
                        None,
                    )
                    .width,
            );
            let rem_f = f32::from(win.rem_size());
            let fs_f = rem_f * (f32::from(cx.theme().mono_font_size) / 16.0);
            let gw_f = fs_f * 0.7 * (digits as f32) + rem_f;
            let is_single = matches!(
                f_status,
                Some(DiffFileStatus::Unchanged | DiffFileStatus::Conflicted)
            );
            let g_cnt = if mode == DiffMode::Split || is_single {
                1.0
            } else {
                2.0
            };
            let marker_local_x = 0.5 * rem_f + g_cnt * gw_f;
            let min_left = row_h + rem_f + 8.0;
            let (final_left, pin_pill) = if !soft_wrap && let Some(vw) = vw_opt {
                let col_vis_right = if mode == DiffMode::Split {
                    vw * 0.5 - marker_local_x
                } else {
                    vw + cur_scroll_x - marker_local_x
                };
                if left_x + 110.0 > col_vis_right - 16.0 {
                    let cap_ratio = if mode == DiffMode::Split { 0.42 } else { 0.58 };
                    let max_pill_w = (vw * cap_ratio).max(150.0);
                    let target_w = (label_w + 18.0).min(max_pill_w);
                    (
                        (col_vis_right - target_w - 18.0).max(min_left),
                        Some(target_w),
                    )
                } else {
                    (left_x, None)
                }
            } else {
                (left_x, None)
            };
            let vm_marker = viewport_metrics.clone();

            div()
                .size_full()
                .child(
                    canvas(
                        move |b, _, _| {
                            let mut m = vm_marker.borrow_mut();
                            m.2 = (m.1 + marker_local_x - f32::from(b.origin.x)).max(0.0);
                        },
                        |_, _, _, _| {},
                    )
                    .size_0(),
                )
                .child(
                    div()
                        .id("diff-inline-blame-label")
                        .test_support()
                        .absolute()
                        .top_0()
                        .h(px(row_h))
                        .left(px(final_left))
                        .when_some(pin_pill, |el, pw| {
                            el.max_w(px(pw))
                                .px_2()
                                .rounded(px(4.0))
                                .bg(p.surface_2.opacity(0.95))
                                .border_1()
                                .border_color(p.border_soft)
                                .overflow_hidden()
                                .text_ellipsis()
                        })
                        .flex()
                        .items_center()
                        .whitespace_nowrap()
                        .font_family(cx.theme().font_family.clone())
                        .text_size(px(12.0))
                        .text_color(p.muted.opacity(0.88))
                        .when_some(copy_opt, |el, cp| {
                            el.on_click(move |_, w, c| {
                                c.stop_propagation();
                                c.write_to_clipboard(ClipboardItem::new_string(cp.clone()));
                                push_app_toast(
                                    w,
                                    c,
                                    "已复制",
                                    "已复制当前行修改人及提交信息",
                                    AppToastTone::Success,
                                );
                            })
                        })
                        .child(label),
                )
                .into_any_element()
        })
        .on_line_hover(move |pos, win, _| {
            let pt = win.mouse_position();
            let mut guard = hl_hover.borrow_mut();
            match pos {
                Some(p) => *guard = Some((p.clone(), pt)),
                None => {
                    if guard
                        .as_ref()
                        .is_none_or(|(_, entered_pt)| *entered_pt != pt)
                    {
                        *guard = None;
                    }
                }
            }
        })
        .on_text_hover(move |hit, _, _, _| {
            if let Some(h) = hit {
                *ht_hover.borrow_mut() = Some((h.position().clone(), h.text().clone()));
            }
        })
        .on_line_click(move |pos, _, _, cx| {
            let target_pos = pos.clone();
            ctrl_click.update(cx, |c, cx| c.select_line(target_pos, cx));
        });

    div()
        .id(wrapper_id)
        .relative()
        .size_full()
        .on_scroll(move |_, _, _| {
            *hl_scroll.borrow_mut() = None;
        })
        .capture_any_mouse_down(move |ev, _, _| {
            if ev.button == MouseButton::Left {
                *down_ref.borrow_mut() = Some(ev.position);
            }
        })
        .capture_any_mouse_up(move |ev, _, cx| {
            if ev.button != MouseButton::Left {
                return;
            }
            let is_stationary = mouse_down_pt.borrow_mut().take().is_some_and(|d| {
                (ev.position.x - d.x).abs() <= px(3.) && (ev.position.y - d.y).abs() <= px(3.)
            });
            if is_stationary && let Some((pos, _)) = hovered_line.borrow().clone() {
                ctrl_blank.update(cx, |c, cx| c.select_line(pos, cx));
            }
        })
        .child(
            canvas(
                move |b, _, _| {
                    let mut m = vm_outer.borrow_mut();
                    m.0 = Some(f32::from(b.size.width));
                    m.1 = f32::from(b.origin.x);
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .child(diff_el)
        .into_any_element()
}

pub struct AppDiffBlameControllers {
    pub main: Entity<DiffBlameController>,
    pub stash: Entity<DiffBlameController>,
    pub commit_drawer: Entity<DiffBlameController>,
}

impl AppDiffBlameControllers {
    pub fn new<V: 'static>(
        runtime: &Arc<WorkspaceRuntime>,
        diff_state: &Entity<DiffState>,
        stash_diff_state: &Entity<DiffState>,
        commit_drawer_diff_state: &Entity<DiffState>,
        subs: &mut Vec<Subscription>,
        cx: &mut Context<V>,
    ) -> Self {
        let main = cx.new(|cx| DiffBlameController::new(Arc::clone(runtime), diff_state, cx));
        let stash =
            cx.new(|cx| DiffBlameController::new(Arc::clone(runtime), stash_diff_state, cx));
        let commit_drawer = cx
            .new(|cx| DiffBlameController::new(Arc::clone(runtime), commit_drawer_diff_state, cx));
        subs.push(cx.observe(&main, |_, _, cx| cx.notify()));
        subs.push(cx.observe(&stash, |_, _, cx| cx.notify()));
        subs.push(cx.observe(&commit_drawer, |_, _, cx| cx.notify()));
        Self {
            main,
            stash,
            commit_drawer,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn expands_four_column_tabs_and_computes_max_digits_across_hunks() {
        assert_eq!(expand_diff_tabs("\ta\tbc\t"), "    a   bc  ");
        let patch = concat!(
            "diff --git a/Demo.java b/Demo.java\n",
            "--- a/Demo.java\n",
            "+++ b/Demo.java\n",
            "@@ -1002,3 +985,2 @@\n",
            " keep1\n",
            "-removed\n",
            " keep2\n"
        );
        let files = DiffFile::parse(patch).expect("parse sample patch");
        assert_eq!(max_line_digits(&files), 4);
        let orig_unchanged = DiffLinePosition::new("Demo.java", DiffSide::Original, 1004);
        let (_, txt) = find_line_text_for_position(&files, &orig_unchanged, None, Some(patch));
        assert_eq!(txt.as_ref(), "keep2");
    }
}
