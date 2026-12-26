use chrono::Utc;
use gitnest_core::{
    GitNestError, OperationState, RepositoryTarget, Result, Workspace, WorkspaceOperation,
};
use uuid::Uuid;

use crate::service::WorkspaceRuntime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedOperationTarget {
    pub target: RepositoryTarget,
    pub label: String,
    pub path: String,
}

/// 将运行期所有新旧 `kind`（含中文 `GitNestCommand::kind_label()` 及 `status-refresh`）统一归一为旧版标准 `WorkspaceOperationDto["kind"]`
pub fn canonicalize_operation_kind(raw: &str) -> &'static str {
    let s = raw.trim();
    match s {
        "status" | "status-refresh" | "读取仓库状态" => "status",
        "scan" | "workspace-scan" | "Workspace 状态扫描" => "scan",
        "fetch" | "批量获取远程引用 (Fetch)" | "Fetch" | "Fetch 全部仓库" | "获取远程更新" => {
            "fetch"
        }
        "pull" | "批量快进拉取 (Pull --ff-only)" | "Pull" | "拉取" => "pull",
        "push" | "批量推送到远程 (Push)" | "Push" | "推送" => "push",
        "stage" | "暂存文件" | "标记已解决并暂存" => "stage",
        "unstage" | "取消暂存" => "unstage",
        "discard" | "放弃更改" => "discard",
        "commit" | "创建提交" => "commit",
        "stash-apply" | "恢复储藏" => "stash-apply",
        "stash-drop" | "删除储藏" => "stash-drop",
        "stash-pop" | "恢复并删除储藏" => "stash-pop",
        "switch-branch" | "切换分支" => "switch-branch",
        "create-branch" | "新建分支" | "创建分支" => "create-branch",
        "rename-branch" | "重命名分支" => "rename-branch",
        "delete-branch" | "删除分支" | "删除本地分支" | "删除远程分支" => {
            "delete-branch"
        }
        "ignore-file" | "append-gitignore" | "忽略文件" => "ignore-file",
        "remote-add" | "add-remote" | "添加远程" => "remote-add",
        "remote-set-url" | "set-remote-url" | "rename-remote" | "修改远程地址" => {
            "remote-set-url"
        }
        "remote-remove" | "remove-remote" | "移除远程" => "remote-remove",
        "tag-create" | "create-tag" | "创建标签" => "tag-create",
        "tag-delete" | "delete-tag" | "删除标签" => "tag-delete",
        "tag-push" | "push-tag" | "推送标签" => "tag-push",
        "worktree-create"
        | "create-worktree"
        | "创建 Worktree"
        | "创建关联工作树 (Linked Worktree)" => "worktree-create",
        "worktree-lock" | "lock-worktree" | "锁定 Worktree" => "worktree-lock",
        "worktree-unlock" | "unlock-worktree" | "解锁 Worktree" => "worktree-unlock",
        "worktree-move" | "move-worktree" | "移动 Worktree" | "迁移 Worktree 目录" => {
            "worktree-move"
        }
        "worktree-repair" | "repair-worktrees" | "修复 Worktree 登记" => "worktree-repair",
        "worktree-prune"
        | "prune-worktrees"
        | "清除失效 Worktree 登记"
        | "批量清理失效 Worktree 登记" => "worktree-prune",
        "worktree-remove" | "remove-worktree" | "删除 Worktree" | "移除 Worktree" => {
            "worktree-remove"
        }
        "workflow" | "Git 工作流" => "workflow",
        other => {
            let low = other.to_ascii_lowercase();
            if low.contains("fetch") {
                "fetch"
            } else if low.contains("pull") {
                "pull"
            } else if low.contains("push") && low.contains("tag") {
                "tag-push"
            } else if low.contains("push") {
                "push"
            } else if low.contains("worktree") && low.contains("prune") {
                "worktree-prune"
            } else if low.contains("worktree")
                && (low.contains("remove") || other.contains("移除") || other.contains("删除"))
            {
                "worktree-remove"
            } else if low.contains("worktree") && (low.contains("move") || other.contains("迁移"))
            {
                "worktree-move"
            } else if low.contains("worktree") && (low.contains("repair") || other.contains("修复"))
            {
                "worktree-repair"
            } else if low.contains("worktree") && low.contains("unlock") {
                "worktree-unlock"
            } else if low.contains("worktree") && low.contains("lock") {
                "worktree-lock"
            } else if low.contains("worktree") {
                "worktree-create"
            } else if other.contains("忽略") || low.contains("ignore") {
                "ignore-file"
            } else {
                "workflow"
            }
        }
    }
}

/// 1:1 对应旧版 `OperationCenterPage.tsx::operationKindLabel`
pub fn legacy_operation_kind_label(canonical_kind: &str) -> &'static str {
    match canonicalize_operation_kind(canonical_kind) {
        "workflow" => "Git 工作流",
        "ignore-file" => "忽略文件",
        "remote-add" => "添加远程",
        "remote-set-url" => "修改远程地址",
        "remote-remove" => "移除远程",
        "tag-create" => "创建标签",
        "tag-delete" => "删除标签",
        "tag-push" => "推送标签",
        "scan" => "Workspace 状态扫描",
        "status" => "读取仓库状态",
        "stage" => "暂存文件",
        "unstage" => "取消暂存",
        "discard" => "放弃更改",
        "commit" => "创建提交",
        "stash-apply" => "恢复储藏",
        "stash-drop" => "删除储藏",
        "stash-pop" => "恢复并删除储藏",
        "fetch" => "Fetch",
        "pull" => "Pull",
        "push" => "Push",
        "switch-branch" => "切换分支",
        "create-branch" => "创建分支",
        "rename-branch" => "重命名分支",
        "delete-branch" => "删除分支",
        "worktree-create" => "创建 Worktree",
        "worktree-lock" => "锁定 Worktree",
        "worktree-unlock" => "解锁 Worktree",
        "worktree-move" => "移动 Worktree",
        "worktree-repair" => "修复 Worktree 登记",
        "worktree-prune" => "清除失效 Worktree 登记",
        "worktree-remove" => "删除 Worktree",
        _ => "Git 工作流",
    }
}

/// 1:1 对应旧版 `OperationCenterPage.tsx::operationLabel`
pub fn legacy_operation_label(op: &WorkspaceOperation) -> &'static str {
    let kind = canonicalize_operation_kind(&op.kind);
    if kind == "fetch" && (op.scope == "workspace" || op.target_ids.len() > 1) {
        return "Fetch 全部仓库";
    }
    legacy_operation_kind_label(kind)
}

/// 1:1 对应旧版 `OperationCenterPage.tsx::isRepositoryCommandKind`
pub fn is_repository_command_kind(canonical_kind: &str) -> bool {
    matches!(
        canonicalize_operation_kind(canonical_kind),
        "fetch"
            | "pull"
            | "push"
            | "switch-branch"
            | "create-branch"
            | "rename-branch"
            | "delete-branch"
            | "worktree-create"
            | "worktree-lock"
            | "worktree-unlock"
            | "worktree-move"
            | "worktree-repair"
            | "worktree-prune"
            | "workflow"
            | "ignore-file"
            | "remote-add"
            | "remote-set-url"
            | "remote-remove"
            | "tag-create"
            | "tag-delete"
            | "tag-push"
            | "worktree-remove"
    )
}

/// 1:1 对应旧版 `OperationCenterPage.tsx:340-346` 取消按钮判定规则
pub fn can_cancel_operation(op: &WorkspaceOperation) -> bool {
    let kind = canonicalize_operation_kind(&op.kind);
    let active_state = matches!(
        op.state,
        OperationState::Queued | OperationState::Running | OperationState::Cancelling
    );
    let queued_local_write = op.state == OperationState::Queued
        && matches!(
            kind,
            "stage" | "unstage" | "discard" | "commit" | "stash-apply" | "stash-drop" | "stash-pop"
        );
    active_state && (is_repository_command_kind(kind) || queued_local_write)
}

/// 1:1 对应旧版 `OperationCenterPage.tsx:348-350` 重新预检判定规则
pub fn can_retry_operation(op: &WorkspaceOperation, resolved_target_count: usize) -> bool {
    let kind = canonicalize_operation_kind(&op.kind);
    op.state == OperationState::Failed
        && matches!(kind, "fetch" | "pull" | "push")
        && resolved_target_count == 1
}

/// 将任意 `target_ids`（支持 `repo_id:wt_id`、单 `wt_id` 或仓库/Worktree 名称汇总）解析为规范的 `RepositoryTarget` 列表
pub fn resolve_operation_targets(
    raw_target_ids: &[String],
    ws: &Workspace,
) -> Vec<ResolvedOperationTarget> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push_wt = |wt: &gitnest_core::WorkspaceWorktree| {
        let key = format!("{}:{}", wt.repository_id, wt.id);
        if seen.insert(key) {
            let repo_name = ws
                .find_repository(&wt.repository_id)
                .map(|r| r.name.as_str())
                .unwrap_or(wt.repository_id.as_str());
            let label = if !wt.name.trim().is_empty() {
                wt.name.clone()
            } else {
                repo_name.to_string()
            };
            out.push(ResolvedOperationTarget {
                target: RepositoryTarget {
                    repository_id: wt.repository_id.clone(),
                    worktree_id: wt.id.clone(),
                },
                label,
                path: wt.path.clone(),
            });
        }
    };

    for token in raw_target_ids {
        for part in token.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if parse_pending_target_slot(part).is_some() {
                continue;
            }
            if let Some((repo_id, wt_id)) = part.split_once(':')
                && !repo_id.is_empty()
                && !wt_id.is_empty()
                && let Some(wt) = ws
                    .find_worktree(wt_id)
                    .filter(|w| w.repository_id == repo_id)
            {
                push_wt(wt);
                continue;
            }
            if let Some(wt) = ws.find_worktree(part) {
                push_wt(wt);
                continue;
            }
            if let Some(wt) = ws.worktrees.iter().find(|w| w.name == part) {
                push_wt(wt);
                continue;
            }
            if let Some(repo) = ws
                .repositories
                .iter()
                .find(|r| r.id == part || r.name == part)
                && let Some(wt) = ws
                    .worktrees
                    .iter()
                    .find(|w| w.repository_id == repo.id && w.is_primary)
                    .or_else(|| ws.worktrees.iter().find(|w| w.repository_id == repo.id))
            {
                push_wt(wt);
            }
        }
    }
    out
}

pub fn parse_pending_target_slot(token: &str) -> Option<usize> {
    let s = token.trim();
    if let Some(rest) = s.strip_prefix("__pending_targets:") {
        return rest.trim().parse::<usize>().ok().filter(|&n| n > 0);
    }
    if let Some(rest) = s
        .strip_suffix("个仓库目标")
        .or_else(|| s.strip_suffix("个目标"))
    {
        return rest.trim().parse::<usize>().ok().filter(|&n| n > 0);
    }
    None
}

pub fn count_unresolved_non_placeholder_targets(raw_target_ids: &[String]) -> usize {
    raw_target_ids
        .iter()
        .filter(|s| parse_pending_target_slot(s).is_none())
        .count()
}

pub fn normalize_target_ids_for_workspace(
    raw_target_ids: &[String],
    ws: &Workspace,
) -> Vec<String> {
    let resolved = resolve_operation_targets(raw_target_ids, ws);
    if resolved.is_empty() {
        raw_target_ids.to_vec()
    } else {
        resolved.into_iter().map(|r| r.target.key()).collect()
    }
}

/// 清洗错误摘要并对上次退出中断记录恢复旧版 `recoverInterruptedOperations` 精确文案
pub fn sanitize_operation_message(op: &WorkspaceOperation) -> String {
    let kind = canonicalize_operation_kind(&op.kind);
    let label = legacy_operation_kind_label(kind);
    let trimmed = op.message.trim();
    if op.state == OperationState::Interrupted
        && (trimmed.is_empty()
            || trimmed.contains("上次会话退出时该操作未完成")
            || trimmed.contains("在上次应用退出时被中断"))
    {
        return format!(
            "{label} 在上次应用退出时被中断；GitNest 未假定操作成功、失败或已回滚，请以刷新后的仓库状态为准。"
        );
    }
    let mut clean = trimmed.to_string();
    for prefix in [
        "Git CLI 执行失败: ",
        "GitError: ",
        "Workspace 错误: ",
        "存储错误: ",
        "I/O 错误: ",
    ] {
        if let Some(rest) = clean.strip_prefix(prefix) {
            clean = rest.trim().to_string();
        }
    }
    let single_line = clean
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if single_line.is_empty() {
        label.to_string()
    } else {
        single_line
    }
}

/// 1:1 对应旧版 `workspace-runtime-service.ts::recoverInterruptedOperations`：
/// 冷启动恢复时剔除瞬态 `status` 记录，并将中断记录统一格式化为旧版安全提示文案
pub fn normalize_recovered_operations(
    ops: Vec<WorkspaceOperation>,
    ws: &Workspace,
) -> Vec<WorkspaceOperation> {
    let now_iso = Utc::now().to_rfc3339();
    let mut out = Vec::with_capacity(ops.len());
    for mut op in ops {
        let canon = canonicalize_operation_kind(&op.kind);
        op.kind = canon.to_string();
        op.target_ids = normalize_target_ids_for_workspace(&op.target_ids, ws);
        if canon == "status"
            && matches!(
                op.state,
                OperationState::Succeeded
                    | OperationState::Queued
                    | OperationState::Running
                    | OperationState::Cancelling
                    | OperationState::Interrupted
            )
            && op.message.contains("上次会话退出")
        {
            continue;
        }
        if canon == "status" && op.state == OperationState::Succeeded {
            continue;
        }
        if op.state.is_active() || op.state == OperationState::Interrupted {
            op.state = OperationState::Interrupted;
            op.progress = 100;
            op.failed = 0;
            if op.finished_at.is_none() {
                op.finished_at = Some(now_iso.clone());
            }
            op.message = sanitize_operation_message(&op);
        } else {
            op.message = sanitize_operation_message(&op);
        }
        out.push(op);
    }
    out
}

impl WorkspaceRuntime {
    pub fn cancel_operation_checked(&self, operation_id: &str) -> Result<()> {
        let exists_and_active = {
            let guard = self.read_state();
            guard
                .operations
                .iter()
                .find(|o| o.id == operation_id)
                .map(|o| (can_cancel_operation(o), o.state))
        };
        let Some((cancellable, state)) = exists_and_active else {
            return Err(GitNestError::Workspace("未找到对应的操作记录。".into()));
        };
        if !state.is_active() {
            return Err(GitNestError::Workspace("该操作已结束，无法取消。".into()));
        }
        if !cancellable {
            return Err(GitNestError::Workspace(
                "当前操作已进入本地写入阶段，不支持中途取消。".into(),
            ));
        }

        if let Ok(mut map) = self.active_cancellations.lock()
            && let Some(tx) = map.remove(operation_id)
        {
            let _ = tx.send(true);
        }
        {
            let mut guard = self.write_state();
            if let Some(op) = guard.operations.iter_mut().find(|o| o.id == operation_id)
                && op.state.is_active()
            {
                op.state = OperationState::Cancelling;
                op.message = "正在停止".into();
            }
        }
        self.bump_revision();
        Ok(())
    }

    pub fn cancel_operation(&self, operation_id: &str) {
        let _ = self.cancel_operation_checked(operation_id);
    }

    pub(crate) fn record_operation_start(
        &self,
        kind: &str,
        scope: &str,
        background: bool,
        target_ids: Vec<String>,
        message: String,
    ) -> String {
        let id = format!("op_{}", &Uuid::new_v4().simple().to_string()[..12]);
        if background {
            return id;
        }
        let canon_kind = canonicalize_operation_kind(kind).to_string();
        let placeholder_slots: usize = target_ids
            .iter()
            .filter_map(|s| parse_pending_target_slot(s))
            .sum();
        let (ws_id, ops_clone) = {
            let mut guard = self.write_state();
            let norm_targets = normalize_target_ids_for_workspace(&target_ids, &guard.workspace);
            let multi = norm_targets.len() > 1 || placeholder_slots > 1;
            let resolved_scope = if scope == "workspace" || (canon_kind == "fetch" && multi) {
                "workspace".to_string()
            } else {
                "repository".to_string()
            };
            let op = WorkspaceOperation {
                id: id.clone(),
                kind: canon_kind,
                scope: resolved_scope,
                background,
                target_ids: norm_targets,
                state: OperationState::Running,
                progress: 5,
                succeeded: 0,
                failed: 0,
                message,
                started_at: Some(Utc::now().to_rfc3339()),
                finished_at: None,
                retry_command: None,
            };
            guard.operations.insert(0, op);
            guard.operations.truncate(80);
            (guard.workspace.id.clone(), guard.operations.clone())
        };
        let _ = self.storage.save_operations(&ws_id, &ops_clone);
        self.bump_revision();
        id
    }

    pub(crate) fn bind_active_operation_worktree(&self, worktree_id: &str) {
        let has_pending = {
            let guard = self.read_state();
            guard.operations.iter().any(|o| {
                o.state.is_active()
                    && !o.background
                    && o.target_ids
                        .iter()
                        .any(|t| parse_pending_target_slot(t).is_some())
            })
        };
        if !has_pending {
            return;
        }
        let mut updated = false;
        {
            let mut guard = self.write_state();
            let Some(target_key) = guard
                .workspace
                .find_worktree(worktree_id)
                .map(|w| format!("{}:{}", w.repository_id, w.id))
            else {
                return;
            };
            if let Some(op) = guard.operations.iter_mut().find(|o| {
                o.state.is_active()
                    && !o.background
                    && o.target_ids
                        .iter()
                        .any(|t| parse_pending_target_slot(t).is_some())
            }) {
                let remaining: usize = op
                    .target_ids
                    .iter()
                    .filter_map(|t| parse_pending_target_slot(t))
                    .sum();
                op.target_ids
                    .retain(|t| parse_pending_target_slot(t).is_none());
                if !op.target_ids.contains(&target_key) {
                    op.target_ids.push(target_key);
                    if remaining > 1 {
                        op.target_ids
                            .push(format!("__pending_targets:{}", remaining - 1));
                    }
                    updated = true;
                } else if remaining > 0 {
                    op.target_ids.push(format!("__pending_targets:{remaining}"));
                }
            }
        }
        if updated {
            self.bump_revision();
        }
    }

    pub(crate) fn bind_active_operation_repository(&self, repository_id: &str) {
        let wt_id = {
            let guard = self.read_state();
            guard
                .workspace
                .worktrees
                .iter()
                .find(|w| w.repository_id == repository_id && !w.is_bare)
                .map(|w| w.id.clone())
        };
        if let Some(id) = wt_id {
            self.bind_active_operation_worktree(&id);
        }
    }

    pub(crate) fn update_operation_progress(
        &self,
        op_id: &str,
        progress: u8,
        succ: usize,
        fail: usize,
    ) {
        {
            let mut guard = self.write_state();
            if let Some(op) = guard.operations.iter_mut().find(|o| o.id == op_id) {
                op.progress = progress.clamp(5, 99);
                op.succeeded = succ;
                op.failed = fail;
            }
        }
        self.bump_revision();
    }

    pub(crate) fn finish_operation(
        &self,
        op_id: &str,
        state: OperationState,
        succ: usize,
        fail: usize,
        message: impl Into<String>,
    ) {
        let raw_msg = message.into();
        let (ws_id, ops_clone) = {
            let mut guard = self.write_state();
            if let Some(op) = guard.operations.iter_mut().find(|o| o.id == op_id) {
                op.target_ids
                    .retain(|t| parse_pending_target_slot(t).is_none());
                op.state = state;
                op.progress = 100;
                op.succeeded = succ;
                op.failed = fail;
                op.message = raw_msg;
                op.message = sanitize_operation_message(op);
                op.finished_at = Some(Utc::now().to_rfc3339());
            }
            (guard.workspace.id.clone(), guard.operations.clone())
        };
        let _ = self.storage.save_operations(&ws_id, &ops_clone);
        self.bump_revision();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitnest_core::{WorkspaceRepository, WorkspaceWorktree};

    #[::core::prelude::v1::test]
    fn maps_all_operation_kinds_and_recovers_interrupted_like_legacy() {
        assert_eq!(
            legacy_operation_kind_label(canonicalize_operation_kind("status-refresh")),
            "读取仓库状态"
        );
        assert_eq!(
            legacy_operation_kind_label(canonicalize_operation_kind("scan")),
            "Workspace 状态扫描"
        );
        assert_eq!(
            legacy_operation_kind_label(canonicalize_operation_kind("批量获取远程引用 (Fetch)")),
            "Fetch"
        );
        assert_eq!(
            legacy_operation_kind_label(canonicalize_operation_kind(
                "批量快进拉取 (Pull --ff-only)"
            )),
            "Pull"
        );
        assert_eq!(
            legacy_operation_kind_label(canonicalize_operation_kind("批量推送到远程 (Push)")),
            "Push"
        );
        assert_eq!(
            legacy_operation_kind_label(canonicalize_operation_kind("worktree-repair")),
            "修复 Worktree 登记"
        );
        assert_eq!(
            legacy_operation_kind_label(canonicalize_operation_kind("worktree-prune")),
            "清除失效 Worktree 登记"
        );
        assert_eq!(
            legacy_operation_kind_label(canonicalize_operation_kind("stash-pop")),
            "恢复并删除储藏"
        );

        let mut ws = Workspace::empty("ws_1", "Demo");
        ws.repositories.push(WorkspaceRepository {
            id: "repo_a".into(),
            name: "alpha-core".into(),
            common_dir: "E:/ws/alpha-core/.git".into(),
            canonical_common_dir: "e:/ws/alpha-core/.git".into(),
            primary_worktree_id: Some("wt_a".into()),
            worktree_ids: vec!["wt_a".into()],
        });
        ws.worktrees.push(WorkspaceWorktree {
            id: "wt_a".into(),
            repository_id: "repo_a".into(),
            name: "alpha-core".into(),
            path: "E:/ws/alpha-core".into(),
            canonical_path: "e:/ws/alpha-core".into(),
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
        });

        let raw_ops = vec![
            WorkspaceOperation {
                id: "op_status".into(),
                kind: "status-refresh".into(),
                scope: "workspace".into(),
                background: false,
                target_ids: vec!["wt_a".into()],
                state: OperationState::Succeeded,
                progress: 100,
                succeeded: 1,
                failed: 0,
                message: "完成".into(),
                started_at: Some("2026-10-01T10:00:00Z".into()),
                finished_at: Some("2026-10-01T10:00:01Z".into()),
                retry_command: None,
            },
            WorkspaceOperation {
                id: "op_fetch".into(),
                kind: "批量获取远程引用 (Fetch)".into(),
                scope: "command".into(),
                background: false,
                target_ids: vec!["alpha-core".into()],
                state: OperationState::Interrupted,
                progress: 50,
                succeeded: 0,
                failed: 0,
                message: "上次会话退出时该操作未完成".into(),
                started_at: Some("2026-10-01T10:01:00Z".into()),
                finished_at: None,
                retry_command: None,
            },
        ];

        let recovered = normalize_recovered_operations(raw_ops, &ws);
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].kind, "fetch");
        assert_eq!(recovered[0].target_ids, vec!["repo_a:wt_a".to_string()]);
        assert!(
            recovered[0]
                .message
                .contains("Fetch 在上次应用退出时被中断")
        );
        assert!(recovered[0].message.contains("请以刷新后的仓库状态为准"));
    }
}
