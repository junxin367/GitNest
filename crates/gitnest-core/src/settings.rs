use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const APP_SETTINGS_SCHEMA_VERSION: u32 = 3;
pub const DEFAULT_DIFF_COMMIT_PANEL_HEIGHT: u32 = 180;
pub const MIN_DIFF_COMMIT_PANEL_HEIGHT: u32 = 180;
pub const MAX_DIFF_COMMIT_PANEL_HEIGHT: u32 = 420;
pub const DEFAULT_DIFF_COMMIT_DETAIL_WIDTH: u32 = 600;
pub const MIN_DIFF_COMMIT_DETAIL_WIDTH: u32 = 360;
pub const MAX_DIFF_COMMIT_DETAIL_WIDTH: u32 = 800;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePolarity {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AppCloseBehavior {
    Tray,
    #[default]
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExternalTerminalKind {
    #[default]
    WindowsTerminal,
    #[serde(rename = "powershell")]
    PowerShell,
    Cmd,
    GitBash,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiffFileView {
    #[default]
    List,
    Tree,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiffDisplayPreference {
    #[default]
    Unified,
    Split,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GitFetchMode {
    #[default]
    Manual,
    Startup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GitPushStrategy {
    #[default]
    Rebase,
    Merge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LastContentView {
    #[default]
    Workspace,
    Repository,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WorkspaceTabPreference {
    #[default]
    Overview,
    Repositories,
    Activity,
    Worktrees,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RepositoryTabPreference {
    #[default]
    Overview,
    Changes,
    History,
    Branches,
    Worktrees,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneralSettings {
    #[serde(default = "default_true")]
    pub restore_last_view: bool,
    #[serde(default)]
    pub default_terminal_kind: Option<ExternalTerminalKind>,
    #[serde(default)]
    pub close_behavior: AppCloseBehavior,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            restore_last_view: true,
            default_terminal_kind: None,
            close_behavior: AppCloseBehavior::Quit,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppearanceSettings {
    #[serde(default)]
    pub theme: ThemePolarity,
    #[serde(default)]
    pub ui_color: Option<String>,
    #[serde(default)]
    pub background_color: Option<String>,
    #[serde(default = "default_theme_name")]
    pub theme_preset: String,
    #[serde(default = "default_sidebar_width")]
    pub sidebar_width: u32,
    #[serde(default)]
    pub sidebar_collapsed: bool,
}

fn default_theme_name() -> String {
    "Default Dark".to_string()
}

fn default_sidebar_width() -> u32 {
    276
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            theme: ThemePolarity::Dark,
            ui_color: None,
            background_color: None,
            theme_preset: default_theme_name(),
            sidebar_width: default_sidebar_width(),
            sidebar_collapsed: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryFileBrowsingPreference {
    #[serde(default)]
    pub file_view: DiffFileView,
    #[serde(default)]
    pub tree_directories_collapsed: bool,
    #[serde(default)]
    pub hide_test_files: bool,
}

impl Default for RepositoryFileBrowsingPreference {
    fn default() -> Self {
        Self {
            file_view: DiffFileView::List,
            tree_directories_collapsed: false,
            hide_test_files: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffSettings {
    #[serde(default)]
    pub file_view: DiffFileView,
    #[serde(default, alias = "mode")]
    pub layout: DiffDisplayPreference,
    #[serde(default, alias = "softWrap")]
    pub wrap: bool,
    #[serde(default)]
    pub tree_directories_collapsed: bool,
    #[serde(default)]
    pub hide_test_files: bool,
    #[serde(default = "default_commit_panel_height")]
    pub commit_panel_height: u32,
    #[serde(default = "default_commit_detail_width")]
    pub commit_detail_width: u32,
    #[serde(default = "default_context_lines")]
    pub context_lines: usize,
}

fn default_commit_panel_height() -> u32 {
    DEFAULT_DIFF_COMMIT_PANEL_HEIGHT
}

fn default_commit_detail_width() -> u32 {
    DEFAULT_DIFF_COMMIT_DETAIL_WIDTH
}

fn default_context_lines() -> usize {
    3
}

impl Default for DiffSettings {
    fn default() -> Self {
        Self {
            file_view: DiffFileView::List,
            layout: DiffDisplayPreference::Unified,
            wrap: false,
            tree_directories_collapsed: false,
            hide_test_files: false,
            commit_panel_height: DEFAULT_DIFF_COMMIT_PANEL_HEIGHT,
            commit_detail_width: DEFAULT_DIFF_COMMIT_DETAIL_WIDTH,
            context_lines: default_context_lines(),
        }
    }
}

/// 识别各语言工程中的测试文件路径（目录段 `test`/`tests`/`__tests__`/`spec`/`specs` 或文件名 `*Test.*`/`*_test.*`/`test_*`/`*.test.*`/`*.spec.*`）
pub fn is_test_change_path(path: &str) -> bool {
    let clean = path.trim().replace('\\', "/");
    if clean.is_empty() {
        return false;
    }
    let parts: Vec<&str> = clean.split('/').filter(|s| !s.is_empty()).collect();
    let Some(&file_name) = parts.last() else {
        return false;
    };
    for dir in &parts[..parts.len().saturating_sub(1)] {
        if matches!(
            dir.to_ascii_lowercase().as_str(),
            "test" | "tests" | "__tests__" | "__test__" | "testcases" | "spec" | "specs"
        ) {
            return true;
        }
    }

    let lower_name = file_name.to_ascii_lowercase();
    if lower_name.contains(".test.")
        || lower_name.contains(".tests.")
        || lower_name.contains(".spec.")
        || lower_name.contains(".specs.")
        || lower_name.contains(".e2e.")
    {
        return true;
    }

    let stem = match file_name.rfind('.') {
        Some(ix) if ix > 0 => &file_name[..ix],
        _ => file_name,
    };
    let lower_stem = stem.to_ascii_lowercase();
    if lower_stem == "test"
        || lower_stem == "tests"
        || lower_stem.starts_with("test_")
        || lower_stem.starts_with("tests_")
        || lower_stem.starts_with("test-")
        || lower_stem.ends_with("_test")
        || lower_stem.ends_with("_tests")
        || lower_stem.ends_with("-test")
        || lower_stem.ends_with("-tests")
        || lower_stem.ends_with("_spec")
        || lower_stem.ends_with("-spec")
    {
        return true;
    }

    if stem.ends_with("Test") || stem.ends_with("Tests") || stem.ends_with("TestCase") {
        return true;
    }
    if let Some(rest) = stem.strip_prefix("Test")
        && rest
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    {
        return true;
    }
    false
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitSettings {
    #[serde(default = "default_true")]
    pub auto_fetch: bool,
    #[serde(default)]
    pub fetch_mode: GitFetchMode,
    #[serde(default)]
    pub push_strategy: GitPushStrategy,
    #[serde(default = "default_auto_fetch_minutes")]
    pub auto_fetch_interval_minutes: u32,
    #[serde(default = "default_true")]
    pub prune_on_fetch: bool,
}

fn default_auto_fetch_minutes() -> u32 {
    15
}

fn default_true() -> bool {
    true
}

impl Default for GitSettings {
    fn default() -> Self {
        Self {
            auto_fetch: true,
            fetch_mode: GitFetchMode::Manual,
            push_strategy: GitPushStrategy::Rebase,
            auto_fetch_interval_minutes: default_auto_fetch_minutes(),
            prune_on_fetch: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiCommitSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub api_url: String,
    #[serde(default)]
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_credential_ref: Option<String>,
    #[serde(default = "default_ai_prompt")]
    pub prompt: String,
}

fn default_ai_prompt() -> String {
    "根据下一次提交将包含的文件和代码变更，生成一条简洁准确的 Git 提交信息。使用 Conventional Commits 格式，使用中文，只返回提交信息，不要 Markdown。".to_string()
}

impl Default for AiCommitSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            api_url: String::new(),
            model: String::new(),
            api_key_credential_ref: None,
            prompt: default_ai_prompt(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NavigationSettings {
    #[serde(default)]
    pub last_content_view: LastContentView,
    #[serde(default)]
    pub workspace_tab: WorkspaceTabPreference,
    #[serde(default)]
    pub repository_tab: RepositoryTabPreference,
}

impl Default for NavigationSettings {
    fn default() -> Self {
        Self {
            last_content_view: LastContentView::Workspace,
            workspace_tab: WorkspaceTabPreference::Overview,
            repository_tab: RepositoryTabPreference::Overview,
        }
    }
}

/// 100% 兼容原 Electron `settings/app-settings.json` schemaVersion 3（自动保留未知字段并忽略已移除的 codeAnalysis / mcp）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub general: GeneralSettings,
    #[serde(default)]
    pub appearance: AppearanceSettings,
    #[serde(default)]
    pub diff: DiffSettings,
    #[serde(default)]
    pub repository_file_browsing: BTreeMap<String, RepositoryFileBrowsingPreference>,
    #[serde(default)]
    pub git: GitSettings,
    #[serde(default)]
    pub ai: AiCommitSettings,
    #[serde(default)]
    pub navigation: NavigationSettings,
    #[serde(default = "now_rfc3339")]
    pub updated_at: String,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

fn default_schema_version() -> u32 {
    APP_SETTINGS_SCHEMA_VERSION
}

fn now_rfc3339() -> String {
    Utc::now().to_rfc3339()
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            schema_version: APP_SETTINGS_SCHEMA_VERSION,
            general: GeneralSettings::default(),
            appearance: AppearanceSettings::default(),
            diff: DiffSettings::default(),
            repository_file_browsing: BTreeMap::new(),
            git: GitSettings::default(),
            ai: AiCommitSettings::default(),
            navigation: NavigationSettings::default(),
            updated_at: now_rfc3339(),
            extra: BTreeMap::new(),
        }
    }
}

impl AppSettings {
    /// 规范化数值边界，确保写入 `app-settings.json` 后仍可通过原 Electron 客户端校验
    pub fn normalize(&mut self) {
        self.diff.commit_panel_height = self
            .diff
            .commit_panel_height
            .clamp(MIN_DIFF_COMMIT_PANEL_HEIGHT, MAX_DIFF_COMMIT_PANEL_HEIGHT);
        self.diff.commit_detail_width = self
            .diff
            .commit_detail_width
            .clamp(MIN_DIFF_COMMIT_DETAIL_WIDTH, MAX_DIFF_COMMIT_DETAIL_WIDTH);
        self.appearance.ui_color = self
            .appearance
            .ui_color
            .take()
            .filter(|c| is_valid_hex_color(c))
            .map(|c| c.to_ascii_lowercase());
        self.appearance.background_color = self
            .appearance
            .background_color
            .take()
            .filter(|c| is_valid_hex_color(c))
            .map(|c| c.to_ascii_lowercase());
        if self.diff.context_lines == 0 {
            self.diff.context_lines = default_context_lines();
        }
        if self.git.auto_fetch_interval_minutes == 0 {
            self.git.auto_fetch_interval_minutes = default_auto_fetch_minutes();
        }
    }
}

fn is_valid_hex_color(value: &str) -> bool {
    value.len() == 7
        && value.starts_with('#')
        && value.bytes().skip(1).all(|b| b.is_ascii_hexdigit())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExternalToolKind {
    VsCode,
    Cursor,
    IntelliJIdea,
    SublimeText,
    Windsurf,
    Trae,
    Zed,
    VisualStudio,
    RustRover,
    NotepadPlusPlus,
    WindowsTerminal,
    PowerShell7,
    PowerShell,
    Cmd,
    GitBash,
    Explorer,
}

impl ExternalToolKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::VsCode => "VS Code",
            Self::Cursor => "Cursor",
            Self::IntelliJIdea => "IntelliJ IDEA",
            Self::SublimeText => "Sublime Text",
            Self::Windsurf => "Windsurf",
            Self::Trae => "Trae",
            Self::Zed => "Zed",
            Self::VisualStudio => "Visual Studio",
            Self::RustRover => "RustRover",
            Self::NotepadPlusPlus => "Notepad++",
            Self::WindowsTerminal => "Windows Terminal",
            Self::PowerShell7 => "PowerShell 7 (pwsh)",
            Self::PowerShell => "Windows PowerShell",
            Self::Cmd => "命令提示符 (cmd)",
            Self::GitBash => "Git Bash",
            Self::Explorer => "File Explorer",
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::WindowsTerminal
                | Self::PowerShell7
                | Self::PowerShell
                | Self::Cmd
                | Self::GitBash
        )
    }

    pub fn is_editor(self) -> bool {
        !self.is_terminal() && self != Self::Explorer
    }
}

pub const WINDOW_STATE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowState {
    #[serde(default = "default_window_state_version")]
    pub schema_version: u32,
    pub bounds: WindowBounds,
    #[serde(default)]
    pub maximized: bool,
    #[serde(default = "now_rfc3339")]
    pub updated_at: String,
}

fn default_window_state_version() -> u32 {
    WINDOW_STATE_SCHEMA_VERSION
}

impl AppSettings {
    pub fn tapd_keyword_for_workspace(&self, workspace_id: &str) -> String {
        self.extra
            .get("tapdKeywords")
            .and_then(|v| v.as_object())
            .and_then(|map| map.get(workspace_id))
            .and_then(|v| v.as_str())
            .map(normalize_tapd_keyword)
            .unwrap_or_default()
    }

    pub fn set_tapd_keyword_for_workspace(&mut self, workspace_id: &str, keyword: &str) {
        let normalized = normalize_tapd_keyword(keyword);
        let entry = self
            .extra
            .entry("tapdKeywords".to_string())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        if !entry.is_object() {
            *entry = serde_json::Value::Object(serde_json::Map::new());
        }
        if let Some(map) = entry.as_object_mut() {
            if normalized.is_empty() {
                map.remove(workspace_id);
            } else {
                map.insert(
                    workspace_id.to_string(),
                    serde_json::Value::String(normalized),
                );
            }
        }
    }

    pub fn changed_repositories_only_for_workspace(&self, workspace_id: &str) -> bool {
        if workspace_id.trim().is_empty() {
            return false;
        }
        self.extra
            .get("sidebarChangedRepositoriesOnly")
            .and_then(|v| v.as_object())
            .and_then(|map| map.get(workspace_id))
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }

    pub fn set_changed_repositories_only_for_workspace(
        &mut self,
        workspace_id: &str,
        enabled: bool,
    ) {
        if workspace_id.trim().is_empty() {
            return;
        }
        let entry = self
            .extra
            .entry("sidebarChangedRepositoriesOnly".to_string())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        if !entry.is_object() {
            *entry = serde_json::Value::Object(serde_json::Map::new());
        }
        if let Some(map) = entry.as_object_mut() {
            if enabled {
                map.insert(workspace_id.to_string(), serde_json::Value::Bool(true));
            } else {
                map.remove(workspace_id);
            }
        }
    }
}

pub fn normalize_tapd_keyword(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 对齐原版 `tapdKeywordPreferences.ts`：在提交消息标题下一行幂等附加 TAPD 关键字
pub fn apply_tapd_keyword_to_commit_message(message: &str, keyword: &str) -> String {
    let normalized_kw = normalize_tapd_keyword(keyword);
    if normalized_kw.is_empty() {
        return message.to_string();
    }
    let normalized_msg = message.trim();
    if normalized_msg.is_empty() {
        return message.to_string();
    }
    let lines: Vec<&str> = normalized_msg.lines().collect();
    if lines.iter().any(|l| l.trim() == normalized_kw) {
        return normalized_msg.to_string();
    }
    if lines.len() == 1 {
        format!("{}\n{}", lines[0], normalized_kw)
    } else {
        let mut out = Vec::with_capacity(lines.len() + 1);
        out.push(lines[0]);
        out.push(normalized_kw.as_str());
        out.extend_from_slice(&lines[1..]);
        out.join("\n")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpdateDistributionKind {
    Installed,
    Portable,
    #[default]
    Development,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpdatePhase {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Verifying,
    Launching,
    Error,
}

pub const MIN_MAIN_WINDOW_WIDTH: u32 = 1_060;
pub const MIN_MAIN_WINDOW_HEIGHT: u32 = 720;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplicationUpdateState {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub distribution: UpdateDistributionKind,
    pub phase: UpdatePhase,
    pub release_url: Option<String>,
    pub published_at: Option<String>,
    pub release_notes: Option<String>,
    #[serde(default)]
    pub update_available: bool,
    #[serde(default)]
    pub install_supported: bool,
    #[serde(default)]
    pub downloaded_bytes: u64,
    #[serde(default)]
    pub total_bytes: Option<u64>,
    pub download_progress_pct: Option<u8>,
    pub last_checked_at: Option<String>,
    pub prompt_pending: bool,
    pub remembered_versions: Vec<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_electron_app_settings_v3_json() {
        let raw = r##"{
            "schemaVersion": 3,
            "general": {
                "restoreLastView": true,
                "defaultTerminalKind": "windows-terminal",
                "closeBehavior": "tray"
            },
            "appearance": {
                "theme": "light",
                "uiColor": "#3B82F6",
                "backgroundColor": null
            },
            "diff": {
                "fileView": "tree",
                "layout": "split",
                "wrap": true,
                "treeDirectoriesCollapsed": true,
                "commitPanelHeight": 240,
                "commitDetailWidth": 640
            },
            "repositoryFileBrowsing": {
                "repo_1": {
                    "fileView": "list",
                    "treeDirectoriesCollapsed": false
                }
            },
            "git": {
                "autoFetch": false,
                "fetchMode": "startup",
                "pushStrategy": "rebase"
            },
            "ai": {
                "enabled": true,
                "apiUrl": "https://api.openai.com/v1/chat/completions",
                "model": "gpt-4o-mini",
                "apiKeyCredentialRef": "settings_ai_api_key_abc123",
                "prompt": "中文提交"
            },
            "navigation": {
                "lastContentView": "repository",
                "workspaceTab": "repositories",
                "repositoryTab": "changes"
            },
            "updatedAt": "2026-12-20T08:00:00.000Z"
        }"##;

        let mut settings: AppSettings = serde_json::from_str(raw).expect("parse v3 settings");
        settings.normalize();
        assert_eq!(settings.schema_version, 3);
        assert_eq!(settings.general.close_behavior, AppCloseBehavior::Tray);
        assert_eq!(
            settings.general.default_terminal_kind,
            Some(ExternalTerminalKind::WindowsTerminal)
        );
        assert_eq!(settings.appearance.theme, ThemePolarity::Light);
        assert_eq!(settings.appearance.ui_color.as_deref(), Some("#3b82f6"));
        assert_eq!(settings.appearance.background_color, None);
        assert_eq!(settings.diff.file_view, DiffFileView::Tree);
        assert_eq!(settings.diff.layout, DiffDisplayPreference::Split);
        assert!(settings.diff.wrap);
        assert_eq!(settings.diff.commit_panel_height, 240);
        assert_eq!(settings.diff.commit_detail_width, 640);
        assert_eq!(settings.diff.context_lines, 3);
        assert_eq!(settings.repository_file_browsing.len(), 1);
        assert!(!settings.git.auto_fetch);
        assert_eq!(settings.git.fetch_mode, GitFetchMode::Startup);
        assert_eq!(settings.git.push_strategy, GitPushStrategy::Rebase);
        assert!(settings.git.prune_on_fetch);
        assert_eq!(
            settings.ai.api_key_credential_ref.as_deref(),
            Some("settings_ai_api_key_abc123")
        );
        assert_eq!(
            settings.navigation.last_content_view,
            LastContentView::Repository
        );

        let serialized = serde_json::to_value(&settings).expect("serialize settings");
        assert_eq!(serialized["schemaVersion"], 3);
        assert_eq!(serialized["diff"]["layout"], "split");
        assert_eq!(serialized["git"]["pushStrategy"], "rebase");
        assert_eq!(
            serialized["appearance"]["backgroundColor"],
            serde_json::Value::Null
        );
        assert_eq!(
            serialized["repositoryFileBrowsing"]["repo_1"]["fileView"],
            "list"
        );
    }

    #[test]
    fn tolerates_missing_historical_fields_in_settings() {
        let minimal = r##"{
            "schemaVersion": 3,
            "appearance": { "theme": "dark" },
            "diff": { "layout": "unified" },
            "git": { "fetchMode": "manual" },
            "updatedAt": "2026-12-01T00:00:00Z"
        }"##;
        let settings: AppSettings = serde_json::from_str(minimal).expect("parse minimal v3");
        assert!(settings.general.restore_last_view);
        assert_eq!(settings.general.close_behavior, AppCloseBehavior::Quit);
        assert_eq!(settings.diff.file_view, DiffFileView::List);
        assert_eq!(settings.diff.commit_panel_height, 180);
        assert!(settings.git.auto_fetch);
        assert_eq!(settings.git.push_strategy, GitPushStrategy::Rebase);
        assert_eq!(
            settings.navigation.last_content_view,
            LastContentView::Workspace
        );
    }

    #[test]
    fn applies_tapd_keyword_idempotently_after_first_line() {
        assert_eq!(
            apply_tapd_keyword_to_commit_message("feat(ui): 优化布局", "--story=1001"),
            "feat(ui): 优化布局\n--story=1001"
        );
        assert_eq!(
            apply_tapd_keyword_to_commit_message("feat(ui): 优化布局\n补充说明", "--story=1001"),
            "feat(ui): 优化布局\n--story=1001\n补充说明"
        );
        assert_eq!(
            apply_tapd_keyword_to_commit_message(
                "feat(ui): 优化布局\n--story=1001\n补充说明",
                " --story=1001 "
            ),
            "feat(ui): 优化布局\n--story=1001\n补充说明"
        );
    }

    #[test]
    fn detects_multi_language_test_paths_without_false_positives() {
        assert!(is_test_change_path(
            "fai-app-sc/src/test/java/ScCutDefTest.java"
        ));
        assert!(is_test_change_path(
            "fai-comm-util-sc/src/test/java/fai/comm/util/config/ScAiEditAgentCoreTest.java"
        ));
        assert!(is_test_change_path("src/service/UserServiceTest.java"));
        assert!(is_test_change_path("src/service/TestUserService.java"));
        assert!(is_test_change_path("apps/web/src/App.test.tsx"));
        assert!(is_test_change_path("apps/web/src/App.spec.ts"));
        assert!(is_test_change_path("crates/core/tests/integration.rs"));
        assert!(is_test_change_path("pkg/auth/handler_test.go"));
        assert!(is_test_change_path("scripts/test_runner.py"));

        assert!(!is_test_change_path(
            "fai-app-sc/src/main/java/fai/app/ScCutDef.java"
        ));
        assert!(!is_test_change_path("src/main/java/ContestManager.java"));
        assert!(!is_test_change_path("src/utils/latest.ts"));
        assert!(!is_test_change_path("src/domain/attestation.rs"));
        assert!(!is_test_change_path("src/Testament.java"));
    }
}
