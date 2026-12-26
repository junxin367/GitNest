# GitNest 全量补齐与 `DESIGN.md` 对齐后代码复核修复清单（Round 2 Polish）

- **创建日期**：2026-12-23
- **复核范围**：`crates/gitnest-{core,git,storage,runtime,desktop}` 全部 40 个 `.rs` 源文件
- **硬性门禁**：全仓所有 Rust 函数严格 `< 300` 行（`architecture_guard.rs`），`cargo test --workspace` 与 `cargo build --workspace` 达到 **0 errors, 0 warnings**，不触碰原 TS 基线与 `DESIGN.md`。

## 1. [P0 主题架构] `GitNestPalette` 全局真源化与 12 套预设文字色派生 (`crates/gitnest-desktop/src/theme.rs`, `app.rs`, `worktree_branch_view.rs`)

- **问题根因**：
  - `derive_palette` 根据自定义/预设 `background_color` 派生了 `surface`、`surface_2`、`surface_3`、`surface_hover`、`border_soft`、`rail`，但未将 `GitNestPalette` 存入 GPUI `Global`；
  - `GitNestPalette::from_cx(cx)` 仅从 `cx.theme()` 取了 `background/sidebar/title_bar/primary/border/foreground`，其余字段通过 `..base` 回退到了默认深海蓝 `Self::dark()`（`#151f2d` / `#1b2738` / `#0c121b`）或默认浅色 `Self::light()`，导致切换到 Gruvbox (`#282828`)、Dracula (`#282a36`)、Catppuccin (`#1e1e2e`)、Solarized Light (`#fdf6e3`) 等预设时，画布变了但所有卡片、侧边导航轨与悬停行仍残留冷蓝色阶；同时预设定义的 `text_hex` 未参与派生。
- **修复要求**：
  1. 为 `GitNestPalette` 实现 `impl gpui_kit::Global for GitNestPalette {}`；
  2. `derive_palette(polarity, ui_color, background_color, text_color)` 增加可选 `text_color: Option<&str>`：当传入合法 `#RRGGBB`（如 12 套预设的 `preset.text_hex`）时，用该颜色派生 `p.text`、`p.text_soft`（向 `canvas` 混合 `18%`）与 `p.muted`（向 `canvas` 混合 `42%`）；
  3. 在 `apply_app_theme_with_colors` 中完成 `Theme::update` 后调用 `cx.set_global(p)`；`GitNestPalette::from_cx(cx)` 优先调用 `cx.try_global::<GitNestPalette>().copied()`，仅在未初始化时回退默认调色板；
  4. `apply_theme_preset` 传入 `Some(preset.text_hex)`（并在匹配预设 `preset_name` 时自动关联对应 `THEME_PRESETS` 的 `text_hex`），新增单元测试断言 Gruvbox 与 Solarized Light 派生后的 `surface` / `rail` / `text` 与宿主底色色系一致、绝不回退 `#151f2d`。

## 2. [P0 交互闭环] `远端与标签管理` 行内编辑与变更后实时刷新 (`crates/gitnest-desktop/src/repo_mgmt_dialog.rs`)

- **问题根因**：
  - `RepoManagementPanel` 仅在打开时读取一次静态 `remotes` / `tags` 快照，执行新增/修改/删除后弹窗列表不刷新；
  - Remote 行的「重命名」按钮隐式依赖顶部输入框已填新名字，未填时点击直接静默 `return` 无任何反馈，「改 URL」未填时则原样提交旧 URL。
- **修复要求**：
  1. 为 `RepoManagementPanel` 持有 `runtime: Arc<WorkspaceRuntime>`，并提供 `reload(&mut self, window: &mut Window, cx: &mut Context<Self>)` 异步重新拉取 `load_remotes_and_tags` 更新面板数据；
  2. 增加显式编辑状态 `editing_remote: Option<String>`：点击某远端行的「编辑 / 重命名」时，将该远端的 `name` 与 `fetch_url` 自动回填并聚焦到顶部输入框，顶部主按钮切换为「保存修改（重命名 / 更新 URL）」并附带「取消编辑」次按钮；
  3. 在 `RepoManagementPanel` 内执行 Remote 新增/重命名/改 URL/删除与 Tag 推送/删除时，在命令执行完毕回调中自动调用 `panel.reload(...)` 与 `app.sync_from_runtime(cx)`，无需关闭重开弹窗即可看到最新列表。

## 3. [P1 多显示器窗口状态] 保留合法负坐标并校验在线屏幕交集 (`crates/gitnest-desktop/src/main.rs`)

- **问题根因**：
  - `main.rs:86` 使用了 `st.bounds.x.max(0)` 与 `st.bounds.y.max(0)`，当副屏位于主显示器左侧或上方时（Windows 合法负坐标，如 `x = -1920`），重启后会把窗口强制拽回主屏 `(0, 0)`。
- **修复要求**：
  - 移除 `.max(0)` 钳制；编写辅助函数校验保存的矩形 `(x, y, width.max(1080), height.max(680))` 是否与 `cx.displays()` 中任一显示器的 `bounds()` 存在至少 `120x80` 像素的可见交集（若 `cx.displays()` 为空则直接信任保存坐标）；有交集则原样保留正负坐标恢复，无交集（外接屏已断开）则回退 `Bounds::centered`。

## 4. [P1 功能细节闭环] 全局搜索切分支、侧栏元素 ID 与首选编辑器、工作流 `Skip` 按类型显隐、可拖拽分隔条 (`global_search.rs`, `sidebar.rs`, `diff_workbench.rs`, `commit_diff_drawer.rs`)

1. **`global_search.rs`**：
   - 将所有 `.to_ascii_lowercase()` 升级为 Unicode 安全的 `.to_lowercase()`（同步覆盖 `sidebar.rs`、`diff_workbench.rs`、`repo_mgmt_dialog.rs` 的搜索过滤），确保中文目录/分支/备注大小写混合检索一致；
   - `GlobalSearchItem::Branch { target, branch, .. }` 回车执行时：先激活 `target`，若该分支不是当前已检出分支，则自动调用 `app.request_command_with_preflight(GitNestCommand::SwitchBranch { target, branch }, window, cx)`。
2. **`sidebar.rs`**：
   - 移除 `sidebar.rs:608` 分组标题内部重复的静态 `.id("sidebar-ws-switcher-open")`（避免与顶部切换器及多分组间 `ElementId` 冲突）；
   - `build_sidebar_row_context_menu`（及 `workspace_view.rs` 矩阵行右键菜单）第一项不要写死 `ExternalToolKind::VsCode ("在 VS Code 中打开")`，改为选取 `discovered_tools` 中首个本机可用编辑器（无探测结果时回退 `Explorer`），菜单文案动态显示 `format!("在 {} 中打开", editor_kind.label())`。
3. **`diff_workbench.rs` & `commit_diff_drawer.rs`**：
   - `render_active_workflow_banner` 中仅在 `matches!(wf.kind, WorkflowKind::RebaseInteractive | WorkflowKind::RebaseApply | WorkflowKind::CherryPick | WorkflowKind::Revert)` 时渲染 `跳过 (Skip)` 按钮（`Merge` 与 `Bisect` 不显示无效的 `Skip`）；
   - 变更页左栏「上方文件树」与「下方提交输入区」改用 `gpui_kit::component::resizable::v_resizable` 实现平滑鼠标上下拖拽调节高度；`CommitDiffDrawer` 左侧边框增加 `4px` `cursor_col_resize` 鼠标拖拽调宽手柄（同时保留顶部紧凑微调与关闭按钮），调宽结果限制在 `360..=800px` 并持久化到 `settings.diff.commit_detail_width`。

## 5. [P1 `DESIGN.md` 第 11 节 34 项清单残余点全面清零] (`dialogs.rs`, `app.rs`, `repo_mgmt_dialog.rs`, `diff_workbench.rs`, `history_view.rs`, `inspector.rs`, `worktree_branch_view.rs`)

1. **第 43.1 & 39.4 条（独立按钮零悬停高亮 + 同行严格等高 + `min_w >= 1.5 * h`）**：
   - 全仓清查所有残留的 `Button::new(...).outline()`、`Button::new(...).ghost()` 与同行混搭的 `.xsmall()`：
     - `app.rs`（`open_rename_branch_dialog`、`open_set_upstream_dialog`、`open_rename_group_dialog`、`open_preflight_confirmation_dialog`、`open_create_workspace_dialog`、`open_rename_workspace_dialog`、`open_clone_or_init_dialog`、`open_create_branch_dialog`、`open_create_worktree_dialog`）弹窗内 `Input` 统一 `CONTROL_H_REGULAR (36px)`，底部取消/确认按钮统一使用 `flat_bordered_button(..., CONTROL_H_REGULAR, ...)` 与 `style_rect_button(..., CONTROL_H_REGULAR, ...)`；
     - `dialogs.rs`（`IgnoreDialogPanel`、`HistoryOpPanel`）、`repo_mgmt_dialog.rs`（Tab 切换、新增 Remote 行、Remote/Tag 行操作按钮）、`diff_workbench.rs`（工作流横幅 `wf-abort` 改为 `CONTROL_H_COMPACT 32px` 与同行 `Continue/Skip` 等高；提交区 `Amend` / `提交` 统一 `CONTROL_H_COMPACT` + `flat_bordered_button` / `style_rect_button`；Diff 顶栏搜索框与上下文/换行/单双栏按钮统一 `CONTROL_H_COMPACT 32px` 且零悬停变色）、`inspector.rs`、`worktree_branch_view.rs`（Stash 操作按钮、设置页测试连接/保存/间隔分段按钮）全部收口到 `ui_primitives` 无悬停原语。
2. **第 41 条（持续 `Selected/Active` 状态优先于瞬时 `Hover`）**：
   - 在 `global_search.rs:361`、`sidebar.rs:381, 723`、`diff_workbench.rs:694`、`history_view.rs:291`、`inspector.rs:1133`、`worktree_branch_view.rs:671, 855` 等列表/导航行上，统一改为 `.when(!is_selected, |d| d.hover(|s| s.bg(p.surface_hover)))`，防止悬停底色覆盖当前选中高亮语义。
3. **第 56 & 46.1 条（纯图标按钮必带 Tooltip + 禁用主操作说明原因）**：
   - 为 `diff_workbench.rs` 中的单文件行操作按钮 `chg-act-*`（`"暂存此文件"` / `"取消暂存此文件"`）、目录行操作按钮、`diff-prev-hunk`（`"上一处差异"`）、`diff-next-hunk`（`"下一处差异"`）以及 `worktree_branch_view.rs` 中的 `st-drop`（`"永久删除此 Stash"`）补齐 `.tooltip(...)`；
   - 为 `btn-submit-commit` 与 `btn-amend-commit` 禁用态补齐业务原因 `.tooltip(...)`（如 `"请先暂存变更文件并填写提交标题"` / `"请先填写新的提交标题"`），并为 `open_preflight_confirmation_dialog` 中因 `blocked` 禁用的「确认执行」按钮补齐阻断原因 Tooltip。
4. **第 86 条（信息弹窗左语义图标 + 右纵向标题与说明）**：
   - `dialogs.rs` 中的 `open_version_about_dialog` 改为左侧 `40x40` 主题色语义图标块 + 右侧纵向排列标题、版本标签与环境信息。
5. **第 104 / 105 条（业务空状态 `Empty` 与筛选无结果 `No Search Results` 严格分离）**：
   - `diff_workbench.rs`：当仓库本身无任何未提交变更（`snapshot.total_changes() == 0`）时渲染 `empty_state_block("工作区干净", "当前工作目录没有未提交的文件变更。")`；当仓库有变更但被 `changes_file_filter_input` 过滤为空时渲染 `no_results_state_block` 并提供「清除文件筛选」按钮；
   - `history_view.rs`：当无任何筛选条件且 `history_rows.is_empty()` 时渲染 `empty_state_block("当前仓库尚无提交记录", "在变更页暂存文件并完成首次提交后，提交图谱将显示在这里。")`；仅当存在关键字/作者/路径/特定引用筛选时渲染带「清除筛选条件」的 `no_results_state_block`。
