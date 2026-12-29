use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;

pub const WORKSPACE_SCHEMA_VERSION: u32 = 2;
pub const WORKSPACE_CATALOG_SCHEMA_VERSION: u32 = 3;

pub const DEFAULT_WORKSPACE_EXCLUDES: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    "release",
    ".next",
    ".turbo",
    ".pnpm-store",
    "vendor",
];

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryTarget {
    pub repository_id: String,
    pub worktree_id: String,
}

impl RepositoryTarget {
    pub fn new(repository_id: impl Into<String>, worktree_id: impl Into<String>) -> Self {
        Self {
            repository_id: repository_id.into(),
            worktree_id: worktree_id.into(),
        }
    }

    pub fn key(&self) -> String {
        format!("{}:{}", self.repository_id, self.worktree_id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceRepository {
    pub id: String,
    pub name: String,
    pub common_dir: String,
    pub canonical_common_dir: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary_worktree_id: Option<String>,
    pub worktree_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceWorktree {
    pub id: String,
    pub repository_id: String,
    pub name: String,
    pub path: String,
    pub canonical_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git_dir: Option<String>,
    pub head: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub is_primary: bool,
    pub is_bare: bool,
    pub is_detached: bool,
    pub is_locked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lock_reason: Option<String>,
    pub is_prunable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prune_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WorkspaceScanIssueCode {
    DirectoryUnavailable,
    PermissionDenied,
    RepositoryUnavailable,
    OutsideRootLinkSkipped,
    SymlinkLoopSkipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceScanIssue {
    pub path: String,
    pub code: WorkspaceScanIssueCode,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryGroup {
    pub id: String,
    pub name: String,
    pub targets: Vec<RepositoryTarget>,
    #[serde(default)]
    pub collapsed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceRoot {
    pub path: String,
    pub canonical_path: String,
    #[serde(default)]
    pub excludes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    #[serde(default)]
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canonical_path: Option<String>,
    #[serde(default)]
    pub excludes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additional_roots: Vec<WorkspaceRoot>,
    #[serde(default)]
    pub groups: Vec<RepositoryGroup>,
    #[serde(default)]
    pub scan_issues: Vec<WorkspaceScanIssue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_scanned_at: Option<String>,
    #[serde(default)]
    pub repositories: Vec<WorkspaceRepository>,
    #[serde(default)]
    pub worktrees: Vec<WorkspaceWorktree>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_target: Option<RepositoryTarget>,
    pub updated_at: String,
}

impl Workspace {
    pub fn empty(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            schema_version: WORKSPACE_SCHEMA_VERSION,
            id: id.into(),
            name: name.into(),
            path: None,
            canonical_path: None,
            excludes: Vec::new(),
            additional_roots: Vec::new(),
            groups: Vec::new(),
            scan_issues: Vec::new(),
            last_scanned_at: None,
            repositories: Vec::new(),
            worktrees: Vec::new(),
            selected_target: None,
            updated_at: Utc::now().to_rfc3339(),
        }
    }

    pub fn summary(&self) -> WorkspaceSummary {
        WorkspaceSummary {
            id: self.id.clone(),
            name: self.name.clone(),
            updated_at: self.updated_at.clone(),
        }
    }

    pub fn roots(&self) -> Vec<WorkspaceRoot> {
        let mut roots = Vec::new();
        let mut seen = HashSet::new();
        if let (Some(path), Some(canonical)) = (&self.path, &self.canonical_path) {
            seen.insert(canonical.clone());
            roots.push(WorkspaceRoot {
                path: path.clone(),
                canonical_path: canonical.clone(),
                excludes: self.excludes.clone(),
            });
        }
        for root in &self.additional_roots {
            if seen.insert(root.canonical_path.clone()) {
                roots.push(root.clone());
            }
        }
        roots
    }

    /// 1:1 对齐旧版 `workspace-targets.ts::listWorkspaceTargets`：
    /// 仅返回归属于当前 Workspace `groups`（即物理路径位于当前 Workspace `roots` 内）的目标；
    /// 仅在未配置 `roots` 且 `groups` 为空的纯内存测试夹具下回退至非 bare `worktrees`。
    pub fn targets(&self) -> Vec<RepositoryTarget> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for group in &self.groups {
            for target in &group.targets {
                if seen.insert(target.key()) {
                    out.push(target.clone());
                }
            }
        }
        if self.groups.is_empty() && self.path.is_none() && self.additional_roots.is_empty() {
            for wt in &self.worktrees {
                if wt.is_bare {
                    continue;
                }
                let target = RepositoryTarget::new(&wt.repository_id, &wt.id);
                if seen.insert(target.key()) {
                    out.push(target);
                }
            }
        }
        out
    }

    pub fn find_repository(&self, repo_id: &str) -> Option<&WorkspaceRepository> {
        self.repositories.iter().find(|r| r.id == repo_id)
    }

    pub fn find_worktree(&self, worktree_id: &str) -> Option<&WorkspaceWorktree> {
        self.worktrees.iter().find(|w| w.id == worktree_id)
    }

    pub fn default_target(&self) -> Option<RepositoryTarget> {
        let targets = self.targets();
        if let Some(sel) = &self.selected_target
            && targets.iter().any(|t| t.key() == sel.key())
        {
            return Some(sel.clone());
        }
        targets.into_iter().next()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSummary {
    pub id: String,
    pub name: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceCatalog {
    pub schema_version: u32,
    pub active_workspace_id: String,
    pub workspaces: Vec<WorkspaceSummary>,
    pub updated_at: String,
}

impl Default for WorkspaceCatalog {
    fn default() -> Self {
        let default_ws = Workspace::empty("default", "GitNest Workspace");
        Self {
            schema_version: WORKSPACE_CATALOG_SCHEMA_VERSION,
            active_workspace_id: default_ws.id.clone(),
            workspaces: vec![default_ws.summary()],
            updated_at: Utc::now().to_rfc3339(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WorktreeTypeFacet {
    Primary,
    Linked,
    Detached,
    Locked,
    Prunable,
    Bare,
}

impl WorktreeTypeFacet {
    pub fn label(self) -> &'static str {
        match self {
            Self::Primary => "主工作目录",
            Self::Linked => "已登记",
            Self::Detached => "游离 HEAD",
            Self::Locked => "已锁定",
            Self::Prunable => "可清理登记",
            Self::Bare => "裸仓库",
        }
    }
}

/// 快速过滤多仓库视图的五大高频维度
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorkspaceFacetFilter {
    #[default]
    All,
    Dirty,
    NeedsSync,
    Conflicted,
    LinkedWorktrees,
}

impl WorkspaceFacetFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Dirty => "有变更",
            Self::NeedsSync => "待同步",
            Self::Conflicted => "有冲突",
            Self::LinkedWorktrees => "多工作树",
        }
    }
}

/// Windows 大小写不敏感与 UNC 前缀清理的路径唯一标识
pub fn normalize_path_identity(path: &Path) -> String {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let raw = resolved.to_string_lossy();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    let unified = stripped.replace('\\', "/");
    let trimmed = unified.trim_end_matches('/');
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_string()
    }
}

/// 基于稳定规范化路径生成确定性短 ID
pub fn deterministic_id(prefix: &str, canonical_identity: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in canonical_identity.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{prefix}_{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_workspace_catalog_v3_and_workspace_v2() {
        let catalog_raw = r#"{
            "schemaVersion": 3,
            "activeWorkspaceId": "default",
            "workspaces": [
                {
                    "id": "default",
                    "name": "主工作区",
                    "updatedAt": "2026-12-20T08:00:00.000Z"
                }
            ],
            "updatedAt": "2026-12-20T08:00:00.000Z"
        }"#;
        let catalog: WorkspaceCatalog =
            serde_json::from_str(catalog_raw).expect("parse catalog v3");
        assert_eq!(catalog.schema_version, WORKSPACE_CATALOG_SCHEMA_VERSION);
        assert_eq!(catalog.active_workspace_id, "default");
        let cat_val = serde_json::to_value(&catalog).expect("serialize catalog");
        assert_eq!(cat_val["schemaVersion"], 3);
        assert_eq!(cat_val["workspaces"][0]["name"], "主工作区");

        let ws_raw = r#"{
            "schemaVersion": 2,
            "id": "default",
            "name": "主工作区",
            "path": "E:\\code\\demo",
            "canonicalPath": "e:/code/demo",
            "excludes": ["vendor"],
            "additionalRoots": [
                {
                    "path": "D:\\extra",
                    "canonicalPath": "d:/extra",
                    "excludes": []
                }
            ],
            "groups": [
                {
                    "id": "grp_1",
                    "name": "demo",
                    "targets": [{ "repositoryId": "repo_1", "worktreeId": "wt_1" }],
                    "collapsed": false
                }
            ],
            "scanIssues": [],
            "lastScannedAt": "2026-12-20T08:00:00.000Z",
            "repositories": [
                {
                    "id": "repo_1",
                    "name": "app",
                    "commonDir": "E:\\code\\demo\\app\\.git",
                    "canonicalCommonDir": "e:/code/demo/app/.git",
                    "primaryWorktreeId": "wt_1",
                    "worktreeIds": ["wt_1"]
                }
            ],
            "worktrees": [
                {
                    "id": "wt_1",
                    "repositoryId": "repo_1",
                    "name": "app",
                    "path": "E:\\code\\demo\\app",
                    "canonicalPath": "e:/code/demo/app",
                    "head": "abcdef123456",
                    "branch": "main",
                    "isPrimary": true,
                    "isBare": false,
                    "isDetached": false,
                    "isLocked": false,
                    "isPrunable": false
                }
            ],
            "selectedTarget": { "repositoryId": "repo_1", "worktreeId": "wt_1" },
            "updatedAt": "2026-12-20T08:00:00.000Z"
        }"#;
        let ws: Workspace = serde_json::from_str(ws_raw).expect("parse workspace v2");
        assert_eq!(ws.schema_version, WORKSPACE_SCHEMA_VERSION);
        assert_eq!(ws.roots().len(), 2);
        assert_eq!(ws.targets().len(), 1);
        let ws_val = serde_json::to_value(&ws).expect("serialize workspace");
        assert_eq!(ws_val["schemaVersion"], 2);
        assert_eq!(ws_val["additionalRoots"][0]["canonicalPath"], "d:/extra");
        assert_eq!(ws_val["worktrees"][0]["isPrimary"], true);
        assert!(ws_val["worktrees"][0].get("gitDir").is_none());
    }

    #[test]
    fn roundtrips_unconfigured_workspace_without_optional_fields() {
        let ws = Workspace::empty("ws_empty", "空工作区");
        let val = serde_json::to_value(&ws).expect("serialize empty ws");
        assert!(val.get("path").is_none());
        assert!(val.get("canonicalPath").is_none());
        assert!(val.get("additionalRoots").is_none());
        assert!(val.get("lastScannedAt").is_none());
        assert!(val.get("selectedTarget").is_none());
        let restored: Workspace = serde_json::from_value(val).expect("deserialize empty ws");
        assert_eq!(restored.id, "ws_empty");
    }
}
