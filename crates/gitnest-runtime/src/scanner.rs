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

            // 1:1 对齐旧版 `workspace-assembler.ts::assignDiscoveriesToRoots` + `registerRepository`：
            // 仅将当前 `outcome.root` 实际物理扫描命中且归属该 root 的目录生成分组目标；全部关联 worktrees 仍登记进 `worktrees_by_id`。
            let outcome_root_id = root_canonical_identity(&outcome.root);
            let mut root_wts: Vec<WorkspaceWorktree> = Vec::new();
            for dir in &outcome.candidates {
                let Some(dir_owner) = find_owning_root(&roots, dir) else {
                    continue;
                };
                if root_canonical_identity(dir_owner) != outcome_root_id
                    || is_excluded_from_root(dir_owner, dir)
                {
                    continue;
                }
                let dir_canon = normalize_path_identity(dir);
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
                            let wt_canon = normalize_path_identity(Path::new(&wt.path));
                            if !wt.is_bare
                                && wt_canon == dir_canon
                                && !root_wts.iter().any(|x| x.id == wt.id)
                            {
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
            discovered_by_root.insert(outcome_root_id, root_wts);
        }

        let groups = assemble_all_groups(&previous, &roots, &root_outcomes, &discovered_by_root);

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

/// 统一规范化旧版 Electron（反斜杠 `d:\code\...`）与 Rust（正斜杠 `d:/code/...`）的 `canonicalPath` 字符串，
/// 防止混合斜杠格式导致 `find_owning_root` / `relative_segments_under_root` 误判路径不在根目录下。
pub fn normalize_stored_identity(raw: &str) -> String {
    let trimmed_raw = raw.trim();
    let stripped = trimmed_raw.strip_prefix(r"\\?\").unwrap_or(trimmed_raw);
    let unified = stripped.replace('\\', "/");
    let trimmed = unified.trim_end_matches('/');
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_string()
    }
}

pub fn root_canonical_identity(root: &WorkspaceRoot) -> String {
    if !root.path.trim().is_empty() && Path::new(&root.path).exists() {
        normalize_path_identity(Path::new(&root.path))
    } else if !root.canonical_path.trim().is_empty() {
        normalize_stored_identity(&root.canonical_path)
    } else {
        normalize_path_identity(Path::new(&root.path))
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
    let root_canon = root_canonical_identity(root);
    if target_canon == root_canon {
        return Some(Vec::new());
    }
    let prefix = format!("{root_canon}/");
    let rel = target_canon.strip_prefix(&prefix)?;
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

/// 1:1 对齐旧版 `workspace-assembler.ts::isExcludedFromRoot`（第 222-244 行）：按相对根目录路径前缀精确匹配。
pub fn is_excluded_from_root(root: &WorkspaceRoot, target_path: &Path) -> bool {
    let Some(rel_segs) = relative_segments_under_root(root, target_path) else {
        return false;
    };
    let rel_lower = rel_segs.join("/").to_ascii_lowercase();
    root.excludes.iter().any(|ex| {
        let norm_ex = normalize_exclude_rel_path(ex);
        !norm_ex.is_empty()
            && (rel_lower == norm_ex || rel_lower.starts_with(&format!("{norm_ex}/")))
    })
}

/// 1:1 对齐旧版 `workspace-assembler.ts::findOwningRoot`（第 246-257 行），兼容旧版反斜杠 `canonicalPath`。
pub fn find_owning_root<'a>(
    roots: &'a [WorkspaceRoot],
    target_path: &Path,
) -> Option<&'a WorkspaceRoot> {
    let target_canon = normalize_path_identity(target_path);
    roots
        .iter()
        .filter(|r| {
            let r_canon = root_canonical_identity(r);
            !r_canon.is_empty()
                && (target_canon == r_canon || target_canon.starts_with(&format!("{r_canon}/")))
        })
        .max_by_key(|r| root_canonical_identity(r).len())
}

/// 1:1 按旧版 `workspace-assembler.ts` 校验并自愈持久化 Workspace 的分组拓扑：
/// 1. 剔除跨目录混入的外部 Linked Worktree（`find_owning_root == None`）；
/// 2. 若历史缓存分组曾被意外清空为 `0` 目标，自动从 `workspace.worktrees` 中位于 `roots` 内的目录重建基线分组。
pub fn sanitize_workspace_groups_to_roots(workspace: &mut Workspace) -> bool {
    let roots = workspace.roots();
    if roots.is_empty() || workspace.worktrees.is_empty() {
        return false;
    }
    let wt_by_id: HashMap<&str, &WorkspaceWorktree> = workspace
        .worktrees
        .iter()
        .map(|wt| (wt.id.as_str(), wt))
        .collect();

    let mut changed = false;
    let mut cleaned_groups = Vec::with_capacity(workspace.groups.len());
    for grp in &workspace.groups {
        let had_targets = !grp.targets.is_empty();
        let kept: Vec<RepositoryTarget> = grp
            .targets
            .iter()
            .filter(|t| {
                let Some(wt) = wt_by_id.get(t.worktree_id.as_str()) else {
                    return false;
                };
                if wt.is_bare {
                    return false;
                }
                let wt_path = Path::new(&wt.path);
                find_owning_root(&roots, wt_path)
                    .is_some_and(|owner| !is_excluded_from_root(owner, wt_path))
            })
            .cloned()
            .collect();
        if kept.len() != grp.targets.len() {
            changed = true;
        }
        if !kept.is_empty() || !had_targets {
            cleaned_groups.push(RepositoryGroup {
                id: grp.id.clone(),
                name: grp.name.clone(),
                targets: kept,
                collapsed: grp.collapsed,
            });
        } else {
            changed = true;
        }
    }

    let total_kept_targets: usize = cleaned_groups.iter().map(|g| g.targets.len()).sum();
    if total_kept_targets == 0 {
        let prev_by_id: HashMap<String, &RepositoryGroup> =
            workspace.groups.iter().map(|g| (g.id.clone(), g)).collect();
        let root_count = roots.len();
        let mut rebuilt = Vec::new();
        for root in &roots {
            let r_id = root_canonical_identity(root);
            let in_root_wts: Vec<WorkspaceWorktree> = workspace
                .worktrees
                .iter()
                .filter(|wt| {
                    if wt.is_bare {
                        return false;
                    }
                    let wt_path = Path::new(&wt.path);
                    find_owning_root(&roots, wt_path).is_some_and(|owner| {
                        root_canonical_identity(owner) == r_id
                            && !is_excluded_from_root(owner, wt_path)
                    })
                })
                .cloned()
                .collect();
            rebuilt.extend(create_groups_for_root(
                root,
                &in_root_wts,
                &prev_by_id,
                root_count,
            ));
        }
        if !rebuilt.is_empty() {
            workspace.groups = rebuilt;
            changed = true;
        } else if changed {
            workspace.groups = cleaned_groups;
        }
    } else if changed {
        workspace.groups = cleaned_groups;
    }

    let valid_targets = workspace.targets();
    let sel_invalid = workspace
        .selected_target
        .as_ref()
        .is_none_or(|sel| !valid_targets.iter().any(|t| t.key() == sel.key()));
    if sel_invalid && !valid_targets.is_empty() {
        workspace.selected_target = valid_targets.into_iter().next();
        changed = true;
    }
    changed
}

/// 1:1 对齐旧版 `workspace-scanner.ts::scanRoot`（第 116-265 行）：
/// - 根目录自身若为 Git 仓库仍继续扫描直接子目录；非根子目录一旦命中 `.git` 立即停止向仓库内部工作树下钻（`depth > 0` 返回）；
/// - 仅排除 `DEFAULT_WORKSPACE_EXCLUDES` 与 `root.excludes`，并拦截指向根目录外的符号链接。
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
    let root_canon = root_canonical_identity(root);
    let identity = normalize_path_identity(dir);
    if !root_canon.is_empty()
        && identity != root_canon
        && !identity.starts_with(&format!("{root_canon}/"))
    {
        issues.push(WorkspaceScanIssue {
            path: dir.to_string_lossy().into_owned(),
            code: WorkspaceScanIssueCode::OutsideRootLinkSkipped,
            message: "已跳过解析到 Workspace 根目录之外的链接目录。".into(),
        });
        return;
    }
    if !visited.insert(identity) {
        issues.push(WorkspaceScanIssue {
            path: dir.to_string_lossy().into_owned(),
            code: WorkspaceScanIssueCode::SymlinkLoopSkipped,
            message: "已跳过解析到已扫描位置的目录，避免循环扫描。".into(),
        });
        return;
    }

    let repository_found = dir.join(".git").exists();
    if repository_found {
        candidates.push(dir.to_path_buf());
        if depth > 0 {
            return;
        }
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

    let mut child_dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|path| {
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                return false;
            };
            path.is_dir()
                && !default_excludes.contains(&name.to_ascii_lowercase())
                && !is_excluded_from_root(root, path)
        })
        .collect();
    child_dirs.sort_by(|a, b| {
        a.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase()
            .cmp(
                &b.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase(),
            )
    });

    for path in child_dirs {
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
    let root_id = root_canonical_identity(root);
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
                    find_owning_root(roots, wt_path)
                        .is_some_and(|o| root_canonical_identity(o) == root_id)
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

/// 1:1 对齐旧版 `workspace-assembler.ts::assemble`（第 92-109 行）：
/// 仅基于每个 root 自身物理扫描命中的 `discovered_by_root` 构建分组，不跨目录拉入外部 Linked Worktree。
fn assemble_all_groups(
    previous: &Workspace,
    roots: &[WorkspaceRoot],
    outcomes: &[RootScanOutcome],
    discovered_by_root: &HashMap<String, Vec<WorkspaceWorktree>>,
) -> Vec<RepositoryGroup> {
    let prev_by_id: HashMap<String, &RepositoryGroup> =
        previous.groups.iter().map(|g| (g.id.clone(), g)).collect();
    let root_count = roots.len();
    let mut built_groups = Vec::new();

    for outcome in outcomes {
        if outcome.offline {
            built_groups.extend(preserve_groups_for_offline_root(
                previous,
                &outcome.root,
                roots,
            ));
            continue;
        }
        let root_id = root_canonical_identity(&outcome.root);
        let root_wts = discovered_by_root
            .get(&root_id)
            .cloned()
            .unwrap_or_default();
        built_groups.extend(create_groups_for_root(
            &outcome.root,
            &root_wts,
            &prev_by_id,
            root_count,
        ));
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

    #[test]
    fn excludes_external_linked_worktrees_outside_workspace_roots_and_sanitizes_cached_groups() {
        let root_dir = PathBuf::from(r"D:\code\sc\sc_code");
        // 真实复现旧版 Electron 持久化的反斜杠 canonicalPath (`d:\code\sc\sc_code`)
        let root = WorkspaceRoot {
            path: root_dir.to_string_lossy().into_owned(),
            canonical_path: r"d:\code\sc\sc_code".into(),
            excludes: Vec::new(),
        };
        let in_root_wt = WorkspaceWorktree {
            id: "wt_core".into(),
            repository_id: "repo_sc".into(),
            name: "core".into(),
            path: root_dir.join("core").to_string_lossy().into_owned(),
            canonical_path: r"d:\code\sc\sc_code\core".into(),
            git_dir: None,
            head: "111".into(),
            branch: Some("pre-production".into()),
            is_primary: true,
            is_bare: false,
            is_detached: false,
            is_locked: false,
            lock_reason: None,
            is_prunable: false,
            prune_reason: None,
        };
        let external_wt_path = PathBuf::from(r"D:\code\sc\workspace\2026-08-07-video-tagging");
        let external_wt = WorkspaceWorktree {
            id: "wt_ext".into(),
            repository_id: "repo_sc".into(),
            name: "2026-08-07-video-tagging".into(),
            path: external_wt_path.to_string_lossy().into_owned(),
            canonical_path: r"d:\code\sc\workspace\2026-08-07-video-tagging".into(),
            git_dir: None,
            head: "222".into(),
            branch: Some("codex/0824-video-tagging".into()),
            is_primary: false,
            is_bare: false,
            is_detached: false,
            is_locked: false,
            lock_reason: None,
            is_prunable: false,
            prune_reason: None,
        };

        let mut discovered_by_root = HashMap::new();
        discovered_by_root.insert(root_canonical_identity(&root), vec![in_root_wt.clone()]);
        let outcomes = vec![RootScanOutcome {
            root: root.clone(),
            offline: false,
            candidates: vec![root_dir.join("core")],
            issues: Vec::new(),
        }];
        let prev = Workspace::empty("ws_sc", "sc_code");
        let groups = assemble_all_groups(
            &prev,
            std::slice::from_ref(&root),
            &outcomes,
            &discovered_by_root,
        );
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].targets.len(), 1);
        assert_eq!(groups[0].targets[0].worktree_id, "wt_core");

        // 1) 历史缓存中若残留跨 Workspace 的外部 worktree（且 root.canonicalPath 为反斜杠格式），启动时保留真仓库、剔除外部 worktree
        let mut cached_ws = Workspace::empty("ws_sc", "sc_code");
        cached_ws.path = Some(root.path.clone());
        cached_ws.canonical_path = Some(root.canonical_path.clone());
        cached_ws.worktrees = vec![in_root_wt.clone(), external_wt.clone()];
        cached_ws.groups = vec![RepositoryGroup {
            id: "grp_root".into(),
            name: "原/根仓库".into(),
            targets: vec![
                RepositoryTarget::new("repo_sc", "wt_core"),
                RepositoryTarget::new("repo_sc", "wt_ext"),
            ],
            collapsed: false,
        }];
        cached_ws.selected_target = Some(RepositoryTarget::new("repo_sc", "wt_ext"));
        assert!(sanitize_workspace_groups_to_roots(&mut cached_ws));
        assert_eq!(cached_ws.groups[0].targets.len(), 1);
        assert_eq!(cached_ws.groups[0].targets[0].worktree_id, "wt_core");
        assert_eq!(
            cached_ws.selected_target,
            Some(RepositoryTarget::new("repo_sc", "wt_core"))
        );

        // 2) 若分组 targets 此前被意外清空为 0（`暂无仓库`），自动从 `worktrees` 中位于 `roots` 内的目录自愈重建分组
        cached_ws.groups = vec![RepositoryGroup {
            id: "grp_root".into(),
            name: "原/根仓库".into(),
            targets: Vec::new(),
            collapsed: false,
        }];
        cached_ws.selected_target = None;
        assert!(sanitize_workspace_groups_to_roots(&mut cached_ws));
        assert_eq!(cached_ws.groups.len(), 1);
        assert_eq!(cached_ws.groups[0].targets.len(), 1);
        assert_eq!(cached_ws.groups[0].targets[0].worktree_id, "wt_core");
        assert_eq!(
            cached_ws.selected_target,
            Some(RepositoryTarget::new("repo_sc", "wt_core"))
        );
    }
}
