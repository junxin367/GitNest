use crate::app::{
    ActiveMainSurface, GitNestApp, RepoWorkbenchTab, SelectedChangeEntry, SettingsSection,
};
use crate::icons::{icon_branch, icon_operations, icon_refresh, icon_repository};
use crate::theme::GitNestPalette;
use gitnest_core::{GitNestCommand, RepositoryTarget, StagingSection};
use gpui_kit::component::{
    Icon, IconName, Sizable as _, StyledExt as _, WindowExt as _,
    input::{Input, InputEvent, InputState},
    scroll::ScrollableElement as _,
    tag::Tag,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

#[derive(Debug, Clone)]
pub enum GlobalSearchItem {
    Repository {
        target: RepositoryTarget,
        repo_name: String,
        worktree_name: String,
        branch: String,
        path: String,
    },
    ChangedFile {
        target: RepositoryTarget,
        repo_name: String,
        file_path: String,
        section: StagingSection,
        status_label: String,
    },
    Branch {
        target: RepositoryTarget,
        repo_name: String,
        branch: String,
    },
    Command {
        id: &'static str,
        title: &'static str,
        subtitle: &'static str,
    },
}

impl GlobalSearchItem {
    fn matches(&self, q: &str) -> bool {
        if q.is_empty() {
            return true;
        }
        match self {
            Self::Repository {
                repo_name,
                worktree_name,
                branch,
                path,
                ..
            } => {
                repo_name.to_lowercase().contains(q)
                    || worktree_name.to_lowercase().contains(q)
                    || branch.to_lowercase().contains(q)
                    || path.to_lowercase().contains(q)
            }
            Self::ChangedFile {
                repo_name,
                file_path,
                status_label,
                ..
            } => {
                repo_name.to_lowercase().contains(q)
                    || file_path.to_lowercase().contains(q)
                    || status_label.to_lowercase().contains(q)
            }
            Self::Branch {
                repo_name, branch, ..
            } => repo_name.to_lowercase().contains(q) || branch.to_lowercase().contains(q),
            Self::Command {
                title, subtitle, ..
            } => title.to_lowercase().contains(q) || subtitle.to_lowercase().contains(q),
        }
    }
}

pub fn build_global_search_items(app: &GitNestApp) -> Vec<GlobalSearchItem> {
    let ws = &app.runtime_snap.workspace;
    let snaps = &app.runtime_snap.snapshots;
    let mut items = Vec::new();
    let mut seen_branches = std::collections::HashSet::new();

    for t in ws.targets() {
        let Some(wt) = ws.find_worktree(&t.worktree_id) else {
            continue;
        };
        let repo_name = ws
            .find_repository(&t.repository_id)
            .map_or_else(|| wt.name.clone(), |r| r.name.clone());
        let st = snaps.get(&t.key());
        let branch = st
            .and_then(|s| s.branch.clone())
            .or_else(|| wt.branch.clone())
            .unwrap_or_else(|| "detached".into());

        items.push(GlobalSearchItem::Repository {
            target: t.clone(),
            repo_name: repo_name.clone(),
            worktree_name: wt.name.clone(),
            branch: branch.clone(),
            path: wt.path.clone(),
        });

        if seen_branches.insert((t.repository_id.clone(), branch.clone())) {
            items.push(GlobalSearchItem::Branch {
                target: t.clone(),
                repo_name: repo_name.clone(),
                branch,
            });
        }

        if let Some(s) = st {
            for c in &s.changes {
                let (section, status_label) = if c.is_conflicted() {
                    (StagingSection::Conflicted, "冲突")
                } else if c.is_staged() {
                    (StagingSection::Staged, "已暂存")
                } else if c.is_unstaged() {
                    (StagingSection::Unstaged, "已修改")
                } else {
                    (StagingSection::Untracked, "未跟踪")
                };
                items.push(GlobalSearchItem::ChangedFile {
                    target: t.clone(),
                    repo_name: repo_name.clone(),
                    file_path: c.path.clone(),
                    section,
                    status_label: status_label.into(),
                });
            }
        }
    }

    for b in &app.branches {
        if !b.is_remote
            && let Some(t) = app.current_target()
            && seen_branches.insert((t.repository_id.clone(), b.name.clone()))
        {
            let repo_name = ws
                .find_repository(&t.repository_id)
                .map_or_else(|| "当前仓库".into(), |r| r.name.clone());
            items.push(GlobalSearchItem::Branch {
                target: t,
                repo_name,
                branch: b.name.clone(),
            });
        }
    }

    for (id, title, subtitle) in [
        ("fetch-all", "Fetch 全部仓库", "批量获取当前 Workspace 所有远程引用"),
        ("refresh-all", "刷新全部仓库状态", "强制重新读取所有仓库最新状态快照"),
        ("toggle-theme", "切换深色/浅色主题", "立即在 Dark / Light 极性间切换"),
        ("open-ops", "打开操作中心", "查看当前与历史异步操作记录"),
        ("open-settings", "打开应用设置", "外观、AI 提交信息、Git 策略与外部工具"),
        ("create-ws", "新建 Workspace", "创建独立的多仓库工作区"),
        ("add-dir", "添加目录", "选择项目目录或聚合父目录扫描入库"),
    ] {
        items.push(GlobalSearchItem::Command {
            id,
            title,
            subtitle,
        });
    }

    items
}

pub struct GlobalSearchPanel {
    app: Entity<GitNestApp>,
    input: Entity<InputState>,
    items: Vec<GlobalSearchItem>,
    selected_ix: usize,
    _sub: Subscription,
}

impl GlobalSearchPanel {
    pub fn new(
        app: Entity<GitNestApp>,
        input: Entity<InputState>,
        items: Vec<GlobalSearchItem>,
        cx: &mut Context<Self>,
    ) -> Self {
        let sub = cx.subscribe(&input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.selected_ix = 0;
                cx.notify();
            }
        });
        Self {
            app,
            input,
            items,
            selected_ix: 0,
            _sub: sub,
        }
    }

    fn filtered(&self, cx: &App) -> Vec<GlobalSearchItem> {
        let q = self.input.read(cx).value().trim().to_lowercase();
        let mut out: Vec<GlobalSearchItem> = self
            .items
            .iter()
            .filter(|item| item.matches(&q))
            .cloned()
            .collect();
        out.truncate(80);
        out
    }

    fn execute_item(item: GlobalSearchItem, app_ent: Entity<GitNestApp>, window: &mut Window, cx: &mut App) {
        window.close_dialog(cx);
        app_ent.update(cx, |app, cx| match item {
            GlobalSearchItem::Repository { target, .. } => {
                app.activate_repository_target(target, window, cx);
            }
            GlobalSearchItem::Branch { target, branch, .. } => {
                let current_branch = app
                    .runtime_snap
                    .snapshots
                    .get(&target.key())
                    .and_then(|s| s.branch.clone())
                    .or_else(|| {
                        app.runtime_snap
                            .workspace
                            .find_worktree(&target.worktree_id)
                            .and_then(|w| w.branch.clone())
                    });
                app.activate_repository_target(target.clone(), window, cx);
                if current_branch.as_deref() != Some(branch.as_str())
                    && branch != "detached"
                    && !branch.is_empty()
                {
                    app.request_command_with_preflight(
                        GitNestCommand::SwitchBranch { target, branch },
                        window,
                        cx,
                    );
                }
            }
            GlobalSearchItem::ChangedFile {
                target,
                file_path,
                section,
                ..
            } => {
                app.repo_tab = RepoWorkbenchTab::Changes;
                app.activate_repository_target(target.clone(), window, cx);
                app.select_change_file(
                    target,
                    SelectedChangeEntry {
                        path: file_path,
                        section,
                    },
                    window,
                    cx,
                );
            }
            GlobalSearchItem::Command { id, .. } => match id {
                "fetch-all" => {
                    let targets = app.runtime_snap.workspace.targets();
                    let prune = app.runtime_snap.settings.git.prune_on_fetch;
                    if !targets.is_empty() {
                        app.request_command_with_preflight(
                            GitNestCommand::BatchFetch {
                                targets,
                                remote: None,
                                prune,
                            },
                            window,
                            cx,
                        );
                    }
                }
                "refresh-all" => app.trigger_manual_refresh(window, cx),
                "toggle-theme" => app.toggle_theme_polarity(cx),
                "open-ops" => app.set_main_surface(ActiveMainSurface::Operations, cx),
                "open-settings" => app.navigate_to_settings_section(SettingsSection::General, cx),
                "create-ws" => app.open_create_workspace_dialog(window, cx),
                "add-dir" => app.pick_and_add_directory(window, cx),
                _ => {}
            },
        });
    }
}

impl Render for GlobalSearchPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let filtered = self.filtered(cx);
        let total_shown = filtered.len();
        let active_ix = if filtered.is_empty() {
            0
        } else {
            self.selected_ix.min(filtered.len() - 1)
        };
        let app_ent = self.app.clone();

        div()
            .id("global-search-panel")
            .flex()
            .flex_col()
            .gap_2()
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let key = ev.keystroke.key.as_str();
                if key.eq_ignore_ascii_case("escape") {
                    window.close_dialog(cx);
                    return;
                }
                let list = this.filtered(cx);
                if list.is_empty() {
                    return;
                }
                if key.eq_ignore_ascii_case("down") || key.eq_ignore_ascii_case("arrowdown") {
                    this.selected_ix = (this.selected_ix + 1) % list.len();
                    cx.notify();
                } else if key.eq_ignore_ascii_case("up") || key.eq_ignore_ascii_case("arrowup") {
                    this.selected_ix = if this.selected_ix == 0 {
                        list.len() - 1
                    } else {
                        this.selected_ix - 1
                    };
                    cx.notify();
                } else if key.eq_ignore_ascii_case("enter") {
                    let idx = this.selected_ix.min(list.len() - 1);
                    let chosen = list[idx].clone();
                    Self::execute_item(chosen, this.app.clone(), window, cx);
                }
            }))
            .child(
                Input::new(&self.input)
                    .h(px(crate::ui_primitives::CONTROL_H_REGULAR))
                    .cleanable(true)
                    .prefix(IconName::Search),
            )
            .child(
                div()
                    .id("global-search-scroll")
                    .max_h(px(380.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .overflow_y_scrollbar()
                    .when(filtered.is_empty(), |el| {
                        el.child(
                            div()
                                .py_6()
                                .text_center()
                                .text_xs()
                                .text_color(p.muted)
                                .child("未找到匹配的仓库、变更文件、分支或命令"),
                        )
                    })
                    .children(filtered.into_iter().enumerate().map(|(ix, item)| {
                        let is_active = ix == active_ix;
                        let e = app_ent.clone();
                        let item_click = item.clone();
                        let (icon, title, sub, badge) = describe_search_item(&item);
                        div()
                            .id(("gs-row", ix))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .px_3()
                            .py_2()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .bg(if is_active {
                                p.accent_soft
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .when(!is_active, |el| el.hover(|s| s.bg(p.surface_hover)))
                            .on_click(move |_, window, cx| {
                                Self::execute_item(item_click.clone(), e.clone(), window, cx);
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .flex_1()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .w(px(32.))
                                            .h(px(32.))
                                            .flex_shrink_0()
                                            .rounded(px(8.))
                                            .bg(p.accent_soft)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_color(p.accent)
                                            .child(icon),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_medium()
                                                    .truncate()
                                                    .text_color(p.text)
                                                    .child(title),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .truncate()
                                                    .text_color(p.muted)
                                                    .child(sub),
                                            ),
                                    ),
                            )
                            .child(Tag::info().small().outline().child(badge))
                    })),
            )
            .child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(p.border_soft)
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_xs()
                    .text_color(p.muted)
                    .child("↑↓ 选择 · Enter 打开 · Esc 关闭")
                    .child(format!("共 {total_shown} 项结果")),
            )
    }
}

fn describe_search_item(item: &GlobalSearchItem) -> (Icon, String, String, String) {
    match item {
        GlobalSearchItem::Repository {
            repo_name,
            worktree_name,
            branch,
            path,
            ..
        } => (
            icon_repository(),
            format!("{repo_name} / {worktree_name}"),
            path.clone(),
            branch.clone(),
        ),
        GlobalSearchItem::ChangedFile {
            repo_name,
            file_path,
            status_label,
            ..
        } => (
            IconName::File.into(),
            file_path.clone(),
            format!("仓库: {repo_name} · 回车直达变更 Diff"),
            status_label.clone(),
        ),
        GlobalSearchItem::Branch {
            repo_name, branch, ..
        } => (
            icon_branch(),
            branch.clone(),
            format!("分支 · 仓库: {repo_name}"),
            "分支".into(),
        ),
        GlobalSearchItem::Command {
            id,
            title,
            subtitle,
        } => {
            let ic = if *id == "fetch-all" || *id == "refresh-all" {
                icon_refresh()
            } else if *id == "open-ops" {
                icon_operations()
            } else {
                IconName::Search.into()
            };
            (ic, (*title).to_string(), (*subtitle).to_string(), "命令".into())
        }
    }
}
