use crate::app::{GitNestApp, SelectedChangeEntry};
use crate::app_icons::{OpenInEntry, build_open_in_entries};
use crate::diff_workbench::{
    change_sec, collect_patch_search_hits, count_patch_line_stats, nav_inline_action_btn,
    preferred_preserved_section,
};
use crate::icons::{
    icon_close, icon_copy, icon_file_code, icon_history, icon_maximize, icon_minimize, icon_minus,
    icon_plus, icon_restore, icon_search, icon_undo,
};
use crate::menu_popover::{
    GnContextMenuExt as _, GnMenu as PopupMenu, GnMenuItem as PopupMenuItem, MENU_SURFACE_WIDTH_PX,
    attach_open_in_file_submenu,
};
use crate::theme::GitNestPalette;
use crate::ui_primitives::{
    CONTROL_H_COMPACT, CONTROL_H_REGULAR, GnButtonCursorExt as _, RADIUS_MD,
    SCROLLBAR_SAFE_GUTTER_PX, empty_state_block, flat_bordered_button, flat_icon_button,
    gn_input_small, selectable_text_line, start_ellipsis_path, style_rect_button,
    toggle_window_maximize,
};
use gitnest_core::{
    ChangedPath, DiffDisplayPreference, DiffFileView, DiffMediaPreview, GitIgnoreScope,
    RepositoryTarget, StagingSection, is_test_change_path,
};
use gitnest_runtime::{ExternalToolLauncher, WorkspaceRuntime};
use gpui_kit::base::TestSupportExt as _;

enum StandaloneFileOp {
    Stage(String),
    Unstage(String),
    DiscardTracked(String),
    DiscardUntracked(String),
}
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, TitleBar, WindowExt as _,
    button::{Button, ButtonVariants as _},
    diff::{
        Diff, DiffChangeIndicator, DiffFile, DiffLinePosition, DiffLineRange, DiffMode, DiffSide,
        DiffState,
    },
    input::{Input, InputEvent, InputState},
    notification::NotificationType,
    resizable::{h_resizable, resizable_panel},
    scroll::ScrollableElement as _,
    tooltip::Tooltip,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

pub fn standalone_diff_mode_key(section: StagingSection) -> &'static str {
    match section {
        StagingSection::Staged => "staged",
        StagingSection::Untracked => "untracked",
        StagingSection::Conflicted | StagingSection::Unstaged => "unstaged",
    }
}

pub fn standalone_diff_window_key(
    target: &RepositoryTarget,
    section: StagingSection,
    path: &str,
) -> String {
    let clean_path = path.replace('\\', "/");
    format!(
        "{}\x01{}\x01{}\x01{}",
        target.repository_id,
        target.worktree_id,
        standalone_diff_mode_key(section),
        clean_path
    )
}

pub fn language_label_for_path(path: &str) -> &'static str {
    let lower = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_ascii_lowercase();
    if lower == "dockerfile" {
        return "Dockerfile";
    }
    match lower.rsplit('.').next().unwrap_or("") {
        "rs" => "Rust",
        "ts" | "tsx" => "TypeScript",
        "js" | "jsx" | "mjs" | "cjs" => "JavaScript",
        "json" => "JSON",
        "toml" => "TOML",
        "md" | "mdx" => "Markdown",
        "css" | "scss" => "CSS",
        "html" | "htm" => "HTML",
        "py" => "Python",
        "yml" | "yaml" => "YAML",
        "sh" | "bash" | "ps1" => "Shell",
        "go" => "Go",
        "c" | "h" | "cpp" | "hpp" => "C/C++",
        _ => "Plain Text",
    }
}

pub struct StandaloneDiffWindow {
    pub app_entity: Entity<GitNestApp>,
    pub runtime: Arc<WorkspaceRuntime>,
    pub window_key: String,
    pub target: RepositoryTarget,
    pub root_focus: FocusHandle,
    pub file_filter_input: Entity<InputState>,
    pub search_input: Entity<InputState>,
    pub diff_state: Entity<DiffState>,
    pub blame_ctrl: Entity<crate::diff_blame::DiffBlameController>,
    pub selected: Option<SelectedChangeEntry>,
    pub selected_media: Option<DiffMediaPreview>,
    pub last_patch: Option<(bool, String, String)>,
    pub diff_loading: bool,
    pub diff_error: Option<String>,
    pub target_missing: bool,
    pub search_open: bool,
    pub search_focused: bool,
    pub search_hits: Vec<(String, DiffSide, u32)>,
    pub search_active_ix: usize,
    pub collapsed_sections: HashSet<StagingSection>,
    pub last_changes_revision: Option<String>,
    _watcher_task: Option<Task<()>>,
    _diff_task: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl StandaloneDiffWindow {
    pub fn new(
        app_entity: Entity<GitNestApp>,
        runtime: Arc<WorkspaceRuntime>,
        window_key: String,
        target: RepositoryTarget,
        initial: SelectedChangeEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let root_focus = cx.focus_handle();
        let snap = runtime.snapshot();
        let mode = match snap.settings.diff.layout {
            DiffDisplayPreference::Split => DiffMode::Split,
            DiffDisplayPreference::Unified => DiffMode::Unified,
        };
        let ctx_lines = Some(snap.settings.diff.context_lines);
        let file_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("筛选文件或 Diff…"));
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("在当前 Diff 中搜索"));
        let diff_state = cx.new(|cx| {
            DiffState::new(Vec::<DiffFile>::new(), cx)
                .with_mode(mode)
                .with_context_lines(ctx_lines)
                .with_inline_unit(None)
        });

        let win_handle = window.window_handle();
        let search_in_keys = search_input.clone();
        let mut subs = Vec::new();
        subs.push(
            cx.subscribe(&file_filter_input, |_, _, _: &InputEvent, cx| {
                cx.notify();
            }),
        );
        subs.push(cx.subscribe(&search_input, |this, _, ev: &InputEvent, cx| {
            match ev {
                InputEvent::Change => this.recompute_search_hits(cx),
                InputEvent::Focus => this.search_focused = true,
                InputEvent::Blur => this.search_focused = false,
                _ => {}
            }
            cx.notify();
        }));
        subs.push(cx.observe_keystrokes(move |this, ev, window, cx| {
            if window.window_handle() != win_handle {
                return;
            }
            if window.has_active_dialog(cx) || window.has_active_sheet(cx) {
                return;
            }
            let ctrl = ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform;
            let alt = ev.keystroke.modifiers.alt;
            let shift = ev.keystroke.modifiers.shift;
            let key = ev.keystroke.key.as_str();
            if ctrl && !alt && key.eq_ignore_ascii_case("f") {
                this.open_search(window, cx);
            } else if key.eq_ignore_ascii_case("f3") && this.search_open {
                this.move_search_hit(if shift { -1 } else { 1 }, cx);
            } else if key.eq_ignore_ascii_case("enter")
                && this.search_open
                && search_in_keys.read(cx).focus_handle(cx).is_focused(window)
            {
                this.move_search_hit(if shift { -1 } else { 1 }, cx);
            } else if key.eq_ignore_ascii_case("escape") && this.search_open {
                this.close_search(window, cx);
            }
        }));

        let wk_close = window_key.clone();
        let app_close = app_entity.clone();
        window.on_window_should_close(cx, move |_win, cx| {
            let _ = app_close.update(cx, |app, _| {
                app.standalone_diff_windows.remove(&wk_close);
            });
            true
        });

        let initial_rev = snap
            .snapshots
            .get(&target.key())
            .and_then(|s| s.changes_revision.clone());
        let blame_ctrl = cx.new(|cx| {
            crate::diff_blame::DiffBlameController::new(Arc::clone(&runtime), &diff_state, cx)
        });
        subs.push(cx.observe(&blame_ctrl, |_, _, cx| cx.notify()));
        let mut view = Self {
            app_entity,
            runtime,
            window_key,
            target,
            root_focus: root_focus.clone(),
            file_filter_input,
            search_input,
            diff_state,
            blame_ctrl,
            selected: Some(initial.clone()),
            selected_media: None,
            last_patch: None,
            diff_loading: false,
            diff_error: None,
            target_missing: false,
            search_open: false,
            search_focused: false,
            search_hits: Vec::new(),
            search_active_ix: 0,
            collapsed_sections: HashSet::new(),
            last_changes_revision: initial_rev,
            _watcher_task: None,
            _diff_task: None,
            _subs: subs,
        };
        window.focus(&root_focus, cx);
        view.update_window_title(window);
        crate::app_icons::apply_app_icon_to_process_windows();
        view.start_runtime_watch(window, cx);
        view.select_file(initial, window, cx);
        view
    }

    fn update_window_title(&self, window: &mut Window) {
        let title = match &self.selected {
            Some(sel) => {
                let fname = sel.path.rsplit(['/', '\\']).next().unwrap_or(&sel.path);
                format!("{fname} — GitNest Diff")
            }
            None => "GitNest Diff".to_string(),
        };
        window.set_window_title(&title);
    }

    fn start_runtime_watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        struct WatchSlot {
            dirty: bool,
            closed: bool,
            waker: Option<std::task::Waker>,
        }
        struct DropClose(Arc<std::sync::Mutex<WatchSlot>>);
        impl Drop for DropClose {
            fn drop(&mut self) {
                if let Ok(mut g) = self.0.lock() {
                    g.closed = true;
                    g.waker = None;
                }
            }
        }
        let slot = Arc::new(std::sync::Mutex::new(WatchSlot {
            dirty: false,
            closed: false,
            waker: None,
        }));
        let slot_tx = Arc::clone(&slot);
        self.runtime.spawn_change_listener(move || {
            let Ok(mut g) = slot_tx.lock() else {
                return false;
            };
            if g.closed {
                return false;
            }
            g.dirty = true;
            if let Some(w) = g.waker.take() {
                w.wake();
            }
            true
        });

        self._watcher_task = Some(cx.spawn_in(window, async move |this, cx| {
            let _guard = DropClose(Arc::clone(&slot));
            loop {
                std::future::poll_fn(|task_cx| {
                    let Ok(mut g) = slot.lock() else {
                        return std::task::Poll::Ready(false);
                    };
                    if g.closed {
                        return std::task::Poll::Ready(false);
                    }
                    if g.dirty {
                        g.dirty = false;
                        return std::task::Poll::Ready(true);
                    }
                    g.waker = Some(task_cx.waker().clone());
                    std::task::Poll::Pending
                })
                .await;
                if this
                    .update_in(cx, |view, win, cx| {
                        view.sync_with_runtime(win, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    fn sync_with_runtime(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let snap = self.runtime.snapshot();
        let mode = match snap.settings.diff.layout {
            DiffDisplayPreference::Split => DiffMode::Split,
            DiffDisplayPreference::Unified => DiffMode::Unified,
        };
        self.diff_state.update(cx, |d, cx| {
            if d.mode() != mode {
                d.set_mode(mode, cx);
            }
        });
        let exists_in_ws = snap
            .workspace
            .find_repository(&self.target.repository_id)
            .is_some()
            && snap
                .workspace
                .find_worktree(&self.target.worktree_id)
                .is_some();
        if !exists_in_ws {
            self.target_missing = true;
            self.last_patch = None;
            self.selected_media = None;
            self.diff_loading = false;
            cx.notify();
            return;
        }
        self.target_missing = false;
        let hide_tests = snap
            .settings
            .repository_file_browsing
            .get(&self.target.repository_id)
            .map(|fp| fp.hide_test_files)
            .unwrap_or(snap.settings.diff.hide_test_files);
        if let Some(repo_snap) = snap.snapshots.get(&self.target.key()) {
            let rev_changed = repo_snap.changes_revision != self.last_changes_revision;
            self.last_changes_revision = repo_snap.changes_revision.clone();
            let visible: Vec<&ChangedPath> = repo_snap
                .changes
                .iter()
                .filter(|c| c.is_conflicted() || !hide_tests || !is_test_change_path(&c.path))
                .collect();
            if visible.is_empty() {
                self.selected = None;
                self.last_patch = None;
                self.selected_media = None;
                self.diff_state
                    .update(cx, |d, cx| d.set_files(Vec::<DiffFile>::new(), cx));
                self.update_window_title(window);
            } else if let Some(cur) = &self.selected {
                if let Some(matched) = visible.iter().copied().find(|c| c.path == cur.path) {
                    let next_sec = preferred_preserved_section(matched, cur.section);
                    if rev_changed || next_sec != cur.section {
                        self.reload_file_silently(
                            SelectedChangeEntry {
                                path: matched.path.clone(),
                                section: next_sec,
                            },
                            window,
                            cx,
                        );
                        return;
                    }
                } else {
                    let first = visible[0];
                    let next = SelectedChangeEntry {
                        path: first.path.clone(),
                        section: change_sec(first),
                    };
                    self.select_file(next, window, cx);
                    return;
                }
            }
        }
        cx.notify();
    }

    fn reload_file_silently(
        &mut self,
        entry: SelectedChangeEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = Some(entry.clone());
        self.diff_error = None;
        self.update_window_title(window);
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        let target = self.target.clone();
        let path = entry.path.clone();
        let section = entry.section;
        let ctx_lines = rt.snapshot().settings.diff.context_lines;
        self._diff_task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    let loaded = rt.block_on(async {
                        if section != StagingSection::Conflicted
                            && let Some(m) = rt.inspect_media_preview(&target, &path).await
                        {
                            return Ok((Some(m), String::new(), false));
                        }
                        if section == StagingSection::Conflicted {
                            let prev = rt
                                .load_conflict_diff_preview(&target, &path, ctx_lines)
                                .await?;
                            Ok::<_, gitnest_core::GitNestError>((None, prev.patch, false))
                        } else {
                            let staged = section == StagingSection::Staged;
                            let untracked = section == StagingSection::Untracked;
                            let patch = rt
                                .load_diff_patch(&target, Some(&path), staged, untracked, ctx_lines)
                                .await?;
                            Ok((None, patch, false))
                        }
                    })?;
                    let (media, raw, is_conflict) = loaded;
                    let (files, _) = if media.is_none() {
                        crate::diff_workbench::parse_guarded_diff_files(
                            &path,
                            is_conflict,
                            &raw,
                            false,
                        )
                    } else {
                        (Vec::new(), None)
                    };
                    Ok::<_, gitnest_core::GitNestError>((media, raw, is_conflict, files))
                })
                .await;

            let _ = this.update_in(cx, |view, _, cx| {
                if view.selected.as_ref() != Some(&entry) {
                    return;
                }
                view.diff_loading = false;
                match res {
                    Ok((Some(media), _, _, _)) => {
                        view.selected_media = Some(media);
                        view.last_patch = None;
                    }
                    Ok((None, raw, is_conflict, files)) => {
                        view.selected_media = None;
                        let unchanged =
                            view.last_patch
                                .as_ref()
                                .is_some_and(|(old_c, old_p, old_raw)| {
                                    *old_c == is_conflict && old_p == &entry.path && old_raw == &raw
                                });
                        if !unchanged {
                            view.diff_state.update(cx, |d, cx| {
                                let anchor = d
                                    .top_visible_line(DiffSide::Modified)
                                    .or_else(|| d.top_visible_line(DiffSide::Original));
                                d.set_files(files, cx);
                                if let Some(pos) = anchor
                                    && pos.line() > 1
                                    && d.has_line(&pos)
                                {
                                    d.scroll_to_line(pos, cx);
                                }
                            });
                            view.last_patch = Some((is_conflict, entry.path.clone(), raw));
                            if view.search_open {
                                view.recompute_search_hits(cx);
                            }
                        }
                    }
                    Err(err) => {
                        view.diff_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        }));
    }

    pub fn select_file(
        &mut self,
        entry: SelectedChangeEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = Some(entry.clone());
        self.diff_loading = true;
        self.diff_error = None;
        self.selected_media = None;
        self.update_window_title(window);
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        let target = self.target.clone();
        let path = entry.path.clone();
        let section = entry.section;
        let ctx_lines = rt.snapshot().settings.diff.context_lines;
        self._diff_task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    let loaded = rt.block_on(async {
                        if section != StagingSection::Conflicted
                            && let Some(m) = rt.inspect_media_preview(&target, &path).await
                        {
                            return Ok((Some(m), String::new(), false));
                        }
                        if section == StagingSection::Conflicted {
                            let prev = rt
                                .load_conflict_diff_preview(&target, &path, ctx_lines)
                                .await?;
                            Ok::<_, gitnest_core::GitNestError>((None, prev.patch, false))
                        } else {
                            let staged = section == StagingSection::Staged;
                            let untracked = section == StagingSection::Untracked;
                            let patch = rt
                                .load_diff_patch(&target, Some(&path), staged, untracked, ctx_lines)
                                .await?;
                            Ok((None, patch, false))
                        }
                    })?;
                    let (media, raw, is_conflict) = loaded;
                    let (files, _) = if media.is_none() {
                        crate::diff_workbench::parse_guarded_diff_files(
                            &path,
                            is_conflict,
                            &raw,
                            false,
                        )
                    } else {
                        (Vec::new(), None)
                    };
                    Ok::<_, gitnest_core::GitNestError>((media, raw, is_conflict, files))
                })
                .await;

            let _ = this.update_in(cx, |view, _, cx| {
                if view.selected.as_ref().map(|s| &s.path) != Some(&entry.path) {
                    return;
                }
                view.diff_loading = false;
                match res {
                    Ok((Some(media), _, _, _)) => {
                        view.selected_media = Some(media);
                        view.last_patch = None;
                    }
                    Ok((None, raw, is_conflict, files)) => {
                        view.diff_state.update(cx, |d, cx| {
                            d.set_files(files, cx);
                        });
                        view.last_patch = Some((is_conflict, entry.path.clone(), raw));
                        if view.search_open {
                            view.recompute_search_hits(cx);
                        }
                    }
                    Err(err) => {
                        view.diff_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        }));
    }
}

impl StandaloneDiffWindow {
    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_open = true;
        self.recompute_search_hits(cx);
        let focus = self.search_input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.search_input
            .update(cx, |s, cx| s.select_all(window, cx));
        cx.notify();
    }

    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_open = false;
        self.search_hits.clear();
        self.search_active_ix = 0;
        self.diff_state
            .update(cx, |d, cx| d.set_selected_lines(None, cx));
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    fn recompute_search_hits(&mut self, cx: &mut Context<Self>) {
        let query = self.search_input.read(cx).value().trim().to_lowercase();
        let hits = if query.is_empty() {
            Vec::new()
        } else {
            self.last_patch
                .as_ref()
                .filter(|(is_c, _, _)| !*is_c)
                .map(|(_, fp, patch)| collect_patch_search_hits(fp, patch, &query))
                .unwrap_or_default()
        };
        self.search_hits = hits;
        if self.search_active_ix >= self.search_hits.len() {
            self.search_active_ix = 0;
        }
        self.apply_active_search_highlight(cx);
    }

    fn move_search_hit(&mut self, step: isize, cx: &mut Context<Self>) {
        let len = self.search_hits.len();
        if len == 0 {
            return;
        }
        let next = (self.search_active_ix as isize + step).rem_euclid(len as isize) as usize;
        self.search_active_ix = next;
        self.apply_active_search_highlight(cx);
        cx.notify();
    }

    fn apply_active_search_highlight(&mut self, cx: &mut Context<Self>) {
        if let Some((fp, side, line_no)) = self.search_hits.get(self.search_active_ix).cloned() {
            let line = line_no as usize;
            let pos = DiffLinePosition::new(fp.clone(), side, line);
            let range = DiffLineRange::new(fp, side, line, line);
            self.diff_state.update(cx, |d, cx| {
                d.set_selected_lines(Some(range), cx);
                d.scroll_to_line(pos, cx);
            });
        } else {
            self.diff_state
                .update(cx, |d, cx| d.set_selected_lines(None, cx));
        }
    }

    fn run_git_file_op(
        &mut self,
        op: StandaloneFileOp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        let target = self.target.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        match op {
                            StandaloneFileOp::Stage(p) => rt.stage_files(&target, &[p]).await,
                            StandaloneFileOp::Unstage(p) => rt.unstage_files(&target, &[p]).await,
                            StandaloneFileOp::DiscardTracked(p) => {
                                rt.discard_files(&target, &[p], &[]).await
                            }
                            StandaloneFileOp::DiscardUntracked(p) => {
                                rt.discard_files(&target, &[], &[p]).await
                            }
                        }
                    })
                })
                .await;
            let _ = this.update_in(cx, |view, win, cx| match res {
                Ok(()) => view.sync_with_runtime(win, cx),
                Err(err) => {
                    win.push_notification(
                        (NotificationType::Error, format!("Git 操作失败：{err}")),
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    fn render_titlebar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let snap = self.runtime.snapshot();
        let branch = snap
            .snapshots
            .get(&self.target.key())
            .and_then(|s| s.branch.clone())
            .unwrap_or_else(|| self.target.worktree_id.clone());
        let repo_ctx = format!("{}/{}", self.target.repository_id, branch);
        let is_max = window.is_maximized();
        let max_label: &'static str = if is_max { "还原" } else { "最大化" };
        let white: Hsla = rgb(0xffffff).into();
        let wk = self.window_key.clone();
        let app_ent = self.app_entity.clone();

        div()
            .h(px(CONTROL_H_REGULAR))
            .w_full()
            .flex_shrink_0()
            .bg(p.titlebar)
            .border_b_1()
            .border_color(p.border_soft)
            .child(
                div()
                    .id("sd-window-titlebar")
                    .test_support()
                    .flex()
                    .items_center()
                    .w_full()
                    .h_full()
                    .min_w_0()
                    .child(
                        div()
                            .id("sd-titlebar-brand")
                            .window_control_area(WindowControlArea::Drag)
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_2()
                            .h_full()
                            .px_3()
                            .child(
                                div()
                                    .w(px(26.))
                                    .h(px(26.))
                                    .rounded(px(RADIUS_MD))
                                    .bg(p.accent)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(p.on_accent)
                                    .child(icon_file_code().with_size(px(15.))),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child("GitNest Diff"),
                            ),
                    )
                    .child(div().w(px(1.)).h(px(16.)).bg(p.border_soft))
                    .child(
                        div()
                            .id("sd-win-context")
                            .test_support()
                            .window_control_area(WindowControlArea::Drag)
                            .h_full()
                            .flex()
                            .items_center()
                            .px_2p5()
                            .text_xs()
                            .font_family("Cascadia Code")
                            .text_color(p.muted)
                            .truncate()
                            .child(repo_ctx),
                    )
                    .child(
                        div()
                            .id("sd-titlebar-drag")
                            .window_control_area(WindowControlArea::Drag)
                            .flex_1()
                            .h_full()
                            .min_w(px(16.)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .h_full()
                            .child(
                                div()
                                    .id("sd-win-minimize")
                                    .test_support()
                                    .role(Role::Button)
                                    .aria_label("最小化")
                                    .w(px(CONTROL_H_REGULAR))
                                    .h_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(p.muted)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.surface_hover).text_color(p.text))
                                    .tooltip(|win, cx| Tooltip::new("最小化").build(win, cx))
                                    .on_mouse_down(MouseButton::Left, |_, win, cx| {
                                        win.prevent_default();
                                        cx.stop_propagation();
                                    })
                                    .on_click(|_, win, _| win.minimize_window())
                                    .child(icon_minimize().with_size(px(14.))),
                            )
                            .child(
                                div()
                                    .id("sd-win-maximize")
                                    .test_support()
                                    .role(Role::Button)
                                    .aria_label(max_label)
                                    .w(px(CONTROL_H_REGULAR))
                                    .h_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(p.muted)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.surface_hover).text_color(p.text))
                                    .tooltip(move |win, cx| Tooltip::new(max_label).build(win, cx))
                                    .on_mouse_down(MouseButton::Left, |_, win, cx| {
                                        win.prevent_default();
                                        cx.stop_propagation();
                                    })
                                    .on_click(|_, win, _| toggle_window_maximize(win))
                                    .child(
                                        if is_max {
                                            icon_restore()
                                        } else {
                                            icon_maximize()
                                        }
                                        .with_size(px(13.)),
                                    ),
                            )
                            .child(
                                div()
                                    .id("sd-win-close")
                                    .test_support()
                                    .role(Role::Button)
                                    .aria_label("关闭")
                                    .w(px(CONTROL_H_REGULAR))
                                    .h_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(p.muted)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.window_close).text_color(white))
                                    .tooltip(|win, cx| Tooltip::new("关闭").build(win, cx))
                                    .on_mouse_down(MouseButton::Left, |_, win, _| {
                                        win.prevent_default();
                                    })
                                    .on_click(move |_, win, cx| {
                                        let _ = app_ent.update(cx, |app, _| {
                                            app.standalone_diff_windows.remove(&wk);
                                        });
                                        win.remove_window();
                                    })
                                    .child(icon_close().with_size(px(14.))),
                            ),
                    ),
            )
    }
}

impl StandaloneDiffWindow {
    fn render_file_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let snap = self.runtime.snapshot();
        let (file_view, hide_tests) = snap
            .settings
            .repository_file_browsing
            .get(&self.target.repository_id)
            .map(|fp| (fp.file_view, fp.hide_test_files))
            .unwrap_or((
                snap.settings.diff.file_view,
                snap.settings.diff.hide_test_files,
            ));
        let q = self
            .file_filter_input
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let changes: Vec<ChangedPath> = snap
            .snapshots
            .get(&self.target.key())
            .map(|s| {
                s.changes
                    .iter()
                    .filter(|c| c.is_conflicted() || !hide_tests || !is_test_change_path(&c.path))
                    .filter(|c| q.is_empty() || c.path.to_lowercase().contains(&q))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let app_view = self.app_entity.clone();
        let app_tests = self.app_entity.clone();
        let repo_id_view = self.target.repository_id.clone();
        let target_tests = self.target.clone();
        let rt_ref = Arc::clone(&self.runtime);
        let t_ref = self.target.clone();

        let sections_meta = [
            (StagingSection::Conflicted, "冲突"),
            (StagingSection::Staged, "已暂存"),
            (StagingSection::Unstaged, "未暂存"),
            (StagingSection::Untracked, "未跟踪"),
        ];
        let mut section_blocks: Vec<AnyElement> = Vec::new();
        let mut global_ix = 0usize;
        for (sec, sec_title) in sections_meta {
            let group_items: Vec<ChangedPath> = changes
                .iter()
                .filter(|c| match sec {
                    StagingSection::Conflicted => c.is_conflicted(),
                    StagingSection::Staged => c.is_staged(),
                    StagingSection::Unstaged => c.is_unstaged(),
                    StagingSection::Untracked => c.is_untracked(),
                })
                .cloned()
                .collect();
            if group_items.is_empty() {
                continue;
            }
            let collapsed = self.collapsed_sections.contains(&sec);
            let count = group_items.len();
            let mut total_add = 0u32;
            let mut total_del = 0u32;
            let mut has_text_stat = false;
            for item in &group_items {
                if item.is_binary {
                    continue;
                }
                let (a_opt, d_opt) = if sec == StagingSection::Staged {
                    (item.staged_additions, item.staged_deletions)
                } else {
                    (item.unstaged_additions, item.unstaged_deletions)
                };
                if let (Some(a), Some(d)) = (a_opt, d_opt) {
                    total_add += a;
                    total_del += d;
                    has_text_stat = true;
                }
            }
            let header = div()
                .id(SharedString::from(format!("sd-sec-hdr-{sec:?}")))
                .test_support()
                .h(px(28.))
                .px_2()
                .rounded(px(4.))
                .cursor_pointer()
                .hover(move |s| s.bg(p.surface_hover))
                .flex()
                .items_center()
                .justify_between()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.collapsed_sections.remove(&sec) {
                        this.collapsed_sections.insert(sec);
                    }
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .child(
                            Icon::new(if collapsed {
                                IconName::ChevronRight
                            } else {
                                IconName::ChevronDown
                            })
                            .with_size(px(12.))
                            .text_color(p.muted),
                        )
                        .child(div().font_semibold().text_color(p.muted).child(sec_title))
                        .when(sec != StagingSection::Conflicted && has_text_stat, |el| {
                            el.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .font_family("Cascadia Code")
                                    .child(div().text_color(p.green).child(format!("+{total_add}")))
                                    .child(div().text_color(p.red).child(format!("-{total_del}"))),
                            )
                        }),
                )
                .child(
                    div()
                        .min_w(px(20.))
                        .h(px(18.))
                        .px_1p5()
                        .rounded(px(999.))
                        .bg(p.surface_3)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.))
                        .text_color(p.muted)
                        .child(count.to_string()),
                );

            let mut block = div().flex().flex_col().gap_0p5().child(header);
            if !collapsed {
                let rows = group_items.into_iter().map(|c| {
                    let row_ix = global_ix;
                    global_ix += 1;
                    self.render_sidebar_file_row(row_ix, c, file_view, p, cx)
                });
                block = block.children(rows);
            }
            section_blocks.push(block.into_any_element());
        }

        div()
            .id("sd-file-sidebar")
            .test_support()
            .flex()
            .flex_col()
            .size_full()
            .bg(p.surface)
            .border_r_1()
            .border_color(p.border_soft)
            .child(
                div()
                    .h(px(48.))
                    .pl_3()
                    .pr_2()
                    .gap_1p5()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .font_semibold()
                            .text_color(p.text)
                            .child("变更文件"),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            gn_input_small(&self.file_filter_input, cx)
                                .border_color(p.border_soft)
                                .text_xs()
                                .cleanable(true)
                                .prefix(Icon::new(IconName::Search).with_size(px(14.))),
                        ),
                    )
                    .child(
                        flat_icon_button("sd-toggle-hide-tests", CONTROL_H_COMPACT, hide_tests, cx)
                            .icon(
                                Icon::new(if hide_tests {
                                    IconName::Eye
                                } else {
                                    IconName::EyeOff
                                })
                                .small(),
                            )
                            .tooltip(if hide_tests {
                                "查看 test 文件"
                            } else {
                                "不查看 test 文件"
                            })
                            .on_click(cx.listener(move |this, _, win, cx| {
                                let _ = app_tests.update(cx, |app, cx| {
                                    app.toggle_repo_hide_test_files(&target_tests, win, cx);
                                });
                                this.sync_with_runtime(win, cx);
                            })),
                    )
                    .child(
                        flat_icon_button(
                            "sd-toggle-file-view",
                            CONTROL_H_COMPACT,
                            file_view == DiffFileView::Tree,
                            cx,
                        )
                        .icon(
                            Icon::new(if file_view == DiffFileView::Tree {
                                IconName::FolderOpen
                            } else {
                                IconName::LayoutDashboard
                            })
                            .small(),
                        )
                        .tooltip(if file_view == DiffFileView::Tree {
                            "切换到列表视图"
                        } else {
                            "切换到树形视图"
                        })
                        .on_click(move |_, _, cx| {
                            let _ = app_view.update(cx, |app, cx| {
                                app.toggle_repo_file_view(&repo_id_view, cx);
                            });
                        }),
                    )
                    .child(
                        flat_icon_button("sd-refresh-files", CONTROL_H_COMPACT, false, cx)
                            .icon(Icon::new(IconName::RefreshCw).small())
                            .tooltip("刷新变更列表")
                            .on_click(cx.listener(move |_, _, win, cx| {
                                let rt_bg = Arc::clone(&rt_ref);
                                let _ = &t_ref;
                                cx.spawn_in(win, async move |this, cx| {
                                    let _ = cx
                                        .background_spawn(async move {
                                            rt_bg.block_on(async {
                                                let _ = rt_bg.refresh_all_targets(false).await;
                                            });
                                        })
                                        .await;
                                    let _ = this.update_in(cx, |v, w, cx| {
                                        v.sync_with_runtime(w, cx);
                                    });
                                })
                                .detach();
                            })),
                    ),
            )
            .child(
                div()
                    .id("sd-file-list")
                    .test_support()
                    .flex_1()
                    .w_full()
                    .pl_1p5()
                    .py_1p5()
                    .pr(px(SCROLLBAR_SAFE_GUTTER_PX))
                    .gap_1()
                    .flex()
                    .flex_col()
                    .overflow_y_scrollbar()
                    .children(section_blocks),
            )
    }

    fn render_sidebar_file_row(
        &self,
        ix: usize,
        c: ChangedPath,
        file_view: DiffFileView,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sec = change_sec(&c);
        let sel = self
            .selected
            .as_ref()
            .is_some_and(|s| s.path == c.path && s.section == sec);
        let rel_path = c.path.replace('\\', "/");
        let display_label = if file_view == DiffFileView::Tree {
            let depth = rel_path.matches('/').count();
            let fname = rel_path.rsplit('/').next().unwrap_or(&rel_path);
            if depth > 0 {
                let dir = rel_path.rsplit_once('/').map_or("", |(d, _)| d);
                format!("{dir} / {fname}")
            } else {
                fname.to_string()
            }
        } else {
            rel_path.clone()
        };
        let (adds, dels) = if sec == StagingSection::Staged {
            (
                c.staged_additions.unwrap_or(0),
                c.staged_deletions.unwrap_or(0),
            )
        } else {
            (
                c.unstaged_additions.unwrap_or(0),
                c.unstaged_deletions.unwrap_or(0),
            )
        };
        let entry_click = SelectedChangeEntry {
            path: c.path.clone(),
            section: sec,
        };
        let path_stage = c.path.clone();
        let path_discard = c.path.clone();
        let full_path_tip = c.path.clone();
        let is_staged = sec == StagingSection::Staged;
        let is_untracked = sec == StagingSection::Untracked || c.is_untracked();

        let row = div()
            .id(("sd-file", ix))
            .test_support()
            .h(px(30.))
            .relative()
            .group(SharedString::from(format!("sd-row-grp-{ix}")))
            .px_2()
            .gap_1p5()
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_between()
            .border_l_2()
            .border_color(if sel { p.accent } else { transparent_black() })
            .bg(if sel {
                p.diff_file_selected_bg()
            } else {
                transparent_black()
            })
            .hover(move |s| {
                s.bg(if sel {
                    p.diff_file_selected_bg()
                } else {
                    p.surface_hover
                })
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_file(entry_click.clone(), window, cx);
            }))
            .child(
                start_ellipsis_path(display_label)
                    .id(("sd-file-name", ix))
                    .text_xs()
                    .font_medium()
                    .flex_1()
                    .text_color(if sel { p.text } else { p.text_soft })
                    .tooltip(move |win, cx| Tooltip::new(full_path_tip.clone()).build(win, cx)),
            )
            .when(adds > 0 || dels > 0, |el| {
                el.child(
                    div()
                        .font_family("Cascadia Code")
                        .text_xs()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_0p5()
                        .child(div().text_color(p.green).child(format!("+{adds}")))
                        .child(div().text_color(p.red).child(format!("-{dels}"))),
                )
            })
            .child(
                div()
                    .absolute()
                    .right(px(8.))
                    .top_0()
                    .bottom_0()
                    .pl(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .bg(if sel {
                        p.diff_file_selected_bg()
                    } else {
                        p.surface_hover
                    })
                    .opacity(0.)
                    .group_hover(SharedString::from(format!("sd-row-grp-{ix}")), |s| {
                        s.opacity(1.)
                    })
                    .when(!is_staged, |el| {
                        el.child(nav_inline_action_btn(
                            SharedString::from(format!("sd-discard-{ix}")),
                            icon_undo().with_size(px(12.)),
                            "放弃更改".to_string(),
                            false,
                            p,
                            cx.listener(move |this, _, win, cx| {
                                let op = if is_untracked {
                                    StandaloneFileOp::DiscardUntracked(path_discard.clone())
                                } else {
                                    StandaloneFileOp::DiscardTracked(path_discard.clone())
                                };
                                this.run_git_file_op(op, win, cx);
                            }),
                        ))
                    })
                    .child(nav_inline_action_btn(
                        SharedString::from(format!("sd-stage-{ix}")),
                        if is_staged {
                            icon_minus().with_size(px(12.))
                        } else {
                            icon_plus().with_size(px(12.))
                        },
                        if is_staged {
                            "取消暂存".to_string()
                        } else {
                            "暂存".to_string()
                        },
                        false,
                        p,
                        cx.listener(move |this, _, win, cx| {
                            let op = if is_staged {
                                StandaloneFileOp::Unstage(path_stage.clone())
                            } else {
                                StandaloneFileOp::Stage(path_stage.clone())
                            };
                            this.run_git_file_op(op, win, cx);
                        }),
                    )),
            );

        self.attach_standalone_file_context_menu(row, rel_path, is_untracked)
    }

    fn attach_standalone_file_context_menu<
        E: InteractiveElement + Styled + crate::menu_popover::GnContextMenuExt + Element + 'static,
    >(
        &self,
        row: E,
        rel_path: String,
        is_untracked: bool,
    ) -> AnyElement {
        let app_ent = self.app_entity.clone();
        let target = self.target.clone();
        let has_parent = rel_path.contains('/');
        let fname = rel_path.rsplit('/').next().unwrap_or(&rel_path);
        let has_ext = fname
            .rfind('.')
            .is_some_and(|pos| pos > 0 && pos + 1 < fname.len());
        let snap = self.runtime.snapshot();
        let wt_root = snap
            .workspace
            .find_worktree(&self.target.worktree_id)
            .map(|w| PathBuf::from(&w.path));
        let discovered = ExternalToolLauncher::discover_available();
        let open_in_entries: Vec<OpenInEntry> = build_open_in_entries(&discovered);

        row.context_menu(move |menu: PopupMenu, window, cx| {
            let mut menu = menu
                .min_w(px(MENU_SURFACE_WIDTH_PX))
                .max_w(px(MENU_SURFACE_WIDTH_PX));
            if !is_untracked {
                let ae = app_ent.clone();
                let t = target.clone();
                let rp = rel_path.clone();
                menu = menu.item(
                    PopupMenuItem::new("打开文件历史")
                        .icon(icon_history().small())
                        .on_click(move |_, win, cx| {
                            let _ = ae.update(cx, |app, cx| {
                                app.open_changes_file_history_dialog(
                                    t.clone(),
                                    rp.clone(),
                                    win,
                                    cx,
                                );
                            });
                        }),
                );
            } else {
                let ae1 = app_ent.clone();
                let t1 = target.clone();
                let rp1 = rel_path.clone();
                menu = menu.item(
                    PopupMenuItem::new("忽略此文件")
                        .icon(IconName::EyeOff)
                        .on_click(move |_, win, cx| {
                            let _ = ae1.update(cx, |app, cx| {
                                app.open_ignore_dialog_with_scope(
                                    t1.clone(),
                                    rp1.clone(),
                                    GitIgnoreScope::ExactFile,
                                    win,
                                    cx,
                                );
                            });
                        }),
                );
                let ae2 = app_ent.clone();
                let t2 = target.clone();
                let rp2 = rel_path.clone();
                menu = menu.item(
                    PopupMenuItem::new("忽略所在目录")
                        .icon(IconName::Folder)
                        .disabled(!has_parent)
                        .on_click(move |_, win, cx| {
                            if has_parent {
                                let _ = ae2.update(cx, |app, cx| {
                                    app.open_ignore_dialog_with_scope(
                                        t2.clone(),
                                        rp2.clone(),
                                        GitIgnoreScope::ParentDirectory,
                                        win,
                                        cx,
                                    );
                                });
                            }
                        }),
                );
                let ae3 = app_ent.clone();
                let t3 = target.clone();
                let rp3 = rel_path.clone();
                menu = menu.item(
                    PopupMenuItem::new("忽略同扩展名文件")
                        .icon(icon_file_code().small())
                        .disabled(!has_ext)
                        .on_click(move |_, win, cx| {
                            if has_ext {
                                let _ = ae3.update(cx, |app, cx| {
                                    app.open_ignore_dialog_with_scope(
                                        t3.clone(),
                                        rp3.clone(),
                                        GitIgnoreScope::Extension,
                                        win,
                                        cx,
                                    );
                                });
                            }
                        }),
                );
            }
            let rp_copy = rel_path.clone();
            menu = menu
                .item(
                    PopupMenuItem::new("复制相对路径")
                        .icon(icon_copy().small())
                        .on_click(move |_, win, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(rp_copy.clone()));
                            win.push_notification(
                                (
                                    NotificationType::Success,
                                    format!("已复制文件路径：{rp_copy}"),
                                ),
                                cx,
                            );
                        }),
                )
                .separator();
            let abs_path = wt_root
                .as_ref()
                .map(|r| r.join(rel_path.replace('/', "\\")));
            attach_open_in_file_submenu(menu, abs_path, open_in_entries.clone(), window, cx)
        })
        .into_any_element()
    }
}

impl StandaloneDiffWindow {
    fn render_diff_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let snap = self.runtime.snapshot();
        let is_split = snap.settings.diff.layout == DiffDisplayPreference::Split;
        let wrap = snap.settings.diff.wrap;
        let active_path_opt = self.selected.as_ref().map(|s| s.path.clone());
        let active_path = active_path_opt.as_deref().unwrap_or("选择一个文件");
        let is_media = self.selected_media.is_some();
        let (adds, dels) = self
            .last_patch
            .as_ref()
            .filter(|(is_c, _, _)| !*is_c && !is_media)
            .map(|(_, _, raw)| count_patch_line_stats(raw))
            .unwrap_or((0, 0));
        let copy_path = active_path_opt.clone();
        let (app_sp, app_un, app_wr) = (
            self.app_entity.clone(),
            self.app_entity.clone(),
            self.app_entity.clone(),
        );
        let (ds_pv, ds_nx) = (self.diff_state.clone(), self.diff_state.clone());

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
                    .gap_1p5()
                    .min_w_0()
                    .flex_1()
                    .overflow_hidden()
                    .child(
                        flat_icon_button("sd-copy-path", CONTROL_H_COMPACT, false, cx)
                            .icon(icon_file_code().small())
                            .gn_disabled(copy_path.is_none())
                            .tooltip("复制文件路径")
                            .on_click(move |_, win, cx| {
                                if let Some(fp) = &copy_path {
                                    cx.write_to_clipboard(ClipboardItem::new_string(fp.clone()));
                                    win.push_notification(
                                        (
                                            NotificationType::Success,
                                            format!("已复制文件路径：{fp}"),
                                        ),
                                        cx,
                                    );
                                }
                            }),
                    )
                    .child(
                        selectable_text_line(
                            "sd-active-file-path",
                            active_path.to_string(),
                            if active_path_opt.is_some() {
                                p.text
                            } else {
                                p.muted
                            },
                        )
                        .test_support()
                        .text_xs()
                        .font_semibold(),
                    )
                    .when(
                        active_path_opt.is_some() && !is_media && (adds > 0 || dels > 0),
                        |el| {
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
                        },
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        if is_split {
                            style_rect_button(
                                Button::new("sd-mode-split").primary(),
                                CONTROL_H_COMPACT,
                                true,
                                1200.0,
                            )
                        } else {
                            flat_bordered_button(
                                "sd-mode-split",
                                CONTROL_H_COMPACT,
                                true,
                                1200.0,
                                cx,
                            )
                        }
                        .label("并排")
                        .on_click(move |_, _, cx| {
                            let _ = app_sp.update(cx, |a, cx| {
                                a.set_diff_layout_preference(DiffDisplayPreference::Split, cx);
                            });
                        }),
                    )
                    .child(
                        if !is_split {
                            style_rect_button(
                                Button::new("sd-mode-unified").primary(),
                                CONTROL_H_COMPACT,
                                true,
                                1200.0,
                            )
                        } else {
                            flat_bordered_button(
                                "sd-mode-unified",
                                CONTROL_H_COMPACT,
                                true,
                                1200.0,
                                cx,
                            )
                        }
                        .label("统一")
                        .on_click(move |_, _, cx| {
                            let _ = app_un.update(cx, |a, cx| {
                                a.set_diff_layout_preference(DiffDisplayPreference::Unified, cx);
                            });
                        }),
                    )
                    .child(
                        if wrap {
                            style_rect_button(
                                Button::new("sd-wrap").primary(),
                                CONTROL_H_COMPACT,
                                true,
                                1200.0,
                            )
                        } else {
                            flat_bordered_button("sd-wrap", CONTROL_H_COMPACT, true, 1200.0, cx)
                        }
                        .label("自动换行")
                        .on_click(move |_, _, cx| {
                            let _ = app_wr.update(cx, |a, cx| a.toggle_diff_soft_wrap(cx));
                        }),
                    )
                    .child(
                        flat_icon_button("sd-prev-hunk", CONTROL_H_COMPACT, false, cx)
                            .icon(Icon::new(IconName::ArrowUp).small())
                            .tooltip("上一处变更块")
                            .on_click(move |_, _, cx| {
                                ds_pv.update(cx, |d, cx| d.previous_change(cx));
                            }),
                    )
                    .child(
                        flat_icon_button("sd-next-hunk", CONTROL_H_COMPACT, false, cx)
                            .icon(Icon::new(IconName::ArrowDown).small())
                            .tooltip("下一处变更块")
                            .on_click(move |_, _, cx| {
                                ds_nx.update(cx, |d, cx| d.next_change(cx));
                            }),
                    )
                    .child(
                        flat_icon_button("sd-search", CONTROL_H_COMPACT, self.search_open, cx)
                            .icon(Icon::new(IconName::Search).small())
                            .tooltip("搜索当前 Diff (Ctrl+F)")
                            .on_click(cx.listener(|this, _, win, cx| {
                                if this.search_open {
                                    this.close_search(win, cx);
                                } else {
                                    this.open_search(win, cx);
                                }
                            })),
                    ),
            )
    }

    fn render_floating_search_popover(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let total = self.search_hits.len();
        let counter = if total == 0 {
            "0 / 0".to_string()
        } else {
            format!("{} / {total}", (self.search_active_ix + 1).min(total))
        };

        // 对齐 `primitives.css:815-899` `.gn-diff-search-popover`：内层 Input 无边框，仅外层容器单层 1px 描边
        let outer_border = if self.search_focused {
            p.diff_search_focus_border()
        } else {
            p.border
        };
        div()
            .id("sd-floating-search-popover")
            .test_support()
            .absolute()
            .top(px(12.))
            .right(px(12.))
            .w(px(344.))
            .min_h(px(32.))
            .px_1()
            .py_0p5()
            .rounded(px(8.))
            .bg(p.diff_search_popover_bg())
            .border_1()
            .border_color(outer_border)
            .flex()
            .items_center()
            .gap_0p5()
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let k = ev.keystroke.key.as_str();
                if k.eq_ignore_ascii_case("enter") {
                    this.move_search_hit(if ev.keystroke.modifiers.shift { -1 } else { 1 }, cx);
                } else if k.eq_ignore_ascii_case("escape") {
                    this.close_search(window, cx);
                }
            }))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.search_input)
                        .appearance(false)
                        .small()
                        .h(px(28.))
                        .cleanable(true)
                        .prefix(icon_search().with_size(px(14.))),
                ),
            )
            .child(
                div()
                    .min_w(px(36.))
                    .px_1()
                    .text_center()
                    .font_family("Cascadia Code")
                    .text_xs()
                    .text_color(if total > 0 { p.text_soft } else { p.muted })
                    .child(counter),
            )
            .child(
                flat_icon_button("sd-search-prev", CONTROL_H_COMPACT, false, cx)
                    .icon(Icon::new(IconName::ArrowUp).with_size(px(13.)))
                    .gn_disabled(total == 0)
                    .tooltip("上一处匹配 (Shift+Enter / Shift+F3)")
                    .on_click(cx.listener(|this, _, _, cx| this.move_search_hit(-1, cx))),
            )
            .child(
                flat_icon_button("sd-search-next", CONTROL_H_COMPACT, false, cx)
                    .icon(Icon::new(IconName::ArrowDown).with_size(px(13.)))
                    .gn_disabled(total == 0)
                    .tooltip("下一处匹配 (Enter / F3)")
                    .on_click(cx.listener(|this, _, _, cx| this.move_search_hit(1, cx))),
            )
            .child(
                flat_icon_button("sd-search-close", CONTROL_H_COMPACT, false, cx)
                    .icon(Icon::new(IconName::Close).with_size(px(13.)))
                    .tooltip("关闭搜索 (Esc)")
                    .on_click(cx.listener(|this, _, window, cx| this.close_search(window, cx))),
            )
    }

    fn render_diff_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = GitNestPalette::from_cx(cx);
        let snap = self.runtime.snapshot();
        let wrap = snap.settings.diff.wrap;

        if self.target_missing {
            return empty_state_block(
                Icon::new(IconName::TriangleAlert),
                "仓库或 Worktree 已不可用",
                "该仓库或 Worktree 已从当前 Workspace 状态中移除。",
                None,
                p,
            )
            .into_any_element();
        }
        let Some(sel) = &self.selected else {
            return empty_state_block(
                icon_file_code(),
                "工作区干净",
                "当前工作区没有可查看的本地变更。",
                None,
                p,
            )
            .into_any_element();
        };
        if let Some(err) = &self.diff_error {
            return empty_state_block(
                Icon::new(IconName::TriangleAlert),
                "Diff 读取失败",
                err.clone(),
                None,
                p,
            )
            .into_any_element();
        }
        if let Some(media) = &self.selected_media {
            let abs = PathBuf::from(media.temp_file_path.as_deref().unwrap_or_default());
            if media.kind == gitnest_core::MediaPreviewKind::Image {
                return div()
                    .id("sd-media-image-preview")
                    .test_support()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size_full()
                    .p_6()
                    .bg(p.canvas)
                    .child(
                        img(abs)
                            .max_w(px(640.))
                            .max_h(px(480.))
                            .object_fit(ObjectFit::Contain),
                    )
                    .into_any_element();
            }
            return empty_state_block(
                icon_file_code(),
                "媒体文件预览",
                media
                    .error_message
                    .clone()
                    .unwrap_or_else(|| format!("媒体文件：{}", sel.path)),
                None,
                p,
            )
            .into_any_element();
        }
        if self.diff_loading && self.last_patch.is_none() {
            return empty_state_block(
                Icon::new(IconName::LoaderCircle),
                "读取 Diff…",
                "正在读取所选文件内容。",
                None,
                p,
            )
            .into_any_element();
        }
        let ctx_expanded = self.diff_state.read(cx).context_lines().is_none();
        let default_ctx = snap.settings.diff.context_lines;
        let ds_ctx = self.diff_state.clone();
        let inner = div()
            .id("sd-diff-panel-body")
            .test_support()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(p.canvas)
            .child({
                let dw = Diff::new(&self.diff_state)
                    .size_full()
                    .line_number(true)
                    .syntax_highlight(true)
                    .header_visible(false)
                    .soft_wrap(wrap)
                    .change_indicator(DiffChangeIndicator::Signs);
                if let Some(ref sel) = self.selected {
                    let (orig, both_sides) = snap
                        .snapshots
                        .get(&self.target.key())
                        .and_then(|s| s.changes.iter().find(|c| c.path == sel.path))
                        .map(|c| (c.original_path.clone(), c.is_staged() && c.is_unstaged()))
                        .unwrap_or((None, false));
                    let b_ctx = crate::diff_blame::BlameLiveContext {
                        target: self.target.clone(),
                        source: crate::diff_blame::blame_source_for_section(sel.section),
                        explicit_file_path: Some(sel.path.clone()),
                        original_path: orig,
                        has_staged_and_unstaged: both_sides,
                        scope_key: format!(
                            "sd:{}:{:?}:{}",
                            self.target.key(),
                            sel.section,
                            sel.path
                        ),
                    };
                    let patch_opt = self
                        .last_patch
                        .as_ref()
                        .and_then(|(is_c, _, r)| (!*is_c).then_some(r.as_str()));
                    crate::diff_blame::render_diff_with_inline_blame(
                        "sd-diff-blame-wrap",
                        dw,
                        &self.diff_state,
                        &self.blame_ctrl,
                        b_ctx,
                        patch_opt,
                        wrap,
                        cx,
                    )
                } else {
                    dw.into_any_element()
                }
            })
            .when(self.search_open, |el| {
                el.child(self.render_floating_search_popover(cx))
            });

        inner
            .context_menu(move |menu: PopupMenu, _, _| {
                let ds = ds_ctx.clone();
                let label = if ctx_expanded {
                    "恢复精简"
                } else {
                    "展开全部上下文"
                };
                menu.min_w(px(MENU_SURFACE_WIDTH_PX))
                    .max_w(px(MENU_SURFACE_WIDTH_PX))
                    .item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                        ds.update(cx, |d, cx| {
                            let next = if d.context_lines().is_some() {
                                None
                            } else {
                                Some(default_ctx)
                            };
                            d.set_context_lines(next, cx);
                        });
                    }))
            })
            .into_any_element()
    }
}

impl StandaloneDiffWindow {
    fn render_statusbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let lang = self
            .selected
            .as_ref()
            .map_or("—", |s| language_label_for_path(&s.path));

        div()
            .id("sd-statusbar")
            .test_support()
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
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(lang)
                    .child("UTF-8")
                    .child("LF"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child("Ctrl F 搜索")
                    .child("Enter 下一匹配")
                    .child("Esc 关闭搜索"),
            )
    }
}

impl Render for StandaloneDiffWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);

        div()
            .id("standalone-diff-window-root")
            .test_support()
            .track_focus(&self.root_focus)
            .font_family("Segoe UI")
            .text_sm()
            .line_height(relative(1.5))
            .flex()
            .flex_col()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_titlebar(window, cx))
            .child(
                div()
                    .flex_1()
                    .size_full()
                    .overflow_hidden()
                    .bg(p.canvas)
                    .child(
                        h_resizable("sd-workspace-split")
                            .child(
                                resizable_panel()
                                    .size(px(268.))
                                    .size_range(px(210.)..px(440.))
                                    .child(self.render_file_sidebar(cx)),
                            )
                            .child(
                                resizable_panel().child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .size_full()
                                        .overflow_hidden()
                                        .bg(p.canvas)
                                        .child(self.render_diff_toolbar(cx))
                                        .child(
                                            div()
                                                .flex_1()
                                                .size_full()
                                                .overflow_hidden()
                                                .child(self.render_diff_body(cx)),
                                        ),
                                ),
                            ),
                    ),
            )
            .child(self.render_statusbar(cx))
    }
}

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

        // 对齐 `primitives.css:815-899` `.gn-diff-search-popover`：内层 Input 无边框，仅外层容器聚焦时 1px 高亮描边
        let outer_border = if self.diff_search_focused {
            p.diff_search_focus_border()
        } else {
            p.border
        };
        div()
            .id("diff-floating-search-popover")
            .test_support()
            .absolute()
            .top(px(12.))
            .right(px(12.))
            .w(px(344.))
            .min_h(px(32.))
            .px_1()
            .py_0p5()
            .rounded(px(8.))
            .bg(p.diff_search_popover_bg())
            .border_1()
            .border_color(outer_border)
            .flex()
            .items_center()
            .gap_0p5()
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
                div().flex_1().min_w_0().child(
                    Input::new(&self.changes_diff_filter_input)
                        .appearance(false)
                        .small()
                        .h(px(28.))
                        .cleanable(true)
                        .prefix(icon_search().with_size(px(14.))),
                ),
            )
            .child(
                div()
                    .min_w(px(36.))
                    .px_1()
                    .text_center()
                    .font_family("Cascadia Code")
                    .text_xs()
                    .text_color(if total > 0 { p.text_soft } else { p.muted })
                    .child(counter),
            )
            .child(
                flat_icon_button("diff-search-prev", CONTROL_H_COMPACT, false, cx)
                    .icon(Icon::new(IconName::ArrowUp).with_size(px(13.)))
                    .gn_disabled(total == 0)
                    .tooltip("上一处匹配 (Shift+Enter / Shift+F3)")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.move_diff_search_hit(-1, cx);
                    })),
            )
            .child(
                flat_icon_button("diff-search-next", CONTROL_H_COMPACT, false, cx)
                    .icon(Icon::new(IconName::ArrowDown).with_size(px(13.)))
                    .gn_disabled(total == 0)
                    .tooltip("下一处匹配 (Enter / F3)")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.move_diff_search_hit(1, cx);
                    })),
            )
            .child(
                flat_icon_button("diff-search-close", CONTROL_H_COMPACT, false, cx)
                    .icon(Icon::new(IconName::Close).with_size(px(13.)))
                    .tooltip("关闭搜索 (Esc)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_diff_search(window, cx);
                    })),
            )
    }

    /// 1:1 对齐旧版 `diff-viewer-window.ts` + `DiffViewerApp.tsx`：
    /// 打开真正的操作系统独立窗口 (`1320x820`, min `920x560`)，支持同键去重聚焦与不同文件多窗口并存
    pub fn open_standalone_diff_viewer(
        &mut self,
        target: RepositoryTarget,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entry = self.selected_change.clone().or_else(|| {
            self.runtime_snap
                .snapshots
                .get(&target.key())
                .and_then(|s| s.changes.first())
                .map(|c| SelectedChangeEntry {
                    path: c.path.clone(),
                    section: change_sec(c),
                })
        });
        let Some(entry) = entry else {
            return;
        };
        self.open_standalone_diff_window_for(target, entry, cx);
    }

    pub fn open_standalone_diff_window_for(
        &mut self,
        target: RepositoryTarget,
        entry: SelectedChangeEntry,
        cx: &mut Context<Self>,
    ) {
        self.standalone_diff_windows
            .retain(|_, h| h.update(cx, |_, _, _| {}).is_ok());

        let key = standalone_diff_window_key(&target, entry.section, &entry.path);
        if let Some(existing) = self.standalone_diff_windows.get(&key).copied()
            && existing
                .update(cx, |_, win, _| {
                    win.activate_window();
                    win.refresh();
                })
                .is_ok()
        {
            return;
        }
        if self.pending_standalone_diff_keys.contains(&key) {
            return;
        }
        self.pending_standalone_diff_keys.insert(key.clone());

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1320.), px(820.)),
                cx,
            ))),
            window_min_size: Some(size(px(920.), px(560.))),
            ..TitleBar::window_options()
        };
        let app_ent = cx.entity().clone();
        let rt = Arc::clone(&self.runtime);
        let key_in = key.clone();
        open_window(options, cx, move |win, cx| {
            let wh = win.window_handle();
            let app_for_view = app_ent.clone();
            let key_for_view = key_in.clone();
            let view = cx.new(|cx| {
                StandaloneDiffWindow::new(app_for_view, rt, key_for_view, target, entry, win, cx)
            });
            let _ = app_ent.update(cx, |app, cx| {
                app.pending_standalone_diff_keys.remove(&key_in);
                app.standalone_diff_windows.insert(key_in, wh);
                cx.notify();
            });
            view
        })
        .detach_and_log_err(cx);
    }
}

#[cfg(test)]
mod tests {
    use crate::diff_standalone::{language_label_for_path, standalone_diff_window_key};
    use gitnest_core::{RepositoryTarget, StagingSection};

    #[test]
    fn deduplicates_standalone_diff_window_keys_and_resolves_languages() {
        let t = RepositoryTarget {
            repository_id: "repo-alpha".into(),
            worktree_id: "wt-main".into(),
        };
        let k1 = standalone_diff_window_key(&t, StagingSection::Unstaged, "src\\lib.rs");
        let k2 = standalone_diff_window_key(&t, StagingSection::Unstaged, "src/lib.rs");
        let k3 = standalone_diff_window_key(&t, StagingSection::Staged, "src/lib.rs");
        let k4 = standalone_diff_window_key(&t, StagingSection::Unstaged, "README.md");

        assert_eq!(k1, k2);
        assert_ne!(k1, k3);
        assert_ne!(k1, k4);
        assert_eq!(language_label_for_path("crates/app/src/main.rs"), "Rust");
        assert_eq!(language_label_for_path("apps/web/index.tsx"), "TypeScript");
        assert_eq!(language_label_for_path("README.md"), "Markdown");
    }
}
