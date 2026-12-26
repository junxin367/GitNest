use chrono::Utc;
use gitnest_core::{GitNestError, Result};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const MAX_LOG_BYTES: u64 = 3 * 1024 * 1024;

/// 与原 Electron (`%APPDATA%\GitNest` 及开发态 `%APPDATA%\@gitnest\desktop`) 完全一致的数据目录注册表，
/// 自动探测并无损迁移历史已打开的工作区、仓库、快照、设置与 DPAPI 凭据。
#[derive(Debug, Clone)]
pub struct DataRegistry {
    pub root: PathBuf,
    pub diagnostic_log: PathBuf,
    pub app_settings: PathBuf,
    pub window_state: PathBuf,
    pub workspace_catalog: PathBuf,
    pub workspace_documents_dir: PathBuf,
    pub legacy_default_workspace: PathBuf,
    pub repository_snapshots_dir: PathBuf,
    pub legacy_default_snapshots: PathBuf,
    pub workspace_operations_dir: PathBuf,
    pub legacy_default_operations: PathBuf,
    pub credential_vault_dir: PathBuf,
    pub update_state: PathBuf,
    pub update_downloads_dir: PathBuf,
}

impl DataRegistry {
    pub fn resolve_default() -> Result<Self> {
        if let Ok(custom) = std::env::var("GITNEST_USER_DATA_DIR") {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                return Self::from_root(PathBuf::from(trimmed));
            }
        }

        let roaming = dirs::config_dir()
            .or_else(dirs::data_dir)
            .ok_or_else(|| GitNestError::Storage("无法定位系统用户数据目录 (%APPDATA%)".into()))?;
        let primary_root = roaming.join("GitNest");

        let mut candidates = vec![
            primary_root.clone(),
            roaming.join("@gitnest").join("desktop"),
            roaming.join("io.gitnest.desktop"),
            roaming.join("gitnest-desktop"),
        ];
        if let Some(local) = dirs::data_local_dir() {
            candidates.push(local.join("GitNest"));
            candidates.push(local.join("@gitnest").join("desktop"));
            candidates.push(local.join("Programs").join("GitNest"));
        }

        let primary_score = score_user_data_root(&primary_root);
        let best_alt = candidates
            .into_iter()
            .filter(|p| !paths_equivalent(p, &primary_root))
            .map(|p| {
                let s = score_user_data_root(&p);
                let mtime = catalog_modified_time(&p);
                (p, s, mtime)
            })
            .filter(|(_, score, _)| *score > 0)
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| a.2.cmp(&b.2)));

        if let Some((donor_root, donor_score, _)) = best_alt {
            // 当 `%APPDATA%\GitNest` 尚未配置有效历史项目（例如首次运行仅生成了空默认工作区），
            // 自动从原 Electron `@gitnest/desktop` 目录无损同步全部历史工作区、快照、操作与凭据
            if primary_score == 0 && donor_score > 0 {
                match sync_historical_data_dir(&donor_root, &primary_root) {
                    Ok(()) => {
                        let reg = Self::from_root(primary_root)?;
                        DiagnosticLogger::new(reg.diagnostic_log.clone()).info(
                            "storage.migrated_historical_userdata",
                            &format!("已从历史目录恢复用户数据: {}", donor_root.display()),
                        );
                        return Ok(reg);
                    }
                    Err(_) => {
                        return Self::from_root(donor_root);
                    }
                }
            }
            // 若原 Electron 开发目录包含明显更新且更完整的仓库数据，而主目录无该数据，也可直接挂载历史源目录
            if donor_score > primary_score
                && catalog_modified_time(&donor_root) > catalog_modified_time(&primary_root)
            {
                return Self::from_root(donor_root);
            }
        }

        Self::from_root(primary_root)
    }

    pub fn from_root(root: PathBuf) -> Result<Self> {
        let reg = Self {
            diagnostic_log: root.join("logs").join("gitnest.log"),
            app_settings: root.join("settings").join("app-settings.json"),
            window_state: root.join("settings").join("window-state.json"),
            workspace_catalog: root.join("workspaces").join("catalog.json"),
            workspace_documents_dir: root.join("workspaces").join("items"),
            legacy_default_workspace: root.join("workspaces").join("default.workspace.json"),
            repository_snapshots_dir: root
                .join("cache")
                .join("repository-snapshots")
                .join("items"),
            legacy_default_snapshots: root
                .join("cache")
                .join("repository-snapshots")
                .join("default.snapshots.json"),
            workspace_operations_dir: root.join("operations").join("items"),
            legacy_default_operations: root.join("operations").join("default.operations.json"),
            credential_vault_dir: root.join("accounts").join("credentials"),
            update_state: root.join("updates").join("update-state.json"),
            update_downloads_dir: root.join("updates").join("downloads"),
            root,
        };

        for p in [
            &reg.diagnostic_log,
            &reg.app_settings,
            &reg.window_state,
            &reg.workspace_catalog,
            &reg.workspace_documents_dir,
            &reg.repository_snapshots_dir,
            &reg.workspace_operations_dir,
            &reg.credential_vault_dir,
            &reg.update_state,
            &reg.update_downloads_dir,
        ] {
            if !p.starts_with(&reg.root) {
                return Err(GitNestError::Storage(format!(
                    "数据注册路径越界: {}",
                    p.display()
                )));
            }
        }
        Ok(reg)
    }

    pub fn workspace_file(&self, workspace_id: &str) -> Result<PathBuf> {
        validate_safe_id(workspace_id)?;
        Ok(self
            .workspace_documents_dir
            .join(format!("{workspace_id}.workspace.json")))
    }

    pub fn snapshot_file(&self, workspace_id: &str) -> Result<PathBuf> {
        validate_safe_id(workspace_id)?;
        Ok(self
            .repository_snapshots_dir
            .join(format!("{workspace_id}.snapshots.json")))
    }

    pub fn operations_file(&self, workspace_id: &str) -> Result<PathBuf> {
        validate_safe_id(workspace_id)?;
        Ok(self
            .workspace_operations_dir
            .join(format!("{workspace_id}.operations.json")))
    }
}

fn paths_equivalent(a: &Path, b: &Path) -> bool {
    a.to_string_lossy()
        .replace('\\', "/")
        .eq_ignore_ascii_case(&b.to_string_lossy().replace('\\', "/"))
}

fn catalog_modified_time(root: &Path) -> SystemTime {
    fs::metadata(root.join("workspaces").join("catalog.json"))
        .or_else(|_| fs::metadata(root.join("workspaces").join("default.workspace.json")))
        .and_then(|m| m.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

/// 评估候选 userData 目录中真实配置的历史项目丰富度；未配置空默认工作区得分为 0
pub fn score_user_data_root(root: &Path) -> usize {
    if !root.is_dir() {
        return 0;
    }
    let mut configured_workspaces = 0usize;
    let mut total_repos = 0usize;
    let mut total_worktrees = 0usize;

    let items_dir = root.join("workspaces").join("items");
    if let Ok(entries) = fs::read_dir(&items_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "json") {
                let (cfg, repos, wts) = inspect_workspace_json_richness(&path);
                if cfg {
                    configured_workspaces += 1;
                }
                total_repos += repos;
                total_worktrees += wts;
            }
        }
    }

    let legacy_default = root.join("workspaces").join("default.workspace.json");
    if legacy_default.is_file() {
        let (cfg, repos, wts) = inspect_workspace_json_richness(&legacy_default);
        if cfg {
            configured_workspaces += 1;
        }
        total_repos += repos;
        total_worktrees += wts;
    }

    let catalog_count = fs::read_to_string(root.join("workspaces").join("catalog.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|v| v.get("workspaces")?.as_array().map(Vec::len))
        .unwrap_or(0);

    if configured_workspaces == 0 && total_repos == 0 && catalog_count <= 1 {
        return 0;
    }
    10_000 + total_repos * 100 + total_worktrees * 10 + configured_workspaces * 25 + catalog_count
}

fn inspect_workspace_json_richness(path: &Path) -> (bool, usize, usize) {
    let Ok(raw) = fs::read_to_string(path) else {
        return (false, 0, 0);
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return (false, 0, 0);
    };
    let has_path = val
        .get("path")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|s| !s.trim().is_empty());
    let has_roots = val
        .get("additionalRoots")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|a| !a.is_empty());
    let has_legacy_entries = val
        .get("entries")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|a| !a.is_empty());
    let repos = val
        .get("repositories")
        .and_then(serde_json::Value::as_array)
        .map_or(0, Vec::len);
    let wts = val
        .get("worktrees")
        .and_then(serde_json::Value::as_array)
        .map_or(0, Vec::len);
    let configured = has_path || has_roots || has_legacy_entries || repos > 0 || wts > 0;
    (configured, repos, wts)
}

fn sync_historical_data_dir(donor_root: &Path, target_root: &Path) -> Result<()> {
    for sub in ["workspaces", "settings", "cache", "operations", "accounts"] {
        let src = donor_root.join(sub);
        if src.is_dir() {
            copy_dir_recursive(&src, &target_root.join(sub))?;
        }
    }
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else if file_type.is_file() {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

pub fn validate_safe_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 160
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(GitNestError::Storage(format!("非法存储标识符: {id}")));
    }
    Ok(())
}

pub fn validate_credential_ref(credential_ref: &str) -> Result<()> {
    if credential_ref.is_empty()
        || credential_ref.len() > 512
        || !credential_ref
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(GitNestError::Storage(format!(
            "非法凭据引用标识符: {credential_ref}"
        )));
    }
    Ok(())
}

/// 3 MiB 有界脱敏轮转诊断日志
#[derive(Debug, Clone)]
pub struct DiagnosticLogger {
    log_path: PathBuf,
    redacted_prefixes: Vec<String>,
}

impl DiagnosticLogger {
    pub fn new(log_path: PathBuf) -> Self {
        let mut redacted_prefixes = Vec::new();
        if let Some(home) = dirs::home_dir() {
            redacted_prefixes.push(home.to_string_lossy().into_owned());
        }
        Self {
            log_path,
            redacted_prefixes,
        }
    }

    pub fn info(&self, event: &str, detail: &str) {
        self.write_entry("INFO", event, detail);
    }

    pub fn warn(&self, event: &str, detail: &str) {
        self.write_entry("WARN", event, detail);
    }

    fn write_entry(&self, level: &str, event: &str, detail: &str) {
        let Some(parent) = self.log_path.parent() else {
            return;
        };
        let _ = fs::create_dir_all(parent);
        self.rotate_if_needed();

        let mut sanitized = detail.to_string();
        for prefix in &self.redacted_prefixes {
            if !prefix.is_empty() {
                sanitized = sanitized.replace(prefix, "<USER_HOME>");
            }
        }
        sanitized = redact_secrets(&sanitized);
        let line = format!(
            "[{}] [{}] {}: {}\n",
            Utc::now().to_rfc3339(),
            level,
            event,
            sanitized
        );
        if let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log_path)
        {
            let _ = file.write_all(line.as_bytes());
        }
    }

    fn rotate_if_needed(&self) {
        if let Ok(meta) = fs::metadata(&self.log_path)
            && meta.len() >= MAX_LOG_BYTES
        {
            let backup: PathBuf = self.log_path.with_extension("log.1");
            let _ = fs::remove_file(&backup);
            let _ = fs::rename(&self.log_path, backup);
        }
    }
}

pub fn ensure_parent_dir(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    Ok(())
}

fn redact_secrets(input: &str) -> String {
    let mut out = input.to_string();
    for marker in ["Bearer ", "bearer ", "apiKey=", "api_key="] {
        while let Some(pos) = out.find(marker) {
            let start = pos + marker.len();
            if out[start..].starts_with("<REDACTED>") {
                break;
            }
            let end = out[start..]
                .find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '"' | '\'' | '&'))
                .map_or(out.len(), |rel| start + rel);
            if end == start {
                break;
            }
            out.replace_range(start..end, "<REDACTED>");
        }
    }
    let mut cursor = 0;
    while let Some(rel) = out[cursor..].find("sk-") {
        let pos = cursor + rel;
        let start = pos + 3;
        let end = out[start..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .map_or(out.len(), |r| start + r);
        if end - start >= 8 {
            out.replace_range(pos..end, "sk-<REDACTED>");
            cursor = pos + "sk-<REDACTED>".len();
        } else {
            cursor = start;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logger_redacts_secrets_and_rotates_at_3_mib() {
        let temp = std::env::temp_dir().join(format!("gitnest-log-test-{}", uuid::Uuid::new_v4()));
        let log_path = temp.join("gitnest.log");
        let logger = DiagnosticLogger::new(log_path.clone());

        logger.info(
            "auth",
            "Bearer secret-tok-123 sk-proj_1234567890 apiKey=abcxyz",
        );
        let first = fs::read_to_string(&log_path).expect("read log");
        assert!(!first.contains("secret-tok-123"));
        assert!(!first.contains("sk-proj_1234567890"));
        assert!(!first.contains("abcxyz"));
        assert!(first.contains("<REDACTED>"));

        let padding = vec![b'x'; MAX_LOG_BYTES as usize + 128];
        fs::write(&log_path, &padding).expect("write oversized log");
        logger.warn("rotate", "trigger rotation");
        let backup = log_path.with_extension("log.1");
        assert!(backup.exists(), "log.1 backup should be created");
        let current = fs::read_to_string(&log_path).expect("read rotated log");
        assert!(current.contains("trigger rotation"));

        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn scores_empty_default_workspace_as_zero_and_populated_root_positive() {
        let empty_dir =
            std::env::temp_dir().join(format!("gitnest-score-empty-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(empty_dir.join("workspaces").join("items")).expect("mkdir");
        fs::write(
            empty_dir.join("workspaces").join("catalog.json"),
            r#"{"schemaVersion":3,"activeWorkspaceId":"default","workspaces":[{"id":"default","name":"GitNest Workspace","updatedAt":"2026-12-22T00:00:00Z"}],"updatedAt":"2026-12-22T00:00:00Z"}"#,
        )
        .expect("write cat");
        fs::write(
            empty_dir
                .join("workspaces")
                .join("items")
                .join("default.workspace.json"),
            r#"{"schemaVersion":2,"id":"default","name":"GitNest Workspace","excludes":[],"groups":[],"scanIssues":[],"repositories":[],"worktrees":[],"updatedAt":"2026-12-22T00:00:00Z"}"#,
        )
        .expect("write empty ws");
        assert_eq!(score_user_data_root(&empty_dir), 0);

        let pop_dir =
            std::env::temp_dir().join(format!("gitnest-score-pop-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(pop_dir.join("workspaces").join("items")).expect("mkdir pop");
        fs::write(
            pop_dir
                .join("workspaces")
                .join("items")
                .join("default.workspace.json"),
            r#"{"schemaVersion":2,"id":"default","name":"My Projects","path":"E:\\code","canonicalPath":"e:/code","excludes":[],"groups":[],"scanIssues":[],"repositories":[],"worktrees":[],"updatedAt":"2026-12-22T00:00:00Z"}"#,
        )
        .expect("write pop ws");
        assert!(score_user_data_root(&pop_dir) >= 10_000);

        let _ = fs::remove_dir_all(&empty_dir);
        let _ = fs::remove_dir_all(&pop_dir);
    }

    #[test]
    fn resolves_update_state_and_downloads_under_data_root() {
        let root = std::env::temp_dir().join(format!("gitnest-reg-upd-{}", uuid::Uuid::new_v4()));
        let reg = DataRegistry::from_root(root.clone()).expect("from_root");
        assert_eq!(
            reg.update_state,
            root.join("updates").join("update-state.json")
        );
        assert_eq!(
            reg.update_downloads_dir,
            root.join("updates").join("downloads")
        );
    }
}
