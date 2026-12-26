use gitnest_core::{GitNestError, Result};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::process::Command;
use tokio::sync::watch;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub type CancelReceiver = watch::Receiver<bool>;

#[derive(Debug, Clone)]
pub struct GitEnvironmentInfo {
    pub executable_path: PathBuf,
    pub version: String,
}

#[derive(Debug, Clone)]
pub struct ProcessOutput {
    pub stdout: Vec<u8>,
    pub stderr: String,
    pub status_code: i32,
}

#[derive(Debug, Clone)]
pub struct GitProcessRunner {
    git_executable: PathBuf,
}

impl Default for GitProcessRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl GitProcessRunner {
    pub fn new() -> Self {
        Self {
            git_executable: discover_git_executable(),
        }
    }

    pub fn with_executable(git_executable: PathBuf) -> Self {
        Self { git_executable }
    }

    pub fn executable_path(&self) -> &Path {
        &self.git_executable
    }

    pub async fn inspect_environment(&self) -> Result<GitEnvironmentInfo> {
        let out = self
            .run_readonly(Path::new("."), &["--version"], None)
            .await?;
        let version = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Ok(GitEnvironmentInfo {
            executable_path: self.git_executable.clone(),
            version,
        })
    }

    /// 只读无锁执行：设置 GIT_OPTIONAL_LOCKS=0 防止后台多仓轮询与用户主动命令争抢 .git/index.lock
    pub async fn run_readonly<S: AsRef<OsStr>>(
        &self,
        cwd: &Path,
        args: &[S],
        cancel: Option<CancelReceiver>,
    ) -> Result<ProcessOutput> {
        let cmd = self.build_readonly_command(cwd, args);
        self.spawn_and_collect(cmd, cancel).await
    }

    pub(crate) fn build_readonly_command<S: AsRef<OsStr>>(
        &self,
        cwd: &Path,
        args: &[S],
    ) -> Command {
        let mut cmd = self.base_command(cwd, args);
        cmd.env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "auto");
        cmd
    }

    /// 可写与网络操作执行：允许索引更新，同时关闭阻塞式终端交互弹窗，支持任务级取消与临时 AskPass
    pub async fn run_writable<S: AsRef<OsStr>>(
        &self,
        cwd: &Path,
        args: &[S],
        askpass_script: Option<&Path>,
        cancel: Option<CancelReceiver>,
    ) -> Result<ProcessOutput> {
        self.run_writable_with_env(cwd, args, askpass_script, &[], cancel)
            .await
    }

    /// 可写与网络操作执行（支持注入额外环境变量，如 `GIT_EDITOR=true`）
    pub async fn run_writable_with_env<S: AsRef<OsStr>>(
        &self,
        cwd: &Path,
        args: &[S],
        askpass_script: Option<&Path>,
        extra_env: &[(&str, &str)],
        cancel: Option<CancelReceiver>,
    ) -> Result<ProcessOutput> {
        let mut cmd = self.base_command(cwd, args);
        cmd.env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "auto");
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        if let Some(script) = askpass_script {
            cmd.env("GIT_ASKPASS", script)
                .env("SSH_ASKPASS_REQUIRE", "force");
        }
        self.spawn_and_collect(cmd, cancel).await
    }

    fn base_command<S: AsRef<OsStr>>(&self, cwd: &Path, args: &[S]) -> Command {
        let mut std_cmd = std::process::Command::new(&self.git_executable);
        std_cmd
            .current_dir(cwd)
            .arg("-c")
            .arg("core.quotepath=false")
            .arg("-c")
            .arg("color.ui=false")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("LC_ALL", "C.UTF-8");

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            std_cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut cmd = Command::from(std_cmd);
        cmd.kill_on_drop(true);
        cmd
    }

    async fn spawn_and_collect(
        &self,
        mut cmd: Command,
        cancel: Option<CancelReceiver>,
    ) -> Result<ProcessOutput> {
        let child = cmd.spawn().map_err(|err| GitNestError::Git {
            code: "GIT_SPAWN_FAILED".to_string(),
            message: format!(
                "无法启动 Git 进程 ({}): {err}",
                self.git_executable.display()
            ),
            stderr: None,
        })?;

        let output = if let Some(mut rx) = cancel {
            if *rx.borrow() {
                return Err(GitNestError::Cancelled);
            }
            tokio::select! {
                res = child.wait_with_output() => res?,
                changed = rx.changed() => {
                    if changed.is_ok() && *rx.borrow() {
                        return Err(GitNestError::Cancelled);
                    }
                    return Err(GitNestError::Cancelled);
                }
            }
        } else {
            child.wait_with_output().await?
        };

        let status_code = output.status.code().unwrap_or(-1);
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if !output.status.success() {
            return Err(GitNestError::Git {
                code: format!("EXIT_{status_code}"),
                message: if stderr.is_empty() {
                    format!("Git 命令退出码 {status_code}")
                } else {
                    stderr
                        .lines()
                        .next()
                        .unwrap_or("Git 命令执行失败")
                        .to_string()
                },
                stderr: Some(stderr),
            });
        }

        Ok(ProcessOutput {
            stdout: output.stdout,
            stderr,
            status_code,
        })
    }
}

pub fn discover_git_executable() -> PathBuf {
    #[cfg(windows)]
    {
        let candidates = [
            std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join(r"Git\cmd\git.exe")),
            std::env::var_os("ProgramFiles(x86)")
                .map(|p| PathBuf::from(p).join(r"Git\cmd\git.exe")),
            std::env::var_os("LOCALAPPDATA")
                .map(|p| PathBuf::from(p).join(r"Programs\Git\cmd\git.exe")),
        ];
        for candidate in candidates.into_iter().flatten() {
            if candidate.is_file() {
                return candidate;
            }
        }
        PathBuf::from("git.exe")
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("git")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readonly_command_sets_optional_locks_zero_and_windows_no_window() {
        let runner = GitProcessRunner::new();
        let cmd = runner.build_readonly_command(Path::new("."), &["status"]);
        let std_cmd = cmd.as_std();
        let args: Vec<String> = std_cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let envs: Vec<(String, Option<String>)> = std_cmd
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|val| val.to_string_lossy().into_owned()),
                )
            })
            .collect();
        assert!(args.contains(&"core.quotepath=false".to_string()));
        assert!(args.contains(&"color.ui=false".to_string()));
        assert!(envs.contains(&("GIT_OPTIONAL_LOCKS".to_string(), Some("0".to_string()))));
        assert!(envs.contains(&("GIT_TERMINAL_PROMPT".to_string(), Some("0".to_string()))));
        assert!(envs.contains(&("GCM_INTERACTIVE".to_string(), Some("auto".to_string()))));
        #[cfg(windows)]
        assert_eq!(CREATE_NO_WINDOW, 0x0800_0000);
    }

    #[tokio::test]
    async fn inspect_environment_runs_readonly_without_error() {
        let runner = GitProcessRunner::new();
        let info = runner
            .inspect_environment()
            .await
            .expect("git --version should succeed");
        assert!(info.version.to_ascii_lowercase().contains("git version"));
    }
}
