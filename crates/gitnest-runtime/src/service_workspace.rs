use chrono::Utc;
use gitnest_core::{
    GitNestError, RepositoryTarget, Result, WORKSPACE_CATALOG_SCHEMA_VERSION, Workspace,
    WorkspaceRoot, normalize_path_identity,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

use crate::scanner::{find_owning_root, normalize_exclude_rel_path, relative_segments_under_root};
use crate::service::WorkspaceRuntime;

impl WorkspaceRuntime {
    pub fn select_target(&self, target: RepositoryTarget) -> Result<()> {
        let ws_to_save = {
            let mut guard = self.write_state();
            guard.workspace.selected_target = Some(target);
            guard.workspace.updated_at = Utc::now().to_rfc3339();
            guard.workspace.clone()
        };
        self.storage.save_workspace(&ws_to_save)?;
        self.bump_revision();
        Ok(())
    }

    pub fn set_group_collapsed(&self, group_id: &str, collapsed: bool) -> Result<()> {
        let (prev_collapsed, ws_to_save) = {
            let mut guard = self.write_state();
            let mut prev = None;
            if let Some(grp) = guard.workspace.groups.iter_mut().find(|g| g.id == group_id) {
                prev = Some(grp.collapsed);
                grp.collapsed = collapsed;
            }
            (prev, guard.workspace.clone())
        };
        if let Err(err) = self.storage.save_workspace(&ws_to_save) {
            if let Some(prev) = prev_collapsed {
                let mut guard = self.write_state();
                if let Some(grp) = guard.workspace.groups.iter_mut().find(|g| g.id == group_id) {
                    grp.collapsed = prev;
                }
            }
            self.bump_revision();
            return Err(err);
        }
        self.bump_revision();
        Ok(())
    }

    pub fn set_all_groups_collapsed(&self, collapsed: bool) -> Result<()> {
        let (prev_states, ws_to_save) = {
            let mut guard = self.write_state();
            let prev: Vec<(String, bool)> = guard
                .workspace
                .groups
                .iter()
                .map(|g| (g.id.clone(), g.collapsed))
                .collect();
            for grp in &mut guard.workspace.groups {
                grp.collapsed = collapsed;
            }
            (prev, guard.workspace.clone())
        };
        if let Err(err) = self.storage.save_workspace(&ws_to_save) {
            let mut guard = self.write_state();
            for (gid, old_c) in prev_states {
                if let Some(grp) = guard.workspace.groups.iter_mut().find(|g| g.id == gid) {
                    grp.collapsed = old_c;
                }
            }
            self.bump_revision();
            return Err(err);
        }
        self.bump_revision();
        Ok(())
    }

    pub fn move_group(&self, group_id: &str, delta: isize) -> Result<()> {
        let ws_to_save = {
            let mut guard = self.write_state();
            let Some(pos) = guard.workspace.groups.iter().position(|g| g.id == group_id) else {
                return Ok(());
            };
            let new_pos = pos as isize + delta;
            if new_pos < 0 || new_pos >= guard.workspace.groups.len() as isize {
                return Ok(());
            }
            guard.workspace.groups.swap(pos, new_pos as usize);
            guard.workspace.updated_at = Utc::now().to_rfc3339();
            guard.workspace.clone()
        };
        self.storage.save_workspace(&ws_to_save)?;
        self.bump_revision();
        Ok(())
    }

    /// 1:1 对齐 `WorkspaceSidebar.tsx::handleGroupDrop`：按拖拽目标组前/后位置重排顶层分组顺序并持久化
    pub fn reorder_group(
        &self,
        dragged_group_id: &str,
        target_group_id: &str,
        place_after: bool,
    ) -> Result<()> {
        if dragged_group_id == target_group_id {
            return Ok(());
        }
        let ws_to_save = {
            let mut guard = self.write_state();
            let Some(from_ix) = guard
                .workspace
                .groups
                .iter()
                .position(|g| g.id == dragged_group_id)
            else {
                return Ok(());
            };
            if !guard
                .workspace
                .groups
                .iter()
                .any(|g| g.id == target_group_id)
            {
                return Ok(());
            }
            let item = guard.workspace.groups.remove(from_ix);
            let Some(target_ix) = guard
                .workspace
                .groups
                .iter()
                .position(|g| g.id == target_group_id)
            else {
                guard.workspace.groups.insert(from_ix, item);
                return Ok(());
            };
            let insert_ix = target_ix + usize::from(place_after);
            guard.workspace.groups.insert(insert_ix, item);
            guard.workspace.updated_at = Utc::now().to_rfc3339();
            guard.workspace.clone()
        };
        self.storage.save_workspace(&ws_to_save)?;
        self.bump_revision();
        Ok(())
    }

    pub fn rename_group(&self, group_id: &str, new_name: &str) -> Result<()> {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return Err(GitNestError::Workspace("分组名称不能为空".into()));
        }
        let ws_to_save = {
            let mut guard = self.write_state();
            if let Some(grp) = guard.workspace.groups.iter_mut().find(|g| g.id == group_id) {
                grp.name = trimmed.to_string();
            }
            guard.workspace.updated_at = Utc::now().to_rfc3339();
            guard.workspace.clone()
        };
        self.storage.save_workspace(&ws_to_save)?;
        self.bump_revision();
        Ok(())
    }

    /// 1:1 对齐 `workspace:remove-repository`：
    /// - Workspace 根仓库禁止移出
    /// - 将仓库相对路径写入所属根目录的 `excludes` 排除列表，后续扫描持续排除，不删磁盘文件
    pub fn remove_repository_target_from_workspace(
        self: &Arc<Self>,
        target: &RepositoryTarget,
    ) -> Result<()> {
        let repository_id = target.repository_id.as_str();
        let ws_to_save = {
            let mut guard = self.write_state();
            let ws_canon = guard.workspace.canonical_path.clone();
            let target_wt = guard
                .workspace
                .find_worktree(&target.worktree_id)
                .cloned()
                .or_else(|| {
                    guard
                        .workspace
                        .worktrees
                        .iter()
                        .find(|w| w.repository_id == repository_id)
                        .cloned()
                });
            if let (Some(wc), Some(wt)) = (ws_canon.as_deref(), target_wt.as_ref())
                && wc.eq_ignore_ascii_case(&wt.canonical_path)
            {
                return Err(GitNestError::Workspace(
                    "Workspace 根仓库不允许移出当前 Workspace。".into(),
                ));
            }

            let roots = guard.workspace.roots();
            let repo_paths: Vec<PathBuf> = guard
                .workspace
                .worktrees
                .iter()
                .filter(|w| w.repository_id == repository_id)
                .map(|w| PathBuf::from(&w.path))
                .collect();

            for rp in &repo_paths {
                if let Some(owner) = find_owning_root(&roots, rp)
                    && let Some(segs) = relative_segments_under_root(owner, rp)
                    && !segs.is_empty()
                {
                    let rel_entry = segs.join("/");
                    let norm_new = normalize_exclude_rel_path(&rel_entry);
                    if guard.workspace.canonical_path.as_deref()
                        == Some(owner.canonical_path.as_str())
                    {
                        if !guard
                            .workspace
                            .excludes
                            .iter()
                            .any(|e| normalize_exclude_rel_path(e) == norm_new)
                        {
                            guard.workspace.excludes.push(rel_entry);
                        }
                    } else if let Some(add_root) = guard
                        .workspace
                        .additional_roots
                        .iter_mut()
                        .find(|r| r.canonical_path == owner.canonical_path)
                        && !add_root
                            .excludes
                            .iter()
                            .any(|e| normalize_exclude_rel_path(e) == norm_new)
                    {
                        add_root.excludes.push(rel_entry);
                    }
                }
            }

            guard
                .workspace
                .repositories
                .retain(|r| r.id != repository_id);
            guard
                .workspace
                .worktrees
                .retain(|w| w.repository_id != repository_id);
            for grp in &mut guard.workspace.groups {
                grp.targets.retain(|t| t.repository_id != repository_id);
            }
            guard.workspace.groups.retain(|g| !g.targets.is_empty());

            if guard
                .workspace
                .selected_target
                .as_ref()
                .is_some_and(|t| t.repository_id == repository_id)
            {
                guard.workspace.selected_target = guard.workspace.targets().into_iter().next();
            }
            guard
                .snapshots
                .retain(|k, _| !k.starts_with(&format!("{repository_id}:")));
            guard.workspace.updated_at = Utc::now().to_rfc3339();
            guard.workspace.clone()
        };
        self.commit_workspace_update(ws_to_save)?;
        self.rebind_watchers();
        Ok(())
    }

    pub fn remove_repository_from_workspace(self: &Arc<Self>, repository_id: &str) -> Result<()> {
        let worktree_id = {
            let guard = self.read_state();
            guard
                .workspace
                .worktrees
                .iter()
                .find(|w| w.repository_id == repository_id)
                .map(|w| w.id.clone())
                .unwrap_or_default()
        };
        self.remove_repository_target_from_workspace(&RepositoryTarget::new(
            repository_id,
            worktree_id,
        ))
    }

    /// 1:1 对齐旧版 `workspace:select-directory` + `workspace:create`：
    /// - 若当前 Workspace 为首次未配置空占位（无根目录且无仓库），则就地将其配置为所选目录
    /// - 否则以目录名新建独立 Workspace 并立即切换过去
    pub async fn create_workspace_from_directory(
        self: &Arc<Self>,
        directory: PathBuf,
    ) -> Result<Workspace> {
        if !directory.is_dir() {
            return Err(GitNestError::Workspace("所选路径不是有效文件夹".into()));
        }
        let inferred_name = directory
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| directory.to_string_lossy().into_owned());

        let unconfigured_current = {
            let guard = self.read_state();
            guard.workspace.path.is_none()
                && guard.workspace.additional_roots.is_empty()
                && guard.workspace.repositories.is_empty()
                && guard.workspace.worktrees.is_empty()
        };

        if unconfigured_current {
            let mut ws = {
                let guard = self.read_state();
                guard.workspace.clone()
            };
            ws.name = inferred_name;
            ws.path = Some(directory.to_string_lossy().into_owned());
            ws.canonical_path = Some(normalize_path_identity(&directory));
            ws.excludes.clear();
            self.scanner.rescan_workspace(&mut ws).await?;
            self.commit_workspace_update(ws.clone())?;
            self.rebind_watchers();
            let _ = self.refresh_all_targets(true).await;
            return Ok(ws);
        }

        self.create_workspace(inferred_name, Some(directory)).await
    }

    pub async fn create_workspace(
        self: &Arc<Self>,
        name: String,
        root_dir: Option<PathBuf>,
    ) -> Result<Workspace> {
        let trimmed = name.trim();
        let final_name = if trimmed.is_empty() {
            root_dir
                .as_deref()
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "GitNest Workspace".into())
        } else {
            trimmed.to_string()
        };
        let id = format!("ws_{}", &Uuid::new_v4().simple().to_string()[..12]);
        let mut ws = Workspace::empty(&id, final_name);
        if let Some(dir) = root_dir {
            ws.canonical_path = Some(normalize_path_identity(&dir));
            ws.path = Some(dir.to_string_lossy().into_owned());
            self.scanner.rescan_workspace(&mut ws).await?;
        }

        let catalog_to_save = {
            let mut guard = self.write_state();
            guard.catalog.active_workspace_id = ws.id.clone();
            guard.catalog.workspaces.push(ws.summary());
            guard.catalog.updated_at = Utc::now().to_rfc3339();
            guard.catalog.schema_version = WORKSPACE_CATALOG_SCHEMA_VERSION;
            guard.workspace = ws.clone();
            guard.snapshots.clear();
            guard.operations.clear();
            guard.catalog.clone()
        };

        self.storage.save_workspace(&ws)?;
        self.storage.save_catalog(&catalog_to_save)?;
        self.rebind_watchers();
        let _ = self.refresh_all_targets(true).await;
        Ok(ws)
    }

    pub async fn switch_workspace(self: &Arc<Self>, workspace_id: &str) -> Result<()> {
        if self.read_state().catalog.active_workspace_id == workspace_id {
            return Ok(());
        }
        let Some(mut ws) = self.storage.load_workspace(workspace_id)? else {
            return Err(GitNestError::Workspace(format!(
                "未找到 Workspace: {workspace_id}"
            )));
        };
        let mut sanitized = crate::scanner::sanitize_workspace_groups_to_roots(&mut ws);
        if !ws.roots().is_empty() && ws.targets().is_empty() {
            if self.scanner.rescan_workspace(&mut ws).await.is_ok() {
                sanitized = true;
            }
        }
        if sanitized {
            let _ = self.storage.save_workspace(&ws);
        }
        let cached = self.storage.load_snapshots(&ws.id);
        let ops = self.storage.load_operations(&ws.id);

        let catalog_to_save = {
            let mut guard = self.write_state();
            guard.catalog.active_workspace_id = ws.id.clone();
            guard.catalog.updated_at = Utc::now().to_rfc3339();
            guard.workspace = ws;
            guard.snapshots = cached
                .into_iter()
                .map(|s| (format!("{}:{}", s.repository_id, s.worktree_id), s))
                .collect();
            guard.operations = ops;
            guard.catalog.clone()
        };

        self.storage.save_catalog(&catalog_to_save)?;
        self.rebind_watchers();
        let _ = self.refresh_all_targets(true).await;
        Ok(())
    }

    pub fn rename_workspace(&self, workspace_id: &str, new_name: &str) -> Result<()> {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return Err(GitNestError::Workspace("Workspace 名称不能为空".into()));
        }
        let (ws_to_save, catalog_to_save) = {
            let mut guard = self.write_state();
            let now = Utc::now().to_rfc3339();
            let mut target_ws = if guard.workspace.id == workspace_id {
                guard.workspace.name = trimmed.to_string();
                guard.workspace.updated_at = now.clone();
                Some(guard.workspace.clone())
            } else {
                None
            };
            if target_ws.is_none()
                && let Some(mut loaded) = self.storage.load_workspace(workspace_id)?
            {
                loaded.name = trimmed.to_string();
                loaded.updated_at = now.clone();
                target_ws = Some(loaded);
            }
            let Some(ws) = target_ws else {
                return Err(GitNestError::Workspace(format!(
                    "未找到 Workspace: {workspace_id}"
                )));
            };
            if let Some(entry) = guard
                .catalog
                .workspaces
                .iter_mut()
                .find(|s| s.id == workspace_id)
            {
                *entry = ws.summary();
            }
            guard.catalog.updated_at = now;
            (ws, guard.catalog.clone())
        };
        self.storage.save_workspace(&ws_to_save)?;
        self.storage.save_catalog(&catalog_to_save)?;
        self.bump_revision();
        Ok(())
    }

    pub async fn delete_workspace(self: &Arc<Self>, workspace_id: &str) -> Result<Option<String>> {
        let next_active_id = {
            let guard = self.read_state();
            if guard.catalog.workspaces.len() <= 1 {
                return Err(GitNestError::Workspace("至少需要保留一个 Workspace".into()));
            }
            if !guard
                .catalog
                .workspaces
                .iter()
                .any(|w| w.id == workspace_id)
            {
                return Err(GitNestError::Workspace(format!(
                    "未找到 Workspace: {workspace_id}"
                )));
            }
            if guard.catalog.active_workspace_id == workspace_id {
                guard
                    .catalog
                    .workspaces
                    .iter()
                    .find(|w| w.id != workspace_id)
                    .map(|w| w.id.clone())
            } else {
                None
            }
        };

        if let Some(next_id) = next_active_id {
            self.switch_workspace(&next_id).await?;
        }

        let catalog_to_save = {
            let mut guard = self.write_state();
            guard.catalog.workspaces.retain(|w| w.id != workspace_id);
            guard.catalog.updated_at = Utc::now().to_rfc3339();
            guard.catalog.clone()
        };
        self.storage.save_catalog(&catalog_to_save)?;
        let cleanup_warning = self
            .storage
            .delete_workspace_files(workspace_id)
            .err()
            .map(|e| format!("Workspace 配置已移除，但部分本地缓存文件未能立即清理：{e}"));
        self.bump_revision();
        Ok(cleanup_warning)
    }

    pub async fn add_directory_to_workspace(self: &Arc<Self>, directory: PathBuf) -> Result<usize> {
        if !directory.is_dir() {
            return Err(GitNestError::Workspace("所选路径不是有效文件夹".into()));
        }
        let canonical = normalize_path_identity(&directory);
        let mut ws = {
            let guard = self.read_state();
            guard.workspace.clone()
        };

        // If `directory` is inside an existing root and was previously excluded, un-exclude it
        let existing_roots = ws.roots();
        let mut covered_by_existing_root = false;
        if let Some(owner) = find_owning_root(&existing_roots, &directory) {
            covered_by_existing_root = true;
            if let Some(segs) = relative_segments_under_root(owner, &directory)
                && !segs.is_empty()
            {
                let norm_rel = normalize_exclude_rel_path(&segs.join("/"));
                if ws.canonical_path.as_deref() == Some(owner.canonical_path.as_str()) {
                    ws.excludes
                        .retain(|e| normalize_exclude_rel_path(e) != norm_rel);
                } else if let Some(ar) = ws
                    .additional_roots
                    .iter_mut()
                    .find(|r| r.canonical_path == owner.canonical_path)
                {
                    ar.excludes
                        .retain(|e| normalize_exclude_rel_path(e) != norm_rel);
                }
            }
        }

        let before_count = ws.worktrees.len();
        if ws.path.is_none() {
            ws.path = Some(directory.to_string_lossy().into_owned());
            ws.canonical_path = Some(canonical);
        } else if !covered_by_existing_root
            && ws.canonical_path.as_deref() != Some(canonical.as_str())
            && !ws
                .additional_roots
                .iter()
                .any(|r| r.canonical_path == canonical)
        {
            ws.additional_roots.push(WorkspaceRoot {
                path: directory.to_string_lossy().into_owned(),
                canonical_path: canonical,
                excludes: Vec::new(),
            });
        }

        self.scanner.rescan_workspace(&mut ws).await?;
        let added = ws.worktrees.len().saturating_sub(before_count);
        self.commit_workspace_update(ws)?;
        self.rebind_watchers();
        let _ = self.refresh_all_targets(true).await;
        Ok(added)
    }

    pub async fn rescan_current_workspace(self: &Arc<Self>) -> Result<()> {
        let mut ws = {
            let guard = self.read_state();
            guard.workspace.clone()
        };
        self.scanner.rescan_workspace(&mut ws).await?;
        self.commit_workspace_update(ws)?;
        self.rebind_watchers();
        let _ = self.refresh_all_targets(true).await;
        Ok(())
    }

    pub(crate) fn commit_workspace_update(&self, ws: Workspace) -> Result<()> {
        let catalog_to_save = {
            let mut guard = self.write_state();
            if let Some(entry) = guard.catalog.workspaces.iter_mut().find(|s| s.id == ws.id) {
                *entry = ws.summary();
            }
            guard.catalog.updated_at = ws.updated_at.clone();
            guard.workspace = ws.clone();
            guard.catalog.clone()
        };
        self.storage.save_workspace(&ws)?;
        self.storage.save_catalog(&catalog_to_save)?;
        self.bump_revision();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::process::Command;

    fn init_git_repo(dir: &Path) {
        fs::create_dir_all(dir).expect("mkdir");
        let st = Command::new("git")
            .args(["init", "--initial-branch=main"])
            .current_dir(dir)
            .output()
            .expect("git init");
        assert!(st.status.success());
    }

    #[test]
    fn configures_empty_workspace_in_place_reorders_groups_and_persists_excludes_on_remove() {
        let tmp = std::env::temp_dir().join(format!("gitnest-m6-ws-test-{}", Uuid::new_v4()));
        let data_dir = tmp.join("userdata");
        let ws1_dir = tmp.join("ws-one");
        let ws2_dir = tmp.join("ws-two");
        init_git_repo(&ws1_dir.join("alpha-core"));
        init_git_repo(&ws1_dir.join("packages").join("pkg-a"));
        init_git_repo(&ws2_dir.join("gamma-app"));

        let storage = gitnest_storage::GitNestStorage::from_registry(
            gitnest_storage::DataRegistry::from_root(data_dir).expect("data registry"),
        );
        let rt = WorkspaceRuntime::bootstrap_with_storage(storage).expect("boot runtime");
        let initial_id = rt.snapshot().workspace.id.clone();

        // 1. Unconfigured initial workspace is configured in-place by create_workspace_from_directory
        let configured = rt
            .block_on(rt.create_workspace_from_directory(ws1_dir.clone()))
            .expect("configure placeholder in-place");
        assert_eq!(configured.id, initial_id);
        assert_eq!(configured.name, "ws-one");
        assert_eq!(configured.groups.len(), 2);
        assert_eq!(configured.groups[0].name, "原/根仓库");
        assert_eq!(configured.groups[1].name, "packages");

        // 2. Reorder groups (drag packages before 原/根仓库) and verify rescan preserves order
        let g0 = configured.groups[0].id.clone();
        let g1 = configured.groups[1].id.clone();
        rt.reorder_group(&g1, &g0, false).expect("reorder group");
        assert_eq!(rt.snapshot().workspace.groups[0].id, g1);
        rt.block_on(rt.rescan_current_workspace()).expect("rescan");
        assert_eq!(rt.snapshot().workspace.groups[0].id, g1);

        // 3. Remove pkg-a -> persisted in excludes across rescan
        let pkg_target = rt.snapshot().workspace.groups[0].targets[0].clone();
        rt.remove_repository_target_from_workspace(&pkg_target)
            .expect("remove pkg-a");
        assert_eq!(rt.snapshot().workspace.repositories.len(), 1);
        rt.block_on(rt.rescan_current_workspace())
            .expect("rescan after exclude");
        assert_eq!(rt.snapshot().workspace.repositories.len(), 1);

        // 4. Second create_workspace_from_directory creates a brand new workspace & switches; delete returns to ws-one
        let created2 = rt
            .block_on(rt.create_workspace_from_directory(ws2_dir))
            .expect("create second workspace");
        assert_ne!(created2.id, initial_id);
        assert_eq!(rt.snapshot().catalog.workspaces.len(), 2);
        let warn = rt
            .block_on(rt.delete_workspace(&created2.id))
            .expect("delete second workspace");
        assert!(warn.is_none());
        assert_eq!(rt.snapshot().workspace.id, initial_id);

        let _ = fs::remove_dir_all(&tmp);
    }
}
