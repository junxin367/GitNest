use crate::app::{CommitInspectorView, GitNestApp, RepoWorkbenchTab};
use crate::history_dialogs::HistoryOpDialogKind;
use crate::icons::{
    icon_branch, icon_check, icon_commit, icon_copy, icon_external, icon_filter, icon_graph,
    icon_history, icon_layers, icon_tag, icon_undo, icon_warning,
};
use crate::theme::{GitNestPalette, dag_lane_color, stash_node_color};
use crate::ui_primitives::{
    AppToastTone, CONTROL_H_COMPACT, GnButtonCursorExt as _, empty_state_block,
    flat_bordered_button, push_app_toast, skeleton_list_rows, style_rect_button,
};
use gitnest_core::{
    BranchInfo, CommitGraphRow, CommitSummary, ExternalToolKind, GitNestCommand,
    HistoryQueryOptions, RepositoryTarget, StashAction, StashEntry, WorkflowAction, WorkflowKind,
    WorkflowProgress,
};
use gitnest_git::{STASH_COLOR_INDEX, layout_commit_dag};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    Icon, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    diff::DiffFile,
    input::Input,
    menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem},
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

const LANE_SPACING: f32 = 16.0;
const LANE_LEFT_PAD: f32 = 16.0;
pub const HISTORY_ROW_HEIGHT: f32 = 32.0;
pub const HISTORY_PAGE_SIZE: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryRefLabel {
    Head {
        key: String,
        name: String,
        active: bool,
        remotes: Vec<String>,
    },
    Remote {
        key: String,
        name: String,
        remote: String,
    },
    Tag {
        key: String,
        name: String,
    },
}

impl HistoryRefLabel {
    pub fn display_ref_name(&self) -> String {
        match self {
            Self::Head { name, .. } | Self::Tag { name, .. } => name.clone(),
            Self::Remote { name, remote, .. } => format!("{remote}/{name}"),
        }
    }
}

pub fn build_history_ref_labels(
    refs: &[String],
    remote_refs: &HashSet<String>,
) -> Vec<HistoryRefLabel> {
    let mut seen = HashSet::new();
    let mut heads: Vec<(String, bool, Vec<String>)> = Vec::new();
    let mut remotes: Vec<(String, String, String)> = Vec::new();
    let mut tags: Vec<String> = Vec::new();

    for raw in refs {
        let dec = raw.trim();
        if dec.is_empty()
            || !seen.insert(dec.to_string())
            || dec.starts_with("stash@")
            || dec == "refs/stash"
            || dec == "stash"
        {
            continue;
        }
        if dec == "HEAD" || dec.starts_with("HEAD -> ") {
            let name = if dec == "HEAD" {
                "HEAD".to_string()
            } else {
                dec["HEAD -> ".len()..].trim().to_string()
            };
            if let Some(slot) = heads.iter_mut().find(|(n, _, _)| n == &name) {
                slot.1 = true;
            } else {
                heads.push((name, true, Vec::new()));
            }
            continue;
        }
        if let Some(t) = dec
            .strip_prefix("tag: ")
            .or_else(|| dec.strip_prefix("refs/tags/"))
        {
            let name = t.trim().to_string();
            if !name.is_empty() && !tags.contains(&name) {
                tags.push(name);
            }
            continue;
        }
        let norm = dec.strip_prefix("refs/").unwrap_or(dec);
        let stripped_rem = norm.strip_prefix("remotes/").unwrap_or(norm);
        let is_remote = dec.starts_with("refs/remotes/")
            || remote_refs.contains(dec)
            || remote_refs.contains(stripped_rem)
            || dec.starts_with("origin/");
        if is_remote && let Some((rem, br)) = stripped_rem.split_once('/') {
            if br.is_empty() || br == "HEAD" {
                continue;
            }
            if let Some(local) = heads.iter_mut().find(|(n, _, _)| n == br) {
                if !local.2.iter().any(|r| r == rem) {
                    local.2.push(rem.to_string());
                }
            } else {
                let key = format!("remote:{rem}/{br}");
                if !remotes.iter().any(|(k, _, _)| k == &key) {
                    remotes.push((key, br.to_string(), rem.to_string()));
                }
            }
            continue;
        }
        let name = norm.strip_prefix("heads/").unwrap_or(norm).to_string();
        if !heads.iter().any(|(n, _, _)| n == &name) {
            heads.push((name, false, Vec::new()));
        }
    }

    // 二次归并：若先遇到 origin/main 后遇到 main，也将 origin 合并进本地分支胶囊
    remotes.retain(|(_, br, rem)| {
        if let Some(local) = heads.iter_mut().find(|(n, _, _)| n == br) {
            if !local.2.iter().any(|r| r == rem) {
                local.2.push(rem.clone());
            }
            false
        } else {
            true
        }
    });

    heads.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    remotes.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.2.cmp(&b.2)));
    tags.sort();

    let mut out = Vec::new();
    for (name, active, rems) in heads {
        out.push(HistoryRefLabel::Head {
            key: format!("head:{name}"),
            name,
            active,
            remotes: rems,
        });
    }
    for (key, name, remote) in remotes {
        out.push(HistoryRefLabel::Remote { key, name, remote });
    }
    for name in tags {
        out.push(HistoryRefLabel::Tag {
            key: format!("tag:{name}"),
            name,
        });
    }
    out
}

pub fn expand_history_menu_refs(labels: &[HistoryRefLabel]) -> Vec<HistoryRefLabel> {
    let mut out = Vec::new();
    for r in labels {
        out.push(r.clone());
        if let HistoryRefLabel::Head { name, remotes, .. } = r {
            for rem in remotes {
                out.push(HistoryRefLabel::Remote {
                    key: format!("remote:{rem}/{name}"),
                    name: name.clone(),
                    remote: rem.clone(),
                });
            }
        }
    }
    out
}

fn branch_priority(name: &str) -> u8 {
    let norm = name
        .strip_prefix("origin/")
        .unwrap_or(name)
        .to_ascii_lowercase();
    match norm.as_str() {
        "test" => 0,
        "master" | "main" => 1,
        "pre" | "pre-production" => 2,
        "pro" | "production" => 3,
        _ => 4,
    }
}

fn is_protected_main_branch(name: &str) -> bool {
    let norm = name.strip_prefix("origin/").unwrap_or(name);
    matches!(
        norm,
        "test" | "pre" | "pre-production" | "pro" | "production" | "master" | "main"
    )
}

pub fn branch_ref_id(b: &BranchInfo) -> String {
    b.full_name.clone().unwrap_or_else(|| {
        if b.is_remote {
            format!("refs/remotes/{}", b.name)
        } else {
            format!("refs/heads/{}", b.name)
        }
    })
}

pub fn filter_history_picker_branches(
    branches: &[BranchInfo],
    query: &str,
    remote_tab: bool,
    selected_refs: &[String],
    show_merged_remote: bool,
) -> (usize, usize, usize, Vec<BranchInfo>, Vec<BranchInfo>, bool) {
    let q = query.trim().to_lowercase();
    let searching = !q.is_empty();
    let local_total = branches.iter().filter(|b| !b.is_remote).count();
    let remote_total = branches.iter().filter(|b| b.is_remote).count();
    let merged_remote_count = branches
        .iter()
        .filter(|b| {
            let rid = branch_ref_id(b);
            b.is_remote
                && b.is_merged
                && !selected_refs.contains(&rid)
                && !selected_refs.contains(&b.name)
                && !is_protected_main_branch(&b.name)
        })
        .count();

    let mut matched: Vec<BranchInfo> = branches
        .iter()
        .filter(|b| {
            if !searching {
                return true;
            }
            let rid = branch_ref_id(b).to_lowercase();
            let up = b.upstream.as_deref().unwrap_or("").to_lowercase();
            b.name.to_lowercase().contains(&q) || rid.contains(&q) || up.contains(&q)
        })
        .cloned()
        .collect();
    matched.sort_by(|a, b| {
        branch_priority(&a.name)
            .cmp(&branch_priority(&b.name))
            .then_with(|| a.name.cmp(&b.name))
    });

    let locals = if searching || !remote_tab {
        matched.iter().filter(|b| !b.is_remote).cloned().collect()
    } else {
        Vec::new()
    };
    let remotes = if searching || remote_tab {
        matched
            .into_iter()
            .filter(|b| {
                if !b.is_remote {
                    return false;
                }
                let rid = branch_ref_id(&b);
                searching
                    || show_merged_remote
                    || !b.is_merged
                    || selected_refs.contains(&rid)
                    || selected_refs.contains(&b.name)
                    || is_protected_main_branch(&b.name)
            })
            .collect()
    } else {
        Vec::new()
    };
    (
        local_total,
        remote_total,
        merged_remote_count,
        locals,
        remotes,
        searching,
    )
}

pub fn format_hist_datetime(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 16
        && trimmed.as_bytes().get(4) == Some(&b'-')
        && trimmed.as_bytes().get(7) == Some(&b'-')
    {
        return format!("{} {}", trimmed[..10].replace('-', "/"), &trimmed[11..16]);
    }
    trimmed.to_string()
}

pub fn history_scope_caption(
    all_branches: bool,
    selected_refs: &[String],
    commit_count: usize,
    current_branch: Option<&str>,
) -> String {
    if all_branches {
        format!("全部分支与 stash · 已加载 {commit_count} 条记录")
    } else if selected_refs.len() > 1 {
        format!(
            "已选 {} 个分支 · 已加载 {commit_count} 条记录",
            selected_refs.len()
        )
    } else if let Some(single) = selected_refs.first() {
        let disp = single
            .strip_prefix("refs/heads/")
            .or_else(|| single.strip_prefix("refs/remotes/"))
            .unwrap_or(single);
        format!("只读快照 · 最近 {commit_count} 条 {disp} 记录")
    } else {
        format!(
            "只读快照 · 最近 {commit_count} 条 {} 记录",
            current_branch.unwrap_or("HEAD")
        )
    }
}

impl GitNestApp {
    pub fn has_active_history_search(&self, cx: &App) -> bool {
        !self
            .history_keyword_input
            .read(cx)
            .value()
            .trim()
            .is_empty()
            || !self.history_author_input.read(cx).value().trim().is_empty()
            || !self.history_since_input.read(cx).value().trim().is_empty()
            || !self.history_until_input.read(cx).value().trim().is_empty()
            || !self.history_path_input.read(cx).value().trim().is_empty()
    }

    pub fn effective_history_selected_refs(&self, target: &RepositoryTarget) -> Vec<String> {
        if self.history_all_branches {
            return Vec::new();
        }
        if !self.history_selected_refs.is_empty() {
            return self.history_selected_refs.clone();
        }
        if let Some(ref single) = self.history_ref_filter {
            return vec![single.clone()];
        }
        if let Some(cur) = self.branches.iter().find(|b| b.is_current && !b.is_remote) {
            return vec![branch_ref_id(cur)];
        }
        if let Some(br) = self
            .runtime_snap
            .snapshots
            .get(&target.key())
            .and_then(|s| s.branch.as_ref())
        {
            return vec![format!("refs/heads/{br}")];
        }
        Vec::new()
    }

    pub fn render_history_workbench(
        &self,
        target: &RepositoryTarget,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let tkey = target.key();
        let has_loaded_once = self.history_loaded_targets.contains(&tkey);

        if !self.history_loading
            && self.history_rows.is_empty()
            && !has_loaded_once
            && let Some(ref err) = self.history_error
        {
            let t_retry = target.clone();
            return div()
                .id("history-read-failure")
                .test_support()
                .size_full()
                .bg(p.surface)
                .child(empty_state_block(
                    icon_warning(),
                    "提交历史暂时不可用",
                    err.clone(),
                    Some(
                        flat_bordered_button(
                            "hist-read-retry",
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                            cx,
                        )
                        .label("重试")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.reload_commit_history(t_retry.clone(), window, cx);
                        }))
                        .into_any_element(),
                    ),
                    p,
                ))
                .into_any_element();
        }

        if self.history_loading && self.history_rows.is_empty() && !has_loaded_once {
            return div()
                .id("history-page-skeleton")
                .test_support()
                .flex()
                .flex_col()
                .size_full()
                .bg(p.surface)
                .child(skeleton_list_rows(9, HISTORY_ROW_HEIGHT, p))
                .into_any_element();
        }

        let snap = self.runtime_snap.snapshots.get(&tkey);
        let wf_opt = snap.map(|s| s.workflow.clone());
        let conflicted_paths: Vec<String> = snap
            .map(|s| {
                s.changes
                    .iter()
                    .filter(|c| c.is_conflicted())
                    .map(|c| c.path.clone())
                    .collect()
            })
            .unwrap_or_default();
        let show_wf_toolbar =
            wf_opt.as_ref().is_some_and(|w| w.kind.is_active()) || !conflicted_paths.is_empty();
        let drawer_open = self.commit_drawer_file.is_some();

        div()
            .id("repository-history-workbench")
            .test_support()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(p.surface)
            .when(show_wf_toolbar, |el| {
                let wf = wf_opt.unwrap_or_default();
                el.child(self.render_history_workflow_toolbar(target, &wf, &conflicted_paths, cx))
            })
            .child(self.render_history_panel_header(target, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .w_full()
                    .flex()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .overflow_hidden()
                            .child(self.render_commit_dag_list(target, cx)),
                    )
                    .when(drawer_open, |el| {
                        el.child(self.render_commit_diff_drawer(cx))
                    })
                    .when(self.history_ref_picker_open, |el| {
                        el.child(self.render_history_ref_picker_popover(target, cx))
                    }),
            )
            .into_any_element()
    }
}

impl GitNestApp {
    pub fn render_history_workflow_toolbar(
        &self,
        target: &RepositoryTarget,
        wf: &WorkflowProgress,
        conflicted_paths: &[String],
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let op_name = match wf.kind {
            WorkflowKind::Merge => "merge",
            WorkflowKind::RebaseInteractive | WorkflowKind::RebaseApply => "rebase",
            WorkflowKind::CherryPick => "cherry-pick",
            WorkflowKind::Revert => "revert",
            WorkflowKind::Am => "am",
            WorkflowKind::Bisect => "bisect",
            WorkflowKind::Normal => "",
        };
        let heading = if wf.kind.is_active() {
            format!("正在进行 {op_name}")
        } else {
            "存在未解决冲突".to_string()
        };
        let guidance = if wf.is_empty_replay {
            if wf.can_keep_empty {
                "当前提交已没有文件变更。请选择跳过当前提交，或保留一条空提交记录后继续。"
            } else {
                "当前提交已没有文件变更。请选择跳过当前提交。"
            }
        } else if wf.no_commit_replay {
            "当前为仅应用变更模式。解决冲突并标记后，继续操作会保留暂存结果，由你手动提交。"
        } else if !conflicted_paths.is_empty() {
            "编辑并保存冲突文件后，将文件标记为已解决。所有冲突解决后可以继续操作。"
        } else {
            "当前操作尚未完成。可继续完成提交，或中止并恢复操作前的状态。"
        };

        let wt_root = self
            .runtime_snap
            .workspace
            .find_worktree(&target.worktree_id)
            .map(|w| w.path.clone())
            .unwrap_or_default();
        let preferred_ed: Option<ExternalToolKind> = {
            let candidate = self.preferred_editor_kind();
            self.discovered_tools
                .iter()
                .any(|t| !t.kind.is_terminal() && t.kind != ExternalToolKind::Explorer)
                .then_some(candidate)
        };

        let can_continue = wf.kind.is_active()
            && conflicted_paths.is_empty()
            && !wf.is_empty_replay
            && wf.continue_blocked_reason.is_none();
        let can_skip = matches!(
            wf.kind,
            WorkflowKind::RebaseInteractive
                | WorkflowKind::RebaseApply
                | WorkflowKind::CherryPick
                | WorkflowKind::Revert
        );
        let (t_cont, t_skip, t_keep, t_abort) = (
            target.clone(),
            target.clone(),
            target.clone(),
            target.clone(),
        );

        div()
            .id("repository-workflow-toolbar")
            .test_support()
            .w_full()
            .px_3()
            .py_2p5()
            .bg(p.yellow_soft)
            .border_b_1()
            .border_color(p.yellow.opacity(0.38))
            .flex()
            .flex_col()
            .gap_2()
            .text_xs()
            .child(div().font_semibold().text_color(p.text).child(heading))
            .when_some(wf.current_commit_hash.as_ref(), |el, ch| {
                let short: String = ch.chars().take(12).collect();
                let subj = wf.current_commit_subject.clone().unwrap_or_default();
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_color(p.text_soft)
                        .child("当前提交：")
                        .child(div().font_family("Cascadia Code").child(short))
                        .child(div().truncate().child(subj)),
                )
            })
            .child(div().text_color(p.text_soft).child(guidance))
            .when_some(wf.continue_blocked_reason.clone(), |el, reason| {
                el.child(div().text_color(p.red).child(reason))
            })
            .when(
                wf.is_empty_replay && !wf.can_keep_empty && wf.continue_blocked_reason.is_none(),
                |el| {
                    el.child(
                        div()
                            .text_color(p.muted)
                            .child("此重放方式仅支持跳过空提交；如需保留，请在终端处理。"),
                    )
                },
            )
            .children(conflicted_paths.iter().enumerate().map(|(ix, path)| {
                let t_res = target.clone();
                let p_res = path.clone();
                let abs_path = std::path::Path::new(&wt_root)
                    .join(path)
                    .to_string_lossy()
                    .into_owned();
                div()
                    .id(("wf-conflict-row", ix))
                    .test_support()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2p5()
                    .py_1()
                    .rounded(px(6.))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border_soft)
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .font_family("Cascadia Code")
                            .text_color(p.text)
                            .child(path.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                flat_bordered_button(
                                    ("wf-open-editor", ix),
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                    cx,
                                )
                                .label("打开编辑器")
                                .gn_disabled(preferred_ed.is_none())
                                .tooltip(if let Some(ed) = preferred_ed {
                                    format!("使用 {} 打开", ed.label())
                                } else {
                                    "请在设置中配置可用编辑器".into()
                                })
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        if let Some(ed) = preferred_ed {
                                            this.launch_external_tool(ed, &abs_path, window, cx);
                                        }
                                    },
                                )),
                            )
                            .child(
                                flat_bordered_button(
                                    ("wf-mark-resolved", ix),
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                    cx,
                                )
                                .label("标记已解决")
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.execute_workflow_command_direct(
                                            t_res.clone(),
                                            GitNestCommand::MarkConflictsResolved {
                                                target: t_res.clone(),
                                                paths: vec![p_res.clone()],
                                            },
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                            ),
                    )
            }))
            .when(wf.kind.is_active(), |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child({
                            let op_cont = op_name.to_string();
                            style_rect_button(
                                Button::new("wf-continue").primary(),
                                CONTROL_H_COMPACT,
                                true,
                                1200.0,
                            )
                            .gn_disabled(!can_continue)
                            .label(format!("继续 {op_name}"))
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.open_workflow_step_confirm_dialog(
                                        t_cont.clone(),
                                        WorkflowAction::Continue,
                                        op_cont.clone(),
                                        window,
                                        cx,
                                    );
                                },
                            ))
                        })
                        .when(can_skip, |row| {
                            let op_skip = op_name.to_string();
                            let op_keep = op_name.to_string();
                            row.child(
                                flat_bordered_button(
                                    "wf-skip",
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                    cx,
                                )
                                .label("跳过当前提交")
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.open_workflow_step_confirm_dialog(
                                            t_skip.clone(),
                                            WorkflowAction::Skip,
                                            op_skip.clone(),
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                            )
                            .when(wf.is_empty_replay, |erow| {
                                erow.child(
                                    flat_bordered_button(
                                        "wf-keep-empty",
                                        CONTROL_H_COMPACT,
                                        true,
                                        1200.0,
                                        cx,
                                    )
                                    .gn_disabled(!wf.can_keep_empty)
                                    .label("保留空提交")
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.open_workflow_step_confirm_dialog(
                                                t_keep.clone(),
                                                WorkflowAction::KeepEmpty,
                                                op_keep.clone(),
                                                window,
                                                cx,
                                            );
                                        },
                                    )),
                                )
                            })
                        })
                        .child({
                            let op_abort = op_name.to_string();
                            flat_bordered_button("wf-abort", CONTROL_H_COMPACT, true, 1200.0, cx)
                                .label(format!("中止 {op_name}"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_workflow_step_confirm_dialog(
                                        t_abort.clone(),
                                        WorkflowAction::Abort,
                                        op_abort.clone(),
                                        window,
                                        cx,
                                    );
                                }))
                        }),
                )
            })
    }

    fn render_history_panel_header(
        &self,
        target: &RepositoryTarget,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let has_search = self.has_active_history_search(cx);
        let snap = self.runtime_snap.snapshots.get(&target.key());
        let cur_branch = snap.and_then(|s| s.branch.clone());
        let head_hash = snap
            .map(|s| s.head.clone())
            .filter(|h| !h.is_empty() && h != "(unborn)");
        let head_is_root = head_hash
            .as_ref()
            .and_then(|hh| self.history_rows.iter().find(|r| &r.commit.hash == hh))
            .is_some_and(|r| r.commit.parent_hashes.is_empty());

        let selected_refs = self.effective_history_selected_refs(target);
        let selected_name = if self.history_all_branches {
            "Show All".to_string()
        } else if selected_refs.len() > 1 {
            format!("已选 {} 个分支", selected_refs.len())
        } else if let Some(single) = selected_refs.first() {
            self.branches
                .iter()
                .find(|b| branch_ref_id(b) == *single || b.name == *single)
                .map(|b| b.name.clone())
                .unwrap_or_else(|| {
                    single
                        .strip_prefix("refs/heads/")
                        .or_else(|| single.strip_prefix("refs/remotes/"))
                        .unwrap_or(single)
                        .to_string()
                })
        } else {
            "Show All".to_string()
        };

        let caption = if self.history_loading && !self.history_loading_more {
            "正在查询提交历史…".to_string()
        } else if has_search {
            format!("全历史搜索 · 已加载 {} 条匹配提交", self.history_rows.len())
        } else {
            history_scope_caption(
                self.history_all_branches,
                &selected_refs,
                self.history_rows.len(),
                cur_branch.as_deref(),
            )
        };

        let entity = cx.entity().clone();
        let t_ops = target.clone();
        let hh_ops = head_hash.clone();

        div()
            .flex()
            .flex_col()
            .w_full()
            .bg(p.surface)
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
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .overflow_hidden()
                            .child(div().text_color(p.accent).child(icon_history().xsmall()))
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child("提交历史"),
                            )
                            .child(
                                div()
                                    .id("history-scope-caption")
                                    .test_support()
                                    .text_xs()
                                    .truncate()
                                    .text_color(p.muted)
                                    .child(caption),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .flex_shrink_0()
                            .child(
                                flat_bordered_button(
                                    "hist-commit-ops",
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                    cx,
                                )
                                .label("提交操作")
                                .tooltip("操作当前工作区的最近提交（HEAD）")
                                .dropdown_caret(true)
                                .gn_disabled(head_hash.is_none())
                                .dropdown_menu_with_anchor(
                                    Anchor::TopRight,
                                    move |menu, _, _| {
                                        let (e_am, e_un) = (entity.clone(), entity.clone());
                                        let (t_am, t_un) = (t_ops.clone(), t_ops.clone());
                                        let (h_am, h_un) = (hh_ops.clone(), hh_ops.clone());
                                        menu.min_w(px(252.))
                                            .max_w(px(400.))
                                            .label("当前工作区 · 最近提交 HEAD")
                                            .item(
                                                PopupMenuItem::new("修改最近一次提交（Amend）…")
                                                    .icon(icon_commit().small())
                                                    .on_click(move |_, window, cx| {
                                                        e_am.update(cx, |app, cx| {
                                                            app.open_history_amend_dialog(
                                                                t_am.clone(),
                                                                h_am.clone(),
                                                                window,
                                                                cx,
                                                            );
                                                        });
                                                    }),
                                            )
                                            .item(
                                                PopupMenuItem::new("撤销最近提交（保留修改）…")
                                                    .icon(icon_undo().small())
                                                    .disabled(head_is_root)
                                                    .on_click(move |_, window, cx| {
                                                        e_un.update(cx, |app, cx| {
                                                            app.open_history_undo_commit_dialog(
                                                                t_un.clone(),
                                                                h_un.clone(),
                                                                window,
                                                                cx,
                                                            );
                                                        });
                                                    }),
                                            )
                                    },
                                ),
                            )
                            .child(div().text_xs().text_color(p.muted).child("查看"))
                            .child(
                                flat_bordered_button(
                                    "hist-ref-dropdown",
                                    CONTROL_H_COMPACT,
                                    true,
                                    1200.0,
                                    cx,
                                )
                                .icon(if self.history_all_branches {
                                    icon_graph().xsmall()
                                } else {
                                    icon_branch().xsmall()
                                })
                                .label(selected_name)
                                .dropdown_caret(true)
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.history_ref_picker_open =
                                            !this.history_ref_picker_open;
                                        if this.history_ref_picker_open {
                                            this.history_ref_remote_tab = false;
                                            this.history_show_merged_remote = false;
                                            this.history_ref_search_input
                                                .update(cx, |s, cx| s.set_value("", window, cx));
                                            let fh = this
                                                .history_ref_search_input
                                                .read(cx)
                                                .focus_handle(cx);
                                            window.focus(&fh, cx);
                                        }
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                if self.history_filter_open || has_search {
                                    style_rect_button(
                                        Button::new("hist-filter-toggle").primary(),
                                        CONTROL_H_COMPACT,
                                        true,
                                        1200.0,
                                    )
                                } else {
                                    flat_bordered_button(
                                        "hist-filter-toggle",
                                        CONTROL_H_COMPACT,
                                        true,
                                        1200.0,
                                        cx,
                                    )
                                }
                                .icon(icon_filter().xsmall())
                                .label(if has_search {
                                    "筛选 · 已应用"
                                } else {
                                    "筛选"
                                })
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.history_ref_picker_open = false;
                                        this.history_filter_open = !this.history_filter_open;
                                        if this.history_filter_open {
                                            let fh = this
                                                .history_keyword_input
                                                .read(cx)
                                                .focus_handle(cx);
                                            window.focus(&fh, cx);
                                        }
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            )
            .when(self.history_filter_open, |el| {
                el.child(self.render_history_filter_form(target, cx))
            })
    }

    fn render_history_filter_form(
        &self,
        target: &RepositoryTarget,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let (t_enter, t_submit, t_clear) = (target.clone(), target.clone(), target.clone());
        div()
            .id("history-filter-bar")
            .test_support()
            .w_full()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(p.border_soft)
            .bg(p.surface)
            .flex()
            .flex_col()
            .gap_1p5()
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                let k = ev.keystroke.key.as_str();
                if k.eq_ignore_ascii_case("enter") {
                    this.history_limit = HISTORY_PAGE_SIZE;
                    this.reload_commit_history(t_enter.clone(), window, cx);
                } else if k.eq_ignore_ascii_case("escape") {
                    this.history_filter_open = false;
                    window.focus(&this.root_focus, cx);
                    cx.notify();
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div().w(px(210.)).child(
                            Input::new(&self.history_keyword_input)
                                .h(px(CONTROL_H_COMPACT))
                                .cleanable(true)
                                .prefix(IconName::Search),
                        ),
                    )
                    .child(
                        div().w(px(118.)).child(
                            Input::new(&self.history_author_input)
                                .h(px(CONTROL_H_COMPACT))
                                .cleanable(true),
                        ),
                    )
                    .child(
                        div().w(px(136.)).child(
                            Input::new(&self.history_since_input)
                                .h(px(CONTROL_H_COMPACT))
                                .cleanable(true),
                        ),
                    )
                    .child(
                        div().w(px(136.)).child(
                            Input::new(&self.history_until_input)
                                .h(px(CONTROL_H_COMPACT))
                                .cleanable(true),
                        ),
                    )
                    .child(
                        div().w(px(132.)).child(
                            Input::new(&self.history_path_input)
                                .h(px(CONTROL_H_COMPACT))
                                .cleanable(true),
                        ),
                    )
                    .child(
                        style_rect_button(
                            Button::new("hist-filter-submit").primary(),
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                        )
                        .label("搜索历史")
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.history_limit = HISTORY_PAGE_SIZE;
                                this.reload_commit_history(t_submit.clone(), window, cx);
                            },
                        )),
                    )
                    .child(
                        flat_bordered_button(
                            "hist-filter-reset",
                            CONTROL_H_COMPACT,
                            true,
                            1200.0,
                            cx,
                        )
                        .label("清除条件")
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.clear_history_filters_and_reload(t_clear.clone(), window, cx);
                            },
                        )),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(p.muted)
                    .child("搜索所选引用的完整历史，匹配提交说明、作者或邮箱。"),
            )
    }
}

impl GitNestApp {
    fn render_history_ref_picker_popover(
        &self,
        target: &RepositoryTarget,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let q = self.history_ref_search_input.read(cx).value().to_string();
        let selected_refs = self.effective_history_selected_refs(target);
        let is_all = self.history_all_branches;
        let remote_tab = self.history_ref_remote_tab;
        let show_merged = self.history_show_merged_remote;
        let (local_cnt, remote_cnt, merged_rem_cnt, locals, remotes, searching) =
            filter_history_picker_branches(
                &self.branches,
                &q,
                remote_tab,
                &selected_refs,
                show_merged,
            );
        let visible_total = locals.len() + remotes.len();
        let footer_text = if is_all || selected_refs.is_empty() {
            "查看全部引用".to_string()
        } else if selected_refs.len() == 1 {
            "已选择 1 个分支".to_string()
        } else {
            format!("已选择 {} 个分支", selected_refs.len())
        };
        let t_all = target.clone();
        let t_loc = target.clone();
        let t_rem = target.clone();

        div()
            .id("history-ref-picker-popover")
            .test_support()
            .absolute()
            .top(px(4.))
            .right(px(86.))
            .w(px(300.))
            .max_h(px(420.))
            .rounded(px(10.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .shadow_md()
            .flex()
            .flex_col()
            .overflow_hidden()
            .text_xs()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .p_2()
                    .border_b_1()
                    .border_color(p.border_soft)
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        Input::new(&self.history_ref_search_input)
                            .h(px(CONTROL_H_COMPACT))
                            .cleanable(true)
                            .prefix(IconName::Search),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .id("hist-ref-tab-local")
                                            .test_support()
                                            .px_2()
                                            .py_0p5()
                                            .rounded(px(6.))
                                            .cursor_pointer()
                                            .bg(if !remote_tab {
                                                p.accent_soft
                                            } else {
                                                transparent_black()
                                            })
                                            .font_semibold()
                                            .text_color(if !remote_tab { p.text } else { p.muted })
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.history_ref_remote_tab = false;
                                                this.history_ref_search_input
                                                    .update(cx, |s, cx| {
                                                        s.set_value("", window, cx)
                                                    });
                                                cx.notify();
                                            }))
                                            .child(format!("本地分支 {local_cnt}")),
                                    )
                                    .child(div().text_color(p.muted).child("/"))
                                    .child(
                                        div()
                                            .id("hist-ref-tab-remote")
                                            .test_support()
                                            .px_2()
                                            .py_0p5()
                                            .rounded(px(6.))
                                            .cursor_pointer()
                                            .bg(if remote_tab {
                                                p.accent_soft
                                            } else {
                                                transparent_black()
                                            })
                                            .font_semibold()
                                            .text_color(if remote_tab { p.text } else { p.muted })
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.history_ref_remote_tab = true;
                                                this.history_ref_search_input
                                                    .update(cx, |s, cx| {
                                                        s.set_value("", window, cx)
                                                    });
                                                cx.notify();
                                            }))
                                            .child(format!("远程分支 {remote_cnt}")),
                                    ),
                            )
                            .when(remote_tab && !searching && merged_rem_cnt > 0, |el| {
                                el.child(
                                    div()
                                        .id("hist-ref-toggle-merged")
                                        .test_support()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(px(6.))
                                        .cursor_pointer()
                                        .text_color(p.accent)
                                        .hover(|s| s.bg(p.surface_hover))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.history_show_merged_remote =
                                                !this.history_show_merged_remote;
                                            cx.notify();
                                        }))
                                        .child(if show_merged {
                                            "隐藏已合并".to_string()
                                        } else {
                                            format!("显示已合并 {merged_rem_cnt}")
                                        }),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .id("history-ref-menu-list")
                    .flex_1()
                    .max_h(px(300.))
                    .overflow_y_scrollbar()
                    .p_1p5()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .when(!searching, |el| {
                        el.child(
                            div()
                                .id("hist-ref-opt-show-all")
                                .test_support()
                                .px_2()
                                .py_1p5()
                                .rounded(px(6.))
                                .cursor_pointer()
                                .bg(if is_all {
                                    p.accent_soft
                                } else {
                                    transparent_black()
                                })
                                .hover(|s| s.bg(p.surface_hover))
                                .flex()
                                .items_center()
                                .justify_between()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.history_all_branches = true;
                                    this.history_ref_filter = None;
                                    this.history_selected_refs.clear();
                                    this.history_ref_picker_open = false;
                                    this.history_limit = HISTORY_PAGE_SIZE;
                                    this.reload_commit_history(t_all.clone(), window, cx);
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(icon_graph().small())
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .child(
                                                    div()
                                                        .font_semibold()
                                                        .text_color(p.text)
                                                        .child("Show All"),
                                                )
                                                .child(
                                                    div()
                                                        .text_color(p.muted)
                                                        .child("全部分支与 stash"),
                                                ),
                                        ),
                                )
                                .when(is_all, |cel| {
                                    cel.child(
                                        div().text_color(p.accent).child(icon_check().small()),
                                    )
                                }),
                        )
                        .child(div().h(px(1.)).my_1().bg(p.border_soft))
                    })
                    .when(searching && !locals.is_empty(), |el| {
                        el.child(div().px_2().py_0p5().text_color(p.muted).child("本地分支"))
                    })
                    .children(locals.into_iter().map(|b| {
                        self.render_ref_picker_branch_item(&t_loc, b, &selected_refs, is_all, p, cx)
                    }))
                    .when(searching && !remotes.is_empty(), |el| {
                        el.child(div().px_2().py_0p5().text_color(p.muted).child("远程分支"))
                    })
                    .children(remotes.into_iter().map(|b| {
                        self.render_ref_picker_branch_item(&t_rem, b, &selected_refs, is_all, p, cx)
                    }))
                    .when(visible_total == 0, |el| {
                        el.child(
                            div()
                                .id("history-ref-empty")
                                .test_support()
                                .py_4()
                                .text_center()
                                .text_color(p.muted)
                                .child("没有匹配的分支"),
                        )
                    }),
            )
            .child(
                div()
                    .px_3()
                    .py_1p5()
                    .border_t_1()
                    .border_color(p.border_soft)
                    .bg(p.surface_2)
                    .text_color(p.muted)
                    .child(footer_text),
            )
    }

    fn render_ref_picker_branch_item(
        &self,
        target: &RepositoryTarget,
        branch: BranchInfo,
        selected_refs: &[String],
        is_all: bool,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let rid = branch_ref_id(&branch);
        let checked =
            !is_all && (selected_refs.contains(&rid) || selected_refs.contains(&branch.name));
        let t = target.clone();
        let rid_click = rid.clone();
        let bname = branch.name.clone();
        let upstream = (!branch.is_remote)
            .then(|| branch.upstream.clone())
            .flatten();

        div()
            .id(SharedString::from(format!("hist-ref-opt-{rid}")))
            .test_support()
            .px_2()
            .py_1p5()
            .rounded(px(6.))
            .cursor_pointer()
            .bg(if checked {
                p.accent_soft
            } else {
                transparent_black()
            })
            .hover(|s| s.bg(p.surface_hover))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .on_click(cx.listener(move |this, _, window, cx| {
                let mut cur = if this.history_all_branches {
                    Vec::new()
                } else {
                    this.effective_history_selected_refs(&t)
                };
                if let Some(pos) = cur.iter().position(|x| x == &rid_click || x == &bname) {
                    cur.remove(pos);
                } else {
                    cur.push(rid_click.clone());
                }
                if cur.is_empty() {
                    this.history_all_branches = true;
                    this.history_ref_filter = None;
                    this.history_selected_refs.clear();
                } else {
                    this.history_all_branches = false;
                    this.history_ref_filter = (cur.len() == 1).then(|| cur[0].clone());
                    this.history_selected_refs = cur;
                }
                this.history_limit = HISTORY_PAGE_SIZE;
                this.reload_commit_history(t.clone(), window, cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .overflow_hidden()
                    .child(icon_branch().small())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .overflow_hidden()
                            .child(
                                div()
                                    .font_semibold()
                                    .truncate()
                                    .text_color(p.text)
                                    .child(branch.name),
                            )
                            .when_some(upstream, |uel, up| {
                                uel.child(
                                    div()
                                        .truncate()
                                        .text_color(p.muted)
                                        .child(format!("跟踪 {up}")),
                                )
                            }),
                    ),
            )
            .when(checked, |cel| {
                cel.child(div().text_color(p.accent).child(icon_check().small()))
            })
    }

    fn render_commit_dag_list(
        &self,
        target: &RepositoryTarget,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let has_search = self.has_active_history_search(cx);

        if self.history_rows.is_empty() {
            if self.history_loading {
                return skeleton_list_rows(8, HISTORY_ROW_HEIGHT, p).into_any_element();
            }
            if let Some(ref err) = self.history_error {
                return empty_state_block(icon_warning(), "提交历史切换失败", err.clone(), None, p)
                    .into_any_element();
            }
            if has_search {
                return div()
                    .id("history-empty-no-match")
                    .test_support()
                    .size_full()
                    .child(empty_state_block(
                        Icon::new(IconName::Search),
                        "没有匹配的提交",
                        "已搜索所选引用的完整历史，可修改搜索条件后重试。",
                        None,
                        p,
                    ))
                    .into_any_element();
            }
            return div()
                .id("history-empty-no-commits")
                .test_support()
                .size_full()
                .child(empty_state_block(
                    icon_history(),
                    "该引用暂无提交历史",
                    "可选择其他本地或远程引用查看。",
                    None,
                    p,
                ))
                .into_any_element();
        }

        let max_lanes_seen = self
            .history_rows
            .iter()
            .map(|r| r.max_lanes)
            .max()
            .unwrap_or(1)
            .clamp(1, 12);
        let graph_col_w =
            (LANE_LEFT_PAD + ((max_lanes_seen - 1) as f32) * LANE_SPACING + 20.0).max(64.0);
        let total_rows = self.history_rows.len();
        let entity = cx.entity().clone();
        let t_list = target.clone();
        let t_retry = target.clone();
        let status_footer = if self.history_load_more_error.is_some() {
            div()
                .id("history-scroll-status")
                .test_support()
                .h(px(30.))
                .px_3()
                .border_t_1()
                .border_color(p.border_soft)
                .bg(p.surface)
                .flex()
                .items_center()
                .justify_center()
                .gap_2()
                .text_xs()
                .text_color(p.yellow)
                .child(icon_warning().xsmall())
                .child("后续记录加载失败，已保留当前记录。")
                .child(
                    flat_bordered_button("hist-more-retry", CONTROL_H_COMPACT, true, 1200.0, cx)
                        .label("重试")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.load_more_commit_history(t_retry.clone(), window, cx);
                        })),
                )
        } else {
            let txt = if self.history_loading || self.history_loading_more {
                "正在加载记录…"
            } else if self.history_has_more {
                "向下滚动以继续查看"
            } else {
                "已显示全部记录"
            };
            div()
                .id("history-scroll-status")
                .test_support()
                .h(px(28.))
                .px_3()
                .border_t_1()
                .border_color(p.border_soft)
                .bg(p.surface)
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(p.muted)
                .child(txt)
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.history_ref_picker_open {
                        this.history_ref_picker_open = false;
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .h(px(32.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .pr_3()
                    .overflow_hidden()
                    .bg(p.surface_2)
                    .border_b_1()
                    .border_color(p.border_soft)
                    .text_xs()
                    .font_medium()
                    .text_color(p.muted)
                    .child(
                        div()
                            .w(px(graph_col_w))
                            .flex_shrink_0()
                            .pl_2()
                            .whitespace_nowrap()
                            .child("关系图"),
                    )
                    .child(div().flex_1().min_w_0().truncate().child("提交说明"))
                    .child(div().w(px(116.)).flex_shrink_0().child("提交时间"))
                    .child(div().w(px(92.)).flex_shrink_0().child("作者"))
                    .child(div().w(px(64.)).flex_shrink_0().child("提交")),
            )
            .child(
                uniform_list(
                    "history-dag-uniform-list",
                    total_rows,
                    move |range: Range<usize>, window, cx| {
                        let should_load_more = {
                            let app = entity.read(cx);
                            app.history_has_more
                                && !app.history_loading
                                && !app.history_loading_more
                                && app.history_load_more_error.is_none()
                                && range.end + 20 >= app.history_rows.len()
                        };
                        if should_load_more {
                            let ent_more = entity.clone();
                            let t_more = t_list.clone();
                            let wh = window.window_handle();
                            cx.defer(move |cx| {
                                let _ = wh.update(cx, |_, window, cx| {
                                    ent_more.update(cx, |app, cx| {
                                        app.load_more_commit_history(t_more, window, cx);
                                    });
                                });
                            });
                        }
                        let remote_set: HashSet<String> = entity
                            .read(cx)
                            .branches
                            .iter()
                            .filter(|b| b.is_remote)
                            .map(|b| b.name.clone())
                            .collect();
                        let loaded_hashes: HashSet<String> = entity
                            .read(cx)
                            .history_rows
                            .iter()
                            .map(|r| r.commit.hash.clone())
                            .collect();

                        range
                            .filter_map(|ix| {
                                let row = entity.read(cx).history_rows.get(ix).cloned()?;
                                Some(entity.update(cx, |app, cx| {
                                    app.render_single_dag_row(
                                        ix,
                                        &row,
                                        graph_col_w,
                                        &t_list,
                                        &remote_set,
                                        &loaded_hashes,
                                        cx,
                                    )
                                    .into_any_element()
                                }))
                            })
                            .collect()
                    },
                )
                .flex_1()
                .w_full()
                .track_scroll(&self.history_scroll_handle),
            )
            .child(status_footer)
            .into_any_element()
    }
}

#[derive(Clone)]
struct HistoryMenuCtx {
    target: RepositoryTarget,
    commit: CommitSummary,
    current_branch: String,
    head_hash: Option<String>,
    worktree_path: Option<String>,
    branches: Vec<BranchInfo>,
    expanded_refs: Vec<HistoryRefLabel>,
}

impl GitNestApp {
    #[allow(clippy::too_many_arguments)]
    fn render_single_dag_row(
        &self,
        ix: usize,
        row: &CommitGraphRow,
        graph_col_w: f32,
        target: &RepositoryTarget,
        remote_set: &HashSet<String>,
        loaded_hashes: &HashSet<String>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = GitNestPalette::from_cx(cx);
        let is_selected = self.history_detail_open
            && self.inspector_open
            && self.selected_commit_hash.as_deref() == Some(row.commit.hash.as_str());
        let hash = row.commit.hash.clone();
        let hash_copy = hash.clone();
        let short_hash = row.commit.short_hash.clone();
        let is_stash = row.commit.is_stash || row.commit.stash_ref.is_some();
        let stash_ref = row.commit.stash_ref.clone().or_else(|| {
            row.commit
                .refs
                .iter()
                .find(|r| r.starts_with("stash@{"))
                .cloned()
        });
        let ref_labels = build_history_ref_labels(&row.commit.refs, remote_set);
        let expanded_refs = expand_history_menu_refs(&ref_labels);
        let snap = self.runtime_snap.snapshots.get(&target.key());
        let head_hash = snap
            .map(|s| s.head.clone())
            .filter(|h| !h.is_empty() && h != "(unborn)");
        let cur_branch = snap
            .and_then(|s| s.branch.clone())
            .or_else(|| {
                self.branches
                    .iter()
                    .find(|b| b.is_current && !b.is_remote)
                    .map(|b| b.name.clone())
            })
            .unwrap_or_else(|| "当前分支".into());
        let wt_path = self
            .runtime_snap
            .workspace
            .find_worktree(&target.worktree_id)
            .map(|w| w.path.clone());
        let menu_ctx = HistoryMenuCtx {
            target: target.clone(),
            commit: row.commit.clone(),
            current_branch: cur_branch,
            head_hash: head_hash.clone(),
            worktree_path: wt_path,
            branches: self.branches.clone(),
            expanded_refs,
        };

        let has_missing_parent = !self.history_has_more
            && row
                .commit
                .parent_hashes
                .iter()
                .any(|ph| !loaded_hashes.contains(ph));
        let is_head_node = head_hash.as_deref() == Some(hash.as_str())
            || ref_labels
                .iter()
                .any(|r| matches!(r, HistoryRefLabel::Head { active: true, .. }));
        let ts_raw = row
            .commit
            .committed_at
            .as_deref()
            .unwrap_or(&row.commit.authored_at);
        let entity = cx.entity().clone();
        let t_click = target.clone();
        let row_graph = row.clone();
        let mctx_row = menu_ctx.clone();
        let stash_for_menu = stash_ref.clone();

        div()
            .id(("dag-row", ix))
            .test_support()
            .flex()
            .items_center()
            .gap_2()
            .w_full()
            .h(px(HISTORY_ROW_HEIGHT))
            .pr_3()
            .border_b_1()
            .border_color(p.border_soft)
            .cursor_pointer()
            .bg(if is_selected {
                p.accent_soft
            } else {
                p.surface
            })
            .when(!is_selected, |el| el.hover(|s| s.bg(p.surface_hover)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_history_commit(t_click.clone(), hash.clone(), window, cx);
            }))
            .context_menu({
                let ent = entity.clone();
                move |menu, window, cx| {
                    if is_stash {
                        build_stash_row_context_menu(
                            menu,
                            ent.clone(),
                            &mctx_row,
                            stash_for_menu.as_deref().unwrap_or("stash@{0}"),
                        )
                    } else {
                        build_commit_row_context_menu(menu, window, cx, ent.clone(), &mctx_row)
                    }
                }
            })
            .child(
                div()
                    .w(px(graph_col_w))
                    .h_full()
                    .relative()
                    .flex_shrink_0()
                    .child(render_dag_lane_canvas(
                        row_graph,
                        is_head_node,
                        has_missing_parent,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .children(render_inline_ref_badges(
                        ix,
                        stash_ref.as_deref(),
                        &ref_labels,
                        entity,
                        &menu_ctx,
                        p,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .font_medium()
                            .truncate()
                            .text_color(p.text)
                            .child(row.commit.subject.clone()),
                    ),
            )
            .child(
                div()
                    .w(px(116.))
                    .flex_shrink_0()
                    .text_xs()
                    .truncate()
                    .text_color(p.muted)
                    .child(format_hist_datetime(ts_raw)),
            )
            .child(
                div()
                    .w(px(92.))
                    .flex_shrink_0()
                    .text_xs()
                    .truncate()
                    .text_color(p.muted)
                    .child(row.commit.author_name.clone()),
            )
            .child(
                div()
                    .id(("dag-sha", ix))
                    .test_support()
                    .w(px(64.))
                    .flex_shrink_0()
                    .font_family("Cascadia Code")
                    .text_xs()
                    .text_color(p.muted)
                    .hover(|s| s.text_color(p.accent))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        cx.write_to_clipboard(ClipboardItem::new_string(hash_copy.clone()));
                        push_app_toast(
                            window,
                            cx,
                            "已复制到剪贴板",
                            hash_copy.clone(),
                            AppToastTone::Success,
                        );
                    })
                    .child(short_hash),
            )
    }
}

fn lane_color_for(color_ix: usize, cx: &App) -> Hsla {
    if color_ix == STASH_COLOR_INDEX {
        stash_node_color(cx)
    } else {
        dag_lane_color(color_ix, cx)
    }
}

fn render_dag_lane_canvas(
    row: CommitGraphRow,
    is_head_node: bool,
    has_missing_parent: bool,
) -> impl IntoElement {
    canvas(
        move |bounds, _window, _cx| bounds,
        move |_bounds, bounds, window, cx| {
            let h = f32::from(bounds.size.height);
            let mid_y = h * 0.5;
            let lane_x = |lane: usize| LANE_LEFT_PAD + (lane.min(11) as f32) * LANE_SPACING;
            let pt = |x: f32, y: f32| point(bounds.origin.x + px(x), bounds.origin.y + px(y));

            for &(lane, col_ix) in &row.active_vertical_lanes {
                let x = lane_x(lane);
                let mut pb = PathBuilder::stroke(px(1.75));
                pb.move_to(pt(x, 0.0));
                pb.line_to(pt(x, h));
                if let Ok(path) = pb.build() {
                    window.paint_path(path, lane_color_for(col_ix, cx));
                }
            }

            let cx_x = lane_x(row.commit_lane);
            let is_stash = row.commit.is_stash || row.commit.stash_ref.is_some();
            let main_color = if is_stash {
                stash_node_color(cx)
            } else {
                lane_color_for(row.color_index, cx)
            };

            if !is_stash {
                let mut top_pb = PathBuilder::stroke(px(1.8));
                top_pb.move_to(pt(cx_x, 0.0));
                top_pb.line_to(pt(cx_x, mid_y));
                if let Ok(path) = top_pb.build() {
                    window.paint_path(path, main_color);
                }
            }
            if !row.commit.parent_hashes.is_empty() && !is_stash {
                let mut bot_pb = PathBuilder::stroke(px(1.8));
                bot_pb.move_to(pt(cx_x, mid_y));
                bot_pb.line_to(pt(cx_x, h));
                if let Ok(path) = bot_pb.build() {
                    window.paint_path(path, main_color);
                }
            }

            for edge in &row.merge_curves_in {
                let from_x = lane_x(edge.from_lane);
                let to_x = lane_x(edge.to_lane);
                let mut pb = PathBuilder::stroke(px(1.75));
                pb.move_to(pt(from_x, 0.0));
                pb.cubic_bezier_to(pt(to_x, mid_y), pt(from_x, 12.0), pt(to_x, 12.0));
                if let Ok(path) = pb.build() {
                    window.paint_path(path, lane_color_for(edge.color_index, cx));
                }
            }

            for edge in &row.branch_curves_out {
                let from_x = lane_x(edge.from_lane);
                let to_x = lane_x(edge.to_lane);
                let mut pb = PathBuilder::stroke(px(1.75));
                pb.move_to(pt(from_x, mid_y));
                pb.cubic_bezier_to(pt(to_x, h), pt(from_x, 24.0), pt(to_x, 24.0));
                if let Ok(path) = pb.build() {
                    window.paint_path(path, lane_color_for(edge.color_index, cx));
                }
            }

            if has_missing_parent {
                let mut b_pb = PathBuilder::stroke(px(1.4));
                b_pb.move_to(pt(cx_x, mid_y));
                b_pb.line_to(pt(cx_x + 6.0, h - 2.0));
                if let Ok(path) = b_pb.build() {
                    window.paint_path(path, main_color.opacity(0.6));
                }
            }

            let is_merge = row.commit.parent_hashes.len() > 1;
            let r = if is_stash || is_merge {
                4.5_f32
            } else {
                3.5_f32
            };
            let mut circle_pb = PathBuilder::fill();
            let steps = 16;
            for s in 0..steps {
                let ang = (s as f32) * std::f32::consts::TAU / (steps as f32);
                let p = pt(cx_x + r * ang.cos(), mid_y + r * ang.sin());
                if s == 0 {
                    circle_pb.move_to(p);
                } else {
                    circle_pb.line_to(p);
                }
            }
            circle_pb.close();
            if let Ok(path) = circle_pb.build() {
                window.paint_path(path, main_color);
            }
            if is_head_node {
                let mut ring_pb = PathBuilder::stroke(px(1.5));
                let rr = r + 1.8;
                for s in 0..steps {
                    let ang = (s as f32) * std::f32::consts::TAU / (steps as f32);
                    let p = pt(cx_x + rr * ang.cos(), mid_y + rr * ang.sin());
                    if s == 0 {
                        ring_pb.move_to(p);
                    } else {
                        ring_pb.line_to(p);
                    }
                }
                ring_pb.close();
                if let Ok(path) = ring_pb.build() {
                    window.paint_path(path, main_color);
                }
            }
        },
    )
    .absolute()
    .size_full()
}

fn render_inline_ref_badges(
    row_ix: usize,
    stash_ref: Option<&str>,
    ref_labels: &[HistoryRefLabel],
    entity: Entity<GitNestApp>,
    menu_ctx: &HistoryMenuCtx,
    p: GitNestPalette,
) -> Vec<AnyElement> {
    let mut out: Vec<AnyElement> = Vec::new();
    if let Some(sr) = stash_ref {
        let ent = entity.clone();
        let ctx_s = menu_ctx.clone();
        let sr_owned = sr.to_string();
        let sr_menu = sr.to_string();
        out.push(
            div()
                .id(SharedString::from(format!("hist-ref-stash-{row_ix}")))
                .test_support()
                .flex_shrink_0()
                .px_1p5()
                .py_0p5()
                .rounded(px(999.))
                .bg(p.yellow_soft)
                .border_1()
                .border_color(p.yellow.opacity(0.45))
                .flex()
                .items_center()
                .gap_1()
                .text_xs()
                .font_medium()
                .text_color(p.yellow)
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .context_menu(move |menu, _, _| {
                    build_stash_row_context_menu(menu, ent.clone(), &ctx_s, &sr_menu)
                })
                .child(icon_layers().xsmall())
                .child(sr_owned)
                .into_any_element(),
        );
    }

    for (b_ix, label) in ref_labels.iter().take(3).enumerate() {
        let ent = entity.clone();
        let ctx_c = menu_ctx.clone();
        let lbl_c = label.clone();
        match label {
            HistoryRefLabel::Tag { name, .. } => {
                out.push(
                    div()
                        .id(SharedString::from(format!("hist-ref-tag-{row_ix}-{name}")))
                        .test_support()
                        .flex_shrink_0()
                        .px_1p5()
                        .py_0p5()
                        .rounded(px(999.))
                        .bg(p.green_soft)
                        .border_1()
                        .border_color(p.green.opacity(0.4))
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .font_medium()
                        .text_color(p.green)
                        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                        .context_menu(move |menu, _, _| {
                            build_ref_label_context_menu(menu, ent.clone(), &ctx_c, &lbl_c, true)
                        })
                        .child(icon_tag().xsmall())
                        .child(name.clone())
                        .into_any_element(),
                );
            }
            HistoryRefLabel::Remote { name, remote, .. } => {
                out.push(
                    div()
                        .id(SharedString::from(format!(
                            "hist-ref-remote-{row_ix}-{remote}-{name}"
                        )))
                        .test_support()
                        .flex_shrink_0()
                        .px_1p5()
                        .py_0p5()
                        .rounded(px(999.))
                        .bg(p.blue_soft)
                        .border_1()
                        .border_color(p.blue.opacity(0.35))
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .font_medium()
                        .text_color(p.blue)
                        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                        .context_menu(move |menu, _, _| {
                            build_ref_label_context_menu(menu, ent.clone(), &ctx_c, &lbl_c, true)
                        })
                        .child(icon_branch().xsmall())
                        .child(name.clone())
                        .child(
                            div()
                                .px_1()
                                .rounded(px(4.))
                                .bg(p.surface_2)
                                .text_color(p.muted)
                                .child(remote.clone()),
                        )
                        .into_any_element(),
                );
            }
            HistoryRefLabel::Head {
                name,
                active,
                remotes,
                ..
            } => {
                let (bg, fg, bd) = if *active {
                    (p.accent_soft, p.accent, p.accent.opacity(0.45))
                } else {
                    (p.surface_2, p.text_soft, p.border_soft)
                };
                let remote_pills: Vec<_> = remotes
                    .iter()
                    .map(|rem| {
                        let ent_r = entity.clone();
                        let ctx_r = menu_ctx.clone();
                        let rem_lbl = HistoryRefLabel::Remote {
                            key: format!("remote:{rem}/{name}"),
                            name: name.clone(),
                            remote: rem.clone(),
                        };
                        div()
                            .id(SharedString::from(format!(
                                "hist-ref-subrem-{row_ix}-{b_ix}-{rem}"
                            )))
                            .test_support()
                            .px_1()
                            .rounded(px(4.))
                            .bg(p.surface_3)
                            .text_color(p.muted)
                            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                            .context_menu(move |menu, _, _| {
                                build_ref_label_context_menu(
                                    menu,
                                    ent_r.clone(),
                                    &ctx_r,
                                    &rem_lbl,
                                    true,
                                )
                            })
                            .child(rem.clone())
                    })
                    .collect();

                out.push(
                    div()
                        .id(SharedString::from(format!(
                            "hist-ref-local-{row_ix}-{name}"
                        )))
                        .test_support()
                        .flex_shrink_0()
                        .px_1p5()
                        .py_0p5()
                        .rounded(px(999.))
                        .bg(bg)
                        .border_1()
                        .border_color(bd)
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .font_medium()
                        .text_color(fg)
                        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                        .context_menu(move |menu, _, _| {
                            build_ref_label_context_menu(menu, ent.clone(), &ctx_c, &lbl_c, true)
                        })
                        .child(icon_branch().xsmall())
                        .when(*active && name != "HEAD", |el| {
                            el.child(div().font_semibold().child("HEAD"))
                        })
                        .child(name.clone())
                        .children(remote_pills)
                        .into_any_element(),
                );
            }
        }
    }

    if ref_labels.len() > 3 {
        let extra = ref_labels.len() - 3;
        out.push(
            div()
                .id(SharedString::from(format!("hist-ref-more-{row_ix}")))
                .test_support()
                .flex_shrink_0()
                .px_1p5()
                .py_0p5()
                .rounded(px(999.))
                .bg(p.surface_3)
                .text_xs()
                .text_color(p.muted)
                .child(format!("+{extra}"))
                .into_any_element(),
        );
    }
    out
}

fn norm_wt_path(p: &str) -> String {
    p.replace('\\', "/").trim_end_matches('/').to_lowercase()
}

fn build_commit_row_context_menu(
    mut menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
    entity: Entity<GitNestApp>,
    ctx_info: &HistoryMenuCtx,
) -> PopupMenu {
    let commit = ctx_info.commit.clone();
    let hash = commit.hash.clone();
    let subj = commit.subject.clone();
    let parents = commit.parent_hashes.clone();
    let is_root = parents.is_empty();
    let is_head = ctx_info
        .head_hash
        .as_deref()
        .is_some_and(|hh| hh == hash.as_str())
        || commit
            .refs
            .iter()
            .any(|r| r == "HEAD" || r.starts_with("HEAD -> "));
    let cur_br = ctx_info.current_branch.clone();
    let reset_lbl = format!("将 {cur_br} 重置到此提交（Reset）…");
    let cp_lbl = format!("拣选到 {cur_br}（Cherry-pick）…");
    let merge_lbl = format!("合并到 {cur_br}（Merge）…");
    let rebase_lbl = format!("将 {cur_br} 变基到此处（Rebase）…");

    let (e_br, e_tag, e_rv, e_rst, e_co, e_am, e_un, e_cp, e_mg, e_rb, e_web) = (
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
    );
    let t = ctx_info.target.clone();
    let (t_br, t_tag, t_rv, t_rst, t_co, t_am, t_un, t_cp, t_mg, t_rb, t_web) = (
        t.clone(),
        t.clone(),
        t.clone(),
        t.clone(),
        t.clone(),
        t.clone(),
        t.clone(),
        t.clone(),
        t.clone(),
        t.clone(),
        t,
    );
    let (h_br, h_tag, h_rv, h_rst, h_co, h_am, h_un, h_cp, h_mg, h_rb, h_sha, h_web) = (
        hash.clone(),
        hash.clone(),
        hash.clone(),
        hash.clone(),
        hash.clone(),
        hash.clone(),
        hash.clone(),
        hash.clone(),
        hash.clone(),
        hash.clone(),
        hash.clone(),
        hash,
    );
    let (s_br, s_rv, s_rst, s_co, s_cp, s_mg, s_rb, s_copy) = (
        subj.clone(),
        subj.clone(),
        subj.clone(),
        subj.clone(),
        subj.clone(),
        subj.clone(),
        subj.clone(),
        subj,
    );
    let (p_rv, p_rst, p_co, p_cp, p_mg, p_rb) = (
        parents.clone(),
        parents.clone(),
        parents.clone(),
        parents.clone(),
        parents.clone(),
        parents,
    );

    menu = menu
        .min_w(px(252.))
        .item(
            PopupMenuItem::new("创建分支…").on_click(move |_, window, cx| {
                e_br.update(cx, |app, cx| {
                    app.open_create_branch_from_commit_dialog(
                        t_br.clone(),
                        h_br.clone(),
                        s_br.clone(),
                        window,
                        cx,
                    );
                });
            }),
        )
        .item(
            PopupMenuItem::new("创建标签…").on_click(move |_, window, cx| {
                e_tag.update(cx, |app, cx| {
                    app.open_create_tag_dialog(t_tag.clone(), Some(h_tag.clone()), window, cx);
                });
            }),
        )
        .separator()
        .item(
            PopupMenuItem::new("还原此提交（Revert）…").on_click(move |_, window, cx| {
                e_rv.update(cx, |app, cx| {
                    app.open_history_operation_dialog_full(
                        HistoryOpDialogKind::Revert,
                        t_rv.clone(),
                        h_rv.clone(),
                        s_rv.clone(),
                        None,
                        p_rv.clone(),
                        window,
                        cx,
                    );
                });
            }),
        )
        .item(
            PopupMenuItem::new(reset_lbl).on_click(move |_, window, cx| {
                e_rst.update(cx, |app, cx| {
                    app.open_history_operation_dialog_full(
                        HistoryOpDialogKind::Reset,
                        t_rst.clone(),
                        h_rst.clone(),
                        s_rst.clone(),
                        None,
                        p_rst.clone(),
                        window,
                        cx,
                    );
                });
            }),
        )
        .item(
            PopupMenuItem::new("检出此提交…").on_click(move |_, window, cx| {
                e_co.update(cx, |app, cx| {
                    app.open_history_operation_dialog_full(
                        HistoryOpDialogKind::CheckoutCommit,
                        t_co.clone(),
                        h_co.clone(),
                        s_co.clone(),
                        None,
                        p_co.clone(),
                        window,
                        cx,
                    );
                });
            }),
        );

    if is_head {
        menu = menu
            .item(PopupMenuItem::new("修改最近一次提交（Amend）…").on_click(
                move |_, window, cx| {
                    e_am.update(cx, |app, cx| {
                        app.open_history_amend_dialog(t_am.clone(), Some(h_am.clone()), window, cx);
                    });
                },
            ))
            .item(
                PopupMenuItem::new("撤销最近提交（保留修改）…")
                    .disabled(is_root)
                    .on_click(move |_, window, cx| {
                        e_un.update(cx, |app, cx| {
                            app.open_history_undo_commit_dialog(
                                t_un.clone(),
                                Some(h_un.clone()),
                                window,
                                cx,
                            );
                        });
                    }),
            );
    }

    menu = menu
        .separator()
        .item(
            PopupMenuItem::new(cp_lbl)
                .disabled(is_head)
                .on_click(move |_, window, cx| {
                    e_cp.update(cx, |app, cx| {
                        app.open_history_operation_dialog_full(
                            HistoryOpDialogKind::CherryPick,
                            t_cp.clone(),
                            h_cp.clone(),
                            s_cp.clone(),
                            None,
                            p_cp.clone(),
                            window,
                            cx,
                        );
                    });
                }),
        )
        .item(
            PopupMenuItem::new(merge_lbl)
                .disabled(is_head)
                .on_click(move |_, window, cx| {
                    e_mg.update(cx, |app, cx| {
                        app.open_history_operation_dialog_full(
                            HistoryOpDialogKind::Merge,
                            t_mg.clone(),
                            h_mg.clone(),
                            s_mg.clone(),
                            None,
                            p_mg.clone(),
                            window,
                            cx,
                        );
                    });
                }),
        )
        .item(
            PopupMenuItem::new(rebase_lbl)
                .disabled(is_head)
                .on_click(move |_, window, cx| {
                    e_rb.update(cx, |app, cx| {
                        app.open_history_operation_dialog_full(
                            HistoryOpDialogKind::Rebase,
                            t_rb.clone(),
                            h_rb.clone(),
                            s_rb.clone(),
                            None,
                            p_rb.clone(),
                            window,
                            cx,
                        );
                    });
                }),
        )
        .separator()
        .item(
            PopupMenuItem::new("复制 SHA")
                .icon(icon_copy().small())
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(h_sha.clone()));
                }),
        )
        .item(
            PopupMenuItem::new("复制提交信息").on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(s_copy.clone()));
            }),
        )
        .item(
            PopupMenuItem::new("在浏览器中查看提交")
                .icon(icon_external().small())
                .on_click(move |_, window, cx| {
                    e_web.update(cx, |app, cx| {
                        app.open_commit_in_remote_browser(t_web.clone(), h_web.clone(), window, cx);
                    });
                }),
        );

    if !ctx_info.expanded_refs.is_empty() {
        menu = menu.separator();
        for ref_lbl in &ctx_info.expanded_refs {
            let title = match ref_lbl {
                HistoryRefLabel::Tag { name, .. } => format!("标签：{name}"),
                HistoryRefLabel::Remote { name, remote, .. } => {
                    format!("远程分支：{remote}/{name}")
                }
                HistoryRefLabel::Head { name, .. } => format!("分支：{name}"),
            };
            let ent_sub = entity.clone();
            let ctx_sub = ctx_info.clone();
            let r_sub = ref_lbl.clone();
            menu = menu.submenu(title, window, cx, move |sub, _, _| {
                build_ref_label_context_menu(sub, ent_sub.clone(), &ctx_sub, &r_sub, false)
            });
        }
    }
    menu
}

fn build_ref_label_context_menu(
    mut menu: PopupMenu,
    entity: Entity<GitNestApp>,
    ctx_info: &HistoryMenuCtx,
    ref_label: &HistoryRefLabel,
    include_copy_sha: bool,
) -> PopupMenu {
    let ref_full = ref_label.display_ref_name();
    menu = menu.min_w(px(252.)).max_w(px(400.)).label(ref_full.clone());
    match ref_label {
        HistoryRefLabel::Tag { name, .. } => {
            build_tag_ref_context_menu(menu, entity, ctx_info, name, include_copy_sha)
        }
        HistoryRefLabel::Head { .. } | HistoryRefLabel::Remote { .. } => {
            let is_remote = matches!(ref_label, HistoryRefLabel::Remote { .. });
            build_branch_ref_context_menu(
                menu,
                entity,
                ctx_info,
                ref_full,
                is_remote,
                include_copy_sha,
            )
        }
    }
}

fn build_tag_ref_context_menu(
    mut menu: PopupMenu,
    entity: Entity<GitNestApp>,
    ctx_info: &HistoryMenuCtx,
    name: &str,
    include_copy_sha: bool,
) -> PopupMenu {
    let commit = ctx_info.commit.clone();
    let is_head = ctx_info
        .head_hash
        .as_deref()
        .is_some_and(|hh| hh == commit.hash.as_str());
    let cur_br = ctx_info.current_branch.clone();
    let merge_lbl = format!("合并到 {cur_br}（Merge）…");
    let rebase_lbl = format!("将 {cur_br} 变基到此处（Rebase）…");
    let (e_co, e_mg, e_rb, e_push, e_del) = (
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity,
    );
    let t = ctx_info.target.clone();
    let (t_co, t_mg, t_rb, t_push, t_del) = (t.clone(), t.clone(), t.clone(), t.clone(), t);
    let (h_co, h_mg, h_rb, h_sha) = (
        commit.hash.clone(),
        commit.hash.clone(),
        commit.hash.clone(),
        commit.hash.clone(),
    );
    let (s_co, s_mg, s_rb) = (
        commit.subject.clone(),
        commit.subject.clone(),
        commit.subject.clone(),
    );
    let (p_co, p_mg, p_rb) = (
        commit.parent_hashes.clone(),
        commit.parent_hashes.clone(),
        commit.parent_hashes.clone(),
    );
    let name_s = name.to_string();
    let (n_co, n_mg, n_rb, n_push, n_del, n_copy) = (
        name_s.clone(),
        name_s.clone(),
        name_s.clone(),
        name_s.clone(),
        name_s.clone(),
        name_s,
    );
    menu = menu
        .item(
            PopupMenuItem::new("检出此提交…").on_click(move |_, window, cx| {
                e_co.update(cx, |app, cx| {
                    app.open_history_operation_dialog_full(
                        HistoryOpDialogKind::CheckoutCommit,
                        t_co.clone(),
                        h_co.clone(),
                        s_co.clone(),
                        Some(n_co.clone()),
                        p_co.clone(),
                        window,
                        cx,
                    );
                });
            }),
        )
        .item(
            PopupMenuItem::new(merge_lbl)
                .disabled(is_head)
                .on_click(move |_, window, cx| {
                    e_mg.update(cx, |app, cx| {
                        app.open_history_operation_dialog_full(
                            HistoryOpDialogKind::Merge,
                            t_mg.clone(),
                            h_mg.clone(),
                            s_mg.clone(),
                            Some(n_mg.clone()),
                            p_mg.clone(),
                            window,
                            cx,
                        );
                    });
                }),
        )
        .item(
            PopupMenuItem::new(rebase_lbl)
                .disabled(is_head)
                .on_click(move |_, window, cx| {
                    e_rb.update(cx, |app, cx| {
                        app.open_history_operation_dialog_full(
                            HistoryOpDialogKind::Rebase,
                            t_rb.clone(),
                            h_rb.clone(),
                            s_rb.clone(),
                            Some(n_rb.clone()),
                            p_rb.clone(),
                            window,
                            cx,
                        );
                    });
                }),
        )
        .separator()
        .item(
            PopupMenuItem::new("推送标签…").on_click(move |_, window, cx| {
                e_push.update(cx, |app, cx| {
                    app.open_history_tag_action_dialog(
                        t_push.clone(),
                        n_push.clone(),
                        false,
                        window,
                        cx,
                    );
                });
            }),
        )
        .item(
            PopupMenuItem::new("删除本地标签…")
                .danger()
                .on_click(move |_, window, cx| {
                    e_del.update(cx, |app, cx| {
                        app.open_history_tag_action_dialog(
                            t_del.clone(),
                            n_del.clone(),
                            true,
                            window,
                            cx,
                        );
                    });
                }),
        )
        .separator()
        .item(
            PopupMenuItem::new("复制标签名称").on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(n_copy.clone()));
            }),
        );
    if include_copy_sha {
        menu = menu.item(PopupMenuItem::new("复制 SHA").on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(h_sha.clone()));
        }));
    }
    menu
}

fn build_branch_ref_context_menu(
    mut menu: PopupMenu,
    entity: Entity<GitNestApp>,
    ctx_info: &HistoryMenuCtx,
    ref_full: String,
    is_remote: bool,
    include_copy_sha: bool,
) -> PopupMenu {
    let commit = ctx_info.commit.clone();
    let is_head = ctx_info
        .head_hash
        .as_deref()
        .is_some_and(|hh| hh == commit.hash.as_str());
    let cur_br = ctx_info.current_branch.clone();
    let merge_lbl = format!("合并到 {cur_br}（Merge）…");
    let rebase_lbl = format!("将 {cur_br} 变基到此处（Rebase）…");
    let br_entry = ctx_info
        .branches
        .iter()
        .find(|b| b.is_remote == is_remote && b.name == ref_full);
    let occupied = br_entry
        .and_then(|b| b.checked_out_worktree_path.as_deref())
        .is_some_and(|bp| {
            ctx_info
                .worktree_path
                .as_deref()
                .is_none_or(|wp| norm_wt_path(bp) != norm_wt_path(wp))
        });
    let is_cur = br_entry.is_some_and(|b| b.is_current);
    let can_delete_local =
        !is_remote && !is_cur && !occupied && br_entry.is_some_and(|b| b.is_merged);

    let (e_sw, e_ren, e_del, e_mg, e_rb, e_co) = (
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity.clone(),
        entity,
    );
    let t = ctx_info.target.clone();
    let (t_sw, t_ren, t_del, t_mg, t_rb, t_co) =
        (t.clone(), t.clone(), t.clone(), t.clone(), t.clone(), t);
    let (n_sw, n_ren, n_del, n_mg, n_rb, n_co, n_copy) = (
        ref_full.clone(),
        ref_full.clone(),
        ref_full.clone(),
        ref_full.clone(),
        ref_full.clone(),
        ref_full.clone(),
        ref_full,
    );
    let (h_mg, h_rb, h_co, h_sha) = (
        commit.hash.clone(),
        commit.hash.clone(),
        commit.hash.clone(),
        commit.hash.clone(),
    );
    let (s_mg, s_rb, s_co) = (
        commit.subject.clone(),
        commit.subject.clone(),
        commit.subject.clone(),
    );
    let (p_mg, p_rb, p_co) = (
        commit.parent_hashes.clone(),
        commit.parent_hashes.clone(),
        commit.parent_hashes.clone(),
    );

    menu = menu.item(
        PopupMenuItem::new("切换到此分支…")
            .disabled(is_cur || occupied)
            .on_click(move |_, window, cx| {
                e_sw.update(cx, |app, cx| {
                    app.request_command_with_preflight(
                        GitNestCommand::SwitchBranch {
                            target: t_sw.clone(),
                            branch: n_sw.clone(),
                        },
                        window,
                        cx,
                    );
                });
            }),
    );
    if !is_remote {
        menu = menu
            .item(
                PopupMenuItem::new("重命名分支…")
                    .disabled(occupied)
                    .on_click(move |_, window, cx| {
                        e_ren.update(cx, |app, cx| {
                            app.open_rename_history_branch_dialog(
                                t_ren.clone(),
                                n_ren.clone(),
                                window,
                                cx,
                            );
                        });
                    }),
            )
            .item(
                PopupMenuItem::new("删除本地分支…")
                    .danger()
                    .disabled(!can_delete_local)
                    .on_click(move |_, window, cx| {
                        e_del.update(cx, |app, cx| {
                            app.request_command_with_preflight(
                                GitNestCommand::DeleteBranch {
                                    target: t_del.clone(),
                                    branch: n_del.clone(),
                                    force: false,
                                },
                                window,
                                cx,
                            );
                        });
                    }),
            );
    }
    menu =
        menu.separator()
            .item(
                PopupMenuItem::new(merge_lbl)
                    .disabled(is_head)
                    .on_click(move |_, window, cx| {
                        e_mg.update(cx, |app, cx| {
                            app.open_history_operation_dialog_full(
                                HistoryOpDialogKind::Merge,
                                t_mg.clone(),
                                h_mg.clone(),
                                s_mg.clone(),
                                Some(n_mg.clone()),
                                p_mg.clone(),
                                window,
                                cx,
                            );
                        });
                    }),
            )
            .item(PopupMenuItem::new(rebase_lbl).disabled(is_head).on_click(
                move |_, window, cx| {
                    e_rb.update(cx, |app, cx| {
                        app.open_history_operation_dialog_full(
                            HistoryOpDialogKind::Rebase,
                            t_rb.clone(),
                            h_rb.clone(),
                            s_rb.clone(),
                            Some(n_rb.clone()),
                            p_rb.clone(),
                            window,
                            cx,
                        );
                    });
                },
            ))
            .item(
                PopupMenuItem::new("检出此提交…").on_click(move |_, window, cx| {
                    e_co.update(cx, |app, cx| {
                        app.open_history_operation_dialog_full(
                            HistoryOpDialogKind::CheckoutCommit,
                            t_co.clone(),
                            h_co.clone(),
                            s_co.clone(),
                            Some(n_co.clone()),
                            p_co.clone(),
                            window,
                            cx,
                        );
                    });
                }),
            )
            .separator()
            .item(
                PopupMenuItem::new("复制分支名称").on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(n_copy.clone()));
                }),
            );
    if include_copy_sha {
        menu = menu.item(PopupMenuItem::new("复制 SHA").on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(h_sha.clone()));
        }));
    }
    menu
}

fn build_stash_row_context_menu(
    menu: PopupMenu,
    entity: Entity<GitNestApp>,
    ctx_info: &HistoryMenuCtx,
    stash_ref: &str,
) -> PopupMenu {
    let sref = stash_ref.to_string();
    let entry = StashEntry {
        stash_ref: sref.clone(),
        hash: ctx_info.commit.hash.clone(),
        subject: ctx_info.commit.subject.clone(),
        authored_at: ctx_info.commit.authored_at.clone(),
        ..Default::default()
    };
    let (e_ap, e_pp, e_dr) = (entity.clone(), entity.clone(), entity);
    let t = ctx_info.target.clone();
    let (t_ap, t_pp, t_dr) = (t.clone(), t.clone(), t);
    let (en_ap, en_pp, en_dr) = (entry.clone(), entry.clone(), entry);
    let sref_copy = sref.clone();
    let h_sha = ctx_info.commit.hash.clone();
    let subj_copy = ctx_info.commit.subject.clone();

    menu.min_w(px(216.))
        .label(sref)
        .item(
            PopupMenuItem::new("恢复储藏").on_click(move |_, window, cx| {
                e_ap.update(cx, |app, cx| {
                    app.open_stash_action_dialog(
                        t_ap.clone(),
                        en_ap.clone(),
                        StashAction::Apply,
                        window,
                        cx,
                    );
                });
            }),
        )
        .item(
            PopupMenuItem::new("恢复并删除储藏").on_click(move |_, window, cx| {
                e_pp.update(cx, |app, cx| {
                    app.open_stash_action_dialog(
                        t_pp.clone(),
                        en_pp.clone(),
                        StashAction::Pop,
                        window,
                        cx,
                    );
                });
            }),
        )
        .item(
            PopupMenuItem::new("删除储藏")
                .danger()
                .on_click(move |_, window, cx| {
                    e_dr.update(cx, |app, cx| {
                        app.open_stash_action_dialog(
                            t_dr.clone(),
                            en_dr.clone(),
                            StashAction::Drop,
                            window,
                            cx,
                        );
                    });
                }),
        )
        .separator()
        .item(
            PopupMenuItem::new("复制储藏名称").on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(sref_copy.clone()));
            }),
        )
        .item(PopupMenuItem::new("复制 SHA").on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(h_sha.clone()));
        }))
        .item(
            PopupMenuItem::new("复制提交信息").on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(subj_copy.clone()));
            }),
        )
}

impl GitNestApp {
    pub fn build_history_query_options(
        &self,
        target: &RepositoryTarget,
        cx: &App,
    ) -> HistoryQueryOptions {
        let refs = self.effective_history_selected_refs(target);
        let non_empty = |s: &Entity<gpui_kit::component::input::InputState>| {
            let v = s.read(cx).value().trim().to_string();
            (!v.is_empty()).then_some(v)
        };
        HistoryQueryOptions {
            all_refs: self.history_all_branches,
            refs,
            keyword: non_empty(&self.history_keyword_input),
            author: non_empty(&self.history_author_input),
            since: non_empty(&self.history_since_input),
            until: non_empty(&self.history_until_input),
            file_path: non_empty(&self.history_path_input),
            ..Default::default()
        }
    }

    pub fn reload_commit_history(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.history_loading = true;
        self.history_loading_more = false;
        self.history_error = None;
        self.history_load_more_error = None;
        cx.notify();

        let opts = self.build_history_query_options(&target, cx);
        let page_size = self.history_limit.max(HISTORY_PAGE_SIZE);
        self.history_limit = page_size;
        let rt = Arc::clone(&self.runtime);

        self._history_query_task = Some(cx.spawn_in(window, async move |this, cx| {
            let t_q = target.clone();
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.load_history_page(&t_q, page_size, 0, &opts).await })
                })
                .await;

            let _ = this.update_in(cx, |app, window, cx| {
                app.history_loading = false;
                match res {
                    Ok(commits) => {
                        app.history_loaded_targets.insert(target.key());
                        app.history_has_more = commits.len() >= page_size;
                        let rows = layout_commit_dag(commits);
                        let preserved_hash = app
                            .selected_commit_hash
                            .as_ref()
                            .filter(|cur| rows.iter().any(|r| &r.commit.hash == *cur))
                            .cloned();
                        let target_hash =
                            preserved_hash.or_else(|| rows.first().map(|r| r.commit.hash.clone()));
                        app.history_rows = rows;
                        if let Some(h) = target_hash {
                            let keep_open = app.history_detail_open && app.inspector_open;
                            app.load_history_commit_internal(target, h, keep_open, window, cx);
                        } else {
                            app.selected_commit_hash = None;
                            app.selected_commit_detail = None;
                            app.history_detail_open = false;
                            app.commit_drawer_file = None;
                            app.history_diff_state
                                .update(cx, |d, cx| d.set_files(Vec::<DiffFile>::new(), cx));
                        }
                    }
                    Err(err) => {
                        app.history_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        }));
    }

    pub fn load_more_commit_history(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.history_loading || self.history_loading_more || !self.history_has_more {
            return;
        }
        self.history_loading_more = true;
        self.history_load_more_error = None;
        cx.notify();

        let skip = self.history_rows.len();
        let page_size = HISTORY_PAGE_SIZE;
        let opts = self.build_history_query_options(&target, cx);
        let rt = Arc::clone(&self.runtime);

        self._history_query_task = Some(cx.spawn_in(window, async move |this, cx| {
            let t_q = target.clone();
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.load_history_page(&t_q, page_size, skip, &opts).await })
                })
                .await;

            let _ = this.update_in(cx, |app, _win, cx| {
                app.history_loading_more = false;
                match res {
                    Ok(next_commits) => {
                        app.history_has_more = next_commits.len() >= page_size;
                        let mut all_commits: Vec<CommitSummary> =
                            app.history_rows.iter().map(|r| r.commit.clone()).collect();
                        let mut seen: HashSet<String> =
                            all_commits.iter().map(|c| c.hash.clone()).collect();
                        for c in next_commits {
                            if seen.insert(c.hash.clone()) {
                                all_commits.push(c);
                            }
                        }
                        app.history_limit = all_commits.len().max(HISTORY_PAGE_SIZE);
                        app.history_rows = layout_commit_dag(all_commits);
                    }
                    Err(err) => {
                        app.history_load_more_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        }));
    }

    pub fn clear_history_filters_and_reload(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.history_keyword_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.history_author_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.history_since_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.history_until_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.history_path_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.history_limit = HISTORY_PAGE_SIZE;
        self.reload_commit_history(target, window, cx);
    }

    pub fn execute_workflow_command_direct(
        &mut self,
        target: RepositoryTarget,
        cmd: GitNestCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.execute_history_command(cmd).await })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.sync_from_runtime(cx);
                app.load_branches_and_stashes_async(target.clone(), window, cx);
                app.reload_commit_history(target, window, cx);
                match res {
                    Ok(summary) => {
                        push_app_toast(window, cx, "Git 操作", summary, AppToastTone::Success);
                    }
                    Err(e) => {
                        push_app_toast(
                            window,
                            cx,
                            "Git 操作未完成",
                            e.to_string(),
                            AppToastTone::Error,
                        );
                    }
                }
            });
        })
        .detach();
    }

    pub fn select_history_commit(
        &mut self,
        target: RepositoryTarget,
        commit_hash: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.repo_tab == RepoWorkbenchTab::Overview {
            self.repo_tab = RepoWorkbenchTab::History;
        }
        self.load_history_commit_internal(target, commit_hash, true, window, cx);
    }

    pub fn step_history_commit_selection(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.history_rows.is_empty() || !self.history_detail_open {
            return;
        }
        let Some(target) = self.current_target() else {
            return;
        };
        let cur_ix = self
            .selected_commit_hash
            .as_deref()
            .and_then(|h| self.history_rows.iter().position(|r| r.commit.hash == h))
            .unwrap_or(0);
        let next_ix = (cur_ix as isize + delta)
            .clamp(0, self.history_rows.len().saturating_sub(1) as isize)
            as usize;
        if let Some(row) = self.history_rows.get(next_ix) {
            let next_hash = row.commit.hash.clone();
            self.load_history_commit_internal(target, next_hash, true, window, cx);
        }
    }

    pub(crate) fn load_history_commit_internal(
        &mut self,
        target: RepositoryTarget,
        commit_hash: String,
        open_detail_inspector: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hash_changed = self.selected_commit_hash.as_deref() != Some(commit_hash.as_str());
        self.selected_commit_hash = Some(commit_hash.clone());
        if hash_changed {
            self.commit_drawer_file = None;
            self.inspector_commit_view = CommitInspectorView::Details;
        }
        if open_detail_inspector {
            self.history_detail_open = true;
            self.inspector_open = true;
        }
        cx.notify();
        let rt = Arc::clone(&self.runtime);
        self._commit_detail_task = Some(cx.spawn_in(window, async move |this, cx| {
            let expected_hash = commit_hash.clone();
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.load_commit_detail(&target, &commit_hash).await })
                })
                .await;
            let _ = this.update_in(cx, |app, _win, cx| {
                if app.selected_commit_hash.as_deref() != Some(expected_hash.as_str()) {
                    return;
                }
                if let Ok((detail, patch)) = res {
                    app.selected_commit_detail = Some(detail);
                    let files = DiffFile::parse(&patch).unwrap_or_default();
                    app.history_diff_state
                        .update(cx, |d, cx| d.set_files(files, cx));
                }
                cx.notify();
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::{
        HISTORY_PAGE_SIZE, HISTORY_ROW_HEIGHT, HistoryRefLabel, build_history_ref_labels,
        expand_history_menu_refs, filter_history_picker_branches, history_scope_caption,
    };
    use gitnest_core::BranchInfo;
    use std::collections::HashSet;

    #[test]
    fn groups_and_merges_head_remote_and_tag_labels_like_legacy() {
        let mut remotes = HashSet::new();
        remotes.insert("origin/main".to_string());
        remotes.insert("origin/feature/x".to_string());

        let refs = vec![
            "HEAD -> main".to_string(),
            "origin/main".to_string(),
            "tag: v0.1.0".to_string(),
            "origin/feature/x".to_string(),
            "develop".to_string(),
        ];
        let labels = build_history_ref_labels(&refs, &remotes);
        assert_eq!(labels.len(), 4);
        assert_eq!(
            labels[0],
            HistoryRefLabel::Head {
                key: "head:main".into(),
                name: "main".into(),
                active: true,
                remotes: vec!["origin".into()],
            }
        );
        assert_eq!(
            labels[1],
            HistoryRefLabel::Head {
                key: "head:develop".into(),
                name: "develop".into(),
                active: false,
                remotes: Vec::new(),
            }
        );
        assert_eq!(
            labels[2],
            HistoryRefLabel::Remote {
                key: "remote:origin/feature/x".into(),
                name: "feature/x".into(),
                remote: "origin".into(),
            }
        );
        assert_eq!(
            labels[3],
            HistoryRefLabel::Tag {
                key: "tag:v0.1.0".into(),
                name: "v0.1.0".into(),
            }
        );

        let expanded = expand_history_menu_refs(&labels);
        assert_eq!(expanded.len(), 5);
        assert_eq!(HISTORY_ROW_HEIGHT as u32, 32);
        assert_eq!(HISTORY_PAGE_SIZE, 300);
    }

    #[test]
    fn multi_ref_picker_hides_merged_remotes_but_preserves_selected_and_main() {
        let branches = vec![
            BranchInfo {
                name: "main".into(),
                full_name: Some("refs/heads/main".into()),
                is_current: true,
                ..Default::default()
            },
            BranchInfo {
                name: "origin/main".into(),
                full_name: Some("refs/remotes/origin/main".into()),
                is_remote: true,
                is_merged: true,
                ..Default::default()
            },
            BranchInfo {
                name: "origin/feat-done".into(),
                full_name: Some("refs/remotes/origin/feat-done".into()),
                is_remote: true,
                is_merged: true,
                ..Default::default()
            },
            BranchInfo {
                name: "origin/feat-picked".into(),
                full_name: Some("refs/remotes/origin/feat-picked".into()),
                is_remote: true,
                is_merged: true,
                ..Default::default()
            },
        ];
        let selected = vec![
            "refs/heads/main".to_string(),
            "refs/remotes/origin/feat-picked".to_string(),
        ];
        let (loc_n, rem_n, merged_n, _locs, rems, _) =
            filter_history_picker_branches(&branches, "", true, &selected, false);
        assert_eq!(loc_n, 1);
        assert_eq!(rem_n, 3);
        assert_eq!(merged_n, 1);
        assert_eq!(rems.len(), 2);
        assert_eq!(
            history_scope_caption(false, &selected, 42, Some("main")),
            "已选 2 个分支 · 已加载 42 条记录"
        );
    }
}
