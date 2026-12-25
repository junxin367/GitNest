use crate::debug_bridge::DebugBridgeHandle;
use crate::global_search::{GlobalSearchPanel, build_global_search_items};
use crate::theme::{apply_app_theme_with_colors, toggle_polarity};
use crate::ui_primitives::{
    CONTROL_H_REGULAR, configure_container_dialog, configure_info_dialog, flat_bordered_button,
    style_rect_button,
};
use gitnest_core::{
    BranchInfo, CommandPreflight, CommitDetail, CommitGraphRow, DiffDisplayPreference,
    DiffFileView, ExternalTerminalKind, ExternalToolKind, GitNestCommand, LastContentView,
    RepositoryFileBrowsingPreference, RepositoryTabPreference, RepositoryTarget,
    StagingSection, StashAction, StashEntry, ThemePolarity, WarningSeverity,
    WindowBounds as PersistedWindowBounds, WindowState, WorkspaceFacetFilter,
    WorkspaceTabPreference, apply_tapd_keyword_to_commit_message,
};
use gitnest_runtime::{DiscoveredExternalTool, ExternalToolLauncher, RuntimeSnapshot, WorkspaceRuntime};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
    WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    dialog::{DialogEntrance, DialogFooter},
    diff::{DiffEvent, DiffFile, DiffLinePosition, DiffLineRange, DiffMode, DiffSide, DiffState},
    input::{Input, InputEvent, InputState, TextareaState},
    notification::NotificationType,
    scroll::ScrollableElement as _,
    tag::Tag,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, Default)]
pub struct CommitDraftState {
    pub subject: String,
    pub body: String,
    pub push_after_commit: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveMainSurface {
    WorkspaceMatrix,
    RepositoryWorkbench,
    Operations,
    Settings,
}

impl ActiveMainSurface {
    pub fn is_full_page(self) -> bool {
        matches!(self, Self::Operations | Self::Settings)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    General,
    Appearance,
    Ai,
    Git,
    Account,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationFilterTab {
    All,
    Active,
    Failed,
    Completed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitInspectorView {
    Details,
    Files,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoWorkbenchTab {
    Overview,
    Changes,
    History,
    BranchesAndStashes,
    Worktrees,
}

impl RepoWorkbenchTab {
    pub fn to_preference(self) -> RepositoryTabPreference {
        match self {
            Self::Overview => RepositoryTabPreference::Overview,
            Self::Changes => RepositoryTabPreference::Changes,
            Self::History => RepositoryTabPreference::History,
            Self::BranchesAndStashes => RepositoryTabPreference::Branches,
            Self::Worktrees => RepositoryTabPreference::Worktrees,
        }
    }

    pub fn from_preference(pref: RepositoryTabPreference) -> Self {
        match pref {
            RepositoryTabPreference::Overview => Self::Overview,
            RepositoryTabPreference::Changes => Self::Changes,
            RepositoryTabPreference::History => Self::History,
            RepositoryTabPreference::Branches => Self::BranchesAndStashes,
            RepositoryTabPreference::Worktrees => Self::Worktrees,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedChangeEntry {
    pub path: String,
    pub section: StagingSection,
}

pub struct GitNestApp {
    pub runtime: Arc<WorkspaceRuntime>,
    pub runtime_snap: RuntimeSnapshot,
    pub surface: ActiveMainSurface,
    pub workspace_tab: WorkspaceTabPreference,
    pub repo_tab: RepoWorkbenchTab,
    pub settings_section: SettingsSection,
    pub operations_filter: OperationFilterTab,
    pub sidebar_collapsed: bool,
    pub workspace_root_collapsed: bool,
    pub inspector_open: bool,
    pub inspector_commit_view: CommitInspectorView,
    pub facet_filter: WorkspaceFacetFilter,
    pub matrix_selected_keys: HashSet<String>,
    pub worktree_selected_ids: HashSet<String>,
    pub tree_collapsed_dirs: HashSet<String>,
    pub last_synced_ws_id: String,
    pub discovered_tools: Vec<DiscoveredExternalTool>,
    pub commit_drafts: HashMap<String, CommitDraftState>,
    pub active_draft_key: Option<String>,
    pub changes_stash_mode: bool,

    pub sidebar_search_input: Entity<InputState>,
    pub inspector_ws_name_input: Entity<InputState>,
    pub changes_file_filter_input: Entity<InputState>,
    pub changes_diff_filter_input: Entity<InputState>,
    pub commit_subject_input: Entity<InputState>,
    pub commit_body_input: Entity<TextareaState>,
    pub push_after_commit: bool,
    pub commit_busy: bool,
    pub ai_generating: bool,

    pub selected_change: Option<SelectedChangeEntry>,
    pub diff_state: Entity<DiffState>,
    pub standalone_diff_state: Entity<DiffState>,
    pub last_diff_patch: Option<(bool, String, String)>,
    pub diff_search_open: bool,
    pub diff_search_hits: Vec<(String, DiffSide, u32)>,
    pub diff_search_active_ix: usize,
    pub diff_collapsed_sections: HashSet<StagingSection>,
    pub file_content_matches: HashMap<String, String>,

    pub history_all_branches: bool,
    pub history_ref_filter: Option<String>,
    pub history_limit: usize,
    pub history_has_more: bool,
    pub history_detail_open: bool,
    pub history_filter_open: bool,
    pub history_keyword_input: Entity<InputState>,
    pub history_author_input: Entity<InputState>,
    pub history_path_input: Entity<InputState>,
    pub history_loading: bool,
    pub history_rows: Vec<CommitGraphRow>,
    pub selected_commit_hash: Option<String>,
    pub selected_commit_detail: Option<CommitDetail>,
    pub history_diff_state: Entity<DiffState>,
    pub commit_drawer_file: Option<(String, String)>,
    pub commit_drawer_last_patch: Option<(String, String)>,
    pub commit_drawer_diff_state: Entity<DiffState>,

    pub branches: Vec<BranchInfo>,
    pub stashes: Vec<StashEntry>,
    pub selected_stash_ref: Option<String>,
    pub stash_diff_state: Entity<DiffState>,

    pub settings_ai_url_input: Entity<InputState>,
    pub settings_ai_model_input: Entity<InputState>,
    pub settings_ai_key_input: Entity<InputState>,
    pub settings_ai_prompt_input: Entity<TextareaState>,
    pub settings_ai_key_dirty: bool,
    pub settings_ai_key_visible: bool,
    pub settings_ui_color_input: Entity<InputState>,
    pub settings_bg_color_input: Entity<InputState>,
    pub ai_test_busy: bool,
    pub ai_test_result: Option<(bool, String)>,

    pub dialog_primary_input: Entity<InputState>,
    pub dialog_secondary_input: Entity<InputState>,
    pub quick_jump_input: Entity<InputState>,

    pub debug_bridge: Option<Arc<DebugBridgeHandle>>,
    pub(crate) _debug_task: Option<Task<()>>,
    _watcher_task: Option<Task<()>>,
    _active_query_task: Option<Task<()>>,
    _history_query_task: Option<Task<()>>,
    _commit_detail_task: Option<Task<()>>,
    pub _commit_drawer_task: Option<Task<()>>,
    _stash_diff_task: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl GitNestApp {
    pub fn new(
        runtime: Arc<WorkspaceRuntime>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let runtime_snap = runtime.snapshot();
        apply_app_theme_with_colors(
            runtime_snap.settings.appearance.theme,
            &runtime_snap.settings.appearance.theme_preset,
            runtime_snap.settings.appearance.ui_color.as_deref(),
            runtime_snap.settings.appearance.background_color.as_deref(),
            cx,
        );
        let discovered_tools = ExternalToolLauncher::discover_available();

        let initial_diff_mode = match runtime_snap.settings.diff.layout {
            DiffDisplayPreference::Unified => DiffMode::Unified,
            DiffDisplayPreference::Split => DiffMode::Split,
        };
        let initial_ctx = Some(runtime_snap.settings.diff.context_lines);

        let sidebar_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("筛选仓库..."));
        let inspector_ws_name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Workspace 显示名称")
                .default_value(runtime_snap.workspace.name.clone())
        });
        let changes_file_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("筛选文件或 Diff…"));
        let changes_diff_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("在当前 Diff 中搜索"));
        let settings_ui_color_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("跟随当前主题 (#2ec4b6)")
                .default_value(runtime_snap.settings.appearance.ui_color.clone().unwrap_or_default())
        });
        let settings_bg_color_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("跟随当前主题 (#111924)")
                .default_value(
                    runtime_snap
                        .settings
                        .appearance
                        .background_color
                        .clone()
                        .unwrap_or_default(),
                )
        });
        let commit_subject_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入提交信息"));
        let commit_body_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder("补充详细变更说明（可选）")
        });

        let history_keyword_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索提交说明、作者或邮箱"));
        let history_author_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("作者姓名/邮箱"));
        let history_path_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("限定文件路径"));

        let ai_cfg = &runtime_snap.settings.ai;
        let existing_key = runtime
            .storage()
            .read_ai_api_key(&runtime_snap.settings)
            .unwrap_or_default();
        let settings_ai_url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://api.example.com/v1")
                .default_value(ai_cfg.api_url.clone())
        });
        let settings_ai_model_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("gpt-4.1-mini")
                .default_value(ai_cfg.model.clone())
        });
        let settings_ai_key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(if ai_cfg.api_key_credential_ref.is_some() {
                    "已保存"
                } else {
                    "输入 API Key"
                })
                .default_value(existing_key)
        });
        let settings_ai_prompt_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(4)
                .placeholder("系统提示词")
        });
        settings_ai_prompt_input.update(cx, |s, cx| {
            s.set_value(ai_cfg.prompt.clone(), window, cx);
        });

        let dialog_primary_input = cx.new(|cx| InputState::new(window, cx));
        let dialog_secondary_input = cx.new(|cx| InputState::new(window, cx));
        let quick_jump_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入仓库名、分支或路径过滤..."));

        // 对齐 repositoryDiffWorkspaceConfiguration：嵌入式变更与历史抽屉固定默认单栏 Unified (3 行上下文)，
        // 独立 Diff 查看器 (standaloneDiffWorkspaceConfiguration) 跟随 settings.diff.layout 支持并排/统一双模式。
        let diff_state = cx.new(|cx| {
            DiffState::new(Vec::<DiffFile>::new(), cx)
                .with_mode(DiffMode::Unified)
                .with_context_lines(initial_ctx)
        });
        let standalone_diff_state = cx.new(|cx| {
            DiffState::new(Vec::<DiffFile>::new(), cx)
                .with_mode(initial_diff_mode)
                .with_context_lines(initial_ctx)
        });
        let history_diff_state = cx.new(|cx| {
            DiffState::new(Vec::<DiffFile>::new(), cx)
                .with_mode(DiffMode::Unified)
                .with_context_lines(Some(3))
        });
        let commit_drawer_diff_state = cx.new(|cx| {
            DiffState::new(Vec::<DiffFile>::new(), cx)
                .with_mode(DiffMode::Unified)
                .with_context_lines(initial_ctx)
        });
        let stash_diff_state =
            cx.new(|cx| DiffState::new(Vec::<DiffFile>::new(), cx).with_mode(DiffMode::Unified));

        let mut subs = Vec::new();
        subs.push(cx.observe_window_bounds(window, |this, window, _cx| {
            let wb = window.window_bounds();
            let (bounds, maximized) = match wb {
                WindowBounds::Windowed(b) => (b, false),
                WindowBounds::Maximized(b) => (b, true),
                WindowBounds::Fullscreen(b) => (b, true),
            };
            let w = f32::from(bounds.size.width).round().max(0.0) as u32;
            let h = f32::from(bounds.size.height).round().max(0.0) as u32;
            let x = f32::from(bounds.origin.x).round() as i32;
            let y = f32::from(bounds.origin.y).round() as i32;
            if w >= 400 && h >= 300 {
                let state = WindowState {
                    schema_version: gitnest_core::WINDOW_STATE_SCHEMA_VERSION,
                    bounds: PersistedWindowBounds {
                        x,
                        y,
                        width: w,
                        height: h,
                    },
                    maximized,
                    updated_at: chrono::Utc::now().to_rfc3339(),
                };
                let _ = this.runtime.storage().save_window_state(&state);
            }
        }));
        subs.push(cx.subscribe_in(&changes_file_filter_input, window, |this, _, ev: &InputEvent, win, cx| {
            if matches!(ev, InputEvent::Change) {
                this.refresh_changed_diff_content_matches(win, cx);
            }
            cx.notify();
        }));
        subs.push(cx.subscribe(&changes_diff_filter_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.recompute_diff_search_hits(cx);
            }
            cx.notify();
        }));
        subs.push(cx.subscribe(&sidebar_search_input, |_, _, _: &InputEvent, cx| {
            cx.notify();
        }));
        subs.push(cx.subscribe(&inspector_ws_name_input, |_, _, _: &InputEvent, cx| {
            cx.notify();
        }));
        subs.push(cx.subscribe(&commit_subject_input, |_, _, _: &InputEvent, cx| {
            cx.notify();
        }));
        subs.push(cx.subscribe(&settings_ai_key_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.settings_ai_key_dirty = true;
                cx.notify();
            }
        }));
        subs.push(cx.subscribe(&diff_state, |_, _, ev: &DiffEvent, cx| {
            if matches!(ev, DiffEvent::ConflictResolved(_, _)) {
                cx.notify();
            }
        }));

        let sidebar_collapsed = runtime_snap.settings.appearance.sidebar_collapsed;
        let restore = runtime_snap.settings.general.restore_last_view;
        let initial_ws_tab = if restore {
            runtime_snap.settings.navigation.workspace_tab
        } else {
            WorkspaceTabPreference::Overview
        };
        let initial_tab = if restore {
            RepoWorkbenchTab::from_preference(runtime_snap.settings.navigation.repository_tab)
        } else {
            RepoWorkbenchTab::Overview
        };
        let initial_surface = if restore
            && runtime_snap.settings.navigation.last_content_view == LastContentView::Repository
            && runtime_snap.workspace.default_target().is_some()
        {
            ActiveMainSurface::RepositoryWorkbench
        } else {
            ActiveMainSurface::WorkspaceMatrix
        };
        let last_synced_ws_id = runtime_snap.workspace.id.clone();
        let mut app = Self {
            runtime,
            runtime_snap,
            surface: initial_surface,
            workspace_tab: initial_ws_tab,
            repo_tab: initial_tab,
            settings_section: SettingsSection::General,
            operations_filter: OperationFilterTab::All,
            sidebar_collapsed,
            workspace_root_collapsed: false,
            inspector_open: false,
            inspector_commit_view: CommitInspectorView::Details,
            facet_filter: WorkspaceFacetFilter::All,
            matrix_selected_keys: HashSet::new(),
            worktree_selected_ids: HashSet::new(),
            tree_collapsed_dirs: HashSet::new(),
            last_synced_ws_id,
            discovered_tools,
            commit_drafts: HashMap::new(),
            active_draft_key: None,
            changes_stash_mode: false,
            sidebar_search_input,
            inspector_ws_name_input,
            changes_file_filter_input,
            changes_diff_filter_input,
            commit_subject_input,
            commit_body_input,
            push_after_commit: false,
            commit_busy: false,
            ai_generating: false,
            selected_change: None,
            diff_state,
            standalone_diff_state,
            last_diff_patch: None,
            diff_search_open: false,
            diff_search_hits: Vec::new(),
            diff_search_active_ix: 0,
            diff_collapsed_sections: HashSet::new(),
            file_content_matches: HashMap::new(),
            history_all_branches: true,
            history_ref_filter: None,
            history_limit: 200,
            history_has_more: false,
            history_detail_open: false,
            history_filter_open: false,
            history_keyword_input,
            history_author_input,
            history_path_input,
            history_loading: false,
            history_rows: Vec::new(),
            selected_commit_hash: None,
            selected_commit_detail: None,
            history_diff_state,
            commit_drawer_file: None,
            commit_drawer_last_patch: None,
            commit_drawer_diff_state,
            branches: Vec::new(),
            stashes: Vec::new(),
            selected_stash_ref: None,
            stash_diff_state,
            settings_ai_url_input,
            settings_ai_model_input,
            settings_ai_key_input,
            settings_ai_prompt_input,
            settings_ai_key_dirty: false,
            settings_ai_key_visible: false,
            settings_ui_color_input,
            settings_bg_color_input,
            ai_test_busy: false,
            ai_test_result: None,
            dialog_primary_input,
            dialog_secondary_input,
            quick_jump_input,
            debug_bridge: None,
            _debug_task: None,
            _watcher_task: None,
            _active_query_task: None,
            _history_query_task: None,
            _commit_detail_task: None,
            _commit_drawer_task: None,
            _stash_diff_task: None,
            _subs: subs,
        };

        app.start_runtime_subscription(window, cx);
        app.trigger_initial_scan_and_refresh(window, cx);
        app
    }

    pub fn current_target(&self) -> Option<RepositoryTarget> {
        self.runtime_snap.workspace.default_target()
    }

    pub fn sync_from_runtime(&mut self, cx: &mut Context<Self>) {
        self.runtime_snap = self.runtime.snapshot();
        cx.notify();
    }

    fn start_runtime_subscription(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let mut rx = self.runtime.subscribe_changes();
        let rt = Arc::clone(&self.runtime);
        self._watcher_task = Some(cx.spawn(async move |this, cx| {
            loop {
                let changed = cx
                    .background_spawn({
                        let mut rx_bg = rx.clone();
                        let rt_bg = Arc::clone(&rt);
                        async move { rt_bg.block_on(async move { rx_bg.changed().await.is_ok() }) }
                    })
                    .await;
                if !changed {
                    break;
                }
                let _ = *rx.borrow_and_update();
                if this
                    .update(cx, |app, cx| {
                        app.sync_from_runtime(cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    fn trigger_initial_scan_and_refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_spawn(async move {
                rt.block_on(async {
                    let snap = rt.snapshot();
                    if !snap.workspace.roots().is_empty() && snap.workspace.worktrees.is_empty() {
                        let _ = rt.rescan_current_workspace().await;
                    }
                    let _ = rt.refresh_all_targets(true).await;
                });
            })
            .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.sync_from_runtime(cx);
                app.sync_inspector_ws_name(window, cx);
                if app.surface == ActiveMainSurface::RepositoryWorkbench
                    && let Some(target) = app.current_target()
                {
                    app.load_branches_and_stashes_async(target.clone(), window, cx);
                    match app.repo_tab {
                        RepoWorkbenchTab::Changes => {
                            app.auto_select_first_change(&target, window, cx);
                        }
                        RepoWorkbenchTab::History => {
                            app.reload_commit_history(target, window, cx);
                        }
                        RepoWorkbenchTab::Overview
                        | RepoWorkbenchTab::BranchesAndStashes
                        | RepoWorkbenchTab::Worktrees => {}
                    }
                }
            });
        })
        .detach();
    }

    pub fn trigger_manual_refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_spawn(async move {
                rt.block_on(async {
                    let _ = rt.refresh_all_targets(false).await;
                })
            })
            .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.sync_from_runtime(cx);
                window.push_notification((NotificationType::Success, "已刷新全部仓库最新快照"), cx);
            });
        })
        .detach();
    }

    pub fn toggle_theme_polarity(&mut self, cx: &mut Context<Self>) {
        let mut next = self.runtime_snap.settings.clone();
        next.appearance.theme = toggle_polarity(next.appearance.theme);
        next.appearance.ui_color = None;
        next.appearance.background_color = None;
        apply_app_theme_with_colors(
            next.appearance.theme,
            &next.appearance.theme_preset,
            None,
            None,
            cx,
        );
        let _ = self.runtime.update_settings(next, None);
        self.sync_from_runtime(cx);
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
        let mut next = self.runtime_snap.settings.clone();
        next.appearance.theme = mode;
        next.appearance.theme_preset = name.to_string();
        next.appearance.ui_color = Some(accent_hex.to_string());
        next.appearance.background_color = Some(bg_hex.to_string());
        self.settings_ui_color_input
            .update(cx, |s, cx| s.set_value(accent_hex, window, cx));
        self.settings_bg_color_input
            .update(cx, |s, cx| s.set_value(bg_hex, window, cx));
        apply_app_theme_with_colors(mode, name, Some(accent_hex), Some(bg_hex), cx);
        let _ = self.runtime.update_settings(next, None);
        self.sync_from_runtime(cx);
    }

    pub fn apply_custom_theme_colors(&mut self, cx: &mut Context<Self>) {
        let ui_val = self.settings_ui_color_input.read(cx).value().trim().to_string();
        let bg_val = self.settings_bg_color_input.read(cx).value().trim().to_string();
        let mut next = self.runtime_snap.settings.clone();
        next.appearance.ui_color = (!ui_val.is_empty()).then_some(ui_val);
        next.appearance.background_color = (!bg_val.is_empty()).then_some(bg_val);
        apply_app_theme_with_colors(
            next.appearance.theme,
            &next.appearance.theme_preset,
            next.appearance.ui_color.as_deref(),
            next.appearance.background_color.as_deref(),
            cx,
        );
        let _ = self.runtime.update_settings(next, None);
        self.sync_from_runtime(cx);
    }

    pub fn reset_custom_theme_colors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut next = self.runtime_snap.settings.clone();
        next.appearance.ui_color = None;
        next.appearance.background_color = None;
        self.settings_ui_color_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.settings_bg_color_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        apply_app_theme_with_colors(next.appearance.theme, &next.appearance.theme_preset, None, None, cx);
        let _ = self.runtime.update_settings(next, None);
        self.sync_from_runtime(cx);
    }

    pub fn toggle_ai_key_visibility(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_ai_key_visible = !self.settings_ai_key_visible;
        let visible = self.settings_ai_key_visible;
        self.settings_ai_key_input
            .update(cx, |s, cx| s.set_masked(!visible, window, cx));
        cx.notify();
    }

    pub fn test_ai_connection_async(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.settings_ai_url_input.read(cx).value().to_string();
        let model = self.settings_ai_model_input.read(cx).value().to_string();
        let key_override = self
            .settings_ai_key_dirty
            .then(|| self.settings_ai_key_input.read(cx).value().to_string());
        self.ai_test_busy = true;
        self.ai_test_result = None;
        cx.notify();
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        rt.test_ai_connection(&url, &model, key_override.as_deref())
                            .await
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, _w, cx| {
                app.ai_test_busy = false;
                app.ai_test_result = Some(match res {
                    Ok(msg) => (true, msg),
                    Err(e) => (false, e.to_string()),
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub fn move_group_order(&mut self, group_id: String, delta: isize, cx: &mut Context<Self>) {
        let _ = self.runtime.move_group(&group_id, delta);
        self.sync_from_runtime(cx);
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
            });
        entry.tree_directories_collapsed = collapsed;
        let _ = self.runtime.update_settings(next, None);
        self.sync_from_runtime(cx);
    }

    pub fn adjust_commit_panel_height(&mut self, delta: i32, cx: &mut Context<Self>) {
        let mut next = self.runtime_snap.settings.clone();
        next.diff.commit_panel_height = (next.diff.commit_panel_height as i32 + delta)
            .clamp(180, 420) as u32;
        let _ = self.runtime.update_settings(next, None);
        self.sync_from_runtime(cx);
    }

    pub fn stage_directory_files(
        &mut self,
        target: RepositoryTarget,
        paths: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move { rt.block_on(async { rt.stage_files(&target, &paths).await }) })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.sync_from_runtime(cx);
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
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move { rt.block_on(async { rt.unstage_files(&target, &paths).await }) })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.sync_from_runtime(cx);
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
        self.commit_drafts.insert(
            key,
            CommitDraftState {
                subject: self.commit_subject_input.read(cx).value().to_string(),
                body: self.commit_body_input.read(cx).value().to_string(),
                push_after_commit: self.push_after_commit,
            },
        );
    }

    fn restore_commit_draft_for(
        &mut self,
        target: &RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = format!("{}:{}:{}", self.runtime_snap.workspace.id, target.repository_id, target.worktree_id);
        let draft = self.commit_drafts.get(&key).cloned().unwrap_or_default();
        self.active_draft_key = Some(key);
        self.commit_subject_input
            .update(cx, |s, cx| s.set_value(draft.subject, window, cx));
        self.commit_body_input
            .update(cx, |s, cx| s.set_value(draft.body, window, cx));
        self.push_after_commit = draft.push_after_commit;
    }

    pub fn open_commit_in_remote_browser(
        &mut self,
        target: RepositoryTarget,
        commit_hash: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |_this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.resolve_origin_commit_url(&target, &commit_hash).await })
                })
                .await;
            let _ = _this.update_in(cx, |_app, window, cx| match res {
                Ok(Some(url)) => {
                    if let Err(e) = ExternalToolLauncher::open_url(&url) {
                        window.push_notification((NotificationType::Error, e.to_string()), cx);
                    }
                }
                Ok(None) => window.push_notification(
                    (NotificationType::Warning, "未能解析当前仓库 origin 远程提交地址"),
                    cx,
                ),
                Err(e) => window.push_notification((NotificationType::Error, e.to_string()), cx),
            });
        })
        .detach();
    }

    pub fn open_rename_branch_dialog(
        &mut self,
        target: RepositoryTarget,
        old_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(old_name.clone()));
        let ent = cx.entity().clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let inp = input.clone();
            let e = ent.clone();
            let t = target.clone();
            let old = old_name.clone();
            configure_container_dialog(dialog, 420.0)
                .title(format!("重命名分支: {old_name}"))
                .centered()
                .child(Input::new(&inp).h(px(CONTROL_H_REGULAR)))
                .footer(
                    DialogFooter::new()
                        .child(
                            flat_bordered_button(
                                "br-ren-cancel",
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                                cx,
                            )
                            .label("取消")
                            .on_click(|_, w, cx| w.close_dialog(cx)),
                        )
                        .child(
                            style_rect_button(
                                Button::new("br-ren-ok").primary(),
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                            )
                            .label("重命名")
                            .on_click(move |_, w, cx| {
                            let new_name = inp.read(cx).value().trim().to_string();
                            if new_name.is_empty() || new_name == old {
                                return;
                            }
                            w.close_dialog(cx);
                            e.update(cx, |app, cx| {
                                app.request_command_with_preflight(
                                    GitNestCommand::RenameBranch {
                                        target: t.clone(),
                                        old_name: old.clone(),
                                        new_name,
                                    },
                                    w,
                                    cx,
                                );
                            });
                        })),
                )
        });
    }

    pub fn open_set_upstream_dialog(
        &mut self,
        target: RepositoryTarget,
        branch: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let default_up = format!("origin/{branch}");
        let input = cx.new(|cx| InputState::new(window, cx).default_value(default_up));
        let ent = cx.entity().clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let inp = input.clone();
            let e = ent.clone();
            let t = target.clone();
            let br = branch.clone();
            configure_container_dialog(dialog, 420.0)
                .title(format!("设置 {branch} 上游跟踪分支"))
                .centered()
                .child(Input::new(&inp).h(px(CONTROL_H_REGULAR)))
                .footer(
                    DialogFooter::new()
                        .child(
                            flat_bordered_button("up-cancel", CONTROL_H_REGULAR, false, 1200.0, cx)
                                .label("取消")
                                .on_click(|_, w, cx| w.close_dialog(cx)),
                        )
                        .child(
                            style_rect_button(
                                Button::new("up-ok").primary(),
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                            )
                            .label("保存")
                            .on_click(move |_, w, cx| {
                            let upstream = inp.read(cx).value().trim().to_string();
                            if upstream.is_empty() {
                                return;
                            }
                            w.close_dialog(cx);
                            e.update(cx, |app, cx| {
                                app.request_command_with_preflight(
                                    GitNestCommand::SetBranchUpstream {
                                        target: t.clone(),
                                        branch: br.clone(),
                                        upstream,
                                    },
                                    w,
                                    cx,
                                );
                            });
                        })),
                )
        });
    }

    pub fn toggle_sidebar_collapsed(&mut self, cx: &mut Context<Self>) {
        self.sidebar_collapsed = !self.sidebar_collapsed;
        let mut next = self.runtime_snap.settings.clone();
        next.appearance.sidebar_collapsed = self.sidebar_collapsed;
        let _ = self.runtime.update_settings(next, None);
        self.sync_from_runtime(cx);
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

    pub fn set_main_surface(&mut self, surface: ActiveMainSurface, cx: &mut Context<Self>) {
        self.surface = surface;
        if surface != ActiveMainSurface::RepositoryWorkbench {
            self.commit_drawer_file = None;
            self.history_detail_open = false;
            self.diff_search_open = false;
        }
        if surface.is_full_page() {
            self.inspector_open = false;
        }
        let view_pref = match surface {
            ActiveMainSurface::WorkspaceMatrix => Some(LastContentView::Workspace),
            ActiveMainSurface::RepositoryWorkbench => Some(LastContentView::Repository),
            ActiveMainSurface::Operations | ActiveMainSurface::Settings => None,
        };
        if let Some(pref) = view_pref
            && self.runtime_snap.settings.navigation.last_content_view != pref
        {
            let mut next = self.runtime_snap.settings.clone();
            next.navigation.last_content_view = pref;
            let _ = self.runtime.update_settings(next, None);
            self.runtime_snap = self.runtime.snapshot();
        }
        cx.notify();
    }

    pub fn set_workspace_tab(
        &mut self,
        tab: WorkspaceTabPreference,
        cx: &mut Context<Self>,
    ) {
        self.workspace_tab = tab;
        if self.runtime_snap.settings.navigation.workspace_tab != tab {
            let mut next = self.runtime_snap.settings.clone();
            next.navigation.workspace_tab = tab;
            let _ = self.runtime.update_settings(next, None);
            self.runtime_snap = self.runtime.snapshot();
        }
        cx.notify();
    }

    pub fn toggle_inspector_open(&mut self, cx: &mut Context<Self>) {
        self.inspector_open = !self.inspector_open;
        self.commit_drawer_file = None;
        if !self.inspector_open {
            self.history_detail_open = false;
        }
        cx.notify();
    }

    pub fn navigate_to_settings_section(
        &mut self,
        section: SettingsSection,
        cx: &mut Context<Self>,
    ) {
        self.settings_section = section;
        self.surface = ActiveMainSurface::Settings;
        cx.notify();
    }

    pub fn toggle_group_collapsed(
        &mut self,
        group_id: String,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) {
        let _ = self.runtime.set_group_collapsed(&group_id, collapsed);
        self.sync_from_runtime(cx);
    }

    pub fn toggle_all_groups_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        let _ = self.runtime.set_all_groups_collapsed(collapsed);
        self.sync_from_runtime(cx);
    }

    pub fn open_rename_group_dialog(
        &mut self,
        group_id: String,
        current_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dialog_primary_input
            .update(cx, |s, cx| s.set_value(current_name, window, cx));
        let input = self.dialog_primary_input.clone();
        let entity = cx.entity().clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let inp = input.clone();
            let ent = entity.clone();
            let gid = group_id.clone();
            configure_container_dialog(dialog, 400.0)
                .title("重命名分组")
                .centered()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .text_xs()
                        .child("输入新的分组名称：")
                        .child(Input::new(&inp).h(px(CONTROL_H_REGULAR))),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            flat_bordered_button(
                                "grp-ren-cancel",
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                                cx,
                            )
                            .label("取消")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            style_rect_button(
                                Button::new("grp-ren-ok").primary(),
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                            )
                            .label("保存")
                            .on_click(
                            move |_, window, cx| {
                                let name = inp.read(cx).value().trim().to_string();
                                if name.is_empty() {
                                    return;
                                }
                                window.close_dialog(cx);
                                ent.update(cx, |app, cx| {
                                    match app.runtime.rename_group(&gid, &name) {
                                        Ok(()) => {
                                            app.sync_from_runtime(cx);
                                            window.push_notification(
                                                (NotificationType::Success, "已重命名分组"),
                                                cx,
                                            );
                                        }
                                        Err(e) => {
                                            window.push_notification(
                                                (NotificationType::Error, e.to_string()),
                                                cx,
                                            );
                                        }
                                    }
                                });
                            },
                        )),
                )
        });
    }

    pub fn sync_inspector_ws_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.last_synced_ws_id != self.runtime_snap.workspace.id {
            self.last_synced_ws_id = self.runtime_snap.workspace.id.clone();
        }
        let ws_name = self.runtime_snap.workspace.name.clone();
        self.inspector_ws_name_input
            .update(cx, |s, cx| s.set_value(ws_name, window, cx));
    }

    pub fn save_inspector_workspace_name(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let new_name = self.inspector_ws_name_input.read(cx).value().trim().to_string();
        if new_name.is_empty() || new_name == self.runtime_snap.workspace.name {
            return;
        }
        let ws_id = self.runtime_snap.workspace.id.clone();
        match self.runtime.rename_workspace(&ws_id, &new_name) {
            Ok(()) => {
                self.sync_from_runtime(cx);
                self.sync_inspector_ws_name(window, cx);
                window.push_notification((NotificationType::Success, "已更新 Workspace 名称"), cx);
            }
            Err(err) => {
                window.push_notification((NotificationType::Error, err.to_string()), cx);
            }
        }
    }

    pub fn save_settings_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut next = self.runtime_snap.settings.clone();
        next.ai.api_url = self.settings_ai_url_input.read(cx).value().to_string();
        next.ai.model = self.settings_ai_model_input.read(cx).value().to_string();
        next.ai.prompt = self.settings_ai_prompt_input.read(cx).value().to_string();
        let api_key_override = self
            .settings_ai_key_dirty
            .then(|| self.settings_ai_key_input.read(cx).value().to_string());

        match self
            .runtime
            .update_settings(next, api_key_override.as_deref())
        {
            Ok(()) => {
                self.settings_ai_key_dirty = false;
                self.sync_from_runtime(cx);
                window.push_notification(
                    (NotificationType::Success, "设置与 DPAPI 凭据已安全保存"),
                    cx,
                );
            }
            Err(err) => {
                window.push_notification((NotificationType::Error, err.to_string()), cx);
            }
        }
    }

    pub fn confirm_clear_ai_api_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entity = cx.entity().clone();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let ent = entity.clone();
            let danger_color = cx.theme().danger;
            alert
                .icon(Icon::new(IconName::TriangleAlert).text_color(danger_color))
                .title("清除 AI API Key")
                .description("确定要清除已保存的 AI API Key 及其本地 DPAPI 密文吗？此操作无法撤销。")
                .entrance(DialogEntrance::FadeSlide)
                .confirm()
                .ok_text("确认清除")
                .ok_variant(ButtonVariant::Danger)
                .cancel_text("取消")
                .on_ok(move |_, window, cx| {
                    ent.update(cx, |app, cx| {
                        let next = app.runtime_snap.settings.clone();
                        match app.runtime.update_settings(next, Some("")) {
                            Ok(()) => {
                                app.settings_ai_key_dirty = false;
                                app.settings_ai_key_input
                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                app.sync_from_runtime(cx);
                                window.push_notification(
                                    (NotificationType::Success, "已清除 AI API Key"),
                                    cx,
                                );
                            }
                            Err(e) => {
                                window.push_notification(
                                    (NotificationType::Error, e.to_string()),
                                    cx,
                                );
                            }
                        }
                    });
                    true
                })
        });
    }

    pub fn activate_repository_target(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_current_commit_draft(cx);
        self.commit_drawer_file = None;
        self.history_detail_open = false;
        self.diff_search_open = false;
        self.file_content_matches.clear();
        self.changes_stash_mode = false;
        self.history_limit = 200;
        self.history_ref_filter = None;
        let _ = self.runtime.select_target(target.clone());
        self.surface = ActiveMainSurface::RepositoryWorkbench;
        self.selected_change = None;
        if self.runtime_snap.settings.navigation.last_content_view != LastContentView::Repository {
            let mut next = self.runtime_snap.settings.clone();
            next.navigation.last_content_view = LastContentView::Repository;
            next.navigation.repository_tab = self.repo_tab.to_preference();
            let _ = self.runtime.update_settings(next, None);
        }
        self.sync_from_runtime(cx);
        self.restore_commit_draft_for(&target, window, cx);

        self.load_branches_and_stashes_async(target.clone(), window, cx);
        match self.repo_tab {
            RepoWorkbenchTab::Changes => self.auto_select_first_change(&target, window, cx),
            RepoWorkbenchTab::Overview | RepoWorkbenchTab::History => {
                self.reload_commit_history(target, window, cx);
            }
            RepoWorkbenchTab::BranchesAndStashes | RepoWorkbenchTab::Worktrees => {}
        }
    }

    pub fn switch_repo_tab(
        &mut self,
        tab: RepoWorkbenchTab,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if tab != RepoWorkbenchTab::History {
            self.commit_drawer_file = None;
            if self.history_detail_open {
                self.history_detail_open = false;
                self.inspector_open = false;
            }
        }
        if tab != RepoWorkbenchTab::Changes && tab != RepoWorkbenchTab::History {
            self.diff_search_open = false;
        }
        self.repo_tab = tab;
        let pref = tab.to_preference();
        if self.runtime_snap.settings.navigation.repository_tab != pref {
            let mut next = self.runtime_snap.settings.clone();
            next.navigation.repository_tab = pref;
            let _ = self.runtime.update_settings(next, None);
            self.runtime_snap = self.runtime.snapshot();
        }
        cx.notify();
        match tab {
            RepoWorkbenchTab::Changes => self.auto_select_first_change(&target, window, cx),
            RepoWorkbenchTab::Overview | RepoWorkbenchTab::History => {
                self.reload_commit_history(target, window, cx);
            }
            RepoWorkbenchTab::BranchesAndStashes => {
                self.load_branches_and_stashes_async(target, window, cx);
            }
            RepoWorkbenchTab::Worktrees => {}
        }
    }

    fn auto_select_first_change(
        &mut self,
        target: &RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let snap_changes = self
            .runtime_snap
            .snapshots
            .get(&target.key())
            .map(|s| s.changes.clone())
            .unwrap_or_default();

        // 若当前已选中项仍存在于最新变更列表，则保留用户当前查看焦点
        let preserved = self.selected_change.as_ref().and_then(|cur| {
            snap_changes
                .iter()
                .find(|c| c.path == cur.path && change_entry_section(c) == cur.section)
                .map(|_| cur.clone())
        });

        let next_entry = preserved.or_else(|| {
            snap_changes.first().map(|c| SelectedChangeEntry {
                path: c.path.clone(),
                section: change_entry_section(c),
            })
        });

        if let Some(entry) = next_entry {
            self.select_change_file(target.clone(), entry, window, cx);
        } else {
            self.selected_change = None;
            self.diff_state
                .update(cx, |d, cx| d.set_files(Vec::<DiffFile>::new(), cx));
            cx.notify();
        }
    }

    pub fn confirm_discard_directory_files(
        &mut self,
        target: RepositoryTarget,
        paths: Vec<String>,
        is_untracked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = paths.len();
        let entity = cx.entity().clone();
        let desc = format!(
            "确定要永久丢弃该目录下 {count} 个文件的{}吗？此操作无法撤销。",
            if is_untracked { "未跟踪新文件" } else { "未暂存修改" }
        );
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let ent = entity.clone();
            let t = target.clone();
            let p_list = paths.clone();
            let danger_color = cx.theme().danger;
            alert
                .icon(Icon::new(IconName::TriangleAlert).text_color(danger_color))
                .title("丢弃整个目录变更")
                .description(desc.clone())
                .entrance(DialogEntrance::FadeSlide)
                .confirm()
                .ok_text("确认丢弃")
                .ok_variant(ButtonVariant::Danger)
                .cancel_text("取消")
                .on_ok(move |_, window, cx| {
                    ent.update(cx, |app, cx| {
                        let rt = Arc::clone(&app.runtime);
                        let (tracked, untracked) = if is_untracked {
                            (Vec::new(), p_list.clone())
                        } else {
                            (p_list.clone(), Vec::new())
                        };
                        let t_run = t.clone();
                        cx.spawn_in(window, async move |this, cx| {
                            let res = cx
                                .background_spawn(async move {
                                    rt.block_on(async {
                                        rt.discard_files(&t_run, &tracked, &untracked).await
                                    })
                                })
                                .await;
                            let _ = this.update_in(cx, |app, window, cx| {
                                app.sync_from_runtime(cx);
                                if let Err(e) = res {
                                    window.push_notification(
                                        (NotificationType::Error, e.to_string()),
                                        cx,
                                    );
                                } else {
                                    window.push_notification(
                                        (NotificationType::Success, format!("已丢弃 {count} 个文件变更")),
                                        cx,
                                    );
                                }
                            });
                        })
                        .detach();
                    });
                    true
                })
        });
    }

    pub fn open_diff_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let can_search = (self.repo_tab == RepoWorkbenchTab::Changes
            && !self.changes_stash_mode
            && self.last_diff_patch.as_ref().is_some_and(|(is_c, _, p)| !*is_c && !p.is_empty()))
            || (self.repo_tab == RepoWorkbenchTab::History
                && self.commit_drawer_file.is_some()
                && self.commit_drawer_last_patch.as_ref().is_some_and(|(_, p)| !p.is_empty()));
        if !can_search {
            return;
        }
        self.diff_search_open = true;
        self.changes_diff_filter_input
            .update(cx, |s, cx| s.focus(window, cx));
        self.recompute_diff_search_hits(cx);
        cx.notify();
    }

    pub fn close_diff_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.diff_search_open = false;
        self.diff_search_hits.clear();
        self.diff_search_active_ix = 0;
        self.changes_diff_filter_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.diff_state
            .update(cx, |d, cx| d.set_selected_lines(None, cx));
        self.standalone_diff_state
            .update(cx, |d, cx| d.set_selected_lines(None, cx));
        self.commit_drawer_diff_state
            .update(cx, |d, cx| d.set_selected_lines(None, cx));
        cx.notify();
    }

    pub fn move_diff_search_hit(&mut self, delta: isize, cx: &mut Context<Self>) {
        let total = self.diff_search_hits.len();
        if total == 0 {
            return;
        }
        let next = (self.diff_search_active_ix as isize + delta).rem_euclid(total as isize) as usize;
        self.diff_search_active_ix = next;
        self.reveal_active_diff_search_hit(cx);
        cx.notify();
    }

    fn reveal_active_diff_search_hit(&mut self, cx: &mut Context<Self>) {
        let Some((path, side, line)) = self
            .diff_search_hits
            .get(self.diff_search_active_ix)
            .cloned()
        else {
            self.diff_state
                .update(cx, |d, cx| d.set_selected_lines(None, cx));
            self.standalone_diff_state
                .update(cx, |d, cx| d.set_selected_lines(None, cx));
            self.commit_drawer_diff_state
                .update(cx, |d, cx| d.set_selected_lines(None, cx));
            return;
        };
        let pos = DiffLinePosition::new(path.clone(), side, line as usize);
        let range = DiffLineRange::new(path, side, line as usize, line as usize);
        if self.repo_tab == RepoWorkbenchTab::History && self.commit_drawer_file.is_some() {
            self.commit_drawer_diff_state.update(cx, |d, cx| {
                d.scroll_to_line(pos, cx);
                d.set_selected_lines(Some(range), cx);
            });
        } else {
            self.diff_state.update(cx, |d, cx| {
                d.scroll_to_line(pos.clone(), cx);
                d.set_selected_lines(Some(range.clone()), cx);
            });
            self.standalone_diff_state.update(cx, |d, cx| {
                d.scroll_to_line(pos, cx);
                d.set_selected_lines(Some(range), cx);
            });
        }
    }

    pub(crate) fn recompute_diff_search_hits(&mut self, cx: &mut Context<Self>) {
        if self.repo_tab == RepoWorkbenchTab::History && self.commit_drawer_file.is_some() {
            let kw = self
                .changes_diff_filter_input
                .read(cx)
                .value()
                .trim()
                .to_lowercase();
            self.diff_search_hits = if kw.is_empty() {
                Vec::new()
            } else if let Some((path, patch)) = &self.commit_drawer_last_patch {
                collect_patch_search_hits(path, patch, &kw)
            } else {
                Vec::new()
            };
            self.diff_search_active_ix = 0;
            self.reveal_active_diff_search_hit(cx);
            return;
        }

        let Some((is_conflict, path, payload)) = self.last_diff_patch.clone() else {
            return;
        };
        if is_conflict {
            let parsed = DiffFile::parse_conflicts(path.clone(), &payload)
                .map(|f| vec![f])
                .unwrap_or_default();
            let parsed_sa = DiffFile::parse_conflicts(path, &payload)
                .map(|f| vec![f])
                .unwrap_or_default();
            self.diff_state.update(cx, |d, cx| d.set_files(parsed, cx));
            self.standalone_diff_state
                .update(cx, |d, cx| d.set_files(parsed_sa, cx));
            self.diff_search_hits.clear();
            self.diff_search_active_ix = 0;
            return;
        }
        // 永不破坏/过滤原始 Diff Hunks，完整载入后基于行号跳转高亮匹配项
        let parsed = DiffFile::parse(&payload).unwrap_or_default();
        let parsed_sa = DiffFile::parse(&payload).unwrap_or_default();
        self.diff_state.update(cx, |d, cx| d.set_files(parsed, cx));
        self.standalone_diff_state
            .update(cx, |d, cx| d.set_files(parsed_sa, cx));

        let kw = self
            .changes_diff_filter_input
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        self.diff_search_hits = if kw.is_empty() {
            Vec::new()
        } else {
            collect_patch_search_hits(&path, &payload, &kw)
        };
        self.diff_search_active_ix = 0;
        self.reveal_active_diff_search_hit(cx);
    }

    fn refresh_changed_diff_content_matches(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let q = self
            .changes_file_filter_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        if q.chars().count() < 2 {
            self.file_content_matches.clear();
            return;
        }
        let Some(target) = self.current_target() else {
            return;
        };
        let changes = self
            .runtime_snap
            .snapshots
            .get(&target.key())
            .map(|s| s.changes.clone())
            .unwrap_or_default();
        if changes.is_empty() {
            return;
        }
        let q_lower = q.to_lowercase();
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let matched = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let mut out = HashMap::new();
                        for c in changes.into_iter().take(120) {
                            let sec = change_entry_section(&c);
                            if sec == StagingSection::Conflicted {
                                continue;
                            }
                            if let Ok(patch) = rt
                                .load_diff_patch(
                                    &target,
                                    Some(&c.path),
                                    sec == StagingSection::Staged,
                                    sec == StagingSection::Untracked,
                                    3,
                                )
                                .await
                            {
                                for line in patch.lines() {
                                    if (line.starts_with('+') || line.starts_with('-') || line.starts_with(' '))
                                        && !line.starts_with("+++")
                                        && !line.starts_with("---")
                                        && line[1..].to_lowercase().contains(&q_lower)
                                    {
                                        let key = format!("{:?}:{}", sec, c.path);
                                        out.insert(key, line[1..].trim().chars().take(72).collect());
                                        break;
                                    }
                                }
                            }
                        }
                        out
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, _w, cx| {
                let cur_q = app.changes_file_filter_input.read(cx).value().trim().to_string();
                if cur_q == q {
                    app.file_content_matches = matched;
                    cx.notify();
                }
            });
        })
        .detach();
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
        content_query: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.changes_stash_mode = false;
        self.selected_change = Some(entry.clone());
        if let Some(q) = content_query.filter(|s| !s.trim().is_empty()) {
            self.diff_search_open = true;
            self.changes_diff_filter_input
                .update(cx, |s, cx| s.set_value(q, window, cx));
        } else {
            self.diff_search_open = false;
            self.diff_search_hits.clear();
            self.diff_search_active_ix = 0;
            self.changes_diff_filter_input
                .update(cx, |s, cx| s.set_value("", window, cx));
        }
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        let ctx_lines = self.runtime_snap.settings.diff.context_lines;
        self._active_query_task = Some(cx.spawn_in(window, async move |this, cx| {
            let files_res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        if entry.section == StagingSection::Conflicted {
                            let raw = rt.load_conflict_source(&target, &entry.path).await?;
                            Ok::<_, gitnest_core::GitNestError>((true, entry.path, raw))
                        } else {
                            let patch = rt
                                .load_diff_patch(
                                    &target,
                                    Some(&entry.path),
                                    entry.section == StagingSection::Staged,
                                    entry.section == StagingSection::Untracked,
                                    ctx_lines,
                                )
                                .await?;
                            Ok((false, entry.path, patch))
                        }
                    })
                })
                .await;

            let _ = this.update_in(cx, |app, _win, cx| {
                if let Ok((is_conflict, path, payload)) = files_res {
                    app.last_diff_patch = Some((is_conflict, path, payload));
                    app.recompute_diff_search_hits(cx);
                }
                cx.notify();
            });
        }));
    }

    pub fn save_resolved_conflict(
        &mut self,
        target: RepositoryTarget,
        relative_path: String,
        resolved_content: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn({
                    let t = target.clone();
                    let p = relative_path.clone();
                    async move {
                        rt.block_on(async { rt.resolve_conflict_file(&t, &p, &resolved_content).await })
                    }
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.sync_from_runtime(cx);
                match res {
                    Ok(()) => {
                        app.auto_select_first_change(&target, window, cx);
                        window.push_notification(
                            (
                                NotificationType::Success,
                                format!("已保存并标记冲突解决: {relative_path}"),
                            ),
                            cx,
                        );
                    }
                    Err(e) => {
                        window.push_notification((NotificationType::Error, e.to_string()), cx);
                    }
                }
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
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let _ = cx
                .background_spawn({
                    let t = target.clone();
                    async move { rt.block_on(async { rt.stage_files(&t, &[path]).await }) }
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.sync_from_runtime(cx);
                app.auto_select_first_change(&target, window, cx);
            });
        })
        .detach();
    }

    pub fn unstage_single_file(
        &mut self,
        target: RepositoryTarget,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let _ = cx
                .background_spawn({
                    let t = target.clone();
                    async move { rt.block_on(async { rt.unstage_files(&t, &[path]).await }) }
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.sync_from_runtime(cx);
                app.auto_select_first_change(&target, window, cx);
            });
        })
        .detach();
    }

    pub fn stage_all_changes(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let _ = cx
                .background_spawn({
                    let t = target.clone();
                    async move { rt.block_on(async { rt.stage_all(&t).await }) }
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.sync_from_runtime(cx);
                app.auto_select_first_change(&target, window, cx);
            });
        })
        .detach();
    }

    pub fn unstage_all_changes(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let _ = cx
                .background_spawn({
                    let t = target.clone();
                    async move { rt.block_on(async { rt.unstage_all(&t).await }) }
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.sync_from_runtime(cx);
                app.auto_select_first_change(&target, window, cx);
            });
        })
        .detach();
    }

    pub fn confirm_discard_single_file(
        &mut self,
        target: RepositoryTarget,
        path: String,
        is_untracked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entity = cx.entity().clone();
        let desc = format!("确定要永久丢弃文件 `{path}` 的本地修改吗？此操作无法撤销。");
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let ent = entity.clone();
            let t = target.clone();
            let p = path.clone();
            let danger_color = cx.theme().danger;
            alert
                .icon(Icon::new(IconName::TriangleAlert).text_color(danger_color))
                .title("丢弃文件修改")
                .description(desc.clone())
                .entrance(DialogEntrance::FadeSlide)
                .confirm()
                .ok_text("确认丢弃")
                .ok_variant(ButtonVariant::Danger)
                .cancel_text("取消")
                .on_ok(move |_, window, cx| {
                    ent.update(cx, |app, cx| {
                        let rt = Arc::clone(&app.runtime);
                        let t_run = t.clone();
                        let p_run = p.clone();
                        cx.spawn_in(window, async move |this, cx| {
                            let res = cx
                                .background_spawn(async move {
                                    rt.block_on(async {
                                        if is_untracked {
                                            rt.discard_files(&t_run, &[], &[p_run]).await
                                        } else {
                                            rt.discard_files(&t_run, &[p_run], &[]).await
                                        }
                                    })
                                })
                                .await;
                            let _ = this.update_in(cx, |app, window, cx| {
                                app.sync_from_runtime(cx);
                                if let Err(e) = res {
                                    window.push_notification(
                                        (NotificationType::Error, e.to_string()),
                                        cx,
                                    );
                                }
                            });
                        })
                        .detach();
                    });
                    true
                })
        });
    }

    pub fn composed_commit_message(&self, cx: &App) -> String {
        let subj = self.commit_subject_input.read(cx).value().trim().to_string();
        let body = self.commit_body_input.read(cx).value().trim().to_string();
        let raw = if body.is_empty() {
            subj
        } else {
            format!("{subj}\n\n{body}")
        };
        let kw = self
            .runtime_snap
            .settings
            .tapd_keyword_for_workspace(&self.runtime_snap.workspace.id);
        apply_tapd_keyword_to_commit_message(&raw, &kw)
    }

    pub fn submit_commit(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let subj = self.commit_subject_input.read(cx).value().trim().to_string();
        if subj.is_empty() {
            return;
        }
        let body_raw = self.commit_body_input.read(cx).value().trim().to_string();
        let kw = self
            .runtime_snap
            .settings
            .tapd_keyword_for_workspace(&self.runtime_snap.workspace.id);
        let full_msg = apply_tapd_keyword_to_commit_message(
            &if body_raw.is_empty() {
                subj.clone()
            } else {
                format!("{subj}\n\n{body_raw}")
            },
            &kw,
        );
        let mut msg_lines = full_msg.lines();
        let final_subj = msg_lines.next().unwrap_or(&subj).to_string();
        let body = msg_lines.collect::<Vec<_>>().join("\n").trim().to_string();
        let push_after = self.push_after_commit;
        self.commit_busy = true;
        cx.notify();

        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn({
                    let t = target.clone();
                    async move {
                        rt.block_on(async {
                            let body_opt = (!body.is_empty()).then_some(body.as_str());
                            let sha = rt.commit_staged(&t, &final_subj, body_opt).await?;
                            if push_after {
                                let pf = rt.preflight_command(GitNestCommand::BatchPush {
                                    targets: vec![t],
                                    remote: None,
                                    force_with_lease: false,
                                });
                                let _ = rt.execute_preflighted(&pf.preflight_id).await?;
                            }
                            Ok::<_, gitnest_core::GitNestError>(sha)
                        })
                    }
                })
                .await;

            let _ = this.update_in(cx, |app, window, cx| {
                app.commit_busy = false;
                app.sync_from_runtime(cx);
                match res {
                    Ok(sha) => {
                        app.commit_subject_input
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        app.commit_body_input
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        app.auto_select_first_change(&target, window, cx);
                        window.push_notification(
                            (NotificationType::Success, format!("提交成功 ({sha})")),
                            cx,
                        );
                    }
                    Err(e) => {
                        window.push_notification((NotificationType::Error, e.to_string()), cx);
                    }
                }
            });
        })
        .detach();
    }

    pub fn generate_ai_commit_message(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ai_generating = true;
        cx.notify();
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.generate_ai_commit_draft(&target).await })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.ai_generating = false;
                match res {
                    Ok(draft) => {
                        let mut lines = draft.lines();
                        let first = lines.next().unwrap_or("").trim().to_string();
                        let rest = lines.collect::<Vec<_>>().join("\n").trim().to_string();
                        app.commit_subject_input
                            .update(cx, |s, cx| s.set_value(first, window, cx));
                        app.commit_body_input
                            .update(cx, |s, cx| s.set_value(rest, window, cx));
                        window.push_notification(
                            (NotificationType::Info, "已将 AI 提交草稿填入输入框，请核对后提交"),
                            cx,
                        );
                    }
                    Err(e) => {
                        window.push_notification((NotificationType::Warning, e.to_string()), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn reload_commit_history(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.history_loading = true;
        cx.notify();

        let scope = self.history_ref_filter.clone().or_else(|| {
            if self.history_all_branches {
                Some("all".to_string())
            } else {
                Some("HEAD".to_string())
            }
        });
        let limit = self.history_limit;
        let kw = self.history_keyword_input.read(cx).value().to_string();
        let au = self.history_author_input.read(cx).value().to_string();
        let fp = self.history_path_input.read(cx).value().to_string();
        let rt = Arc::clone(&self.runtime);

        self._history_query_task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn({
                    let t = target.clone();
                    async move {
                        rt.block_on(async {
                            rt.load_history(
                                &t,
                                limit,
                                0,
                                scope.as_deref(),
                                Some(&kw),
                                Some(&au),
                                Some(&fp),
                            )
                            .await
                        })
                    }
                })
                .await;

            let _ = this.update_in(cx, |app, window, cx| {
                app.history_loading = false;
                match res {
                    Ok(rows) => {
                        app.history_has_more = rows.len() >= limit;
                        let preserved_hash = app
                            .selected_commit_hash
                            .as_ref()
                            .filter(|cur| rows.iter().any(|r| &r.commit.hash == *cur))
                            .cloned();
                        let target_hash = preserved_hash
                            .or_else(|| rows.first().map(|r| r.commit.hash.clone()));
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
                        window.push_notification((NotificationType::Error, err.to_string()), cx);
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
        self.history_path_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.reload_commit_history(target, window, cx);
    }

    /// 用户点击历史提交行（或概览页最近提交）：立即打开右侧 `DetailInspector` 提交详情面板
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

    fn load_history_commit_internal(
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

    pub fn load_branches_and_stashes_async(
        &mut self,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.load_branches_and_stashes(&target).await })
                })
                .await;
            let _ = this.update_in(cx, |app, _win, cx| {
                if let Ok((branches, stashes)) = res {
                    app.branches = branches;
                    app.stashes = stashes;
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
        self.selected_stash_ref = Some(stash_ref.clone());
        cx.notify();
        let rt = Arc::clone(&self.runtime);
        self._stash_diff_task = Some(cx.spawn_in(window, async move |this, cx| {
            let expected_ref = stash_ref.clone();
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let wt_path = rt
                            .snapshot()
                            .workspace
                            .find_worktree(&target.worktree_id)
                            .map(|w| PathBuf::from(&w.path));
                        if let Some(p) = wt_path {
                            rt.git().read_stash_patch(&p, &stash_ref).await
                        } else {
                            Ok(String::new())
                        }
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, _win, cx| {
                if app.selected_stash_ref.as_deref() != Some(expected_ref.as_str()) {
                    return;
                }
                if let Ok(patch) = res {
                    let files = DiffFile::parse(&patch).unwrap_or_default();
                    app.stash_diff_state
                        .update(cx, |d, cx| d.set_files(files, cx));
                }
                cx.notify();
            });
        }));
    }

    pub fn confirm_stash_mutation(
        &mut self,
        target: RepositoryTarget,
        stash_ref: String,
        action: StashAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entity = cx.entity().clone();
        let (title, desc, ok_text, is_danger) = match action {
            StashAction::Pop => (
                "弹出并删除 Stash (Pop)",
                format!("确定要将 `{stash_ref}` 应用到工作区并从 Stash 栈移除吗？若存在冲突，条目将保留在栈中。"),
                "确认 Pop",
                false,
            ),
            StashAction::Drop => (
                "永久丢弃 Stash (Drop)",
                format!("确定要永久删除 `{stash_ref}` 吗？此操作无法撤销。"),
                "确认丢弃",
                true,
            ),
            StashAction::Apply => {
                self.apply_or_pop_stash(target, stash_ref, action, window, cx);
                return;
            }
        };

        window.open_alert_dialog(cx, move |alert, _, cx| {
            let ent = entity.clone();
            let t = target.clone();
            let sref = stash_ref.clone();
            let icon_color = if is_danger {
                cx.theme().danger
            } else {
                cx.theme().primary
            };
            alert
                .icon(
                    Icon::new(if is_danger {
                        IconName::TriangleAlert
                    } else {
                        IconName::Info
                    })
                    .text_color(icon_color),
                )
                .title(title)
                .description(desc.clone())
                .entrance(DialogEntrance::FadeSlide)
                .confirm()
                .ok_text(ok_text)
                .ok_variant(if is_danger {
                    ButtonVariant::Danger
                } else {
                    ButtonVariant::Primary
                })
                .cancel_text("取消")
                .on_ok(move |_, window, cx| {
                    ent.update(cx, |app, cx| {
                        app.apply_or_pop_stash(t.clone(), sref.clone(), action, window, cx);
                    });
                    true
                })
        });
    }

    pub fn apply_or_pop_stash(
        &mut self,
        target: RepositoryTarget,
        stash_ref: String,
        action: StashAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn({
                    let t = target.clone();
                    async move { rt.block_on(async { rt.stash_mutate(&t, &stash_ref, action).await }) }
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.sync_from_runtime(cx);
                app.load_branches_and_stashes_async(target, window, cx);
                if let Err(e) = res {
                    window.push_notification((NotificationType::Error, e.to_string()), cx);
                }
            });
        })
        .detach();
    }

    pub fn request_command_with_preflight(
        &mut self,
        command: GitNestCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let preflight = self.runtime.preflight_command(command);
        if !preflight.confirmation_required
            && preflight.warnings.is_empty()
            && preflight.blocked_reason.is_none()
        {
            self.execute_preflight_token(preflight.preflight_id, window, cx);
            return;
        }
        self.open_preflight_confirmation_dialog(preflight, window, cx);
    }

    fn open_preflight_confirmation_dialog(
        &mut self,
        pf: CommandPreflight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entity = cx.entity().clone();
        let title = format!("操作预检确认 · {}", pf.command.kind_label());
        let destructive = pf.command.is_destructive();

        window.open_dialog(cx, move |dialog, _, cx| {
            let ent_exec = entity.clone();
            let pf_id = pf.preflight_id.clone();
            let blocked = pf.blocked_reason.is_some();

            dialog
                .title(title.clone())
                .w(px(520.))
                .centered()
                .entrance(DialogEntrance::FadeSlide)
                .overlay_closable(!destructive)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2p5()
                        .text_xs()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    Tag::secondary()
                                        .small()
                                        .child(format!("作用范围: {}", pf.target_summary)),
                                )
                                .child(
                                    div()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("预检快照有效期 60 秒"),
                                ),
                        )
                        .when_some(pf.blocked_reason.clone(), |el, reason| {
                            el.child(
                                div()
                                    .p_2p5()
                                    .rounded_sm()
                                    .bg(cx.theme().danger)
                                    .text_color(cx.theme().danger_foreground)
                                    .child(format!("阻断原因: {reason}")),
                            )
                        })
                        .children(pf.warnings.iter().map(|w| {
                            let tag = match w.severity {
                                WarningSeverity::Danger => Tag::danger().small().child("高风险"),
                                WarningSeverity::Warning => Tag::warning().small().child("注意"),
                                WarningSeverity::Info => Tag::info().small().child("提示"),
                            };
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .p_2()
                                .rounded_sm()
                                .border_1()
                                .border_color(cx.theme().border)
                                .child(tag)
                                .child(div().flex_1().child(w.message.clone()))
                        }))
                        .child(
                            div()
                                .id("pf-impacts-scroll")
                                .max_h(px(180.))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .overflow_y_scrollbar()
                                .children(pf.impacts.iter().take(20).map(|imp| {
                                    div()
                                        .flex()
                                        .flex_col()
                                        .p_2()
                                        .rounded_sm()
                                        .bg(cx.theme().sidebar)
                                        .child(
                                            div()
                                                .font_semibold()
                                                .text_color(cx.theme().foreground)
                                                .child(format!(
                                                    "{} — {}",
                                                    imp.target_label, imp.summary
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(imp.detail.clone()),
                                        )
                                })),
                        ),
                )
                .footer({
                    let e = ent_exec.clone();
                    let id = pf_id.clone();
                    let confirm_base = style_rect_button(
                        Button::new("pf-confirm-btn"),
                        CONTROL_H_REGULAR,
                        false,
                        1200.0,
                    )
                    .label("确认执行")
                    .disabled(blocked)
                    .tooltip(if let Some(reason) = &pf.blocked_reason {
                        format!("已被阻断：{reason}")
                    } else if destructive {
                        "此操作具有破坏性，确认后将立即执行".to_string()
                    } else {
                        "确认并执行此 Git 操作".to_string()
                    });
                    let confirm_btn = if destructive {
                        confirm_base.danger()
                    } else {
                        confirm_base.primary()
                    };
                    DialogFooter::new()
                        .child(
                            flat_bordered_button(
                                "pf-cancel-btn",
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                                cx,
                            )
                            .label("取消")
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                            }),
                        )
                        .child(confirm_btn.on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            e.update(cx, |app, cx| {
                                app.execute_preflight_token(id.clone(), window, cx);
                            });
                        }))
                })
        });
    }

    fn execute_preflight_token(
        &mut self,
        preflight_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.execute_preflighted(&preflight_id).await })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.sync_from_runtime(cx);
                if let Some(t) = app.current_target() {
                    app.load_branches_and_stashes_async(t, window, cx);
                }
                match res {
                    Ok(msg) => window.push_notification((NotificationType::Success, msg), cx),
                    Err(err) => {
                        window.push_notification((NotificationType::Error, err.to_string()), cx)
                    }
                }
            });
        })
        .detach();
    }

    pub fn pick_and_add_directory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let picked = cx
                .background_spawn(async move {
                    rfd::FileDialog::new()
                        .set_title("选择 Git 仓库或包含多个项目的父文件夹")
                        .pick_folder()
                })
                .await;
            if let Some(folder) = picked {
                let res = cx
                    .background_spawn(async move {
                        rt.block_on(async { rt.add_directory_to_workspace(folder).await })
                    })
                    .await;
                let _ = this.update_in(cx, |app, window, cx| {
                    app.sync_from_runtime(cx);
                    match res {
                        Ok(added) => window.push_notification(
                            (
                                NotificationType::Success,
                                format!("目录扫描完成，新增识别 {added} 个工作目录"),
                            ),
                            cx,
                        ),
                        Err(e) => {
                            window.push_notification((NotificationType::Error, e.to_string()), cx)
                        }
                    }
                });
            }
        })
        .detach();
    }

    pub fn add_dropped_directories(
        &mut self,
        dirs: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if dirs.is_empty() {
            return;
        }
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let mut total = 0usize;
                        for d in dirs {
                            total += rt.add_directory_to_workspace(d).await?;
                        }
                        Ok::<_, gitnest_core::GitNestError>(total)
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.sync_from_runtime(cx);
                if let Ok(n) = res {
                    window.push_notification(
                        (
                            NotificationType::Success,
                            format!("已通过拖拽导入目录（新增 {n} 个工作目录）"),
                        ),
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    pub fn rescan_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.rescan_current_workspace().await })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.sync_from_runtime(cx);
                if let Err(e) = res {
                    window.push_notification((NotificationType::Error, e.to_string()), cx);
                } else {
                    window.push_notification((NotificationType::Info, "已完成目录重新扫描"), cx);
                }
            });
        })
        .detach();
    }

    pub fn switch_workspace(
        &mut self,
        workspace_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    rt.block_on(async { rt.switch_workspace(&workspace_id).await })
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.surface = ActiveMainSurface::WorkspaceMatrix;
                app.matrix_selected_keys.clear();
                app.sync_from_runtime(cx);
                app.sync_inspector_ws_name(window, cx);
                if let Err(e) = res {
                    window.push_notification((NotificationType::Error, e.to_string()), cx);
                }
            });
        })
        .detach();
    }

    pub fn open_create_workspace_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dialog_primary_input.update(cx, |s, cx| {
            s.set_value("", window, cx);
        });
        let input = self.dialog_primary_input.clone();
        let entity = cx.entity().clone();

        window.open_dialog(cx, move |dialog, _, cx| {
            let inp = input.clone();
            let ent = entity.clone();
            configure_container_dialog(dialog, 420.0)
                .title("新建 Workspace")
                .centered()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .text_xs()
                        .child("输入新 Workspace 名称（创建后可拖入或添加多个项目目录）：")
                        .child(Input::new(&inp).h(px(CONTROL_H_REGULAR))),
                )
                .footer({
                    let e = ent.clone();
                    let i = inp.clone();
                    DialogFooter::new()
                        .child(
                            flat_bordered_button(
                                "ws-new-cancel",
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                                cx,
                            )
                            .label("取消")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            style_rect_button(
                                Button::new("ws-new-ok").primary(),
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                            )
                            .label("创建")
                            .on_click(
                            move |_, window, cx| {
                                let name = i.read(cx).value().trim().to_string();
                                if name.is_empty() {
                                    return;
                                }
                                window.close_dialog(cx);
                                e.update(cx, |app, cx| {
                                    let rt = Arc::clone(&app.runtime);
                                    cx.spawn_in(window, async move |this, cx| {
                                        let _ = cx
                                            .background_spawn(async move {
                                                rt.block_on(async {
                                                    rt.create_workspace(name, None).await
                                                })
                                            })
                                            .await;
                                        let _ = this.update_in(cx, |app, window, cx| {
                                            app.surface = ActiveMainSurface::WorkspaceMatrix;
                                            app.sync_from_runtime(cx);
                                            app.sync_inspector_ws_name(window, cx);
                                        });
                                    })
                                    .detach();
                                });
                            },
                        ))
                })
        });
    }

    pub fn open_rename_workspace_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current_id = self.runtime_snap.workspace.id.clone();
        let current_name = self.runtime_snap.workspace.name.clone();
        self.dialog_primary_input
            .update(cx, |s, cx| s.set_value(current_name, window, cx));
        let input = self.dialog_primary_input.clone();
        let entity = cx.entity().clone();
        let initial_focus = std::cell::Cell::new(true);

        window.open_dialog(cx, move |dialog, window, cx| {
            if initial_focus.replace(false) {
                input.update(cx, |s, cx| s.focus(window, cx));
            }
            let inp = input.clone();
            let ent = entity.clone();
            let ws_id = current_id.clone();
            configure_container_dialog(dialog, 420.0)
                .title("重命名当前 Workspace")
                .centered()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .text_xs()
                        .child("输入新的 Workspace 显示名称：")
                        .child(Input::new(&inp).h(px(CONTROL_H_REGULAR))),
                )
                .footer({
                    let e = ent;
                    let i = inp;
                    DialogFooter::new()
                        .child(
                            flat_bordered_button(
                                "ws-ren-cancel",
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                                cx,
                            )
                            .label("取消")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            style_rect_button(
                                Button::new("ws-ren-ok").primary(),
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                            )
                            .label("保存")
                            .on_click(
                            move |_, window, cx| {
                                let name = i.read(cx).value().trim().to_string();
                                if name.is_empty() {
                                    return;
                                }
                                window.close_dialog(cx);
                                e.update(cx, |app, cx| {
                                    match app.runtime.rename_workspace(&ws_id, &name) {
                                        Ok(()) => {
                                            app.sync_from_runtime(cx);
                                            app.sync_inspector_ws_name(window, cx);
                                            window.push_notification(
                                                (NotificationType::Success, "已更新 Workspace 名称"),
                                                cx,
                                            );
                                        }
                                        Err(err) => {
                                            window.push_notification(
                                                (NotificationType::Error, err.to_string()),
                                                cx,
                                            );
                                        }
                                    }
                                });
                            },
                        ))
                })
        });
    }

    pub fn confirm_remove_repository(
        &mut self,
        repository_id: String,
        repo_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entity = cx.entity().clone();
        let desc = format!(
            "确定要将仓库 `{repo_name}` 从当前 Workspace 登记中移除吗？磁盘上的本地 Git 仓库不会被删除。"
        );
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let ent = entity.clone();
            let rid = repository_id.clone();
            let danger_color = cx.theme().danger;
            alert
                .icon(Icon::new(IconName::TriangleAlert).text_color(danger_color))
                .title("移出 Workspace")
                .description(desc.clone())
                .entrance(DialogEntrance::FadeSlide)
                .confirm()
                .ok_text("确认移出")
                .ok_variant(ButtonVariant::Danger)
                .cancel_text("取消")
                .on_ok(move |_, window, cx| {
                    ent.update(cx, |app, cx| {
                        match app.runtime.remove_repository_from_workspace(&rid) {
                            Ok(()) => {
                                app.matrix_selected_keys.retain(|k| !k.starts_with(&format!("{rid}:")));
                                if app
                                    .current_target()
                                    .is_none_or(|t| t.repository_id == rid)
                                    && app.surface == ActiveMainSurface::RepositoryWorkbench
                                {
                                    app.surface = ActiveMainSurface::WorkspaceMatrix;
                                }
                                app.sync_from_runtime(cx);
                                window.push_notification(
                                    (NotificationType::Success, "已从当前 Workspace 移出仓库"),
                                    cx,
                                );
                            }
                            Err(err) => {
                                window.push_notification(
                                    (NotificationType::Error, err.to_string()),
                                    cx,
                                );
                            }
                        }
                    });
                    true
                })
        });
    }

    pub fn confirm_delete_active_workspace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ws_id = self.runtime_snap.workspace.id.clone();
        let ws_name = self.runtime_snap.workspace.name.clone();
        let entity = cx.entity().clone();
        let desc = format!(
            "确定要从 GitNest 移除 Workspace `{ws_name}` 的登记吗？磁盘上的本地 Git 代码仓库不会被删除。"
        );
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let ent = entity.clone();
            let id = ws_id.clone();
            let danger_color = cx.theme().danger;
            alert
                .icon(Icon::new(IconName::TriangleAlert).text_color(danger_color))
                .title("删除 Workspace 登记")
                .description(desc.clone())
                .entrance(DialogEntrance::FadeSlide)
                .confirm()
                .ok_text("确认移除")
                .ok_variant(ButtonVariant::Danger)
                .cancel_text("取消")
                .on_ok(move |_, window, cx| {
                    ent.update(cx, |app, cx| {
                        let rt = Arc::clone(&app.runtime);
                        let id_run = id.clone();
                        cx.spawn_in(window, async move |this, cx| {
                            let res = cx
                                .background_spawn(async move {
                                    rt.block_on(async { rt.delete_workspace(&id_run).await })
                                })
                                .await;
                            let _ = this.update_in(cx, |app, window, cx| {
                                app.surface = ActiveMainSurface::WorkspaceMatrix;
                                app.matrix_selected_keys.clear();
                                app.sync_from_runtime(cx);
                                app.sync_inspector_ws_name(window, cx);
                                match res {
                                    Ok(()) => window.push_notification(
                                        (NotificationType::Success, "已移除 Workspace 并切换至相邻工作区"),
                                        cx,
                                    ),
                                    Err(err) => window.push_notification(
                                        (NotificationType::Error, err.to_string()),
                                        cx,
                                    ),
                                }
                            });
                        })
                        .detach();
                    });
                    true
                })
        });
    }

    pub fn open_clone_or_init_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dialog_primary_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.dialog_secondary_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        let url_in = self.dialog_primary_input.clone();
        let path_in = self.dialog_secondary_input.clone();
        let entity = cx.entity().clone();

        window.open_dialog(cx, move |dialog, _, cx| {
            let u = url_in.clone();
            let p = path_in.clone();
            let ent = entity.clone();
            configure_container_dialog(dialog, 480.0)
                .title("克隆远程仓库或初始化本地仓库")
                .centered()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2p5()
                        .text_xs()
                        .child("远程 Git 地址（若留空则直接初始化新本地仓库 git init）：")
                        .child(Input::new(&u).h(px(CONTROL_H_REGULAR)))
                        .child("本地目标文件夹绝对路径（须为空目录或尚未创建的目录）：")
                        .child(Input::new(&p).h(px(CONTROL_H_REGULAR))),
                )
                .footer({
                    let e = ent.clone();
                    let u_f = u.clone();
                    let p_f = p.clone();
                    DialogFooter::new()
                        .child(
                            flat_bordered_button(
                                "clone-cancel",
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                                cx,
                            )
                            .label("取消")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            style_rect_button(
                                Button::new("clone-submit").primary(),
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                            )
                            .label("执行并加入 Workspace")
                                .on_click(move |_, window, cx| {
                                    let url = u_f.read(cx).value().trim().to_string();
                                    let dest = p_f.read(cx).value().trim().to_string();
                                    if dest.is_empty() {
                                        return;
                                    }
                                    window.close_dialog(cx);
                                    e.update(cx, |app, cx| {
                                        let rt = Arc::clone(&app.runtime);
                                        cx.spawn_in(window, async move |this, cx| {
                                            let res = cx
                                                .background_spawn(async move {
                                                    rt.block_on(async {
                                                        let pb = PathBuf::from(dest);
                                                        if url.is_empty() {
                                                            rt.init_and_add_to_workspace(pb).await
                                                        } else {
                                                            rt.clone_and_add_to_workspace(&url, pb)
                                                                .await
                                                        }
                                                    })
                                                })
                                                .await;
                                            let _ = this.update_in(cx, |app, window, cx| {
                                                app.sync_from_runtime(cx);
                                                if let Err(err) = res {
                                                    window.push_notification(
                                                        (NotificationType::Error, err.to_string()),
                                                        cx,
                                                    );
                                                }
                                            });
                                        })
                                        .detach();
                                    });
                                }),
                        )
                })
        });
    }

    pub fn open_create_branch_dialog(
        &mut self,
        target: RepositoryTarget,
        start_point: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dialog_primary_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        let input = self.dialog_primary_input.clone();
        let entity = cx.entity().clone();

        window.open_dialog(cx, move |dialog, _, cx| {
            let inp = input.clone();
            let ent = entity.clone();
            let t = target.clone();
            let sp = start_point.clone();
            configure_container_dialog(dialog, 420.0)
                .title("新建并检出分支")
                .centered()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .text_xs()
                        .child(format!("起点: {}", sp.as_deref().unwrap_or("当前 HEAD")))
                        .child(Input::new(&inp).h(px(CONTROL_H_REGULAR))),
                )
                .footer({
                    let e = ent.clone();
                    let i = inp.clone();
                    let t_c = t.clone();
                    let sp_c = sp.clone();
                    DialogFooter::new()
                        .child(
                            flat_bordered_button(
                                "br-new-cancel",
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                                cx,
                            )
                            .label("取消")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            style_rect_button(
                                Button::new("br-new-ok").primary(),
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                            )
                            .label("创建并切换")
                                .on_click(move |_, window, cx| {
                                    let name = i.read(cx).value().trim().to_string();
                                    if name.is_empty() {
                                        return;
                                    }
                                    window.close_dialog(cx);
                                    e.update(cx, |app, cx| {
                                        app.request_command_with_preflight(
                                            GitNestCommand::CreateBranch {
                                                target: t_c.clone(),
                                                branch: name,
                                                start_point: sp_c.clone(),
                                                checkout: true,
                                            },
                                            window,
                                            cx,
                                        );
                                    });
                                }),
                        )
                })
        });
    }

    pub fn open_create_worktree_dialog(
        &mut self,
        repository_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let suggested_path = self
            .runtime_snap
            .workspace
            .worktrees
            .iter()
            .find(|w| w.repository_id == repository_id && w.is_primary)
            .and_then(|wt| {
                let p = Path::new(&wt.path);
                let parent = p.parent()?;
                let name = p.file_name()?.to_string_lossy();
                Some(parent.join(format!("{name}-wt-new")).to_string_lossy().into_owned())
            })
            .unwrap_or_default();
        self.dialog_primary_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.dialog_secondary_input
            .update(cx, |s, cx| s.set_value(suggested_path, window, cx));
        let branch_in = self.dialog_primary_input.clone();
        let path_in = self.dialog_secondary_input.clone();
        let entity = cx.entity().clone();

        window.open_dialog(cx, move |dialog, _, cx| {
            let b_in = branch_in.clone();
            let p_in = path_in.clone();
            let ent = entity.clone();
            let repo = repository_id.clone();
            configure_container_dialog(dialog, 480.0)
                .title("新建关联工作树 (Linked Worktree)")
                .centered()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .text_xs()
                        .child("新分支名称（将基于当前 HEAD 自动新建 -b）：")
                        .child(Input::new(&b_in).h(px(CONTROL_H_REGULAR)))
                        .child("新 Worktree 磁盘目录绝对路径：")
                        .child(Input::new(&p_in).h(px(CONTROL_H_REGULAR))),
                )
                .footer({
                    let e = ent.clone();
                    let bi = b_in.clone();
                    let pi = p_in.clone();
                    let r_id = repo.clone();
                    DialogFooter::new()
                        .child(
                            flat_bordered_button(
                                "wt-new-cancel",
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                                cx,
                            )
                            .label("取消")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            style_rect_button(
                                Button::new("wt-new-ok").primary(),
                                CONTROL_H_REGULAR,
                                false,
                                1200.0,
                            )
                            .label("预检并创建")
                                .on_click(move |_, window, cx| {
                                    let br = bi.read(cx).value().trim().to_string();
                                    let np = pi.read(cx).value().trim().to_string();
                                    if br.is_empty() || np.is_empty() {
                                        return;
                                    }
                                    window.close_dialog(cx);
                                    e.update(cx, |app, cx| {
                                        app.request_command_with_preflight(
                                            GitNestCommand::CreateWorktree {
                                                repository_id: r_id.clone(),
                                                new_path: np,
                                                branch: br,
                                                create_new_branch: true,
                                                start_point: None,
                                            },
                                            window,
                                            cx,
                                        );
                                    });
                                }),
                        )
                })
        });
    }

    pub fn open_quick_jump_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.quick_jump_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        let items = build_global_search_items(self);
        let entity = cx.entity().clone();
        let input = self.quick_jump_input.clone();
        let panel = cx.new(|cx| GlobalSearchPanel::new(entity, input.clone(), items, cx));
        let initial_focus = std::cell::Cell::new(true);

        window.open_dialog(cx, move |dialog, window, cx| {
            if initial_focus.replace(false) {
                input.update(cx, |s, cx| s.focus(window, cx));
            }
            configure_info_dialog(dialog, 600.0, true)
                .title("全局搜索与命令面板 (Ctrl+K)")
                .centered()
                .child(panel.clone())
        });
    }

    pub fn preferred_editor_kind(&self) -> ExternalToolKind {
        self.discovered_tools
            .iter()
            .find(|t| t.kind.is_editor())
            .map(|t| t.kind)
            .unwrap_or(ExternalToolKind::Explorer)
    }

    pub fn launch_external_tool(
        &self,
        kind: ExternalToolKind,
        worktree_path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(err) = ExternalToolLauncher::open_directory(kind, Path::new(worktree_path)) {
            window.push_notification((NotificationType::Warning, err.to_string()), cx);
        }
    }

    pub fn launch_preferred_terminal(
        &self,
        worktree_path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dir = Path::new(worktree_path);
        if let Some(pref) = self.runtime_snap.settings.general.default_terminal_kind {
            let mapped = match pref {
                ExternalTerminalKind::WindowsTerminal => ExternalToolKind::WindowsTerminal,
                ExternalTerminalKind::PowerShell | ExternalTerminalKind::Cmd => {
                    ExternalToolKind::PowerShell
                }
                ExternalTerminalKind::GitBash => ExternalToolKind::GitBash,
            };
            if ExternalToolLauncher::open_directory(mapped, dir).is_ok() {
                return;
            }
        }
        for candidate in [
            ExternalToolKind::WindowsTerminal,
            ExternalToolKind::PowerShell,
            ExternalToolKind::GitBash,
        ] {
            if ExternalToolLauncher::open_directory(candidate, dir).is_ok() {
                return;
            }
        }
        window.push_notification((NotificationType::Warning, "未找到可用的本地终端程序"), cx);
    }
}

impl Render for GitNestApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_debug_snapshot(window, cx);
        let full_page = self.surface.is_full_page();
        let show_sidebar = !full_page && !self.sidebar_collapsed;
        let show_inspector = !full_page && self.inspector_open;

        div()
            .id("gitnest-root-shell")
            .font_family("Segoe UI")
            .flex()
            .flex_col()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let ctrl = ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform;
                let shift = ev.keystroke.modifiers.shift;
                let key = ev.keystroke.key.as_str();
                if ctrl && key.eq_ignore_ascii_case("k") {
                    this.open_quick_jump_dialog(window, cx);
                } else if ctrl && key.eq_ignore_ascii_case("b") {
                    this.toggle_sidebar_collapsed(cx);
                } else if ctrl
                    && key.eq_ignore_ascii_case("f")
                    && this.surface == ActiveMainSurface::RepositoryWorkbench
                {
                    this.open_diff_search(window, cx);
                } else if key.eq_ignore_ascii_case("f3") && this.diff_search_open {
                    this.move_diff_search_hit(if shift { -1 } else { 1 }, cx);
                } else if key.eq_ignore_ascii_case("escape") {
                    if this.diff_search_open {
                        this.close_diff_search(window, cx);
                    } else if this.surface == ActiveMainSurface::RepositoryWorkbench
                        && this.repo_tab == RepoWorkbenchTab::History
                    {
                        if this.commit_drawer_file.is_some() {
                            this.commit_drawer_file = None;
                            cx.notify();
                        } else if this.history_detail_open && this.inspector_open {
                            this.history_detail_open = false;
                            this.inspector_open = false;
                            cx.notify();
                        } else if this.history_filter_open {
                            this.history_filter_open = false;
                            cx.notify();
                        }
                    }
                } else if key.eq_ignore_ascii_case("f5") {
                    this.trigger_manual_refresh(window, cx);
                }
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                let dirs: Vec<PathBuf> = paths
                    .paths()
                    .iter()
                    .filter(|p| p.is_dir())
                    .cloned()
                    .collect();
                this.add_dropped_directories(dirs, window, cx);
            }))
            .child(self.render_title_bar(window, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .w_full()
                    .overflow_hidden()
                    .child(self.render_activity_rail(window, cx))
                    .when(show_sidebar, |el| {
                        el.child(self.render_workspace_sidebar(window, cx))
                    })
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .size_full()
                            .overflow_hidden()
                            .when(!full_page, |el| {
                                el.child(self.render_context_header_and_tabs(window, cx))
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_1()
                                    .w_full()
                                    .overflow_hidden()
                                    .child(
                                        div().flex_1().size_full().overflow_hidden().child(
                                            match self.surface {
                                                ActiveMainSurface::WorkspaceMatrix => self
                                                    .render_workspace_matrix_view(window, cx)
                                                    .into_any_element(),
                                                ActiveMainSurface::RepositoryWorkbench => self
                                                    .render_repository_workbench(window, cx)
                                                    .into_any_element(),
                                                ActiveMainSurface::Operations => self
                                                    .render_operations_page(window, cx)
                                                    .into_any_element(),
                                                ActiveMainSurface::Settings => self
                                                    .render_settings_view(window, cx)
                                                    .into_any_element(),
                                            },
                                        ),
                                    )
                                    .when(show_inspector, |el| {
                                        el.child(self.render_detail_inspector(window, cx))
                                    }),
                            ),
                    ),
            )
            .child(self.render_status_bar(window, cx))
    }
}

/// 在不裁剪任何 Hunk 的前提下提取 Unified Patch 中全部匹配项的 1-based 源码行坐标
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

fn change_entry_section(change: &gitnest_core::ChangedPath) -> StagingSection {
    if change.is_conflicted() {
        StagingSection::Conflicted
    } else if change.is_staged() {
        StagingSection::Staged
    } else if change.is_unstaged() {
        StagingSection::Unstaged
    } else {
        StagingSection::Untracked
    }
}
