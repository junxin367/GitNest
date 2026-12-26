# GitNest 新版对齐旧版：主台账索引

## 1. 基线与全局元数据

- **旧版基准提交**：`367c610`（`apps/desktop`、`packages` 只读，`git status --porcelain -- apps packages` 为空）
- **新版起始提交**：`3c838a2`（工作分支：`refactor/gpui-parity`）
- **主动移除不恢复项**：代码分析（LSP）与 MCP 服务（`734346c`）
- **`DESIGN.md` Git 对象哈希（`git hash-object DESIGN.md`）**：`a71876ab4d401b1aac97940a7f01570493629f4f`
- **初始中文文案差异统计（`scripts/parity/strings.mjs` 首次运行）**：
  - 旧版有、新版没有的唯一中文文案：`1501` 条（输出于 `temp/parity/strings/legacy-only.md`）
  - 新版有、旧版没有的唯一中文文案：`710` 条（输出于 `temp/parity/strings/new-only.md`）
- **旧版全量核对覆盖**：63 个界面文件（`.tsx`）、76 个 IPC 通道、5 个 IPC 事件、113 个测试文件、第 6 节全部已核实缺口均已 100% 映射入下方 12 份模块台账（准备时总行数：**188** 行）。

## 2. 当前所处阶段

- **当前全局阶段**：**已完成（100%）** — 阶段一 `3.2.1～3.2.8`（含模块 0 `0-common` `35/35` 条）、阶段二全部 11 个业务模块（`1 → 2 → 3 → 11 → 5 → 4 → 6 → 7 → 9 → 8 → 10`，合计 12 个模块 **`188/188` 条 `已对齐`**）均已通过模块级 8.1 合成核对并归档；第 8.2 节终审 7 项全局核对、5 条跨模块双端实机闭环（`scripts/parity/12-final-audit.mjs`）以及槽位 `12`（`19542` / `19543`）独立全量双端盲审与修复回归全部通过（整体结论：**已完成**）。
- **阶段二开工顺序**：`1 → 2 → 3 → 11 → 5 → 4 → 6 → 7 → 9 → 8 → 10`（独立盲审环境使用序号 `12`）。

## 3. 模块进度与文件归属总表

> 注：已完成 3.2.5 拆分与 3.2.7 校验；下表非共用文件严格遵循“**一个文件只归一个模块**”（模块 0 的 5 个通用界面文件在模块 0 完成后列入共用通用组件供后续模块复用）。

| 序号 | 模块名称 | 台账文件 | 阶段 | 准备时行数 | 当前行数 | 端口（旧/新） | 专属归属文件（一文件一模块） |
|---|---|---|---|---:|---:|---|---|
| 0 | 公共部分：标题栏、活动栏、状态栏、通用组件、全局快捷键、加载和错误状态 | `docs/parity/0-common.md` | `已通过` | 35 | 35 | `19422` / `19423` | `crates/gitnest-desktop/src/chrome.rs`, `crates/gitnest-desktop/src/ui_primitives.rs`, `crates/gitnest-desktop/src/menu_popover.rs`, `crates/gitnest-desktop/src/icons.rs`, `crates/gitnest-desktop/src/theme.rs` |
| 1 | 变更、提交、储藏 | `docs/parity/1-changes-commit-stash.md` | `已通过` | 31 | 31 | `19432` / `19433` | `crates/gitnest-desktop/src/diff_workbench.rs`, `crates/gitnest-desktop/src/changes_dialogs.rs`, `crates/gitnest-runtime/src/service_changes.rs`, `crates/gitnest-git/src/client_changes.rs` |
| 2 | 历史与提交操作 | `docs/parity/2-history-workflow.md` | `已通过` | 24 | 24 | `19442` / `19443` | `crates/gitnest-desktop/src/history_view.rs`, `crates/gitnest-desktop/src/commit_diff_drawer.rs`, `crates/gitnest-desktop/src/history_dialogs.rs`, `crates/gitnest-runtime/src/service_history.rs`, `crates/gitnest-git/src/client_history.rs`, `crates/gitnest-git/src/dag.rs` |
| 3 | 仓库头部、同步、概览、右侧详情 | `docs/parity/3-repo-header-sync-overview-inspector.md` | `已通过` | 20 | 20 | `19452` / `19453` | `crates/gitnest-desktop/src/repo_workbench.rs`, `crates/gitnest-desktop/src/inspector.rs`, `crates/gitnest-runtime/src/service_commands.rs`, `crates/gitnest-runtime/src/preflight.rs`, `crates/gitnest-runtime/src/external.rs`, `crates/gitnest-git/src/client_sync.rs` |
| 4 | 分支、远程、标签 | `docs/parity/4-branches-remotes-tags.md` | `已通过` | 13 | 13 | `19462` / `19463` | `crates/gitnest-desktop/src/branches_view.rs`, `crates/gitnest-desktop/src/repo_mgmt_dialog.rs`, `crates/gitnest-runtime/src/service_branches.rs`, `crates/gitnest-git/src/client_branches.rs` |
| 5 | Worktrees（单仓和跨仓） | `docs/parity/5-worktrees.md` | `已通过` | 11 | 11 | `19472` / `19473` | `crates/gitnest-desktop/src/worktrees_view.rs`, `crates/gitnest-runtime/src/service_worktrees.rs`, `crates/gitnest-git/src/client_worktrees.rs` |
| 6 | 侧栏与 Workspace 管理 | `docs/parity/6-sidebar-workspace.md` | `已通过` | 13 | 13 | `19482` / `19483` | `crates/gitnest-desktop/src/sidebar.rs`, `crates/gitnest-runtime/src/service_workspace.rs`, `crates/gitnest-runtime/src/scanner.rs`, `crates/gitnest-runtime/src/watcher.rs` |
| 7 | Workspace 概览、仓库、活动 | `docs/parity/7-workspace-overview-repos-activity.md` | `已通过` | 7 | 7 | `19492` / `19493` | `crates/gitnest-desktop/src/workspace_view.rs`, `crates/gitnest-runtime/src/service_refresh.rs` |
| 8 | 操作中心 | `docs/parity/8-operations.md` | `已通过` | 7 | 7 | `19502` / `19503` | `crates/gitnest-desktop/src/operations_view.rs`, `crates/gitnest-runtime/src/service_operations.rs` |
| 9 | 设置 | `docs/parity/9-settings.md` | `已通过` | 10 | 10 | `19512` / `19513` | `crates/gitnest-desktop/src/settings_view.rs`, `crates/gitnest-runtime/src/service_settings.rs`, `crates/gitnest-storage/src/dpapi.rs`, `crates/gitnest-storage/src/stores.rs` |
| 10 | 全局搜索 | `docs/parity/10-global-search.md` | `已通过` | 7 | 7 | `19522` / `19523` | `crates/gitnest-desktop/src/global_search.rs` |
| 11 | 系统集成 | `docs/parity/11-system-integration.md` | `已通过` | 10 | 10 | `19532` / `19533` | `crates/gitnest-desktop/src/diff_standalone.rs`, `crates/gitnest-desktop/src/about_dialog.rs`, `crates/gitnest-runtime/src/service_auto_fetch.rs`, `crates/gitnest-storage/src/registry.rs` |

## 4. 共用文件清单

- **工作区与清单配置**：`Cargo.toml`、`crates/*/Cargo.toml`（修改依赖后须去掉 `--locked` 编译一次重新生成 `Cargo.lock` 并在汇报中写明）
- **核心领域契约（`gitnest-core`，已在 3.2.6 一次加齐字段）**：`crates/gitnest-core/src/lib.rs`、`error.rs`、`git.rs`、`operations.rs`、`settings.rs`、`workspace.rs`
- **桌面端入口与全局壳层状态**：`crates/gitnest-desktop/src/main.rs`、`crates/gitnest-desktop/src/app.rs`
- **底层共用底座（结构体定义、进程执行器、解析器与原子存储）**：`crates/gitnest-git/src/lib.rs`、`client.rs`、`parsers.rs`、`process.rs`；`crates/gitnest-runtime/src/lib.rs`、`service.rs`；`crates/gitnest-storage/src/lib.rs`、`atomic_json.rs`
- **模块 0 通用组件（模块 0 通过后供模块 1～11 复用，子代理不擅改其他模块依赖的公共行为）**：`crates/gitnest-desktop/src/chrome.rs`、`ui_primitives.rs`、`menu_popover.rs`、`icons.rs`、`theme.rs`
- **测试仓库装载工具与架构门禁（只读门禁，严禁放宽）**：`crates/gitnest-desktop/src/debug_bridge.rs`、`crates/gitnest-desktop/tests/architecture_guard.rs`
