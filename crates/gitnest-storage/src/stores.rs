use crate::atomic_json::AtomicJsonStore;
use crate::dpapi::CredentialVault;
use crate::registry::{DataRegistry, DiagnosticLogger};
use chrono::Utc;
use gitnest_core::{
    AppSettings, GitNestError, OperationState, RepositoryGroup, RepositoryStatusSnapshot,
    RepositoryTarget, Result, WORKSPACE_CATALOG_SCHEMA_VERSION, WORKSPACE_SCHEMA_VERSION,
    Workspace, WorkspaceCatalog, WorkspaceOperation, WorkspaceRepository, WorkspaceRoot,
    WorkspaceScanIssue, WorkspaceWorktree,
};
use serde::{Deserialize, Serialize};
use std::path::Path;
use uuid::Uuid;

const AI_CREDENTIAL_PREFIX: &str = "settings_ai_api_key_";
const MAX_STORED_OPERATIONS: usize = 80;
const SNAPSHOT_ENVELOPE_SCHEMA_VERSION: u32 = 1;
const OPERATION_ENVELOPE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SnapshotEnvelope {
    #[serde(default = "default_one")]
    schema_version: u32,
    workspace_id: String,
    snapshots: Vec<RepositoryStatusSnapshot>,
    updated_at: String,
}

fn default_one() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredOperationEntry {
    id: String,
    kind: String,
    scope: String,
    #[serde(default)]
    background: bool,
    target_ids: Vec<String>,
    state: OperationState,
    progress: f32,
    succeeded: usize,
    failed: usize,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    started_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OperationEnvelope {
    #[serde(default = "default_one")]
    schema_version: u32,
    workspace_id: String,
    operations: Vec<StoredOperationEntry>,
    updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyWorkspaceEntryV1 {
    path: String,
    canonical_path: String,
    #[serde(default)]
    excludes: Vec<String>,
    #[serde(default)]
    groups: Vec<RepositoryGroup>,
    #[serde(default)]
    scan_issues: Vec<WorkspaceScanIssue>,
    #[serde(default)]
    last_scanned_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyWorkspaceDocV1 {
    id: String,
    name: String,
    #[serde(default)]
    entries: Vec<LegacyWorkspaceEntryV1>,
    #[serde(default)]
    repositories: Vec<WorkspaceRepository>,
    #[serde(default)]
    worktrees: Vec<WorkspaceWorktree>,
    #[serde(default)]
    selected_target: Option<RepositoryTarget>,
    updated_at: String,
}

#[derive(Debug, Clone)]
pub struct GitNestStorage {
    registry: DataRegistry,
    logger: DiagnosticLogger,
    vault: CredentialVault,
}

impl GitNestStorage {
    pub fn open_default() -> Result<Self> {
        let registry = DataRegistry::resolve_default()?;
        Ok(Self::from_registry(registry))
    }

    pub fn from_registry(registry: DataRegistry) -> Self {
        let logger = DiagnosticLogger::new(registry.diagnostic_log.clone());
        let vault = CredentialVault::new(registry.credential_vault_dir.clone());
        Self {
            registry,
            logger,
            vault,
        }
    }

    pub fn registry(&self) -> &DataRegistry {
        &self.registry
    }

    pub fn logger(&self) -> &DiagnosticLogger {
        &self.logger
    }

    pub fn vault(&self) -> &CredentialVault {
        &self.vault
    }

    /// 加载或自动升级既有 `%APPDATA%` 的多 Workspace 目录与激活工作区（兼容 Catalog v1/v2/v3 与 Workspace v0/v1/v2）
    pub fn load_or_init_workspaces(&self) -> Result<(WorkspaceCatalog, Workspace)> {
        let catalog_store = AtomicJsonStore::new(&self.registry.workspace_catalog);
        if let Some(mut catalog) = catalog_store.read_optional::<WorkspaceCatalog>()? {
            if !(1..=WORKSPACE_CATALOG_SCHEMA_VERSION).contains(&catalog.schema_version) {
                return Err(GitNestError::Storage(format!(
                    "不支持的 Workspace catalog schemaVersion: {}，已阻止覆盖写入",
                    catalog.schema_version
                )));
            }
            let needs_catalog_upgrade = catalog.schema_version != WORKSPACE_CATALOG_SCHEMA_VERSION;
            catalog.schema_version = WORKSPACE_CATALOG_SCHEMA_VERSION;

            let active_id = catalog.active_workspace_id.clone();
            if let Some(ws) = self.load_workspace(&active_id)? {
                if needs_catalog_upgrade {
                    let _ = self.save_catalog(&catalog);
                }
                return Ok((catalog, ws));
            }
            for candidate in catalog.workspaces.clone() {
                if let Some(ws) = self.load_workspace(&candidate.id)? {
                    catalog.active_workspace_id = ws.id.clone();
                    let _ = self.save_catalog(&catalog);
                    return Ok((catalog, ws));
                }
            }
            return Err(GitNestError::Storage(format!(
                "Workspace catalog 引用了不存在的工作区文档 ({active_id})，已阻止覆盖原目录"
            )));
        }

        // 兼容旧版单文件 `default.workspace.json`
        if let Some(legacy_ws) = read_workspace_flexible(&self.registry.legacy_default_workspace)? {
            let catalog = WorkspaceCatalog {
                schema_version: WORKSPACE_CATALOG_SCHEMA_VERSION,
                active_workspace_id: legacy_ws.id.clone(),
                workspaces: vec![legacy_ws.summary()],
                updated_at: Utc::now().to_rfc3339(),
            };
            self.save_workspace(&legacy_ws)?;
            self.save_catalog(&catalog)?;
            return Ok((catalog, legacy_ws));
        }

        let default_ws = Workspace::empty("default", "GitNest Workspace");
        let catalog = WorkspaceCatalog {
            schema_version: WORKSPACE_CATALOG_SCHEMA_VERSION,
            active_workspace_id: default_ws.id.clone(),
            workspaces: vec![default_ws.summary()],
            updated_at: Utc::now().to_rfc3339(),
        };
        self.save_workspace(&default_ws)?;
        self.save_catalog(&catalog)?;
        Ok((catalog, default_ws))
    }

    pub fn save_catalog(&self, catalog: &WorkspaceCatalog) -> Result<()> {
        AtomicJsonStore::new(&self.registry.workspace_catalog).write_atomic(catalog)
    }

    pub fn load_workspace(&self, workspace_id: &str) -> Result<Option<Workspace>> {
        let path = self.registry.workspace_file(workspace_id)?;
        if let Some(ws) = read_workspace_flexible(&path)? {
            return Ok(Some(ws));
        }
        let alt_path = self
            .registry
            .workspace_documents_dir
            .join(format!("{workspace_id}.json"));
        if let Some(ws) = read_workspace_flexible(&alt_path)? {
            return Ok(Some(ws));
        }
        if workspace_id == "default" {
            return read_workspace_flexible(&self.registry.legacy_default_workspace);
        }
        Ok(None)
    }

    pub fn save_workspace(&self, workspace: &Workspace) -> Result<()> {
        let path = self.registry.workspace_file(&workspace.id)?;
        AtomicJsonStore::new(path).write_atomic(workspace)
    }

    pub fn delete_workspace_files(&self, workspace_id: &str) -> Result<()> {
        AtomicJsonStore::new(self.registry.workspace_file(workspace_id)?).delete_if_exists()?;
        AtomicJsonStore::new(self.registry.snapshot_file(workspace_id)?).delete_if_exists()?;
        AtomicJsonStore::new(self.registry.operations_file(workspace_id)?).delete_if_exists()?;
        Ok(())
    }

    pub fn load_snapshots(&self, workspace_id: &str) -> Vec<RepositoryStatusSnapshot> {
        let mut paths = Vec::new();
        if let Ok(primary) = self.registry.snapshot_file(workspace_id) {
            paths.push(primary);
        }
        if workspace_id == "default" {
            paths.push(self.registry.legacy_default_snapshots.clone());
        }
        for path in paths {
            let store = AtomicJsonStore::new(&path).with_max_bytes(128 * 1024 * 1024);
            if let Ok(Some(env)) = store.read_optional::<SnapshotEnvelope>()
                && env.workspace_id == workspace_id
            {
                return env.snapshots;
            }
            if let Ok(Some(list)) = store.read_optional::<Vec<RepositoryStatusSnapshot>>() {
                return list;
            }
        }
        Vec::new()
    }

    pub fn save_snapshots(
        &self,
        workspace_id: &str,
        snapshots: &[RepositoryStatusSnapshot],
    ) -> Result<()> {
        let path = self.registry.snapshot_file(workspace_id)?;
        let envelope = SnapshotEnvelope {
            schema_version: SNAPSHOT_ENVELOPE_SCHEMA_VERSION,
            workspace_id: workspace_id.to_string(),
            snapshots: snapshots.to_vec(),
            updated_at: Utc::now().to_rfc3339(),
        };
        AtomicJsonStore::new(path)
            .with_max_bytes(128 * 1024 * 1024)
            .write_atomic(&envelope)
    }

    pub fn load_operations(&self, workspace_id: &str) -> Vec<WorkspaceOperation> {
        let mut paths = Vec::new();
        if let Ok(primary) = self.registry.operations_file(workspace_id) {
            paths.push(primary);
        }
        if workspace_id == "default" {
            paths.push(self.registry.legacy_default_operations.clone());
        }
        let mut ops = Vec::new();
        for path in paths {
            let store = AtomicJsonStore::new(&path);
            if let Ok(Some(env)) = store.read_optional::<OperationEnvelope>() {
                if env.workspace_id == workspace_id {
                    ops = env.operations.into_iter().map(from_stored_op).collect();
                    break;
                }
            } else if let Ok(Some(list)) = store.read_optional::<Vec<WorkspaceOperation>>() {
                ops = list;
                break;
            }
        }
        for op in &mut ops {
            if op.state.is_active() {
                op.state = OperationState::Interrupted;
                op.message = "上次会话退出时该操作未完成".into();
            }
        }
        ops
    }

    pub fn save_operations(
        &self,
        workspace_id: &str,
        operations: &[WorkspaceOperation],
    ) -> Result<()> {
        let path = self.registry.operations_file(workspace_id)?;
        let retained: Vec<StoredOperationEntry> = operations
            .iter()
            .filter(|op| !op.background)
            .take(MAX_STORED_OPERATIONS)
            .map(to_stored_op)
            .collect();
        let envelope = OperationEnvelope {
            schema_version: OPERATION_ENVELOPE_SCHEMA_VERSION,
            workspace_id: workspace_id.to_string(),
            operations: retained,
            updated_at: Utc::now().to_rfc3339(),
        };
        AtomicJsonStore::new(path).write_atomic(&envelope)
    }

    /// 区分「文件缺失」与「文件损坏/版本不兼容」，避免覆盖既有 `app-settings.json`
    pub fn load_settings_checked(&self) -> (AppSettings, Option<String>) {
        match AtomicJsonStore::new(&self.registry.app_settings).read_optional::<AppSettings>() {
            Ok(Some(mut settings)) => {
                settings.normalize();
                (settings, None)
            }
            Ok(None) => (AppSettings::default(), None),
            Err(err) => {
                let msg = format!("设置文件解析失败，已进入只读保护模式以避免覆盖原文件: {err}");
                self.logger.warn("settings.load_blocked", &msg);
                (AppSettings::default(), Some(msg))
            }
        }
    }

    pub fn load_settings(&self) -> AppSettings {
        self.load_settings_checked().0
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<()> {
        let mut normalized = settings.clone();
        normalized.normalize();
        AtomicJsonStore::new(&self.registry.app_settings).write_atomic(&normalized)
    }

    /// 使用兼容 Electron 的 `settings_ai_api_key_<uuid>` 引用写入 DPAPI 保险箱，并在保存失败时回滚
    pub fn save_ai_api_key(&self, api_key: &str, settings: &mut AppSettings) -> Result<()> {
        let old_ref = settings.ai.api_key_credential_ref.clone();
        let trimmed = api_key.trim();
        if trimmed.is_empty() {
            settings.ai.api_key_credential_ref = None;
            self.save_settings(settings)?;
            if let Some(old) = old_ref {
                let _ = self.vault.delete_secret(&old);
            }
            return Ok(());
        }

        let new_ref = format!("{AI_CREDENTIAL_PREFIX}{}", Uuid::new_v4().simple());
        self.vault.save_secret(&new_ref, trimmed)?;
        settings.ai.api_key_credential_ref = Some(new_ref.clone());
        if let Err(err) = self.save_settings(settings) {
            settings.ai.api_key_credential_ref = old_ref;
            let _ = self.vault.delete_secret(&new_ref);
            return Err(err);
        }
        if let Some(old) = old_ref
            && old != new_ref
        {
            let _ = self.vault.delete_secret(&old);
        }
        Ok(())
    }

    pub fn read_ai_api_key(&self, settings: &AppSettings) -> Option<String> {
        let key_ref = settings.ai.api_key_credential_ref.as_deref()?;
        self.vault.read_secret(key_ref).ok().flatten()
    }

    /// 1:1 对应旧版 `settings:read-ai-api-key`：校验并返回字符长度与可选明文（不吞掉 DPAPI 损坏错误）
    pub fn read_ai_api_key_checked(
        &self,
        settings: &AppSettings,
        reveal: bool,
    ) -> Result<(usize, Option<String>)> {
        let Some(key_ref) = settings.ai.api_key_credential_ref.as_deref() else {
            return Ok((0, None));
        };
        let Some(secret) = self.vault.read_secret(key_ref)? else {
            return Ok((0, None));
        };
        let len = secret.chars().count();
        Ok((len, reveal.then_some(secret)))
    }

    /// 1:1 对应旧版 `settings:clear-ai-api-key`：删除 DPAPI 密文并清空 `api_key_credential_ref`
    pub fn clear_ai_api_key(&self, settings: &mut AppSettings) -> Result<()> {
        self.save_ai_api_key("", settings)
    }

    /// 兼容原版 `settings/window-state.json`（含 v0 扁平字段迁移）
    pub fn load_window_state(&self) -> Option<gitnest_core::WindowState> {
        let raw = AtomicJsonStore::new(&self.registry.window_state)
            .read_optional::<serde_json::Value>()
            .ok()??;
        let ver = raw
            .get("schemaVersion")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(1);
        let parsed = if ver == 0 {
            let x = raw.get("x")?.as_i64()? as i32;
            let y = raw.get("y")?.as_i64()? as i32;
            let width = raw.get("width")?.as_u64()? as u32;
            let height = raw.get("height")?.as_u64()? as u32;
            let maximized = raw
                .get("maximized")
                .or_else(|| raw.get("isMaximized"))
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            gitnest_core::WindowState {
                schema_version: gitnest_core::WINDOW_STATE_SCHEMA_VERSION,
                bounds: gitnest_core::WindowBounds {
                    x,
                    y,
                    width,
                    height,
                },
                maximized,
                updated_at: Utc::now().to_rfc3339(),
            }
        } else {
            serde_json::from_value::<gitnest_core::WindowState>(raw).ok()?
        };
        if parsed.bounds.width < 400
            || parsed.bounds.height < 300
            || parsed.bounds.width > 32_768
            || parsed.bounds.height > 32_768
        {
            return None;
        }
        Some(parsed)
    }

    pub fn save_window_state(&self, state: &gitnest_core::WindowState) -> Result<()> {
        AtomicJsonStore::new(&self.registry.window_state).write_atomic(state)
    }
}

fn read_workspace_flexible(path: &Path) -> Result<Option<Workspace>> {
    let store = AtomicJsonStore::new(path);
    let Some(raw_val) = store.read_optional::<serde_json::Value>()? else {
        return Ok(None);
    };
    let ver = raw_val
        .get("schemaVersion")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(2) as u32;
    if ver == WORKSPACE_SCHEMA_VERSION {
        let ws: Workspace = serde_json::from_value(raw_val)
            .map_err(|e| GitNestError::Storage(format!("解析 Workspace JSON 失败: {e}")))?;
        return Ok(Some(ws));
    }
    if ver <= 1 && raw_val.get("entries").is_some() {
        let legacy: LegacyWorkspaceDocV1 = serde_json::from_value(raw_val)
            .map_err(|e| GitNestError::Storage(format!("解析旧版 Workspace JSON 失败: {e}")))?;
        return Ok(Some(migrate_legacy_workspace_v1(legacy)));
    }
    let mut ws: Workspace = serde_json::from_value(raw_val)
        .map_err(|e| GitNestError::Storage(format!("迁移 Workspace JSON 失败: {e}")))?;
    ws.schema_version = WORKSPACE_SCHEMA_VERSION;
    Ok(Some(ws))
}

fn migrate_legacy_workspace_v1(doc: LegacyWorkspaceDocV1) -> Workspace {
    let mut entries = doc.entries.into_iter();
    let first = entries.next();
    let mut groups = Vec::new();
    let mut scan_issues = Vec::new();
    let mut additional_roots = Vec::new();

    let (path, canonical_path, excludes, last_scanned_at) = if let Some(primary) = first {
        groups.extend(primary.groups);
        scan_issues.extend(primary.scan_issues);
        (
            Some(primary.path),
            Some(primary.canonical_path),
            primary.excludes,
            primary.last_scanned_at,
        )
    } else {
        (None, None, Vec::new(), None)
    };

    for extra in entries {
        groups.extend(extra.groups);
        scan_issues.extend(extra.scan_issues);
        additional_roots.push(WorkspaceRoot {
            path: extra.path,
            canonical_path: extra.canonical_path,
            excludes: extra.excludes,
        });
    }

    Workspace {
        schema_version: WORKSPACE_SCHEMA_VERSION,
        id: doc.id,
        name: doc.name,
        path,
        canonical_path,
        excludes,
        additional_roots,
        groups,
        scan_issues,
        last_scanned_at,
        repositories: doc.repositories,
        worktrees: doc.worktrees,
        selected_target: doc.selected_target,
        updated_at: doc.updated_at,
    }
}

fn to_stored_op(op: &WorkspaceOperation) -> StoredOperationEntry {
    StoredOperationEntry {
        id: op.id.clone(),
        kind: op.kind.clone(),
        scope: op.scope.clone(),
        background: op.background,
        target_ids: op.target_ids.clone(),
        state: op.state,
        progress: (f32::from(op.progress) / 100.0).clamp(0.0, 1.0),
        succeeded: op.succeeded,
        failed: op.failed,
        message: op.message.clone(),
        started_at: op.started_at.clone(),
        finished_at: op.finished_at.clone(),
    }
}

fn from_stored_op(op: StoredOperationEntry) -> WorkspaceOperation {
    let pct = if op.progress <= 1.0 {
        (op.progress * 100.0).round()
    } else {
        op.progress
    }
    .clamp(0.0, 100.0) as u8;
    WorkspaceOperation {
        id: op.id,
        kind: op.kind,
        scope: op.scope,
        background: op.background,
        target_ids: op.target_ids,
        state: op.state,
        progress: pct,
        succeeded: op.succeeded,
        failed: op.failed,
        message: op.message,
        started_at: op.started_at,
        finished_at: op.finished_at,
        retry_command: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_storage(label: &str) -> (std::path::PathBuf, GitNestStorage) {
        let root = std::env::temp_dir().join(format!("gitnest-storage-{label}-{}", Uuid::new_v4()));
        let reg = DataRegistry::from_root(root.clone()).expect("build temp registry");
        (root, GitNestStorage::from_registry(reg))
    }

    #[test]
    fn atomic_json_store_replaces_existing_without_leaving_tmp_files() {
        let (root, storage) = temp_storage("atomic");
        let path = storage.registry().workspace_catalog.clone();
        let store = AtomicJsonStore::new(&path);
        let c1 = WorkspaceCatalog::default();
        store.write_atomic(&c1).expect("first write");
        let mut c2 = c1.clone();
        c2.active_workspace_id = "second".into();
        store.write_atomic(&c2).expect("second write");
        let read: WorkspaceCatalog = store.read_optional().expect("read").expect("some");
        assert_eq!(read.active_workspace_id, "second");
        let names: Vec<String> = fs::read_dir(path.parent().expect("parent"))
            .expect("readdir")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["catalog.json".to_string()]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn refuses_to_overwrite_invalid_catalog_and_flags_corrupted_settings() {
        let (root, storage) = temp_storage("guard");
        fs::create_dir_all(storage.registry().workspace_catalog.parent().expect("p"))
            .expect("mkdir ws");
        fs::write(&storage.registry().workspace_catalog, "{ broken").expect("write broken");
        assert!(storage.load_or_init_workspaces().is_err());
        assert_eq!(
            fs::read_to_string(&storage.registry().workspace_catalog).expect("read"),
            "{ broken"
        );

        fs::create_dir_all(storage.registry().app_settings.parent().expect("p"))
            .expect("mkdir settings");
        fs::write(&storage.registry().app_settings, "{ invalid").expect("write bad settings");
        let (_cfg, blocked) = storage.load_settings_checked();
        assert!(blocked.is_some());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn migrates_legacy_catalog_v2_and_workspace_v1_entries() {
        let (root, storage) = temp_storage("legacy-v1");
        fs::create_dir_all(&storage.registry().workspace_documents_dir).expect("mkdir items");
        fs::write(
            &storage.registry().workspace_catalog,
            r#"{"schemaVersion":2,"activeWorkspaceId":"default","workspaces":[{"id":"default","name":"Legacy WS","updatedAt":"2026-10-01T00:00:00Z"}],"updatedAt":"2026-10-01T00:00:00Z"}"#,
        )
        .expect("write cat v2");
        fs::write(
            storage.registry().workspace_file("default").expect("ws file"),
            r#"{"schemaVersion":1,"id":"default","name":"Legacy WS","entries":[{"id":"e1","kind":"workspace-directory","displayName":"Code","path":"E:\\code","canonicalPath":"e:/code","excludes":[],"order":0,"groups":[],"scanIssues":[],"lastScannedAt":"2026-10-01T00:00:00Z"}],"repositories":[],"worktrees":[],"updatedAt":"2026-10-01T00:00:00Z"}"#,
        )
        .expect("write ws v1");
        let (cat, ws) = storage.load_or_init_workspaces().expect("migrate legacy");
        assert_eq!(cat.schema_version, WORKSPACE_CATALOG_SCHEMA_VERSION);
        assert_eq!(ws.schema_version, WORKSPACE_SCHEMA_VERSION);
        assert_eq!(ws.path.as_deref(), Some("E:\\code"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn saves_and_rotates_ai_api_key_with_electron_compatible_ref() {
        let (root, storage) = temp_storage("apikey");
        let mut settings = AppSettings::default();
        storage
            .save_ai_api_key("sk-first-secret-1234", &mut settings)
            .expect("save key 1");
        let ref1 = settings
            .ai
            .api_key_credential_ref
            .clone()
            .expect("ref1 assigned");
        assert!(ref1.starts_with(AI_CREDENTIAL_PREFIX));
        assert_eq!(
            storage.read_ai_api_key(&settings).as_deref(),
            Some("sk-first-secret-1234")
        );

        storage
            .save_ai_api_key("sk-second-secret-5678", &mut settings)
            .expect("save key 2");
        let ref2 = settings
            .ai
            .api_key_credential_ref
            .clone()
            .expect("ref2 assigned");
        assert_ne!(ref1, ref2);
        assert_eq!(storage.vault().read_secret(&ref1).expect("read old"), None);
        assert_eq!(
            storage.read_ai_api_key(&settings).as_deref(),
            Some("sk-second-secret-5678")
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn roundtrips_and_migrates_window_state_v0_and_v1() {
        let (root, storage) = temp_storage("winstate");
        let legacy_v0 =
            r#"{"schemaVersion":0,"x":120,"y":80,"width":1400,"height":900,"isMaximized":true}"#;
        fs::create_dir_all(storage.registry().window_state.parent().expect("p")).expect("mkdir");
        fs::write(&storage.registry().window_state, legacy_v0).expect("write v0");
        let loaded = storage.load_window_state().expect("load migrated v0");
        assert_eq!(loaded.bounds.x, 120);
        assert_eq!(loaded.bounds.width, 1400);
        assert!(loaded.maximized);

        storage.save_window_state(&loaded).expect("save v1");
        let reloaded = storage.load_window_state().expect("reload v1");
        assert_eq!(reloaded.bounds, loaded.bounds);
        assert_eq!(reloaded.maximized, loaded.maximized);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn stores_operations_in_envelope_with_normalized_progress() {
        let (root, storage) = temp_storage("ops");
        let op = WorkspaceOperation {
            id: "op_1".into(),
            kind: "fetch".into(),
            scope: "workspace".into(),
            background: false,
            target_ids: vec!["wt_1".into()],
            state: OperationState::Running,
            progress: 45,
            succeeded: 1,
            failed: 0,
            message: "执行中".into(),
            started_at: Some("2026-12-23T00:00:00Z".into()),
            finished_at: None,
            retry_command: None,
        };
        storage.save_operations("default", &[op]).expect("save ops");
        let raw = fs::read_to_string(storage.registry().operations_file("default").expect("p"))
            .expect("read raw");
        let val: serde_json::Value = serde_json::from_str(&raw).expect("parse json");
        assert_eq!(val["schemaVersion"], 1);
        assert_eq!(val["workspaceId"], "default");
        assert!((val["operations"][0]["progress"].as_f64().unwrap() - 0.45).abs() < 0.01);

        let loaded = storage.load_operations("default");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].progress, 45);
        assert_eq!(loaded[0].state, OperationState::Interrupted);
        let _ = fs::remove_dir_all(&root);
    }

    #[::core::prelude::v1::test]
    fn read_ai_api_key_checked_and_clear_never_store_plaintext_in_app_settings() {
        let (root, storage) = temp_storage("apikey-checked");
        let mut settings = AppSettings::default();
        storage
            .save_ai_api_key("sk-dpapi-only-8888", &mut settings)
            .expect("save key");
        let raw_json = fs::read_to_string(&storage.registry().app_settings).expect("read json");
        assert!(!raw_json.contains("sk-dpapi-only-8888"));
        assert_eq!(
            storage
                .read_ai_api_key_checked(&settings, false)
                .expect("len only"),
            (18, None)
        );
        assert_eq!(
            storage
                .read_ai_api_key_checked(&settings, true)
                .expect("reveal"),
            (18, Some("sk-dpapi-only-8888".into()))
        );
        storage
            .clear_ai_api_key(&mut settings)
            .expect("clear ai key");
        assert!(settings.ai.api_key_credential_ref.is_none());
        assert_eq!(
            storage
                .read_ai_api_key_checked(&settings, true)
                .expect("cleared"),
            (0, None)
        );
        let _ = fs::remove_dir_all(&root);
    }
}
