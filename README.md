<div align="center">
  <img src="apps/desktop/build/icon.png" alt="GitNest 图标" width="72" />
  <h1>GitNest</h1>
  <p>Windows 本地优先的多 Workspace、多仓库 Git 工作台</p>
</div>

GitNest 面向需要同时维护多个项目和仓库的开发者。它把多个 Workspace、目录中的 Git 仓库以及 Git Worktree 放进一个桌面工作台，集中处理日常 Git 操作。

## 核心特色

### 以 Workspace 管理多项目、多仓库

- 创建并切换多个 Workspace，分别维护项目集合和工作状态。
- 将聚合目录、普通目录和独立仓库加入 Workspace；扫描目录时自动发现其中的 Git 仓库并按目录组织。
- 通过文件夹选择、路径输入或拖入目录添加项目，重复路径会被识别，不会重复登记。
- 从侧栏克隆仓库或初始化新的本地仓库，完成后加入 Workspace。克隆支持进度与取消，只接受不存在或为空的目标目录。
- 在总览中对比各仓库的分支、工作区变更和远程同步状态，并快速定位到具体仓库或 Worktree。

![多仓库 Workspace 总览原型截图](docs/assets/gitnest-workspace-demo.png)

<p align="center"><sub>多仓总览原型：按目录分组查看仓库、分支、未提交变更和远程同步状态。</sub></p>

### 在同一个工作台完成日常 Git 工作

- 按已暂存、未暂存和未跟踪文件浏览本地变更，逐文件检查 Diff；支持列表或目录树筛选、Diff 内搜索和变更块上下文展开，并可暂存、取消暂存或丢弃变更。
- 在未跟踪文件菜单中忽略当前文件、所在目录或同扩展名文件；预览规则后追加到 `.gitignore`。
- 从变更文件或历史提交文件打开文件历史，沿 Git 检测到的重命名追溯，查看各次提交 Diff。
- 查看提交历史和提交详情，并按提交说明、作者、日期和文件路径搜索完整历史；管理分支并执行 Fetch、Pull、Push 和 Commit。
- 创建全部变更或当前文件的 Stash，可填写备注并选择包含未跟踪文件；浏览储藏差异，并执行 Apply、Pop 或 Drop。
- 修改最近提交的说明、追加暂存内容，或撤销最近提交并保留文件修改；预检会说明历史改写影响和本地可见的远程发布状态。
- 从选中的提交执行 Cherry-pick、Revert、创建分支或打开 GitHub、GitLab、Gitee 的远程提交页面。
- 在变更页打开冲突文件、标记已解决，并继续或中止 Merge、Rebase、Cherry-pick、Revert 操作。
- 对 Rebase、Cherry-pick、Revert 跳过当前提交；无文件变更时可跳过或保留空提交。旧 `rebase --apply` 的空提交保留需在终端处理。
- 管理远程地址，以及创建、删除本地标签和推送指定标签；执行前展示操作范围并重新核验仓库状态。
- 在操作中心查看任务目标、排队与执行状态、进度、结果和失败原因；长操作可以取消。
- 后台状态刷新与用户操作记录分离，自动刷新成功不会挤占操作历史。

![仓库变更与 Diff 代码审阅原型截图](docs/assets/gitnest-repository-changes-prototype.png)

<p align="center"><sub>变更审阅原型：按暂存状态浏览文件，并在同一页面检查代码 Diff。</sub></p>

### 完整管理 Git Worktree

GitNest 将仓库和 Worktree 作为不同目标追踪。同一仓库的多个工作目录可以分别查看分支、变更和状态，减少对错目录操作的风险。界面支持创建、锁定/解锁、移动、修复登记、Prune 和移除 linked Worktree，并在执行前检查目标和影响。

### 本地优先，辅助能力由你选择

- GitNest 调用本机安装的 Git for Windows 管理仓库；Git 网络操作由用户发起，也可在设置中选择启动后 Fetch。
- 默认沿用系统 Git 认证；也可配置 GitHub、GitLab、Gitee 或自定义主机账号。访问令牌和 AI API Key 保存在操作系统保护的凭据存储中。
- 可选的 AI 提交说明功能兼容 OpenAI Chat Completions API。用户点击生成后，GitNest 将对应的待提交 Diff 发给所配置的服务，并只把返回内容填入提交说明编辑框；不会自动暂存、提交或推送。
- 可从仓库或 Worktree 打开外部终端与编辑器。

## Windows 发行版

Windows x64 发布流程会生成安装版和 Portable 版，并提供 SHA-256 校验文件。安装版可检查正式版本更新；下载和安装由用户确认，不会静默强制更新。

手动重复运行安装包时，安装器会识别现有安装，沿用安装范围和目录，直接展示已安装版本、安装包版本及操作确认。同版本可重新安装，新版本可更新；使用旧版本覆盖时需要勾选确认。工作区和设置会保留。首次安装仍可选择安装范围和目录；若同时存在当前用户和所有用户安装，会先选择安装范围。

## 开发

需要 Node.js 22 或更高版本、pnpm 11.19.0 和 Git for Windows。

```powershell
pnpm install
pnpm dev
```

常用检查与构建命令：

```powershell
pnpm check:architecture
pnpm typecheck
pnpm test
pnpm build
pnpm dist:win
```

## 界面预览

以上截图来自静态交互原型，仓库、路径、提交记录和源码均为虚构示例，不代表真实项目数据。原型位于 [`prototypes/workspace-shell/index.html`](prototypes/workspace-shell/index.html)，仅用于界面预览，不会读取本机文件或执行 Git 命令。
