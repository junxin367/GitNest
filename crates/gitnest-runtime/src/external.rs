use gitnest_core::{AiCommitSettings, ExternalToolKind, GitNestError, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone)]
pub struct DiscoveredExternalTool {
    pub kind: ExternalToolKind,
    pub executable: PathBuf,
}

pub struct ExternalToolLauncher;

impl ExternalToolLauncher {
    /// 扫描当前 Windows 主机可用的外部编辑器与终端（直接调用原生 .exe 避免 cmd.exe 闪黑框）
    pub fn discover_available() -> Vec<DiscoveredExternalTool> {
        let candidates = [
            ExternalToolKind::VsCode,
            ExternalToolKind::Cursor,
            ExternalToolKind::IntelliJIdea,
            ExternalToolKind::SublimeText,
            ExternalToolKind::Windsurf,
            ExternalToolKind::Trae,
            ExternalToolKind::Zed,
            ExternalToolKind::VisualStudio,
            ExternalToolKind::RustRover,
            ExternalToolKind::NotepadPlusPlus,
            ExternalToolKind::WindowsTerminal,
            ExternalToolKind::PowerShell7,
            ExternalToolKind::PowerShell,
            ExternalToolKind::Cmd,
            ExternalToolKind::GitBash,
            ExternalToolKind::Explorer,
        ];
        candidates
            .into_iter()
            .filter_map(|kind| {
                resolve_tool_executable(kind)
                    .map(|executable| DiscoveredExternalTool { kind, executable })
            })
            .collect()
    }

    pub fn open_directory(kind: ExternalToolKind, worktree_dir: &Path) -> Result<()> {
        let exe = resolve_tool_executable(kind)
            .ok_or_else(|| GitNestError::Workspace(format!("未在本机检测到 {}", kind.label())))?;

        let mut cmd = Command::new(&exe);
        cmd.current_dir(worktree_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        match kind {
            ExternalToolKind::WindowsTerminal => {
                cmd.arg("-d").arg(worktree_dir);
            }
            ExternalToolKind::GitBash => {
                cmd.arg(format!("--cd={}", worktree_dir.display()));
            }
            ExternalToolKind::PowerShell | ExternalToolKind::PowerShell7 => {
                cmd.arg("-NoExit");
            }
            ExternalToolKind::Cmd => {
                cmd.arg("/K");
            }
            ExternalToolKind::VsCode | ExternalToolKind::Cursor => {
                cmd.arg("--reuse-window").arg(worktree_dir);
            }
            ExternalToolKind::Explorer
            | ExternalToolKind::IntelliJIdea
            | ExternalToolKind::SublimeText
            | ExternalToolKind::Windsurf
            | ExternalToolKind::Trae
            | ExternalToolKind::Zed
            | ExternalToolKind::VisualStudio
            | ExternalToolKind::RustRover
            | ExternalToolKind::NotepadPlusPlus => {
                cmd.arg(worktree_dir);
            }
        }

        cmd.spawn()
            .map_err(|e| GitNestError::Io(format!("启动 {} 失败: {e}", kind.label())))?;
        Ok(())
    }

    pub fn open_file(kind: ExternalToolKind, file_path: &Path) -> Result<()> {
        if kind == ExternalToolKind::Explorer {
            return Self::reveal_in_explorer(file_path);
        }
        if kind.is_terminal() {
            let dir = file_path.parent().unwrap_or(file_path);
            return Self::open_directory(kind, dir);
        }
        let exe = resolve_tool_executable(kind)
            .ok_or_else(|| GitNestError::Workspace(format!("未在本机检测到 {}", kind.label())))?;
        let mut cmd = Command::new(&exe);
        if matches!(kind, ExternalToolKind::VsCode | ExternalToolKind::Cursor) {
            cmd.arg("--reuse-window");
        }
        cmd.arg(file_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd.spawn()
            .map_err(|e| GitNestError::Io(format!("使用 {} 打开文件失败: {e}", kind.label())))?;
        Ok(())
    }

    /// 在 Windows 资源管理器中打开父目录并高亮选中指定文件（`explorer.exe /select,"<path>"`）
    pub fn reveal_in_explorer(target_path: &Path) -> Result<()> {
        let sys_root = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let explorer = sys_root.join("explorer.exe");
        let mut cmd = Command::new(explorer);
        cmd.arg(format!("/select,{}", target_path.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd.spawn()
            .map_err(|e| GitNestError::Io(format!("在资源管理器中定位失败: {e}")))?;
        Ok(())
    }

    /// 在系统默认浏览器中安全打开 `http://` / `https://` 链接
    pub fn open_url(url: &str) -> Result<()> {
        let trimmed = url.trim();
        if !trimmed.starts_with("https://") && !trimmed.starts_with("http://") {
            return Err(GitNestError::Workspace(format!(
                "拒绝打开非 HTTP(S) 链接: {trimmed}"
            )));
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            Command::new("rundll32")
                .args(["url.dll,FileProtocolHandler", trimmed])
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| GitNestError::Io(format!("打开浏览器失败: {e}")))?;
            Ok(())
        }
        #[cfg(not(windows))]
        {
            Command::new("xdg-open")
                .arg(trimmed)
                .spawn()
                .map_err(|e| GitNestError::Io(format!("打开浏览器失败: {e}")))?;
            Ok(())
        }
    }
}

fn find_jetbrains_ide_exe(
    local: Option<&Path>,
    prog: Option<&Path>,
    dir_prefix: &str,
    exe_name: &str,
) -> Option<PathBuf> {
    for base in [
        prog.map(|p| p.join("JetBrains")),
        local.map(|p| p.join("Programs")),
    ]
    .into_iter()
    .flatten()
    {
        if let Ok(entries) = std::fs::read_dir(base) {
            let mut dirs: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with(dir_prefix))
                })
                .collect();
            dirs.sort();
            dirs.reverse();
            for d in dirs {
                let exe = d.join("bin").join(exe_name);
                if exe.is_file() {
                    return Some(exe);
                }
            }
        }
    }
    None
}

fn resolve_tool_executable(kind: ExternalToolKind) -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let prog = std::env::var_os("ProgramFiles").map(PathBuf::from);
    let prog_x86 = std::env::var_os("ProgramFiles(x86)").map(PathBuf::from);
    let sys_root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));

    let (candidates, path_names): (Vec<Option<PathBuf>>, &[&str]) = match kind {
        ExternalToolKind::VsCode => (
            vec![
                local
                    .as_ref()
                    .map(|p| p.join(r"Programs\Microsoft VS Code\Code.exe")),
                prog.as_ref().map(|p| p.join(r"Microsoft VS Code\Code.exe")),
                prog_x86
                    .as_ref()
                    .map(|p| p.join(r"Microsoft VS Code\Code.exe")),
            ],
            &["Code.exe", "code.cmd"],
        ),
        ExternalToolKind::Cursor => (
            vec![
                local
                    .as_ref()
                    .map(|p| p.join(r"Programs\cursor\Cursor.exe")),
                prog.as_ref().map(|p| p.join(r"Cursor\Cursor.exe")),
            ],
            &["Cursor.exe", "cursor.cmd"],
        ),
        ExternalToolKind::IntelliJIdea => (
            vec![find_jetbrains_ide_exe(
                local.as_deref(),
                prog.as_deref(),
                "IntelliJ IDEA",
                "idea64.exe",
            )],
            &["idea64.exe"],
        ),
        ExternalToolKind::SublimeText => (
            vec![
                prog.as_ref()
                    .map(|p| p.join(r"Sublime Text\sublime_text.exe")),
                prog_x86
                    .as_ref()
                    .map(|p| p.join(r"Sublime Text\sublime_text.exe")),
                local
                    .as_ref()
                    .map(|p| p.join(r"Programs\Sublime Text\sublime_text.exe")),
            ],
            &["sublime_text.exe"],
        ),
        ExternalToolKind::Windsurf => (
            vec![
                local
                    .as_ref()
                    .map(|p| p.join(r"Programs\Windsurf\Windsurf.exe")),
                prog.as_ref().map(|p| p.join(r"Windsurf\Windsurf.exe")),
            ],
            &["Windsurf.exe", "windsurf.cmd"],
        ),
        ExternalToolKind::Trae => (
            vec![
                local.as_ref().map(|p| p.join(r"Programs\Trae\Trae.exe")),
                prog.as_ref().map(|p| p.join(r"Trae\Trae.exe")),
            ],
            &["Trae.exe", "trae.cmd"],
        ),
        ExternalToolKind::Zed => (
            vec![
                local.as_ref().map(|p| p.join(r"Programs\Zed\Zed.exe")),
                prog.as_ref().map(|p| p.join(r"Zed\Zed.exe")),
            ],
            &["Zed.exe", "zed.exe"],
        ),
        ExternalToolKind::VisualStudio => (
            vec![
                prog.as_ref().map(|p| {
                    p.join(r"Microsoft Visual Studio\2022\Enterprise\Common7\IDE\devenv.exe")
                }),
                prog.as_ref().map(|p| {
                    p.join(r"Microsoft Visual Studio\2022\Professional\Common7\IDE\devenv.exe")
                }),
                prog.as_ref().map(|p| {
                    p.join(r"Microsoft Visual Studio\2022\Community\Common7\IDE\devenv.exe")
                }),
            ],
            &["devenv.exe"],
        ),
        ExternalToolKind::RustRover => (
            vec![
                local
                    .as_ref()
                    .map(|p| p.join(r"Programs\RustRover\bin\rustrover64.exe")),
                find_jetbrains_ide_exe(
                    local.as_deref(),
                    prog.as_deref(),
                    "RustRover",
                    "rustrover64.exe",
                ),
            ],
            &["rustrover64.exe"],
        ),
        ExternalToolKind::NotepadPlusPlus => (
            vec![
                prog.as_ref().map(|p| p.join(r"Notepad++\notepad++.exe")),
                prog_x86
                    .as_ref()
                    .map(|p| p.join(r"Notepad++\notepad++.exe")),
            ],
            &["notepad++.exe"],
        ),
        ExternalToolKind::WindowsTerminal => (
            vec![
                local
                    .as_ref()
                    .map(|p| p.join(r"Microsoft\WindowsApps\wt.exe")),
            ],
            &["wt.exe"],
        ),
        ExternalToolKind::PowerShell7 => (
            vec![prog.as_ref().map(|p| p.join(r"PowerShell\7\pwsh.exe"))],
            &["pwsh.exe"],
        ),
        ExternalToolKind::PowerShell => (
            vec![Some(
                sys_root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
            )],
            &["powershell.exe"],
        ),
        ExternalToolKind::Cmd => (vec![Some(sys_root.join(r"System32\cmd.exe"))], &["cmd.exe"]),
        ExternalToolKind::GitBash => (
            vec![
                prog.as_ref().map(|p| p.join(r"Git\git-bash.exe")),
                prog_x86.as_ref().map(|p| p.join(r"Git\git-bash.exe")),
                local.as_ref().map(|p| p.join(r"Programs\Git\git-bash.exe")),
            ],
            &["git-bash.exe"],
        ),
        ExternalToolKind::Explorer => {
            (vec![Some(sys_root.join("explorer.exe"))], &["explorer.exe"])
        }
    };

    if let Some(found) = candidates.into_iter().flatten().find(|p| p.is_file()) {
        return Some(resolve_shim_target(&found).unwrap_or(found));
    }
    let primary_exe = path_names.first().copied().unwrap_or("");
    find_executable_in_path_with_unwrap(path_names, primary_exe)
}

fn find_executable_in_path(binary_names: &[&str]) -> Option<PathBuf> {
    let primary_exe = binary_names.first().copied().unwrap_or("");
    find_executable_in_path_with_unwrap(binary_names, primary_exe)
}

/// 从 `PATH` 查找可执行文件；若命中 `bin\code.cmd` 包装脚本或 Scoop `.shim`，自动还原真实 `.exe` 路径。
fn find_executable_in_path_with_unwrap(
    binary_names: &[&str],
    primary_exe: &str,
) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in binary_names {
            let candidate = dir.join(name);
            if !candidate.is_file() {
                continue;
            }
            if candidate
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
            {
                if !primary_exe.is_empty() {
                    if let Some(parent_exe) = dir
                        .parent()
                        .map(|p| p.join(primary_exe))
                        .filter(|p| p.is_file())
                    {
                        return Some(parent_exe);
                    }
                    let sibling_exe = dir.join(primary_exe);
                    if sibling_exe.is_file() {
                        return Some(sibling_exe);
                    }
                }
                continue;
            }
            if let Some(shim_target) = resolve_shim_target(&candidate) {
                return Some(shim_target);
            }
            return Some(candidate);
        }
    }
    None
}

fn resolve_shim_target(exe_path: &Path) -> Option<PathBuf> {
    let shim_file = exe_path.with_extension("shim");
    let content = std::fs::read_to_string(shim_file).ok()?;
    for line in content.lines() {
        if let Some((k, v)) = line.split_once('=')
            && k.trim().eq_ignore_ascii_case("path")
        {
            let cleaned = v.trim().trim_matches('"');
            let target = PathBuf::from(cleaned);
            if target.is_file() {
                return Some(target);
            }
        }
    }
    None
}

/// 克制型 OpenAI 兼容 AI 提交说明草稿生成服务：只回填文本，绝不自动暂存、提交或推送
pub struct AiCommitService {
    http: reqwest::Client,
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: Vec<ChatMessage<'a>>,
    temperature: f32,
}

#[derive(Serialize)]
struct ChatMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Deserialize)]
struct ChatResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Deserialize)]
struct ChatChoice {
    message: ChatChoiceMessage,
}

#[derive(Deserialize)]
struct ChatChoiceMessage {
    content: String,
}

impl Default for AiCommitService {
    fn default() -> Self {
        Self::new()
    }
}

impl AiCommitService {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(35))
            .build()
            .unwrap_or_default();
        Self { http }
    }

    pub async fn generate_draft(
        &self,
        config: &AiCommitSettings,
        api_key: &str,
        diff_patch: &str,
    ) -> Result<String> {
        if !config.enabled {
            return Err(GitNestError::Workspace(
                "AI 提交说明功能未在设置中启用".into(),
            ));
        }
        if api_key.trim().is_empty() {
            return Err(GitNestError::Workspace(
                "尚未配置 AI API Key（存储在系统 DPAPI 凭据库）".into(),
            ));
        }
        if diff_patch.trim().is_empty() {
            return Err(GitNestError::Workspace(
                "当前没有可用于生成提交说明的代码差异".into(),
            ));
        }

        let truncated: String = diff_patch.chars().take(18_000).collect();
        let req_body = ChatRequest {
            model: config.model.trim(),
            messages: vec![
                ChatMessage {
                    role: "system",
                    content: config.prompt.trim(),
                },
                ChatMessage {
                    role: "user",
                    content: &truncated,
                },
            ],
            temperature: 0.2,
        };

        let resp = self
            .http
            .post(config.api_url.trim())
            .bearer_auth(api_key.trim())
            .json(&req_body)
            .send()
            .await
            .map_err(|e| GitNestError::Io(format!("AI 接口请求失败: {e}")))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(GitNestError::Io(format!("AI 服务返回 {status}: {text}")));
        }

        let parsed: ChatResponse = resp
            .json()
            .await
            .map_err(|e| GitNestError::Io(format!("AI 响应解析失败: {e}")))?;
        let draft = parsed
            .choices
            .into_iter()
            .next()
            .map(|c| {
                c.message
                    .content
                    .trim()
                    .trim_matches('`')
                    .trim()
                    .to_string()
            })
            .filter(|s| !s.is_empty())
            .ok_or_else(|| GitNestError::Io("AI 服务返回内容为空".into()))?;
        Ok(draft)
    }

    pub async fn test_connection(
        &self,
        config: &AiCommitSettings,
        api_key: &str,
    ) -> Result<String> {
        if config.api_url.trim().is_empty() || config.model.trim().is_empty() {
            return Err(GitNestError::Workspace(
                "请先填写 API 地址与模型名称".into(),
            ));
        }
        if api_key.trim().is_empty() {
            return Err(GitNestError::Workspace("请先填写或保存 AI API Key".into()));
        }
        let req_body = ChatRequest {
            model: config.model.trim(),
            messages: vec![ChatMessage {
                role: "user",
                content: "Reply with OK.",
            }],
            temperature: 0.0,
        };
        let resp = self
            .http
            .post(config.api_url.trim())
            .bearer_auth(api_key.trim())
            .json(&req_body)
            .send()
            .await
            .map_err(|e| GitNestError::Io(format!("连接测试失败: {e}")))?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(GitNestError::Io(format!("AI 服务返回 {status}: {text}")));
        }
        Ok(format!(
            "连接成功（模型 {}，HTTP {}）",
            config.model.trim(),
            status.as_u16()
        ))
    }
}

#[derive(Debug, Clone)]
pub struct GitEnvironmentDetails {
    pub executable_path: String,
    pub lfs_display: String,
    pub credential_helpers_count: usize,
    pub ssh_display: String,
}

impl Default for GitEnvironmentDetails {
    fn default() -> Self {
        Self {
            executable_path: "git.exe".into(),
            lfs_display: "未安装".into(),
            credential_helpers_count: 0,
            ssh_display: "ssh".into(),
        }
    }
}

impl ExternalToolLauncher {
    /// 探测本机 Git 可执行文件路径、Git LFS、凭据助手数量与 SSH 配置（供右侧 `DetailInspector` 展示）
    pub fn probe_git_environment_details() -> GitEnvironmentDetails {
        let executable_path = find_executable_in_path(&["git.exe"])
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "git.exe".into());

        #[cfg(windows)]
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let run_git = |args: &[&str]| -> Option<String> {
            let mut cmd = Command::new(&executable_path);
            cmd.args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(CREATE_NO_WINDOW);
            }
            let out = cmd.output().ok()?;
            out.status
                .success()
                .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
        };

        let lfs_display = run_git(&["lfs", "version"])
            .and_then(|v| v.split_whitespace().next().map(str::to_string))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "未安装".into());

        let credential_helpers_count = run_git(&["config", "--get-all", "credential.helper"])
            .map(|s| s.lines().filter(|l| !l.trim().is_empty()).count())
            .unwrap_or(0);

        let home_ssh_cfg = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(|h| PathBuf::from(h).join(".ssh").join("config").is_file())
            .unwrap_or(false);
        let ssh_display = if home_ssh_cfg {
            "检测到 config".into()
        } else {
            run_git(&["config", "--get", "core.sshCommand"])
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "ssh".into())
        };

        GitEnvironmentDetails {
            executable_path,
            lfs_display,
            credential_helpers_count,
            ssh_display,
        }
    }

    /// 校验目标为已登记非裸 Worktree 后启动指定终端（对齐 `M3-11` `system:open-external-terminal`）
    pub fn open_terminal_for_worktree(
        kind: ExternalToolKind,
        workspace: &gitnest_core::Workspace,
        target: &gitnest_core::RepositoryTarget,
    ) -> Result<String> {
        if !kind.is_terminal() {
            return Err(GitNestError::Workspace(format!(
                "{} 不是有效的外部终端类型",
                kind.label()
            )));
        }
        let wt = workspace
            .find_worktree(&target.worktree_id)
            .filter(|w| w.repository_id == target.repository_id)
            .ok_or_else(|| {
                GitNestError::Workspace("目标 Worktree 未在当前 Workspace 中登记。".into())
            })?;
        if wt.is_bare {
            return Err(GitNestError::Workspace(
                "裸仓库（bare Worktree）不支持打开工作目录终端。".into(),
            ));
        }
        let dir = Path::new(&wt.path);
        if !dir.is_dir() {
            return Err(GitNestError::Io(format!(
                "Worktree 目录不存在或无访问权限：{}",
                wt.path
            )));
        }
        Self::open_directory(kind, dir)?;
        Ok(format!("{} 已在当前 Worktree 打开。", kind.label()))
    }
}

#[cfg(test)]
mod tests {
    use super::ExternalToolLauncher;
    use gitnest_core::{ExternalToolKind, RepositoryTarget, Workspace, WorkspaceWorktree};

    #[test]
    fn rejects_unregistered_or_bare_worktree_before_spawning_terminal() {
        let mut ws = Workspace::empty("ws_1", "WS");
        ws.worktrees.push(WorkspaceWorktree {
            id: "wt_bare".into(),
            repository_id: "repo_1".into(),
            name: "bare".into(),
            path: "E:/nonexistent_bare".into(),
            canonical_path: "e:/nonexistent_bare".into(),
            git_dir: None,
            head: "abc".into(),
            branch: None,
            is_primary: true,
            is_bare: true,
            is_detached: true,
            is_locked: false,
            lock_reason: None,
            is_prunable: false,
            prune_reason: None,
        });
        let err_unreg = ExternalToolLauncher::open_terminal_for_worktree(
            ExternalToolKind::PowerShell,
            &ws,
            &RepositoryTarget::new("repo_1", "wt_missing"),
        )
        .unwrap_err();
        assert!(err_unreg.to_string().contains("未在当前 Workspace 中登记"));

        let err_bare = ExternalToolLauncher::open_terminal_for_worktree(
            ExternalToolKind::PowerShell,
            &ws,
            &RepositoryTarget::new("repo_1", "wt_bare"),
        )
        .unwrap_err();
        assert!(err_bare.to_string().contains("裸仓库"));
    }
}
