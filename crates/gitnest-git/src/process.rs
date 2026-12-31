use crate::encoding::decode_git_slice_lossless;
use gitnest_core::{GitNestError, Result};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::watch;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: i32 = 9;
#[cfg(windows)]
const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

pub const READONLY_GIT_TIMEOUT: Duration = Duration::from_secs(45);
pub const BACKGROUND_NETWORK_TIMEOUT: Duration = Duration::from_secs(60);
pub const WRITABLE_GIT_TIMEOUT: Duration = Duration::from_secs(300);

pub type CancelReceiver = watch::Receiver<bool>;

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct JobObjectBasicLimitInformation {
    per_process_user_time_limit: i64,
    per_job_user_time_limit: i64,
    limit_flags: u32,
    minimum_working_set_size: usize,
    maximum_working_set_size: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct IoCounters {
    read_operation_count: u64,
    write_operation_count: u64,
    other_operation_count: u64,
    read_transfer_count: u64,
    write_transfer_count: u64,
    other_transfer_count: u64,
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct JobObjectExtendedLimitInformation {
    basic_limit_information: JobObjectBasicLimitInformation,
    io_info: IoCounters,
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory_used: usize,
    peak_job_memory_used: usize,
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(
        lp_job_attributes: *const std::ffi::c_void,
        lp_name: *const u16,
    ) -> *mut std::ffi::c_void;
    fn SetInformationJobObject(
        h_job: *mut std::ffi::c_void,
        job_object_information_class: i32,
        lp_job_object_information: *const std::ffi::c_void,
        cb_job_object_information_length: u32,
    ) -> i32;
    fn AssignProcessToJobObject(
        h_job: *mut std::ffi::c_void,
        h_process: *mut std::ffi::c_void,
    ) -> i32;
    fn TerminateJobObject(h_job: *mut std::ffi::c_void, u_exit_code: u32) -> i32;
    fn CloseHandle(h_object: *mut std::ffi::c_void) -> i32;
}

/// Win32 Job Object 进程树守卫：取消、超时或句柄释放时原子回收整棵 `git.exe` 子进程树
///（包括 `git-remote-https.exe`、`ssh.exe`、`git-lfs.exe`），防止残留孤儿进程锁死 `.git/index.lock`。
struct JobTreeGuard {
    #[cfg(windows)]
    job_handle: usize,
}

impl JobTreeGuard {
    #[cfg(windows)]
    fn attach(child: &Child) -> Self {
        let Some(proc_handle) = child.raw_handle() else {
            return Self { job_handle: 0 };
        };
        // SAFETY: 创建匿名本地 Job Object 并设置 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`，失败时安全降级。
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Self { job_handle: 0 };
            }
            let mut info = JobObjectExtendedLimitInformation::default();
            info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok_info = SetInformationJobObject(
                job,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                (&raw const info).cast::<std::ffi::c_void>(),
                std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
            );
            if ok_info == 0 || AssignProcessToJobObject(job, proc_handle) == 0 {
                let _ = CloseHandle(job);
                return Self { job_handle: 0 };
            }
            Self {
                job_handle: job as usize,
            }
        }
    }

    #[cfg(not(windows))]
    fn attach(_child: &Child) -> Self {
        Self {}
    }

    fn terminate_tree(&self) {
        #[cfg(windows)]
        if self.job_handle != 0 {
            // SAFETY: `self.job_handle` 为有效 Job Object 句柄，立即终止树内所有子孙进程。
            unsafe {
                let _ = TerminateJobObject(self.job_handle as *mut std::ffi::c_void, 1);
            }
        }
    }
}

impl Drop for JobTreeGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.job_handle != 0 {
            // SAFETY: 关闭唯一持有的 Job Object 句柄，触发内核级 `KILL_ON_JOB_CLOSE`。
            unsafe {
                let _ = CloseHandle(self.job_handle as *mut std::ffi::c_void);
            }
            self.job_handle = 0;
        }
    }
}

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
        let version = decode_git_slice_lossless(&out.stdout).trim().to_string();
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
        self.spawn_and_collect_with_timeout(cmd, cancel, READONLY_GIT_TIMEOUT)
            .await
    }

    /// 只读无锁执行并向子进程标准输入写入内存字节（例如 `git blame --contents -` 读取暂存区对象）
    pub async fn run_readonly_with_stdin<S: AsRef<OsStr>>(
        &self,
        cwd: &Path,
        args: &[S],
        stdin_bytes: &[u8],
        cancel: Option<CancelReceiver>,
    ) -> Result<ProcessOutput> {
        let mut cmd = self.build_readonly_command(cwd, args);
        cmd.stdin(Stdio::piped());
        self.spawn_and_collect_inner(cmd, Some(stdin_bytes), cancel, READONLY_GIT_TIMEOUT)
            .await
    }

    /// 流式逐行读取只读 Git 命令输出（用于 `git blame --incremental` 发现即推送，无需等待全历史扫描结束）
    pub async fn run_readonly_streaming_lines<S, F>(
        &self,
        cwd: &Path,
        args: &[S],
        stdin_bytes: Option<&[u8]>,
        mut on_line: F,
    ) -> Result<()>
    where
        S: AsRef<OsStr>,
        F: FnMut(&[u8]),
    {
        let mut cmd = self.build_readonly_command(cwd, args);
        if stdin_bytes.is_some() {
            cmd.stdin(Stdio::piped());
        }
        let mut child = cmd.spawn().map_err(|err| GitNestError::Git {
            code: "GIT_SPAWN_FAILED".to_string(),
            message: format!("无法启动 Git 进程: {err}"),
            stderr: None,
        })?;
        let job_guard = JobTreeGuard::attach(&child);
        let stdin_pipe = child.stdin.take();
        let stdout_pipe = child.stdout.take();
        let stderr_pipe = child.stderr.take();

        let work = async {
            let write_fut = async move {
                if let (Some(mut p), Some(b)) = (stdin_pipe, stdin_bytes) {
                    let _ = p.write_all(b).await;
                    let _ = p.shutdown().await;
                }
            };
            let read_out = async {
                if let Some(out) = stdout_pipe {
                    let mut reader = BufReader::new(out);
                    let mut buf = Vec::with_capacity(256);
                    while reader.read_until(b'\n', &mut buf).await.unwrap_or(0) > 0 {
                        on_line(&buf);
                        buf.clear();
                    }
                }
            };
            let read_err = async {
                if let Some(mut err) = stderr_pipe {
                    let mut sink = Vec::new();
                    let _ = err.read_to_end(&mut sink).await;
                }
            };
            let (_, _, _, status) = tokio::join!(write_fut, read_out, read_err, child.wait());
            status.map_err(GitNestError::from)
        };
        match tokio::time::timeout(READONLY_GIT_TIMEOUT, work).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(e)) => {
                job_guard.terminate_tree();
                Err(e)
            }
            Err(_) => {
                job_guard.terminate_tree();
                Err(GitNestError::Git {
                    code: "GIT_TIMEOUT".to_string(),
                    message: "Git 流式命令执行超时".to_string(),
                    stderr: None,
                })
            }
        }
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

    /// 后台静默网络探测 / 自动 Fetch：严格禁用 GCM 系统登录弹窗与 SSH 阻塞口令交互
    pub async fn run_background_network<S: AsRef<OsStr>>(
        &self,
        cwd: &Path,
        args: &[S],
        cancel: Option<CancelReceiver>,
    ) -> Result<ProcessOutput> {
        let cmd = self.build_background_network_command(cwd, args);
        self.spawn_and_collect_with_timeout(cmd, cancel, BACKGROUND_NETWORK_TIMEOUT)
            .await
    }

    pub(crate) fn build_background_network_command<S: AsRef<OsStr>>(
        &self,
        cwd: &Path,
        args: &[S],
    ) -> Command {
        let mut cmd = self.base_command(cwd, args);
        cmd.env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never")
            .env("GIT_ASKPASS", "")
            .env("SSH_ASKPASS", "")
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env("DISPLAY", "gitnest:0")
            .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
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
        let cmd = self.build_writable_command(cwd, args, askpass_script, extra_env);
        self.spawn_and_collect_with_timeout(cmd, cancel, WRITABLE_GIT_TIMEOUT)
            .await
    }

    pub(crate) fn build_writable_command<S: AsRef<OsStr>>(
        &self,
        cwd: &Path,
        args: &[S],
        askpass_script: Option<&Path>,
        extra_env: &[(&str, &str)],
    ) -> Command {
        let mut cmd = self.base_command(cwd, args);
        cmd.env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "auto");
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        if let Some(script) = askpass_script {
            cmd.env("GIT_ASKPASS", script)
                .env("SSH_ASKPASS", script)
                .env("SSH_ASKPASS_REQUIRE", "force")
                .env("DISPLAY", "gitnest:0");
        }
        cmd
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

    pub(crate) async fn spawn_and_collect_with_timeout(
        &self,
        cmd: Command,
        cancel: Option<CancelReceiver>,
        timeout_limit: Duration,
    ) -> Result<ProcessOutput> {
        self.spawn_and_collect_inner(cmd, None, cancel, timeout_limit)
            .await
    }

    async fn spawn_and_collect_inner(
        &self,
        mut cmd: Command,
        stdin_bytes: Option<&[u8]>,
        cancel: Option<CancelReceiver>,
        timeout_limit: Duration,
    ) -> Result<ProcessOutput> {
        if let Some(ref rx) = cancel
            && *rx.borrow()
        {
            return Err(GitNestError::Cancelled);
        }
        let mut child = cmd.spawn().map_err(|err| GitNestError::Git {
            code: "GIT_SPAWN_FAILED".to_string(),
            message: format!(
                "无法启动 Git 进程 ({}): {err}",
                self.git_executable.display()
            ),
            stderr: None,
        })?;
        let job_guard = JobTreeGuard::attach(&child);
        let stdin_pipe = child.stdin.take();
        let write_fut = async move {
            if let (Some(mut pipe), Some(bytes)) = (stdin_pipe, stdin_bytes) {
                let _ = pipe.write_all(bytes).await;
                let _ = pipe.shutdown().await;
            }
        };

        let wait_fut = async {
            if let Some(mut rx) = cancel {
                tokio::select! {
                    (_, res) = async { tokio::join!(write_fut, child.wait_with_output()) } => res.map_err(GitNestError::from),
                    _ = rx.changed() => {
                        job_guard.terminate_tree();
                        Err(GitNestError::Cancelled)
                    }
                }
            } else {
                let (_, res) = tokio::join!(write_fut, child.wait_with_output());
                res.map_err(GitNestError::from)
            }
        };

        let output = match tokio::time::timeout(timeout_limit, wait_fut).await {
            Ok(Ok(out)) => out,
            Ok(Err(err)) => {
                job_guard.terminate_tree();
                return Err(err);
            }
            Err(_) => {
                job_guard.terminate_tree();
                return Err(GitNestError::Git {
                    code: "GIT_TIMEOUT".to_string(),
                    message: format!("Git 命令执行超时（超过 {} 秒）", timeout_limit.as_secs()),
                    stderr: None,
                });
            }
        };

        let status_code = output.status.code().unwrap_or(-1);
        let stderr = decode_git_slice_lossless(&output.stderr).trim().to_string();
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

    #[test]
    fn background_network_and_askpass_commands_isolate_credentials_properly() {
        let runner = GitProcessRunner::new();
        let bg_cmd = runner.build_background_network_command(Path::new("."), &["fetch"]);
        let bg_envs: Vec<(String, Option<String>)> = bg_cmd
            .as_std()
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|val| val.to_string_lossy().into_owned()),
                )
            })
            .collect();
        assert!(bg_envs.contains(&("GCM_INTERACTIVE".to_string(), Some("never".to_string()))));
        assert!(bg_envs.contains(&("GIT_ASKPASS".to_string(), Some(String::new()))));
        assert!(bg_envs.contains(&("SSH_ASKPASS".to_string(), Some(String::new()))));

        let askpass = Path::new("C:\\temp\\askpass.cmd");
        let wr_cmd = runner.build_writable_command(Path::new("."), &["push"], Some(askpass), &[]);
        let wr_envs: Vec<(String, Option<String>)> = wr_cmd
            .as_std()
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|val| val.to_string_lossy().into_owned()),
                )
            })
            .collect();
        assert!(wr_envs.contains(&(
            "GIT_ASKPASS".to_string(),
            Some("C:\\temp\\askpass.cmd".to_string())
        )));
        assert!(wr_envs.contains(&(
            "SSH_ASKPASS".to_string(),
            Some("C:\\temp\\askpass.cmd".to_string())
        )));
        assert!(wr_envs.contains(&("SSH_ASKPASS_REQUIRE".to_string(), Some("force".to_string()))));
        assert!(wr_envs.contains(&("DISPLAY".to_string(), Some("gitnest:0".to_string()))));

        #[cfg(all(windows, target_pointer_width = "64"))]
        {
            assert_eq!(std::mem::size_of::<JobObjectBasicLimitInformation>(), 64);
            assert_eq!(std::mem::size_of::<IoCounters>(), 48);
            assert_eq!(
                std::mem::size_of::<JobObjectExtendedLimitInformation>(),
                144
            );
        }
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

    #[cfg(windows)]
    #[tokio::test]
    async fn timeout_kills_process_tree_via_job_object_cleanly() {
        let runner = GitProcessRunner::with_executable(PathBuf::from("powershell.exe"));
        let mut std_cmd = std::process::Command::new("powershell.exe");
        std_cmd
            .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 10"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        {
            use std::os::windows::process::CommandExt;
            std_cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut cmd = Command::from(std_cmd);
        cmd.kill_on_drop(true);
        let err = runner
            .spawn_and_collect_with_timeout(cmd, None, Duration::from_millis(120))
            .await
            .expect_err("long command should hit GIT_TIMEOUT");
        match err {
            GitNestError::Git { code, .. } => assert_eq!(code, "GIT_TIMEOUT"),
            other => panic!("unexpected error variant: {other:?}"),
        }
    }
}
