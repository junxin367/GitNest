# GitNest `gpui-kit v1.1.0` 全量功能补齐与最新 `DESIGN.md` 交互规范对齐方案

- **创建日期**：2026-12-23
- **目标代码库**：`E:\code\junes\github\GitNest` (`crates/gitnest-{core,git,storage,runtime,desktop}`)
- **参考基线**：原版 TypeScript 实现 (`apps/desktop/src/**`、`packages/**`) 与根目录最新 **`DESIGN.md`**（第 1～11 节，共 115 条规范 + 检查清单）
- **铁律约束**：
  1. 严禁修改或删除原 TypeScript 基线（`package.json`、`packages/*`、`apps/desktop`、`DESIGN.md`）。
  2. 严禁重新引入 commit `734346c` 已主动移除的 `code-analysis` (LSP) 与 `mcp-server`。
  3. 严禁在 Windows 启用 `gpui-fast` 特性（规避 `longbridge/gpui-kit#4880` VSync 刷屏缺陷）。
  4. 全仓所有 Rust 函数体严格 **`< 300` 行**（由 `crates/gitnest-desktop/tests/architecture_guard.rs` 强制守卫），保持 `0 errors, 0 warnings`。
  5. 100% 向后兼容 `%APPDATA%\GitNest` 与 `%APPDATA%\@gitnest\desktop` JSON/DPAPI 持久化文件。

---

## 第一阶段（Phase 1）：全量补齐重构后缺失的 20 项细节、操作、弹窗与运行时服务

### 1.1 全局搜索与命令面板 (`Ctrl+K` — 对齐 `GlobalSearchDialog.tsx` & `useWorkspaceChangedFiles.ts`)
- **跨全仓四合一检索**：在 `app.rs`（或抽离独立模块 `crates/gitnest-desktop/src/global_search.rs`）将当前仅搜仓库的 `QuickJumpPanel` 升级为完整 `GlobalSearchDialog`：
  1. **仓库与 Worktree**：匹配仓库名、Worktree 名、路径，回车直接进入该仓库。
  2. **跨仓未提交变更文件**：实时汇总 `runtime_snap.snapshots` 中所有仓库的 `changes: Vec<ChangedPath>`，搜索文件路径时展示所属仓库与变更状态（已暂存/修改/冲突/未跟踪），回车**直接切换到该仓库的 `变更` 页签并自动打开该文件的 Diff**。
  3. **分支快速定位**：匹配各仓库当前分支与已缓存本地分支。
  4. **全局快捷命令**：内置命令项 `Fetch 全部仓库`、`刷新全部仓库状态`、`切换深色/浅色主题`、`打开操作中心`、`打开应用设置`、`新建 Workspace`、`添加目录`。
- **键盘交互**：`↑` / `↓` 循环移动高亮项，`Enter` 执行跳转/命令并关闭，`Esc` 关闭并回焦触发控件。

### 1.2 变更工作台 (`Changes` — 对齐 `DiffWorkspace.tsx`、`DiffFileNavigator.tsx`、`DiffFileContextMenu.tsx`、`RepositoryStashBrowser.tsx`)
- **列表 (`list`) / 目录树 (`tree`) 双视图与目录级批量操作**：
  - 左侧文件导航栏顶部增加 `列表 / 目录树` 视图切换按钮与 `折叠全部目录 / 展开全部目录` 按钮，联动并持久化 `settings.diff.file_view`、`settings.diff.tree_directories_collapsed` 及单仓 `repository_file_browsing`。
  - 在 `tree` 模式下按 `/` 构建层级目录节点，目录行支持一键**整目录暂存 / 取消暂存 / 丢弃**。
  - 增加变更文件名及 Diff 内容关键字过滤框。
- **每仓库独立提交草稿记忆 (`useRepositoryCommitDraft`) 与 TAPD 关键字自动前缀**：
  - 在 `GitNestApp` 中使用 `HashMap<String, CommitDraftState>`（Key 为 `format!("{}:{}:{}", workspace_id, repo_id, worktree_id)`）保存每个工作树独立的 `subject`、`body` 与 `push_after_commit`，切换仓库时自动保存旧仓草稿并恢复新仓草稿。
  - 侧栏 Workspace 右键菜单增加 **「设置 TAPD 关键字」** 弹窗（持久化在 `settings.extra` 或工作区偏好中），配置后提交或填入标题时按原版 `tapdKeywordPreferences.ts` 规则补齐前缀。
  - 左下角提交区与上方文件导航区之间使用 `gpui_kit::component::resizable`（或拖拽分隔条）支持调节高度并持久化 `settings.diff.commit_panel_height` (`180..=420`)。
- **完整变更文件右键菜单 (`DiffFileContextMenu`) 与忽略规则弹窗 (`RepositoryIgnoreDialog`)**：
  - 右键任意变更文件提供：`暂存 / 取消暂存`、`丢弃更改`（二次危险确认）、`查看文件历史 (--follow)`、**`添加到忽略列表...`**、`在默认外部编辑器打开`、**`在资源管理器中定位并选中`**（Windows 调用 `explorer.exe /select,"<完整路径>"`）、`复制相对路径`、`复制绝对路径`。
  - 新增 **`RepositoryIgnoreDialog`**：提供三种规则预设单选（精确路径 `/path/to/file`、所在目录 `dir/`、后缀通配 `*.ext`）+ 写入目标选择（仓库共享 `.gitignore` vs 本地私有 `.git/info/exclude`），在 `gitnest-git` / `gitnest-runtime` 实现幂等追加写入并刷新状态。
- **原位 Stash 浏览器切换与创建 Stash 参数弹窗 (`RepositoryStashBrowser` / `RepositoryStashActions`)**：
  - 在变更页顶栏增加 `Stash (N)` 辅助视图切换按钮，点击后可在变更工作台内原位浏览 Stash 条目及单文件 Diff（支持 Apply / Pop / Drop / 从 Stash 创建分支）。
  - 点击「存入 Stash」时弹出参数对话框：支持填写自定义 Stash 说明、勾选「包含未跟踪文件 (`-u`)」。

### 1.3 进行中 Git 工作流恢复横幅 (`RepositoryWorkflowToolbar.tsx` & `RepositoryWorkflowDialog.tsx`)
- 当 `snapshot.workflow.kind.is_active()`（处于 `Merge` / `RebaseInteractive` / `RebaseApply` / `CherryPick` / `Revert` / `Bisect`）时，在 `变更` 与 `历史` 页顶部渲染醒目的工作流状态横幅（展示当前进度如 `Rebase 2/5` 及冲突计数）：
  - **`继续 (Continue)`**：当无剩余未解决冲突（`conflicted == 0`）时可用；在 `gitnest-git` 读取 `.git/MERGE_MSG` 或 `.git/rebase-merge/message` 预填草稿弹窗，确认后执行 `git merge --continue` / `git rebase --continue` / `git cherry-pick --continue` / `git revert --continue`（注入 `GIT_EDITOR=true` 防止阻塞终端）。
  - **`跳过此提交 (Skip)`**：针对 Rebase / Cherry-pick / Revert 支持 `--skip`。
  - **`中止并回滚 (Abort)`**：二次确认后执行 `--abort` 恢复原工作区。

### 1.4 提交历史全量右键菜单、参数弹窗与可调宽 `CommitDiffDrawer` (`RepositoryHistoryMenu.tsx`、`RepositoryHistoryOperationDialog.tsx`、`App.tsx:1081`)
- **历史视图与 `DetailInspector` + `CommitDiffDrawer` 布局对齐**：
  - `history_view.rs` 顶部筛选栏支持按分支/Tag/全部引用切换（`All Branches` / `HEAD` / 具体本地或远程分支 / Tag）及「加载更多」分页（突破固定 200 条上限）。
  - 主列表默认全宽展示 2D 贝塞尔提交图谱；选中提交时自动展开右侧 `DetailInspector`；当在 `DetailInspector` 切换到 `变更文件 (N)` 并点击具体文件时，在主区右侧展开**可拖拽调宽的 `CommitDiffDrawer`**（宽度范围 `360px ~ 800px`，松手持久化到 `settings.diff.commit_detail_width`），按需加载该单文件 Patch。
- **提交历史右键上下文菜单 (`RepositoryHistoryMenu`) 与 `RepositoryHistoryOperationDialog`**：
  - 对任意提交行右键提供完整操作集：
    1. `从此提交新建分支...`
    2. `从此提交新建 Tag 标签...`（打开 **`RepositoryTagActionDialog`**：标签名、可选附注说明 `-a -m`、是否立即推送到远端）
    3. `检出此提交 (Checkout Detached HEAD)`（确认弹窗）
    4. `重置当前分支到此提交 (Reset)...`（打开 **`RepositoryHistoryOperationDialog`**：`Soft（保留暂存）` / `Mixed（保留工作区修改）` / `Hard（彻底丢弃未提交修改，高危红色警告）` 单选）
    5. `合并此提交到当前分支 (Merge)...`
    6. `变基当前分支到此提交 (Rebase)...`
    7. `拣选此提交 (Cherry-pick)` 及 `带选项拣选...`（支持勾选 `--no-commit` 仅应用到暂存区不自动提交；Merge 提交支持选择 `mainline` 父提交编号）
    8. `还原此提交 (Revert)` 及 `带选项还原...`（支持勾选 `--no-commit`）
    9. `在远程仓库查看`：在 `gitnest-git` 解析 `origin` URL（兼容 `git@github.com:org/repo.git`、`https://github.com/...`、GitLab、Gitee、Bitbucket），拼接 `/commit/<hash>` 并调用系统默认浏览器打开
    10. `复制 Commit ID` / `复制提交标题`

### 1.5 分支切换搜索弹窗、远端与标签管理、Worktree 批量管理 (`BranchSwitchDialog.tsx`、`RepositoryManagementDialog.tsx`、`WorktreeCommandDialog.tsx`)
- **`BranchSwitchDialog`（顶部切换分支搜索弹窗）**：
  - 点击 `RepositoryHeader` 的分支胶囊弹出带即时搜索框的弹窗；若某本地分支 `checked_out_worktree_path` 非空且不等于当前 Worktree 路径，**将该分支置灰禁用并标注「已在另一 Worktree 检出」**（对齐原版 `branchOccupiedElsewhere`）。
- **分支页高级操作 + `RepositoryManagementDialog`（Remotes & Tags 管理）**：
  - 分支页补齐：重命名本地分支 (`git branch -m`)、未合并分支强制删除 (`-D` 二次危险确认)、删除远程分支 (`git push <remote> --delete`)、设置/修改上游分支 (`git branch --set-upstream-to`)、将选定分支 Merge/Rebase 到当前分支。
  - 在仓库头部与分支页提供 **「远端与标签管理」** 入口，打开 `RepositoryManagementDialog`：支持查看/新增/修改 URL/重命名/删除 Remote（`git remote add/set-url/rename/remove`），以及查看/新建/删除/推送 Tag。
- **`WorktreeCommandDialog`（跨仓与单仓 Worktree 批量删除及锁定原因）**：
  - 新建 Worktree 时自动按仓库名+分支名生成同级默认建议目录路径；锁定 Worktree 时支持输入自定义 `lockReason`；支持多选 Worktree 执行批量安全移除预检弹窗。
- **`FileHistoryDialog`（单文件历史双栏对比弹窗）**：
  - 将单文件历史升级为左提交列表 + 右同屏单文件当次提交 Diff 预览的双栏容器弹窗。

### 1.6 设置页完整能力、本机外部工具自动探测、窗口状态记忆与定时自动同步
- **设置页补齐 (`ApplicationSettingsPage.tsx` & `themeColors.ts`)**：
  - **主题设置**：完整内置原版 12 套 `THEME_PRESETS`（默认深色、默认浅色、Tokyo Night、Catppuccin、Nord、Dracula、Gruvbox、Solarized Light、Monokai、One Dark、GitHub Light、Rosé Pine）色卡预览一键切换，并支持输入或选择自定义 `uiColor` 与 `backgroundColor`（实时注入 `Theme`）。
  - **AI 提交信息**：新增已保存 API Key 的 **显示/隐藏切换** 与 **「测试连接」** 按钮（发送最小探活请求校验 API URL / Model / Key 并反馈结果）。
  - **Git 策略**：Push 命令联动 `settings.git.push_strategy`（当远程分支有新提交导致快进拒绝时，支持按 `Rebase` 或 `Merge` 策略执行先同步再推送，或在预检弹窗中一键触发）；所有后台 `git.exe` 调用统一注入环境变量 `GIT_TERMINAL_PROMPT=0` 与 `GCM_INTERACTIVE=auto` 防止无控制台阻塞。
- **本机已安装外部编辑器与终端自动探测 (`external.rs`)**：
  - 启动或打开菜单时异步探测本机已安装的编辑器（`VS Code`、`Cursor`、`Windsurf`、`Trae`、`Zed`、`Visual Studio`、`JetBrains IDEs`、`Notepad++`、`Explorer`）与终端（`Windows Terminal`、`PowerShell 7 (pwsh)`、`Windows PowerShell`、`Command Prompt (cmd)`、`Git Bash`），菜单仅展示本机可用项（不可用项隐藏或明确标注原因）。
- **窗口状态持久化 (`settings/window-state.json`)、周期性 Auto-Fetch 与单实例/版本弹窗**：
  - 在 `gitnest-storage` 读写 `settings/window-state.json`（兼容原版 `{ x, y, width, height, isMaximized }`），启动时恢复上次窗口位置尺寸与最大化状态，窗口尺寸/位置变化或退出时原子保存。
  - 在 `WorkspaceRuntime` 启动后台定时 Auto-Fetch 循环：当 `settings.git.auto_fetch == true` 时按 `auto_fetch_interval_minutes`（最小 1 分钟）静默对当前 Workspace 去重执行后台 Fetch（绝不阻塞或覆盖用户正在操作的仓库锁）。
  - Windows 启动时通过命名 Mutex（或本地单实例文件锁）防止意外多开；补齐顶栏 `帮助 -> 反馈问题` 浏览器外链与完整 `VersionDialog` 版本关于弹窗；侧栏分组支持上移/下移调整顺序并持久化到 `workspace.groups`。

---

## 第二阶段（Phase 2）：严格按最新 `DESIGN.md`（第 1～11 节）全局校准 UI 与交互细节

在第一阶段功能全部就位并通过测试后，对照根目录最新 `DESIGN.md` 执行全界面系统级交互与视觉校准（将公共规则沉淀到 `theme.rs` 与统一 UI 辅助原语 `ui_primitives.rs` 中，严禁在各页面散落硬编码）：

### 2.1 全局 `Theme`、内描边、顶部居中 Toast 与 Tooltip 悬停延迟 (`theme.rs` & `main.rs`)
1. **全局字号与圆角基准（第 2.1 节）**：
   - `theme.font_size = px(14.)`（正文 `14px`、辅助 `12px`、强调 `16px`、区块标题 `18px`、页面标题 `24px`）；
   - `theme.radius = px(8.)`（常规圆角 `8px`、小圆角 `4px`、大圆角 `theme.radius_lg = px(12.)`）；
   - 普通卡片仅用背景色阶与 `1px` 边框分隔，不叠加多余阴影（第 11 条）。
2. **统一内描边 Inside Stroke（第 42.1、42.2 条）**：
   - 在 `Theme::update` 中设置 **`theme.focus_ring = false`**，使所有带边框表单控件聚焦/错误/选中时统一使用不占外部空间的 `1px` 内描边，切换状态时外框宽高与内容位置零跳动；校验错误且聚焦时仅显示单圈错误色描边并在字段附近给出文字修正说明（第 52 条）。
3. **全局 Toast 顶部居中（第 59、84 条）**：
   - 在 `Theme::update` 中设置 **`theme.notification.placement = gpui_kit::Anchor::TopCenter`**，所有非阻断全局操作反馈统一从窗口顶部居中弹出。
4. **Tooltip `>= 300ms` 悬停意图延迟（第 57 条）**：
   - 在 `main.rs` 初始化时设置 `cx.set_global(gpui_kit::component::tooltip::TooltipDefaults::new().with_show_delay(Duration::from_millis(380)).with_grace_period(Duration::from_millis(240)))`，严禁零延迟闪出气泡；所有纯图标按钮必须具备可识别 `tooltip`（第 56 条），且禁用按钮存在业务原因时通过 Tooltip 或附近说明告知原因（第 46、46.1、82 条）。

### 2.2 悬停高亮克制准则（第 43.1 条）与普通 Button `darkAdapt` 色彩/尺寸规范（第 14、168～208 条）
1. **单独成块控件零悬停高亮，连续紧邻选项保留悬停高亮（第 43.1 条）**：
   - **禁止悬停高亮**：所有普通按钮、图标按钮（**包含 `ActivityRail` 纵向纯图标按钮、顶部下拉触发按钮**）、输入框、开关、复选框、独立成块卡片及只读不可点击内容，鼠标移入时**仅显示 `pointer` 手型光标（只读内容保持默认箭头），不改变背景色、边框、透明度或缩放**！在 `theme.rs` 中将 `button_hover = button`、`button_primary_hover = button_primary`、`primary_hover = primary`、`secondary_hover = secondary`、`danger_hover = danger` 设为与静止态一致，并移除独立卡片/触发按钮上多余的 `.hover(|s| s.bg(...))`。
   - **保留悬停高亮**：紧邻排列且静止无独立边框的**下拉/右键菜单项、全局搜索候选行、侧栏仓库目录行、可点击数据表格行、`context-tabs` 标签页**保留清晰底色悬停高亮，且 `Selected` / `Disabled` 持续状态优先级高于 `Hover`（第 41 条）。
2. **普通主操作按钮 `darkAdapt` 极性固定与 Active 保饱和压暗 `8.5%`（第 168～199 条）**：
   - 在 `theme.rs` 实现 `DESIGN.md` 第 181～197 行算法 `compute_design_button_colors(config_bg: Hsla, host_bg: Hsla, high_contrast: bool)`：
     - `dark_adapt = ((0.35 - rel_luminance(host_bg)) / 0.17).clamp(0.0, 1.0)`；
     - `is_yellow = s >= 0.25 && deg in [36.0, 76.0]`；
     - `use_light_ink = contrast_ratio(b, white) >= 3.0 || (!is_yellow && l <= 0.54)`（跨浅/深主题背景浅字/深字极性零翻转）；
     - **Active 按压色**：当 `rel_luminance(bg) < 0.03` 时向纯白混色提亮 `16%`；否则在 HSL 空间保饱和度降低明度 `8.5%`（暖黄区色相微偏 `-8°` 防发泥绿），赋给 `button_primary_active` / `button_active` / `secondary_active`。
3. **同行等高 `36px`、按钮横矩形最小宽度 `1.5×` 与图文布局（第 12.1、39.4、201～239 条）**：
   - 同一筛选栏、表单行或操作栏内的 `Input`、`Select` 与 `Button` 必须严格使用**相同外框高度档位**（常规行统一 `36px`，紧凑工具栏统一 `32px`，严禁同行混搭 `xsmall 24px` 与 `small/medium`）。
   - 封装统一按钮构建辅助：普通矩形按钮强制满足 `min_w >= height * 1.5`（`32px` 档 `min_w(px(48.))`、`36px` 档 `min_w(px(54.))`、`40px` 档 `min_w(px(60.))`），桌面端左右内边距 `10px`（紧凑 `5px`，窄窗 `< 760px` 按视口宽度线性平滑收紧至 `5px`），图标与文字等大、图文间距 `5px`，图标自身不加任何 padding（第 12.1、56.1 条）。
   - 普通定宽 `Input` / `Select` 触发器严格从标准宽度档位 `80 / 100 / 120 / 160 / 200 / 240px` 选取（切换选项绝不跳宽，超长单行末尾 `...` 省略）；带边框组件嵌套在带边框卡片内时统一保留 `12px` 层级内距（第 39.5 条）。

### 2.3 数据表格、筛选工具栏、弹窗结构与错误/空状态规范（第 25.1、5.1、7.2、9 节）
1. **筛选工具栏顺序（第 25.1、25.2 条）**：整体左对齐，搜索框与各筛选条件从左向右排列；采用显式提交的筛选栏（如历史检索），`重置/清空` 次按钮置于 `查询/筛选` 主按钮之前，主提交按钮紧随全部条件作为筛选组最后一项。
2. **数据表格左对齐与末端操作列（第 62～68 条）**：所有表头与常规单元格（含仓库计数、分支、状态胶囊、操作）**统一左对齐**；表头高度与行高全产品统一，操作列固定在表格最末端；完整区分并覆盖 `Loading`（整行纯骨架且不重复写“正在读取…”文字，刷新时保留旧列表不清空防跳动）、`Empty`（说明缺少什么并提供下一步主按钮）、`No Search Results`（明确未匹配当前筛选条件并提供「清除筛选条件」入口）、`Error`（9.1 节区块级/页面级错误缺省状态，禁止在失效数据上方插 Alert 后继续渲染不可信旧表）。
3. **提示零挤压（第 31.1 条）**：行内校验错误、说明文案与警告提示放入预留槽位或弹性省略容器，绝不挤压同行按钮/输入框宽度或破坏多列基线对齐。
4. **信息弹窗与容器弹窗规范（第 86～92.1 条）**：
   - **信息确认弹窗**：语义图标固定在**左侧**，标题与说明在**右侧纵向排列**（禁止图标与标题上下堆叠）；
   - **容器弹窗 / 右侧抽屉**：头部与底部操作区固定、仅正文独立滚动；**正文不再用覆盖全正文的卡片边框重复包裹**；主要操作按钮固定在底部最右侧且使用主色/危险实心主按钮（禁止唯一主操作做成描边按钮）；
   - **遮罩关闭安全**：所有含表单输入、危险操作或存在未保存草稿的弹窗一律设置 `.overlay_closable(false)`，未保存修改关闭时弹出二次确认（第 87、89 条）。

### 2.4 第 8.1 节统一非对称进出动效与零延迟高频菜单（第 93～99.7 条）
- 在 `theme.rs` 集中配置单一动效真源 `theme.motion`：
  - **弹入时长 `220ms`** (`theme.motion.duration_normal = Duration::from_millis(220)`) + **Ease-Out 曲线** (`Easing::cubic_bezier(0.22, 1.0, 0.36, 1.0)`)；
  - **弹出/退场**遵循 `165ms`（`round(220 * 0.75)`，不低于 `150ms`）+ **Ease-In 曲线** (`Easing::cubic_bezier(0.4, 0.0, 1.0, 1.0)`)，弹窗统一采用 `DialogEntrance::FadeSlide`（微缩放+透明度过渡，遮罩层仅做纯透明度过渡）；
  - **高频效率菜单（下拉菜单、右键上下文菜单、选项弹层）**：触发打开保持 **`0ms` 零延迟即时显示**，仅退场使用 `duration_fast = Duration::from_millis(120)` 快速微缩放淡出；
  - **可折叠侧边栏与右侧详情面板**：窗口缩放或拖拽调宽时瞬时零滞后收敛，内层锁定展开宽度防止折叠瞬间文字挤压折行；当检测到系统开启减少动态效果（Windows `SPI_GETCLIENTAREAANIMATION == FALSE` 或无障碍设置）时，自动将 `theme.motion` 时长置零实现同步即时切换（第 99.7 条）。

---

## 验收标准（Verification Gate）
1. `cargo test --workspace` 全绿（含 `architecture_guard.rs` 全仓单函数 `< 300` 行词法守卫、六边形依赖边界守卫、存储迁移测试、Git 解析与 DAG 拓扑测试、以及新增的 `DESIGN.md` `darkAdapt` 按钮对比度算法单元测试）。
2. `cargo check --workspace --all-targets` 与 `cargo build --workspace` 达到 **0 errors, 0 warnings**。
3. 逐条核对 `DESIGN.md` 第 11 节（第 382～415 行）全部 34 项检查清单全部满足。
