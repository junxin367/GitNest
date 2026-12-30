use crate::theme::GitNestPalette;
use crate::ui_primitives::{AppToastTone, push_app_toast};
use gitnest_core::{
    DiffBlameSource, DiffBlameTargetSide, FileDiffBlameMap, FileDiffBlamePreloadRequest,
    LineBlameInfo, LineBlameRequest, RepositoryTarget, StagingSection, extract_patch_blame_plan,
};
use gitnest_runtime::WorkspaceRuntime;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    ActiveTheme as _,
    diff::{
        Diff, DiffDecoration, DiffEvent, DiffFile, DiffFileStatus, DiffGutterMarker,
        DiffLinePosition, DiffLineRange, DiffMode, DiffSide, DiffState,
    },
    tooltip::Tooltip,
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
        if pos.side() == DiffSide::Original && f.additions() == 0 && f.deletions() == 0 {
            for (p, txt) in f.source_lines() {
                if p.line() == pos.line() {
                    return (Some(f.status()), txt.clone());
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
    pub(crate) hovered_line: Rc<RefCell<Option<DiffLinePosition>>>,
    pub(crate) hovered_text: Rc<RefCell<Option<(DiffLinePosition, SharedString)>>>,
    pub(crate) mouse_down_pt: Rc<RefCell<Option<Point<Pixels>>>>,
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
                let pos = this
                    .hovered_line
                    .borrow()
                    .clone()
                    .filter(|hp| hp.path() == range.path())
                    .unwrap_or_else(|| {
                        DiffLinePosition::new(range.path().clone(), range.side(), range.start())
                    });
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
        if self.queued_preload_scope.borrow().as_deref() == Some(ctx.scope_key.as_str()) {
            return;
        }
        let Some(patch) = raw_patch.filter(|s| !s.is_empty()) else {
            return;
        };
        let Some(ref fp) = ctx.explicit_file_path else {
            return;
        };
        *self.queued_preload_scope.borrow_mut() = Some(ctx.scope_key.clone());
        let plan = extract_patch_blame_plan(patch);
        if matches!(
            ctx.source,
            DiffBlameSource::WorkingUnstaged
                | DiffBlameSource::WorkingStaged
                | DiffBlameSource::WorkingUntracked
        ) {
            let user = self
                .runtime
                .peek_local_user_name(&ctx.target)
                .unwrap_or_else(|| "你".to_string());
            let hint = match ctx.source {
                DiffBlameSource::WorkingStaged => "已暂存待提交的修改",
                DiffBlameSource::WorkingUntracked => "未跟踪的新文件",
                _ => "未提交的本地修改",
            };
            let info = LineBlameInfo {
                commit_oid: "0000000000000000000000000000000000000000".to_string(),
                short_oid: "未提交".to_string(),
                author: user,
                author_email: None,
                date_text: "尚未提交".to_string(),
                full_datetime_text: None,
                summary: hint.to_string(),
                is_uncommitted: true,
            };
            let mut init_map = FileDiffBlameMap::default();
            for &ln in &plan.added_mod_lines {
                init_map.modified_lines.insert(ln, info.clone());
            }
            if let Ok(mut g) = self.preloaded_cache.lock() {
                *g = Some((ctx.scope_key.clone(), init_map));
            }
        }
        let req = FileDiffBlamePreloadRequest {
            source: ctx.source.clone(),
            file_path: fp.clone(),
            original_path: ctx.original_path.clone(),
            has_staged_and_unstaged: ctx.has_staged_and_unstaged,
            plan,
        };
        self.runtime.spawn_preload_diff_file_blame(
            ctx.target.clone(),
            req,
            ctx.scope_key.clone(),
            Arc::clone(&self.preloaded_cache),
        );
    }

    pub fn select_line(&mut self, pos: DiffLinePosition, cx: &mut Context<Self>) {
        let Some(ctx) = self.live_context.borrow().clone() else {
            return;
        };
        if self.active_scope_key.as_deref() == Some(ctx.scope_key.as_str())
            && self.active_line.as_ref() == Some(&pos)
            && (self.loading || self.resolved.is_some())
        {
            return;
        }
        let line_u32 = pos.line() as u32;
        let preloaded_hit = self.preloaded_cache.lock().ok().and_then(|g| {
            let (scope, map) = g.as_ref()?;
            if scope != &ctx.scope_key {
                return None;
            }
            match pos.side() {
                DiffSide::Original => map.original_lines.get(&line_u32).cloned(),
                DiffSide::Modified => map.modified_lines.get(&line_u32).cloned(),
            }
        });
        if let Some(hit) = preloaded_hit {
            self.request_seq = self.request_seq.wrapping_add(1);
            self.active_scope_key = Some(ctx.scope_key);
            self.active_line = Some(pos);
            self.loading = false;
            self.resolved = Some(hit);
            self.error = None;
            cx.notify();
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
                    rt.block_on(async { rt.load_diff_line_blame(&target, &req).await })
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

fn compute_inline_blame_left_px(
    mode: DiffMode,
    digits: usize,
    file_status: Option<DiffFileStatus>,
    raw_line_text: &str,
    window: &mut Window,
    cx: &App,
) -> (f32, f32) {
    let rem = f32::from(window.rem_size());
    let font_size_px = cx.theme().mono_font_size;
    let fs = f32::from(font_size_px);
    let row_h = fs * 1.6;
    let gutter_w = fs * 0.7 * (digits as f32) + rem;
    let is_single_col = matches!(
        file_status,
        Some(DiffFileStatus::Unchanged | DiffFileStatus::Conflicted)
    );
    let gutter_count = if mode == DiffMode::Split || is_single_col {
        1.0
    } else {
        2.0
    };
    let source_start_x = 0.5 * rem + gutter_count * gutter_w + row_h + rem;
    let expanded = expand_diff_tabs(raw_line_text);
    let text_w = if expanded.is_empty() {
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
            len: expanded.len(),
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
                    SharedString::from(expanded.clone()),
                    font_size_px,
                    &[run],
                    None,
                )
                .width,
        )
    };
    let gap = if expanded.trim().is_empty() {
        12.0
    } else {
        28.0
    };
    (source_start_x + text_w + gap, row_h)
}

fn build_blame_tooltip_text(info: &LineBlameInfo) -> String {
    if info.is_uncommitted {
        return format!("{} · {}\n{}", info.author, info.date_text, info.summary);
    }
    let mail_part = info
        .author_email
        .as_deref()
        .map(|m| format!(" <{m}>"))
        .unwrap_or_default();
    let time_part = info
        .full_datetime_text
        .as_deref()
        .unwrap_or(info.date_text.as_str());
    format!(
        "[{}] {}{} · {}\n{}（点击复制）",
        info.short_oid, info.author, mail_part, time_part, info.summary
    )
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
    let (hovered_line, hovered_text, mouse_down_pt, active_snap) = {
        let ctrl = blame_ctrl.read(cx);
        ctrl.ensure_preloaded(&live_ctx, raw_patch);
        *ctrl.live_context.borrow_mut() = Some(live_ctx.clone());
        (
            ctrl.hovered_line.clone(),
            ctrl.hovered_text.clone(),
            ctrl.mouse_down_pt.clone(),
            ctrl.active_for_scope(&live_ctx.scope_key),
        )
    };
    let (mode, digits, active_meta) = {
        let ds = diff_state.read(cx);
        let files = ds.files();
        let digits = max_line_digits(files);
        let meta = active_snap.as_ref().map(|(pos, _, _, _)| {
            find_line_text_for_position(files, pos, hovered_text.borrow().as_ref())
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
    hovered_line: Rc<RefCell<Option<DiffLinePosition>>>,
    hovered_text: Rc<RefCell<Option<(DiffLinePosition, SharedString)>>>,
    mouse_down_pt: Rc<RefCell<Option<Point<Pixels>>>>,
) -> AnyElement {
    let hl_hover = hovered_line.clone();
    let ht_hover = hovered_text;
    let ctrl_click = blame_ctrl.clone();
    let ctrl_blank = blame_ctrl.clone();
    let down_ref = mouse_down_pt.clone();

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
            let (left_x, row_h) =
                compute_inline_blame_left_px(mode, digits, f_status, line_txt.as_ref(), win, cx);
            let (label, tip_opt, copy_opt) = if let Some(info) = resolved {
                let inline = info.inline_label();
                let copy_str = if info.is_uncommitted {
                    inline.clone()
                } else {
                    format!("{} {}", info.short_oid, inline)
                };
                (inline, Some(build_blame_tooltip_text(info)), Some(copy_str))
            } else if loading {
                ("读取修改人…".to_string(), None, None)
            } else if let Some(e) = err_opt {
                (format!("无法读取修改人: {e}"), None, None)
            } else {
                return div().into_any_element();
            };

            div()
                .id("diff-inline-blame-label")
                .test_support()
                .absolute()
                .top_0()
                .h(px(row_h))
                .left(px(left_x))
                .when(mode == DiffMode::Split || soft_wrap, |el| {
                    el.right_2().overflow_hidden().text_ellipsis()
                })
                .flex()
                .items_center()
                .whitespace_nowrap()
                .font_family(cx.theme().font_family.clone())
                .text_size(px(12.0))
                .text_color(p.muted.opacity(0.85))
                .when(copy_opt.is_some(), |el| {
                    el.cursor_pointer().hover(|s| s.text_color(p.text_soft))
                })
                .when_some(tip_opt, |el, tip| {
                    el.tooltip(move |w, c| Tooltip::new(tip.clone()).build(w, c))
                })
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
                .child(label)
                .into_any_element()
        })
        .on_line_hover(move |pos, _, _| {
            *hl_hover.borrow_mut() = pos.cloned();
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
        .size_full()
        .on_mouse_down(MouseButton::Left, move |ev, _, _| {
            *down_ref.borrow_mut() = Some(ev.position);
        })
        .on_mouse_up(MouseButton::Left, move |ev, _, cx| {
            let is_stationary = mouse_down_pt.borrow_mut().take().is_some_and(|d| {
                (ev.position.x - d.x).abs() <= px(3.) && (ev.position.y - d.y).abs() <= px(3.)
            });
            if is_stationary && let Some(pos) = hovered_line.borrow().clone() {
                ctrl_blank.update(cx, |c, cx| c.select_line(pos, cx));
            }
        })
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
    }
}
