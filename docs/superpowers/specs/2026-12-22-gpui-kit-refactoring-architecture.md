# GitNest 纯 Rust (`longbridge/gpui-kit 1.1`) 重构架构与构建说明

## 1. 重构分层拓扑（五层六边形边界）

| Crate 路径 | 对标原 TS 子包 | 核心职责与硬性边界 |
| :--- | :--- | :--- |
| `crates/gitnest-core` | `git-core` + `workspace-core` + `contracts` | 纯领域模型（`Workspace` v2、`WorkspaceCatalog` v3、`RepositoryTarget` 双一等公民、`CommandPreflight`、DAG 节点），零 OS / UI 运行时耦合 |
| `crates/gitnest-git` | `git-cli` | Windows 无黑框 (`CREATE_NO_WINDOW`) `git.exe` 调度器、只读免锁 (`GIT_OPTIONAL_LOCKS=0`) 隔离、Porcelain v2 (`-z`) 与 Worktree 解析器、O(N*W) 连续 2D 提交拓扑轨道算法 |
| `crates/gitnest-storage` | `persistence-json` + `safeStorage` | 临时文件原子替换 `AtomicJsonStore`、100% 兼容既有 `%APPDATA%\GitNest` 数据目录、Windows DPAPI (`CryptProtectData`) 内存清零凭据保险箱、3 MiB 脱敏轮转日志 |
| `crates/gitnest-runtime` | `application` + `main/services` | 多目录递归去重 `WorkspaceScanner`、两阶段 60s TTL `PreflightEngine`、6 路并发状态刷新与每仓互斥队列（含 `yield_background_fetch` 锁避让）、防 `.lock` 抖动的文件监听与自动 Polling 降级、克制型 AI 提交草稿生成 |
| `crates/gitnest-desktop` | `apps/desktop` (`gpui-kit = "1.1.0"`) | 120Hz 原生 GPU 桌面工作台（锁定默认官方 GPUI 后端规避 Windows `gpui-fast` VSync 重绘问题），支持拖拽导入目录、KPI 多仓批处理矩阵、原生三路冲突可视化解决 `Diff`、连续贝塞尔提交关系图谱 |

## 2. UI 与交互体验升级清单

1. **一体化原生标题栏与全局快速调度**：标题栏直出 Workspace 切换器、全仓健康胶囊（总仓/总树、变更数、待同步数、冲突阻断数）、**一键全仓 Fetch / 全仓快进拉取**、`Ctrl+K` 全局仓库/Worktree 快速跳转面板与深浅极性即时切换。
2. **父子嵌套式多 Worktree 侧边栏**：同一仓库下的关联 Linked Worktree 直接作为主仓库的折叠子项呈现（附带分支、锁定图标、`↑ahead ↓behind` 与未提交计数），配合顶部五维快速筛选胶囊（`全部 / 有变更 / 待同步 / 有冲突 / 多工作树`），彻底消除切错目录风险。
3. **可交互 KPI 多仓库批处理矩阵**：点击顶部任意 KPI 指标卡即可联动过滤下方多仓矩阵；支持多选或一键勾选全部「待同步项」，批量执行 `Fetch`、`Pull --ff-only`、`Push` 与 `Worktree Prune`，默认自动将有冲突和有变更的仓库置顶。
4. **原生 120Hz `Diff` + 三路冲突可视化解决**：直接采用 `gpui_kit::component::diff::{Diff, DiffState, DiffFile}`，支持单栏 `Unified` / 并排 `Split` 切换与上下文折叠；遇到合并/变基冲突文件时自动启用 `DiffFile::parse_conflicts`，在代码行内直接点击 `Accept Current / Incoming / Both` 后一键写回文件并完成 Stage，联动顶部 Rebase/Merge `Continue / Skip / Abort` 横幅。
5. **连续贝塞尔 2D 提交图谱与无噪音操作中心**：使用 GPUI `canvas()` + `PathBuilder` 绘制平滑三次贝塞尔分叉/合并轨道，并用专属琥珀菱形区分 `Stash` 节点；右侧滑出式 `Sheet` 操作中心仅记录用户主动操作并支持实时取消，后台自动刷新静默隔离。

## 3. Windows 编译与启动指南

### 环境要求
- Windows 10 (1809+) 或 Windows 11 x64
- Visual Studio 2022 Build Tools（勾选 **使用 C++ 的桌面开发** + Windows SDK）
- CMake（已在 `PATH` 中）与 Git for Windows
- Rust **1.100 或更高版本**，使用 `x86_64-pc-windows-msvc` 工具链（`gpui-kit 1.1` 依赖 `str::trim_prefix` 稳定特性）

### 常用命令

```powershell
# 1. 运行核心解析器与 DAG 拓扑图单元测试
cargo test -p gitnest-core -p gitnest-git -p gitnest-storage

# 2. 开发模式运行原生 GPU 桌面客户端（自动无缝读取现有 %APPDATA%\GitNest 工作区）
cargo run -p gitnest-desktop

# 3. 构建经过 LTO 与符号裁剪的正式版单文件原生程序
cargo build --release -p gitnest-desktop

# 4. 若在虚拟机或特殊双显卡环境下遇到 DirectX 驱动兼容问题，可随时启用 CPU 脏矩形渲染兜底：
$env:GPUI_RENDERER="software"
cargo run -p gitnest-desktop
```
