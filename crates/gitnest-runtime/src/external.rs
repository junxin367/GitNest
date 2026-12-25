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
                resolve_tool_executable(kind).map(|executable| DiscoveredExternalTool {
                    kind,
                    executable,
                })
            })
            .collect()
    }

    pub fn open_directory(kind: ExternalToolKind, worktree_dir: &Path) -> Result<()> {
        let exe = resolve_tool_executable(kind).ok_or_else(|| {
            GitNestError::Workspace(format!("未在本机检测到 {}", kind.label()))
        })?;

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
            ExternalToolKind::Explorer
            | ExternalToolKind::VsCode
            | ExternalToolKind::Cursor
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
        let exe = resolve_tool_executable(kind).ok_or_else(|| {
            GitNestError::Workspace(format!("未在本机检测到 {}", kind.label()))
        })?;
        let mut cmd = Command::new(&exe);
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
            return Err(GitNestError::Workspace(format!("拒绝打开非 HTTP(S) 链接: {trimmed}")));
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
                local.as_ref().map(|p| p.join(r"Programs\Microsoft VS Code\Code.exe")),
                prog.as_ref().map(|p| p.join(r"Microsoft VS Code\Code.exe")),
                prog_x86.as_ref().map(|p| p.join(r"Microsoft VS Code\Code.exe")),
            ],
            &["Code.exe", "code.cmd"],
        ),
        ExternalToolKind::Cursor => (
            vec![
                local.as_ref().map(|p| p.join(r"Programs\cursor\Cursor.exe")),
                prog.as_ref().map(|p| p.join(r"Cursor\Cursor.exe")),
            ],
            &["Cursor.exe", "cursor.cmd"],
        ),
        ExternalToolKind::Windsurf => (
            vec![
                local.as_ref().map(|p| p.join(r"Programs\Windsurf\Windsurf.exe")),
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
                prog.as_ref().map(|p| p.join(r"Microsoft Visual Studio\2022\Enterprise\Common7\IDE\devenv.exe")),
                prog.as_ref().map(|p| p.join(r"Microsoft Visual Studio\2022\Professional\Common7\IDE\devenv.exe")),
                prog.as_ref().map(|p| p.join(r"Microsoft Visual Studio\2022\Community\Common7\IDE\devenv.exe")),
            ],
            &["devenv.exe"],
        ),
        ExternalToolKind::RustRover => (
            vec![
                local.as_ref().map(|p| p.join(r"Programs\RustRover\bin\rustrover64.exe")),
                prog.as_ref().map(|p| p.join(r"JetBrains\RustRover\bin\rustrover64.exe")),
            ],
            &["rustrover64.exe", "idea64.exe", "webstorm64.exe", "goland64.exe", "pycharm64.exe"],
        ),
        ExternalToolKind::NotepadPlusPlus => (
            vec![
                prog.as_ref().map(|p| p.join(r"Notepad++\notepad++.exe")),
                prog_x86.as_ref().map(|p| p.join(r"Notepad++\notepad++.exe")),
            ],
            &["notepad++.exe"],
        ),
        ExternalToolKind::WindowsTerminal => (
            vec![local.as_ref().map(|p| p.join(r"Microsoft\WindowsApps\wt.exe"))],
            &["wt.exe"],
        ),
        ExternalToolKind::PowerShell7 => (
            vec![prog.as_ref().map(|p| p.join(r"PowerShell\7\pwsh.exe"))],
            &["pwsh.exe"],
        ),
        ExternalToolKind::PowerShell => (
            vec![Some(sys_root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))],
            &["powershell.exe"],
        ),
        ExternalToolKind::Cmd => (
            vec![Some(sys_root.join(r"System32\cmd.exe"))],
            &["cmd.exe"],
        ),
        ExternalToolKind::GitBash => (
            vec![
                prog.as_ref().map(|p| p.join(r"Git\git-bash.exe")),
                prog_x86.as_ref().map(|p| p.join(r"Git\git-bash.exe")),
                local.as_ref().map(|p| p.join(r"Programs\Git\git-bash.exe")),
            ],
            &["git-bash.exe"],
        ),
        ExternalToolKind::Explorer => (vec![Some(sys_root.join("explorer.exe"))], &["explorer.exe"]),
    };

    if let Some(found) = candidates.into_iter().flatten().find(|p| p.is_file()) {
        return Some(found);
    }
    find_executable_in_path(path_names)
}

fn find_executable_in_path(binary_names: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in binary_names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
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
            return Err(GitNestError::Workspace("AI 提交说明功能未在设置中启用".into()));
        }
        if api_key.trim().is_empty() {
            return Err(GitNestError::Workspace("尚未配置 AI API Key（存储在系统 DPAPI 凭据库）".into()));
        }
        if diff_patch.trim().is_empty() {
            return Err(GitNestError::Workspace("当前没有可用于生成提交说明的代码差异".into()));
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
            .map(|c| c.message.content.trim().trim_matches('`').trim().to_string())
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
            return Err(GitNestError::Workspace("请先填写 API 地址与模型名称".into()));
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
        Ok(format!("连接成功（模型 {}，HTTP {}）", config.model.trim(), status.as_u16()))
    }
}
