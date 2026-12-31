use crate::about_dialog::{UpdateManifest, build_initial_update_state};
use crate::branches_view::BranchesUiState;
use crate::debug_bridge::DebugBridgeHandle;
use crate::diff_blame::AppDiffBlameControllers;
use crate::global_search::{GLOBAL_SEARCH_PLACEHOLDER, GlobalSearchUiState};
use crate::operations_view::OperationsUiState;
use crate::settings_view::SettingsUiState;
use crate::sidebar::SidebarUiState;
use crate::theme::{
    GitNestPalette, apply_app_theme_with_colors, is_light_color_hex, resolve_effective_is_light,
};
use crate::ui_primitives::render_page_loading_skeleton;
use crate::workspace_view::WorkspaceViewUiState;
use crate::worktrees_view::WorktreeUiState;
use crate::{SystemShellBridge, SystemShellEvent};
use gitnest_core::{
    AppCloseBehavior, AppSettings, ApplicationUpdateState, BranchInfo, CommitDetail,
    CommitFileStat, CommitGraphRow, DiffDisplayPreference, DiffMediaPreview, ExternalTerminalKind,
    ExternalToolKind, LastContentView, RepositoryTabPreference, RepositoryTarget, StagingSection,
    StashEntry, ThemePolarity, WindowBounds as PersistedWindowBounds, WindowState,
    WorkspaceFacetFilter, WorkspaceTabPreference,
};
use gitnest_runtime::{
    DiscoveredExternalTool, ExternalToolLauncher, GitEnvironmentDetails, RuntimeSnapshot,
    WorkspaceRuntime,
};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    ActiveTheme as _, WindowExt as _,
    diff::{DiffEvent, DiffFile, DiffMode, DiffSide, DiffState},
    input::{InputEvent, InputState, TextareaState},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

pub const APP_UI_VERSION: &str = "0.0.3";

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

/// 1:1 对应旧版 `navigation.ts::repositoryTabForTargetSwitch`
pub fn repository_tab_for_target_switch(current: Option<RepoWorkbenchTab>) -> RepoWorkbenchTab {
    current.unwrap_or(RepoWorkbenchTab::Overview)
}

/// 1:1 对应旧版 `navigation.ts::shouldOpenGlobalSearch`
pub fn should_open_global_search(
    key: &str,
    ctrl_or_meta: bool,
    alt_key: bool,
    modal_open: bool,
    default_prevented: bool,
    is_composing: bool,
) -> bool {
    !modal_open
        && !default_prevented
        && !is_composing
        && !alt_key
        && ctrl_or_meta
        && key.eq_ignore_ascii_case("k")
}

/// 1:1 对应旧版 `settingsRuntime.ts::resolveStartupNavigation`
pub fn resolve_startup_navigation(
    settings: &AppSettings,
    has_selected_target: bool,
) -> (ActiveMainSurface, WorkspaceTabPreference, RepoWorkbenchTab) {
    if !settings.general.restore_last_view {
        return (
            ActiveMainSurface::WorkspaceMatrix,
            WorkspaceTabPreference::Overview,
            RepoWorkbenchTab::Overview,
        );
    }
    let repo_tab = RepoWorkbenchTab::from_preference(settings.navigation.repository_tab);
    if settings.navigation.last_content_view == LastContentView::Repository && !has_selected_target
    {
        return (
            ActiveMainSurface::WorkspaceMatrix,
            WorkspaceTabPreference::Overview,
            repo_tab,
        );
    }
    let surface = if settings.navigation.last_content_view == LastContentView::Repository
        && has_selected_target
    {
        ActiveMainSurface::RepositoryWorkbench
    } else {
        ActiveMainSurface::WorkspaceMatrix
    };
    (surface, settings.navigation.workspace_tab, repo_tab)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedChangeEntry {
    pub path: String,
    pub section: StagingSection,
}

pub struct GitNestApp {
    pub root_focus: FocusHandle,
    pub runtime: Arc<WorkspaceRuntime>,
    pub runtime_snap: RuntimeSnapshot,
    pub runtime_ready: bool,
    pub workspace_restored: bool,
    pub workspace_busy_op: Option<&'static str>,
    pub header_refreshing: bool,
    pub command_active_kind: Option<&'static str>,
    pub preferred_open_in_tool: Option<ExternalToolKind>,
    pub active_external_tool: Option<ExternalToolKind>,
    pub overview_dir_opening: bool,
    pub inspector_commit_notice: Option<(String, String)>,
    pub git_env_details: GitEnvironmentDetails,
    pub branches_loading: bool,
    pub branches_has_loaded: bool,
    pub branches_error: Option<String>,
    pub global_search_open: bool,
    pub terminal_detecting: bool,
    pub terminal_launching: bool,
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
    pub wt_ui: WorktreeUiState,
    pub br_ui: BranchesUiState,
    pub sb_ui: SidebarUiState,
    pub ws_ui: WorkspaceViewUiState,
    pub settings_ui: SettingsUiState,
    pub ops_ui: OperationsUiState,
    pub gs_ui: GlobalSearchUiState,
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
    pub ai_cancel_tx: Option<tokio::sync::watch::Sender<bool>>,

    pub selected_change: Option<SelectedChangeEntry>,
    pub selected_media_preview: Option<DiffMediaPreview>,
    pub diff_loading: bool,
    pub diff_change_removed: bool,
    pub diff_load_error: Option<String>,
    pub diff_path_copied: bool,
    pub diff_search_queries: HashMap<String, String>,
    pub diff_state: Entity<DiffState>,
    pub standalone_diff_state: Entity<DiffState>,
    pub last_diff_patch: Option<(bool, String, String)>,
    pub conflict_diff_meta: Option<(String, usize, gitnest_core::ConflictDiffBasis)>,
    pub diff_truncated_meta: Option<(usize, usize)>,
    pub commit_drawer_truncated_meta: Option<(usize, usize)>,
    pub full_diff_unlocked_keys: HashSet<String>,
    pub changes_list_scroll_handle: UniformListScrollHandle,
    pub inspector_files_scroll_handle: UniformListScrollHandle,
    pub workspace_matrix_scroll_handle: UniformListScrollHandle,
    pub diff_search_open: bool,
    pub diff_search_focused: bool,
    pub diff_search_hits: Vec<(String, DiffSide, u32)>,
    pub diff_search_active_ix: usize,
    pub diff_collapsed_sections: HashSet<StagingSection>,
    pub file_content_matches: HashMap<String, String>,
    pub last_synced_changes_revision: Option<(String, Option<String>)>,
    pub last_synced_content_signature: Option<(String, String, Option<String>, u32, u32, String)>,

    pub history_all_branches: bool,
    pub history_ref_filter: Option<String>,
    pub history_selected_refs: Vec<String>,
    pub history_ref_picker_open: bool,
    pub history_ref_remote_tab: bool,
    pub history_show_merged_remote: bool,
    pub history_ref_search_input: Entity<InputState>,
    pub history_limit: usize,
    pub history_has_more: bool,
    pub history_detail_open: bool,
    pub history_filter_open: bool,
    pub history_keyword_input: Entity<InputState>,
    pub history_author_input: Entity<InputState>,
    pub history_since_input: Entity<InputState>,
    pub history_until_input: Entity<InputState>,
    pub history_path_input: Entity<InputState>,
    pub history_loading: bool,
    pub history_loading_more: bool,
    pub history_loaded_targets: HashSet<String>,
    pub history_error: Option<String>,
    pub history_load_more_error: Option<String>,
    pub history_scroll_handle: UniformListScrollHandle,
    pub history_rows: Vec<CommitGraphRow>,
    pub selected_commit_hash: Option<String>,
    pub selected_commit_detail: Option<CommitDetail>,
    pub history_diff_state: Entity<DiffState>,
    pub commit_drawer_file: Option<(String, String)>,
    pub commit_drawer_last_patch: Option<(String, String)>,
    pub commit_drawer_loading: bool,
    pub commit_drawer_error: Option<String>,
    pub commit_drawer_media: Option<DiffMediaPreview>,
    pub commit_drawer_wrap: bool,
    pub commit_drawer_diff_state: Entity<DiffState>,

    pub branches: Vec<BranchInfo>,
    pub stashes: Vec<StashEntry>,
    pub selected_stash_ref: Option<String>,
    pub stash_files: Vec<CommitFileStat>,
    pub stash_file_filter_input: Entity<InputState>,
    pub stash_diff_state: Entity<DiffState>,
    pub diff_blame: AppDiffBlameControllers,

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

    pub quick_jump_input: Entity<InputState>,

    pub update_state: ApplicationUpdateState,
    pub latest_update_manifest: Option<UpdateManifest>,
    pub standalone_diff_windows: HashMap<String, AnyWindowHandle>,
    pub pending_standalone_diff_keys: HashSet<String>,
    pub hidden_to_tray: bool,
    pub quitting: bool,
    pub system_shell: Option<Arc<SystemShellBridge>>,

    pub last_persisted_window_bounds: Option<(i32, i32, u32, u32, bool)>,
    pub debug_bridge: Option<Arc<DebugBridgeHandle>>,
    pub(crate) _shell_task: Option<Task<()>>,
    pub(crate) _debug_task: Option<Task<()>>,
    pub(crate) _watcher_task: Option<Task<()>>,
    pub(crate) _active_query_task: Option<Task<()>>,
    pub(crate) _diff_content_search_task: Option<Task<()>>,
    pub(crate) _window_bounds_save_task: Option<Task<()>>,
    pub(crate) _history_query_task: Option<Task<()>>,
    pub(crate) _commit_detail_task: Option<Task<()>>,
    pub _commit_drawer_task: Option<Task<()>>,
    pub(crate) _stash_diff_task: Option<Task<()>>,
    pub(crate) _subs: Vec<Subscription>,
}

impl GitNestApp {
    pub fn new(
        runtime: Arc<WorkspaceRuntime>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let root_focus = cx.focus_handle();
        let main_window_handle = window.window_handle();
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
            cx.new(|cx| InputState::new(window, cx).placeholder("筛选仓库…"));
        let inspector_ws_name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Workspace 显示名称")
                .default_value(runtime_snap.workspace.name.clone())
        });
        let changes_file_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("筛选文件或 Diff…"));
        let changes_diff_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("在当前 Diff 中搜索"));
        let (settings_ui_color_input, settings_bg_color_input) =
            Self::build_color_inputs(&runtime_snap, window, cx);
        let commit_subject_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入提交信息…"));
        let commit_body_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder("输入提交信息…")
        });
        let stash_file_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("筛选文件"));
        let history_ref_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索本地或远程分支"));
        let history_keyword_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索提交说明、作者或邮箱"));
        let history_author_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("作者姓名/邮箱"));
        let history_since_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("起始日期 YYYY-MM-DD"));
        let history_until_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("截止日期 YYYY-MM-DD"));
        let history_path_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("限定文件路径"));

        let (
            settings_ai_url_input,
            settings_ai_model_input,
            settings_ai_key_input,
            settings_ai_prompt_input,
        ) = Self::build_ai_inputs(&runtime, &runtime_snap, window, cx);

        let quick_jump_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(GLOBAL_SEARCH_PLACEHOLDER));

        let (
            diff_state,
            standalone_diff_state,
            history_diff_state,
            commit_drawer_diff_state,
            stash_diff_state,
        ) = Self::build_diff_states(initial_diff_mode, initial_ctx, cx);

        let mut subs = Self::build_initial_subscriptions(
            window,
            cx,
            main_window_handle,
            &changes_file_filter_input,
            &changes_diff_filter_input,
            &sidebar_search_input,
            &inspector_ws_name_input,
            &commit_subject_input,
            &commit_body_input,
            &stash_file_filter_input,
            &settings_ai_key_input,
            &diff_state,
        );
        subs.extend(Self::build_history_input_subscriptions(
            window,
            cx,
            &history_ref_search_input,
            &history_keyword_input,
            &history_author_input,
            &history_since_input,
            &history_until_input,
            &history_path_input,
        ));
        let (wt_ui, br_ui, sb_ui, ws_ui, gs_ui) = Self::build_subview_ui_states(
            &runtime_snap.workspace.id,
            &quick_jump_input,
            &mut subs,
            window,
            cx,
        );
        let diff_blame = AppDiffBlameControllers::new(
            &runtime,
            &diff_state,
            &stash_diff_state,
            &commit_drawer_diff_state,
            &mut subs,
            cx,
        );
        let (settings_ui, settings_subs) = SettingsUiState::new(
            &runtime,
            &runtime_snap,
            &settings_ui_color_input,
            &settings_bg_color_input,
            &settings_ai_url_input,
            &settings_ai_model_input,
            &settings_ai_key_input,
            &settings_ai_prompt_input,
            window,
            cx,
        );
        subs.extend(settings_subs);

        let sidebar_collapsed = runtime_snap.settings.appearance.sidebar_collapsed;
        let has_selected_target = runtime_snap.workspace.default_target().is_some();
        let (initial_surface, initial_ws_tab, initial_tab) =
            resolve_startup_navigation(&runtime_snap.settings, has_selected_target);
        let needs_initial_scan = !runtime_snap.workspace.roots().is_empty()
            && runtime_snap.workspace.worktrees.is_empty();
        let last_synced_ws_id = runtime_snap.workspace.id.clone();
        let update_state =
            build_initial_update_state(APP_UI_VERSION, &runtime.storage().registry().update_state);
        runtime.set_auto_fetch_foreground(true);

        let mut app = Self {
            root_focus: root_focus.clone(),
            runtime,
            runtime_snap,
            runtime_ready: true,
            workspace_restored: !needs_initial_scan,
            workspace_busy_op: needs_initial_scan.then_some("scanning"),
            header_refreshing: false,
            command_active_kind: None,
            preferred_open_in_tool: None,
            active_external_tool: None,
            overview_dir_opening: false,
            inspector_commit_notice: None,
            git_env_details: GitEnvironmentDetails::default(),
            global_search_open: false,
            terminal_detecting: false,
            terminal_launching: false,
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
            wt_ui,
            br_ui,
            sb_ui,
            ws_ui,
            settings_ui,
            ops_ui: OperationsUiState::new(),
            gs_ui,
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
            ai_cancel_tx: None,
            selected_change: None,
            selected_media_preview: None,
            diff_loading: false,
            diff_change_removed: false,
            diff_load_error: None,
            diff_path_copied: false,
            diff_search_queries: HashMap::new(),
            diff_state,
            standalone_diff_state,
            last_diff_patch: None,
            conflict_diff_meta: None,
            diff_truncated_meta: None,
            commit_drawer_truncated_meta: None,
            full_diff_unlocked_keys: HashSet::new(),
            changes_list_scroll_handle: UniformListScrollHandle::new(),
            inspector_files_scroll_handle: UniformListScrollHandle::new(),
            workspace_matrix_scroll_handle: UniformListScrollHandle::new(),
            diff_search_open: false,
            diff_search_focused: false,
            diff_search_hits: Vec::new(),
            diff_search_active_ix: 0,
            diff_collapsed_sections: HashSet::new(),
            file_content_matches: HashMap::new(),
            last_synced_changes_revision: None,
            last_synced_content_signature: None,
            history_all_branches: false,
            history_ref_filter: None,
            history_selected_refs: Vec::new(),
            history_ref_picker_open: false,
            history_ref_remote_tab: false,
            history_show_merged_remote: false,
            history_ref_search_input,
            history_limit: 300,
            history_has_more: false,
            history_detail_open: false,
            history_filter_open: false,
            history_keyword_input,
            history_author_input,
            history_since_input,
            history_until_input,
            history_path_input,
            history_loading: false,
            history_loading_more: false,
            history_loaded_targets: HashSet::new(),
            history_error: None,
            history_load_more_error: None,
            history_scroll_handle: UniformListScrollHandle::new(),
            history_rows: Vec::new(),
            selected_commit_hash: None,
            selected_commit_detail: None,
            history_diff_state,
            commit_drawer_file: None,
            commit_drawer_last_patch: None,
            commit_drawer_loading: false,
            commit_drawer_error: None,
            commit_drawer_media: None,
            commit_drawer_wrap: false,
            commit_drawer_diff_state,
            branches: Vec::new(),
            branches_loading: false,
            branches_has_loaded: false,
            branches_error: None,
            stashes: Vec::new(),
            selected_stash_ref: None,
            stash_files: Vec::new(),
            stash_file_filter_input,
            stash_diff_state,
            diff_blame,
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
            quick_jump_input,
            update_state,
            latest_update_manifest: None,
            standalone_diff_windows: HashMap::new(),
            pending_standalone_diff_keys: HashSet::new(),
            hidden_to_tray: false,
            quitting: false,
            system_shell: None,
            last_persisted_window_bounds: None,
            debug_bridge: None,
            _shell_task: None,
            _debug_task: None,
            _watcher_task: None,
            _active_query_task: None,
            _diff_content_search_task: None,
            _window_bounds_save_task: None,
            _history_query_task: None,
            _commit_detail_task: None,
            _commit_drawer_task: None,
            _stash_diff_task: None,
            _subs: subs,
        };

        Self::register_main_window_close_hook(window, cx);
        window.focus(&root_focus, cx);
        app.start_runtime_subscription(window, cx);
        app.trigger_initial_scan_and_refresh(window, cx);
        app.maybe_trigger_startup_update_check(window, cx);
        app
    }

    fn build_subview_ui_states(
        workspace_id: &str,
        quick_jump_input: &Entity<InputState>,
        subs: &mut Vec<Subscription>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (
        WorktreeUiState,
        BranchesUiState,
        SidebarUiState,
        WorkspaceViewUiState,
        GlobalSearchUiState,
    ) {
        let (wt_ui, wt_subs) = WorktreeUiState::new(window, cx);
        subs.extend(wt_subs);
        let (br_ui, br_subs) = BranchesUiState::new(window, cx);
        subs.extend(br_subs);
        let sb_ui = SidebarUiState::new(workspace_id);
        let (ws_ui, ws_subs) = WorkspaceViewUiState::new(window, cx);
        subs.extend(ws_subs);
        let (gs_ui, gs_subs) = GlobalSearchUiState::new(quick_jump_input, window, cx);
        subs.extend(gs_subs);
        (wt_ui, br_ui, sb_ui, ws_ui, gs_ui)
    }

    fn register_main_window_close_hook(window: &mut Window, cx: &mut Context<Self>) {
        let ent_close = cx.entity().clone();
        window.on_window_should_close(cx, move |win, cx| {
            let mut allow_close = true;
            let _ = ent_close.update(cx, |this, cx| {
                this.persist_current_window_bounds(win);
                if !this.quitting
                    && this.system_shell.is_some()
                    && this.runtime_snap.settings.general.close_behavior == AppCloseBehavior::Tray
                {
                    this.hide_main_window_to_tray(win, cx);
                    allow_close = false;
                } else {
                    this.quitting = true;
                    this.close_all_standalone_diff_windows(cx);
                    if let Some(shell) = &this.system_shell {
                        shell.shutdown();
                    }
                    allow_close = true;
                }
            });
            allow_close
        });
    }

    fn build_ai_inputs(
        runtime: &WorkspaceRuntime,
        runtime_snap: &RuntimeSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (
        Entity<InputState>,
        Entity<InputState>,
        Entity<InputState>,
        Entity<TextareaState>,
    ) {
        let _ = runtime;
        let ai_cfg = &runtime_snap.settings.ai;
        let url_ph = ["https", "://", "api", ".", "example", ".", "com", "/v1"].concat();
        let url_in = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(url_ph)
                .default_value(ai_cfg.api_url.clone())
        });
        let model_in = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("gpt-4.1-mini")
                .default_value(ai_cfg.model.clone())
        });
        let key_in = cx.new(|cx| {
            InputState::new(window, cx).masked(true).placeholder(
                if ai_cfg.api_key_credential_ref.is_some() {
                    "已保存"
                } else {
                    "输入 API Key"
                },
            )
        });
        let prompt_in = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(7)
                .placeholder("告诉 AI 如何根据变更生成提交信息。")
        });
        prompt_in.update(cx, |s, cx| {
            s.set_value(ai_cfg.prompt.clone(), window, cx);
        });
        (url_in, model_in, key_in, prompt_in)
    }

    fn build_color_inputs(
        runtime_snap: &RuntimeSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Entity<InputState>) {
        let ui = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("跟随当前主题 (#2ec4b6)")
                .default_value(
                    runtime_snap
                        .settings
                        .appearance
                        .ui_color
                        .clone()
                        .unwrap_or_default(),
                )
        });
        let bg = cx.new(|cx| {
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
        (ui, bg)
    }

    fn build_diff_states(
        initial_diff_mode: DiffMode,
        initial_ctx: Option<usize>,
        cx: &mut Context<Self>,
    ) -> (
        Entity<DiffState>,
        Entity<DiffState>,
        Entity<DiffState>,
        Entity<DiffState>,
        Entity<DiffState>,
    ) {
        let d1 = cx.new(|cx| {
            DiffState::new(Vec::<DiffFile>::new(), cx)
                .with_mode(DiffMode::Unified)
                .with_context_lines(initial_ctx)
                .with_inline_unit(None)
        });
        let d2 = cx.new(|cx| {
            DiffState::new(Vec::<DiffFile>::new(), cx)
                .with_mode(initial_diff_mode)
                .with_context_lines(initial_ctx)
                .with_inline_unit(None)
        });
        let d3 = cx.new(|cx| {
            DiffState::new(Vec::<DiffFile>::new(), cx)
                .with_mode(DiffMode::Unified)
                .with_context_lines(Some(3))
                .with_inline_unit(None)
        });
        let d4 = cx.new(|cx| {
            DiffState::new(Vec::<DiffFile>::new(), cx)
                .with_mode(DiffMode::Unified)
                .with_context_lines(initial_ctx)
                .with_inline_unit(None)
        });
        let d5 = cx.new(|cx| {
            DiffState::new(Vec::<DiffFile>::new(), cx)
                .with_mode(DiffMode::Unified)
                .with_inline_unit(None)
        });
        (d1, d2, d3, d4, d5)
    }

    #[allow(clippy::too_many_arguments)]
    fn build_initial_subscriptions(
        window: &mut Window,
        cx: &mut Context<Self>,
        main_window_handle: AnyWindowHandle,
        changes_file_filter_input: &Entity<InputState>,
        changes_diff_filter_input: &Entity<InputState>,
        sidebar_search_input: &Entity<InputState>,
        inspector_ws_name_input: &Entity<InputState>,
        commit_subject_input: &Entity<InputState>,
        commit_body_input: &Entity<TextareaState>,
        stash_file_filter_input: &Entity<InputState>,
        settings_ai_key_input: &Entity<InputState>,
        diff_state: &Entity<DiffState>,
    ) -> Vec<Subscription> {
        let diff_input_for_keys = changes_diff_filter_input.clone();
        let subject_for_keys = commit_subject_input.clone();
        let body_for_keys = commit_body_input.clone();
        let mut subs = Vec::new();
        subs.push(cx.on_focus_lost(window, |this, window, cx| {
            if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                if this.global_search_open {
                    this.quick_jump_input
                        .update(cx, |s, cx| s.focus(window, cx));
                } else {
                    window.focus(&this.root_focus, cx);
                }
            }
        }));
        subs.push(cx.observe_keystrokes(move |this, ev, window, cx| {
            if window.window_handle() != main_window_handle {
                return;
            }
            let native_modal = window.has_active_dialog(cx) || window.has_active_sheet(cx);
            let modal_open = native_modal || this.global_search_open;
            let ctrl = ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform;
            let alt = ev.keystroke.modifiers.alt;
            let shift = ev.keystroke.modifiers.shift;
            let key = ev.keystroke.key.as_str();
            if should_open_global_search(key, ctrl, alt, modal_open, false, false) {
                this.open_global_search(window, cx);
                return;
            }
            if this.global_search_open && !native_modal {
                if key.eq_ignore_ascii_case("escape") {
                    this.close_global_search(window, cx);
                } else if key.eq_ignore_ascii_case("down") || key.eq_ignore_ascii_case("arrowdown")
                {
                    this.step_global_search_selection(1, window, cx);
                } else if key.eq_ignore_ascii_case("up") || key.eq_ignore_ascii_case("arrowup") {
                    this.step_global_search_selection(-1, window, cx);
                }
                return;
            }
            if modal_open {
                return;
            }
            if ctrl
                && !alt
                && key.eq_ignore_ascii_case("f")
                && this.surface == ActiveMainSurface::RepositoryWorkbench
            {
                if this.repo_tab == RepoWorkbenchTab::Changes
                    || (this.repo_tab == RepoWorkbenchTab::History
                        && this.commit_drawer_file.is_some())
                {
                    this.open_diff_search(window, cx);
                } else if this.repo_tab == RepoWorkbenchTab::History {
                    this.history_filter_open = true;
                    this.history_keyword_input.update(cx, |s, cx| {
                        s.focus(window, cx);
                        s.select_all(window, cx);
                    });
                    cx.notify();
                }
            } else if ctrl
                && !alt
                && key.eq_ignore_ascii_case("enter")
                && this.surface == ActiveMainSurface::RepositoryWorkbench
                && this.repo_tab == RepoWorkbenchTab::Changes
                && (subject_for_keys
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
                    || body_for_keys.read(cx).focus_handle(cx).is_focused(window))
            {
                if let Some(target) = this.current_target() {
                    this.submit_commit(target, window, cx);
                }
            } else if (!ctrl && !alt && !shift && key.eq_ignore_ascii_case("f5"))
                || (ctrl && !alt && !shift && key.eq_ignore_ascii_case("r"))
            {
                if !this.header_refreshing {
                    this.trigger_manual_refresh(window, cx);
                }
            } else if key.eq_ignore_ascii_case("f3") && this.diff_search_open {
                this.move_diff_search_hit(if shift { -1 } else { 1 }, cx);
            } else if key.eq_ignore_ascii_case("enter")
                && this.diff_search_open
                && diff_input_for_keys
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
            {
                this.move_diff_search_hit(if shift { -1 } else { 1 }, cx);
            } else if key.eq_ignore_ascii_case("escape")
                && (this.diff_search_open
                    || this.history_ref_picker_open
                    || this.history_filter_open
                    || this.wt_ui.repo_filter_open
                    || this.wt_ui.ws_filter_open
                    || this.ws_ui.activity_filter_open
                    || this.br_ui.renaming_branch.is_some()
                    || !window.has_focused_input(cx))
            {
                this.handle_non_modal_escape(window, cx);
            }
        }));
        subs.push(cx.observe_window_bounds(window, |this, window, cx| {
            this.schedule_window_bounds_save(window, cx);
        }));
        subs.push(cx.observe_window_activation(window, |this, window, _cx| {
            let force_fg = std::env::var("GITNEST_FORCE_AUTO_FETCH_FOREGROUND")
                .ok()
                .is_some_and(|v| v.trim() == "1");
            let fg = !this.hidden_to_tray && (window.is_window_active() || force_fg);
            this.runtime.set_auto_fetch_foreground(fg);
        }));
        subs.push(cx.subscribe_in(
            changes_file_filter_input,
            window,
            |this, _, ev: &InputEvent, win, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.refresh_changed_diff_content_matches(win, cx);
                }
                cx.notify();
            },
        ));
        subs.push(
            cx.subscribe(changes_diff_filter_input, |this, _, ev: &InputEvent, cx| {
                match ev {
                    InputEvent::Change => this.recompute_diff_search_hits(cx),
                    InputEvent::Focus => this.diff_search_focused = true,
                    InputEvent::Blur => this.diff_search_focused = false,
                    _ => {}
                }
                cx.notify();
            }),
        );
        subs.push(
            cx.subscribe(sidebar_search_input, |_, _, _: &InputEvent, cx| {
                cx.notify();
            }),
        );
        subs.push(
            cx.subscribe(inspector_ws_name_input, |_, _, _: &InputEvent, cx| {
                cx.notify();
            }),
        );
        subs.push(
            cx.subscribe(commit_subject_input, |_, _, _: &InputEvent, cx| {
                cx.notify();
            }),
        );
        subs.push(cx.observe(commit_body_input, |this, _, cx| {
            this.save_current_commit_draft(cx);
            cx.notify();
        }));
        subs.push(
            cx.subscribe(stash_file_filter_input, |_, _, _: &InputEvent, cx| {
                cx.notify();
            }),
        );
        let _ = settings_ai_key_input;
        subs.push(cx.subscribe(diff_state, |_, _, ev: &DiffEvent, cx| {
            if matches!(ev, DiffEvent::ConflictResolved(_, _)) {
                cx.notify();
            }
        }));
        subs
    }

    #[allow(clippy::too_many_arguments)]
    fn build_history_input_subscriptions(
        window: &mut Window,
        cx: &mut Context<Self>,
        history_ref_search_input: &Entity<InputState>,
        history_keyword_input: &Entity<InputState>,
        history_author_input: &Entity<InputState>,
        history_since_input: &Entity<InputState>,
        history_until_input: &Entity<InputState>,
        history_path_input: &Entity<InputState>,
    ) -> Vec<Subscription> {
        let mut subs = Vec::with_capacity(6);
        subs.push(
            cx.subscribe(history_ref_search_input, |_, _, _: &InputEvent, cx| {
                cx.notify();
            }),
        );
        for filter_input in [
            history_keyword_input,
            history_author_input,
            history_since_input,
            history_until_input,
            history_path_input,
        ] {
            subs.push(cx.subscribe_in(
                filter_input,
                window,
                |this, inp, ev: &InputEvent, win, cx| {
                    match ev {
                        InputEvent::PressEnter { .. } => {
                            if let Some(target) = this.current_target() {
                                this.history_limit = 300;
                                this.reload_commit_history(target, win, cx);
                            }
                        }
                        InputEvent::Change => {
                            if inp.read(cx).value().is_empty()
                                && this.surface == ActiveMainSurface::RepositoryWorkbench
                                && this.repo_tab == RepoWorkbenchTab::History
                                && !this.history_loading
                                && let Some(target) = this.current_target()
                            {
                                this.history_limit = 300;
                                this.reload_commit_history(target, win, cx);
                            }
                        }
                        _ => {}
                    }
                    cx.notify();
                },
            ));
        }
        subs
    }

    fn handle_non_modal_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.handle_branches_escape(window, cx) {
            return;
        }
        if self.handle_worktree_escape(window, cx) {
            return;
        }
        if self.handle_workspace_view_escape(window, cx) {
            return;
        }
        if self.diff_search_open {
            self.close_diff_search(window, cx);
        } else if self.surface == ActiveMainSurface::RepositoryWorkbench
            && self.repo_tab == RepoWorkbenchTab::History
        {
            if self.history_ref_picker_open {
                self.history_ref_picker_open = false;
                window.focus(&self.root_focus, cx);
                cx.notify();
            } else if self.history_filter_open {
                self.history_filter_open = false;
                window.focus(&self.root_focus, cx);
                cx.notify();
            } else if self.commit_drawer_file.is_some() {
                self.commit_drawer_file = None;
                cx.notify();
            } else if self.history_detail_open && self.inspector_open {
                self.history_detail_open = false;
                self.inspector_open = false;
                cx.notify();
            }
        }
    }

    pub fn app_version(&self) -> &'static str {
        APP_UI_VERSION
    }

    fn extract_valid_window_bounds(window: &Window) -> Option<(i32, i32, u32, u32, bool)> {
        let wb = window.window_bounds();
        let (bounds, maximized) = match wb {
            WindowBounds::Windowed(b) => (b, false),
            WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => (b, true),
        };
        let w = f32::from(bounds.size.width).round().max(0.0) as u32;
        let h = f32::from(bounds.size.height).round().max(0.0) as u32;
        let x = f32::from(bounds.origin.x).round() as i32;
        let y = f32::from(bounds.origin.y).round() as i32;
        (w >= 400 && h >= 300).then_some((x, y, w, h, maximized))
    }

    pub fn persist_current_window_bounds(&mut self, window: &Window) {
        self._window_bounds_save_task = None;
        if let Some((x, y, w, h, maximized)) = Self::extract_valid_window_bounds(window) {
            self.last_persisted_window_bounds = Some((x, y, w, h, maximized));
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
            let _ = self.runtime.storage().save_window_state(&state);
        }
    }

    fn schedule_window_bounds_save(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(tuple) = Self::extract_valid_window_bounds(window) else {
            return;
        };
        if self.last_persisted_window_bounds == Some(tuple) {
            return;
        }
        self.last_persisted_window_bounds = Some(tuple);
        let (x, y, w, h, maximized) = tuple;
        let rt = Arc::clone(&self.runtime);
        self._window_bounds_save_task = Some(cx.spawn(async move |_, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            cx.background_spawn(async move {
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
                let _ = rt.storage().save_window_state(&state);
            })
            .await;
        }));
    }

    pub fn attach_system_shell_bridge(
        &mut self,
        bridge: Arc<SystemShellBridge>,
        shell_rx: Option<tokio::sync::mpsc::UnboundedReceiver<SystemShellEvent>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.system_shell = Some(bridge);
        let Some(mut rx) = shell_rx else {
            return;
        };
        let rt = Arc::clone(&self.runtime);
        self._shell_task = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                let next = cx
                    .background_spawn({
                        let rt_wait = Arc::clone(&rt);
                        async move {
                            let ev = rt_wait.block_on(async { rx.recv().await });
                            (ev, rx)
                        }
                    })
                    .await;
                rx = next.1;
                let Some(ev) = next.0 else {
                    break;
                };
                let res = this.update_in(cx, |app, win, cx| match ev {
                    SystemShellEvent::RestoreAndFocusMainWindow => {
                        app.restore_main_window_from_tray(win, cx);
                    }
                    SystemShellEvent::ForceQuitFromTray => {
                        app.persist_current_window_bounds(win);
                        app.request_force_quit(cx);
                    }
                });
                if res.is_err() {
                    break;
                }
            }
        }));
    }

    pub fn hide_main_window_to_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hidden_to_tray = true;
        self.runtime.set_auto_fetch_foreground(false);
        if let Some(shell) = &self.system_shell {
            shell.hide_main_window();
        }
        self.refresh_debug_snapshot(window, cx);
        cx.notify();
    }

    pub fn restore_main_window_from_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hidden_to_tray = false;
        if let Some(shell) = &self.system_shell {
            shell.restore_and_focus_main_window();
        }
        window.activate_window();
        self.runtime.set_auto_fetch_foreground(true);
        self.refresh_debug_snapshot(window, cx);
        cx.notify();
    }

    pub fn close_all_standalone_diff_windows(&mut self, cx: &mut App) {
        let handles: Vec<AnyWindowHandle> = self
            .standalone_diff_windows
            .drain()
            .map(|(_, h)| h)
            .collect();
        self.pending_standalone_diff_keys.clear();
        for h in handles {
            let _ = h.update(cx, |_, win, _| win.remove_window());
        }
    }

    pub fn request_close_main_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.persist_current_window_bounds(window);
        if !self.quitting
            && self.system_shell.is_some()
            && self.runtime_snap.settings.general.close_behavior == AppCloseBehavior::Tray
        {
            self.hide_main_window_to_tray(window, cx);
        } else {
            self.request_force_quit(cx);
        }
    }

    pub fn request_force_quit(&mut self, cx: &mut Context<Self>) {
        self.quitting = true;
        self.runtime.set_auto_fetch_foreground(false);
        self.close_all_standalone_diff_windows(cx);
        if let Some(shell) = &self.system_shell {
            shell.shutdown();
        }
        cx.quit();
    }

    pub fn open_global_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_quick_jump_dialog(window, cx);
    }

    pub fn open_version_dialog_from_titlebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.global_search_open {
            self.close_global_search(window, cx);
        }
        self.open_version_about_dialog(window, cx);
        cx.notify();
    }

    /// 1:1 对应旧版 `settingsRuntime.ts::resolveDefaultTerminalProfile`
    pub fn resolve_default_terminal(&self) -> Option<ExternalToolKind> {
        let terminals: Vec<ExternalToolKind> = self
            .discovered_tools
            .iter()
            .map(|t| t.kind)
            .filter(|k| k.is_terminal())
            .collect();
        if terminals.is_empty() {
            return None;
        }
        if let Some(pref) = self.runtime_snap.settings.general.default_terminal_kind {
            let matched = match pref {
                ExternalTerminalKind::WindowsTerminal => terminals
                    .iter()
                    .copied()
                    .find(|k| *k == ExternalToolKind::WindowsTerminal),
                ExternalTerminalKind::PowerShell => terminals.iter().copied().find(|k| {
                    matches!(
                        k,
                        ExternalToolKind::PowerShell7 | ExternalToolKind::PowerShell
                    )
                }),
                ExternalTerminalKind::Cmd => terminals
                    .iter()
                    .copied()
                    .find(|k| *k == ExternalToolKind::Cmd),
                ExternalTerminalKind::GitBash => terminals
                    .iter()
                    .copied()
                    .find(|k| *k == ExternalToolKind::GitBash),
            };
            if matched.is_some() {
                return matched;
            }
        }
        terminals.first().copied()
    }

    pub fn current_target(&self) -> Option<RepositoryTarget> {
        self.runtime_snap.workspace.default_target()
    }

    pub fn sync_from_runtime(&mut self, cx: &mut Context<Self>) {
        let next_snap = self.runtime.snapshot();
        let ws_switched = next_snap.workspace.id != self.last_synced_ws_id;
        self.runtime_snap = next_snap;
        if ws_switched {
            self.last_synced_ws_id = self.runtime_snap.workspace.id.clone();
            self.last_synced_changes_revision = None;
            self.selected_commit_hash = None;
            self.selected_commit_detail = None;
            self.commit_drawer_file = None;
            self.history_detail_open = false;
            self.inspector_open = false;
            self.global_search_open = false;
            let ws_id = self.last_synced_ws_id.clone();
            self.gs_ui.reset_for_workspace(&ws_id);
        }
        if self.surface == ActiveMainSurface::RepositoryWorkbench && self.current_target().is_none()
        {
            self.surface = ActiveMainSurface::WorkspaceMatrix;
        }
        self.sync_operations_timer(cx);
        cx.notify();
    }

    fn start_runtime_subscription(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                    .update_in(cx, |app, window, cx| {
                        app.sync_from_runtime(cx);
                        app.sync_active_changes_hot_refresh(false, window, cx);
                        app.sync_active_repo_content_hot_refresh(window, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    /// 1:1 对齐基线 `RepositoryPage.tsx`：当外部终端/IDE 提交、切分支、拉取或变基使 `HEAD / branch / ahead / behind / workflow` 改变时，自动热刷新概览、历史及分支储藏视图
    fn sync_active_repo_content_hot_refresh(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.surface != ActiveMainSurface::RepositoryWorkbench {
            return;
        }
        let Some(target) = self.current_target() else {
            return;
        };
        let Some(snap) = self.runtime_snap.snapshots.get(&target.key()) else {
            return;
        };
        let next_sig = (
            target.key(),
            snap.head.clone(),
            snap.branch.clone(),
            snap.ahead,
            snap.behind,
            format!("{:?}", snap.workflow),
        );
        let should_reload = self
            .last_synced_content_signature
            .as_ref()
            .is_some_and(|prev| prev.0 == next_sig.0 && prev != &next_sig);
        self.last_synced_content_signature = Some(next_sig);
        if should_reload {
            if !self.branches_loading {
                self.load_branches_and_stashes_async(target.clone(), window, cx);
            }
            if matches!(
                self.repo_tab,
                RepoWorkbenchTab::Overview | RepoWorkbenchTab::History
            ) && !self.history_loading
            {
                self.reload_commit_history(target, window, cx);
            }
        }
    }

    fn trigger_initial_scan_and_refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let env_details = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let snap = rt.snapshot();
                        if !snap.workspace.roots().is_empty() && snap.workspace.worktrees.is_empty()
                        {
                            let _ = rt.rescan_current_workspace().await;
                        }
                        let _ = rt.refresh_all_targets(true).await;
                    });
                    ExternalToolLauncher::probe_git_environment_details()
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.git_env_details = env_details;
                app.workspace_restored = true;
                app.workspace_busy_op = None;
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

    /// 1:1 对应旧版 `App.tsx:301-317`：
    /// 按 `effectiveTheme` 翻转主题极性；保留自定义 `ui_color`，仅在自定义 `background_color` 极性与目标主题冲突时清除它
    pub fn toggle_theme_polarity(&mut self, cx: &mut Context<Self>) {
        let mut next = self.runtime_snap.settings.clone();
        let currently_light = resolve_effective_is_light(
            next.appearance.theme,
            next.appearance.background_color.as_deref(),
        );
        let next_polarity = if currently_light {
            ThemePolarity::Dark
        } else {
            ThemePolarity::Light
        };
        let next_is_light = next_polarity == ThemePolarity::Light;
        let clear_conflicting_bg = next
            .appearance
            .background_color
            .as_deref()
            .and_then(is_light_color_hex)
            .is_some_and(|bg_light| bg_light != next_is_light);
        next.appearance.theme = next_polarity;
        if clear_conflicting_bg {
            next.appearance.background_color = None;
        }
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

    pub fn toggle_sidebar_collapsed(&mut self, cx: &mut Context<Self>) {
        if self.surface.is_full_page() {
            return;
        }
        self.capture_sidebar_scroll_before_hide();
        self.sidebar_collapsed = !self.sidebar_collapsed;
        let mut next = self.runtime_snap.settings.clone();
        next.appearance.sidebar_collapsed = self.sidebar_collapsed;
        let _ = self.runtime.update_settings(next, None);
        self.sync_from_runtime(cx);
    }

    pub fn set_main_surface(&mut self, surface: ActiveMainSurface, cx: &mut Context<Self>) {
        self.surface = surface;
        if surface == ActiveMainSurface::WorkspaceMatrix {
            self.workspace_tab = WorkspaceTabPreference::Overview;
        }
        if surface != ActiveMainSurface::RepositoryWorkbench {
            self.selected_commit_hash = None;
            self.selected_commit_detail = None;
            self.commit_drawer_file = None;
            self.history_detail_open = false;
            self.diff_search_open = false;
        }
        if surface.is_full_page() {
            self.inspector_open = false;
        }
        match surface {
            ActiveMainSurface::WorkspaceMatrix => {
                let mut next = self.runtime_snap.settings.clone();
                next.navigation.last_content_view = LastContentView::Workspace;
                next.navigation.workspace_tab = WorkspaceTabPreference::Overview;
                let _ = self.runtime.update_settings(next, None);
                self.runtime_snap = self.runtime.snapshot();
            }
            ActiveMainSurface::RepositoryWorkbench => {
                if self.runtime_snap.settings.navigation.last_content_view
                    != LastContentView::Repository
                {
                    let mut next = self.runtime_snap.settings.clone();
                    next.navigation.last_content_view = LastContentView::Repository;
                    let _ = self.runtime.update_settings(next, None);
                    self.runtime_snap = self.runtime.snapshot();
                }
            }
            ActiveMainSurface::Operations | ActiveMainSurface::Settings => {}
        }
        cx.notify();
    }

    pub fn set_workspace_tab(&mut self, tab: WorkspaceTabPreference, cx: &mut Context<Self>) {
        self.workspace_tab = tab;
        self.surface = ActiveMainSurface::WorkspaceMatrix;
        if self.runtime_snap.settings.navigation.workspace_tab != tab
            || self.runtime_snap.settings.navigation.last_content_view != LastContentView::Workspace
        {
            let mut next = self.runtime_snap.settings.clone();
            next.navigation.last_content_view = LastContentView::Workspace;
            next.navigation.workspace_tab = tab;
            let _ = self.runtime.update_settings(next, None);
            self.runtime_snap = self.runtime.snapshot();
        }
        cx.notify();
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
        self.history_ref_picker_open = false;
        self.history_filter_open = false;
        self.diff_search_open = false;
        self.file_content_matches.clear();
        self.changes_stash_mode = false;
        self.history_limit = 300;
        self.history_all_branches = false;
        self.history_ref_filter = None;
        self.history_selected_refs.clear();
        self.history_error = None;
        self.history_load_more_error = None;
        let _ = self.runtime.select_target(target.clone());
        self.repo_tab = repository_tab_for_target_switch(Some(self.repo_tab));
        self.surface = ActiveMainSurface::RepositoryWorkbench;
        self.selected_change = None;
        let mut next = self.runtime_snap.settings.clone();
        next.navigation.last_content_view = LastContentView::Repository;
        next.navigation.repository_tab = self.repo_tab.to_preference();
        let _ = self.runtime.update_settings(next, None);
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
        if self.runtime_snap.settings.navigation.repository_tab != pref
            || self.runtime_snap.settings.navigation.last_content_view
                != LastContentView::Repository
        {
            let mut next = self.runtime_snap.settings.clone();
            next.navigation.last_content_view = LastContentView::Repository;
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

    pub fn should_show_page_skeleton(&self) -> bool {
        self.workspace_busy_op == Some("switching")
            || (!self.workspace_restored
                && !self.runtime_snap.workspace.roots().is_empty()
                && self.runtime_snap.workspace.repositories.is_empty())
    }
}

impl Render for GitNestApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_worktree_ui_scopes(window, cx);
        self.sync_branches_ui_scope(window, cx);
        self.sync_sidebar_ui_scope(window, cx);
        self.sync_workspace_view_scope(window, cx);
        self.sync_global_search_index(window, cx);
        self.refresh_debug_snapshot(window, cx);
        let full_page = self.surface.is_full_page();
        let show_sidebar = !full_page && !self.sidebar_collapsed;
        let show_inspector = !full_page && self.inspector_open;
        let show_skeleton = self.should_show_page_skeleton();
        let p = GitNestPalette::from_cx(cx);

        div()
            .id("gitnest-root-shell")
            .test_support()
            .relative()
            .track_focus(&self.root_focus)
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                let dirs: Vec<PathBuf> = paths
                    .paths()
                    .iter()
                    .filter(|p| p.is_dir())
                    .cloned()
                    .collect();
                if !dirs.is_empty() {
                    this.add_dropped_directories(dirs, window, cx);
                }
            }))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if this.surface == ActiveMainSurface::RepositoryWorkbench
                    && this.repo_tab == RepoWorkbenchTab::History
                    && this.root_focus.is_focused(window)
                    && !window.has_active_dialog(cx)
                {
                    match ev.keystroke.key.as_str() {
                        "up" | "arrowup" => this.step_history_commit_selection(-1, window, cx),
                        "down" | "arrowdown" => this.step_history_commit_selection(1, window, cx),
                        _ => {}
                    }
                }
            }))
            .font_family("Segoe UI")
            .text_sm()
            .line_height(relative(1.5))
            .flex()
            .flex_col()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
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
                                    .child(div().flex_1().size_full().overflow_hidden().child(
                                        if show_skeleton {
                                            render_page_loading_skeleton(
                                                self.surface,
                                                self.workspace_tab,
                                                self.repo_tab,
                                                self.runtime_snap.settings.diff.commit_panel_height,
                                                p,
                                            )
                                            .into_any_element()
                                        } else {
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
                                            }
                                        },
                                    ))
                                    .when(show_inspector, |el| {
                                        el.child(self.render_detail_inspector(window, cx))
                                    }),
                            ),
                    ),
            )
            .child(self.render_status_bar(window, cx))
            .when(self.global_search_open, |el| {
                el.child(self.render_global_search_modal(window, cx))
            })
    }
}
