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
        let clean_dir = normalize_windows_display_path(worktree_dir);
        let existing_dir = nearest_existing_directory(&clean_dir).ok_or_else(|| {
            GitNestError::Io(format!("目标目录不存在或无法访问: {}", clean_dir.display()))
        })?;
        if kind == ExternalToolKind::Explorer {
            return spawn_explorer_open_directory(&existing_dir);
        }

        let exe = resolve_tool_executable(kind)
            .ok_or_else(|| GitNestError::Workspace(format!("未在本机检测到 {}", kind.label())))?;

        let mut cmd = Command::new(&exe);
        cmd.current_dir(&existing_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        match kind {
            ExternalToolKind::WindowsTerminal => {
                cmd.arg("-d").arg(&existing_dir);
            }
            ExternalToolKind::GitBash => {
                cmd.arg(format!("--cd={}", existing_dir.display()));
            }
            ExternalToolKind::PowerShell | ExternalToolKind::PowerShell7 => {
                cmd.arg("-NoExit");
            }
            ExternalToolKind::Cmd => {
                cmd.arg("/K");
            }
            ExternalToolKind::VsCode | ExternalToolKind::Cursor => {
                cmd.arg("--reuse-window").arg(&existing_dir);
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
                cmd.arg(&existing_dir);
            }
        }

        cmd.spawn()
            .map_err(|e| GitNestError::Io(format!("启动 {} 失败: {e}", kind.label())))?;
        Ok(())
    }

    pub fn open_file(kind: ExternalToolKind, file_path: &Path) -> Result<()> {
        let clean_file = normalize_windows_display_path(file_path);
        if kind == ExternalToolKind::Explorer {
            return Self::reveal_in_explorer(&clean_file);
        }
        if kind.is_terminal() {
            let dir = clean_file.parent().unwrap_or(&clean_file);
            return Self::open_directory(kind, dir);
        }
        let exe = resolve_tool_executable(kind)
            .ok_or_else(|| GitNestError::Workspace(format!("未在本机检测到 {}", kind.label())))?;
        let mut cmd = Command::new(&exe);
        if matches!(kind, ExternalToolKind::VsCode | ExternalToolKind::Cursor) {
            cmd.arg("--reuse-window");
        }
        cmd.arg(&clean_file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd.spawn()
            .map_err(|e| GitNestError::Io(format!("使用 {} 打开文件失败: {e}", kind.label())))?;
        Ok(())
    }

    /// 1:1 对齐旧版 `external-application.adapter.ts:205-225`（`shell.showItemInFolder` + 父目录回退）：
    /// 规范化 Git 正斜杠与扩展路径前缀，文件存在时在资源管理器中定位高亮该文件；若文件已删除或为保留设备名则自动打开最近存在的父文件夹
    pub fn reveal_in_explorer(target_path: &Path) -> Result<()> {
        let clean_path = normalize_windows_display_path(target_path);
        match resolve_explorer_reveal_action(&clean_path)? {
            ExplorerRevealAction::SelectItem(item_path) => {
                if explorer_spawn_suppressed() {
                    return Ok(());
                }
                #[cfg(windows)]
                if shell_open_folder_and_select_item(&item_path) {
                    return Ok(());
                }
                spawn_explorer_select_item(&item_path)
            }
            ExplorerRevealAction::OpenDirectory(dir_path) => {
                spawn_explorer_open_directory(&dir_path)
            }
        }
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

const DEFAULT_AI_DIFF_CHAR_BUDGET: usize = 20_000;
const MAX_AI_SINGLE_LINE_CHARS: usize = 360;

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: Vec<ChatMessage<'a>>,
    temperature: f32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    stream: bool,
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
    #[serde(default)]
    message: Option<ChatChoiceMessage>,
    #[serde(default)]
    delta: Option<ChatDeltaMessage>,
}

#[derive(Deserialize)]
struct ChatChoiceMessage {
    #[serde(default)]
    content: String,
}

#[derive(Deserialize)]
struct ChatDeltaMessage {
    #[serde(default)]
    content: Option<String>,
}

pub fn is_low_priority_ai_diff_file(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let base = lower.rsplit('/').next().unwrap_or(lower.as_str());
    matches!(
        base,
        "cargo.lock"
            | "package-lock.json"
            | "pnpm-lock.yaml"
            | "yarn.lock"
            | "bun.lock"
            | "bun.lockb"
            | "composer.lock"
            | "gemfile.lock"
            | "poetry.lock"
            | "uv.lock"
            | "go.sum"
    ) || lower.ends_with(".min.js")
        || lower.ends_with(".min.css")
        || lower.ends_with(".js.map")
        || lower.ends_with(".css.map")
        || lower.ends_with(".snap")
        || lower.ends_with(".pb.rs")
        || lower.ends_with(".pb.go")
        || lower.contains(".generated.")
}

/// 智能 Diff Token 预算裁剪器：
/// 1. 顶部始终保留全部变更文件的路径与 `+add / -del` 概览清单；
/// 2. 自动将锁文件、sourcemap、压缩包与快照产物降级为单行摘要，防止 `Cargo.lock` 等吞占核心源码预算；
/// 3. 将剩余字符预算按核心源码文件均摊并裁剪超长单行。
pub fn compress_diff_for_ai_budget(diff_patch: &str, max_chars: usize) -> String {
    let trimmed = diff_patch.trim();
    if trimmed.is_empty() || trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }

    let mut sections: Vec<&str> = Vec::new();
    let mut start = 0usize;
    for (idx, _) in trimmed.match_indices("\ndiff --git ") {
        sections.push(&trimmed[start..idx]);
        start = idx + 1;
    }
    sections.push(&trimmed[start..]);

    struct FileBlock<'a> {
        path: String,
        adds: usize,
        dels: usize,
        low_prio: bool,
        raw: &'a str,
    }

    let mut blocks = Vec::with_capacity(sections.len());
    for sec in sections {
        let first_line = sec.lines().next().unwrap_or("");
        let path = first_line
            .rsplit(" b/")
            .next()
            .or_else(|| first_line.strip_prefix("diff --git a/"))
            .unwrap_or("unknown")
            .trim()
            .to_string();
        let mut adds = 0usize;
        let mut dels = 0usize;
        let mut is_bin = false;
        for line in sec.lines().skip(1) {
            if line.starts_with("Binary files ") {
                is_bin = true;
            } else if line.starts_with('+') && !line.starts_with("+++") {
                adds += 1;
            } else if line.starts_with('-') && !line.starts_with("---") {
                dels += 1;
            }
        }
        let low_prio = is_bin || is_low_priority_ai_diff_file(&path);
        blocks.push(FileBlock {
            path,
            adds,
            dels,
            low_prio,
            raw: sec,
        });
    }

    let mut out = String::with_capacity(max_chars.min(32_768));
    out.push_str(&format!(
        "Changed files summary ({} files):\n",
        blocks.len()
    ));
    for b in &blocks {
        let tag = if b.low_prio { " [summary-only]" } else { "" };
        let line = format!("- {} (+{} -{}){tag}\n", b.path, b.adds, b.dels);
        if out.chars().count() + line.chars().count() > max_chars / 3 {
            out.push_str("- ... (remaining file headers omitted)\n");
            break;
        }
        out.push_str(&line);
    }
    out.push('\n');

    let used_chars = out.chars().count();
    let remaining = max_chars.saturating_sub(used_chars);
    let high_count = blocks.iter().filter(|b| !b.low_prio).count();
    if high_count == 0 || remaining < 128 {
        return out;
    }

    let per_file_cap = (remaining / high_count).clamp(800, 6_500);
    let mut budget_left = remaining;
    for b in blocks.into_iter().filter(|b| !b.low_prio) {
        if budget_left < 120 {
            break;
        }
        let cap = per_file_cap.min(budget_left);
        let mut chunk = String::new();
        let mut truncated_file = false;
        for line in b.raw.lines() {
            let clean_line: String = if line.chars().count() > MAX_AI_SINGLE_LINE_CHARS {
                let mut s: String = line.chars().take(MAX_AI_SINGLE_LINE_CHARS).collect();
                s.push_str(" ...[line truncated]");
                s
            } else {
                line.to_string()
            };
            let need = clean_line.chars().count() + 1;
            if chunk.chars().count() + need > cap {
                truncated_file = true;
                break;
            }
            chunk.push_str(&clean_line);
            chunk.push('\n');
        }
        if truncated_file {
            chunk.push_str("... [hunk truncated for token budget]\n");
        }
        let added = chunk.chars().count();
        out.push_str(&chunk);
        budget_left = budget_left.saturating_sub(added);
    }
    out
}

fn sanitize_ai_commit_draft(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let body = rest
            .find('\n')
            .map(|ix| &rest[ix + 1..])
            .unwrap_or(rest)
            .trim_end();
        return body.strip_suffix("```").unwrap_or(body).trim().to_string();
    }
    trimmed.trim_matches('`').trim().to_string()
}

fn parse_sse_line_delta(line: &str) -> Option<String> {
    let data = line.trim().strip_prefix("data:")?.trim();
    if data.is_empty() || data == "[DONE]" {
        return None;
    }
    let parsed: ChatResponse = serde_json::from_str(data).ok()?;
    let choice = parsed.choices.into_iter().next()?;
    if let Some(delta) = choice.delta
        && let Some(c) = delta.content
        && !c.is_empty()
    {
        return Some(c);
    }
    choice.message.map(|m| m.content).filter(|s| !s.is_empty())
}

impl Default for AiCommitService {
    fn default() -> Self {
        Self::new()
    }
}

impl AiCommitService {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(45))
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
        self.generate_draft_streaming(config, api_key, diff_patch, None, |_| {})
            .await
    }

    pub async fn generate_draft_streaming(
        &self,
        config: &AiCommitSettings,
        api_key: &str,
        diff_patch: &str,
        mut cancel: Option<tokio::sync::watch::Receiver<bool>>,
        mut on_progress: impl FnMut(&str) + Send,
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

        let budgeted = compress_diff_for_ai_budget(diff_patch, DEFAULT_AI_DIFF_CHAR_BUDGET);
        let req_body = ChatRequest {
            model: config.model.trim(),
            messages: vec![
                ChatMessage {
                    role: "system",
                    content: config.prompt.trim(),
                },
                ChatMessage {
                    role: "user",
                    content: &budgeted,
                },
            ],
            temperature: 0.2,
            stream: true,
        };

        let send_fut = self
            .http
            .post(config.api_url.trim())
            .bearer_auth(api_key.trim())
            .json(&req_body)
            .send();

        let mut resp = if let Some(ref mut rx) = cancel {
            if *rx.borrow() {
                return Err(GitNestError::Cancelled);
            }
            tokio::select! {
                r = send_fut => r.map_err(|e| GitNestError::Io(format!("AI 接口请求失败: {e}")))?,
                _ = rx.changed() => return Err(GitNestError::Cancelled),
            }
        } else {
            send_fut
                .await
                .map_err(|e| GitNestError::Io(format!("AI 接口请求失败: {e}")))?
        };

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(GitNestError::Io(format!("AI 服务返回 {status}: {text}")));
        }

        let is_event_stream = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| ct.to_ascii_lowercase().contains("text/event-stream"));

        if !is_event_stream {
            let raw_body = resp
                .text()
                .await
                .map_err(|e| GitNestError::Io(format!("AI 响应读取失败: {e}")))?;
            if raw_body.contains("\ndata:") || raw_body.trim_start().starts_with("data:") {
                let mut acc = String::new();
                for line in raw_body.lines() {
                    if let Some(delta) = parse_sse_line_delta(line) {
                        acc.push_str(&delta);
                    }
                }
                let draft = sanitize_ai_commit_draft(&acc);
                if !draft.is_empty() {
                    on_progress(&draft);
                    return Ok(draft);
                }
            }
            let parsed: ChatResponse = serde_json::from_str(&raw_body)
                .map_err(|e| GitNestError::Io(format!("AI 响应解析失败: {e}")))?;
            let draft = parsed
                .choices
                .into_iter()
                .next()
                .and_then(|c| c.message.map(|m| sanitize_ai_commit_draft(&m.content)))
                .filter(|s| !s.is_empty())
                .ok_or_else(|| GitNestError::Io("AI 服务返回内容为空".into()))?;
            on_progress(&draft);
            return Ok(draft);
        }

        let mut raw_buf = Vec::new();
        let mut assembled = String::new();
        loop {
            let next_chunk = if let Some(ref mut rx) = cancel {
                tokio::select! {
                    c = resp.chunk() => c.map_err(|e| GitNestError::Io(format!("AI 流读取中断: {e}")))?,
                    _ = rx.changed() => return Err(GitNestError::Cancelled),
                }
            } else {
                resp.chunk()
                    .await
                    .map_err(|e| GitNestError::Io(format!("AI 流读取中断: {e}")))?
            };

            let Some(bytes) = next_chunk else {
                break;
            };
            raw_buf.extend_from_slice(&bytes);
            let mut updated = false;
            while let Some(nl_pos) = raw_buf.iter().position(|&b| b == b'\n') {
                let line_bytes: Vec<u8> = raw_buf.drain(..=nl_pos).collect();
                let line = String::from_utf8_lossy(&line_bytes);
                if let Some(delta) = parse_sse_line_delta(&line) {
                    assembled.push_str(&delta);
                    updated = true;
                }
            }
            if updated {
                let clean = sanitize_ai_commit_draft(&assembled);
                if !clean.is_empty() {
                    on_progress(&clean);
                }
            }
        }
        if !raw_buf.is_empty() {
            let tail = String::from_utf8_lossy(&raw_buf);
            if let Some(delta) = parse_sse_line_delta(&tail) {
                assembled.push_str(&delta);
            }
        }

        let draft = sanitize_ai_commit_draft(&assembled);
        if draft.is_empty() {
            return Err(GitNestError::Io("AI 服务返回内容为空".into()));
        }
        on_progress(&draft);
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
            stream: false,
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

#[derive(Debug, Clone, PartialEq, Eq)]
enum ExplorerRevealAction {
    SelectItem(PathBuf),
    OpenDirectory(PathBuf),
}

fn explorer_spawn_suppressed() -> bool {
    std::env::var("GITNEST_SUPPRESS_EXPLORER_SPAWN")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

/// 将包含正斜杠 `/` 或 `\\?\` 前缀的路径统一转换为标准 Windows 反斜杠路径（供 `explorer.exe` 与 Shell PIDL 解析）
pub fn normalize_windows_display_path(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    #[cfg(windows)]
    {
        let mut raw = abs.to_string_lossy().replace('/', "\\");
        if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
            raw = format!(r"\\{unc}");
        } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
            raw = rest.to_string();
        }
        if let Some(unc_body) = raw.strip_prefix(r"\\") {
            let parts: Vec<&str> = unc_body
                .split('\\')
                .filter(|s| !s.is_empty() && *s != ".")
                .collect();
            return PathBuf::from(format!(r"\\{}", parts.join(r"\")));
        }
        let (drive, tail) = if raw.as_bytes().get(1) == Some(&b':') {
            (&raw[..2], &raw[2..])
        } else {
            ("", raw.as_str())
        };
        let mut stack: Vec<&str> = Vec::new();
        for seg in tail.split('\\') {
            if seg.is_empty() || seg == "." {
                continue;
            }
            if seg == ".." {
                let _ = stack.pop();
            } else {
                stack.push(seg);
            }
        }
        if !drive.is_empty() {
            if stack.is_empty() {
                PathBuf::from(format!(r"{drive}\"))
            } else {
                PathBuf::from(format!(r"{drive}\{}", stack.join(r"\")))
            }
        } else {
            PathBuf::from(stack.join(r"\"))
        }
    }
    #[cfg(not(windows))]
    {
        abs
    }
}

fn verbatim_check_path(clean_win_path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let s = clean_win_path.to_string_lossy();
        if s.starts_with(r"\\?\") || s.starts_with(r"\\.\") {
            return clean_win_path.to_path_buf();
        }
        if let Some(unc) = s.strip_prefix(r"\\") {
            return PathBuf::from(format!(r"\\?\UNC\{unc}"));
        }
        if s.as_bytes().get(1) == Some(&b':') {
            return PathBuf::from(format!(r"\\?\{s}"));
        }
        clean_win_path.to_path_buf()
    }
    #[cfg(not(windows))]
    {
        clean_win_path.to_path_buf()
    }
}

fn has_reserved_dos_segment(path: &Path) -> bool {
    let s = path.to_string_lossy();
    let body = if s.as_bytes().get(1) == Some(&b':') {
        &s[2..]
    } else {
        s.as_ref()
    };
    for seg in body.split(['/', '\\']) {
        if seg.is_empty() {
            continue;
        }
        if seg.ends_with(' ') || seg.ends_with('.') {
            return true;
        }
        let stem = seg
            .split('.')
            .next()
            .unwrap_or(seg)
            .trim_end_matches([' ', '.']);
        if matches!(
            stem.to_ascii_uppercase().as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "CONIN$"
                | "CONOUT$"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        ) {
            return true;
        }
    }
    false
}

fn nearest_existing_directory(clean_path: &Path) -> Option<PathBuf> {
    for anc in clean_path.ancestors() {
        if anc.as_os_str().is_empty() || has_reserved_dos_segment(anc) {
            continue;
        }
        let verb = verbatim_check_path(anc);
        if std::fs::symlink_metadata(&verb).is_ok_and(|m| m.is_dir()) {
            return Some(anc.to_path_buf());
        }
    }
    None
}

fn resolve_explorer_reveal_action(clean_path: &Path) -> Result<ExplorerRevealAction> {
    if !has_reserved_dos_segment(clean_path) {
        let verb = verbatim_check_path(clean_path);
        if std::fs::symlink_metadata(&verb).is_ok() {
            return Ok(ExplorerRevealAction::SelectItem(clean_path.to_path_buf()));
        }
    }
    let parent_start = clean_path.parent().unwrap_or(clean_path);
    if let Some(dir) = nearest_existing_directory(parent_start) {
        return Ok(ExplorerRevealAction::OpenDirectory(dir));
    }
    Err(GitNestError::Io(format!(
        "在资源管理器中定位失败，路径及其父目录不存在: {}",
        clean_path.display()
    )))
}

fn explorer_executable_path() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("explorer.exe")
}

fn spawn_explorer_select_item(clean_item: &Path) -> Result<()> {
    if explorer_spawn_suppressed() {
        return Ok(());
    }
    let mut cmd = Command::new(explorer_executable_path());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.raw_arg(format!("/select,\"{}\"", clean_item.display()));
    }
    #[cfg(not(windows))]
    {
        cmd.arg(clean_item);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| GitNestError::Io(format!("在资源管理器中定位失败: {e}")))?;
    Ok(())
}

fn spawn_explorer_open_directory(clean_dir: &Path) -> Result<()> {
    if explorer_spawn_suppressed() {
        return Ok(());
    }
    let mut cmd = Command::new(explorer_executable_path());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.raw_arg(format!("\"{}\"", clean_dir.display()));
    }
    #[cfg(not(windows))]
    {
        cmd.arg(clean_dir);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| GitNestError::Io(format!("打开资源管理器目录失败: {e}")))?;
    Ok(())
}

#[cfg(windows)]
fn shell_open_folder_and_select_item(clean_item: &Path) -> bool {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(pv_reserved: *const c_void, dw_co_init: u32) -> i32;
        fn CoUninitialize();
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ILCreateFromPathW(psz_path: *const u16) -> *mut c_void;
        fn ILFree(pidl: *mut c_void);
        fn SHOpenFolderAndSelectItems(
            pidl_folder: *const c_void,
            cidl: u32,
            apidl: *const *const c_void,
            dw_flags: u32,
        ) -> i32;
    }

    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    let wide: Vec<u16> = clean_item
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let co_hr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED);
        let should_uninit = co_hr == 0 || co_hr == 1;
        let pidl = ILCreateFromPathW(wide.as_ptr());
        if pidl.is_null() {
            if should_uninit {
                CoUninitialize();
            }
            return false;
        }
        let hr = SHOpenFolderAndSelectItems(pidl, 0, std::ptr::null(), 0);
        ILFree(pidl);
        if should_uninit {
            CoUninitialize();
        }
        hr >= 0
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ExplorerRevealAction, ExternalToolLauncher, normalize_windows_display_path,
        resolve_explorer_reveal_action, verbatim_check_path,
    };
    use gitnest_core::{ExternalToolKind, RepositoryTarget, Workspace, WorkspaceWorktree};
    use std::path::{Path, PathBuf};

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

    #[test]
    fn normalizes_mixed_git_slashes_and_falls_back_to_parent_for_deleted_or_con_files() {
        let mixed = Path::new(
            r"D:/code/sc/workspace/0824/ScCutSvr\src/main/java/fai/svr/ScAiEditAgentUtil.java",
        );
        assert_eq!(
            normalize_windows_display_path(mixed),
            PathBuf::from(
                r"D:\code\sc\workspace\0824\ScCutSvr\src\main\java\fai\svr\ScAiEditAgentUtil.java"
            )
        );
        assert_eq!(
            normalize_windows_display_path(Path::new(r"\\?\D:\code\repo\src/app.rs")),
            PathBuf::from(r"D:\code\repo\src\app.rs")
        );

        let tmp_root = std::env::temp_dir().join(format!(
            "gitnest_explorer_reveal_test_{}",
            std::process::id()
        ));
        let sub_dir = tmp_root.join("src with spaces,and,comma");
        let _ = std::fs::remove_dir_all(verbatim_check_path(&tmp_root));
        std::fs::create_dir_all(&sub_dir).expect("create sub_dir");
        let existing_file = sub_dir.join("Main.java");
        std::fs::write(&existing_file, "class Main {}").expect("write Main.java");

        let mixed_existing = PathBuf::from(existing_file.to_string_lossy().replace('\\', "/"));
        let clean_existing = normalize_windows_display_path(&mixed_existing);
        assert_eq!(
            resolve_explorer_reveal_action(&clean_existing).expect("existing action"),
            ExplorerRevealAction::SelectItem(normalize_windows_display_path(&existing_file))
        );

        let deleted_file = normalize_windows_display_path(&sub_dir.join("Deleted.java"));
        assert_eq!(
            resolve_explorer_reveal_action(&deleted_file).expect("deleted fallback"),
            ExplorerRevealAction::OpenDirectory(normalize_windows_display_path(&sub_dir))
        );

        let con_file = normalize_windows_display_path(&sub_dir.join("CON"));
        std::fs::write(verbatim_check_path(&con_file), "con").expect("write CON");
        assert_eq!(
            resolve_explorer_reveal_action(&con_file).expect("CON parent dir fallback"),
            ExplorerRevealAction::OpenDirectory(normalize_windows_display_path(&sub_dir))
        );

        let _ = std::fs::remove_dir_all(verbatim_check_path(&tmp_root));
    }

    #[test]
    fn compresses_lockfiles_to_summary_preserving_core_source_diff_and_parses_sse() {
        let mut big_lock =
            String::from("diff --git a/Cargo.lock b/Cargo.lock\n@@ -1,3 +1,500 @@\n");
        for i in 0..450 {
            big_lock.push_str(&format!(
                "+checksum = \"deadbeef_{i:04}_long_lock_entry\"\n"
            ));
        }
        let real_src = "diff --git a/src/auth.rs b/src/auth.rs\n@@ -10,2 +10,3 @@\n+pub fn verify_jwt_signature() -> bool { true }\n";
        let combined = format!("{big_lock}\n{real_src}");
        assert!(combined.chars().count() > 15_000);

        let budgeted = super::compress_diff_for_ai_budget(&combined, 3_000);
        assert!(budgeted.chars().count() <= 3_000);
        assert!(budgeted.contains("Cargo.lock (+450 -0) [summary-only]"));
        assert!(!budgeted.contains("deadbeef_0200_long_lock_entry"));
        assert!(budgeted.contains("pub fn verify_jwt_signature() -> bool { true }"));

        assert_eq!(
            super::parse_sse_line_delta(
                r#"data: {"choices":[{"delta":{"content":"feat(auth): "}}]}"#
            )
            .as_deref(),
            Some("feat(auth): ")
        );
        assert_eq!(super::parse_sse_line_delta("data: [DONE]"), None);
    }
}
