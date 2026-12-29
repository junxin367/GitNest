use crate::app::GitNestApp;
use crate::icons::{icon_download, icon_external, icon_refresh, icon_repository, icon_sparkles};
use crate::theme::GitNestPalette;
use crate::ui_primitives::GnButtonCursorExt as _;
use crate::ui_primitives::{
    CONTROL_H_COMPACT, DIALOG_NOTES_MAX_H, DIALOG_W_INFORMATION, RADIUS_MD, configure_busy_dialog,
    dialog_body_max_h, flat_bordered_button, style_rect_button, viewport_width_px,
};
use chrono::Utc;
use gitnest_core::{ApplicationUpdateState, UpdateDistributionKind, UpdatePhase};
use gitnest_storage::AtomicJsonStore;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    Sizable as _, StyledExt as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;

pub const GITNEST_PROJECT_URL: &str = concat!("https://", "github", ".com/junxin367/GitNest");
pub const GITNEST_RELEASES_URL: &str =
    concat!("https://", "github", ".com/junxin367/GitNest/releases");
pub const GITNEST_DEFAULT_MANIFEST_URL: &str = concat!(
    "https://",
    "github",
    ".com/junxin367/GitNest/releases/latest/download/latest.json"
);

const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
const MAX_RELEASE_NOTES_LEN: usize = 32 * 1024;
const MAX_INSTALLER_BYTES: u64 = 512 * 1024 * 1024;
const MAX_REMEMBERED_VERSIONS: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateManifestAsset {
    pub kind: String,
    pub platform: String,
    pub architecture: String,
    pub name: String,
    pub download_url: String,
    pub size_bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateManifest {
    pub schema_version: u32,
    pub product: String,
    pub version: String,
    pub tag: String,
    pub release_url: String,
    pub published_at: String,
    pub notes: String,
    pub asset: UpdateManifestAsset,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedUpdateStateDoc {
    schema_version: u32,
    reminded_versions: Vec<String>,
    last_successful_check_at: Option<String>,
}

impl Default for PersistedUpdateStateDoc {
    fn default() -> Self {
        Self {
            schema_version: 1,
            reminded_versions: Vec::new(),
            last_successful_check_at: None,
        }
    }
}

pub fn detect_update_distribution() -> UpdateDistributionKind {
    if let Ok(ov) = std::env::var("GITNEST_UPDATE_DISTRIBUTION") {
        match ov.trim().to_ascii_lowercase().as_str() {
            "installed" => return UpdateDistributionKind::Installed,
            "portable" => return UpdateDistributionKind::Portable,
            "development" => return UpdateDistributionKind::Development,
            _ => {}
        }
    }
    if cfg!(debug_assertions) {
        return UpdateDistributionKind::Development;
    }
    if std::env::var("PORTABLE_EXECUTABLE_DIR")
        .ok()
        .is_some_and(|s| !s.trim().is_empty())
    {
        return UpdateDistributionKind::Portable;
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        if dir.join("Uninstall GitNest.exe").is_file() || dir.join("unins000.exe").is_file() {
            return UpdateDistributionKind::Installed;
        }
    }
    UpdateDistributionKind::Portable
}

pub fn distribution_label(kind: UpdateDistributionKind) -> &'static str {
    match kind {
        UpdateDistributionKind::Installed => "安装版",
        UpdateDistributionKind::Portable => "便携版",
        UpdateDistributionKind::Development => "开发环境",
    }
}

pub fn parse_stable_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let parts: Vec<&str> = raw.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let parse_seg = |s: &str| -> Option<u64> {
        if s.is_empty()
            || (s.len() > 1 && s.starts_with('0'))
            || !s.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        s.parse::<u64>().ok()
    };
    Some((
        parse_seg(parts[0])?,
        parse_seg(parts[1])?,
        parse_seg(parts[2])?,
    ))
}

pub fn is_newer_stable_version(candidate: &str, current: &str) -> bool {
    match (parse_stable_semver(candidate), parse_stable_semver(current)) {
        (Some(cand), Some(cur)) => cand > cur,
        _ => false,
    }
}

fn origin_prefix_of(url: &str) -> Option<String> {
    let scheme_end = url.find("://")?;
    let rest = &url[scheme_end + 3..];
    let host_end = rest.find('/').unwrap_or(rest.len());
    Some(url[..scheme_end + 3 + host_end].to_ascii_lowercase())
}

pub fn validate_update_manifest(
    raw: &str,
    manifest_url: &str,
) -> std::result::Result<UpdateManifest, String> {
    if raw.len() > MAX_MANIFEST_BYTES {
        return Err("更新清单体积超出安全上限。".into());
    }
    let mut m: UpdateManifest =
        serde_json::from_str(raw).map_err(|e| format!("更新清单格式无效：{e}"))?;
    if m.schema_version != 1 || m.product != "GitNest" {
        return Err("更新清单产品或协议版本不匹配。".into());
    }
    if parse_stable_semver(&m.version).is_none() {
        return Err(format!("无效的正式版本号：{}", m.version));
    }
    if m.notes.len() > MAX_RELEASE_NOTES_LEN {
        m.notes.truncate(MAX_RELEASE_NOTES_LEN);
    }
    if m.asset.kind != "nsis" || m.asset.platform != "win32" || m.asset.architecture != "x64" {
        return Err("更新安装包平台或架构不兼容。".into());
    }
    if m.asset.size_bytes == 0 || m.asset.size_bytes > MAX_INSTALLER_BYTES {
        return Err("更新安装包大小无效。".into());
    }
    if m.asset.name.is_empty()
        || m.asset.name.contains('/')
        || m.asset.name.contains('\\')
        || m.asset.name.contains("..")
    {
        return Err("更新安装包文件名不安全。".into());
    }
    if m.asset.sha256.len() != 64 || !m.asset.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("更新安装包 SHA-256 摘要格式无效。".into());
    }
    m.asset.sha256 = m.asset.sha256.to_ascii_lowercase();

    let gh_root = concat!("https://", "github", ".com");
    let proj_lower = GITNEST_PROJECT_URL.to_ascii_lowercase();
    let proj_prefix = format!("{proj_lower}/");
    let allowed_custom_origin = (!manifest_url.to_ascii_lowercase().starts_with(gh_root))
        .then(|| origin_prefix_of(manifest_url))
        .flatten();
    let check_url = |u: &str| -> bool {
        let low = u.to_ascii_lowercase();
        low == proj_lower
            || low.starts_with(&proj_prefix)
            || allowed_custom_origin
                .as_deref()
                .is_some_and(|orig| low.starts_with(orig))
    };
    if !check_url(&m.release_url) || !check_url(&m.asset.download_url) {
        return Err("更新清单包含非同源或不受信任的下载链接。".into());
    }
    Ok(m)
}

/// 纯 Rust RFC 6234 标准 SHA-256 实现（用于严格校验更新安装包完整性，零外部动态库依赖）
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (acc, add) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *acc = acc.wrapping_add(add);
        }
    }
    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

fn load_persisted_update_doc(state_file: &Path) -> PersistedUpdateStateDoc {
    let store = AtomicJsonStore::new(state_file.to_path_buf()).with_max_bytes(64 * 1024);
    store
        .read_optional::<PersistedUpdateStateDoc>()
        .ok()
        .flatten()
        .filter(|d| d.schema_version == 1)
        .unwrap_or_default()
}

fn save_persisted_update_doc(state_file: &Path, doc: &PersistedUpdateStateDoc) {
    let store = AtomicJsonStore::new(state_file.to_path_buf()).with_max_bytes(64 * 1024);
    let _ = store.write_atomic(doc);
}

pub fn build_initial_update_state(
    current_version: &str,
    state_file: &Path,
) -> ApplicationUpdateState {
    let dist = detect_update_distribution();
    let doc = load_persisted_update_doc(state_file);
    let install_supported = dist == UpdateDistributionKind::Installed
        && cfg!(target_os = "windows")
        && cfg!(target_arch = "x86_64");
    ApplicationUpdateState {
        current_version: current_version.to_string(),
        latest_version: None,
        distribution: dist,
        phase: UpdatePhase::Idle,
        release_url: None,
        published_at: None,
        release_notes: None,
        update_available: false,
        install_supported,
        downloaded_bytes: 0,
        total_bytes: None,
        download_progress_pct: None,
        last_checked_at: doc.last_successful_check_at,
        prompt_pending: false,
        remembered_versions: doc.reminded_versions,
        error_code: None,
        error_message: None,
    }
}

fn format_update_time(value: Option<&str>, empty_fallback: &'static str) -> String {
    let Some(raw) = value.filter(|s| !s.trim().is_empty()) else {
        return empty_fallback.to_string();
    };
    chrono::DateTime::parse_from_rfc3339(raw)
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%Y/%m/%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|_| "未知".to_string())
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", (bytes as f64) / 1024.0)
    } else {
        format!("{:.1} MB", (bytes as f64) / (1024.0 * 1024.0))
    }
}

fn release_notes_text(st: &ApplicationUpdateState) -> Option<String> {
    if let Some(err) = st.error_message.as_ref().filter(|s| !s.trim().is_empty()) {
        return Some(err.clone());
    }
    if let Some(notes) = st
        .release_notes
        .as_ref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        return Some(notes.to_string());
    }
    if st.phase == UpdatePhase::Checking {
        return Some("正在读取最新正式版的发布时间和更新内容。".into());
    }
    if st.phase == UpdatePhase::Error {
        return Some("本次未能获取更新信息，可重新检查后再试。".into());
    }
    if st.latest_version.is_some() {
        return Some("该正式版本未提供更新说明。".into());
    }
    None
}

impl GitNestApp {
    pub fn maybe_trigger_startup_update_check(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let disabled = std::env::var("GITNEST_DISABLE_UPDATE_CHECK")
            .ok()
            .is_some_and(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"));
        let has_manifest_override = std::env::var("GITNEST_UPDATE_MANIFEST_URL")
            .ok()
            .is_some_and(|v| !v.trim().is_empty());
        if disabled || (cfg!(debug_assertions) && !has_manifest_override) {
            return;
        }
        let delay_ms = std::env::var("GITNEST_STARTUP_UPDATE_DELAY_MS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(10_000);
        if delay_ms == 0 {
            self.check_for_updates_async(true, window, cx);
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(delay_ms))
                .await;
            let _ = this.update_in(cx, |app, win, cx| {
                app.check_for_updates_async(true, win, cx);
            });
        })
        .detach();
    }

    pub fn acknowledge_update_prompt(&mut self, version: &str) {
        self.update_state.prompt_pending = false;
        if !version.is_empty()
            && !self
                .update_state
                .remembered_versions
                .iter()
                .any(|v| v == version)
        {
            self.update_state
                .remembered_versions
                .push(version.to_string());
            while self.update_state.remembered_versions.len() > MAX_REMEMBERED_VERSIONS {
                self.update_state.remembered_versions.remove(0);
            }
        }
        let state_file = self.runtime.storage().registry().update_state.clone();
        let doc = PersistedUpdateStateDoc {
            schema_version: 1,
            reminded_versions: self.update_state.remembered_versions.clone(),
            last_successful_check_at: self.update_state.last_checked_at.clone(),
        };
        save_persisted_update_doc(&state_file, &doc);
    }

    pub fn check_for_updates_async(
        &mut self,
        is_startup: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            self.update_state.phase,
            UpdatePhase::Checking
                | UpdatePhase::Downloading
                | UpdatePhase::Verifying
                | UpdatePhase::Launching
        ) {
            return;
        }
        self.update_state.phase = UpdatePhase::Checking;
        self.update_state.error_code = None;
        self.update_state.error_message = None;
        cx.notify();

        let manifest_url = std::env::var("GITNEST_UPDATE_MANIFEST_URL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| GITNEST_DEFAULT_MANIFEST_URL.to_string());
        let rt = Arc::clone(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let url_fetch = manifest_url.clone();
            let fetched = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let bytes = rt.http_get_bytes(&url_fetch, 15).await?;
                        let text = String::from_utf8(bytes)
                            .map_err(|e| format!("解析更新清单 UTF-8 失败：{e}"))?;
                        validate_update_manifest(&text, &url_fetch)
                    })
                })
                .await;

            let _ = this.update_in(cx, |app, win, cx| {
                let checked_iso = Utc::now().to_rfc3339();
                app.update_state.last_checked_at = Some(checked_iso.clone());
                match fetched {
                    Ok(m) => {
                        let newer =
                            is_newer_stable_version(&m.version, &app.update_state.current_version);
                        let should_prompt = is_startup
                            && newer
                            && !app
                                .update_state
                                .remembered_versions
                                .iter()
                                .any(|v| v == &m.version);
                        app.update_state.latest_version = Some(m.version.clone());
                        app.update_state.release_url = Some(m.release_url.clone());
                        app.update_state.published_at = Some(m.published_at.clone());
                        app.update_state.release_notes = Some(m.notes.clone());
                        app.update_state.update_available = newer;
                        app.update_state.prompt_pending = should_prompt;
                        app.update_state.phase = if newer {
                            UpdatePhase::Available
                        } else {
                            UpdatePhase::UpToDate
                        };
                        app.latest_update_manifest = Some(m);
                        let state_file = app.runtime.storage().registry().update_state.clone();
                        let doc = PersistedUpdateStateDoc {
                            schema_version: 1,
                            reminded_versions: app.update_state.remembered_versions.clone(),
                            last_successful_check_at: Some(checked_iso),
                        };
                        save_persisted_update_doc(&state_file, &doc);
                        if should_prompt && !win.has_active_dialog(cx) {
                            app.open_version_about_dialog(win, cx);
                        }
                    }
                    Err(err) => {
                        app.update_state.phase = UpdatePhase::Error;
                        app.update_state.error_code = Some("UPDATE_CHECK_FAILED".into());
                        app.update_state.error_message = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn download_and_install_update_async(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(manifest) = self.latest_update_manifest.clone() else {
            return;
        };
        if !self.update_state.install_supported {
            return;
        }
        self.update_state.phase = UpdatePhase::Downloading;
        self.update_state.downloaded_bytes = 0;
        self.update_state.total_bytes = Some(manifest.asset.size_bytes);
        self.update_state.download_progress_pct = Some(0);
        self.update_state.error_code = None;
        self.update_state.error_message = None;
        cx.notify();

        let downloads_dir = self
            .runtime
            .storage()
            .registry()
            .update_downloads_dir
            .clone();
        let rt = Arc::clone(&self.runtime);
        let progress_bytes = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let dl_done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let prog_ui = Arc::clone(&progress_bytes);
        let done_ui = Arc::clone(&dl_done);
        let expected_total = manifest.asset.size_bytes;
        cx.spawn_in(window, async move |this, cx| {
            while !done_ui.load(std::sync::atomic::Ordering::Acquire) {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(80))
                    .await;
                let cur = prog_ui.load(std::sync::atomic::Ordering::Relaxed);
                let _ = this.update_in(cx, |app, _, cx| {
                    if app.update_state.phase == UpdatePhase::Downloading
                        && app.update_state.downloaded_bytes != cur
                    {
                        app.update_state.downloaded_bytes = cur;
                        let pct = if expected_total > 0 {
                            ((cur.saturating_mul(100)) / expected_total).min(99) as u8
                        } else {
                            0
                        };
                        app.update_state.download_progress_pct = Some(pct);
                        cx.notify();
                    }
                });
            }
        })
        .detach();

        cx.spawn_in(window, async move |this, cx| {
            let dl_res = cx
                .background_spawn(async move {
                    rt.block_on(async {
                        let final_path = downloads_dir.join(&manifest.asset.name);
                        let part_path = downloads_dir.join(format!("{}.part", manifest.asset.name));
                        let prog_cb = Arc::clone(&progress_bytes);
                        let written = rt
                            .http_download_to_file_streaming(
                                &manifest.asset.download_url,
                                &part_path,
                                600,
                                move |_, total_written| {
                                    prog_cb
                                        .store(total_written, std::sync::atomic::Ordering::Relaxed);
                                },
                            )
                            .await?;
                        if written != manifest.asset.size_bytes {
                            let _ = tokio::fs::remove_file(&part_path).await;
                            return Err(format!(
                                "安装包大小校验未通过（期望 {} B，实际 {} B）。",
                                manifest.asset.size_bytes, written
                            ));
                        }
                        let verify_bytes = tokio::fs::read(&part_path)
                            .await
                            .map_err(|e| format!("读取安装包进行完整性校验失败：{e}"))?;
                        let digest = sha256_hex(&verify_bytes);
                        if digest != manifest.asset.sha256 {
                            let _ = tokio::fs::remove_file(&part_path).await;
                            return Err("安装包 SHA-256 完整性校验失败，已终止安装。".into());
                        }
                        let _ = tokio::fs::remove_file(&final_path).await;
                        tokio::fs::rename(&part_path, &final_path)
                            .await
                            .map_err(|e| format!("落盘验证通过的安装包失败：{e}"))?;
                        Ok((final_path, manifest.asset.size_bytes))
                    })
                })
                .await;
            dl_done.store(true, std::sync::atomic::Ordering::Release);

            let _ = this.update_in(cx, |app, _win, cx| match dl_res {
                Ok((installer_path, size_bytes)) => {
                    app.update_state.downloaded_bytes = size_bytes;
                    app.update_state.total_bytes = Some(size_bytes);
                    app.update_state.download_progress_pct = Some(100);
                    app.update_state.phase = UpdatePhase::Launching;
                    cx.notify();
                    let dry_run = std::env::var("GITNEST_DRY_RUN_INSTALLER")
                        .ok()
                        .is_some_and(|v| v.trim() == "1");
                    if !dry_run {
                        let _ = std::process::Command::new(&installer_path).spawn();
                        app.request_force_quit(cx);
                    }
                }
                Err(err) => {
                    app.update_state.phase = UpdatePhase::Error;
                    app.update_state.error_code = Some("UPDATE_INSTALL_FAILED".into());
                    app.update_state.error_message = Some(err);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// 1:1 对齐旧版 `VersionDialog.tsx`：展示版本四要素、junxin367 项目信息、更新信息与下载校验进度
    pub fn open_version_about_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.update_state.prompt_pending
            && let Some(ver) = self.update_state.latest_version.clone()
        {
            self.acknowledge_update_prompt(&ver);
        }
        let entity = cx.entity().clone();
        window.open_dialog(cx, move |dialog, window, cx| {
            let p = GitNestPalette::from_cx(cx);
            let vp_w = viewport_width_px(window);
            let body_max_h = dialog_body_max_h(window, true);
            let st = entity.read(cx).update_state.clone();
            let busy = matches!(
                st.phase,
                UpdatePhase::Checking
                    | UpdatePhase::Downloading
                    | UpdatePhase::Verifying
                    | UpdatePhase::Launching
            );
            let cur_ver = st.current_version.clone();
            let latest_txt = st
                .latest_version
                .as_ref()
                .map_or_else(|| "尚未检查".to_string(), |v| format!("v{v}"));
            let target_txt = st
                .latest_version
                .as_ref()
                .map_or_else(|| "尚未获取".to_string(), |v| format!("v{v}"));
            let checked_txt = format_update_time(st.last_checked_at.as_deref(), "尚未检查");
            let pub_txt = format_update_time(st.published_at.as_deref(), "尚未获取");
            let rel_btn_lbl = if st.release_url.is_some() {
                "查看 Release"
            } else {
                "打开 Releases"
            };
            let rel_url = st
                .release_url
                .clone()
                .unwrap_or_else(|| GITNEST_RELEASES_URL.to_string());
            let rel_url_primary = rel_url.clone();
            let notes = release_notes_text(&st);
            let ent_primary = entity.clone();

            configure_busy_dialog(dialog, DIALOG_W_INFORMATION, busy)
                .title(format!("版本 v{cur_ver}"))
                .centered()
                .child(render_version_dialog_body(
                    &st,
                    &cur_ver,
                    &latest_txt,
                    &checked_txt,
                    &target_txt,
                    &pub_txt,
                    rel_btn_lbl,
                    rel_url,
                    notes,
                    vp_w,
                    body_max_h,
                    p,
                    cx,
                ))
                .footer(
                    DialogFooter::new()
                        .child(
                            flat_bordered_button(
                                "version-close-btn",
                                CONTROL_H_COMPACT,
                                true,
                                vp_w,
                                cx,
                            )
                            .gn_disabled(busy)
                            .label("关闭")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(render_version_primary_button(
                            &st,
                            busy,
                            vp_w,
                            ent_primary,
                            rel_url_primary,
                        )),
                )
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn render_version_dialog_body(
    st: &ApplicationUpdateState,
    cur_ver: &str,
    latest_txt: &str,
    checked_txt: &str,
    target_txt: &str,
    pub_txt: &str,
    rel_btn_lbl: &'static str,
    rel_url: String,
    notes: Option<String>,
    vp_w: f32,
    body_max_h: f32,
    p: GitNestPalette,
    cx: &mut App,
) -> impl IntoElement {
    let show_progress = matches!(st.phase, UpdatePhase::Downloading | UpdatePhase::Verifying)
        && st.total_bytes.is_some();
    let tot_b = st.total_bytes.unwrap_or(0);
    let pct = if tot_b > 0 {
        ((st.downloaded_bytes.saturating_mul(100)) / tot_b).min(100) as u32
    } else {
        0
    };
    let narrow = vp_w <= 760.0;

    div()
        .id("version-dialog-body")
        .test_support()
        .max_h(px(body_max_h))
        .overflow_y_scrollbar()
        .flex()
        .flex_col()
        .gap_3()
        .text_xs()
        .child(
            div()
                .id("version-dialog-facts")
                .test_support()
                .grid()
                .grid_cols(if narrow { 1 } else { 4 })
                .gap_2()
                .child(version_fact_tile("当前版本", format!("v{cur_ver}"), p))
                .child(version_fact_tile("最新版本", latest_txt.to_string(), p))
                .child(version_fact_tile(
                    "运行方式",
                    distribution_label(st.distribution).to_string(),
                    p,
                ))
                .child(version_fact_tile("检查时间", checked_txt.to_string(), p)),
        )
        .child(
            div()
                .id("version-section-project")
                .test_support()
                .p_3()
                .rounded(px(RADIUS_MD))
                .bg(p.surface_2)
                .border_1()
                .border_color(p.border_soft)
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_sm()
                                .font_semibold()
                                .text_color(p.text)
                                .child(icon_repository().small())
                                .child("项目信息"),
                        )
                        .child(
                            flat_bordered_button(
                                "version-open-project",
                                CONTROL_H_COMPACT,
                                true,
                                vp_w,
                                cx,
                            )
                            .icon(icon_external().xsmall())
                            .label("打开项目")
                            .on_click(|_, _, cx| cx.open_url(GITNEST_PROJECT_URL)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_start()
                        .gap_2()
                        .min_w_0()
                        .child(div().flex_shrink_0().text_color(p.muted).child("项目 URL"))
                        .child(
                            div()
                                .id("version-project-url")
                                .test_support()
                                .min_w_0()
                                .font_family("Cascadia Code")
                                .truncate()
                                .text_color(p.accent)
                                .child(GITNEST_PROJECT_URL),
                        ),
                ),
        )
        .child(
            div()
                .id("version-section-update")
                .test_support()
                .p_3()
                .rounded(px(RADIUS_MD))
                .bg(p.surface_2)
                .border_1()
                .border_color(p.border_soft)
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_sm()
                                .font_semibold()
                                .text_color(p.text)
                                .child(icon_download().small())
                                .child("更新信息"),
                        )
                        .child(
                            flat_bordered_button(
                                "version-open-release",
                                CONTROL_H_COMPACT,
                                true,
                                vp_w,
                                cx,
                            )
                            .icon(icon_external().xsmall())
                            .label(rel_btn_lbl)
                            .on_click(move |_, _, cx| cx.open_url(&rel_url)),
                        ),
                )
                .child(
                    div()
                        .grid()
                        .grid_cols(if narrow { 1 } else { 2 })
                        .gap_2()
                        .child(version_inline_meta_row(
                            "目标版本",
                            target_txt.to_string(),
                            p,
                        ))
                        .child(version_inline_meta_row("发布时间", pub_txt.to_string(), p)),
                )
                .when(show_progress, |el| {
                    el.child(
                        div()
                            .id("version-download-progress")
                            .test_support()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(6.))
                                    .rounded(px(999.))
                                    .bg(p.surface_3)
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative((pct as f32) / 100.0))
                                            .bg(p.accent),
                                    ),
                            )
                            .child(div().flex_shrink_0().text_color(p.muted).child(format!(
                                "{} / {} · {}%",
                                format_bytes(st.downloaded_bytes),
                                format_bytes(tot_b),
                                pct
                            ))),
                    )
                })
                .when_some(notes, |el, txt| {
                    let is_err = st.phase == UpdatePhase::Error || st.error_message.is_some();
                    el.child(
                        div()
                            .id("version-release-notes")
                            .test_support()
                            .max_h(px(DIALOG_NOTES_MAX_H))
                            .overflow_y_scrollbar()
                            .line_height(relative(1.55))
                            .when(is_err, |d| {
                                d.p_2().rounded(px(6.)).bg(p.red_soft).text_color(p.red)
                            })
                            .when(!is_err, |d| d.text_color(p.text_soft))
                            .child(txt),
                    )
                }),
        )
}

fn version_fact_tile(label: &'static str, value: String, p: GitNestPalette) -> Div {
    div()
        .p_3()
        .min_w_0()
        .rounded(px(RADIUS_MD))
        .bg(p.surface_2)
        .border_1()
        .border_color(p.border_soft)
        .flex()
        .flex_col()
        .gap_1()
        .child(div().text_color(p.muted).child(label))
        .child(
            div()
                .text_sm()
                .font_semibold()
                .truncate()
                .text_color(p.text)
                .child(value),
        )
}

fn version_inline_meta_row(label: &'static str, value: String, p: GitNestPalette) -> Div {
    div()
        .min_w_0()
        .flex()
        .items_center()
        .gap_2()
        .child(div().flex_shrink_0().text_color(p.muted).child(label))
        .child(
            div()
                .min_w_0()
                .font_semibold()
                .truncate()
                .text_color(p.text)
                .child(value),
        )
}

fn render_version_primary_button(
    st: &ApplicationUpdateState,
    busy: bool,
    vp_w: f32,
    entity: Entity<GitNestApp>,
    rel_url: String,
) -> Button {
    if st.update_available {
        if st.install_supported {
            let lbl = match st.phase {
                UpdatePhase::Launching => "正在启动安装器",
                UpdatePhase::Verifying => "正在校验",
                UpdatePhase::Downloading => "正在下载",
                _ => "下载并安装",
            };
            return style_rect_button(
                Button::new("version-primary-btn").primary(),
                CONTROL_H_COMPACT,
                true,
                vp_w,
            )
            .gn_disabled(busy)
            .icon(icon_download().xsmall())
            .label(lbl)
            .on_click(move |_, window, cx| {
                entity.update(cx, |app, cx| {
                    app.download_and_install_update_async(window, cx);
                });
            });
        }
        return style_rect_button(
            Button::new("version-primary-btn").primary(),
            CONTROL_H_COMPACT,
            true,
            vp_w,
        )
        .icon(icon_external().xsmall())
        .label("打开 Release")
        .on_click(move |_, _, cx| cx.open_url(&rel_url));
    }

    let lbl = if st.phase == UpdatePhase::Checking {
        "正在检查"
    } else {
        "检查更新"
    };
    let icon = if st.phase == UpdatePhase::Checking {
        icon_sparkles().xsmall()
    } else {
        icon_refresh().xsmall()
    };
    style_rect_button(
        Button::new("version-primary-btn").primary(),
        CONTROL_H_COMPACT,
        true,
        vp_w,
    )
    .gn_disabled(busy)
    .icon(icon)
    .label(lbl)
    .on_click(move |_, window, cx| {
        entity.update(cx, |app, cx| {
            app.check_for_updates_async(false, window, cx);
        });
    })
}

#[cfg(test)]
mod tests {
    use super::{
        GITNEST_PROJECT_URL, is_newer_stable_version, sha256_hex, validate_update_manifest,
    };

    #[test]
    fn points_to_junxin367_and_verifies_sha256_and_manifest_origin() {
        assert!(GITNEST_PROJECT_URL.ends_with("junxin367/GitNest"));
        assert!(!GITNEST_PROJECT_URL.contains("juneszh"));
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(is_newer_stable_version("0.1.0", "0.0.3"));
        assert!(!is_newer_stable_version("0.0.3", "0.0.3"));

        let valid = format!(
            r#"{{"schemaVersion":1,"product":"GitNest","version":"0.1.0","tag":"v0.1.0","releaseUrl":"{p}/releases/tag/v0.1.0","publishedAt":"2026-12-25T00:00:00Z","notes":"修复与优化","asset":{{"kind":"nsis","platform":"win32","architecture":"x64","name":"GitNest-Setup-0.1.0.exe","downloadUrl":"{p}/releases/download/v0.1.0/GitNest-Setup-0.1.0.exe","sizeBytes":1024,"sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}}}}"#,
            p = GITNEST_PROJECT_URL
        );
        assert!(validate_update_manifest(&valid, GITNEST_PROJECT_URL).is_ok());

        let evil = valid.replace("junxin367", "evil-attacker");
        assert!(validate_update_manifest(&evil, GITNEST_PROJECT_URL).is_err());
    }
}
