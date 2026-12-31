use crate::app::{CommitDraftState, GitNestApp, SelectedChangeEntry};
use crate::app_icons::{OpenInEntry, build_open_in_entries};
use crate::diff_blame::{
    BlameLiveContext, blame_source_for_section, render_diff_with_inline_blame,
};
use crate::icons::{
    icon_check, icon_close, icon_copy, icon_file_code, icon_history, icon_layers, icon_merge,
    icon_minus, icon_more, icon_plus, icon_sparkles, icon_undo,
};
use crate::menu_popover::{
    FILE_VIEW_MENU_WIDTH_PX, GnContextMenuExt as _, GnMenu as PopupMenu,
    GnMenuItem as PopupMenuItem, MENU_SURFACE_WIDTH_PX, attach_open_in_file_submenu,
    attach_open_in_raw_dir_submenu, gitnest_menu_popover, menu_item,
};
use crate::theme::GitNestPalette;
use crate::ui_primitives::{
    AppToastTone, CONTROL_H_COMPACT, GnButtonCursorExt as _, SCROLLBAR_SAFE_GUTTER_PX,
    empty_state_block, flat_bordered_button, flat_icon_button, gn_input_small, push_app_toast,
    selectable_text_line, start_ellipsis_path, style_rect_button,
};
use gitnest_core::{
    ChangedPath, CommitFileStat, ConflictDiffBasis, DiffDisplayPreference, DiffFileView,
    DiffMediaPreview, GitIgnoreScope, GitNestCommand, MAX_DIFF_COMMIT_PANEL_HEIGHT,
    MIN_DIFF_COMMIT_PANEL_HEIGHT, MediaPreviewKind, RepositoryFileBrowsingPreference,
    RepositoryStatusSnapshot, RepositoryTarget, StagingSection, StashAction, StashEntry,
    apply_tapd_keyword_to_commit_message, is_test_change_path,
};
use gitnest_runtime::{ConflictWholeFileSide, ExternalToolLauncher};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    Disableable as _, Icon, IconName, Sizable as _, StyledExt as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    diff::{
        Diff, DiffChangeIndicator, DiffFile, DiffLinePosition, DiffLineRange, DiffMode,
        DiffParseOptions, DiffSide,
    },
    input::Textarea,
    notification::NotificationType,
    resizable::{h_resizable, resizable_panel},
    scroll::ScrollableElement as _,
    tag::Tag,
    tooltip::Tooltip,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

pub const DIFF_CONTENT_SEARCH_MIN_CHARS: usize = 2;
pub const MAX_SAFE_DIFF_LINES: usize = 4_000;
pub const MAX_SAFE_DIFF_BYTES: usize = 512 * 1024;
pub const MAX_SYNTAX_HIGHLIGHT_LINE_LEN: usize = 1_000;
pub const VIRTUAL_CHANGES_NAV_THRESHOLD: usize = 80;

/// 后台安全解析 Unified Diff / 冲突文本：
/// 1. 超过 `MAX_SAFE_DIFF_LINES` 或 `MAX_SAFE_DIFF_BYTES` 且未手动解锁时，按干净行边界安全截断并启用 `truncated_hunks(true)`；
/// 2. 任意单行超过 `1,000` 字节（如 `.min.js` / 压缩 JSON）时自动降级纯文本高亮，杜绝 `syntect` 正则回溯阻塞。
pub(crate) fn parse_guarded_diff_files(
    path: &str,
    is_conflict: bool,
    raw: &str,
    force_full: bool,
) -> (Vec<DiffFile>, Option<(usize, usize)>) {
    let total_bytes = raw.len();
    let mut total_lines = 0usize;
    let mut max_line_len = 0usize;
    let mut cut_offset = total_bytes;
    let mut offset = 0usize;
    for chunk in raw.split_inclusive('\n') {
        total_lines += 1;
        let line_len = chunk.trim_end_matches(['\r', '\n']).len();
        if line_len > max_line_len {
            max_line_len = line_len;
        }
        let next_offset = offset + chunk.len();
        if cut_offset == total_bytes
            && (total_lines > MAX_SAFE_DIFF_LINES || next_offset > MAX_SAFE_DIFF_BYTES)
        {
            cut_offset = offset;
        }
        offset = next_offset;
    }

    if is_conflict {
        let mut files = DiffFile::parse_conflicts(path, raw)
            .map(|f| vec![f])
            .unwrap_or_else(|_| vec![DiffFile::unchanged(path, raw)]);
        if max_line_len > MAX_SYNTAX_HIGHLIGHT_LINE_LEN {
            files = files.into_iter().map(|f| f.with_language("text")).collect();
        }
        return (files, None);
    }

    let (mut files, truncated_meta) = if !force_full && cut_offset > 0 && cut_offset < total_bytes {
        let parsed = DiffFile::parse_with(
            &raw[..cut_offset],
            DiffParseOptions::new().truncated_hunks(true),
        )
        .unwrap_or_default();
        (parsed, Some((total_lines, total_bytes)))
    } else {
        (DiffFile::parse(raw).unwrap_or_default(), None)
    };
    if max_line_len > MAX_SYNTAX_HIGHLIGHT_LINE_LEN {
        files = files.into_iter().map(|f| f.with_language("text")).collect();
    }
    (files, truncated_meta)
}

/// 1:1 对齐旧版 `diff-workspace.css:225-252,455-484`：
/// 14×14 无框透明图标动作按钮（12px 图标，`color: var(--muted)` -> `:hover` `var(--text)`），阻断冒泡避免误触文件选中。
pub(crate) fn nav_inline_action_btn(
    id: impl Into<ElementId>,
    icon: Icon,
    tooltip_label: String,
    disabled: bool,
    p: GitNestPalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let tip_text = tooltip_label.clone();
    div()
        .id(id)
        .test_support()
        .role(Role::Button)
        .aria_label(tooltip_label)
        .w(px(16.))
        .h(px(16.))
        .rounded(px(4.))
        .flex()
        .items_center()
        .justify_center()
        .text_color(if disabled { p.text_disabled } else { p.muted })
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .when(disabled, |el| el.opacity(0.45).cursor_not_allowed())
        .when(!disabled, |el| {
            el.cursor_pointer()
                .hover(move |s| s.text_color(p.text))
                .on_click(move |ev, window, cx| {
                    cx.stop_propagation();
                    on_click(ev, window, cx);
                })
        })
        .tooltip(move |window, cx| Tooltip::new(tip_text.clone()).build(window, cx))
        .child(icon)
}

pub(crate) fn change_sec(c: &ChangedPath) -> StagingSection {
    if c.is_conflicted() {
        StagingSection::Conflicted
    } else if c.is_staged() {
        StagingSection::Staged
    } else if c.is_unstaged() {
        StagingSection::Unstaged
    } else {
        StagingSection::Untracked
    }
}

/// 1:1 对齐基线 `preferredPreservedDiffMode`：当选中文件仍在原分区有效时保持原分区，跨暂存/取消暂存移动时平滑切换至新分区而绝不跳到其他文件
pub(crate) fn preferred_preserved_section(
    c: &ChangedPath,
    prev_section: StagingSection,
) -> StagingSection {
    let supports_prev = match prev_section {
        StagingSection::Conflicted => c.is_conflicted(),
        StagingSection::Staged => c.is_staged(),
        StagingSection::Unstaged => c.is_unstaged(),
        StagingSection::Untracked => c.is_untracked(),
    };
    if supports_prev {
        prev_section
    } else {
        change_sec(c)
    }
}

fn change_status_badge(c: &ChangedPath, section: StagingSection) -> (&'static str, usize) {
    if section == StagingSection::Untracked || c.is_untracked() {
        return ("?", 3);
    }
    if section == StagingSection::Conflicted || c.is_conflicted() {
        return ("!", 4);
    }
    let ch = if section == StagingSection::Staged {
        c.index_status.chars().next().unwrap_or('M')
    } else {
        c.worktree_status.chars().next().unwrap_or('M')
    };
    match ch {
        'A' => ("A", 1),
        'D' => ("D", 2),
        'R' => ("R", 5),
        'C' => ("C", 5),
        _ => ("M", 0),
    }
}

fn matches_file_filter(c: &ChangedPath, section: StagingSection, q_lower: &str) -> bool {
    if q_lower.is_empty() {
        return true;
    }
    let (badge, _) = change_status_badge(c, section);
    let sec_label = match section {
        StagingSection::Conflicted => "冲突 conflicted",
        StagingSection::Staged => "已暂存 staged",
        StagingSection::Unstaged => "未暂存 unstaged",
        StagingSection::Untracked => "未跟踪 untracked",
    };
    c.path.to_lowercase().contains(q_lower)
        || c.original_path
            .as_ref()
            .is_some_and(|op| op.to_lowercase().contains(q_lower))
        || badge.to_lowercase() == q_lower
        || sec_label.contains(q_lower)
}

#[derive(Clone, Default)]
struct CompactDirNode {
    name: String,
    full_path: String,
    dirs: BTreeMap<String, CompactDirNode>,
    files: Vec<ChangedPath>,
}

#[derive(Clone)]
enum VirtualChangesNavItem {
    SectionHeader {
        title: &'static str,
        section: StagingSection,
        items: Arc<Vec<ChangedPath>>,
    },
    TreeDir {
        section: StagingSection,
        dir: Arc<CompactDirNode>,
        depth: usize,
        key: String,
        collapsed: bool,
    },
    FileRow {
        section: StagingSection,
        change: ChangedPath,
        depth: usize,
    },
}

impl CompactDirNode {
    fn total_files(&self) -> usize {
        self.files.len() + self.dirs.values().map(Self::total_files).sum::<usize>()
    }
    fn collect_files<'a>(&'a self, out: &mut Vec<&'a ChangedPath>) {
        for f in &self.files {
            out.push(f);
        }
        for sub in self.dirs.values() {
            sub.collect_files(out);
        }
    }
    fn compact(mut self) -> Self {
        let old_dirs = std::mem::take(&mut self.dirs);
        for (_, child) in old_dirs {
            let mut compacted = child.compact();
            while compacted.files.is_empty() && compacted.dirs.len() == 1 {
                let (_, grandchild) = compacted.dirs.into_iter().next().unwrap();
                compacted = CompactDirNode {
                    name: format!("{}/{}", compacted.name, grandchild.name),
                    full_path: grandchild.full_path,
                    dirs: grandchild.dirs,
                    files: grandchild.files,
                };
            }
            self.dirs.insert(compacted.name.clone(), compacted);
        }
        self
    }
}

fn build_compact_change_tree(items: &[ChangedPath]) -> CompactDirNode {
    let mut root = CompactDirNode::default();
    for item in items {
        let norm = item.path.replace('\\', "/");
        let parts: Vec<&str> = norm.split('/').filter(|s| !s.is_empty()).collect();
        if parts.len() <= 1 {
            root.files.push(item.clone());
            continue;
        }
        let mut cur = &mut root;
        let mut prefix = String::new();
        for seg in &parts[..parts.len() - 1] {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(seg);
            cur = cur
                .dirs
                .entry((*seg).to_string())
                .or_insert_with(|| CompactDirNode {
                    name: (*seg).to_string(),
                    full_path: prefix.clone(),
                    dirs: BTreeMap::new(),
                    files: Vec::new(),
                });
        }
        cur.files.push(item.clone());
    }
    root.compact()
}

fn collect_all_tree_dir_keys(
    section: StagingSection,
    node: &CompactDirNode,
    out: &mut Vec<String>,
) {
    for child in node.dirs.values() {
        out.push(format!("{section:?}:{}", child.full_path));
        collect_all_tree_dir_keys(section, child, out);
    }
}

impl GitNestApp {
    /// 1:1 对齐旧版 `RepositoryChanges.tsx` + `DiffWorkspace.tsx`
    pub fn render_changes_workbench(
        &self,
        target: &RepositoryTarget,
        snapshot: Option<&RepositoryStatusSnapshot>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let raw_q = self
            .changes_file_filter_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let filter_q = raw_q.to_lowercase();

        let pref = self.effective_file_browsing(&target.repository_id);
        let all_changes = snapshot.map(|s| s.changes.as_slice()).unwrap_or(&[]);
        let mut conflicted = Vec::new();
        let mut staged = Vec::new();
        let mut unstaged = Vec::new();
        let mut untracked = Vec::new();

        for c in all_changes {
            if c.is_conflicted() {
                if matches_file_filter(c, StagingSection::Conflicted, &filter_q)
                    || self.file_content_matches.contains_key(&format!(
                        "{:?}:{}",
                        StagingSection::Conflicted,
                        c.path
                    ))
                {
                    conflicted.push(c.clone());
                }
                continue;
            }
            if pref.hide_test_files && is_test_change_path(&c.path) {
                continue;
            }
            if c.is_staged()
                && (matches_file_filter(c, StagingSection::Staged, &filter_q)
                    || self.file_content_matches.contains_key(&format!(
                        "{:?}:{}",
                        StagingSection::Staged,
                        c.path
                    )))
            {
                staged.push(c.clone());
            }
            if c.is_unstaged()
                && (matches_file_filter(c, StagingSection::Unstaged, &filter_q)
                    || self.file_content_matches.contains_key(&format!(
                        "{:?}:{}",
                        StagingSection::Unstaged,
                        c.path
                    )))
            {
                unstaged.push(c.clone());
            }
            if c.is_untracked()
                && (matches_file_filter(c, StagingSection::Untracked, &filter_q)
                    || self.file_content_matches.contains_key(&format!(
                        "{:?}:{}",
                        StagingSection::Untracked,
                        c.path
                    )))
            {
                untracked.push(c.clone());
            }
        }

        let raw_total_changes = snapshot.map_or(0, |s| s.total_changes());
        let raw_staged_count = snapshot.map_or(0, |s| s.staged);
        let raw_unstaged_count = snapshot.map_or(0, |s| s.unstaged);
        let raw_untracked_count = snapshot.map_or(0, |s| s.untracked);
        let conflicted_count = snapshot.map_or(0, |s| s.conflicted);
        let raw_conflicted_paths: Vec<String> = all_changes
            .iter()
            .filter(|c| c.is_conflicted())
            .map(|c| c.path.clone())
            .collect();
        let workflow_opt = snapshot
            .map(|s| s.workflow.clone())
            .filter(|w| w.kind.is_active() || !raw_conflicted_paths.is_empty());

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(p.surface)
            .when_some(workflow_opt, |this, wf| {
                this.child(self.render_history_workflow_toolbar(
                    target,
                    &wf,
                    &raw_conflicted_paths,
                    cx,
                ))
            })
            .child(
                div().flex_1().w_full().overflow_hidden().child(
                    h_resizable("repo-changes-split")
                        .child(
                            resizable_panel()
                                .size(px(280.))
                                .size_range(px(248.)..px(436.))
                                .child(self.render_file_navigator_and_composer(
                                    target,
                                    snapshot.is_none(),
                                    raw_total_changes,
                                    raw_staged_count,
                                    raw_unstaged_count,
                                    raw_untracked_count,
                                    conflicted_count,
                                    &raw_q,
                                    &conflicted,
                                    &staged,
                                    &unstaged,
                                    &untracked,
                                    cx,
                                )),
                        )
                        .child(resizable_panel().child(if self.changes_stash_mode {
                            self.render_stash_browser_pane(target, cx)
                                .into_any_element()
                        } else {
                            self.render_native_diff_pane(target, raw_total_changes == 0, cx)
                                .into_any_element()
                        })),
                ),
            )
    }

    fn effective_file_browsing(&self, repo_id: &str) -> RepositoryFileBrowsingPreference {
        self.runtime_snap
            .settings
            .repository_file_browsing
            .get(repo_id)
            .cloned()
            .unwrap_or(RepositoryFileBrowsingPreference {
                file_view: self.runtime_snap.settings.diff.file_view,
                tree_directories_collapsed: self
                    .runtime_snap
                    .settings
                    .diff
                    .tree_directories_collapsed,
                hide_test_files: self.runtime_snap.settings.diff.hide_test_files,
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn render_file_navigator_and_composer(
        &self,
        target: &RepositoryTarget,
        snapshot_loading: bool,
        raw_total_changes: u32,
        raw_staged_count: u32,
        raw_unstaged_count: u32,
        raw_untracked_count: u32,
        conflicted_count: u32,
        raw_q: &str,
        conflicted: &[ChangedPath],
        staged: &[ChangedPath],
        unstaged: &[ChangedPath],
        untracked: &[ChangedPath],
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let pref = self.effective_file_browsing(&target.repository_id);
        let is_tree = pref.file_view == DiffFileView::Tree;
        let filtered_total = conflicted.len() + staged.len() + unstaged.len() + untracked.len();

        let mut all_dir_keys = Vec::new();
        if is_tree {
            for (sec, list) in [
                (StagingSection::Conflicted, conflicted),
                (StagingSection::Staged, staged),
                (StagingSection::Unstaged, unstaged),
                (StagingSection::Untracked, untracked),
            ] {
                if !list.is_empty() {
                    let tree = build_compact_change_tree(list);
                    collect_all_tree_dir_keys(sec, &tree, &mut all_dir_keys);
                }
            }
        }
        let can_toggle_dirs = is_tree && !all_dir_keys.is_empty();
        let has_expanded_dirs = can_toggle_dirs
            && all_dir_keys
                .iter()
                .any(|k| !self.is_tree_dir_collapsed(&pref, k));

        div()
            .id("changes-file-navigator-sidebar")
            .test_support()
            .flex()
            .flex_col()
            .size_full()
            .bg(p.surface)
            .border_r_1()
            .border_color(p.border_soft)
            .child(self.render_file_navigator_header(
                target,
                is_tree,
                pref.hide_test_files,
                can_toggle_dirs,
                has_expanded_dirs,
                all_dir_keys,
                cx,
            ))
            .child(if filtered_total > VIRTUAL_CHANGES_NAV_THRESHOLD {
                self.render_virtual_changes_navigator(
                    target,
                    [
                        ("冲突", StagingSection::Conflicted, conflicted.to_vec()),
                        ("已暂存", StagingSection::Staged, staged.to_vec()),
                        ("未暂存", StagingSection::Unstaged, unstaged.to_vec()),
                        ("未跟踪", StagingSection::Untracked, untracked.to_vec()),
                    ],
                    &pref,
                    cx,
                )
            } else {
                div()
                    .id("changes-file-navigator-scroll")
                    .test_support()
                    .flex_1()
                    .w_full()
                    .overflow_y_scrollbar()
                    .child(if snapshot_loading && raw_total_changes == 0 {
                        empty_state_block(
                            Icon::new(IconName::LoaderCircle),
                            "正在读取工作区变更…",
                            "正在同步当前工作区 Git 状态。",
                            None,
                            p,
                        )
                        .into_any_element()
                    } else if raw_total_changes == 0 {
                        empty_state_block(
                            Icon::new(IconName::Check),
                            "工作区干净",
                            "当前工作区没有可查看的本地变更。",
                            None,
                            p,
                        )
                        .into_any_element()
                    } else if !raw_q.is_empty() && filtered_total == 0 {
                        let msg = if raw_q.chars().count() < DIFF_CONTENT_SEARCH_MIN_CHARS {
                            format!(
                                "尝试文件名、目录或状态；输入至少 {} 个字符可搜索 Diff 内容。",
                                DIFF_CONTENT_SEARCH_MIN_CHARS
                            )
                        } else {
                            "尝试文件名、目录、状态或 Diff 代码内容。".to_string()
                        };
                        empty_state_block(
                            Icon::new(IconName::Search),
                            "没有匹配的变更",
                            msg,
                            None,
                            p,
                        )
                        .into_any_element()
                    } else if pref.hide_test_files && filtered_total == 0 {
                        empty_state_block(
                            Icon::new(IconName::EyeOff),
                            "已隐藏 test 变更文件",
                            "当前变更均为测试文件，可在右上角菜单切换为「查看 test 文件」。",
                            None,
                            p,
                        )
                        .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .w_full()
                            .py_1()
                            .pr(px(SCROLLBAR_SAFE_GUTTER_PX))
                            .when(!conflicted.is_empty(), |el| {
                                el.child(self.render_change_group(
                                    target,
                                    "冲突",
                                    StagingSection::Conflicted,
                                    conflicted,
                                    &pref,
                                    cx,
                                ))
                            })
                            .when(!staged.is_empty(), |el| {
                                el.child(self.render_change_group(
                                    target,
                                    "已暂存",
                                    StagingSection::Staged,
                                    staged,
                                    &pref,
                                    cx,
                                ))
                            })
                            .when(!unstaged.is_empty(), |el| {
                                el.child(self.render_change_group(
                                    target,
                                    "未暂存",
                                    StagingSection::Unstaged,
                                    unstaged,
                                    &pref,
                                    cx,
                                ))
                            })
                            .when(!untracked.is_empty(), |el| {
                                el.child(self.render_change_group(
                                    target,
                                    "未跟踪",
                                    StagingSection::Untracked,
                                    untracked,
                                    &pref,
                                    cx,
                                ))
                            })
                            .into_any_element()
                    })
                    .into_any_element()
            })
            .child(self.render_stash_toggle_bar(target, cx))
            .child(self.render_commit_composer(
                target,
                raw_staged_count,
                raw_unstaged_count,
                raw_untracked_count,
                conflicted_count,
                cx,
            ))
    }

    fn is_tree_dir_collapsed(&self, pref: &RepositoryFileBrowsingPreference, key: &str) -> bool {
        if pref.tree_directories_collapsed {
            !self.tree_collapsed_dirs.contains(key)
        } else {
            self.tree_collapsed_dirs.contains(key)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_file_navigator_header(
        &self,
        target: &RepositoryTarget,
        is_tree: bool,
        hide_test_files: bool,
        can_toggle_dirs: bool,
        has_expanded_dirs: bool,
        _all_dir_keys: Vec<String>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let repo_id_toggle = target.repository_id.clone();
        let repo_id_collapse = target.repository_id.clone();
        let target_hide_test = target.clone();
        let entity = cx.entity().clone();

        // 1:1 对齐旧版 `DiffFileNavigator.tsx:847-878` + `diff-workspace.css:16, 36-75`：48px 单行水平头部
        div()
            .h(px(48.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .pl_3()
            .pr_2()
            .border_b_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .font_semibold()
                    .text_color(p.text)
                    .child("变更文件"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div().flex_1().min_w_0().child(
                            gn_input_small(&self.changes_file_filter_input, cx)
                                .border_color(p.border_soft)
                                .text_xs()
                                .prefix(Icon::new(IconName::Search).with_size(px(14.)))
                                .cleanable(true),
                        ),
                    )
                    .child(
                        gitnest_menu_popover(
                            "changes-file-view-popover",
                            FILE_VIEW_MENU_WIDTH_PX,
                            Anchor::TopRight,
                            p,
                        )
                        .trigger(
                            flat_icon_button(
                                "btn-changes-file-view-menu",
                                CONTROL_H_COMPACT,
                                hide_test_files,
                                cx,
                            )
                            .icon(icon_more().with_size(px(14.)))
                            .tooltip(if hide_test_files {
                                "变更文件视图（已隐藏 test 文件）"
                            } else {
                                "变更文件视图"
                            }),
                        )
                        .content(move |_, _, cx| {
                            let pop = cx.weak_entity();
                            let mp = GitNestPalette::from_cx(cx);
                            let ent_view = entity.clone();
                            let rid_v = repo_id_toggle.clone();
                            let ent_fold = entity.clone();
                            let rid_f = repo_id_collapse.clone();
                            let ent_test = entity.clone();
                            let t_test = target_hide_test.clone();
                            let view_label = if is_tree {
                                "以列表形式查看"
                            } else {
                                "以树形式查看"
                            };
                            let fold_label = if has_expanded_dirs {
                                "收起目录"
                            } else {
                                "展开目录"
                            };
                            let test_label = if hide_test_files {
                                "查看 test 文件"
                            } else {
                                "不查看 test 文件"
                            };

                            div()
                                .flex()
                                .flex_col()
                                .w_full()
                                .child(menu_item(
                                    "menu-changes-toggle-tree",
                                    pop.clone(),
                                    Some(if is_tree {
                                        icon_file_code().small().into_any_element()
                                    } else {
                                        Icon::new(IconName::Folder).small().into_any_element()
                                    }),
                                    view_label,
                                    None,
                                    false,
                                    false,
                                    false,
                                    mp,
                                    move |_, cx| {
                                        ent_view.update(cx, |app, cx| {
                                            app.toggle_repo_file_view(&rid_v, cx);
                                        });
                                    },
                                ))
                                .child(menu_item(
                                    "menu-changes-toggle-dirs",
                                    pop.clone(),
                                    Some(
                                        Icon::new(if has_expanded_dirs {
                                            IconName::ChevronDown
                                        } else {
                                            IconName::ChevronRight
                                        })
                                        .small()
                                        .into_any_element(),
                                    ),
                                    fold_label,
                                    None,
                                    false,
                                    false,
                                    !can_toggle_dirs,
                                    mp,
                                    move |_, cx| {
                                        if can_toggle_dirs {
                                            ent_fold.update(cx, |app, cx| {
                                                app.set_repo_tree_collapsed(
                                                    &rid_f,
                                                    has_expanded_dirs,
                                                    cx,
                                                );
                                            });
                                        }
                                    },
                                ))
                                .child(menu_item(
                                    "menu-changes-toggle-hide-tests",
                                    pop,
                                    Some(
                                        Icon::new(if hide_test_files {
                                            IconName::Eye
                                        } else {
                                            IconName::EyeOff
                                        })
                                        .small()
                                        .into_any_element(),
                                    ),
                                    test_label,
                                    None,
                                    false,
                                    false,
                                    false,
                                    mp,
                                    move |win, cx| {
                                        ent_test.update(cx, |app, cx| {
                                            app.toggle_repo_hide_test_files(&t_test, win, cx);
                                        });
                                    },
                                ))
                        }),
                    ),
            )
    }

    fn render_stash_toggle_bar(
        &self,
        target: &RepositoryTarget,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let active = self.changes_stash_mode;
        let count = self.stashes.len();
        let t_load = target.clone();
        let first_ref = self.stashes.first().map(|s| s.stash_ref.clone());

        div()
            .px_2()
            .py_1p5()
            .border_t_1()
            .border_color(p.border_soft)
            .bg(p.surface)
            .child(
                div()
                    .id("btn-toggle-stash-browser")
                    .test_support()
                    .flex()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .h(px(CONTROL_H_COMPACT))
                    .px_2p5()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .bg(if active {
                        p.accent_soft
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .hover(move |s| {
                        s.bg(if active {
                            p.accent_soft
                        } else {
                            p.surface_hover
                        })
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.changes_stash_mode = !this.changes_stash_mode;
                        if this.changes_stash_mode {
                            this.diff_search_open = false;
                            let has_valid = this
                                .selected_stash_ref
                                .as_ref()
                                .is_some_and(|r| this.stashes.iter().any(|s| &s.stash_ref == r));
                            if !has_valid {
                                if let Some(r0) = first_ref.clone() {
                                    this.preview_stash_diff(t_load.clone(), r0, window, cx);
                                }
                            } else if let Some(cur) = this.selected_stash_ref.clone() {
                                this.preview_stash_diff(t_load.clone(), cur, window, cx);
                            }
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .font_medium()
                            .text_color(if active { p.accent } else { p.text })
                            .child(icon_layers().small())
                            .child("储藏的变更")
                            .child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded(px(999.))
                                    .bg(p.surface_2)
                                    .text_color(p.muted)
                                    .text_xs()
                                    .child(count.to_string()),
                            ),
                    )
                    .child(
                        Icon::new(if active {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .xsmall()
                        .text_color(p.muted),
                    ),
            )
    }

    fn render_change_group_header(
        &self,
        target: &RepositoryTarget,
        title: &'static str,
        section: StagingSection,
        items: &[ChangedPath],
        cx: &mut Context<Self>,
    ) -> Div {
        let p = GitNestPalette::from_cx(cx);
        let collapsed = self.diff_collapsed_sections.contains(&section);
        let (adds, dels, has_stats) = aggregate_section_line_stats(items, section);
        let count = items.len();
        let is_staged = section == StagingSection::Staged;
        let mutation_busy = self.commit_busy;
        let sec_grp = SharedString::from(format!("sec-grp-{section:?}"));

        let t_toggle = target.clone();
        let t_discard = target.clone();
        let group_items_toggle: Vec<String> = items.iter().map(|c| c.path.clone()).collect();
        let (group_tracked_discard, group_untracked_discard): (Vec<String>, Vec<String>) =
            if section == StagingSection::Untracked {
                (Vec::new(), items.iter().map(|c| c.path.clone()).collect())
            } else {
                (items.iter().map(|c| c.path.clone()).collect(), Vec::new())
            };

        div()
            .w_full()
            .group(sec_grp.clone())
            .flex()
            .items_center()
            .justify_between()
            .h(px(28.))
            .mx_1()
            .px_1p5()
            .rounded(px(6.))
            .hover(move |s| s.bg(p.surface_hover))
            .child(
                div()
                    .id(SharedString::from(format!("sec-hdr-{section:?}")))
                    .test_support()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .flex_1()
                    .min_w_0()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.diff_collapsed_sections.remove(&section) {
                            this.diff_collapsed_sections.insert(section);
                        }
                        cx.notify();
                    }))
                    .child(
                        Icon::new(if collapsed {
                            IconName::ChevronRight
                        } else {
                            IconName::ChevronDown
                        })
                        .with_size(px(12.))
                        .text_color(p.muted),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_semibold()
                            .text_color(p.muted)
                            .child(title),
                    )
                    .when(has_stats, |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .font_family("Cascadia Code")
                                .text_size(px(11.))
                                .child(div().text_color(p.green).child(format!("+{adds}")))
                                .child(div().text_color(p.red).child(format!("-{dels}"))),
                        )
                    }),
            )
            .child(
                // 对齐 `diff-workspace.css:187-252`：默认仅显示计数胶囊，悬停分组头时原位切换为 12px 批量操作按钮
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_end()
                    .min_w(px(36.))
                    .h(px(18.))
                    .flex_shrink_0()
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
                            .group_hover(sec_grp.clone(), |s| s.opacity(0.))
                            .child(count.to_string()),
                    )
                    .child(
                        div()
                            .absolute()
                            .right_0()
                            .top_0()
                            .bottom_0()
                            .flex()
                            .items_center()
                            .gap_1()
                            .opacity(0.)
                            .group_hover(sec_grp, |s| s.opacity(1.))
                            .when(!is_staged, |el| {
                                let tip = format!("放弃更改（{count} 个文件）");
                                el.child(nav_inline_action_btn(
                                    SharedString::from(format!("sec-discard-{section:?}")),
                                    icon_undo().with_size(px(12.)),
                                    tip,
                                    mutation_busy,
                                    p,
                                    cx.listener(move |this, _, window, cx| {
                                        this.open_discard_confirmation_dialog(
                                            t_discard.clone(),
                                            false,
                                            group_tracked_discard.clone(),
                                            group_untracked_discard.clone(),
                                            window,
                                            cx,
                                        );
                                    }),
                                ))
                            })
                            .child({
                                let tip = format!(
                                    "{}（{count} 个文件）",
                                    if is_staged { "取消暂存" } else { "暂存" }
                                );
                                let ic = if is_staged {
                                    icon_minus().with_size(px(12.))
                                } else {
                                    icon_plus().with_size(px(12.))
                                };
                                nav_inline_action_btn(
                                    SharedString::from(format!("sec-stage-toggle-{section:?}")),
                                    ic,
                                    tip,
                                    mutation_busy,
                                    p,
                                    cx.listener(move |this, _, window, cx| {
                                        if is_staged {
                                            this.unstage_directory_files(
                                                t_toggle.clone(),
                                                group_items_toggle.clone(),
                                                window,
                                                cx,
                                            );
                                        } else {
                                            this.stage_directory_files(
                                                t_toggle.clone(),
                                                group_items_toggle.clone(),
                                                window,
                                                cx,
                                            );
                                        }
                                    }),
                                )
                            }),
                    ),
            )
    }

    fn render_change_group(
        &self,
        target: &RepositoryTarget,
        title: &'static str,
        section: StagingSection,
        items: &[ChangedPath],
        pref: &RepositoryFileBrowsingPreference,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let collapsed = self.diff_collapsed_sections.contains(&section);
        div()
            .flex()
            .flex_col()
            .w_full()
            .mb_1()
            .child(self.render_change_group_header(target, title, section, items, cx))
            .when(!collapsed, |el| {
                if pref.file_view == DiffFileView::Tree {
                    let tree = build_compact_change_tree(items);
                    let mut rows: Vec<AnyElement> = Vec::new();
                    self.render_tree_change_group_rows(
                        target, section, &tree, 0, pref, &mut rows, cx,
                    );
                    el.child(div().flex().flex_col().w_full().children(rows))
                } else {
                    el.child(
                        div().flex().flex_col().w_full().children(
                            items
                                .iter()
                                .map(|c| self.render_single_change_row(target, c, section, 0, cx)),
                        ),
                    )
                }
            })
    }

    fn collect_tree_virtual_rows(
        &self,
        section: StagingSection,
        node: &CompactDirNode,
        depth: usize,
        pref: &RepositoryFileBrowsingPreference,
        out: &mut Vec<VirtualChangesNavItem>,
    ) {
        for dir in node.dirs.values() {
            let key = format!("{section:?}:{}", dir.full_path);
            let collapsed = self.is_tree_dir_collapsed(pref, &key);
            out.push(VirtualChangesNavItem::TreeDir {
                section,
                dir: Arc::new(dir.clone()),
                depth,
                key,
                collapsed,
            });
            if !collapsed {
                self.collect_tree_virtual_rows(section, dir, depth + 1, pref, out);
            }
        }
        for file in &node.files {
            out.push(VirtualChangesNavItem::FileRow {
                section,
                change: file.clone(),
                depth,
            });
        }
    }

    fn render_virtual_changes_navigator(
        &self,
        target: &RepositoryTarget,
        sections: [(&'static str, StagingSection, Vec<ChangedPath>); 4],
        pref: &RepositoryFileBrowsingPreference,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut flat = Vec::new();
        for (title, section, items) in sections {
            if items.is_empty() {
                continue;
            }
            let collapsed = self.diff_collapsed_sections.contains(&section);
            let items_arc = Arc::new(items);
            flat.push(VirtualChangesNavItem::SectionHeader {
                title,
                section,
                items: Arc::clone(&items_arc),
            });
            if !collapsed {
                if pref.file_view == DiffFileView::Tree {
                    let tree = build_compact_change_tree(&items_arc);
                    self.collect_tree_virtual_rows(section, &tree, 0, pref, &mut flat);
                } else {
                    for c in items_arc.iter() {
                        flat.push(VirtualChangesNavItem::FileRow {
                            section,
                            change: c.clone(),
                            depth: 0,
                        });
                    }
                }
            }
        }
        let total_rows = flat.len();
        let rows_arc = Arc::new(flat);
        let scroll_handle = self.changes_list_scroll_handle.clone();
        let entity = cx.entity().clone();
        let t_list = target.clone();

        div()
            .id("changes-file-navigator-scroll")
            .test_support()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .child(
                uniform_list(
                    "changes-nav-uniform-list",
                    total_rows,
                    move |range: std::ops::Range<usize>, _window, cx| {
                        range
                            .filter_map(|ix| {
                                let item = rows_arc.get(ix)?.clone();
                                Some(entity.update(cx, |app, cx| {
                                    let inner = match &item {
                                        VirtualChangesNavItem::SectionHeader {
                                            title,
                                            section,
                                            items,
                                        } => app
                                            .render_change_group_header(
                                                &t_list, title, *section, items, cx,
                                            )
                                            .into_any_element(),
                                        VirtualChangesNavItem::TreeDir {
                                            section,
                                            dir,
                                            depth,
                                            key,
                                            collapsed,
                                        } => app.render_single_tree_dir_row(
                                            &t_list, *section, dir, *depth, key, *collapsed, cx,
                                        ),
                                        VirtualChangesNavItem::FileRow {
                                            section,
                                            change,
                                            depth,
                                        } => app.render_single_change_row(
                                            &t_list, change, *section, *depth, cx,
                                        ),
                                    };
                                    div()
                                        .h(px(42.))
                                        .w_full()
                                        .pr(px(SCROLLBAR_SAFE_GUTTER_PX))
                                        .flex()
                                        .items_center()
                                        .child(inner)
                                        .into_any_element()
                                }))
                            })
                            .collect()
                    },
                )
                .size_full()
                .track_scroll(&scroll_handle),
            )
            .vertical_scrollbar(&scroll_handle)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_tree_change_group_rows(
        &self,
        target: &RepositoryTarget,
        section: StagingSection,
        node: &CompactDirNode,
        depth: usize,
        pref: &RepositoryFileBrowsingPreference,
        out: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
        for dir in node.dirs.values() {
            let key = format!("{section:?}:{}", dir.full_path);
            let collapsed = self.is_tree_dir_collapsed(pref, &key);
            out.push(
                self.render_single_tree_dir_row(target, section, dir, depth, &key, collapsed, cx),
            );
            if !collapsed {
                self.render_tree_change_group_rows(target, section, dir, depth + 1, pref, out, cx);
            }
        }
        for file in &node.files {
            out.push(
                self.render_single_change_row(target, file, section, depth, cx)
                    .into_any_element(),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_single_tree_dir_row(
        &self,
        target: &RepositoryTarget,
        section: StagingSection,
        dir: &CompactDirNode,
        depth: usize,
        key: &str,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = GitNestPalette::from_cx(cx);
        let total_cnt = dir.total_files();
        let file_count = (depth == 0).then_some(total_cnt);
        let key_click = key.to_string();
        let dir_grp = SharedString::from(format!("tree-dir-grp-{key}"));
        let full_rel_tip = dir.full_path.clone();
        let full_rel_copy = dir.full_path.clone();
        let is_staged = section == StagingSection::Staged;
        let is_conflicted = section == StagingSection::Conflicted;
        let mutation_busy = self.commit_busy;

        let mut desc_files = Vec::new();
        dir.collect_files(&mut desc_files);
        let dir_all_paths: Vec<String> = desc_files.iter().map(|c| c.path.clone()).collect();
        let mut dir_tracked = Vec::new();
        let mut dir_untracked = Vec::new();
        for c in &desc_files {
            if section == StagingSection::Untracked || c.is_untracked() {
                dir_untracked.push(c.path.clone());
            } else {
                dir_tracked.push(c.path.clone());
            }
        }
        let (t_disc, t_stg) = (target.clone(), target.clone());
        let wt_root = self
            .runtime_snap
            .workspace
            .find_worktree(&target.worktree_id)
            .map(|w| PathBuf::from(&w.path));
        let dir_abs = wt_root.map(|root| root.join(dir.full_path.replace('/', "\\")));
        let open_in_entries: Vec<OpenInEntry> = build_open_in_entries(&self.discovered_tools);

        div()
            .id(SharedString::from(format!("tree-dir-{key}")))
            .test_support()
            .group(dir_grp.clone())
            .relative()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .h(px(32.))
            .pl(px(12.0 + depth as f32 * 14.0))
            .pr_2p5()
            .cursor_pointer()
            .hover(move |s| s.bg(p.surface_hover))
            .tooltip(move |win, cx| Tooltip::new(full_rel_tip.clone()).build(win, cx))
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.tree_collapsed_dirs.remove(&key_click) {
                    this.tree_collapsed_dirs.insert(key_click.clone());
                }
                cx.notify();
            }))
            .context_menu(move |menu, window, cx| {
                let copy_rel = full_rel_copy.clone();
                let menu = menu
                    .min_w(px(MENU_SURFACE_WIDTH_PX))
                    .max_w(px(MENU_SURFACE_WIDTH_PX))
                    .item(
                        PopupMenuItem::new("复制目录路径")
                            .icon(icon_copy().small())
                            .on_click(move |_, win, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy_rel.clone()));
                                push_app_toast(
                                    win,
                                    cx,
                                    "目录路径已复制",
                                    copy_rel.clone(),
                                    AppToastTone::Success,
                                );
                            }),
                    )
                    .separator();
                attach_open_in_raw_dir_submenu(
                    menu,
                    dir_abs.clone(),
                    open_in_entries.clone(),
                    window,
                    cx,
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .flex_1()
                    .child(
                        Icon::new(if collapsed {
                            IconName::ChevronRight
                        } else {
                            IconName::ChevronDown
                        })
                        .with_size(px(13.))
                        .text_color(p.muted),
                    )
                    .child(
                        Icon::new(IconName::Folder)
                            .with_size(px(13.))
                            .text_color(p.accent),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(p.text)
                            .truncate()
                            .child(dir.name.clone()),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_end()
                    .min_w(px(36.))
                    .h(px(18.))
                    .flex_shrink_0()
                    .when_some(file_count, |el, cnt| {
                        el.child(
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
                                .when(!is_conflicted, |b| {
                                    b.group_hover(dir_grp.clone(), |s| s.opacity(0.))
                                })
                                .child(cnt.to_string()),
                        )
                    })
                    .when(!is_conflicted && total_cnt > 0, |el| {
                        el.child(
                            div()
                                .absolute()
                                .right_0()
                                .top_0()
                                .bottom_0()
                                .flex()
                                .items_center()
                                .gap_1()
                                .opacity(0.)
                                .group_hover(dir_grp, |s| s.opacity(1.))
                                .when(!is_staged, |act| {
                                    let tip = format!("放弃目录更改（{total_cnt} 个文件）");
                                    act.child(nav_inline_action_btn(
                                        SharedString::from(format!("dir-discard-{key}")),
                                        icon_undo().with_size(px(12.)),
                                        tip,
                                        mutation_busy,
                                        p,
                                        cx.listener(move |this, _, window, cx| {
                                            this.open_discard_confirmation_dialog(
                                                t_disc.clone(),
                                                false,
                                                dir_tracked.clone(),
                                                dir_untracked.clone(),
                                                window,
                                                cx,
                                            );
                                        }),
                                    ))
                                })
                                .child({
                                    let tip = format!(
                                        "{}（{total_cnt} 个文件）",
                                        if is_staged {
                                            "取消暂存目录"
                                        } else {
                                            "暂存目录"
                                        }
                                    );
                                    let ic = if is_staged {
                                        icon_minus().with_size(px(12.))
                                    } else {
                                        icon_plus().with_size(px(12.))
                                    };
                                    nav_inline_action_btn(
                                        SharedString::from(format!("dir-stage-{key}")),
                                        ic,
                                        tip,
                                        mutation_busy,
                                        p,
                                        cx.listener(move |this, _, window, cx| {
                                            if is_staged {
                                                this.unstage_directory_files(
                                                    t_stg.clone(),
                                                    dir_all_paths.clone(),
                                                    window,
                                                    cx,
                                                );
                                            } else {
                                                this.stage_directory_files(
                                                    t_stg.clone(),
                                                    dir_all_paths.clone(),
                                                    window,
                                                    cx,
                                                );
                                            }
                                        }),
                                    )
                                }),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_single_change_row(
        &self,
        target: &RepositoryTarget,
        change: &ChangedPath,
        section: StagingSection,
        depth: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = GitNestPalette::from_cx(cx);
        let is_selected = self
            .selected_change
            .as_ref()
            .is_some_and(|s| s.path == change.path && s.section == section);
        let norm_path = change.path.replace('\\', "/");
        let display_name = if depth > 0 {
            norm_path
                .rsplit('/')
                .next()
                .unwrap_or(norm_path.as_str())
                .to_string()
        } else {
            norm_path.clone()
        };
        let (badge, kind_ix) = change_status_badge(change, section);
        let badge_color = match kind_ix {
            1 => p.green,
            2 | 4 => p.red,
            3 => p.muted,
            5 => p.accent,
            _ => p.yellow,
        };
        let content_match = self
            .file_content_matches
            .get(&format!("{section:?}:{}", change.path))
            .cloned();
        let has_match = content_match.is_some();
        let stats = change.section_line_stats(section == StagingSection::Staged);
        let is_staged = section == StagingSection::Staged;
        let mutation_busy = self.commit_busy;
        let row_grp = SharedString::from(format!("chg-grp-{section:?}-{}", change.path));
        let sel_bg = p.diff_file_selected_bg();

        let t_sel = target.clone();
        let p_sel = change.path.clone();
        let q_for_match = self
            .changes_file_filter_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let t_stage = target.clone();
        let p_stage = change.path.clone();
        let t_disc = target.clone();
        let c_disc = change.clone();
        let full_path_tip = change.path.clone();
        let name_tip_id = SharedString::from(format!("chg-name-{section:?}-{}", change.path));

        let row = div()
            .id(SharedString::from(format!(
                "chg-row-{section:?}-{}",
                change.path
            )))
            .test_support()
            .relative()
            .group(row_grp.clone())
            .flex()
            .items_center()
            .w_full()
            .min_h(px(36.))
            .pl(px(12.0 + depth as f32 * 14.0))
            .pr_2()
            .py_1()
            .cursor_pointer()
            .border_l_2()
            .border_color(if is_selected {
                p.accent
            } else {
                gpui_kit::transparent_black()
            })
            .bg(if is_selected {
                sel_bg
            } else {
                gpui_kit::transparent_black()
            })
            .hover(move |s| s.bg(if is_selected { sel_bg } else { p.surface_hover }))
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.changes_stash_mode {
                    this.changes_stash_mode = false;
                }
                let sq = if has_match && !q_for_match.is_empty() {
                    Some(q_for_match.clone())
                } else {
                    None
                };
                this.select_change_file_with_search(
                    t_sel.clone(),
                    SelectedChangeEntry {
                        path: p_sel.clone(),
                        section,
                    },
                    sq,
                    window,
                    cx,
                );
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .min_w_0()
                    .flex_1()
                    .child(
                        start_ellipsis_path(display_name)
                            .id(name_tip_id)
                            .text_xs()
                            .font_medium()
                            .text_color(if is_selected { p.text } else { p.text_soft })
                            .tooltip(move |win, cx| {
                                Tooltip::new(full_path_tip.clone()).build(win, cx)
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap_1p5()
                            .text_xs()
                            .child(
                                div()
                                    .font_family("Cascadia Code")
                                    .font_semibold()
                                    .text_color(badge_color)
                                    .child(badge),
                            )
                            .when_some(content_match, |el, snippet| {
                                el.child(
                                    div()
                                        .max_w(px(150.))
                                        .truncate()
                                        .text_color(p.accent)
                                        .child(format!("匹配：{snippet}")),
                                )
                            })
                            .when_some(change.original_path.clone(), |el, orig| {
                                el.child(
                                    div()
                                        .max_w(px(150.))
                                        .truncate()
                                        .text_color(p.muted)
                                        .child(format!("原路径：{orig}")),
                                )
                            })
                            .when_some(stats, |el, (adds, dels)| {
                                el.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .font_family("Cascadia Code")
                                        .child(div().text_color(p.green).child(format!("+{adds}")))
                                        .child(div().text_color(p.red).child(format!("-{dels}"))),
                                )
                            }),
                    ),
            )
            .child(
                // 对齐 `DiffFileNavigator.tsx:1254-1367` + `diff-workspace.css:298-323,455-484`：
                // 所有文件行（含选中行）默认隐藏动作按钮，仅悬停该行时在右侧带行底色叠层显示 14×14 (12px 图标) 动作键
                div()
                    .absolute()
                    .right(px(8.))
                    .top_0()
                    .bottom_0()
                    .pl(px(16.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .bg(if is_selected { sel_bg } else { p.surface_hover })
                    .opacity(0.)
                    .group_hover(row_grp, |s| s.opacity(1.))
                    .when(!is_staged, |el| {
                        el.child(nav_inline_action_btn(
                            SharedString::from(format!("chg-discard-{section:?}-{}", change.path)),
                            icon_undo().with_size(px(12.)),
                            "放弃更改".to_string(),
                            mutation_busy,
                            p,
                            cx.listener(move |this, _, window, cx| {
                                let (trk, unt) = if section == StagingSection::Untracked
                                    || c_disc.is_untracked()
                                {
                                    (Vec::new(), vec![c_disc.path.clone()])
                                } else {
                                    (vec![c_disc.path.clone()], Vec::new())
                                };
                                this.open_discard_confirmation_dialog(
                                    t_disc.clone(),
                                    true,
                                    trk,
                                    unt,
                                    window,
                                    cx,
                                );
                            }),
                        ))
                    })
                    .child({
                        let ic = if is_staged {
                            icon_minus().with_size(px(12.))
                        } else {
                            icon_plus().with_size(px(12.))
                        };
                        let tip = if is_staged {
                            "取消暂存".to_string()
                        } else {
                            "暂存".to_string()
                        };
                        nav_inline_action_btn(
                            SharedString::from(format!("chg-stage-{section:?}-{}", change.path)),
                            ic,
                            tip,
                            mutation_busy,
                            p,
                            cx.listener(move |this, _, window, cx| {
                                if is_staged {
                                    this.unstage_single_file(
                                        t_stage.clone(),
                                        p_stage.clone(),
                                        window,
                                        cx,
                                    );
                                } else {
                                    this.stage_single_file(
                                        t_stage.clone(),
                                        p_stage.clone(),
                                        window,
                                        cx,
                                    );
                                }
                            }),
                        )
                    }),
            );

        self.attach_change_row_context_menu(row, target, change, section, cx)
    }

    fn attach_change_row_context_menu<
        E: InteractiveElement
            + Styled
            + crate::menu_popover::GnContextMenuExt
            + gpui_kit::Element
            + 'static,
    >(
        &self,
        el: E,
        target: &RepositoryTarget,
        change: &ChangedPath,
        section: StagingSection,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entity = cx.entity().clone();
        let t_base = target.clone();
        let rel_path = change.path.replace('\\', "/");
        let is_untracked = section == StagingSection::Untracked || change.is_untracked();
        let has_parent_dir = rel_path.contains('/');
        let file_name = rel_path.rsplit('/').next().unwrap_or(&rel_path);
        let has_ext = file_name
            .rfind('.')
            .is_some_and(|ix| ix > 0 && ix + 1 < file_name.len());
        let wt_root = self
            .runtime_snap
            .workspace
            .find_worktree(&target.worktree_id)
            .map(|w| PathBuf::from(&w.path));
        let open_in_entries: Vec<OpenInEntry> = build_open_in_entries(&self.discovered_tools);

        let is_conflicted = section == StagingSection::Conflicted || change.is_conflicted();
        el.context_menu(move |menu: PopupMenu, window, cx| {
            let mut menu = menu
                .min_w(px(MENU_SURFACE_WIDTH_PX))
                .max_w(px(MENU_SURFACE_WIDTH_PX));
            if is_conflicted {
                let (e_ours, t_ours, p_ours) = (entity.clone(), t_base.clone(), rel_path.clone());
                let (e_theirs, t_theirs, p_theirs) =
                    (entity.clone(), t_base.clone(), rel_path.clone());
                menu = menu
                    .item(
                        PopupMenuItem::new("采用当前分支整个文件 (Ours)")
                            .icon(icon_check().small())
                            .on_click(move |_, win, cx| {
                                e_ours.update(cx, |app, cx| {
                                    app.resolve_conflict_whole_file_action(
                                        t_ours.clone(),
                                        p_ours.clone(),
                                        ConflictWholeFileSide::Ours,
                                        win,
                                        cx,
                                    );
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new("采用传入分支整个文件 (Theirs)")
                            .icon(icon_merge().small())
                            .on_click(move |_, win, cx| {
                                e_theirs.update(cx, |app, cx| {
                                    app.resolve_conflict_whole_file_action(
                                        t_theirs.clone(),
                                        p_theirs.clone(),
                                        ConflictWholeFileSide::Theirs,
                                        win,
                                        cx,
                                    );
                                });
                            }),
                    )
                    .separator();
            }
            if !is_untracked {
                let ent_h = entity.clone();
                let t_h = t_base.clone();
                let p_h = rel_path.clone();
                menu = menu.item(
                    PopupMenuItem::new("文件历史")
                        .icon(icon_history().small())
                        .on_click(move |_, win, cx| {
                            ent_h.update(cx, |app, cx| {
                                app.open_changes_file_history_dialog(
                                    t_h.clone(),
                                    p_h.clone(),
                                    win,
                                    cx,
                                );
                            });
                        }),
                );
            } else {
                let ent_f = entity.clone();
                let t_f = t_base.clone();
                let p_f = rel_path.clone();
                menu = menu.item(
                    PopupMenuItem::new("忽略此文件")
                        .icon(IconName::EyeOff)
                        .on_click(move |_, win, cx| {
                            ent_f.update(cx, |app, cx| {
                                app.open_ignore_dialog_with_scope(
                                    t_f.clone(),
                                    p_f.clone(),
                                    GitIgnoreScope::ExactFile,
                                    win,
                                    cx,
                                );
                            });
                        }),
                );

                let ent_d = entity.clone();
                let t_d = t_base.clone();
                let p_d = rel_path.clone();
                let dir_item = PopupMenuItem::new("忽略所在目录")
                    .icon(IconName::Folder)
                    .disabled(!has_parent_dir)
                    .on_click(move |_, win, cx| {
                        if has_parent_dir {
                            ent_d.update(cx, |app, cx| {
                                app.open_ignore_dialog_with_scope(
                                    t_d.clone(),
                                    p_d.clone(),
                                    GitIgnoreScope::ParentDirectory,
                                    win,
                                    cx,
                                );
                            });
                        }
                    });
                menu = menu.item(dir_item);

                let ent_e = entity.clone();
                let t_e = t_base.clone();
                let p_e = rel_path.clone();
                let ext_item = PopupMenuItem::new("忽略同扩展名文件")
                    .icon(icon_file_code().small())
                    .disabled(!has_ext)
                    .on_click(move |_, win, cx| {
                        if has_ext {
                            ent_e.update(cx, |app, cx| {
                                app.open_ignore_dialog_with_scope(
                                    t_e.clone(),
                                    p_e.clone(),
                                    GitIgnoreScope::Extension,
                                    win,
                                    cx,
                                );
                            });
                        }
                    });
                menu = menu.item(ext_item);
            }

            let p_copy = rel_path.clone();
            menu = menu
                .item(
                    PopupMenuItem::new("复制相对路径")
                        .icon(icon_copy().small())
                        .on_click(move |_, win, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(p_copy.clone()));
                            push_app_toast(
                                win,
                                cx,
                                "文件路径已复制",
                                p_copy.clone(),
                                AppToastTone::Success,
                            );
                        }),
                )
                .separator();

            let abs_path = wt_root
                .as_ref()
                .map(|root| root.join(rel_path.replace('/', "\\")));
            attach_open_in_file_submenu(menu, abs_path, open_in_entries.clone(), window, cx)
        })
        .into_any_element()
    }

    fn render_stash_browser_pane(
        &self,
        target: &RepositoryTarget,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let pane = div()
            .id("repository-stash-browser")
            .test_support()
            .size_full()
            .bg(p.canvas)
            .child(
                h_resizable("repo-stash-browser-split")
                    .child(
                        resizable_panel()
                            .size(px(280.))
                            .size_range(px(220.)..px(420.))
                            .child(self.render_inline_stash_sidebar(target, cx)),
                    )
                    .child(
                        resizable_panel().child(self.render_inline_stash_detail_pane(target, cx)),
                    ),
            );
        self.attach_stash_context_menu(pane, target, None, cx)
    }

    fn render_inline_stash_sidebar(
        &self,
        target: &RepositoryTarget,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let t_reload = target.clone();
        let count = self.stashes.len();

        div()
            .id("repository-stash-list-pane")
            .test_support()
            .flex()
            .flex_col()
            .size_full()
            .bg(p.surface)
            .border_r_1()
            .border_color(p.border_soft)
            .child(
                div()
                    .h(px(40.))
                    .px_3()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(p.border_soft)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child("储藏列表"),
                            )
                            .child(
                                div()
                                    .px_1p5()
                                    .rounded(px(999.))
                                    .bg(p.surface_2)
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child(count.to_string()),
                            ),
                    )
                    .child(
                        flat_icon_button("btn-refresh-stashes", CONTROL_H_COMPACT, false, cx)
                            .icon(Icon::new(IconName::RefreshCw).small())
                            .tooltip("重新读取储藏列表")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.load_branches_and_stashes_async(t_reload.clone(), window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .id("repository-stash-list-scroll")
                    .test_support()
                    .flex_1()
                    .w_full()
                    .overflow_y_scrollbar()
                    .child(if self.stashes.is_empty() {
                        empty_state_block(
                            icon_layers(),
                            "没有储藏的变更",
                            "在储藏面板右键，创建储藏后会显示在这里。",
                            None,
                            p,
                        )
                        .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .w_full()
                            .pl_1p5()
                            .py_1p5()
                            .pr(px(SCROLLBAR_SAFE_GUTTER_PX))
                            .gap_1()
                            .children(self.stashes.iter().map(|stash| {
                                let selected = self.selected_stash_ref.as_deref()
                                    == Some(stash.stash_ref.as_str());
                                let t_sel = target.clone();
                                let sref = stash.stash_ref.clone();
                                let card = div()
                                    .id(SharedString::from(format!(
                                        "stash-row-{}",
                                        stash.stash_ref
                                    )))
                                    .test_support()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .w_full()
                                    .px_2p5()
                                    .py_2()
                                    .rounded(px(8.))
                                    .cursor_pointer()
                                    .border_l_2()
                                    .border_color(if selected {
                                        p.accent
                                    } else {
                                        gpui_kit::transparent_black()
                                    })
                                    .bg(if selected {
                                        p.accent_soft
                                    } else {
                                        gpui_kit::transparent_black()
                                    })
                                    .hover(move |s| {
                                        s.bg(if selected {
                                            p.accent_soft
                                        } else {
                                            p.surface_hover
                                        })
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.preview_stash_diff(
                                            t_sel.clone(),
                                            sref.clone(),
                                            window,
                                            cx,
                                        );
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .text_xs()
                                            .child(
                                                div()
                                                    .font_family("Cascadia Code")
                                                    .font_semibold()
                                                    .text_color(p.text)
                                                    .child(stash.stash_ref.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_color(p.muted)
                                                    .child(stash.authored_at.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(p.muted)
                                            .truncate()
                                            .child(stash.subject.clone()),
                                    );
                                self.attach_stash_context_menu(
                                    card,
                                    target,
                                    Some(stash.clone()),
                                    cx,
                                )
                            }))
                            .into_any_element()
                    }),
            )
    }

    fn render_inline_stash_detail_pane(
        &self,
        target: &RepositoryTarget,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        if self.stashes.is_empty() {
            return div()
                .size_full()
                .bg(p.canvas)
                .child(empty_state_block(
                    icon_layers(),
                    "没有储藏的变更",
                    "创建储藏后，它会显示在这里。",
                    None,
                    p,
                ))
                .into_any_element();
        }
        let selected_stash = self
            .selected_stash_ref
            .as_ref()
            .and_then(|r| self.stashes.iter().find(|s| &s.stash_ref == r));
        let Some(stash) = selected_stash else {
            return div()
                .size_full()
                .bg(p.canvas)
                .child(empty_state_block(
                    icon_layers(),
                    "选择一条储藏记录",
                    "从左侧选择一条储藏记录以查看其中的文件。",
                    None,
                    p,
                ))
                .into_any_element();
        };

        let filter_q = self
            .stash_file_filter_input
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let filtered_files: Vec<&CommitFileStat> = self
            .stash_files
            .iter()
            .filter(|f| filter_q.is_empty() || f.path.to_lowercase().contains(&filter_q))
            .collect();
        let total_adds: u32 = self.stash_files.iter().filter_map(|f| f.additions).sum();
        let total_dels: u32 = self.stash_files.iter().filter_map(|f| f.deletions).sum();
        let short_hash: String = stash.hash.chars().take(8).collect();

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(p.canvas)
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .bg(p.surface)
                    .border_b_1()
                    .border_color(p.border_soft)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_xs()
                                    .child(
                                        div()
                                            .font_semibold()
                                            .text_color(p.text)
                                            .child(stash.stash_ref.clone()),
                                    )
                                    .when(!short_hash.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .font_family("Cascadia Code")
                                                .text_color(p.muted)
                                                .child(short_hash),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(p.text)
                                    .truncate()
                                    .child(stash.subject.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child(stash.authored_at.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .text_color(p.muted)
                                    .child(format!("{} 个文件", self.stash_files.len())),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .font_family("Cascadia Code")
                                    .child(
                                        div().text_color(p.green).child(format!("+{total_adds}")),
                                    )
                                    .child(div().text_color(p.red).child(format!("-{total_dels}"))),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .bg(p.surface)
                    .border_b_1()
                    .border_color(p.border_soft)
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(p.text)
                            .child("文件"),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            gn_input_small(&self.stash_file_filter_input, cx)
                                .border_color(p.border_soft)
                                .text_xs()
                                .prefix(Icon::new(IconName::Search).with_size(px(14.)))
                                .cleanable(true),
                        ),
                    ),
            )
            .child(
                div()
                    .id("stash-files-scroll")
                    .test_support()
                    .max_h(px(180.))
                    .w_full()
                    .overflow_y_scrollbar()
                    .border_b_1()
                    .border_color(p.border_soft)
                    .bg(p.surface)
                    .child(if self.stash_files.is_empty() {
                        div()
                            .px_4()
                            .py_3()
                            .text_xs()
                            .text_color(p.muted)
                            .child("储藏内容为空 · Git 没有为这条储藏记录返回文件。")
                            .into_any_element()
                    } else if filtered_files.is_empty() {
                        div()
                            .px_4()
                            .py_3()
                            .text_xs()
                            .text_color(p.muted)
                            .child("没有匹配的文件 · 尝试输入文件名或目录。")
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .w_full()
                            .pr(px(SCROLLBAR_SAFE_GUTTER_PX))
                            .children(filtered_files.into_iter().map(|f| {
                                let norm = f.path.replace('\\', "/");
                                let (dir_part, name_part) = match norm.rsplit_once('/') {
                                    Some((d, n)) => (Some(d.to_string()), n.to_string()),
                                    None => (None, norm),
                                };
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .px_4()
                                    .py_1p5()
                                    .text_xs()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .min_w_0()
                                            .flex_1()
                                            .child(icon_file_code().small().text_color(p.muted))
                                            .child(
                                                div()
                                                    .font_medium()
                                                    .text_color(p.text)
                                                    .truncate()
                                                    .child(name_part),
                                            )
                                            .when_some(dir_part, |el, d| {
                                                el.child(
                                                    div().text_color(p.muted).truncate().child(d),
                                                )
                                            }),
                                    )
                                    .child(if f.binary {
                                        div().text_color(p.muted).child("二进制")
                                    } else {
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .font_family("Cascadia Code")
                                            .child(
                                                div().text_color(p.green).child(format!(
                                                    "+{}",
                                                    f.additions.unwrap_or(0)
                                                )),
                                            )
                                            .child(
                                                div().text_color(p.red).child(format!(
                                                    "-{}",
                                                    f.deletions.unwrap_or(0)
                                                )),
                                            )
                                    })
                            }))
                            .into_any_element()
                    }),
            )
            .child({
                let stash_ctx = BlameLiveContext {
                    target: target.clone(),
                    source: gitnest_core::DiffBlameSource::Revision {
                        commit_oid: stash.hash.clone(),
                    },
                    explicit_file_path: None,
                    original_path: None,
                    has_staged_and_unstaged: false,
                    scope_key: format!("stash:{}:{}", target.key(), stash.hash),
                };
                div()
                    .flex_1()
                    .size_full()
                    .overflow_hidden()
                    .child(render_diff_with_inline_blame(
                        "changes-stash-diff-blame-wrap",
                        Diff::new(&self.stash_diff_state)
                            .size_full()
                            .line_number(true)
                            .syntax_highlight(true)
                            .header_visible(true)
                            .change_indicator(DiffChangeIndicator::Signs),
                        &self.stash_diff_state,
                        &self.diff_blame.stash,
                        stash_ctx,
                        None,
                        false,
                        cx,
                    ))
            })
            .into_any_element()
    }

    fn attach_stash_context_menu<
        E: InteractiveElement
            + Styled
            + crate::menu_popover::GnContextMenuExt
            + gpui_kit::Element
            + 'static,
    >(
        &self,
        el: E,
        target: &RepositoryTarget,
        stash: Option<StashEntry>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entity = cx.entity().clone();
        let t_base = target.clone();
        let sel_path = self.selected_change.as_ref().map(|s| s.path.clone());

        el.context_menu(move |menu: PopupMenu, _, _| {
            let ent_c = entity.clone();
            let t_c = t_base.clone();
            let mut menu = menu
                .min_w(px(MENU_SURFACE_WIDTH_PX))
                .max_w(px(MENU_SURFACE_WIDTH_PX))
                .item(PopupMenuItem::new("创建储藏").on_click(move |_, win, cx| {
                    ent_c.update(cx, |app, cx| {
                        app.open_create_stash_dialog(t_c.clone(), win, cx);
                    });
                }));

            let ent_f = entity.clone();
            let t_f = t_base.clone();
            let sp = sel_path.clone();
            let has_sp = sp.is_some();
            menu = menu.item(
                PopupMenuItem::new("储藏当前文件")
                    .disabled(!has_sp)
                    .on_click(move |_, win, cx| {
                        if let Some(fp) = sp.clone() {
                            ent_f.update(cx, |app, cx| {
                                app.open_create_stash_dialog_with_path(
                                    t_f.clone(),
                                    Some(fp),
                                    win,
                                    cx,
                                );
                            });
                        }
                    }),
            );

            if let Some(st) = stash.clone() {
                let ent_a = entity.clone();
                let t_a = t_base.clone();
                let st_a = st.clone();
                let ent_d = entity.clone();
                let t_d = t_base.clone();
                let st_d = st.clone();
                let ent_p = entity.clone();
                let t_p = t_base.clone();
                let st_p = st;
                menu = menu
                    .separator()
                    .item(
                        PopupMenuItem::new("恢复")
                            .icon(Icon::new(IconName::Undo2).small())
                            .on_click(move |_, win, cx| {
                                ent_a.update(cx, |app, cx| {
                                    app.open_stash_action_dialog(
                                        t_a.clone(),
                                        st_a.clone(),
                                        StashAction::Apply,
                                        win,
                                        cx,
                                    );
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new("删除")
                            .icon(Icon::new(IconName::TriangleAlert).small())
                            .on_click(move |_, win, cx| {
                                ent_d.update(cx, |app, cx| {
                                    app.open_stash_action_dialog(
                                        t_d.clone(),
                                        st_d.clone(),
                                        StashAction::Drop,
                                        win,
                                        cx,
                                    );
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new("恢复并删除")
                            .icon(Icon::new(IconName::ArrowDown).small())
                            .on_click(move |_, win, cx| {
                                ent_p.update(cx, |app, cx| {
                                    app.open_stash_action_dialog(
                                        t_p.clone(),
                                        st_p.clone(),
                                        StashAction::Pop,
                                        win,
                                        cx,
                                    );
                                });
                            }),
                    );
            }
            menu
        })
        .into_any_element()
    }

    fn render_commit_composer(
        &self,
        target: &RepositoryTarget,
        raw_staged_count: u32,
        raw_unstaged_count: u32,
        raw_untracked_count: u32,
        conflicted_count: u32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let panel_h = self
            .runtime_snap
            .settings
            .diff
            .commit_panel_height
            .clamp(MIN_DIFF_COMMIT_PANEL_HEIGHT, MAX_DIFF_COMMIT_PANEL_HEIGHT);
        let msg = self.composed_commit_message(cx);
        let subject_non_empty = msg
            .lines()
            .next()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        let has_changes = raw_staged_count + raw_unstaged_count + raw_untracked_count > 0;
        let can_commit =
            has_changes && conflicted_count == 0 && subject_non_empty && !self.commit_busy;

        let ai_cfg = &self.runtime_snap.settings.ai;
        let ai_configured = ai_cfg.api_key_credential_ref.is_some()
            && !ai_cfg.api_url.trim().is_empty()
            && !ai_cfg.model.trim().is_empty()
            && !ai_cfg.prompt.trim().is_empty();
        let ai_disabled = !self.ai_generating
            && (!ai_cfg.enabled || !has_changes || !ai_configured || self.commit_busy);
        let ai_tip = if self.ai_generating {
            "点击取消 AI 提交信息生成"
        } else if !ai_cfg.enabled {
            "请先在设置中启用 AI 提交信息"
        } else if !has_changes {
            "没有可提交的变更"
        } else if !ai_configured {
            "请先在设置中完成 AI 提交信息配置"
        } else {
            "根据当前提交范围流式生成提交信息"
        };

        let submit_label = if self.commit_busy {
            "提交中…"
        } else if raw_staged_count > 0 {
            "提交已暂存变更"
        } else {
            "提交全部变更"
        };

        let (pill_bg, pill_fg, pill_text) = if conflicted_count > 0 {
            (
                p.red.opacity(0.14),
                p.red,
                format!("{conflicted_count} 个冲突"),
            )
        } else if raw_staged_count > 0 {
            (
                p.green.opacity(0.14),
                p.green,
                format!("{raw_staged_count} 个已暂存"),
            )
        } else {
            (p.surface_2, p.muted, format!("{raw_staged_count} 个已暂存"))
        };

        let t_ai = target.clone();
        let t_sub = target.clone();

        div()
            .id("changes-commit-composer")
            .test_support()
            .flex()
            .flex_col()
            .w_full()
            .h(px(panel_h as f32))
            .flex_shrink_0()
            .border_t_1()
            .border_color(p.border_soft)
            .bg(p.surface)
            .child(
                div()
                    .id("commit-panel-resizer")
                    .test_support()
                    .w_full()
                    .h(px(8.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_ns_resize()
                    .aria_label("调整提交区域高度")
                    .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                        match ev.keystroke.key.as_str() {
                            "up" => this.adjust_commit_panel_height(8, cx),
                            "down" => this.adjust_commit_panel_height(-8, cx),
                            "pageup" => this.adjust_commit_panel_height(40, cx),
                            "pagedown" => this.adjust_commit_panel_height(-40, cx),
                            "home" => {
                                this.set_commit_panel_height(MIN_DIFF_COMMIT_PANEL_HEIGHT, cx)
                            }
                            "end" => this.set_commit_panel_height(MAX_DIFF_COMMIT_PANEL_HEIGHT, cx),
                            _ => {}
                        }
                    }))
                    .child(div().w(px(32.)).h(px(3.)).rounded(px(999.)).bg(p.border)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .pb_1p5()
                    .child(
                        Checkbox::new("chk-push-after-commit")
                            .checked(self.push_after_commit)
                            .disabled(self.commit_busy)
                            .label("推送到远程")
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                this.push_after_commit = *checked;
                                this.save_current_commit_draft(cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded(px(999.))
                            .bg(pill_bg)
                            .text_xs()
                            .font_medium()
                            .text_color(pill_fg)
                            .child(pill_text),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap_2()
                    .px_3()
                    .pb_2p5()
                    .child(
                        div().flex_1().min_h_0().w_full().child(
                            Textarea::new(&self.commit_body_input)
                                .size_full()
                                .disabled(self.commit_busy),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .w_full()
                            .flex_shrink_0()
                            .child(
                                flat_bordered_button(
                                    "btn-ai-commit-msg",
                                    CONTROL_H_COMPACT,
                                    false,
                                    1200.0,
                                    cx,
                                )
                                .w(px(CONTROL_H_COMPACT))
                                .icon(if self.ai_generating {
                                    icon_close().small()
                                } else {
                                    icon_sparkles().small()
                                })
                                .gn_disabled(ai_disabled)
                                .tooltip(ai_tip)
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        if this.ai_generating {
                                            this.cancel_ai_commit_generation(window, cx);
                                        } else {
                                            this.generate_ai_commit_message(
                                                t_ai.clone(),
                                                window,
                                                cx,
                                            );
                                        }
                                    },
                                )),
                            )
                            .child(
                                div().flex_1().child(
                                    style_rect_button(
                                        Button::new("btn-submit-commit").primary(),
                                        CONTROL_H_COMPACT,
                                        true,
                                        1200.0,
                                    )
                                    .w_full()
                                    .icon(
                                        Icon::new(if self.commit_busy {
                                            IconName::LoaderCircle
                                        } else {
                                            IconName::Check
                                        })
                                        .small(),
                                    )
                                    .gn_disabled(!can_commit)
                                    .label(submit_label)
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.submit_commit(t_sub.clone(), window, cx);
                                        },
                                    )),
                                ),
                            ),
                    ),
            )
    }

    fn render_native_diff_pane(
        &self,
        target: &RepositoryTarget,
        is_workspace_clean: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let ctx_expanded = self.diff_state.read(cx).context_lines().is_none();
        let active_path_opt = self.selected_change.as_ref().map(|s| s.path.clone());
        let active_path = active_path_opt.as_deref().unwrap_or("选择一个文件");
        let is_media = self.selected_media_preview.is_some();
        let (adds, dels) = self
            .last_diff_patch
            .as_ref()
            .filter(|(is_c, _, _)| !*is_c && !is_media)
            .map(|(_, _, raw)| count_patch_line_stats(raw))
            .unwrap_or((0, 0));

        let conflict_header_meta = self.selected_change.as_ref().and_then(|sel| {
            if sel.section != StagingSection::Conflicted {
                return None;
            }
            let (markers, basis) = self
                .conflict_diff_meta
                .as_ref()
                .filter(|(p, _, _)| p == &sel.path)
                .map_or((0, ConflictDiffBasis::WorkingVsOurs), |(_, m, b)| (*m, *b));
            Some((sel.path.clone(), markers, basis))
        });

        let t_resolve = target.clone();
        let t_standalone = target.clone();
        let copy_path = active_path_opt.clone();
        let entity_ctx = cx.entity().clone();
        let can_expand_ctx = active_path_opt.is_some()
            && !is_media
            && self.last_diff_patch.as_ref().is_some_and(|(_, _, raw)| {
                !raw.trim().is_empty()
                    && !raw.contains("Binary files ")
                    && !raw.contains("GIT binary patch")
                    && raw.lines().count() <= 4000
            });

        let body = div()
            .id("changes-diff-panel-body")
            .test_support()
            .relative()
            .flex_1()
            .size_full()
            .overflow_hidden()
            .bg(p.canvas)
            .child(self.render_diff_body_element(target, is_workspace_clean, cx))
            .when(self.diff_search_open && !is_media, |el| {
                el.child(self.render_floating_diff_search_popover(cx))
            });

        let body_with_menu = if can_expand_ctx {
            body.context_menu(move |menu: PopupMenu, _, _| {
                let ent = entity_ctx.clone();
                let label = if ctx_expanded {
                    "恢复精简"
                } else {
                    "展开全部上下文"
                };
                menu.min_w(px(MENU_SURFACE_WIDTH_PX))
                    .max_w(px(MENU_SURFACE_WIDTH_PX))
                    .item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                        ent.update(cx, |app, cx| {
                            app.diff_state.update(cx, |d, cx| {
                                let next = if d.context_lines().is_some() {
                                    None
                                } else {
                                    Some(app.runtime_snap.settings.diff.context_lines)
                                };
                                d.set_context_lines(next, cx);
                            });
                        });
                    }))
            })
            .into_any_element()
        } else {
            body.into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(p.canvas)
            .child(
                div()
                    .h(px(40.))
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
                                flat_icon_button(
                                    "diff-copy-file-path",
                                    CONTROL_H_COMPACT,
                                    false,
                                    cx,
                                )
                                .icon(icon_file_code().small())
                                .gn_disabled(copy_path.is_none())
                                .tooltip("复制文件路径")
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        if let Some(fp) = &copy_path {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                fp.clone(),
                                            ));
                                            this.diff_path_copied = true;
                                            window.push_notification(
                                                (NotificationType::Success, "文件路径已复制"),
                                                cx,
                                            );
                                            cx.notify();
                                        }
                                    },
                                )),
                            )
                            .child(
                                selectable_text_line(
                                    "diff-active-file-path",
                                    active_path.to_string(),
                                    if active_path_opt.is_some() {
                                        p.text
                                    } else {
                                        p.muted
                                    },
                                )
                                .text_xs()
                                .font_semibold(),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .flex_shrink_0()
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
                                            .child(
                                                div()
                                                    .font_semibold()
                                                    .text_color(p.green)
                                                    .child(format!("+{adds}")),
                                            )
                                            .child(
                                                div().text_color(p.red).child(format!("-{dels}")),
                                            ),
                                    )
                                },
                            )
                            .when_some(conflict_header_meta, |el, (path, markers, basis)| {
                                el.child(self.render_conflict_header_controls(
                                    &t_resolve, &path, markers, basis, cx,
                                ))
                            })
                            .child(
                                flat_icon_button(
                                    "diff-open-standalone",
                                    CONTROL_H_COMPACT,
                                    false,
                                    cx,
                                )
                                .icon(Icon::new(IconName::ExternalLink).small())
                                .gn_disabled(active_path_opt.is_none())
                                .tooltip("在独立窗口中打开完整 Diff 查看器")
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.open_standalone_diff_viewer(
                                            t_standalone.clone(),
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                            ),
                    ),
            )
            .child(body_with_menu)
    }

    fn render_conflict_header_controls(
        &self,
        target: &RepositoryTarget,
        path: &str,
        marker_count: usize,
        basis: ConflictDiffBasis,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = GitNestPalette::from_cx(cx);
        let (badge_txt, is_unresolved) = if marker_count > 0 {
            (format!("{marker_count} 处冲突标记"), true)
        } else if basis == ConflictDiffBasis::OursVsTheirs {
            ("无冲突标记 · 当前 vs 传入".to_string(), false)
        } else {
            ("冲突标记已清理".to_string(), false)
        };
        let (t_ours, p_ours) = (target.clone(), path.to_string());
        let (t_theirs, p_theirs) = (target.clone(), path.to_string());
        let (t_mark, p_mark) = (target.clone(), path.to_string());
        let badge = if is_unresolved {
            Tag::danger().small().child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(icon_merge().xsmall())
                    .child(badge_txt),
            )
        } else {
            Tag::new()
                .small()
                .bg(p.surface_2)
                .text_color(p.text_soft)
                .border_color(p.border_soft)
                .child(badge_txt)
        };
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .child(badge)
            .child(
                flat_bordered_button("btn-conflict-ours", CONTROL_H_COMPACT, true, 1200.0, cx)
                    .label("采用当前")
                    .tooltip("整文件采用当前分支版本 (Ours) 并标记为已解决")
                    .on_click(cx.listener(move |this, _, win, cx| {
                        this.resolve_conflict_whole_file_action(
                            t_ours.clone(),
                            p_ours.clone(),
                            ConflictWholeFileSide::Ours,
                            win,
                            cx,
                        );
                    })),
            )
            .child(
                flat_bordered_button("btn-conflict-theirs", CONTROL_H_COMPACT, true, 1200.0, cx)
                    .label("采用传入")
                    .tooltip("整文件采用传入分支版本 (Theirs) 并标记为已解决")
                    .on_click(cx.listener(move |this, _, win, cx| {
                        this.resolve_conflict_whole_file_action(
                            t_theirs.clone(),
                            p_theirs.clone(),
                            ConflictWholeFileSide::Theirs,
                            win,
                            cx,
                        );
                    })),
            )
            .child(
                style_rect_button(
                    Button::new("btn-conflict-mark-resolved").primary(),
                    CONTROL_H_COMPACT,
                    true,
                    1200.0,
                )
                .icon(IconName::Check)
                .label("标记已解决")
                .gn_disabled(is_unresolved)
                .tooltip(if is_unresolved {
                    "文件内仍存在冲突标记，请先在编辑器中清理或点击「采用当前 / 采用传入」"
                } else {
                    "将当前工作区文件标记为冲突已解决"
                })
                .on_click(cx.listener(move |this, _, win, cx| {
                    this.execute_workflow_command_direct(
                        t_mark.clone(),
                        GitNestCommand::MarkConflictsResolved {
                            target: t_mark.clone(),
                            paths: vec![p_mark.clone()],
                        },
                        win,
                        cx,
                    );
                })),
            )
            .into_any_element()
    }

    fn render_diff_body_element(
        &self,
        target: &RepositoryTarget,
        is_workspace_clean: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = GitNestPalette::from_cx(cx);
        if is_workspace_clean {
            return empty_state_block(
                Icon::new(IconName::Check),
                "工作区干净",
                "没有 staged、unstaged、untracked 或冲突文件。",
                None,
                p,
            )
            .into_any_element();
        }
        if let Some(err) = &self.diff_load_error {
            let t_retry = target.clone();
            let sel_retry = self.selected_change.clone();
            let btn =
                flat_bordered_button("btn-retry-diff-load", CONTROL_H_COMPACT, true, 1200.0, cx)
                    .label("重试")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(sel) = sel_retry.clone() {
                            this.select_change_file(t_retry.clone(), sel, window, cx);
                        } else {
                            this.auto_select_first_change(&t_retry, window, cx);
                        }
                    }))
                    .into_any_element();
            return empty_state_block(
                Icon::new(IconName::TriangleAlert),
                "工作区变更暂时不可用",
                err.clone(),
                Some(btn),
                p,
            )
            .into_any_element();
        }
        if self.diff_change_removed {
            return empty_state_block(
                Icon::new(IconName::Eye),
                "状态已更新",
                "该变更在重新读取仓库状态后已不存在。",
                None,
                p,
            )
            .into_any_element();
        }
        if let Some(media) = &self.selected_media_preview {
            let mp = self
                .selected_change
                .as_ref()
                .map_or("", |s| s.path.as_str());
            return self.render_media_preview_card(media, mp, p);
        }
        if self.diff_loading && self.last_diff_patch.is_none() {
            return empty_state_block(
                Icon::new(IconName::LoaderCircle),
                "读取 Diff…",
                "正在读取所选文件内容。",
                None,
                p,
            )
            .into_any_element();
        }
        let Some(sel) = &self.selected_change else {
            return empty_state_block(
                Icon::new(IconName::Eye),
                "只展示 Git 状态",
                "当前仅显示 Git 状态；文件内容按需读取，并受输出大小上限保护。",
                None,
                p,
            )
            .into_any_element();
        };
        if let Some((is_conflict, patch_owner, raw)) = &self.last_diff_patch {
            if !*is_conflict && (raw.contains("Binary files ") || raw.contains("GIT binary patch"))
            {
                return empty_state_block(
                    icon_file_code(),
                    "二进制文件",
                    "二进制文件不在 Renderer 中加载内容。",
                    None,
                    p,
                )
                .into_any_element();
            }
            if !*is_conflict && raw.trim().is_empty() && sel.section != StagingSection::Untracked {
                return empty_state_block(
                    icon_file_code(),
                    "没有文本内容差异",
                    "状态已重新读取；该文件可能只存在行尾或索引元数据变化。",
                    None,
                    p,
                )
                .into_any_element();
            }
            let trunc_meta = self.diff_truncated_meta;
            return div()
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
                                "Diff 输出较大（共 {tot_lines} 行 · {kb} KB），已按 {MAX_SAFE_DIFF_LINES} 行安全上限截断展示。"
                            ))
                            .child(
                                flat_bordered_button(
                                    "btn-unlock-full-diff",
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                    cx,
                                )
                                .label("加载完整 Diff")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.unlock_full_diff_for_current_file(window, cx);
                                })),
                            ),
                    )
                })
                .child(
                    div().flex_1().size_full().overflow_hidden().child({
                        let (orig_path, both_sides) = self
                            .runtime_snap
                            .snapshots
                            .get(&target.key())
                            .and_then(|s| s.changes.iter().find(|c| c.path == sel.path))
                            .map(|c| (c.original_path.clone(), c.is_staged() && c.is_unstaged()))
                            .unwrap_or((None, false));
                        let main_ctx = BlameLiveContext {
                            target: target.clone(),
                            source: blame_source_for_section(sel.section),
                            explicit_file_path: Some(sel.path.clone()),
                            original_path: orig_path,
                            has_staged_and_unstaged: both_sides,
                            scope_key: format!("work:{}:{:?}:{}", target.key(), sel.section, sel.path),
                        };
                        let patch_opt = (!*is_conflict && patch_owner == &sel.path).then_some(raw.as_str());
                        render_diff_with_inline_blame(
                            "changes-main-diff-blame-wrap",
                            Diff::new(&self.diff_state)
                                .size_full()
                                .line_number(true)
                                .syntax_highlight(true)
                                .header_visible(false)
                                .soft_wrap(false)
                                .change_indicator(DiffChangeIndicator::Signs),
                            &self.diff_state,
                            &self.diff_blame.main,
                            main_ctx,
                            patch_opt,
                            false,
                            cx,
                        )
                    }),
                )
                .into_any_element();
        }
        let main_ctx = BlameLiveContext {
            target: target.clone(),
            source: blame_source_for_section(sel.section),
            explicit_file_path: Some(sel.path.clone()),
            original_path: None,
            has_staged_and_unstaged: false,
            scope_key: format!("work:{}:{:?}:{}", target.key(), sel.section, sel.path),
        };
        render_diff_with_inline_blame(
            "changes-main-diff-blame-wrap",
            Diff::new(&self.diff_state)
                .size_full()
                .line_number(true)
                .syntax_highlight(true)
                .header_visible(false)
                .soft_wrap(false)
                .change_indicator(DiffChangeIndicator::Signs),
            &self.diff_state,
            &self.diff_blame.main,
            main_ctx,
            None,
            false,
            cx,
        )
    }

    fn render_media_preview_card(
        &self,
        media: &DiffMediaPreview,
        path_label: &str,
        p: GitNestPalette,
    ) -> AnyElement {
        match media.kind {
            MediaPreviewKind::Oversized => {
                return empty_state_block(
                    Icon::new(IconName::TriangleAlert),
                    "媒体文件过大",
                    media.error_message.clone().unwrap_or_else(|| {
                        "媒体文件超过 50 MB 预览上限，请通过文件右键菜单在外部应用中打开".into()
                    }),
                    None,
                    p,
                )
                .into_any_element();
            }
            MediaPreviewKind::Unavailable => {
                return empty_state_block(
                    Icon::new(IconName::Eye),
                    "媒体文件已删除",
                    media.error_message.clone().unwrap_or_else(|| {
                        "该媒体文件在当前工作区中已删除，无法预览当前内容。".into()
                    }),
                    None,
                    p,
                )
                .into_any_element();
            }
            MediaPreviewKind::DecodeError => {
                return empty_state_block(
                    Icon::new(IconName::TriangleAlert),
                    "无法解码媒体文件",
                    media
                        .error_message
                        .clone()
                        .unwrap_or_else(|| "媒体文件格式损坏或无法解码。".into()),
                    None,
                    p,
                )
                .into_any_element();
            }
            MediaPreviewKind::Image | MediaPreviewKind::Video | MediaPreviewKind::Audio => {}
        }
        let kb = (media.byte_size as f64 / 1024.0).max(0.1);
        let size_label = if kb >= 1024.0 {
            format!("{:.2} MB", kb / 1024.0)
        } else {
            format!("{:.1} KB", kb)
        };
        let abs = PathBuf::from(media.temp_file_path.as_deref().unwrap_or_default());
        match media.kind {
            MediaPreviewKind::Image => div()
                .id("diff-media-image-preview")
                .test_support()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .size_full()
                .p_6()
                .bg(p.canvas)
                .child(
                    div()
                        .p_4()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(p.border_soft)
                        .bg(p.surface)
                        .child(
                            img(abs)
                                .max_w(px(560.))
                                .max_h(px(420.))
                                .object_fit(ObjectFit::Contain),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.muted)
                        .child(format!("图片预览 · {path_label} ({size_label})")),
                )
                .into_any_element(),
            _ => {
                let kind_name = if media.kind == MediaPreviewKind::Video {
                    "视频"
                } else {
                    "音频"
                };
                let open_abs = abs.clone();
                div()
                    .id("diff-media-av-preview")
                    .test_support()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .size_full()
                    .p_6()
                    .bg(p.canvas)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_2p5()
                            .w(px(380.))
                            .p_5()
                            .rounded(px(10.))
                            .border_1()
                            .border_color(p.border_soft)
                            .bg(p.surface)
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child(format!("{kind_name}预览（默认暂停，不自动播放）")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child(format!("{path_label} · {size_label}")),
                            )
                            .child(
                                Button::new("btn-play-media-external")
                                    .small()
                                    .label("使用系统播放器播放")
                                    .on_click(move |_, _, _| {
                                        let _ = ExternalToolLauncher::reveal_in_explorer(&open_abs);
                                    }),
                            ),
                    )
                    .into_any_element()
            }
        }
    }

    pub fn toggle_repo_file_view(&mut self, repo_id: &str, cx: &mut Context<Self>) {
        let mut next = self.runtime_snap.settings.clone();
        let cur = next
            .repository_file_browsing
            .get(repo_id)
            .map(|p| p.file_view)
            .unwrap_or(next.diff.file_view);
        let new_view = if cur == DiffFileView::List {
            DiffFileView::Tree
        } else {
            DiffFileView::List
        };
        next.diff.file_view = new_view;
        let entry = next
            .repository_file_browsing
            .entry(repo_id.to_string())
            .or_insert_with(|| RepositoryFileBrowsingPreference {
                file_view: new_view,
                tree_directories_collapsed: next.diff.tree_directories_collapsed,
                hide_test_files: next.diff.hide_test_files,
            });
        entry.file_view = new_view;
        let _ = self.runtime.update_settings(next, None);
        self.sync_from_runtime(cx);
    }

    pub fn set_repo_tree_collapsed(
        &mut self,
        repo_id: &str,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) {
        self.tree_collapsed_dirs.clear();
        let mut next = self.runtime_snap.settings.clone();
        next.diff.tree_directories_collapsed = collapsed;
        let entry = next
            .repository_file_browsing
            .entry(repo_id.to_string())
            .or_insert_with(|| RepositoryFileBrowsingPreference {
                file_view: next.diff.file_view,
                tree_directories_collapsed: collapsed,
                hide_test_files: next.diff.hide_test_files,
            });
        entry.tree_directories_collapsed = collapsed;
        let _ = self.runtime.update_settings(next, None);
        self.sync_from_runtime(cx);
    }

    pub fn toggle_repo_hide_test_files(
        &mut self,
        target: &RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let repo_id = target.repository_id.as_str();
        let mut next = self.runtime_snap.settings.clone();
        let cur_hide = next
            .repository_file_browsing
            .get(repo_id)
            .map(|p| p.hide_test_files)
            .unwrap_or(next.diff.hide_test_files);
        let next_hide = !cur_hide;
        next.diff.hide_test_files = next_hide;
        let entry = next
            .repository_file_browsing
            .entry(repo_id.to_string())
            .or_insert_with(|| RepositoryFileBrowsingPreference {
                file_view: next.diff.file_view,
                tree_directories_collapsed: next.diff.tree_directories_collapsed,
                hide_test_files: next_hide,
            });
        entry.hide_test_files = next_hide;
        let _ = self.runtime.update_settings(next, None);
        self.sync_from_runtime(cx);
        self.auto_select_first_change(target, window, cx);
    }

    pub fn adjust_commit_panel_height(&mut self, delta: i32, cx: &mut Context<Self>) {
        let cur = self.runtime_snap.settings.diff.commit_panel_height as i32;
        let next_h = (cur + delta).clamp(
            MIN_DIFF_COMMIT_PANEL_HEIGHT as i32,
            MAX_DIFF_COMMIT_PANEL_HEIGHT as i32,
        ) as u32;
        self.set_commit_panel_height(next_h, cx);
    }

    pub fn set_commit_panel_height(&mut self, height: u32, cx: &mut Context<Self>) {
        let clamped = height.clamp(MIN_DIFF_COMMIT_PANEL_HEIGHT, MAX_DIFF_COMMIT_PANEL_HEIGHT);
        if self.runtime_snap.settings.diff.commit_panel_height == clamped {
            return;
        }
        let mut next = self.runtime_snap.settings.clone();
        next.diff.commit_panel_height = clamped;
        let _ = self.runtime.update_settings(next, None);
        self.sync_from_runtime(cx);
    }

    fn apply_optimistic_selection_sync(&mut self, target: &RepositoryTarget) {
        let Some(snap) = self.runtime_snap.snapshots.get(&target.key()) else {
            return;
        };
        if let Some(cur) = &self.selected_change
            && let Some(matched) = snap.changes.iter().find(|c| c.path == cur.path)
        {
            let next_sec = preferred_preserved_section(matched, cur.section);
            self.selected_change = Some(SelectedChangeEntry {
                path: matched.path.clone(),
                section: next_sec,
            });
        }
    }

    pub fn stage_directory_files(
        &mut self,
        target: RepositoryTarget,
        paths: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(snap) = self.runtime_snap.snapshots.get_mut(&target.key()) {
            snap.project_stage_paths(Some(&paths));
        }
        self.apply_optimistic_selection_sync(&target);
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        let t_refresh = target.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.stage_files(&target, &paths).await })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.sync_from_runtime(cx);
                app.auto_select_first_change(&t_refresh, window, cx);
                if let Err(e) = res {
                    window.push_notification((NotificationType::Error, e.to_string()), cx);
                }
            });
        })
        .detach();
    }

    pub fn unstage_directory_files(
        &mut self,
        target: RepositoryTarget,
        paths: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(snap) = self.runtime_snap.snapshots.get_mut(&target.key()) {
            snap.project_unstage_paths(Some(&paths));
        }
        self.apply_optimistic_selection_sync(&target);
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        let t_refresh = target.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.unstage_files(&target, &paths).await })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.sync_from_runtime(cx);
                app.auto_select_first_change(&t_refresh, window, cx);
                if let Err(e) = res {
                    window.push_notification((NotificationType::Error, e.to_string()), cx);
                }
            });
        })
        .detach();
    }

    pub fn save_current_commit_draft(&mut self, cx: &App) {
        let Some(key) = self.active_draft_key.clone() else {
            return;
        };
        let full = self.commit_body_input.read(cx).value().to_string();
        let subj = full.lines().next().unwrap_or_default().trim().to_string();
        self.commit_drafts.insert(
            key,
            CommitDraftState {
                subject: subj,
                body: full,
                push_after_commit: self.push_after_commit,
            },
        );
    }

    pub(crate) fn restore_commit_draft_for(
        &mut self,
        target: &RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = format!(
            "{}:{}:{}",
            self.runtime_snap.workspace.id, target.repository_id, target.worktree_id
        );
        let draft = self.commit_drafts.get(&key).cloned().unwrap_or_default();
        self.active_draft_key = Some(key);
        let text = if !draft.body.is_empty() {
            draft.body
        } else {
            draft.subject.clone()
        };
        self.commit_subject_input
            .update(cx, |s, cx| s.set_value(draft.subject, window, cx));
        self.commit_body_input
            .update(cx, |s, cx| s.set_value(text, window, cx));
        self.push_after_commit = draft.push_after_commit;
    }

    pub fn toggle_diff_soft_wrap(&mut self, cx: &mut Context<Self>) {
        let mut next = self.runtime_snap.settings.clone();
        next.diff.wrap = !next.diff.wrap;
        let _ = self.runtime.update_settings(next, None);
        self.sync_from_runtime(cx);
    }

    pub fn set_diff_layout_preference(
        &mut self,
        layout: DiffDisplayPreference,
        cx: &mut Context<Self>,
    ) {
        let mut next = self.runtime_snap.settings.clone();
        next.diff.layout = layout;
        let mode = match layout {
            DiffDisplayPreference::Unified => DiffMode::Unified,
            DiffDisplayPreference::Split => DiffMode::Split,
        };
        self.standalone_diff_state
            .update(cx, |d, cx| d.set_mode(mode, cx));
        let _ = self.runtime.update_settings(next, None);
        self.sync_from_runtime(cx);
    }

    /// 监听到当前工作区 `changes_revision` 更新或点击手动刷新时，静默热刷新当前选中的 Diff 内容与筛选索引
    pub(crate) fn sync_active_changes_hot_refresh(
        &mut self,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.surface != crate::app::ActiveMainSurface::RepositoryWorkbench
            || self.repo_tab != crate::app::RepoWorkbenchTab::Changes
            || self.changes_stash_mode
        {
            return;
        }
        let Some(target) = self.current_target() else {
            return;
        };
        let rev = self
            .runtime_snap
            .snapshots
            .get(&target.key())
            .and_then(|s| s.changes_revision.clone());
        let next_stamp = (target.key(), rev);
        if !force && self.last_synced_changes_revision.as_ref() == Some(&next_stamp) {
            return;
        }
        self.last_synced_changes_revision = Some(next_stamp);
        if self
            .changes_file_filter_input
            .read(cx)
            .value()
            .trim()
            .chars()
            .count()
            >= DIFF_CONTENT_SEARCH_MIN_CHARS
        {
            self.refresh_changed_diff_content_matches(window, cx);
        }
        self.auto_select_first_change(&target, window, cx);
    }

    pub(crate) fn auto_select_first_change(
        &mut self,
        target: &RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pref = self.effective_file_browsing(&target.repository_id);
        let (rev_opt, snap_changes) = self
            .runtime_snap
            .snapshots
            .get(&target.key())
            .map(|s| (s.changes_revision.clone(), s.changes.clone()))
            .unwrap_or((None, Vec::new()));
        self.last_synced_changes_revision = Some((target.key(), rev_opt));

        let visible_changes: Vec<ChangedPath> = snap_changes
            .into_iter()
            .filter(|c| c.is_conflicted() || !pref.hide_test_files || !is_test_change_path(&c.path))
            .collect();

        if visible_changes.is_empty() {
            let had_prev = self.selected_change.take().is_some();
            self.selected_media_preview = None;
            self.last_diff_patch = None;
            self.conflict_diff_meta = None;
            self.diff_load_error = None;
            self.diff_change_removed = false;
            if had_prev {
                self.diff_state
                    .update(cx, |d, cx| d.set_files(Vec::<DiffFile>::new(), cx));
                self.standalone_diff_state
                    .update(cx, |d, cx| d.set_files(Vec::<DiffFile>::new(), cx));
            }
            cx.notify();
            return;
        }

        // 1:1 对齐基线 `useRepositoryDetails.ts:453-475`：
        // 当选中文件 A 仍存在于变更列表中（包括从「未暂存/未跟踪」暂存移入「已暂存」，或取消暂存移回）时，保持选中 A 并原位无闪烁热更新其 Diff
        if let Some(cur) = &self.selected_change
            && let Some(matched) = visible_changes.iter().find(|c| c.path == cur.path)
        {
            let next_sec = preferred_preserved_section(matched, cur.section);
            self.reload_selected_change_silently(
                target.clone(),
                SelectedChangeEntry {
                    path: matched.path.clone(),
                    section: next_sec,
                },
                window,
                cx,
            );
            return;
        }

        let first = visible_changes
            .iter()
            .find(|c| c.is_conflicted())
            .map(|c| (c.path.clone(), StagingSection::Conflicted))
            .or_else(|| {
                visible_changes
                    .iter()
                    .find(|c| c.is_staged())
                    .map(|c| (c.path.clone(), StagingSection::Staged))
            })
            .or_else(|| {
                visible_changes
                    .iter()
                    .find(|c| c.is_unstaged())
                    .map(|c| (c.path.clone(), StagingSection::Unstaged))
            })
            .or_else(|| {
                visible_changes
                    .iter()
                    .find(|c| c.is_untracked())
                    .map(|c| (c.path.clone(), StagingSection::Untracked))
            });

        if let Some((path, sec)) = first {
            self.select_change_file(
                target.clone(),
                SelectedChangeEntry { path, section: sec },
                window,
                cx,
            );
        }
    }

    /// 原位无闪烁静默重读当前已选中文件的 Diff，内容未变时跳过重建，内容变化时自动保持用户当前可视行滚动锚点
    pub(crate) fn reload_selected_change_silently(
        &mut self,
        target: RepositoryTarget,
        entry: SelectedChangeEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = entry.path.clone();
        let section = entry.section;
        self.selected_change = Some(entry);
        self.diff_load_error = None;
        cx.notify();

        let ctx_lines = self.runtime_snap.settings.diff.context_lines;
        let rt = Arc::clone(&self.runtime);
        let expected_path = path.clone();
        let expected_sec = section;
        let unlock_key = format!("{}:{section:?}:{path}", target.key());
        let force_full = self.full_diff_unlocked_keys.contains(&unlock_key);

        self._active_query_task = Some(cx.spawn_in(window, async move |this, cx| {
            let outcome = cx
                .background_spawn(async move {
                    let loaded = rt.block_on(async {
                        if section != StagingSection::Conflicted
                            && let Some(media) = rt.inspect_media_preview(&target, &path).await
                        {
                            return Ok((Some(media), None, String::new()));
                        }
                        if section == StagingSection::Conflicted {
                            let prev = rt
                                .load_conflict_diff_preview(&target, &path, ctx_lines)
                                .await?;
                            Ok((None, Some((prev.marker_count, prev.basis)), prev.patch))
                        } else {
                            let staged = section == StagingSection::Staged;
                            let untracked = section == StagingSection::Untracked;
                            let patch = rt
                                .load_diff_patch(&target, Some(&path), staged, untracked, ctx_lines)
                                .await?;
                            Ok::<_, gitnest_core::GitNestError>((None, None, patch))
                        }
                    })?;
                    let (media_opt, c_meta, raw) = loaded;
                    let (parsed_files, trunc_meta) = if media_opt.is_none() {
                        parse_guarded_diff_files(&path, false, &raw, force_full)
                    } else {
                        (Vec::new(), None)
                    };
                    Ok::<_, gitnest_core::GitNestError>((
                        media_opt,
                        c_meta,
                        raw,
                        parsed_files,
                        trunc_meta,
                    ))
                })
                .await;

            let _ = this.update_in(cx, |app, _win, cx| {
                let still_selected = app
                    .selected_change
                    .as_ref()
                    .is_some_and(|s| s.path == expected_path && s.section == expected_sec);
                if !still_selected {
                    return;
                }
                app.diff_loading = false;
                match outcome {
                    Ok((Some(media), _, _, _, _)) => {
                        app.selected_media_preview = Some(media);
                        app.last_diff_patch = None;
                        app.conflict_diff_meta = None;
                        app.diff_truncated_meta = None;
                        app.diff_load_error = None;
                        app.diff_state
                            .update(cx, |d, cx| d.set_files(Vec::<DiffFile>::new(), cx));
                    }
                    Ok((None, c_meta, raw, files, trunc_meta)) => {
                        app.selected_media_preview = None;
                        app.diff_load_error = None;
                        app.conflict_diff_meta = c_meta.map(|(m, b)| (expected_path.clone(), m, b));
                        let unchanged =
                            app.last_diff_patch
                                .as_ref()
                                .is_some_and(|(old_c, old_p, old_raw)| {
                                    !*old_c && old_p == &expected_path && old_raw == &raw
                                })
                                && app.diff_truncated_meta == trunc_meta;
                        if !unchanged {
                            app.diff_truncated_meta = trunc_meta;
                            app.last_diff_patch = Some((false, expected_path.clone(), raw));
                            let files_standalone = files.clone();
                            app.diff_state.update(cx, |d, cx| {
                                let anchor = d
                                    .top_visible_line(DiffSide::Modified)
                                    .or_else(|| d.top_visible_line(DiffSide::Original));
                                d.set_context_lines(Some(ctx_lines), cx);
                                d.set_files(files, cx);
                                if let Some(pos) = anchor
                                    && pos.line() > 1
                                    && d.has_line(&pos)
                                {
                                    d.scroll_to_line(pos, cx);
                                }
                            });
                            app.standalone_diff_state
                                .update(cx, |d, cx| d.set_files(files_standalone, cx));
                            if app.diff_search_open {
                                app.recompute_diff_search_hits(cx);
                            }
                        }
                    }
                    Err(e) => {
                        app.selected_media_preview = None;
                        app.diff_truncated_meta = None;
                        app.diff_load_error = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn is_commit_drawer_diff_active(&self) -> bool {
        self.surface == crate::app::ActiveMainSurface::RepositoryWorkbench
            && self.repo_tab == crate::app::RepoWorkbenchTab::History
            && self.commit_drawer_file.is_some()
    }

    pub fn open_diff_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_commit_drawer_diff_active() {
            if self.commit_drawer_media.is_some() {
                return;
            }
        } else if self.changes_stash_mode || self.selected_media_preview.is_some() {
            return;
        }
        self.diff_search_open = true;
        if let Some(t) = self.current_target()
            && self.changes_diff_filter_input.read(cx).value().is_empty()
            && let Some(saved) = self.diff_search_queries.get(&t.repository_id).cloned()
            && !saved.is_empty()
        {
            self.changes_diff_filter_input
                .update(cx, |s, cx| s.set_value(saved, window, cx));
        }
        let fh = self.changes_diff_filter_input.read(cx).focus_handle(cx);
        window.focus(&fh, cx);
        self.changes_diff_filter_input
            .update(cx, |s, cx| s.select_all(window, cx));
        self.recompute_diff_search_hits(cx);
        cx.notify();
    }

    pub fn close_diff_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.diff_search_open = false;
        self.diff_state.update(cx, |d, cx| {
            d.set_selected_lines(None, cx);
        });
        self.commit_drawer_diff_state.update(cx, |d, cx| {
            d.set_selected_lines(None, cx);
        });
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    pub fn move_diff_search_hit(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.diff_search_hits.len();
        if len == 0 {
            return;
        }
        let cur = self.diff_search_active_ix as isize;
        let next = (cur + delta).rem_euclid(len as isize) as usize;
        self.diff_search_active_ix = next;
        self.reveal_active_diff_search_hit(cx);
        cx.notify();
    }

    pub(crate) fn reveal_active_diff_search_hit(&mut self, cx: &mut Context<Self>) {
        let target_state = if self.is_commit_drawer_diff_active() {
            self.commit_drawer_diff_state.clone()
        } else {
            self.diff_state.clone()
        };
        let Some((path, side, line)) = self
            .diff_search_hits
            .get(self.diff_search_active_ix)
            .cloned()
        else {
            target_state.update(cx, |d, cx| d.set_selected_lines(None, cx));
            return;
        };
        let pos = DiffLinePosition::new(path.clone(), side, line as usize);
        let range = DiffLineRange::new(path, side, line as usize, line as usize);
        target_state.update(cx, |d, cx| {
            d.set_selected_lines(Some(range), cx);
            d.scroll_to_line(pos, cx);
        });
    }

    pub(crate) fn recompute_diff_search_hits(&mut self, cx: &mut Context<Self>) {
        let raw_q = self
            .changes_diff_filter_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        if let Some(t) = self.current_target() {
            self.diff_search_queries
                .insert(t.repository_id, raw_q.clone());
        }
        let kw = raw_q.to_lowercase();
        if kw.is_empty() {
            self.diff_search_hits.clear();
            self.diff_search_active_ix = 0;
            let target_state = if self.is_commit_drawer_diff_active() {
                self.commit_drawer_diff_state.clone()
            } else {
                self.diff_state.clone()
            };
            target_state.update(cx, |d, cx| d.set_selected_lines(None, cx));
            return;
        }
        let hits = if self.is_commit_drawer_diff_active() {
            self.commit_drawer_last_patch
                .as_ref()
                .map(|(fp, patch)| collect_patch_search_hits(fp, patch, &kw))
                .unwrap_or_default()
        } else {
            self.last_diff_patch
                .as_ref()
                .filter(|(is_c, _, _)| !*is_c)
                .map(|(_, fp, patch)| collect_patch_search_hits(fp, patch, &kw))
                .unwrap_or_default()
        };
        self.diff_search_hits = hits;
        if self.diff_search_active_ix >= self.diff_search_hits.len() {
            self.diff_search_active_ix = 0;
        }
        self.reveal_active_diff_search_hit(cx);
    }

    pub(crate) fn refresh_changed_diff_content_matches(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self._diff_content_search_task = None;
        let raw_q = self
            .changes_file_filter_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        if raw_q.chars().count() < DIFF_CONTENT_SEARCH_MIN_CHARS {
            if !self.file_content_matches.is_empty() {
                self.file_content_matches.clear();
                cx.notify();
            }
            return;
        }
        let Some(target) = self.current_target() else {
            return;
        };
        let (has_staged, has_unstaged, untracked_paths) = self
            .runtime_snap
            .snapshots
            .get(&target.key())
            .map(|s| {
                let untracked = s
                    .changes
                    .iter()
                    .filter(|c| c.is_untracked())
                    .map(|c| c.path.clone())
                    .collect::<Vec<_>>();
                (s.staged > 0, s.unstaged > 0, untracked)
            })
            .unwrap_or((false, false, Vec::new()));

        let expected_q = raw_q;
        let rt = Arc::clone(&self.runtime);
        self._diff_content_search_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(180))
                .await;
            let q_bg = expected_q.clone();
            let found = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        rt.search_working_diff_content(
                            &target,
                            has_staged,
                            has_unstaged,
                            &untracked_paths,
                            &q_bg,
                        )
                        .await
                        .unwrap_or_default()
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, _win, cx| {
                if app.changes_file_filter_input.read(cx).value().trim() == expected_q {
                    app.file_content_matches = found;
                    cx.notify();
                }
            });
        }));
    }

    pub fn select_change_file(
        &mut self,
        target: RepositoryTarget,
        entry: SelectedChangeEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_change_file_with_search(target, entry, None, window, cx);
    }

    pub fn select_change_file_with_search(
        &mut self,
        target: RepositoryTarget,
        entry: SelectedChangeEntry,
        search_query: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = entry.path.clone();
        let section = entry.section;
        let same_file = self
            .selected_change
            .as_ref()
            .is_some_and(|s| s.path == path && s.section == section);
        self.selected_change = Some(entry);
        if !same_file {
            self.selected_media_preview = None;
            self.diff_load_error = None;
            self.diff_change_removed = false;
            self.diff_path_copied = false;
        }
        if !same_file {
            self.diff_truncated_meta = None;
        }
        self.diff_loading = true;
        cx.notify();

        let ctx_lines = self.runtime_snap.settings.diff.context_lines;
        let rt = Arc::clone(&self.runtime);
        let expected_path = path.clone();
        let expected_sec = section;
        let unlock_key = format!("{}:{section:?}:{path}", target.key());
        let force_full = self.full_diff_unlocked_keys.contains(&unlock_key);

        self._active_query_task = Some(cx.spawn_in(window, async move |this, cx| {
            let outcome = cx
                .background_spawn(async move {
                    let loaded = rt.block_on(async {
                        if section != StagingSection::Conflicted
                            && let Some(media) = rt.inspect_media_preview(&target, &path).await
                        {
                            return Ok((Some(media), None, String::new()));
                        }
                        if section == StagingSection::Conflicted {
                            let prev = rt
                                .load_conflict_diff_preview(&target, &path, ctx_lines)
                                .await?;
                            Ok((None, Some((prev.marker_count, prev.basis)), prev.patch))
                        } else {
                            let staged = section == StagingSection::Staged;
                            let untracked = section == StagingSection::Untracked;
                            let patch = rt
                                .load_diff_patch(&target, Some(&path), staged, untracked, ctx_lines)
                                .await?;
                            Ok::<_, gitnest_core::GitNestError>((None, None, patch))
                        }
                    })?;
                    let (media_opt, c_meta, raw) = loaded;
                    let (parsed_files, trunc_meta) = if media_opt.is_none() {
                        parse_guarded_diff_files(&path, false, &raw, force_full)
                    } else {
                        (Vec::new(), None)
                    };
                    Ok::<_, gitnest_core::GitNestError>((
                        media_opt,
                        c_meta,
                        raw,
                        parsed_files,
                        trunc_meta,
                    ))
                })
                .await;

            let _ = this.update_in(cx, |app, win, cx| {
                let still_selected = app
                    .selected_change
                    .as_ref()
                    .is_some_and(|s| s.path == expected_path && s.section == expected_sec);
                if !still_selected {
                    return;
                }
                app.diff_loading = false;
                match outcome {
                    Ok((Some(media), _, _, _, _)) => {
                        app.selected_media_preview = Some(media);
                        app.last_diff_patch = None;
                        app.conflict_diff_meta = None;
                        app.diff_truncated_meta = None;
                        app.diff_load_error = None;
                        app.diff_state
                            .update(cx, |d, cx| d.set_files(Vec::<DiffFile>::new(), cx));
                    }
                    Ok((None, c_meta, raw, files, trunc_meta)) => {
                        app.selected_media_preview = None;
                        app.diff_load_error = None;
                        app.diff_truncated_meta = trunc_meta;
                        app.conflict_diff_meta = c_meta.map(|(m, b)| (expected_path.clone(), m, b));
                        app.last_diff_patch = Some((false, expected_path.clone(), raw));
                        let files_standalone = files.clone();
                        app.diff_state.update(cx, |d, cx| {
                            d.set_context_lines(Some(ctx_lines), cx);
                            d.set_files(files, cx);
                        });
                        app.standalone_diff_state
                            .update(cx, |d, cx| d.set_files(files_standalone, cx));

                        if let Some(sq) = search_query {
                            app.diff_search_open = true;
                            app.changes_diff_filter_input
                                .update(cx, |s, cx| s.set_value(sq, win, cx));
                            app.recompute_diff_search_hits(cx);
                        } else if app.diff_search_open {
                            app.recompute_diff_search_hits(cx);
                        }
                    }
                    Err(e) => {
                        app.selected_media_preview = None;
                        app.diff_truncated_meta = None;
                        app.diff_load_error = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        }));
    }

    pub fn unlock_full_diff_for_current_file(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(target), Some(sel)) = (self.current_target(), self.selected_change.clone())
        else {
            return;
        };
        let key = format!("{}:{:?}:{}", target.key(), sel.section, sel.path);
        self.full_diff_unlocked_keys.insert(key);
        self.reload_selected_change_silently(target, sel, window, cx);
    }

    pub fn resolve_conflict_whole_file_action(
        &mut self,
        target: RepositoryTarget,
        path: String,
        side: ConflictWholeFileSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        let t_refresh = target.clone();
        let side_label = match side {
            ConflictWholeFileSide::Ours => "当前分支 (Ours)",
            ConflictWholeFileSide::Theirs => "传入分支 (Theirs)",
        };
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        rt.resolve_conflict_whole_file(&target, &path, side).await
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, win, cx| {
                app.sync_from_runtime(cx);
                app.auto_select_first_change(&t_refresh, win, cx);
                match res {
                    Ok(()) => {
                        push_app_toast(
                            win,
                            cx,
                            "冲突文件已按整文件解决",
                            format!("已采用{side_label}版本并暂存"),
                            AppToastTone::Success,
                        );
                    }
                    Err(e) => {
                        win.push_notification((NotificationType::Error, e.to_string()), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn stage_single_file(
        &mut self,
        target: RepositoryTarget,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stage_directory_files(target, vec![path], window, cx);
    }

    pub fn unstage_single_file(
        &mut self,
        target: RepositoryTarget,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.unstage_directory_files(target, vec![path], window, cx);
    }

    pub fn composed_commit_message(&self, cx: &App) -> String {
        let body_val = self.commit_body_input.read(cx).value().to_string();
        if !body_val.trim().is_empty() {
            return body_val;
        }
        self.commit_subject_input.read(cx).value().to_string()
    }

    pub fn submit_commit(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.commit_busy {
            return;
        }
        let raw_msg = self.composed_commit_message(cx);
        let normalized = raw_msg.replace("\r\n", "\n");
        let mut lines = normalized.split('\n');
        let raw_subject = lines.next().unwrap_or_default().trim().to_string();
        if raw_subject.is_empty() {
            return;
        }
        let rest_body = lines.collect::<Vec<_>>().join("\n").trim().to_string();

        let snap = self.runtime_snap.snapshots.get(&target.key());
        let staged_count = snap.map_or(0, |s| s.staged);
        let total_changes = snap.map_or(0, |s| s.total_changes());
        let conflicted = snap.map_or(0, |s| s.conflicted);
        if total_changes == 0 || conflicted > 0 {
            return;
        }
        let auto_stage_all = staged_count == 0;
        let kw = self
            .runtime_snap
            .settings
            .tapd_keyword_for_workspace(&self.runtime_snap.workspace.id);
        let final_full = apply_tapd_keyword_to_commit_message(
            &if rest_body.is_empty() {
                raw_subject
            } else {
                format!("{raw_subject}\n\n{rest_body}")
            },
            &kw,
        );
        let mut final_lines = final_full.split('\n');
        let subject = final_lines.next().unwrap_or_default().trim().to_string();
        let body_trimmed = final_lines
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_string();
        let body_opt = (!body_trimmed.is_empty()).then_some(body_trimmed);

        let push_after = self.push_after_commit;
        self.commit_busy = true;
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        let t_work = target.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        rt.commit_staged_or_all(
                            &t_work,
                            auto_stage_all,
                            &subject,
                            body_opt.as_deref(),
                        )
                        .await
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.commit_busy = false;
                app.sync_from_runtime(cx);
                match res {
                    Ok(_sha) => {
                        app.commit_subject_input
                            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
                        app.commit_body_input
                            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
                        app.save_current_commit_draft(cx);
                        app.auto_select_first_change(&target, window, cx);
                        app.reload_commit_history(target.clone(), window, cx);
                        if push_after {
                            app.request_command_with_preflight(
                                GitNestCommand::BatchPush {
                                    targets: vec![target],
                                    remote: None,
                                    force_with_lease: false,
                                },
                                window,
                                cx,
                            );
                        }
                    }
                    Err(e) => {
                        window.push_notification((NotificationType::Error, e.to_string()), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn cancel_ai_commit_generation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tx) = self.ai_cancel_tx.take() {
            let _ = tx.send(true);
        }
        if self.ai_generating {
            self.ai_generating = false;
            push_app_toast(
                window,
                cx,
                "已取消 AI 提交信息生成",
                "已停止流式请求，当前提交草稿保持可编辑。",
                AppToastTone::Info,
            );
            cx.notify();
        }
    }

    pub fn generate_ai_commit_message(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ai_generating {
            return;
        }
        let origin_key = format!(
            "{}:{}:{}",
            self.runtime_snap.workspace.id, target.repository_id, target.worktree_id
        );
        let initial_body = self.commit_body_input.read(cx).value().to_string();
        let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
        self.ai_cancel_tx = Some(cancel_tx);
        self.ai_generating = true;
        cx.notify();

        let latest_partial = Arc::new(std::sync::Mutex::new(None::<String>));
        let stream_done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let partial_for_ui = Arc::clone(&latest_partial);
        let done_for_ui = Arc::clone(&stream_done);
        let origin_for_ui = origin_key.clone();
        let mut last_applied = initial_body.clone();

        cx.spawn_in(window, async move |this, cx| {
            while !done_for_ui.load(std::sync::atomic::Ordering::Acquire) {
                cx.background_executor()
                    .timer(Duration::from_millis(45))
                    .await;
                let next_opt = partial_for_ui
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take();
                if let Some(chunk_text) = next_opt {
                    let expected_prev = last_applied.clone();
                    let applied_now = chunk_text.clone();
                    let ok = this.update_in(cx, |app, win, cx| {
                        if !app.ai_generating {
                            return;
                        }
                        if app.active_draft_key.as_deref() == Some(origin_for_ui.as_str()) {
                            let cur = app.commit_body_input.read(cx).value().to_string();
                            if cur == expected_prev {
                                app.commit_body_input
                                    .update(cx, |s, cx| s.set_value(chunk_text, win, cx));
                                app.save_current_commit_draft(cx);
                            }
                        }
                    });
                    if ok.is_ok() {
                        last_applied = applied_now;
                    }
                }
            }
        })
        .detach();

        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        rt.generate_ai_commit_draft_streaming(&target, Some(cancel_rx), |partial| {
                            *latest_partial.lock().unwrap_or_else(|e| e.into_inner()) =
                                Some(partial.to_string());
                        })
                        .await
                    })
                })
                .await;
            stream_done.store(true, std::sync::atomic::Ordering::Release);
            let _ = this.update_in(cx, |app, window, cx| {
                app.ai_generating = false;
                app.ai_cancel_tx = None;
                match res {
                    Ok(draft_msg) => {
                        let trimmed = draft_msg.trim().to_string();
                        if app.active_draft_key.as_deref() == Some(origin_key.as_str()) {
                            app.commit_body_input
                                .update(cx, |s, cx| s.set_value(trimmed, window, cx));
                            app.save_current_commit_draft(cx);
                        } else {
                            let entry = app.commit_drafts.entry(origin_key).or_default();
                            if entry.body == initial_body {
                                entry.subject =
                                    trimmed.lines().next().unwrap_or_default().to_string();
                                entry.body = trimmed;
                            }
                        }
                    }
                    Err(gitnest_core::GitNestError::Cancelled) => {}
                    Err(e) => {
                        window.push_notification((NotificationType::Error, e.to_string()), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn preview_stash_diff(
        &mut self,
        target: RepositoryTarget,
        stash_ref: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_stash_ref.as_deref() != Some(stash_ref.as_str()) {
            self.stash_file_filter_input
                .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        }
        self.selected_stash_ref = Some(stash_ref.clone());
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        self._stash_diff_task = Some(cx.spawn_in(window, async move |this, cx| {
            let expected_ref = stash_ref.clone();
            let (files_res, patch_res) = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let f = rt.load_stash_files(&target, &stash_ref).await;
                        let p = rt.load_stash_patch(&target, &stash_ref).await;
                        (f, p)
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, _win, cx| {
                if app.selected_stash_ref.as_deref() != Some(expected_ref.as_str()) {
                    return;
                }
                if let Ok(stat_list) = files_res {
                    app.stash_files = stat_list;
                }
                if let Ok(patch) = patch_res {
                    let files = DiffFile::parse(&patch).unwrap_or_default();
                    app.stash_diff_state
                        .update(cx, |d, cx| d.set_files(files, cx));
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn reload_stashes_selecting_adjacent(
        &mut self,
        target: RepositoryTarget,
        prev_ref: &str,
        action: StashAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prev_ix = self
            .stashes
            .iter()
            .position(|s| s.stash_ref == prev_ref)
            .unwrap_or(0);
        let rt = Arc::clone(&self.runtime);
        let t_work = target.clone();
        cx.spawn_in(window, async move |this, cx| {
            let stashes_res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        if let Some(wt) = rt.snapshot().workspace.find_worktree(&t_work.worktree_id)
                        {
                            rt.git().read_stashes(std::path::Path::new(&wt.path)).await
                        } else {
                            Ok(Vec::new())
                        }
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, win, cx| {
                if let Ok(list) = stashes_res {
                    app.stashes = list;
                    if matches!(action, StashAction::Drop | StashAction::Pop) {
                        if app.stashes.is_empty() {
                            app.selected_stash_ref = None;
                            app.stash_files.clear();
                            app.stash_diff_state
                                .update(cx, |d, cx| d.set_files(Vec::<DiffFile>::new(), cx));
                        } else {
                            let next_ix = prev_ix.min(app.stashes.len() - 1);
                            let next_ref = app.stashes[next_ix].stash_ref.clone();
                            app.preview_stash_diff(target.clone(), next_ref, win, cx);
                        }
                    } else if let Some(cur) = app.selected_stash_ref.clone()
                        && app.stashes.iter().any(|s| s.stash_ref == cur)
                    {
                        app.preview_stash_diff(target.clone(), cur, win, cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

pub(crate) fn collect_patch_search_hits(
    file_path: &str,
    patch: &str,
    kw_lower: &str,
) -> Vec<(String, DiffSide, u32)> {
    let mut hits = Vec::new();
    let mut old_line: u32 = 0;
    let mut new_line: u32 = 0;
    let mut in_hunk = false;

    for raw in patch.lines() {
        if let Some(rest) = raw.strip_prefix("@@ -") {
            let mut parts = rest.split_whitespace();
            if let (Some(old_spec), Some(new_spec)) = (parts.next(), parts.next()) {
                old_line = old_spec
                    .split(',')
                    .next()
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(1);
                new_line = new_spec
                    .trim_start_matches('+')
                    .split(',')
                    .next()
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(1);
                in_hunk = true;
            }
            continue;
        }
        if !in_hunk || raw.starts_with("\\ No newline") {
            continue;
        }
        if let Some(added) = raw.strip_prefix('+') {
            if !raw.starts_with("+++") {
                if added.to_lowercase().contains(kw_lower) {
                    hits.push((file_path.to_string(), DiffSide::Modified, new_line));
                }
                new_line += 1;
            }
        } else if let Some(removed) = raw.strip_prefix('-') {
            if !raw.starts_with("---") {
                if removed.to_lowercase().contains(kw_lower) {
                    hits.push((file_path.to_string(), DiffSide::Original, old_line));
                }
                old_line += 1;
            }
        } else if let Some(ctx) = raw.strip_prefix(' ') {
            if ctx.to_lowercase().contains(kw_lower) {
                hits.push((file_path.to_string(), DiffSide::Modified, new_line));
            }
            old_line += 1;
            new_line += 1;
        }
    }
    hits
}

pub(crate) fn count_patch_line_stats(raw: &str) -> (u32, u32) {
    let (mut adds, mut dels) = (0u32, 0u32);
    for line in raw.lines() {
        if line.starts_with('+') && !line.starts_with("+++") {
            adds += 1;
        } else if line.starts_with('-') && !line.starts_with("---") {
            dels += 1;
        }
    }
    (adds, dels)
}

fn aggregate_section_line_stats(
    items: &[ChangedPath],
    section: StagingSection,
) -> (u32, u32, bool) {
    if items.is_empty() || section == StagingSection::Conflicted {
        return (0, 0, false);
    }
    let mut total_add = 0u32;
    let mut total_del = 0u32;
    let mut has_any = false;
    for item in items {
        if let Some((a, d)) = item.section_line_stats(section == StagingSection::Staged) {
            total_add += a;
            total_del += d;
            has_any = true;
        }
    }
    (total_add, total_del, has_any)
}

#[cfg(test)]
mod tests {
    use super::{
        aggregate_section_line_stats, build_compact_change_tree, collect_patch_search_hits,
        count_patch_line_stats, preferred_preserved_section,
    };
    use crate::app::{ActiveMainSurface, GitNestApp, RepoWorkbenchTab};
    use gitnest_core::{
        ChangeKind, ChangedPath, DiffFileView, RepositoryStatusSnapshot, RepositoryTarget,
        WorkflowProgress, WorkspaceRepository, WorkspaceWorktree,
    };
    use gitnest_storage::{DataRegistry, GitNestStorage};
    use gpui_kit::component::{Root, diff::DiffSide};
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{AppContext as _, TestAppContext, px, size};

    #[core::prelude::v1::test]
    fn compact_tree_and_patch_search_hits_match_legacy_diff_model() {
        let mk = |p: &str| ChangedPath {
            path: p.to_string(),
            original_path: None,
            index_status: ".".into(),
            worktree_status: "M".into(),
            kind: ChangeKind::Ordinary,
            additions: Some(3),
            deletions: Some(1),
            staged_additions: None,
            staged_deletions: None,
            unstaged_additions: Some(3),
            unstaged_deletions: Some(1),
            is_binary: false,
        };
        let tree = build_compact_change_tree(&[
            mk("src/widgets/diff/panel.tsx"),
            mk("src/widgets/diff/row.tsx"),
        ]);
        assert!(
            tree.dirs.contains_key("src/widgets/diff"),
            "single-child directory chains must compact like changeTree.ts"
        );

        let patch = concat!(
            "diff --git a/src/lib.ts b/src/lib.ts\n",
            "--- a/src/lib.ts\n",
            "+++ b/src/lib.ts\n",
            "@@ -1,3 +1,4 @@\n",
            " export const a = 1;\n",
            "-export const oldGreet = true;\n",
            "+export const newGreet = true;\n",
            "+export const helper = 'Greet';\n"
        );
        assert_eq!(count_patch_line_stats(patch), (2, 1));
        let hits = collect_patch_search_hits("src/lib.ts", patch, "greet");
        assert_eq!(
            hits,
            vec![
                ("src/lib.ts".to_string(), DiffSide::Original, 2),
                ("src/lib.ts".to_string(), DiffSide::Modified, 2),
                ("src/lib.ts".to_string(), DiffSide::Modified, 3),
            ]
        );

        let staged_items = vec![
            ChangedPath {
                path: "src/main/java/ScWorkCoverTaskManage.java".into(),
                original_path: None,
                index_status: "M".into(),
                worktree_status: ".".into(),
                kind: ChangeKind::Ordinary,
                additions: Some(16),
                deletions: Some(8),
                staged_additions: Some(16),
                staged_deletions: Some(8),
                unstaged_additions: None,
                unstaged_deletions: None,
                is_binary: false,
            },
            ChangedPath {
                path: "src/main/java/WorkTaskData.java".into(),
                original_path: None,
                index_status: "M".into(),
                worktree_status: ".".into(),
                kind: ChangeKind::Ordinary,
                additions: Some(2),
                deletions: Some(1),
                staged_additions: Some(2),
                staged_deletions: Some(1),
                unstaged_additions: None,
                unstaged_deletions: None,
                is_binary: false,
            },
            ChangedPath {
                path: "src/main/java/ScCutVideoSync.java".into(),
                original_path: None,
                index_status: "M".into(),
                worktree_status: ".".into(),
                kind: ChangeKind::Ordinary,
                additions: Some(590),
                deletions: Some(12),
                staged_additions: Some(590),
                staged_deletions: Some(12),
                unstaged_additions: None,
                unstaged_deletions: None,
                is_binary: false,
            },
            ChangedPath {
                path: "src/main/resources/ai_mark.png".into(),
                original_path: None,
                index_status: "A".into(),
                worktree_status: ".".into(),
                kind: ChangeKind::Ordinary,
                additions: None,
                deletions: None,
                staged_additions: None,
                staged_deletions: None,
                unstaged_additions: None,
                unstaged_deletions: None,
                is_binary: true,
            },
        ];
        assert_eq!(
            aggregate_section_line_stats(&staged_items, gitnest_core::StagingSection::Staged),
            (608, 21, true)
        );
        assert_eq!(
            preferred_preserved_section(&staged_items[0], gitnest_core::StagingSection::Unstaged),
            gitnest_core::StagingSection::Staged
        );
    }

    #[test]
    fn parse_guarded_diff_files_truncates_large_patches_and_downgrades_minified_lines() {
        let mut big = String::from(
            "diff --git a/src/huge.rs b/src/huge.rs\n--- a/src/huge.rs\n+++ b/src/huge.rs\n@@ -0,0 +1,4500 @@\n",
        );
        for i in 0..4500 {
            big.push_str(&format!("+let val_{i} = {i};\n"));
        }
        let (files_guarded, meta) =
            super::parse_guarded_diff_files("src/huge.rs", false, &big, false);
        assert!(meta.is_some());
        assert_eq!(files_guarded.len(), 1);
        assert!(files_guarded[0].additions() < 4500);

        let (files_full, meta_full) =
            super::parse_guarded_diff_files("src/huge.rs", false, &big, true);
        assert!(meta_full.is_none());
        assert_eq!(files_full[0].additions(), 4500);

        let min_line = "a".repeat(1200);
        let minified = format!(
            "diff --git a/dist/bundle.js b/dist/bundle.js\n--- /dev/null\n+++ b/dist/bundle.js\n@@ -0,0 +1,1 @@\n+{min_line}\n"
        );
        let (min_files, _) =
            super::parse_guarded_diff_files("dist/bundle.js", false, &minified, false);
        assert_eq!(min_files[0].language().as_ref(), "text");
    }

    #[gpui_kit::test]
    fn changes_workbench_view_menu_composer_and_stash_toggle_match_legacy(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        cx.update(|_cx| gpui_kit::component::set_locale("zh-CN"));

        let dir = std::env::temp_dir().join(format!("gitnest_m1_test_{}", uuid::Uuid::new_v4()));
        let registry = DataRegistry::from_root(dir).expect("init registry");
        let storage = GitNestStorage::from_registry(registry);
        let rt = gitnest_runtime::WorkspaceRuntime::bootstrap_with_storage(storage)
            .expect("bootstrap runtime");

        let mut content = None;
        let handle = cx.open_window(size(px(1440.), px(900.)), |window, cx| {
            let view = cx.new(|cx| GitNestApp::new(rt, window, cx));
            content = Some(view.clone());
            Root::new(view, window, cx)
        });
        let app = content.expect("app created");

        cx.update_window(handle.into(), |_, window, cx| {
            app.update(cx, |a, cx| {
                a.workspace_restored = true;
                a.workspace_busy_op = None;
                a.runtime_snap
                    .workspace
                    .repositories
                    .push(WorkspaceRepository {
                        id: "repo-1".into(),
                        name: "alpha-core".into(),
                        common_dir: "C:/tmp/alpha-core/.git".into(),
                        canonical_common_dir: "C:/tmp/alpha-core/.git".into(),
                        primary_worktree_id: Some("wt-1".into()),
                        worktree_ids: vec!["wt-1".into()],
                    });
                a.runtime_snap.workspace.worktrees.push(WorkspaceWorktree {
                    id: "wt-1".into(),
                    repository_id: "repo-1".into(),
                    name: "alpha-core".into(),
                    path: "C:/tmp/alpha-core".into(),
                    canonical_path: "C:/tmp/alpha-core".into(),
                    git_dir: Some("C:/tmp/alpha-core/.git".into()),
                    head: "1234567".into(),
                    branch: Some("main".into()),
                    is_primary: true,
                    is_bare: false,
                    is_detached: false,
                    is_locked: false,
                    lock_reason: None,
                    is_prunable: false,
                    prune_reason: None,
                });
                a.runtime_snap.workspace.selected_target = Some(RepositoryTarget {
                    repository_id: "repo-1".into(),
                    worktree_id: "wt-1".into(),
                });
                let target = RepositoryTarget {
                    repository_id: "repo-1".into(),
                    worktree_id: "wt-1".into(),
                };
                a.runtime_snap.snapshots.insert(
                    target.key(),
                    RepositoryStatusSnapshot {
                        repository_id: "repo-1".into(),
                        worktree_id: "wt-1".into(),
                        branch: Some("main".into()),
                        head: "1234567".into(),
                        upstream: None,
                        ahead: 0,
                        behind: 0,
                        staged: 0,
                        unstaged: 1,
                        untracked: 1,
                        conflicted: 0,
                        changes: vec![
                            ChangedPath {
                                path: "src/app.ts".into(),
                                original_path: None,
                                index_status: ".".into(),
                                worktree_status: "M".into(),
                                kind: ChangeKind::Ordinary,
                                additions: Some(5),
                                deletions: Some(2),
                                staged_additions: None,
                                staged_deletions: None,
                                unstaged_additions: Some(5),
                                unstaged_deletions: Some(2),
                                is_binary: false,
                            },
                            ChangedPath {
                                path: "notes.md".into(),
                                original_path: None,
                                index_status: "?".into(),
                                worktree_status: "?".into(),
                                kind: ChangeKind::Untracked,
                                additions: Some(1),
                                deletions: Some(0),
                                staged_additions: None,
                                staged_deletions: None,
                                unstaged_additions: None,
                                unstaged_deletions: None,
                                is_binary: false,
                            },
                        ],
                        workflow: WorkflowProgress::default(),
                        operation_state: None,
                        changes_revision: None,
                        refresh_pending: false,
                        stale: false,
                        recent_commit: None,
                        refreshed_at: "2026-10-01T10:00:00Z".into(),
                        content_version: 1,
                        error: None,
                    },
                );
                a.surface = ActiveMainSurface::RepositoryWorkbench;
                a.repo_tab = RepoWorkbenchTab::Changes;
                a.commit_body_input.update(cx, |s, cx| {
                    s.set_value("feat: test commit all".to_string(), window, cx)
                });
                cx.notify();
            });
            window.render_frame(cx);

            // 1. 已移除的新版 Amend、内嵌展开全部、搜索头部按钮必须不存在
            assert!(window.try_find_by_label("Amend").is_none());
            assert!(window.try_find("diff-ctx-toggle").is_none());
            assert!(window.try_find("diff-search-toggle").is_none());

            // 2. 无暂存但有未暂存/未跟踪变更时，“提交全部变更”按钮启用，未启用 AI 时 AI 按钮禁用
            let submit_btn = window.find("btn-submit-commit");
            assert_ne!(submit_btn.disabled(), Some(true));
            assert!(window.try_find_by_label("提交全部变更").is_some());
            assert_eq!(window.find("btn-ai-commit-msg").disabled(), Some(true));

            // 3. 点击“储藏的变更”切换到双栏储藏浏览器，点击左侧文件自动切回 Diff
            window.click("btn-toggle-stash-browser", cx);
            assert!(app.read(cx).changes_stash_mode);
            assert!(window.try_find("repository-stash-browser").is_some());
            window.click("chg-row-Unstaged-src/app.ts", cx);
            assert!(!app.read(cx).changes_stash_mode);

            // 4. 视图菜单仅包含 2 项（树形切换 + 收起/展开目录），不包含“全部暂存”
            window.click("btn-changes-file-view-menu", cx);
            assert!(window.try_find("menu-changes-toggle-tree").is_some());
            assert!(window.try_find("menu-changes-toggle-dirs").is_some());
            assert!(window.try_find_by_label("全部暂存").is_none());
            window.click("menu-changes-toggle-tree", cx);
            assert_eq!(
                app.read(cx).effective_file_browsing("repo-1").file_view,
                DiffFileView::Tree
            );
        })
        .expect("update test window");
    }
}
