use gitnest_core::{GitNestError, Result};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use uuid::Uuid;

const DEFAULT_MAX_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct AtomicJsonStore {
    path: PathBuf,
    max_bytes: u64,
}

impl AtomicJsonStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            max_bytes: DEFAULT_MAX_BYTES,
        }
    }

    pub fn with_max_bytes(mut self, max_bytes: u64) -> Self {
        self.max_bytes = max_bytes;
        self
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn read_optional<T: DeserializeOwned>(&self) -> Result<Option<T>> {
        let meta = match fs::metadata(&self.path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                return Err(GitNestError::Storage(format!(
                    "{}: {e}",
                    self.path.display()
                )));
            }
        };

        if meta.len() > self.max_bytes {
            return Err(GitNestError::Storage(format!(
                "JSON 文件超出大小上限 ({} > {} bytes): {}",
                meta.len(),
                self.max_bytes,
                self.path.display()
            )));
        }

        let bytes = fs::read(&self.path)
            .map_err(|e| GitNestError::Storage(format!("读取失败 {}: {e}", self.path.display())))?;
        let parsed = serde_json::from_slice::<T>(&bytes).map_err(|e| {
            GitNestError::Storage(format!("JSON 解析失败 {}: {e}", self.path.display()))
        })?;
        Ok(Some(parsed))
    }

    pub fn write_atomic<T: Serialize>(&self, value: &T) -> Result<()> {
        let Some(parent) = self.path.parent() else {
            return Err(GitNestError::Storage(format!(
                "无效目标路径: {}",
                self.path.display()
            )));
        };
        fs::create_dir_all(parent)?;

        let payload = serde_json::to_vec_pretty(value)
            .map_err(|e| GitNestError::Storage(format!("JSON 序列化失败: {e}")))?;
        if payload.len() as u64 > self.max_bytes {
            return Err(GitNestError::Storage(format!(
                "待写入 JSON 超过上限 ({} bytes)",
                payload.len()
            )));
        }

        let file_name = self
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("data.json");
        let tmp_path = parent.join(format!(".{file_name}.{}.tmp", Uuid::new_v4()));

        {
            let mut file = File::create(&tmp_path)?;
            file.write_all(&payload)?;
            file.sync_all()?;
        }

        if let Err(err) = fs::rename(&tmp_path, &self.path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(GitNestError::Storage(format!(
                "原子替换失败 {}: {err}",
                self.path.display()
            )));
        }
        Ok(())
    }

    pub fn delete_if_exists(&self) -> Result<()> {
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(GitNestError::Storage(format!(
                "删除失败 {}: {e}",
                self.path.display()
            ))),
        }
    }
}
