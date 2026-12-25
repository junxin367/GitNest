use thiserror::Error;

#[derive(Debug, Error, Clone)]
pub enum GitNestError {
    #[error("Git 命令失败 ({code}): {message}")]
    Git {
        code: String,
        message: String,
        stderr: Option<String>,
    },
    #[error("Workspace 错误: {0}")]
    Workspace(String),
    #[error("存储读写错误: {0}")]
    Storage(String),
    #[error("操作预检已过期或无效，请重新核验仓库状态: {0}")]
    PreflightExpired(String),
    #[error("操作已取消")]
    Cancelled,
    #[error("I/O 错误: {0}")]
    Io(String),
}

impl From<std::io::Error> for GitNestError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

pub type Result<T> = std::result::Result<T, GitNestError>;
