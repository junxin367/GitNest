use chrono::Utc;
use gitnest_core::{
    DEFAULT_WORKSPACE_EXCLUDES, RepositoryGroup, RepositoryTarget, Result, Workspace,
    WorkspaceRepository, WorkspaceRoot, WorkspaceScanIssue, WorkspaceScanIssueCode,
    WorkspaceWorktree, deterministic_id, normalize_path_identity,
};
use gitnest_git::GitCliAdapter;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

const MAX_SCAN_DEPTH: usize = 5;
pub const DEFAULT_ROOT_REPOSITORY_GROUP_NAME: &str = "原/根仓库";
const LEGACY_ROOT_REPOSITORY_GROUP_NAME: &str = "根目录仓库";

#[derive(Debug, Clone, Default)]
pub struct WorkspaceScanner {
    git: GitCliAdapter,
}

#[derive(Debug)]
struct RootScanOutcome {
    root: WorkspaceRoot,
    offline: bool,
    candidates: Vec<PathBuf>,
    issues: Vec<WorkspaceScanIssue>,
}

impl WorkspaceScanner {
    pub fn new(git: GitCliAdapter) -> Self {
        Self { git }
    }

    /// 1:1 对齐 `workspace-assembler.ts`：
    /// - 单根目录顶层仓库默认分组固定命名为“原/根仓库”（多根目录按 `根名` / `根名 / 子目录` 区分）
    /// - 支持相对路径 `excludes` 过滤（移出 Workspace 的仓库重扫后持续排除）
    /// - 根目录离线（不存在或不可访问且本次扫描 0 仓库）时保留上次已发现的仓库、Worktrees 与分组拓扑并记录 `DirectoryUnavailable`
    pub async fn rescan_workspace(&self, workspace: &mut Workspace) -> Result<()> {
        let roots = workspace.roots();
        if roots.is_empty() {
            workspace.repositories.clear();
            workspace.worktrees.clear();
            workspace.groups.clear();
            workspace.scan_issues.clear();
            workspace.last_scanned_at = Some(Utc::now().to_rfc3339());
            workspace.updated_at = Utc::now().to_rfc3339();
            workspace.selected_target = None;
            return Ok(());
        }

        let previous = workspace.clone();
        let mut root_outcomes = Vec::with_capacity(roots.len());
        let mut visited_dirs = HashSet::new();

        for root in &roots {
            let root_path = PathBuf::from(&root.path);
            if !root_path.exists() {
                root_outcomes.push(RootScanOutcome {
                    root: root.clone(),
                    offline: true,
                    candidates: Vec::new(),
                    issues: vec![WorkspaceScanIssue {
                        path: root.path.clone(),
                        code: WorkspaceScanIssueCode::DirectoryUnavailable,
                        message: "Workspace 根目录不可用".into(),
                    }],
                });
                continue;
            }
            let default_excludes: HashSet<String> = DEFAULT_WORKSPACE_EXCLUDES
                .iter()
                .map(|s| (*s).to_ascii_lowercase())
                .collect();
            let mut candidates = Vec::new();
            let mut issues = Vec::new();
            collect_git_candidates_for_root(
                root,
                &root_path,
                0,
                &default_excludes,
                &mut visited_dirs,
                &mut candidates,
                &mut issues,
            );
            root_outcomes.push(RootScanOutcome {
                root: root.clone(),
                offline: false,
                candidates,
                issues,
            });
        }

        let mut repositories_by_id: BTreeMap<String, WorkspaceRepository> = BTreeMap::new();
        let mut worktrees_by_id: BTreeMap<String, WorkspaceWorktree> = BTreeMap::new();
        let mut discovered_by_root: HashMap<String, Vec<WorkspaceWorktree>> = HashMap::new();
        let mut all_issues: Vec<WorkspaceScanIssue> = Vec::new();

        for outcome in &mut root_outcomes {
            if outcome.offline {
                preserve_offline_root_topology(
                    &previous,
                    &outcome.root,
                    &roots,
                    &mut repositories_by_id,
                    &mut worktrees_by_id,
                );
                all_issues.extend(outcome.issues.iter().cloned());
                continue;
            }

            let mut root_wts = Vec::new();
            for dir in &outcome.candidates {
                if is_excluded_from_root(&outcome.root, dir) {
                    continue;
                }
                match self.git.probe_repository(dir).await {
                    Ok(discovered) => {
                        let repo_id = discovered.repository.id.clone();
                        let entry = repositories_by_id
                            .entry(repo_id)
                            .or_insert_with(|| discovered.repository.clone());
                        for wid in &discovered.repository.worktree_ids {
                            if !entry.worktree_ids.contains(wid) {
                                entry.worktree_ids.push(wid.clone());
                            }
                        }
                        if entry.primary_worktree_id.is_none() {
                            entry.primary_worktree_id =
                                discovered.repository.primary_worktree_id.clone();
                        }
                        for wt in discovered.worktrees {
                            let wt_path = Path::new(&wt.path);
                            if let Some(owner) = find_owning_root(&roots, wt_path)
                                && is_excluded_from_root(owner, wt_path)
                            {
                                continue;
                            }
                            if !wt.is_bare {
                                root_wts.push(wt.clone());
                            }
                            worktrees_by_id.entry(wt.id.clone()).or_insert(wt);
                        }
                    }
                    Err(err) => {
                        outcome.issues.push(WorkspaceScanIssue {
                            path: dir.to_string_lossy().into_owned(),
                            code: WorkspaceScanIssueCode::RepositoryUnavailable,
                            message: err.to_string(),
                        });
                    }
                }
            }
            all_issues.extend(outcome.issues.iter().cloned());
            discovered_by_root.insert(outcome.root.canonical_path.clone(), root_wts);
        }

        let groups = assemble_all_groups(
            &previous,
            &roots,
            &root_outcomes,
            &discovered_by_root,
            &worktrees_by_id,
        );

        let mut repositories: Vec<WorkspaceRepository> = repositories_by_id.into_values().collect();
        repositories.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        let mut worktrees: Vec<WorkspaceWorktree> = worktrees_by_id.into_values().collect();
        worktrees.sort_by(|a, b| a.path.to_lowercase().cmp(&b.path.to_lowercase()));

        let now = Utc::now().to_rfc3339();
        workspace.repositories = repositories;
        workspace.worktrees = worktrees;
        workspace.groups = groups;
        workspace.scan_issues = all_issues;
        workspace.last_scanned_at = Some(now.clone());
        workspace.updated_at = now;

        let available_keys: HashSet<String> =
            workspace.targets().into_iter().map(|t| t.key()).collect();
        let keep_selected = previous
            .selected_target
            .as_ref()
            .is_some_and(|sel| available_keys.contains(&sel.key()));
        workspace.selected_target = if keep_selected {
            previous.selected_target
        } else {
            workspace.default_target()
        };
        Ok(())
    }
}

pub fn normalize_exclude_rel_path(raw: &str) -> String {
    raw.trim()
        .split(['/', '\\'])
        .filter(|seg| !seg.is_empty() && *seg != ".")
        .collect::<Vec<_>>()
        .join("/")
        .to_ascii_lowercase()
}

pub fn relative_segments_under_root(
    root: &WorkspaceRoot,
    target_path: &Path,
) -> Option<Vec<String>> {
    let target_canon = normalize_path_identity(target_path);
    if target_canon == root.canonical_path {
        return Some(Vec::new());
    }
    let prefix = format!("{}/", root.canonical_path);
    let rel = target_canon.strip_prefix(&prefix)?;
    // Preserve original-case directory segment names from `target_path` when possible
    let seg_count = rel.split('/').filter(|s| !s.is_empty()).count();
    let comps: Vec<String> = target_path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    if comps.len() >= seg_count && seg_count > 0 {
        Some(comps[comps.len() - seg_count..].to_vec())
    } else {
        Some(
            rel.split('/')
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .collect(),
        )
    }
}

pub fn is_excluded_from_root(root: &WorkspaceRoot, target_path: &Path) -> bool {
    let Some(rel_segs) = relative_segments_under_root(root, target_path) else {
        return false;
    };
    let rel_lower = rel_segs.join("/").to_ascii_lowercase();
    root.excludes.iter().any(|ex| {
        let norm_ex = normalize_exclude_rel_path(ex);
        if norm_ex.is_empty() {
            return false;
        }
        if !norm_ex.contains('/') {
            rel_segs
                .iter()
                .any(|seg| seg.eq_ignore_ascii_case(&norm_ex))
        } else {
            rel_lower == norm_ex || rel_lower.starts_with(&format!("{norm_ex}/"))
        }
    })
}

pub fn find_owning_root<'a>(
    roots: &'a [WorkspaceRoot],
    target_path: &Path,
) -> Option<&'a WorkspaceRoot> {
    let target_canon = normalize_path_identity(target_path);
    roots
        .iter()
        .filter(|r| {
            target_canon == r.canonical_path
                || target_canon.starts_with(&format!("{}/", r.canonical_path))
        })
        .max_by_key(|r| r.canonical_path.len())
}

fn collect_git_candidates_for_root(
    root: &WorkspaceRoot,
    dir: &Path,
    depth: usize,
    default_excludes: &HashSet<String>,
    visited: &mut HashSet<String>,
    candidates: &mut Vec<PathBuf>,
    issues: &mut Vec<WorkspaceScanIssue>,
) {
    if is_excluded_from_root(root, dir) {
        return;
    }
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
        if name.starts_with('.')
            || default_excludes.contains(&name.to_ascii_lowercase())
            || is_excluded_from_root(root, &path)
        {
            continue;
        }
        if path.is_dir() {
            collect_git_candidates_for_root(
                root,
                &path,
                depth + 1,
                default_excludes,
                visited,
                candidates,
                issues,
            );
        }
    }
}

fn preserve_offline_root_topology(
    previous: &Workspace,
    root: &WorkspaceRoot,
    roots: &[WorkspaceRoot],
    repositories: &mut BTreeMap<String, WorkspaceRepository>,
    worktrees: &mut BTreeMap<String, WorkspaceWorktree>,
) {
    let preserved_groups = preserve_groups_for_offline_root(previous, root, roots);
    let target_keys: HashSet<String> = preserved_groups
        .iter()
        .flat_map(|g| g.targets.iter().map(RepositoryTarget::key))
        .collect();
    let repo_ids: HashSet<String> = previous
        .worktrees
        .iter()
        .filter(|wt| target_keys.contains(&RepositoryTarget::new(&wt.repository_id, &wt.id).key()))
        .map(|wt| wt.repository_id.clone())
        .collect();

    for repo in &previous.repositories {
        if repo_ids.contains(&repo.id) {
            let entry = repositories
                .entry(repo.id.clone())
                .or_insert_with(|| repo.clone());
            for wid in &repo.worktree_ids {
                if !entry.worktree_ids.contains(wid) {
                    entry.worktree_ids.push(wid.clone());
                }
            }
        }
    }
    for wt in &previous.worktrees {
        if repo_ids.contains(&wt.repository_id) {
            worktrees.entry(wt.id.clone()).or_insert_with(|| wt.clone());
        }
    }
}

fn preserve_groups_for_offline_root(
    previous: &Workspace,
    root: &WorkspaceRoot,
    roots: &[WorkspaceRoot],
) -> Vec<RepositoryGroup> {
    let wt_by_key: HashMap<String, &WorkspaceWorktree> = previous
        .worktrees
        .iter()
        .map(|wt| (RepositoryTarget::new(&wt.repository_id, &wt.id).key(), wt))
        .collect();

    previous
        .groups
        .iter()
        .filter_map(|group| {
            let kept: Vec<RepositoryTarget> = group
                .targets
                .iter()
                .filter(|t| {
                    let Some(wt) = wt_by_key.get(&t.key()) else {
                        return false;
                    };
                    let wt_path = Path::new(&wt.path);
                    let owner = find_owning_root(roots, wt_path).or_else(|| roots.first());
                    owner.is_some_and(|o| o.canonical_path == root.canonical_path)
                        && !is_excluded_from_root(root, wt_path)
                })
                .cloned()
                .collect();
            (!kept.is_empty()).then(|| RepositoryGroup {
                id: group.id.clone(),
                name: group.name.clone(),
                targets: kept,
                collapsed: group.collapsed,
            })
        })
        .collect()
}

fn assemble_all_groups(
    previous: &Workspace,
    roots: &[WorkspaceRoot],
    outcomes: &[RootScanOutcome],
    discovered_by_root: &HashMap<String, Vec<WorkspaceWorktree>>,
    all_worktrees: &BTreeMap<String, WorkspaceWorktree>,
) -> Vec<RepositoryGroup> {
    let prev_by_id: HashMap<String, &RepositoryGroup> =
        previous.groups.iter().map(|g| (g.id.clone(), g)).collect();
    let root_count = roots.len();
    let mut assigned_wt_ids = HashSet::new();
    let mut built_groups = Vec::new();

    for outcome in outcomes {
        if outcome.offline {
            let preserved = preserve_groups_for_offline_root(previous, &outcome.root, roots);
            for g in &preserved {
                for t in &g.targets {
                    assigned_wt_ids.insert(t.worktree_id.clone());
                }
            }
            built_groups.extend(preserved);
            continue;
        }
        let mut root_wts = discovered_by_root
            .get(&outcome.root.canonical_path)
            .cloned()
            .unwrap_or_default();
        // Include external linked worktrees whose repository primary belongs to this root
        for wt in all_worktrees.values() {
            if wt.is_bare || assigned_wt_ids.contains(&wt.id) {
                continue;
            }
            let owner = find_owning_root(roots, Path::new(&wt.path));
            let belongs_here = match owner {
                Some(o) => o.canonical_path == outcome.root.canonical_path,
                None => outcome.root.canonical_path == roots[0].canonical_path,
            };
            if belongs_here && !root_wts.iter().any(|x| x.id == wt.id) {
                root_wts.push(wt.clone());
            }
        }
        let created = create_groups_for_root(&outcome.root, &root_wts, &prev_by_id, root_count);
        for g in &created {
            for t in &g.targets {
                assigned_wt_ids.insert(t.worktree_id.clone());
            }
        }
        built_groups.extend(created);
    }

    // Preserve previous custom group ordering when groups match
    if !previous.groups.is_empty() {
        let prev_order: HashMap<&str, usize> = previous
            .groups
            .iter()
            .enumerate()
            .map(|(i, g)| (g.id.as_str(), i))
            .collect();
        let fallback_base = previous.groups.len();
        let mut indexed: Vec<(usize, RepositoryGroup)> = built_groups
            .into_iter()
            .enumerate()
            .map(|(idx, g)| {
                let rank = prev_order
                    .get(g.id.as_str())
                    .copied()
                    .unwrap_or(fallback_base + idx);
                (rank, g)
            })
            .collect();
        indexed.sort_by_key(|(rank, _)| *rank);
        return indexed.into_iter().map(|(_, g)| g).collect();
    }

    built_groups
}

fn create_groups_for_root(
    root: &WorkspaceRoot,
    worktrees: &[WorkspaceWorktree],
    prev_by_id: &HashMap<String, &RepositoryGroup>,
    root_count: usize,
) -> Vec<RepositoryGroup> {
    let mut grouped: HashMap<String, (String, Vec<RepositoryTarget>)> = HashMap::new();
    let mut sorted_wts = worktrees.to_vec();
    sorted_wts.sort_by(|a, b| a.path.to_lowercase().cmp(&b.path.to_lowercase()));

    for wt in &sorted_wts {
        if wt.is_bare {
            continue;
        }
        let wt_path = Path::new(&wt.path);
        let base_group_name = match relative_segments_under_root(root, wt_path) {
            Some(segs) if segs.len() <= 1 => DEFAULT_ROOT_REPOSITORY_GROUP_NAME.to_string(),
            Some(segs) => segs[0].clone(),
            None => DEFAULT_ROOT_REPOSITORY_GROUP_NAME.to_string(),
        };
        let key = base_group_name.to_lowercase();
        let entry = grouped
            .entry(key)
            .or_insert_with(|| (base_group_name, Vec::new()));
        let target = RepositoryTarget::new(&wt.repository_id, &wt.id);
        if !entry.1.iter().any(|t| t.key() == target.key()) {
            entry.1.push(target);
        }
    }

    let mut items: Vec<(String, Vec<RepositoryTarget>)> = grouped.into_values().collect();
    items.sort_by(|(left, _), (right, _)| {
        if left == DEFAULT_ROOT_REPOSITORY_GROUP_NAME {
            std::cmp::Ordering::Less
        } else if right == DEFAULT_ROOT_REPOSITORY_GROUP_NAME {
            std::cmp::Ordering::Greater
        } else {
            left.to_lowercase().cmp(&right.to_lowercase())
        }
    });

    let root_basename = Path::new(&root.path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| root.path.clone());

    items
        .into_iter()
        .map(|(base_name, targets)| {
            let id = deterministic_id(
                "grp",
                &format!("{}\0{}", root.canonical_path, base_name.to_lowercase()),
            );
            let legacy_id = (base_name == DEFAULT_ROOT_REPOSITORY_GROUP_NAME).then(|| {
                deterministic_id(
                    "grp",
                    &format!(
                        "{}\0{}",
                        root.canonical_path,
                        LEGACY_ROOT_REPOSITORY_GROUP_NAME.to_lowercase()
                    ),
                )
            });
            let auto_name = if root_count > 1 {
                if base_name == DEFAULT_ROOT_REPOSITORY_GROUP_NAME {
                    root_basename.clone()
                } else {
                    format!("{root_basename} / {base_name}")
                }
            } else {
                base_name
            };
            let prev_grp = prev_by_id.get(&id).copied().or_else(|| {
                legacy_id
                    .as_ref()
                    .and_then(|lid| prev_by_id.get(lid).copied())
            });
            let collapsed = prev_grp.is_some_and(|g| g.collapsed);
            RepositoryGroup {
                id,
                name: auto_name,
                targets,
                collapsed,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_revisited_directories_without_infinite_recursion() {
        let temp = std::env::temp_dir().join(format!("gitnest-scan-test-{}", uuid::Uuid::new_v4()));
        let sub = temp.join("repo-a");
        fs::create_dir_all(sub.join(".git")).expect("create fake .git");
        let root = WorkspaceRoot {
            path: temp.to_string_lossy().into_owned(),
            canonical_path: normalize_path_identity(&temp),
            excludes: Vec::new(),
        };
        let excludes = HashSet::new();
        let mut visited = HashSet::new();
        let mut candidates = Vec::new();
        let mut issues = Vec::new();

        collect_git_candidates_for_root(
            &root,
            &temp,
            0,
            &excludes,
            &mut visited,
            &mut candidates,
            &mut issues,
        );
        assert_eq!(candidates.len(), 1);
        assert!(issues.is_empty());

        collect_git_candidates_for_root(
            &root,
            &temp,
            0,
            &excludes,
            &mut visited,
            &mut candidates,
            &mut issues,
        );
        assert_eq!(candidates.len(), 1);
        assert!(
            issues
                .iter()
                .any(|i| i.code == WorkspaceScanIssueCode::SymlinkLoopSkipped)
        );
        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn names_default_root_group_yuan_gen_cang_ku_and_honors_relative_excludes() {
        let root_dir = PathBuf::from(r"E:\mock-ws");
        let root = WorkspaceRoot {
            path: root_dir.to_string_lossy().into_owned(),
            canonical_path: normalize_path_identity(&root_dir),
            excludes: vec!["beta-ui".into(), "packages/excluded-pkg".into()],
        };
        assert!(is_excluded_from_root(&root, &root_dir.join("beta-ui")));
        assert!(is_excluded_from_root(
            &root,
            &root_dir.join("packages").join("excluded-pkg")
        ));
        assert!(!is_excluded_from_root(&root, &root_dir.join("alpha-core")));

        let wts = vec![
            WorkspaceWorktree {
                id: "wt_alpha".into(),
                repository_id: "repo_alpha".into(),
                name: "alpha-core".into(),
                path: root_dir.join("alpha-core").to_string_lossy().into_owned(),
                canonical_path: normalize_path_identity(&root_dir.join("alpha-core")),
                git_dir: None,
                head: "abc".into(),
                branch: Some("main".into()),
                is_primary: true,
                is_bare: false,
                is_detached: false,
                is_locked: false,
                lock_reason: None,
                is_prunable: false,
                prune_reason: None,
            },
            WorkspaceWorktree {
                id: "wt_pkg".into(),
                repository_id: "repo_pkg".into(),
                name: "core-sdk".into(),
                path: root_dir
                    .join("packages")
                    .join("core-sdk")
                    .to_string_lossy()
                    .into_owned(),
                canonical_path: normalize_path_identity(
                    &root_dir.join("packages").join("core-sdk"),
                ),
                git_dir: None,
                head: "def".into(),
                branch: Some("main".into()),
                is_primary: true,
                is_bare: false,
                is_detached: false,
                is_locked: false,
                lock_reason: None,
                is_prunable: false,
                prune_reason: None,
            },
        ];
        let groups = create_groups_for_root(&root, &wts, &HashMap::new(), 1);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].name, "原/根仓库");
        assert_eq!(groups[1].name, "packages");
    }
}
