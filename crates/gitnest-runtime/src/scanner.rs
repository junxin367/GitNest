use chrono::Utc;
use gitnest_core::{
    DEFAULT_WORKSPACE_EXCLUDES, RepositoryGroup, RepositoryTarget, Result, Workspace,
    WorkspaceRepository, WorkspaceScanIssue, WorkspaceScanIssueCode, WorkspaceWorktree,
    deterministic_id, normalize_path_identity,
};
use gitnest_git::GitCliAdapter;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

const MAX_SCAN_DEPTH: usize = 5;

#[derive(Debug, Clone, Default)]
pub struct WorkspaceScanner {
    git: GitCliAdapter,
}

impl WorkspaceScanner {
    pub fn new(git: GitCliAdapter) -> Self {
        Self { git }
    }

    /// 扫描 Workspace 下全部根目录与附加目录，自动发现所有 Git 仓库与关联 Worktrees 并按父目录智能分组
    pub async fn rescan_workspace(&self, workspace: &mut Workspace) -> Result<()> {
        let roots = workspace.roots();
        let previous_collapsed: HashMap<String, bool> = workspace
            .groups
            .iter()
            .map(|g| (g.id.clone(), g.collapsed))
            .collect();

        let mut candidate_dirs = Vec::new();
        let mut issues = Vec::new();
        let mut visited_dirs = HashSet::new();

        for root in &roots {
            let root_path = PathBuf::from(&root.path);
            if !root_path.exists() {
                issues.push(WorkspaceScanIssue {
                    path: root.path.clone(),
                    code: WorkspaceScanIssueCode::DirectoryUnavailable,
                    message: "目录不存在或已被移除".into(),
                });
                continue;
            }
            let mut excludes: HashSet<String> = DEFAULT_WORKSPACE_EXCLUDES
                .iter()
                .map(|s| (*s).to_ascii_lowercase())
                .collect();
            for ex in &root.excludes {
                excludes.insert(ex.to_ascii_lowercase());
            }
            collect_git_candidates(
                &root_path,
                0,
                &excludes,
                &mut visited_dirs,
                &mut candidate_dirs,
                &mut issues,
            );
        }

        let mut repositories_by_common: BTreeMap<String, WorkspaceRepository> = BTreeMap::new();
        let mut worktrees_by_id: BTreeMap<String, WorkspaceWorktree> = BTreeMap::new();

        for dir in candidate_dirs {
            match self.git.probe_repository(&dir).await {
                Ok(discovered) => {
                    repositories_by_common
                        .entry(discovered.repository.canonical_common_dir.clone())
                        .or_insert(discovered.repository);
                    for wt in discovered.worktrees {
                        worktrees_by_id.entry(wt.id.clone()).or_insert(wt);
                    }
                }
                Err(err) => {
                    issues.push(WorkspaceScanIssue {
                        path: dir.to_string_lossy().into_owned(),
                        code: WorkspaceScanIssueCode::RepositoryUnavailable,
                        message: err.to_string(),
                    });
                }
            }
        }

        let repositories: Vec<WorkspaceRepository> = repositories_by_common.into_values().collect();
        let worktrees: Vec<WorkspaceWorktree> = worktrees_by_id.into_values().collect();
        let groups = assemble_directory_groups(&roots, &worktrees, &previous_collapsed);

        workspace.repositories = repositories;
        workspace.worktrees = worktrees;
        workspace.groups = groups;
        workspace.scan_issues = issues;
        workspace.last_scanned_at = Some(Utc::now().to_rfc3339());
        workspace.updated_at = Utc::now().to_rfc3339();
        if workspace.selected_target.is_none()
            || workspace
                .selected_target
                .as_ref()
                .is_some_and(|t| workspace.find_worktree(&t.worktree_id).is_none())
        {
            workspace.selected_target = workspace.default_target();
        }
        Ok(())
    }
}

fn collect_git_candidates(
    dir: &Path,
    depth: usize,
    excludes: &HashSet<String>,
    visited: &mut HashSet<String>,
    candidates: &mut Vec<PathBuf>,
    issues: &mut Vec<WorkspaceScanIssue>,
) {
    let identity = normalize_path_identity(dir);
    if !visited.insert(identity) {
        issues.push(WorkspaceScanIssue {
            path: dir.to_string_lossy().into_owned(),
            code: WorkspaceScanIssueCode::SymlinkLoopSkipped,
            message: "检测到重复或符号链接循环路径，已跳过".into(),
        });
        return;
    }

    if dir.join(".git").exists() {
        candidates.push(dir.to_path_buf());
    }

    if depth >= MAX_SCAN_DEPTH {
        return;
    }

    let entries = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(err) => {
            if err.kind() == std::io::ErrorKind::PermissionDenied {
                issues.push(WorkspaceScanIssue {
                    path: dir.to_string_lossy().into_owned(),
                    code: WorkspaceScanIssueCode::PermissionDenied,
                    message: "目录访问权限不足".into(),
                });
            }
            return;
        }
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') || excludes.contains(&name.to_ascii_lowercase()) {
            continue;
        }
        if path.is_dir() {
            collect_git_candidates(&path, depth + 1, excludes, visited, candidates, issues);
        }
    }
}

fn assemble_directory_groups(
    roots: &[gitnest_core::WorkspaceRoot],
    worktrees: &[WorkspaceWorktree],
    previous_collapsed: &HashMap<String, bool>,
) -> Vec<RepositoryGroup> {
    let mut grouped: BTreeMap<String, (String, Vec<RepositoryTarget>)> = BTreeMap::new();

    for wt in worktrees {
        if wt.is_bare {
            continue;
        }
        let wt_path = Path::new(&wt.path);
        let group_name = infer_group_name(roots, wt_path);
        let group_id = deterministic_id("grp", &group_name.to_ascii_lowercase());
        grouped
            .entry(group_id)
            .or_insert_with(|| (group_name, Vec::new()))
            .1
            .push(RepositoryTarget::new(&wt.repository_id, &wt.id));
    }

    grouped
        .into_iter()
        .map(|(id, (name, targets))| RepositoryGroup {
            collapsed: previous_collapsed.get(&id).copied().unwrap_or(false),
            id,
            name,
            targets,
        })
        .collect()
}

fn infer_group_name(roots: &[gitnest_core::WorkspaceRoot], wt_path: &Path) -> String {
    let wt_canon = normalize_path_identity(wt_path);
    for root in roots {
        if wt_canon == root.canonical_path {
            return Path::new(&root.path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "根目录仓库".into());
        }
        let prefix = format!("{}/", root.canonical_path);
        if let Some(rel) = wt_canon.strip_prefix(&prefix) {
            if let Some((sub_group, _rest)) = rel.split_once('/') {
                return sub_group.to_string();
            }
            return Path::new(&root.path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "默认分组".into());
        }
    }
    wt_path
        .parent()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "关联工作树".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_revisited_directories_without_infinite_recursion() {
        let temp = std::env::temp_dir().join(format!("gitnest-scan-test-{}", uuid::Uuid::new_v4()));
        let sub = temp.join("repo-a");
        fs::create_dir_all(sub.join(".git")).expect("create fake .git");
        let excludes = HashSet::new();
        let mut visited = HashSet::new();
        let mut candidates = Vec::new();
        let mut issues = Vec::new();

        collect_git_candidates(&temp, 0, &excludes, &mut visited, &mut candidates, &mut issues);
        assert_eq!(candidates.len(), 1);
        assert!(issues.is_empty());

        collect_git_candidates(&temp, 0, &excludes, &mut visited, &mut candidates, &mut issues);
        assert_eq!(candidates.len(), 1);
        assert!(
            issues
                .iter()
                .any(|i| i.code == WorkspaceScanIssueCode::SymlinkLoopSkipped)
        );
        let _ = fs::remove_dir_all(&temp);
    }
}
