use gitnest_core::ExternalToolKind;
use gitnest_runtime::DiscoveredExternalTool;
use gpui_kit::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

const GIT_BASH_ICO_BYTES: &[u8] = include_bytes!("../assets/git-bash.ico");

#[derive(Debug, Clone)]
pub struct OpenInEntry {
    pub kind: ExternalToolKind,
    pub label: &'static str,
    pub executable: Option<PathBuf>,
}

/// 1:1 对齐旧版 `external-application.adapter.ts:100-159`：
/// 按 `编辑器 -> File Explorer -> 单一首选 Terminal -> Git Bash` 顺序生成扁平 `Open in` 应用列表。
pub fn build_open_in_entries(discovered: &[DiscoveredExternalTool]) -> Vec<OpenInEntry> {
    let mut out = Vec::new();
    for tool in discovered.iter().filter(|t| t.kind.is_editor()) {
        out.push(OpenInEntry {
            kind: tool.kind,
            label: tool.kind.label(),
            executable: Some(tool.executable.clone()),
        });
    }

    let explorer_exe = discovered
        .iter()
        .find(|t| t.kind == ExternalToolKind::Explorer)
        .map(|t| t.executable.clone())
        .or_else(default_explorer_path);
    out.push(OpenInEntry {
        kind: ExternalToolKind::Explorer,
        label: ExternalToolKind::Explorer.label(),
        executable: explorer_exe,
    });

    if let Some(term) = discovered
        .iter()
        .find(|t| t.kind.is_terminal() && t.kind != ExternalToolKind::GitBash)
    {
        out.push(OpenInEntry {
            kind: term.kind,
            label: "Terminal",
            executable: Some(term.executable.clone()),
        });
    }

    if let Some(git_bash) = discovered
        .iter()
        .find(|t| t.kind == ExternalToolKind::GitBash)
    {
        out.push(OpenInEntry {
            kind: ExternalToolKind::GitBash,
            label: "Git Bash",
            executable: Some(git_bash.executable.clone()),
        });
    }

    out
}

pub fn open_in_label_for_kind(kind: ExternalToolKind) -> &'static str {
    if kind.is_terminal() && kind != ExternalToolKind::GitBash {
        "Terminal"
    } else {
        kind.label()
    }
}

/// 1:1 对齐旧版 `OpenInControl.tsx::ApplicationIcon` (`18x18`, `4px` 圆角)：
/// `Git Bash` 使用内置 `git-bash.ico`；其余应用优先提取本机 `.exe` 原生彩色图标，失败回退多色品牌 SVG。
pub fn render_external_app_icon(
    kind: ExternalToolKind,
    exe_opt: Option<&Path>,
) -> impl IntoElement {
    let image = resolve_external_app_image(kind, exe_opt);
    img(image)
        .w(px(18.))
        .h(px(18.))
        .rounded(px(4.))
        .flex_shrink_0()
        .object_fit(ObjectFit::Contain)
}

pub fn resolve_external_app_image(kind: ExternalToolKind, exe_opt: Option<&Path>) -> Arc<Image> {
    if kind == ExternalToolKind::GitBash {
        return git_bash_image();
    }
    if let Some(icon_path) = resolve_icon_executable_path(kind, exe_opt)
        && let Some(native_img) = cached_native_exe_icon(&icon_path)
    {
        return native_img;
    }
    fallback_brand_svg_image(kind)
}

fn git_bash_image() -> Arc<Image> {
    static GIT_BASH_IMG: OnceLock<Arc<Image>> = OnceLock::new();
    GIT_BASH_IMG
        .get_or_init(|| {
            Arc::new(Image::from_bytes(
                ImageFormat::Ico,
                GIT_BASH_ICO_BYTES.to_vec(),
            ))
        })
        .clone()
}

fn default_explorer_path() -> Option<PathBuf> {
    let sys_root = std::env::var_os("WINDIR")
        .or_else(|| std::env::var_os("SystemRoot"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let p = sys_root.join("explorer.exe");
    p.is_file().then_some(p)
}

fn resolve_icon_executable_path(kind: ExternalToolKind, exe_opt: Option<&Path>) -> Option<PathBuf> {
    if kind == ExternalToolKind::Explorer {
        return default_explorer_path();
    }
    if let Some(exe) = exe_opt {
        if kind == ExternalToolKind::WindowsTerminal
            && is_wt_execution_alias(exe)
            && let Some(real_wt) = find_windows_terminal_package_exe()
        {
            return Some(real_wt);
        }
        if let Some(unwrapped) = unwrap_icon_target_exe(kind, exe) {
            return Some(unwrapped);
        }
    }
    fallback_known_install_exe(kind)
}

fn primary_exe_name_for_kind(kind: ExternalToolKind) -> Option<&'static str> {
    match kind {
        ExternalToolKind::VsCode => Some("Code.exe"),
        ExternalToolKind::Cursor => Some("Cursor.exe"),
        ExternalToolKind::IntelliJIdea => Some("idea64.exe"),
        ExternalToolKind::SublimeText => Some("sublime_text.exe"),
        ExternalToolKind::Windsurf => Some("Windsurf.exe"),
        ExternalToolKind::Trae => Some("Trae.exe"),
        ExternalToolKind::Zed => Some("Zed.exe"),
        ExternalToolKind::VisualStudio => Some("devenv.exe"),
        ExternalToolKind::RustRover => Some("rustrover64.exe"),
        ExternalToolKind::NotepadPlusPlus => Some("notepad++.exe"),
        ExternalToolKind::WindowsTerminal => Some("WindowsTerminal.exe"),
        ExternalToolKind::PowerShell7 => Some("pwsh.exe"),
        ExternalToolKind::PowerShell => Some("powershell.exe"),
        ExternalToolKind::Cmd => Some("cmd.exe"),
        ExternalToolKind::GitBash => Some("git-bash.exe"),
        ExternalToolKind::Explorer => Some("explorer.exe"),
    }
}

fn unwrap_icon_target_exe(kind: ExternalToolKind, exe: &Path) -> Option<PathBuf> {
    let shim_file = exe.with_extension("shim");
    if let Ok(content) = std::fs::read_to_string(&shim_file) {
        for line in content.lines() {
            if let Some((k, v)) = line.split_once('=')
                && k.trim().eq_ignore_ascii_case("path")
            {
                let target = PathBuf::from(v.trim().trim_matches('"'));
                if target.is_file() {
                    return Some(target);
                }
            }
        }
    }

    let is_pe_carrier = exe.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        e.eq_ignore_ascii_case("exe")
            || e.eq_ignore_ascii_case("dll")
            || e.eq_ignore_ascii_case("ico")
    });
    if is_pe_carrier && exe.is_file() {
        return Some(exe.to_path_buf());
    }

    if let Some(primary_name) = primary_exe_name_for_kind(kind)
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join(primary_name);
        if sibling.is_file() {
            return Some(sibling);
        }
        if let Some(parent_exe) = dir.parent().map(|p| p.join(primary_name))
            && parent_exe.is_file()
        {
            return Some(parent_exe);
        }
    }
    None
}

fn fallback_known_install_exe(kind: ExternalToolKind) -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let prog = std::env::var_os("ProgramFiles").map(PathBuf::from);
    let prog_x86 = std::env::var_os("ProgramFiles(x86)").map(PathBuf::from);
    let candidates: Vec<Option<PathBuf>> = match kind {
        ExternalToolKind::VsCode => vec![
            local
                .as_ref()
                .map(|p| p.join(r"Programs\Microsoft VS Code\Code.exe")),
            prog.as_ref().map(|p| p.join(r"Microsoft VS Code\Code.exe")),
            prog_x86
                .as_ref()
                .map(|p| p.join(r"Microsoft VS Code\Code.exe")),
        ],
        ExternalToolKind::Cursor => vec![
            local
                .as_ref()
                .map(|p| p.join(r"Programs\cursor\Cursor.exe")),
            prog.as_ref().map(|p| p.join(r"Cursor\Cursor.exe")),
        ],
        _ => Vec::new(),
    };
    candidates.into_iter().flatten().find(|p| p.is_file())
}

fn is_wt_execution_alias(exe: &Path) -> bool {
    exe.to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase()
        .ends_with("\\microsoft\\windowsapps\\wt.exe")
}

fn find_windows_terminal_package_exe() -> Option<PathBuf> {
    let prog = PathBuf::from(std::env::var_os("ProgramFiles")?);
    let apps_dir = prog.join("WindowsApps");
    let entries = std::fs::read_dir(apps_dir).ok()?;
    let mut pkg_dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("Microsoft.WindowsTerminal_"))
        })
        .collect();
    pkg_dirs.sort();
    pkg_dirs.reverse();
    pkg_dirs
        .into_iter()
        .map(|d| d.join("WindowsTerminal.exe"))
        .find(|p| p.is_file())
}

fn cached_native_exe_icon(path: &Path) -> Option<Arc<Image>> {
    static ICON_CACHE: OnceLock<Mutex<HashMap<PathBuf, Option<Arc<Image>>>>> = OnceLock::new();
    let cache = ICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(cached) = guard.get(path)
    {
        return cached.clone();
    }
    let extracted = extract_win32_file_icon_ico(path);
    if let Ok(mut guard) = cache.lock() {
        guard.insert(path.to_path_buf(), extracted.clone());
    }
    extracted
}

/// 直读 `.exe` / `.dll` / `.ico` PE 内的 `RT_GROUP_ICON` 资源（使用 `ExtractIconExW` 替代 `SHGetFileInfoW`）：
/// 1. 彻底绕开 Windows Shell Icon Cache 失效导致的白板未知文档图标（`SIID_DOCNOASSOC`）；
/// 2. 对无内置图标的 `.cmd` / 轻量 shim 直接返回 `None`，平稳回退多色品牌 SVG。
#[cfg(windows)]
fn extract_win32_file_icon_ico(path: &Path) -> Option<Arc<Image>> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC,
        GetDIBits, GetObjectW, ReleaseDC,
    };
    use windows_sys::Win32::UI::Shell::ExtractIconExW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut hlarge: HICON = std::ptr::null_mut();
    let mut hsmall: HICON = std::ptr::null_mut();
    let extracted = unsafe { ExtractIconExW(wide.as_ptr(), 0, &mut hlarge, &mut hsmall, 1) };
    if extracted == 0 || (hlarge.is_null() && hsmall.is_null()) {
        unsafe {
            if !hlarge.is_null() {
                DestroyIcon(hlarge);
            }
            if !hsmall.is_null() {
                DestroyIcon(hsmall);
            }
        }
        return None;
    }

    let (hicon, unused_hicon) = if !hlarge.is_null() {
        (hlarge, hsmall)
    } else {
        (hsmall, std::ptr::null_mut())
    };
    if !unused_hicon.is_null() {
        unsafe {
            DestroyIcon(unused_hicon);
        }
    }

    let mut info: ICONINFO = unsafe { std::mem::zeroed() };
    if unsafe { GetIconInfo(hicon, &mut info) } == 0 {
        unsafe {
            DestroyIcon(hicon);
        }
        return None;
    }

    let result = (|| -> Option<Arc<Image>> {
        let target_bmp = if !info.hbmColor.is_null() {
            info.hbmColor
        } else {
            info.hbmMask
        };
        if target_bmp.is_null() {
            return None;
        }
        let mut bm: BITMAP = unsafe { std::mem::zeroed() };
        if unsafe {
            GetObjectW(
                target_bmp,
                std::mem::size_of::<BITMAP>() as i32,
                &mut bm as *mut _ as *mut _,
            )
        } == 0
        {
            return None;
        }
        let w = bm.bmWidth.clamp(1, 256) as u32;
        let raw_h = bm.bmHeight.unsigned_abs().clamp(1, 512);
        let h = if info.hbmColor.is_null() {
            (raw_h / 2).max(1)
        } else {
            raw_h
        };

        let hdc = unsafe { GetDC(std::ptr::null_mut()) };
        if hdc.is_null() {
            return None;
        }

        let mut bmi: BITMAPINFO = unsafe { std::mem::zeroed() };
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w as i32;
        bmi.bmiHeader.biHeight = h as i32;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bgra = vec![0u8; (w * h * 4) as usize];
        let copied = if !info.hbmColor.is_null() {
            unsafe {
                GetDIBits(
                    hdc,
                    info.hbmColor,
                    0,
                    h,
                    bgra.as_mut_ptr() as *mut _,
                    &mut bmi,
                    DIB_RGB_COLORS,
                )
            }
        } else {
            0
        };

        let has_alpha = copied > 0 && bgra.chunks_exact(4).any(|px| px[3] != 0);
        if !has_alpha && !info.hbmMask.is_null() {
            let mut mask_bgra = vec![0u8; (w * h * 4) as usize];
            let mask_ok = unsafe {
                GetDIBits(
                    hdc,
                    info.hbmMask,
                    0,
                    h,
                    mask_bgra.as_mut_ptr() as *mut _,
                    &mut bmi,
                    DIB_RGB_COLORS,
                )
            };
            if mask_ok > 0 {
                for (c, m) in bgra.chunks_exact_mut(4).zip(mask_bgra.chunks_exact(4)) {
                    c[3] = if m[0] > 127 { 0 } else { 255 };
                }
            }
        }

        unsafe {
            ReleaseDC(std::ptr::null_mut(), hdc);
        }
        if copied == 0 && info.hbmMask.is_null() {
            return None;
        }
        Some(Arc::new(Image::from_bytes(
            ImageFormat::Ico,
            encode_bgra_as_ico(w, h, &bgra),
        )))
    })();

    unsafe {
        if !info.hbmColor.is_null() {
            DeleteObject(info.hbmColor);
        }
        if !info.hbmMask.is_null() {
            DeleteObject(info.hbmMask);
        }
        DestroyIcon(hicon);
    }
    result
}

#[cfg(not(windows))]
fn extract_win32_file_icon_ico(_path: &Path) -> Option<Arc<Image>> {
    None
}

fn encode_bgra_as_ico(w: u32, h: u32, bottom_up_bgra: &[u8]) -> Vec<u8> {
    let and_stride = ((w + 31) / 32) * 4;
    let and_size = and_stride * h;
    let dib_size = 40 + bottom_up_bgra.len() as u32 + and_size;
    let mut buf = Vec::with_capacity(22 + dib_size as usize);

    // ICONDIR (6 bytes)
    buf.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
    // ICONDIRENTRY (16 bytes)
    buf.push(if w >= 256 { 0 } else { w as u8 });
    buf.push(if h >= 256 { 0 } else { h as u8 });
    buf.extend_from_slice(&[0, 0]);
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&32u16.to_le_bytes());
    buf.extend_from_slice(&dib_size.to_le_bytes());
    buf.extend_from_slice(&22u32.to_le_bytes());

    // BITMAPINFOHEADER (40 bytes, biHeight = h * 2 for XOR + AND masks)
    buf.extend_from_slice(&40u32.to_le_bytes());
    buf.extend_from_slice(&(w as i32).to_le_bytes());
    buf.extend_from_slice(&((h * 2) as i32).to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&32u16.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&(bottom_up_bgra.len() as u32).to_le_bytes());
    buf.extend_from_slice(&[0u8; 16]);

    buf.extend_from_slice(bottom_up_bgra);
    buf.resize(buf.len() + and_size as usize, 0);
    buf
}

fn fallback_brand_svg_image(kind: ExternalToolKind) -> Arc<Image> {
    static SVG_CACHE: OnceLock<Mutex<HashMap<ExternalToolKind, Arc<Image>>>> = OnceLock::new();
    let cache = SVG_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(img) = guard.get(&kind)
    {
        return img.clone();
    }
    let svg = brand_svg_markup(kind);
    let image = Arc::new(Image::from_bytes(ImageFormat::Svg, svg.as_bytes().to_vec()));
    if let Ok(mut guard) = cache.lock() {
        guard.insert(kind, image.clone());
    }
    image
}

/// 1:1 移植旧版 `OpenInControl.tsx:254-342` 多色品牌 SVG 兜底图标
fn brand_svg_markup(kind: ExternalToolKind) -> &'static str {
    match kind {
        ExternalToolKind::VsCode => {
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M17.25 2.8 7.57 11.6 3.4 8.43 1.5 9.5v5l1.9 1.08 4.17-3.18 9.68 8.8L22.5 19V5l-5.25-2.2Zm-.2 5.08v8.24L11.75 12l5.3-4.12Z" fill="#23a9f2"/></svg>"##
        }
        ExternalToolKind::Cursor => {
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect fill="#f7f7f7" height="22" rx="5" width="22" x="1" y="1"/><path d="m12 3.5 8.5 8.5-8.5 8.5L3.5 12 12 3.5Z" fill="#111"/><path d="m12 8 4 4-4 4-4-4 4-4Z" fill="#f7f7f7"/></svg>"##
        }
        ExternalToolKind::IntelliJIdea | ExternalToolKind::RustRover => {
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect fill="#ff2d8d" height="22" rx="4" width="22" x="1" y="1"/><path d="M1 14 14 1h9v8L9 23H1v-9Z" fill="#6b45ff"/><path d="m12 23 11-11v11H12Z" fill="#22c7e8"/><rect fill="#090909" height="14" width="14" x="5" y="5"/><path d="M8 8h1.6v6H8V8Zm3 0h4v1.4h-2.35v2.8c0 .45-.1.85-.3 1.18-.2.34-.48.6-.84.78-.35.18-.77.27-1.25.27H10v-1.4h.25c.25 0 .44-.07.57-.2.13-.14.2-.34.2-.61V8Z" fill="#fff"/><path d="M8 16h6" stroke="#fff" stroke-width="1.2"/></svg>"##
        }
        ExternalToolKind::SublimeText => {
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect fill="#303030" height="22" rx="4" width="22" x="1" y="1"/><path d="m5 7.2 13-3v4.6l-8.6 2L18 13v4.6L5 20.6V16l8.7-2L5 11.8V7.2Z" fill="#ff9800"/></svg>"##
        }
        ExternalToolKind::Explorer => {
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M2 6.5A2.5 2.5 0 0 1 4.5 4H10l2 2h7.5A2.5 2.5 0 0 1 22 8.5V19H2V6.5Z" fill="#f8c642"/><path d="M2 9h20v10.5A2.5 2.5 0 0 1 19.5 22h-15A2.5 2.5 0 0 1 2 19.5V9Z" fill="#e7a91c"/><path d="M8 8h8v4H8z" fill="#52a8e8"/></svg>"##
        }
        ExternalToolKind::VisualStudio => {
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M17.4 2.6 8.3 10.7 3.8 7.3 1.5 8.5v7l2.3 1.2 4.5-3.4 9.1 8.1 5.1-2.4V5l-5.1-2.4Zm-.4 5.5v7.8L11.8 12 17 8.1Z" fill="#8b5cf6"/></svg>"##
        }
        ExternalToolKind::Windsurf => {
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect fill="#0b1f24" height="22" rx="5" width="22" x="1" y="1"/><path d="M5 15.5c2.4-4.2 5.2-6.3 8.4-6.3 2.1 0 3.9.8 5.6 2.3-1.8 2.8-4.3 4.2-7.5 4.2-2.3 0-4.5-.1-6.5-.2Z" fill="#14b8a6"/><path d="M6.5 11.2c2-2.6 4.4-3.9 7.2-3.9 1.6 0 3.1.5 4.3 1.4" fill="none" stroke="#5eead4" stroke-linecap="round" stroke-width="1.8"/></svg>"##
        }
        ExternalToolKind::Trae => {
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect fill="#111827" height="22" rx="5" width="22" x="1" y="1"/><path d="M6.5 7.5h11v2.4H13.3V17.5h-2.6V9.9H6.5V7.5Z" fill="#34d399"/></svg>"##
        }
        ExternalToolKind::Zed => {
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect fill="#1e3a8a" height="22" rx="5" width="22" x="1" y="1"/><path d="M7 7.5h10v2l-6.6 5H17v2H7v-2l6.6-5H7v-2Z" fill="#93c5fd"/></svg>"##
        }
        ExternalToolKind::NotepadPlusPlus => {
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect fill="#ecfccb" height="22" rx="5" width="22" x="1" y="1"/><path d="M7 6.5h7l3 3v8H7v-11Z" fill="#65a30d"/><path d="M9.5 12h5M12 9.5v5" stroke="#fff" stroke-linecap="round" stroke-width="1.8"/></svg>"##
        }
        ExternalToolKind::WindowsTerminal
        | ExternalToolKind::PowerShell7
        | ExternalToolKind::PowerShell
        | ExternalToolKind::Cmd
        | ExternalToolKind::GitBash => {
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect fill="#20242b" height="22" rx="4" width="22" x="1" y="1"/><path d="m6 8 4 4-4 4M12 16h6" fill="none" stroke="#f5f7fa" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8"/></svg>"##
        }
    }
}

const APP_ICON_ICO_BYTES: &[u8] = include_bytes!("../assets/app-icon.ico");

/// 对齐旧版 `electron-builder.yml` (`appId: io.gitnest.desktop`)：
/// 显式绑定进程 AppUserModelID，确保任务栏主窗口与独立 Diff 窗口聚合且关联品牌图标。
pub fn set_app_user_model_id() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
        let id: Vec<u16> = "io.gitnest.desktop".encode_utf16().chain(Some(0)).collect();
        let _ = SetCurrentProcessExplicitAppUserModelID(id.as_ptr());
    }
}

/// 加载指定像素尺寸的 GitNest 应用 `HICON`（优先读取 PE 资源 ID=1，回退内存解析 `app-icon.ico`）。
#[cfg(windows)]
pub fn load_app_hicon(target_px: i32) -> *mut core::ffi::c_void {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateIconFromResourceEx, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW,
    };

    let sz = target_px.clamp(16, 256);
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let from_res = LoadImageW(
            hinst,
            1usize as *const u16,
            IMAGE_ICON,
            sz,
            sz,
            LR_DEFAULTCOLOR,
        );
        if !from_res.is_null() {
            return from_res;
        }
    }

    let bytes = APP_ICON_ICO_BYTES;
    if bytes.len() < 22 {
        return std::ptr::null_mut();
    }
    let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    let mut best_slice: Option<&[u8]> = None;
    let mut best_diff = i32::MAX;
    for ix in 0..count {
        let base = 6 + ix * 16;
        if base + 16 > bytes.len() {
            break;
        }
        let raw_w = bytes[base] as i32;
        let w = if raw_w == 0 { 256 } else { raw_w };
        let len = u32::from_le_bytes([
            bytes[base + 8],
            bytes[base + 9],
            bytes[base + 10],
            bytes[base + 11],
        ]) as usize;
        let off = u32::from_le_bytes([
            bytes[base + 12],
            bytes[base + 13],
            bytes[base + 14],
            bytes[base + 15],
        ]) as usize;
        if off + len <= bytes.len() && len >= 40 {
            let diff = (w - sz).abs();
            if diff < best_diff {
                best_diff = diff;
                best_slice = Some(&bytes[off..off + len]);
            }
        }
    }
    let Some(frame) = best_slice else {
        return std::ptr::null_mut();
    };
    unsafe {
        CreateIconFromResourceEx(
            frame.as_ptr(),
            frame.len() as u32,
            1,
            0x0003_0000,
            sz,
            sz,
            LR_DEFAULTCOLOR,
        )
    }
}

/// 向当前进程所有顶层窗口注入 `WM_SETICON` (`ICON_SMALL` + `ICON_BIG`) 与窗口类图标，
/// 彻底解决 GPUI 窗口类默认 `hIcon = NULL` 导致任务栏、Alt-Tab 显示 Windows 白框默认图标的问题。
pub fn apply_app_icon_to_process_windows() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows_sys::Win32::System::Threading::GetCurrentProcessId;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GCLP_HICON, GCLP_HICONSM, GetSystemMetrics, GetWindowTextW,
            GetWindowThreadProcessId, ICON_BIG, ICON_SMALL, SM_CXICON, SM_CXSMICON, SendMessageW,
            SetClassLongPtrW, WM_SETICON,
        };

        static CACHED_ICONS: OnceLock<(isize, isize)> = OnceLock::new();
        let (small_h, big_h) = *CACHED_ICONS.get_or_init(|| unsafe {
            let sm = GetSystemMetrics(SM_CXSMICON).max(16);
            let lg = GetSystemMetrics(SM_CXICON).max(32);
            (load_app_hicon(sm) as isize, load_app_hicon(lg) as isize)
        });
        if small_h == 0 && big_h == 0 {
            return;
        }

        struct IconApplyCtx {
            pid: u32,
            small_h: isize,
            big_h: isize,
        }

        unsafe extern "system" fn apply_proc(hwnd: HWND, lparam: LPARAM) -> i32 {
            let ctx = unsafe { &*(lparam as *const IconApplyCtx) };
            let mut win_pid: u32 = 0;
            unsafe {
                GetWindowThreadProcessId(hwnd, &mut win_pid);
            }
            if win_pid != ctx.pid {
                return 1;
            }
            let mut buf = [0u16; 128];
            let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
            if len > 0 && String::from_utf16_lossy(&buf[..len as usize]) == "GitNestTrayHost" {
                return 1;
            }
            unsafe {
                if ctx.small_h != 0 {
                    SendMessageW(hwnd, WM_SETICON, ICON_SMALL as WPARAM, ctx.small_h);
                    SetClassLongPtrW(hwnd, GCLP_HICONSM, ctx.small_h);
                }
                if ctx.big_h != 0 {
                    SendMessageW(hwnd, WM_SETICON, ICON_BIG as WPARAM, ctx.big_h);
                    SetClassLongPtrW(hwnd, GCLP_HICON, ctx.big_h);
                }
            }
            1
        }

        let ctx = IconApplyCtx {
            pid: unsafe { GetCurrentProcessId() },
            small_h,
            big_h,
        };
        unsafe {
            EnumWindows(Some(apply_proc), &ctx as *const IconApplyCtx as LPARAM);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn builds_flat_open_in_entries_with_single_terminal_and_git_bash() {
        let discovered = vec![
            DiscoveredExternalTool {
                kind: ExternalToolKind::VsCode,
                executable: PathBuf::from(r"C:\Code.exe"),
            },
            DiscoveredExternalTool {
                kind: ExternalToolKind::WindowsTerminal,
                executable: PathBuf::from(r"C:\wt.exe"),
            },
            DiscoveredExternalTool {
                kind: ExternalToolKind::PowerShell,
                executable: PathBuf::from(r"C:\powershell.exe"),
            },
            DiscoveredExternalTool {
                kind: ExternalToolKind::GitBash,
                executable: PathBuf::from(r"C:\git-bash.exe"),
            },
            DiscoveredExternalTool {
                kind: ExternalToolKind::Explorer,
                executable: PathBuf::from(r"C:\Windows\explorer.exe"),
            },
        ];
        let entries = build_open_in_entries(&discovered);
        let labels: Vec<&str> = entries.iter().map(|e| e.label).collect();
        assert_eq!(
            labels,
            vec!["VS Code", "File Explorer", "Terminal", "Git Bash"]
        );
    }

    #[test]
    fn loads_embedded_git_bash_ico_native_explorer_and_brand_svgs() {
        let gb = resolve_external_app_image(ExternalToolKind::GitBash, None);
        assert_eq!(gb.format(), ImageFormat::Ico);
        let exp = resolve_external_app_image(ExternalToolKind::Explorer, None);
        assert!(matches!(exp.format(), ImageFormat::Ico | ImageFormat::Svg));
        for kind in [
            ExternalToolKind::VsCode,
            ExternalToolKind::Cursor,
            ExternalToolKind::IntelliJIdea,
            ExternalToolKind::SublimeText,
            ExternalToolKind::WindowsTerminal,
        ] {
            let img = fallback_brand_svg_image(kind);
            assert_eq!(img.format(), ImageFormat::Svg);
        }
    }

    #[cfg(windows)]
    #[test]
    fn loads_app_hicon_at_small_and_large_dpi_sizes() {
        for sz in [16, 20, 24, 32, 48, 64] {
            let h = load_app_hicon(sz);
            assert!(!h.is_null(), "app HICON must load for size {sz}");
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::DestroyIcon(h);
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn extracts_vscode_native_icon_and_unwraps_bin_cmd_wrapper() {
        let cmd_wrapper = Path::new(r"C:\Program Files\Microsoft VS Code\bin\code.cmd");
        let real_exe = Path::new(r"C:\Program Files\Microsoft VS Code\Code.exe");
        if real_exe.is_file() {
            if cmd_wrapper.is_file() {
                let unwrapped =
                    resolve_icon_executable_path(ExternalToolKind::VsCode, Some(cmd_wrapper));
                assert_eq!(unwrapped.as_deref(), Some(real_exe));
            }
            let img = resolve_external_app_image(ExternalToolKind::VsCode, Some(cmd_wrapper));
            assert_eq!(img.format(), ImageFormat::Ico);
        }
        // 非 PE 脚本在无关联真实 exe 时绝不返回白板系统文档图标，而是返回品牌彩色 SVG
        let bogus_cmd = Path::new(r"C:\Windows\Temp\nonexistent_wrapper.cmd");
        assert!(extract_win32_file_icon_ico(bogus_cmd).is_none());
    }
}
