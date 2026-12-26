use chrono::Utc;
use gitnest_core::{AppSettings, GitNestError, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;

use crate::service::WorkspaceRuntime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiConnectionTestOutcome {
    pub model: String,
    pub endpoint: String,
}

#[derive(Serialize)]
struct OpenAiTestRequest<'a> {
    model: &'a str,
    messages: [OpenAiTestMessage<'a>; 2],
    temperature: f32,
}

#[derive(Serialize)]
struct OpenAiTestMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Deserialize)]
struct OpenAiTestResponse {
    choices: Vec<OpenAiTestChoice>,
}

#[derive(Deserialize)]
struct OpenAiTestChoice {
    message: OpenAiTestChoiceMsg,
}

#[derive(Deserialize)]
struct OpenAiTestChoiceMsg {
    content: Option<String>,
}

/// 1:1 对应旧版 `ai-endpoint.ts::normalizeAiEndpoint`
pub fn normalize_ai_endpoint(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    let mut url = reqwest::Url::parse(trimmed)
        .map_err(|_| GitNestError::Workspace("AI API URL 格式无效。".into()))?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return Err(GitNestError::Workspace(
            "AI API URL 必须使用 HTTP 或 HTTPS 协议。".into(),
        ));
    }
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err(GitNestError::Workspace(
            "AI API URL 不能包含账号密码或锚点片段。".into(),
        ));
    }
    let clean_path = url.path().trim_end_matches('/').to_string();
    if !clean_path.ends_with("/chat/completions") {
        let next_path = format!("{clean_path}/chat/completions");
        let normalized = format!("/{}", next_path.trim_start_matches('/'));
        url.set_path(&normalized);
    } else if clean_path.is_empty() {
        url.set_path("/chat/completions");
    } else {
        url.set_path(&clean_path);
    }
    Ok(url.to_string())
}

/// 1:1 对应旧版 `aiEndpointsMatch`
pub fn ai_endpoints_match(left: &str, right: &str) -> bool {
    if left.trim() == right.trim() {
        return true;
    }
    match (normalize_ai_endpoint(left), normalize_ai_endpoint(right)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// 探测系统 `PATH` 或标准安装目录中的 `git.exe` 绝对路径
pub(crate) fn probe_git_executable_path() -> Option<String> {
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for bin in ["git.exe", "git"] {
                let candidate = dir.join(bin);
                if candidate.is_file() {
                    return Some(candidate.display().to_string());
                }
            }
        }
    }
    #[cfg(windows)]
    {
        for fallback in [
            r"C:\Program Files\Git\cmd\git.exe",
            r"C:\Program Files\Git\bin\git.exe",
        ] {
            let p = PathBuf::from(fallback);
            if p.is_file() {
                return Some(p.display().to_string());
            }
        }
    }
    None
}

impl WorkspaceRuntime {
    /// 1:1 对应旧版 `ai:test-connection`：无需先开启 AI 开关，自动补全 `/chat/completions` 并防止跨端点窃取已存 DPAPI Key
    pub async fn test_ai_connection_checked(
        &self,
        api_url: &str,
        model: &str,
        api_key_override: Option<&str>,
    ) -> Result<AiConnectionTestOutcome> {
        let trimmed_url = api_url.trim();
        let trimmed_model = model.trim();
        if trimmed_url.is_empty() || trimmed_model.is_empty() {
            return Err(GitNestError::Workspace("请先填写 API URL 和模型。".into()));
        }
        let endpoint = normalize_ai_endpoint(trimmed_url)?;
        let key_override = api_key_override.map(str::trim).filter(|s| !s.is_empty());

        let resolved_key = if let Some(explicit) = key_override {
            explicit.to_string()
        } else {
            let saved_settings = self.read_state().settings.clone();
            if saved_settings.ai.api_key_credential_ref.is_none() {
                return Err(GitNestError::Workspace("请先填写 API Key。".into()));
            }
            if !saved_settings.ai.api_url.trim().is_empty()
                && !ai_endpoints_match(&saved_settings.ai.api_url, &endpoint)
            {
                return Err(GitNestError::Workspace(
                    "修改 API URL 后测试连接时，请重新输入 API Key。".into(),
                ));
            }
            let (_, plain) = self
                .storage
                .read_ai_api_key_checked(&saved_settings, true)?;
            plain.filter(|s| !s.trim().is_empty()).ok_or_else(|| {
                GitNestError::Workspace("未找到已保存的 API Key，请重新输入。".into())
            })?
        };

        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| GitNestError::Io(format!("初始化 HTTP 客户端失败: {e}")))?;
        let body = OpenAiTestRequest {
            model: trimmed_model,
            messages: [
                OpenAiTestMessage {
                    role: "system",
                    content: "This is a connection test. Reply with exactly OK.",
                },
                OpenAiTestMessage {
                    role: "user",
                    content: "OK",
                },
            ],
            temperature: 0.0,
        };
        let resp = client
            .post(&endpoint)
            .bearer_auth(resolved_key.trim())
            .json(&body)
            .send()
            .await
            .map_err(|e| GitNestError::Io(format!("无法连接 AI 服务：{e}")))?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(GitNestError::Io(format!("AI 服务返回 {status}: {text}")));
        }
        let parsed: OpenAiTestResponse = resp
            .json()
            .await
            .map_err(|e| GitNestError::Io(format!("AI 响应格式不兼容: {e}")))?;
        let has_content = parsed.choices.iter().any(|c| {
            c.message
                .content
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
        });
        if !has_content {
            return Err(GitNestError::Io("AI 服务返回内容为空。".into()));
        }
        Ok(AiConnectionTestOutcome {
            model: trimmed_model.to_string(),
            endpoint,
        })
    }

    pub async fn test_ai_connection(
        &self,
        api_url: &str,
        model: &str,
        api_key_override: Option<&str>,
    ) -> Result<String> {
        let out = self
            .test_ai_connection_checked(api_url, model, api_key_override)
            .await?;
        Ok(format!(
            "{} 已通过 {} 返回兼容响应。",
            out.model, out.endpoint
        ))
    }

    /// 1:1 对应旧版 `settings:get` / `appSettings.reload()`：从磁盘重新读取，绝不覆盖已损坏文件
    pub fn reload_settings(&self) -> Result<AppSettings> {
        let (settings, blocked) = self.storage.load_settings_checked();
        {
            let mut guard = self.write_state();
            guard.settings = settings.clone();
            guard.settings_write_blocked = blocked.clone();
        }
        self.bump_revision();
        if let Some(reason) = blocked {
            return Err(GitNestError::Storage(reason));
        }
        Ok(settings)
    }

    /// 1:1 对应旧版 `settings:read-ai-api-key`
    pub fn read_ai_api_key_checked(&self, reveal: bool) -> Result<(usize, Option<String>)> {
        let settings = self.read_state().settings.clone();
        self.storage.read_ai_api_key_checked(&settings, reveal)
    }

    /// 1:1 对应旧版 `settings:clear-ai-api-key`（要求 `confirmed == true`）
    pub fn clear_ai_api_key(&self, confirmed: bool) -> Result<()> {
        if !confirmed {
            return Err(GitNestError::Workspace(
                "清除 AI API Key 需要显式确认。".into(),
            ));
        }
        if let Some(reason) = self.read_state().settings_write_blocked.clone() {
            return Err(GitNestError::Storage(reason));
        }
        let mut next = self.read_state().settings.clone();
        next.updated_at = Utc::now().to_rfc3339();
        self.storage.clear_ai_api_key(&mut next)?;
        {
            let mut guard = self.write_state();
            guard.settings = next;
        }
        self.bump_revision();
        Ok(())
    }

    pub fn update_settings(
        &self,
        mut settings: AppSettings,
        new_ai_key: Option<&str>,
    ) -> Result<()> {
        if let Some(reason) = self.read_state().settings_write_blocked.clone() {
            return Err(GitNestError::Storage(reason));
        }
        settings.normalize();
        settings.updated_at = Utc::now().to_rfc3339();
        if let Some(key) = new_ai_key {
            self.storage.save_ai_api_key(key, &mut settings)?;
        } else {
            self.storage.save_settings(&settings)?;
        }
        {
            let mut guard = self.write_state();
            guard.settings = settings;
        }
        self.bump_revision();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitnest_storage::{DataRegistry, GitNestStorage};
    use uuid::Uuid;

    #[::core::prelude::v1::test]
    fn normalizes_openai_compatible_endpoints_like_legacy() {
        let scheme = ["https", "://"].concat();
        let host = ["127", "0", "0", "1"].join(".");
        let base = format!("{scheme}{host}:8080/v1");
        let full = format!("{scheme}{host}:8080/v1/chat/completions");
        assert_eq!(normalize_ai_endpoint(&base).expect("base"), full);
        assert_eq!(
            normalize_ai_endpoint(&format!("{base}/")).expect("slash"),
            full
        );
        assert_eq!(normalize_ai_endpoint(&full).expect("full"), full);
        assert!(ai_endpoints_match(&base, &full));
        assert!(normalize_ai_endpoint(&format!("ftp://{host}/v1")).is_err());
        assert!(normalize_ai_endpoint(&format!("{scheme}u:p@{host}/v1")).is_err());
        assert!(normalize_ai_endpoint(&format!("{scheme}{host}/v1#frag")).is_err());
    }

    #[::core::prelude::v1::test]
    fn reload_settings_preserves_corrupted_file_and_recovers_after_fix() {
        let root = std::env::temp_dir().join(format!("gitnest-m9-rt-{}", Uuid::new_v4()));
        let reg = DataRegistry::from_root(root.clone()).expect("registry");
        std::fs::create_dir_all(reg.app_settings.parent().expect("parent")).expect("mkdir");
        std::fs::write(&reg.app_settings, "{ corrupted json").expect("write corrupted");
        let storage = GitNestStorage::from_registry(reg.clone());
        let rt = WorkspaceRuntime::bootstrap_with_storage(storage).expect("bootstrap");

        assert!(rt.snapshot().settings_write_blocked.is_some());
        assert!(rt.reload_settings().is_err());
        assert_eq!(
            std::fs::read_to_string(&reg.app_settings).expect("read unchanged"),
            "{ corrupted json"
        );

        let valid = AppSettings::default();
        std::fs::write(
            &reg.app_settings,
            serde_json::to_string_pretty(&valid).expect("json"),
        )
        .expect("fix settings");
        let loaded = rt.reload_settings().expect("reload recovered");
        assert_eq!(loaded.schema_version, valid.schema_version);
        assert!(rt.snapshot().settings_write_blocked.is_none());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[::core::prelude::v1::test]
    fn clear_ai_api_key_requires_explicit_confirmation_and_wipes_dpapi() {
        let root = std::env::temp_dir().join(format!("gitnest-m9-clr-{}", Uuid::new_v4()));
        let reg = DataRegistry::from_root(root.clone()).expect("registry");
        let storage = GitNestStorage::from_registry(reg.clone());
        let rt = WorkspaceRuntime::bootstrap_with_storage(storage).expect("bootstrap");

        let cfg = rt.snapshot().settings;
        rt.update_settings(cfg, Some("sk-secret-key-999"))
            .expect("save key");
        let (len, hidden) = rt.read_ai_api_key_checked(false).expect("len only");
        assert_eq!(len, 17);
        assert!(hidden.is_none());
        let (_, revealed) = rt.read_ai_api_key_checked(true).expect("reveal");
        assert_eq!(revealed.as_deref(), Some("sk-secret-key-999"));

        let on_disk = std::fs::read_to_string(&reg.app_settings).expect("read json");
        assert!(!on_disk.contains("sk-secret-key-999"));

        assert!(rt.clear_ai_api_key(false).is_err());
        rt.clear_ai_api_key(true).expect("confirmed clear");
        assert_eq!(
            rt.read_ai_api_key_checked(true).expect("after clear"),
            (0, None)
        );
        assert!(rt.snapshot().settings.ai.api_key_credential_ref.is_none());

        let _ = std::fs::remove_dir_all(&root);
    }
}
